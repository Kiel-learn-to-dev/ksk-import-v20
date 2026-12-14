//! Bộ luật kiểm tra dữ liệu theo cột của template.
//! Dùng chung cho chuyển đổi (convert) và kiểm tra file import.

use crate::convert::{age_at, parse_date, Level, DT_FMT};
use crate::fields::{kind, Kind};
use crate::normalize::{is_digits, nfc_lower, tone_key};
use crate::template::{Column, Group, Template};
use chrono::{NaiveDate, NaiveDateTime};
use regex::Regex;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub const D_FMT: &str = "%d/%m/%Y";

/// Định dạng ghi cột mạch (MACH), người dùng chọn trên giao diện, dùng cho cả 3 loại phiếu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PulseFmt {
    /// một số, ví dụ 80
    Single,
    /// "số-số", ví dụ 75-85 (chỉ có một số x thì ghi (x-5)-(x+5)), theo hướng dẫn của template
    Range,
}

thread_local! {
    static PULSE_FMT: Cell<PulseFmt> = const { Cell::new(PulseFmt::Range) };
}

/// Đổi định dạng mạch cho các lần kiểm tra / chuyển đổi sau (trên luồng hiện tại - luồng giao diện).
pub fn set_pulse_fmt(f: PulseFmt) {
    PULSE_FMT.with(|c| c.set(f));
}

pub fn pulse_fmt() -> PulseFmt {
    PULSE_FMT.with(|c| c.get())
}


/// Một luật kiểm tra: mã, mức, có sửa tự động được không, mô tả.
/// Mức của mỗi luật chỉ khai báo ở đây (xem tasks/plan.md, mục "Danh mục luật").
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub level: Level,
    /// dùng khi sửa tự động (T9) và trong file báo lỗi kiểm tra (T8)
    #[allow(dead_code)]
    pub fixable: bool,
    #[allow(dead_code)]
    pub desc: &'static str,
}

const fn r(id: &'static str, level: Level, fixable: bool, desc: &'static str) -> Rule {
    Rule { id, level, fixable, desc }
}

use Level::{CanhBao as CB, Loi as L, ThongTin as TT};

pub const RULES: &[Rule] = &[
    r("A1", L, false, "Không nhận ra template của file"),
    r("A2", L, false, "Thiếu / thừa / sai thứ tự cột so với template"),
    r("A3", L, false, "Dòng tiêu đề, mã cột hoặc hướng dẫn bị sửa"),
    r("B1", L, true, "Ô kiểu số làm mất số 0 đầu (CCCD, điện thoại, mã tỉnh/xã)"),
    r("B2", L, true, "Ô kiểu ngày / số serial thay vì chữ đúng định dạng"),
    r("B3", L, true, "Ô chứa công thức"),
    r("B4", L, true, "Ô kiểu số thay vì chữ"),
    r("C1", L, false, "Thiếu trường bắt buộc"),
    r("D1", L, false, "Giá trị không có trong danh mục"),
    r("D2", L, true, "Giá trị danh mục sai chính tả / nhập bằng mã"),
    r("E1", L, true, "Ngày giờ không theo định dạng HH:mm DD/MM/YYYY"),
    r("E2", L, true, "Ngày không theo định dạng DD/MM/YYYY"),
    r("E3", L, true, "Họ tên không in hoa"),
    r("E4", L, false, "CCCD / mã định danh không đủ 12 số (hoặc 9 số CMND)"),
    r("E5", L, true, "Số điện thoại không đúng 10 số bắt đầu bằng 0"),
    r("E6", L, true, "Sai dấu thập phân so với template"),
    r("E7", L, false, "Cột số có giá trị không phải số"),
    r("E8", L, false, "Huyết áp không theo dạng số/số"),
    r("E9", L, true, "Mạch không theo định dạng đã chọn: số (80) hoặc số-số (75-85, chỉ 1 số thì sửa thành số±5)"),
    r("E10", L, false, "Mã tỉnh không đủ 2 số / mã xã không đủ 5 số"),
    r("E11", L, true, "Mã ICD-10 sai dạng"),
    r("F1", L, true, "Tỉnh / xã / mã không khớp danh mục"),
    r("F2", L, true, "ID bác sĩ không khớp bác sĩ kết luận"),
    r("F3", L, false, "Ngày sinh / ngày cấp CCCD không hợp lý so với ngày khám"),
    r("F4", L, true, "Giờ kết thúc khám không sau giờ khám"),
    r("F5", CB, true, "Số ca trùng giờ vượt số bàn khám"),
    r("F6", CB, false, "Tuổi tại ngày khám không thuộc nhóm của template"),
    r("F7", CB, false, "Chọn \"Có\" nhưng bỏ trống trường chi tiết"),
    r("F8", CB, false, "BMI lệch so với cân nặng / chiều cao"),
    r("F9", CB, false, "Chỉ số ngoài khoảng hợp lý"),
    r("F10", CB, false, "Trùng lặp nghi vấn (CCCD trùng, giám hộ trùng người khám, địa chỉ nghi nhập nhầm)"),
    r("F11", CB, false, "Hồ sơ dời sang ngày sau vì vượt 23:59"),
    r("G1", L, true, "Khoảng trắng thừa / ký tự ẩn / xuống dòng trong ô"),
    r("I1", TT, false, "Cột nguồn không có trong template - bỏ qua"),
];

pub fn rule(id: &str) -> &'static Rule {
    RULES.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("luật không tồn tại: {id}"))
}

pub fn level_of(id: &str) -> Level {
    rule(id).level
}

/// Một vấn đề tìm thấy, gắn với cột template (chỉ số cột 0-based).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub rule: &'static str,
    pub level: Level,
    pub col: usize,
    pub field: String,
    pub value: String,
    pub msg: String,
    /// true = giá trị đã được chuẩn hoá theo template (sửa tự động); false = phải sửa tay
    pub fixed: bool,
    /// Giá trị đúng cho ô này (nếu xác định được): đã áp dụng khi `fixed`, còn lại là đề xuất để sửa tự động
    pub fix: Option<String>,
}

/// Tên trường để báo lỗi: mã cột, hoặc tiêu đề nếu cột không có mã.
pub fn field_name(col: &Column) -> &str {
    if col.code.is_empty() { &col.title } else { &col.code }
}

fn found(col: &Column, rule: &'static str, value: &str, msg: impl Into<String>) -> Found {
    Found { rule, level: level_of(rule), col: col.idx, field: field_name(col).to_string(), value: value.to_string(), msg: msg.into(), fixed: false, fix: None }
}

