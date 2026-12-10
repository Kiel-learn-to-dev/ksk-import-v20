//! Bộ luật kiểm tra dữ liệu theo cột của template.
//! Dùng chung cho chuyển đổi (convert) và kiểm tra file import.

use crate::convert::{age_at, parse_date, Level};
use crate::normalize::{is_digits, nfc_lower};
use crate::template::{Column, Group, Template};
use chrono::NaiveDate;
use std::collections::BTreeMap;

pub const D_FMT: &str = "%d/%m/%Y";

/// Cột họ tên phải in hoa
const UPPER_FIELDS: &[&str] = &["HO_TEN", "NGUOI_GIAM_HO", "HO_TEN_NGUOI_DI_CUNG"];

/// Một vấn đề tìm thấy, gắn với cột template (chỉ số cột 0-based).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub level: Level,
    pub col: usize,
    pub field: String,
    pub value: String,
    pub msg: String,
}

/// Tên trường để báo lỗi: mã cột, hoặc tiêu đề nếu cột không có mã.
pub fn field_name(col: &Column) -> &str {
    if col.code.is_empty() { &col.title } else { &col.code }
}

fn found(col: &Column, level: Level, value: &str, msg: impl Into<String>) -> Found {
    Found { level, col: col.idx, field: field_name(col).to_string(), value: value.to_string(), msg: msg.into() }
}

/// Chuẩn hoá và kiểm tra giá trị một ô theo cột template: in hoa, CCCD, ngày, danh mục.
/// Trả về giá trị đã chuẩn hoá và các vấn đề (giá trị báo lỗi là `raw`).
pub fn cell(col: &Column, raw: &str) -> (String, Vec<Found>) {
    let mut out = Vec::new();
    let mut v = raw.to_string();
    let code = col.code.as_str();
    if UPPER_FIELDS.contains(&code) {
        v = nfc_lower(&v).to_uppercase();
    }
    if code.starts_with("SO_CCCD") {
        let clean: String = v.chars().filter(|c| !c.is_whitespace()).collect();
        let clean = clean.strip_suffix(".0").unwrap_or(&clean).to_string();
        v = if is_digits(&clean) && clean.len() == 11 { format!("0{clean}") } else { clean };
        if !(is_digits(&v) && (v.len() == 12 || v.len() == 9)) {
            out.push(found(col, Level::CanhBao, raw, "Số CCCD/định danh không đủ 12 số (hoặc 9 số CMND)"));
        }
    }
    let hint_l = col.hint.to_uppercase();
    let is_date = matches!(code, "NGAY_SINH" | "NGAYCAP_CCCD") || (hint_l.contains("DD/MM/YYYY") && !hint_l.contains("HH:MM"));
    if is_date {
        match parse_date(&v) {
            Some((d, _)) => v = d.format(D_FMT).to_string(),
            None => out.push(found(col, Level::CanhBao, raw, "Ngày không đúng định dạng DD/MM/YYYY")),
        }
    }
    if let Some(list) = &col.list {
        match list.resolve(&v) {
            Some(x) => v = x,
            None => {
                let mut sample: Vec<&str> = list.items.iter().take(6).map(|s| s.as_str()).collect();
                if list.items.len() > 6 {
                    sample.push("...");
                }
                out.push(found(col, Level::CanhBao, raw, format!("Giá trị không có trong danh mục ({})", sample.join(", "))));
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
            res.push(found(col, Level::CanhBao, "", format!("Thiếu trường bắt buộc: {}", col.title.trim_end_matches('*').trim())));
        }
    }

    // Tuổi so với nhóm template
    if let (Some(c), Some(exam)) = (col_of("NGAY_SINH"), exam) {
        if let Some((b, _)) = parse_date(&out[c.idx]) {
            let age = age_at(b, exam);
            if !tpl.group.age_ok(age) {
                res.push(found(
                    c,
                    Level::CanhBao,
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
                res.push(found(cb, Level::CanhBao, &out[cb.idx], what));
            }
        }
    }

    // Địa chỉ nghi lỗi (giống mã đối tượng, ví dụ "1 - ABC; 2")
    if let Some(c) = col_of("DIA_CHI") {
        let re = regex::Regex::new(r"^\s*\d+\s*-\s*.+;\s*\d+\s*$").unwrap();
        if re.is_match(&out[c.idx]) {
            res.push(found(c, Level::CanhBao, &out[c.idx], "Địa chỉ có vẻ bị nhập nhầm (giống mã đối tượng)"));
        }
    }
    res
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
        assert!(found.is_empty());
    }

    #[test]
    fn cell_reports_cccd_with_wrong_length() {
        let (_, found) = cell(col("SO_CCCD"), "12345");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].level, Level::CanhBao);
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
}