/// Vấn đề đã được sửa tự động: ghi lại giá trị cũ và giá trị mới
fn fixed(col: &Column, rule: &'static str, raw: &str, new: &str, what: &str) -> Found {
    Found { fixed: true, fix: Some(new.to_string()), ..found(col, rule, raw, format!("{what} - sửa thành \"{new}\"")) }
}

/// Bỏ ký tự ẩn (zero-width, BOM), đổi khoảng trắng đặc biệt / xuống dòng / tab thành dấu cách,
/// gộp khoảng trắng liên tiếp, cắt hai đầu.
pub fn clean_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        let c = match c {
            '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}' => continue,
            '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\t' | '\r' | '\n' => ' ',
            c if c.is_control() => continue,
            c => c,
        };
        if c == ' ' {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    out
}

static RE_NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)(?:([.,])(\d+))?$").unwrap());
static RE_BP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{2,3}/\d{2,3}$").unwrap());
static RE_PULSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(\d{1,3})(?:[.,]0+)?(?:\s*[-–—−]\s*(\d{1,3})(?:[.,]0+)?)?\s*(?:l/p|l/ph|lần/phút|lần/ph|nhịp/phút|bpm|ck/ph|ck/phút)?\.?$").unwrap()
});

/// Mạch đọc được: một số ("80", "80.0", "80 l/p", "80 lần/phút") hoặc khoảng ("75-85", "75 - 85", "75–85").
/// Trả về (số đầu, số sau nếu là khoảng); khoảng ngược thì đảo lại. Còn lại None.
fn pulse_parts(v: &str) -> Option<(u32, Option<u32>)> {
    let c = RE_PULSE.captures(v.trim())?;
    let a: u32 = c[1].parse().ok()?;
    let b = match c.get(2) {
        Some(b) => Some(b.as_str().parse::<u32>().ok()?),
        None => None,
    };
    if a == 0 || b == Some(0) {
        return None;
    }
    Some(match b {
        Some(b) if b < a => (b, Some(a)),
        _ => (a, b),
    })
}

/// Mạch -> giá trị chuẩn theo định dạng `f`:
/// - Single: một số; khoảng -> số giữa ("75 - 85" -> "80")
/// - Range: "số-số"; một số x -> "(x-5)-(x+5)" ("80" -> "75-85")
fn pulse(v: &str, f: PulseFmt) -> Option<String> {
    let (a, b) = pulse_parts(v)?;
    Some(match (f, b) {
        (PulseFmt::Single, None) => a.to_string(),
        (PulseFmt::Single, Some(b)) => (a + b).div_ceil(2).to_string(),
        (PulseFmt::Range, None) => format!("{}-{}", a.saturating_sub(5), a + 5),
        (PulseFmt::Range, Some(b)) => format!("{a}-{b}"),
    })
}
static RE_ICD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z]\d{2}(\.[0-9A-Z]{1,4})?$").unwrap());

/// Chuẩn hoá và kiểm tra giá trị một ô theo cột template (luật B1, D1, D2, E1-E11, G1).
/// Trả về giá trị đã chuẩn hoá theo template và các vấn đề tìm thấy (giá trị báo lỗi là `raw`).
/// Vấn đề có `fixed = true` đã được chuẩn hoá trong giá trị trả về.
pub fn cell(col: &Column, raw: &str) -> (String, Vec<Found>) {
    let mut out = Vec::new();
    let mut v = clean_spaces(raw);
    if v != raw {
        out.push(fixed(col, "G1", raw, &v, "Khoảng trắng thừa / ký tự ẩn / xuống dòng"));
    }
    if v.is_empty() {
        return (v, out);
    }
    match kind(col) {
        Kind::Text => {}
        Kind::UpperName => {
            let u = nfc_lower(&v).to_uppercase();
            if u != v {
                out.push(fixed(col, "E3", raw, &u, "Họ tên phải viết IN HOA"));
                v = u;
            }
        }
        Kind::Cccd => {
            let c: String = v.chars().filter(|c| !c.is_whitespace()).collect();
            let c = c.strip_suffix(".0").unwrap_or(&c).to_string();
            if is_digits(&c) && c.len() == 11 {
                let p = format!("0{c}");
                out.push(fixed(col, "B1", raw, &p, "Số CCCD bị mất số 0 đầu"));
                v = p;
            } else if c != v {
                out.push(fixed(col, "G1", raw, &c, "Số CCCD có khoảng trắng / định dạng số"));
                v = c;
            }
            if !(is_digits(&v) && (v.len() == 12 || v.len() == 9)) {
                out.push(found(col, "E4", raw, "Số CCCD/định danh không đủ 12 số (hoặc 9 số CMND)"));
            }
        }
        Kind::Date => match parse_date(&v) {
            Some((d, _)) => {
                let f = d.format(D_FMT).to_string();
                if f != v {
                    out.push(fixed(col, "E2", raw, &f, "Ngày phải theo định dạng DD/MM/YYYY"));
                    v = f;
                }
            }
            None => out.push(found(col, "E2", raw, "Ngày không đúng định dạng DD/MM/YYYY")),
        },
        Kind::DateTime => match parse_date(&v) {
            Some((d, Some(t))) => {
                let f = d.and_time(t).format(DT_FMT).to_string();
                if f != v {
                    out.push(fixed(col, "E1", raw, &f, "Ngày giờ phải theo định dạng HH:mm DD/MM/YYYY"));
                    v = f;
                }
            }
            Some((_, None)) => out.push(found(col, "E1", raw, "Thiếu giờ: phải theo định dạng HH:mm DD/MM/YYYY")),
            None => out.push(found(col, "E1", raw, "Ngày giờ không đúng định dạng HH:mm DD/MM/YYYY")),
        },
        Kind::Phone => {
            let mut d: String = v.chars().filter(|c| !matches!(c, ' ' | '.' | '-' | '(' | ')')).collect();
            if let Some(r) = d.strip_prefix("+84") {
                d = format!("0{r}");
            } else if d.len() == 11 && d.starts_with("84") && is_digits(&d) {
                d = format!("0{}", &d[2..]);
            }
            if is_digits(&d) && d.len() == 9 && !d.starts_with('0') {
                d = format!("0{d}");
            }
            if is_digits(&d) && d.len() == 10 && d.starts_with('0') {
                if d != v {
                    out.push(fixed(col, "E5", raw, &d, "Số điện thoại phải gồm 10 số, bắt đầu bằng 0"));
                    v = d;
                }
            } else {
                out.push(found(col, "E5", raw, "Số điện thoại phải gồm 10 số, bắt đầu bằng 0"));
            }
        }
        Kind::Number(sep) => match RE_NUM.captures(&v) {
            None => out.push(found(col, "E7", raw, "Phải là số (không kèm chữ / đơn vị)")),
            Some(c) => {
                if let (Some(s), Some(frac)) = (c.get(2), c.get(3)) {
                    if col.hint.to_uppercase().contains("2 CHỮ SỐ SAU DẤU THẬP PHÂN") && frac.as_str().len() > 2 {
                        out.push(found(col, "E6", raw, "Tối đa 2 chữ số sau dấu thập phân"));
                    }
                    if s.as_str() != sep.ch().to_string() {
                        let f = format!("{}{}{}", &c[1], sep.ch(), frac.as_str());
                        out.push(fixed(col, "E6", raw, &f, &format!("Dấu thập phân phải là \"{}\" theo template", sep.ch())));
                        v = f;
                    }
                }
            }
        },
        Kind::BloodPressure => {
            let c: String = v.chars().filter(|c| !c.is_whitespace()).collect();
            if RE_BP.is_match(&c) {
                if c != v {
                    out.push(fixed(col, "E8", raw, &c, "Huyết áp phải theo dạng số/số"));
                    v = c;
                }
            } else {
                out.push(found(col, "E8", raw, "Huyết áp phải theo dạng số/số, ví dụ 120/80"));
            }
        }
        Kind::Pulse => {
            // Mạch theo định dạng người dùng chọn: một số (80) hoặc "số-số" (75-85).
            let f = pulse_fmt();
            let what = match f {
                PulseFmt::Single => "Mạch phải là một số (lần/phút), ví dụ 80",
                PulseFmt::Range => "Mạch phải theo dạng số-số (lần/phút), ví dụ 75-85",
            };
            match pulse(&v, f) {
                Some(c) => {
                    if c != v {
                        out.push(fixed(col, "E9", raw, &c, what));
                        v = c;
                    }
                }
                None => out.push(found(col, "E9", raw, what)),
            }
        }
        k @ (Kind::ProvinceCode | Kind::WardCode) => {
            let (n, what) = if k == Kind::ProvinceCode { (2, "Mã tỉnh phải gồm 2 chữ số") } else { (5, "Mã xã phải gồm 5 chữ số") };
            if is_digits(&v) && v.len() < n {
                let p = format!("{v:0>n$}");
                out.push(fixed(col, "B1", raw, &p, "Mã bị mất số 0 đầu"));
                v = p;
            } else if !(is_digits(&v) && v.len() == n) {
                out.push(found(col, "E10", raw, what));
            }
        }
        Kind::Icd => {
            let codes: Vec<String> =
                v.split(|c: char| c == ';' || c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(|s| s.to_uppercase()).collect();
            if !codes.is_empty() && codes.iter().all(|c| RE_ICD.is_match(c)) {
                let j = codes.join(";");
                if j != v {
                    out.push(fixed(col, "E11", raw, &j, "Mã ICD-10 phải viết hoa, phân cách bằng dấu ;"));
                    v = j;
                }
            } else {
                out.push(found(col, "E11", raw, "Mã ICD-10 sai dạng (ví dụ J00;K29.7)"));
            }
        }
        Kind::List => {
            let list = col.list.as_ref().expect("cột danh mục");
            match list.resolve(&v) {
                Some(x) => {
                    if x != v {
                        out.push(fixed(col, "D2", raw, &x, "Giá trị danh mục sai chính tả / nhập bằng mã"));
                        v = x;
                    }
                }
                None => {
                    let mut sample: Vec<&str> = list.items.iter().take(6).map(|s| s.as_str()).collect();
                    if list.items.len() > 6 {
                        sample.push("...");
                    }
                    out.push(found(col, "D1", raw, format!("Giá trị không có trong danh mục ({})", sample.join(", "))));
                }
            }
        }
    }
    (v, out)
}

/// Kiểm tra một dòng đã ở dạng cột template: trường bắt buộc, tuổi theo nhóm,
/// người giám hộ/đi cùng trùng người khám, địa chỉ nghi nhập nhầm.
/// `exam` = ngày khám (để tính tuổi).
pub fn row(tpl: &Template, out: &[String], exam: Option<NaiveDate>) -> Vec<Found> {
    let mut res = Vec::new();
    let col_of = |code: &str| tpl.col_by_code(code);

    // Trường bắt buộc (NGAY_VAO được báo riêng khi xếp lịch)
    for col in &tpl.columns {
        if col.required && col.code != "NGAY_VAO" && out[col.idx].trim().is_empty() {
            res.push(found(col, "C1", "", format!("Thiếu trường bắt buộc: {}", col.title.trim_end_matches('*').trim())));
        }
    }

    // Tuổi so với nhóm template
    if let (Some(c), Some(exam)) = (col_of("NGAY_SINH"), exam) {
        if let Some((b, _)) = parse_date(&out[c.idx]) {
            let age = age_at(b, exam);
            if b <= exam && !tpl.group.age_ok(age) {
                res.push(found(
                    c,
                    "F6",
                    &out[c.idx],
                    format!(
                        "{age} tuổi tại ngày khám - không thuộc nhóm \"{}\" (đúng nhóm: {})",
                        tpl.group.label(),
                        Group::for_age(age).label()
                    ),
                ));
            }
        }
    }

    // Người giám hộ / đi cùng trùng chính người khám
    for (a, b, what) in [
        ("HO_TEN", "NGUOI_GIAM_HO", "Tên người giám hộ trùng tên người khám"),
        ("HO_TEN", "HO_TEN_NGUOI_DI_CUNG", "Tên người đi cùng trùng tên trẻ"),
        ("SO_CCCD", "SO_CCCD_NGH", "CCCD người giám hộ trùng CCCD người khám"),
        ("SO_CCCD", "SO_CCCD_NGUOI_DI_CUNG", "CCCD người đi cùng trùng CCCD của trẻ"),
    ] {
        if let (Some(ca), Some(cb)) = (col_of(a), col_of(b)) {
            if !out[ca.idx].is_empty() && nfc_lower(&out[ca.idx]) == nfc_lower(&out[cb.idx]) {
                res.push(found(cb, "F10", &out[cb.idx], what));
            }
        }
    }

    // Địa chỉ nghi lỗi (giống mã đối tượng, ví dụ "1 - ABC; 2")
    if let Some(c) = col_of("DIA_CHI") {
        let re = regex::Regex::new(r"^\s*\d+\s*-\s*.+;\s*\d+\s*$").unwrap();
        if re.is_match(&out[c.idx]) {
            res.push(found(c, "F10", &out[c.idx], "Địa chỉ có vẻ bị nhập nhầm (giống mã đối tượng)"));
        }
    }
    logic(tpl, out, exam, &mut res);
    res
}

/// Số theo dấu thập phân bất kỳ ("23,44" hoặc "23.44").
fn num(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse().ok()
}

/// Cặp số "a<sep>b" (huyết áp 120/80, mạch 60-80).
fn pair(s: &str, sep: char) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(sep)?;
    Some((num(a)?, num(b)?))
}

fn datetime(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s.trim(), DT_FMT).ok()
}

/// (cột câu hỏi, câu trả lời cần chi tiết, các cột chi tiết - chỉ cần một cột có dữ liệu)
const DETAIL_PAIRS: &[(&str, &str, &[&str])] = &[
    ("TSGD_MAC_BENH", "Có", &["TSGD_MA_BENH"]),
    ("TSBT_MAC_BENH", "Có", &["TSBT_MA_BENH"]),
    ("TSBT_DANG_DIEU_TRI_BENH", "Có", &["BENH_DANG_DIEU_TRI", "TSBT_MA_BENH"]),
    ("TSBT_BENH_KHAC", "Có", &["TSBT_MA_BENH_KHAC"]),
    ("SAN_KHOA", "Không", &["SAN_KHOA_KHONG_BT"]),
    ("TIEM_CHUNG_CAC_LOAI_KHAC", "Được tiêm", &["TIEM_CHUNG_VAC_XIN_KHAC"]),
    ("VAN_DE_SUC_KHOE", "Có", &["GHI_RO_VAN_DE_SUC_KHOE"]),
];

/// Khoảng hợp lý của chỉ số đơn (cột, min, max).
const RANGES: &[(&str, f64, f64)] = &[("CHIEU_CAO", 30.0, 250.0), ("CAN_NANG", 1.0, 300.0), ("NHIET_DO", 34.0, 43.0)];

/// Luật logic giữa các trường (F1-F4, F7-F9) của một dòng.
fn logic(tpl: &Template, out: &[String], exam: Option<NaiveDate>, res: &mut Vec<Found>) {
    let get = |code: &str| tpl.col_by_code(code).map(|c| (c, out[c.idx].trim()));
    let mut fix = |col: &Column, rule: &'static str, val: &str, msg: String, to: Option<String>| {
        res.push(Found { fix: to, ..found(col, rule, val, msg) });
    };

    // F1: tỉnh / xã khớp danh mục
    let mut tinh = None;
    if let (Some((_, name)), Some((cc, code))) = (get("TINH_CU_TRU"), get("MATINH_CU_TRU")) {
        if let Some((pc, _)) = tpl.provinces.iter().find(|p| !name.is_empty() && tone_key(&p.1) == tone_key(name)) {
            tinh = Some(pc.clone());
            if !code.is_empty() && code != pc {
                fix(cc, "F1", code, format!("Mã tỉnh không khớp tỉnh \"{name}\" - đúng là \"{pc}\""), Some(pc.clone()));
            }
        }
    }
    if let (Some(tc), Some((xc, name)), Some((mc, code))) = (tinh, get("XA_CU_TRU"), get("MAXA_CU_TRU")) {
        if !name.is_empty() {
            let key = tone_key(name);
            match tpl.wards.iter().find(|w| w.0 == tc && tone_key(&w.2) == key) {
                Some((_, wc, _)) => {
                    if !code.is_empty() && code != wc {
                        fix(mc, "F1", code, format!("Mã xã không khớp xã \"{name}\" - đúng là \"{wc}\""), Some(wc.clone()));
                    }
                }
                None if tpl.wards.iter().any(|w| tone_key(&w.2) == key) => {
                    fix(xc, "F1", name, format!("Xã \"{name}\" không thuộc tỉnh đã chọn"), None);
                }
                None => {}
            }
        }
    }

    // F2: ID bác sĩ khớp bác sĩ kết luận
    if let (Some((_, name)), Some((ic, id))) = (get("BAC_SI_KET_LUAN"), get("ID_BAC_SI_KET_LUAN")) {
        if let Some((did, _)) = tpl.doctors.iter().find(|d| !name.is_empty() && tone_key(&d.1) == tone_key(name)) {
            if id != did {
                fix(ic, "F2", id, format!("ID bác sĩ không khớp \"{name}\" - đúng là \"{did}\""), Some(did.clone()));
            }
        }
    }

    // F3: ngày sinh / ngày cấp CCCD so với ngày khám
    let birth = get("NGAY_SINH").and_then(|(c, v)| parse_date(v).map(|(d, _)| (c, v, d)));
    if let (Some((c, v, b)), Some(e)) = (birth, exam) {
        if b > e {
            fix(c, "F3", v, "Ngày sinh sau ngày khám".into(), None);
        }
    }
    if let Some((c, v, d)) = get("NGAYCAP_CCCD").and_then(|(c, v)| parse_date(v).map(|(d, _)| (c, v, d))) {
        if birth.is_some_and(|(_, _, b)| d < b && exam.is_none_or(|e| b <= e)) {
            fix(c, "F3", v, "Ngày cấp CCCD trước ngày sinh".into(), None);
        } else if exam.is_some_and(|e| d > e) {
            fix(c, "F3", v, "Ngày cấp CCCD sau ngày khám".into(), None);
        }
    }

    // F4: giờ kết thúc sau giờ khám
    if let (Some(s), Some((ec, ev))) = (get("NGAY_VAO").and_then(|(_, v)| datetime(v)), get("THOI_GIAN_KET_THUC_KHAM")) {
        if let Some(end) = datetime(ev) {
            if end <= s {
                fix(ec, "F4", ev, "Giờ kết thúc khám không sau giờ khám".into(), None);
            }
        }
    }

    // F7: trả lời "Có" thì phải ghi chi tiết
    for (q, ans, details) in DETAIL_PAIRS {
        let Some((_, v)) = get(q) else { continue };
        if v.is_empty() || tone_key(v) != tone_key(ans) {
            continue;
        }
        let cols: Vec<_> = details.iter().filter_map(|d| get(d)).collect();
        if let Some((dc, _)) = cols.first() {
            if cols.iter().all(|(_, dv)| dv.is_empty()) {
                fix(dc, "F7", "", format!("Đã chọn \"{v}\" nhưng bỏ trống \"{}\"", field_name(dc)), None);
            }
        }
    }

    // F8: BMI khớp cân nặng / chiều cao
    if let (Some((bc, bv)), Some((_, w)), Some((_, h))) = (get("CHI_SO_BMI"), get("CAN_NANG"), get("CHIEU_CAO")) {
        if let (Some(b), Some(w), Some(h)) = (num(bv), num(w), num(h)) {
            if h > 0.0 {
                let calc = w / (h / 100.0).powi(2);
                if (b - calc).abs() > 0.5 {
                    fix(bc, "F8", bv, format!("BMI {bv} lệch so với cân nặng / chiều cao (tính được {calc:.2})"), None);
                }
            }
        }
    }

    // F9: chỉ số ngoài khoảng hợp lý
    for (code, lo, hi) in RANGES {
        if let Some((c, v)) = get(code) {
            if num(v).is_some_and(|x| x < *lo || x > *hi) {
                fix(c, "F9", v, format!("Giá trị {v} ngoài khoảng hợp lý {lo}-{hi}"), None);
            }
        }
    }
    if let Some((c, v)) = get("HUYET_AP") {
        if pair(v, '/').is_some_and(|(s, d)| !(50.0..=260.0).contains(&s) || !(30.0..=160.0).contains(&d)) {
            fix(c, "F9", v, format!("Huyết áp {v} ngoài khoảng hợp lý (50-260 / 30-160)"), None);
        }
    }
    if let Some((c, v)) = get("MACH") {
        let bad = |x: u32| !(30..=220).contains(&x);
        if pulse_parts(v).is_some_and(|(a, b)| bad(a) || b.is_some_and(bad)) {
            fix(c, "F9", v, format!("Mạch {v} ngoài khoảng hợp lý 30-220"), None);
        }
    }
}

/// F5: số ca khám trùng giờ vượt số bàn khám. Trả về (chỉ số dòng, vấn đề) cho từng ca vượt.
#[allow(dead_code)] // dùng khi kiểm tra cả file (T7)
pub fn overlaps(tpl: &Template, rows: &[Vec<String>], lanes: u32) -> Vec<(usize, Found)> {
    let (Some(sc), Some(ec)) = (tpl.col_by_code("NGAY_VAO"), tpl.col_by_code("THOI_GIAN_KET_THUC_KHAM")) else {
        return Vec::new();
    };
    let mut iv: Vec<(NaiveDateTime, NaiveDateTime, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some((datetime(&r[sc.idx])?, datetime(&r[ec.idx])?, i)))
        .filter(|(s, e, _)| e > s)
        .collect();
    iv.sort();
    let mut active: Vec<NaiveDateTime> = Vec::new();
    let mut res = Vec::new();
    for (s, e, i) in iv {
        active.retain(|end| *end > s);
        if active.len() >= lanes.max(1) as usize {
            res.push((i, found(sc, "F5", &rows[i][sc.idx], format!("Quá {lanes} ca khám cùng lúc (vượt số bàn khám)"))));
        } else {
            active.push(e);
        }
    }
    res
}

/// Thời lượng ca mặc định khi file không có ca nào hợp lệ để tham khảo (phút)
pub const DEFAULT_EXAM_MINUTES: i64 = 4;

/// Thời lượng ca tiêu biểu của file: trung vị (kết thúc - bắt đầu) của các dòng hợp lệ, 1-240 phút.
fn typical_minutes(rows: &[Vec<String>], sc: usize, ec: usize) -> i64 {
    let mut d: Vec<i64> = rows
        .iter()
        .filter_map(|r| Some((datetime(&r[ec])? - datetime(&r[sc])?).num_minutes()))
        .filter(|m| (1..=240).contains(m))
        .collect();
    d.sort_unstable();
    d.get(d.len() / 2).copied().unwrap_or(DEFAULT_EXAM_MINUTES)
}

/// Giờ trong chuỗi ("07:05", "7h05", "7.05", "07:05:00 20-11-26"...).
fn time_in(s: &str) -> Option<chrono::NaiveTime> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\D)(\d{1,2})\s*[:hHgG.]\s*(\d{2})(?:\D|$)").unwrap());
    let c = RE.captures(s)?;
    chrono::NaiveTime::from_hms_opt(c[1].parse().ok()?, c[2].parse().ok()?, 0)
}

/// Giờ kết thúc sai định dạng nhưng còn đọc được giờ ("07:05", "7h05"): giờ đó + ngày khám,
/// nếu sau giờ khám và cách không quá 240 phút.
pub fn end_by_time(raw: &str, start: NaiveDateTime) -> Option<NaiveDateTime> {
    time_in(raw).map(|t| start.date().and_time(t)).filter(|e| *e > start && (*e - start).num_minutes() <= 240)
}

/// E1 / F4 của THOI_GIAN_KET_THUC_KHAM: giờ kết thúc sai định dạng hoặc không sau giờ khám
/// -> đề xuất giờ đúng dựa vào giờ khám (NGAY_VAO) của chính dòng đó:
/// - còn đọc được giờ (ví dụ "07:05", "7h05") và giờ đó sau giờ khám, cách không quá 240 phút: lấy giờ đó, ngày khám;
/// - không thì: giờ khám + thời lượng ca tiêu biểu của file.
/// Trả về (chỉ số dòng, luật, giá trị đề xuất). Dòng thiếu / sai giờ khám hoặc ô kết thúc trống thì bỏ qua.
pub fn end_time_fixes(tpl: &Template, rows: &[Vec<String>]) -> Vec<(usize, &'static str, String)> {
    let (Some(sc), Some(ec)) = (tpl.col_by_code("NGAY_VAO"), tpl.col_by_code("THOI_GIAN_KET_THUC_KHAM")) else {
        return Vec::new();
    };
    let (sc, ec) = (sc.idx, ec.idx);
    let dur = chrono::Duration::minutes(typical_minutes(rows, sc, ec));
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let (Some(start), raw) = (datetime(&r[sc]), r[ec].trim()) else { continue };
        if raw.is_empty() {
            continue;
        }
        let rule = match datetime(raw) {
            Some(end) if end > start => continue,
            Some(_) => "F4",
            None => "E1",
        };
        let by_time = if rule == "E1" { end_by_time(raw, start) } else { None };
        let end = by_time.unwrap_or(start + dur);
        out.push((i, rule, end.format(DT_FMT).to_string()));
    }
    out
}

/// Một dòng có CCCD trùng với các dòng khác trong file.
#[derive(Debug, Clone, PartialEq)]
pub struct Duplicate {
    pub row: usize,
    pub col: usize,
    pub value: String,
    /// chỉ số các dòng khác có cùng CCCD
    pub others: Vec<usize>,
}

/// CCCD trùng trong file, theo thứ tự giá trị CCCD rồi thứ tự dòng.
pub fn duplicate_cccd(tpl: &Template, rows: &[Vec<String>]) -> Vec<Duplicate> {
    let Some(c) = tpl.col_by_code("SO_CCCD").map(|c| c.idx) else { return Vec::new() };
    let mut seen: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        if !r[c].is_empty() {
            seen.entry(r[c].as_str()).or_default().push(i);
        }
    }
    let mut res = Vec::new();
    for (v, idxs) in seen {
        if idxs.len() > 1 {
            for &i in &idxs {
                res.push(Duplicate { row: i, col: c, value: v.to_string(), others: idxs.iter().copied().filter(|&j| j != i).collect() });
            }
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::Level;
    use crate::template::{Group, Template};
    use crate::testutil::tpl;
    use chrono::NaiveDate;

    fn t() -> &'static Template {
        tpl(Group::Tu6Den18)
    }

    fn col(code: &str) -> &'static crate::template::Column {
        t().col_by_code(code).unwrap()
    }

    /// Một dòng (theo cột template) có đủ trường bắt buộc
    fn full_row() -> Vec<String> {
        let mut r = vec!["x".to_string(); t().columns.len()];
        r[col("NGAY_SINH").idx] = "15/03/2015".into();
        r[col("SO_CCCD").idx] = "012345678901".into();
        r[col("HO_TEN").idx] = "NGUYỄN VĂN A".into();
        r[col("NGUOI_GIAM_HO").idx] = "TRẦN THỊ B".into();
        r[col("SO_CCCD_NGH").idx] = "012345678999".into();
        r[col("DIA_CHI").idx] = "Số 1 ngõ 2".into();
        r
    }

    fn exam() -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(2026, 11, 20)
    }

    #[test]
    fn cell_pads_cccd_with_11_digits() {
        let (v, found) = cell(col("SO_CCCD"), "12345678901");
        assert_eq!(v, "012345678901");
        assert_eq!(found.len(), 1);
        assert!(found[0].fixed && found[0].rule == "B1", "{found:?}");
    }

    #[test]
    fn cell_reports_cccd_with_wrong_length() {
        let (_, found) = cell(col("SO_CCCD"), "12345");
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].rule, found[0].level), ("E4", Level::Loi));
        assert_eq!(found[0].msg, "Số CCCD/định danh không đủ 12 số (hoặc 9 số CMND)");
    }

    #[test]
    fn cell_formats_date_and_reports_invalid_date() {
        assert_eq!(cell(col("NGAY_SINH"), "2015-03-15").0, "15/03/2015");
        let (_, found) = cell(col("NGAY_SINH"), "31/02/2015");
        assert_eq!(found[0].msg, "Ngày không đúng định dạng DD/MM/YYYY");
    }

    #[test]
    fn cell_upper_cases_names() {
        assert_eq!(cell(col("HO_TEN"), "nguyễn văn a").0, "NGUYỄN VĂN A");
    }

    #[test]
    fn cell_resolves_catalog_value_and_reports_unknown() {
        assert_eq!(cell(col("GIOI_TINH"), "nam").0, "Nam");
        let (_, found) = cell(col("GIOI_TINH"), "xyz");
        assert!(found[0].msg.starts_with("Giá trị không có trong danh mục"));
    }

    #[test]
    fn row_without_problems_reports_nothing() {
        assert!(row(t(), &full_row(), exam()).is_empty());
    }

    #[test]
    fn row_reports_missing_required_field_but_not_ngay_vao() {
        let mut r = full_row();
        r[col("HO_TEN").idx].clear();
        r[col("NGAY_VAO").idx].clear();
        let found = row(t(), &r, exam());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].field, "HO_TEN");
        assert!(found[0].msg.starts_with("Thiếu trường bắt buộc"));
    }

    #[test]
    fn row_reports_age_outside_template_group() {
        let mut r = full_row();
        r[col("NGAY_SINH").idx] = "01/01/2000".into();
        let found = row(t(), &r, exam());
        assert!(found.iter().any(|f| f.field == "NGAY_SINH" && f.msg.contains("không thuộc nhóm")), "{found:?}");
    }

    #[test]
    fn row_reports_guardian_equal_to_patient() {
        let mut r = full_row();
        r[col("SO_CCCD_NGH").idx] = r[col("SO_CCCD").idx].clone();
        let found = row(t(), &r, exam());
        assert!(found.iter().any(|f| f.msg == "CCCD người giám hộ trùng CCCD người khám"), "{found:?}");
    }

    #[test]
    fn duplicate_cccd_reports_each_row_with_the_others() {
        let rows = vec![full_row(), full_row(), {
            let mut r = full_row();
            r[col("SO_CCCD").idx] = "099999999999".into();
            r
        }];
        let d = duplicate_cccd(t(), &rows);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].row, d[0].others.clone()), (0, vec![1]));
        assert_eq!((d[1].row, d[1].others.clone()), (1, vec![0]));
    }

    // ---- Bảng luật / mức ----

    #[test]
    fn rule_table_ids_are_unique() {
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    #[test]
    fn rule_levels_follow_the_plan() {
        for id in ["A1", "B1", "C1", "D1", "E1", "E2", "E4", "G1"] {
            assert_eq!(level_of(id), Level::Loi, "{id}");
        }
        for id in ["F5", "F6", "F10"] {
            assert_eq!(level_of(id), Level::CanhBao, "{id}");
        }
        assert_eq!(level_of("I1"), Level::ThongTin);
    }

    #[test]
    fn cell_date_and_catalog_problems_are_blocking_errors() {
        let (_, f) = cell(col("NGAY_SINH"), "31/02/2015");
        assert_eq!((f[0].rule, f[0].level), ("E2", Level::Loi));
        let (_, f) = cell(col("GIOI_TINH"), "xyz");
        assert_eq!((f[0].rule, f[0].level), ("D1", Level::Loi));
    }

    #[test]
    fn missing_required_field_is_blocking_error_c1() {
        let mut r = full_row();
        r[col("HO_TEN").idx].clear();
        let f = row(t(), &r, exam());
        assert_eq!((f[0].rule, f[0].level), ("C1", Level::Loi));
    }

    #[test]
    fn age_group_and_guardian_problems_are_warnings() {
        let mut r = full_row();
        r[col("NGAY_SINH").idx] = "01/01/2000".into();
        r[col("SO_CCCD_NGH").idx] = r[col("SO_CCCD").idx].clone();
        let f = row(t(), &r, exam());
        let age = f.iter().find(|x| x.field == "NGAY_SINH").unwrap();
        assert_eq!((age.rule, age.level), ("F6", Level::CanhBao));
        let g = f.iter().find(|x| x.field == "SO_CCCD_NGH").unwrap();
        assert_eq!((g.rule, g.level), ("F10", Level::CanhBao));
    }

    // ---- Luật định dạng E / vệ sinh G (T4) ----

    /// Kết quả kiểm tra một ô: (giá trị sau chuẩn hoá, [(luật, đã sửa?)])
    fn chk(code: &str, raw: &str) -> (String, Vec<(&'static str, bool)>) {
        let (v, f) = cell(col(code), raw);
        (v, f.iter().map(|x| (x.rule, x.fixed)).collect())
    }

    fn ok(code: &str, raw: &str) {
        let (v, f) = chk(code, raw);
        assert!(f.is_empty(), "{code} '{raw}' lẽ ra hợp lệ: {f:?}");
        assert_eq!(v, raw);
    }

    fn fixed(code: &str, raw: &str, rule: &str, want: &str) {
        let (v, f) = chk(code, raw);
        assert_eq!(f, vec![(rule_id(rule), true)], "{code} '{raw}'");
        assert_eq!(v, want, "{code} '{raw}'");
    }

    fn error(code: &str, raw: &str, rule: &str) {
        let (_, f) = chk(code, raw);
        assert!(f.contains(&(rule_id(rule), false)), "{code} '{raw}' lẽ ra lỗi {rule}: {f:?}");
    }

    fn rule_id(id: &str) -> &'static str {
        super::rule(id).id
    }

    #[test]
    fn e1_exam_datetime_must_be_hh_mm_dd_mm_yyyy() {
        ok("NGAY_VAO", "15:20 31/03/2017");
        fixed("NGAY_VAO", "31/03/2017 15:20", "E1", "15:20 31/03/2017");
        error("NGAY_VAO", "31/03/2017", "E1");
        error("NGAY_VAO", "abc", "E1");
    }

    #[test]
    fn e2_date_must_be_dd_mm_yyyy() {
        ok("NGAY_SINH", "15/03/2015");
        fixed("NGAY_SINH", "2015-03-15", "E2", "15/03/2015");
        error("NGAY_SINH", "31/02/2015", "E2");
    }

    #[test]
    fn e3_names_must_be_upper_case() {
        ok("HO_TEN", "NGUYỄN VĂN A");
        fixed("HO_TEN", "Nguyễn Văn A", "E3", "NGUYỄN VĂN A");
    }

    #[test]
    fn e5_phone_must_be_10_digits_starting_with_0() {
        ok("DIEN_THOAI", "0977889123");
        fixed("DIEN_THOAI", "0977.889.123", "E5", "0977889123");
        fixed("DIEN_THOAI", "977889123", "E5", "0977889123");
        fixed("DIEN_THOAI", "+84977889123", "E5", "0977889123");
        error("DIEN_THOAI", "12345", "E5");
    }

    #[test]
    fn e6_decimal_separator_follows_each_template_column() {
        ok("CHIEU_CAO", "160.5");
        fixed("CHIEU_CAO", "160,5", "E6", "160.5");
        error("CHIEU_CAO", "160.555", "E6");
        ok("CHI_SO_BMI", "23,43");
        fixed("CHI_SO_BMI", "23.43", "E6", "23,43");
    }

    #[test]
    fn e7_number_columns_reject_text() {
        ok("CAN_NANG", "60");
        error("CAN_NANG", "sáu mươi", "E7");
        error("CAN_NANG", "60kg", "E7");
    }

    #[test]
    fn e8_blood_pressure_must_be_number_slash_number() {
        ok("HUYET_AP", "120/80");
        fixed("HUYET_AP", "120 / 80", "E8", "120/80");
        error("HUYET_AP", "120", "E8");
    }

    #[test]
    fn e9_single_pulse_must_be_one_number() {
        set_pulse_fmt(PulseFmt::Single);
        ok("MACH", "80");
        ok("MACH", "100");
        fixed("MACH", "80.0", "E9", "80");
        fixed("MACH", "80 l/p", "E9", "80");
        fixed("MACH", "80 lần/phút", "E9", "80");
        error("MACH", "nhanh", "E9");
        error("MACH", "80.5", "E9");
        error("MACH", "1000", "E9");
    }

    #[test]
    fn e9_single_pulse_range_becomes_its_middle() {
        set_pulse_fmt(PulseFmt::Single);
        // file do bản 0.2.x ghi "75 - 85" (từ 80 ±5) -> lấy lại 80
        fixed("MACH", "75 - 85", "E9", "80");
        fixed("MACH", "60-80", "E9", "70");
        fixed("MACH", "60 – 81", "E9", "71");
        error("MACH", "60-", "E9");
    }

    #[test]
    fn e9_range_pulse_is_number_dash_number() {
        set_pulse_fmt(PulseFmt::Range);
        ok("MACH", "75-85");
        ok("MACH", "60-80");
        fixed("MACH", "80", "E9", "75-85");
        fixed("MACH", "100", "E9", "95-105");
        fixed("MACH", "80.0", "E9", "75-85");
        fixed("MACH", "80 l/p", "E9", "75-85");
        fixed("MACH", "75 - 85", "E9", "75-85");
        fixed("MACH", "60 – 80 lần/phút", "E9", "60-80");
        fixed("MACH", "85-75", "E9", "75-85");
        error("MACH", "nhanh", "E9");
        error("MACH", "60-", "E9");
        error("MACH", "80.5", "E9");
    }

    #[test]
    fn range_is_the_default_pulse_format() {
        assert_eq!(pulse_fmt(), PulseFmt::Range);
    }

    #[test]
    fn e10_province_and_ward_codes_keep_leading_zeros() {
        ok("MATINH_CU_TRU", "01");
        fixed("MATINH_CU_TRU", "1", "B1", "01");
        error("MATINH_CU_TRU", "001", "E10");
        ok("MAXA_CU_TRU", "00167");
        fixed("MAXA_CU_TRU", "167", "B1", "00167");
        error("MAXA_CU_TRU", "abc", "E10");
    }

    #[test]
    fn e11_icd10_codes_separated_by_semicolon() {
        ok("KET_LUAN_BENH", "J00;K29.7");
        fixed("KET_LUAN_BENH", "j00, k29.7", "E11", "J00;K29.7");
        error("KET_LUAN_BENH", "viêm họng", "E11");
    }

    #[test]
    fn g1_extra_spaces_hidden_chars_and_newlines_are_cleaned() {
        fixed("DIA_CHI", "Số 1  ngõ 2\n", "G1", "Số 1 ngõ 2");
        fixed("DIA_CHI", "Số\u{00A0}1\u{200B}", "G1", "Số 1");
        ok("DIA_CHI", "Số 1 ngõ 2");
    }

    #[test]
    fn catalog_value_typed_differently_is_fixed_d2() {
        fixed("GIOI_TINH", "nam", "D2", "Nam");
    }

    // ---- Luật logic giữa các trường F (T5) ----

    fn valid_row() -> Vec<String> {
        crate::testutil::valid_row()
    }

    fn with_v(mut r: Vec<String>, code: &str, v: &str) -> Vec<String> {
        r[col(code).idx] = v.to_string();
        r
    }

    /// Các vấn đề theo luật `rule` của một dòng: (trường, đề xuất sửa)
    #[test]
    fn end_time_suggested_from_exam_time() {
        let end = |v: &str| with_v(valid_row(), "THOI_GIAN_KET_THUC_KHAM", v);
        let rows = vec![
            valid_row(),                                                         // 07:00-07:05: ca tiêu biểu 5 phút
            end("7h12"),                                                         // còn đọc được giờ -> 07:12
            end("20/11/2026"),                                                   // thiếu giờ -> 07:00 + 5
            end("abc"),                                                          // không đọc được -> 07:00 + 5
            end("06:59 20/11/2026"),                                             // F4: trước giờ khám -> 07:00 + 5
            end("06:30"),                                                        // giờ trước giờ khám -> 07:00 + 5
            end(""),                                                             // trống: không đoán
            with_v(end("xyz"), "NGAY_VAO", "abc"),                               // giờ khám sai: không đoán
        ];
        let s = |x: &str| x.to_string();
        assert_eq!(
            end_time_fixes(t(), &rows),
            vec![
                (1, "E1", s("07:12 20/11/2026")),
                (2, "E1", s("07:05 20/11/2026")),
                (3, "E1", s("07:05 20/11/2026")),
                (4, "F4", s("07:05 20/11/2026")),
                (5, "E1", s("07:05 20/11/2026")),
            ]
        );
        // không có ca hợp lệ nào: dùng thời lượng mặc định
        let one = vec![end("abc")];
        assert_eq!(end_time_fixes(t(), &one)[0].2, format!("07:0{DEFAULT_EXAM_MINUTES} 20/11/2026"));
    }

    fn rule_hits(r: &[String], rule: &str) -> Vec<(String, Option<String>)> {
        row(t(), r, exam()).into_iter().filter(|f| f.rule == rule).map(|f| (f.field, f.fix)).collect()
    }

    #[test]
    fn valid_full_row_has_no_logic_problems() {
        let f: Vec<_> = row(t(), &valid_row(), exam()).into_iter().filter(|f| f.rule != "C1").collect();
        assert!(f.is_empty(), "{f:?}");
    }

    #[test]
    fn f1_province_code_must_match_province_name() {
        let (code, _) = t().provinces[0].clone();
        let r = with_v(valid_row(), "MATINH_CU_TRU", "99");
        assert_eq!(rule_hits(&r, "F1"), vec![("MATINH_CU_TRU".to_string(), Some(code))]);
    }

    #[test]
    fn f1_ward_code_must_match_ward_name() {
        let want = valid_row()[col("MAXA_CU_TRU").idx].clone();
        let r = with_v(valid_row(), "MAXA_CU_TRU", "99999");
        assert_eq!(rule_hits(&r, "F1"), vec![("MAXA_CU_TRU".to_string(), Some(want))]);
    }

    #[test]
    fn f1_ward_from_another_province_cannot_be_fixed_automatically() {
        let (tinh_code, _) = t().provinces[0].clone();
        let other = t().wards.iter().find(|w| w.0 != tinh_code && !t().wards.iter().any(|x| x.0 == tinh_code && x.2 == w.2)).unwrap();
        let r = with_v(valid_row(), "XA_CU_TRU", &other.2);
        assert_eq!(rule_hits(&r, "F1"), vec![("XA_CU_TRU".to_string(), None)]);
    }

    #[test]
    fn f2_doctor_id_must_match_doctor() {
        let (id, _) = t().doctors[0].clone();
        let r = with_v(valid_row(), "ID_BAC_SI_KET_LUAN", "0");
        assert_eq!(rule_hits(&r, "F2"), vec![("ID_BAC_SI_KET_LUAN".to_string(), Some(id))]);
    }

    #[test]
    fn f3_birth_date_after_exam_is_error() {
        let r = with_v(valid_row(), "NGAY_SINH", "01/01/2027");
        assert_eq!(rule_hits(&r, "F3").len(), 1);
    }

    #[test]
    fn f3_cccd_issue_date_must_be_between_birth_and_exam() {
        assert_eq!(rule_hits(&with_v(valid_row(), "NGAYCAP_CCCD", "01/01/2010"), "F3").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "NGAYCAP_CCCD", "01/01/2027"), "F3").len(), 1);
    }

    #[test]
    fn f4_end_time_must_be_after_exam_time() {
        let r = with_v(valid_row(), "THOI_GIAN_KET_THUC_KHAM", "06:59 20/11/2026");
        assert_eq!(rule_hits(&r, "F4").len(), 1);
        let r = with_v(valid_row(), "THOI_GIAN_KET_THUC_KHAM", "07:00 20/11/2026");
        assert_eq!(rule_hits(&r, "F4").len(), 1);
    }

    #[test]
    fn f5_concurrent_exams_beyond_lanes_are_warned() {
        let rows = vec![valid_row(), valid_row(), valid_row()];
        assert_eq!(overlaps(t(), &rows, 3).len(), 0);
        let f = overlaps(t(), &rows, 2);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].0, f[0].1.rule), (2, "F5"));
        let later = with_v(with_v(valid_row(), "NGAY_VAO", "07:05 20/11/2026"), "THOI_GIAN_KET_THUC_KHAM", "07:10 20/11/2026");
        assert_eq!(overlaps(t(), &[valid_row(), later], 1).len(), 0);
    }

    #[test]
    fn f7_answer_yes_requires_detail_field() {
        let r = with_v(valid_row(), "TSGD_MA_BENH", "");
        assert_eq!(rule_hits(&r, "F7"), vec![("TSGD_MA_BENH".to_string(), None)]);
        let r = with_v(with_v(valid_row(), "TSGD_MAC_BENH", "Không"), "TSGD_MA_BENH", "");
        assert!(rule_hits(&r, "F7").is_empty());
    }

    #[test]
    fn f8_bmi_must_match_weight_and_height() {
        let r = with_v(valid_row(), "CHI_SO_BMI", "30");
        assert_eq!(rule_hits(&r, "F8").len(), 1);
    }

    #[test]
    fn f9_vital_signs_outside_plausible_range_are_warned() {
        assert_eq!(rule_hits(&with_v(valid_row(), "CHIEU_CAO", "1600"), "F9").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "HUYET_AP", "300/80"), "F9").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "MACH", "10"), "F9").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "MACH", "10-20"), "F9").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "MACH", "60-300"), "F9").len(), 1);
        assert_eq!(rule_hits(&with_v(valid_row(), "MACH", "75-85"), "F9").len(), 0);
    }
}
