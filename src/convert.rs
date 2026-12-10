//! Chuyển dữ liệu nguồn sang cột của template + kiểm tra lỗi.

use crate::normalize::{admin_key, code_key, is_digits, nfc_lower, tone_key};
use crate::source::{title_key, Source};
use crate::template::{Group, Template};
use crate::xlsx::col_letter;
use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interval {
    Fixed(u32),
    Random(u32, u32),
}

#[derive(Debug, Clone)]
pub struct Options {
    pub start: NaiveTime,
    pub interval: Interval,
    /// Số bàn khám chạy song song (mỗi bàn một dòng thời gian riêng)
    pub lanes: u32,
    /// Tên bác sĩ kết luận (đúng như trong danh mục), None = lấy theo file nguồn
    pub doctor: Option<String>,
    pub seed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    CanhBao,
    ThongTin,
}

impl Level {
    pub fn label(&self) -> &'static str {
        match self {
            Level::CanhBao => "Cảnh báo",
            Level::ThongTin => "Thông tin",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Issue {
    pub level: Level,
    pub src_row: Option<usize>,
    pub tt: Option<usize>,
    pub ho_ten: String,
    pub column: String,
    pub field: String,
    pub value: String,
    pub msg: String,
}

#[derive(Debug, Clone)]
pub struct MapEntry {
    pub src_col: String,
    pub src_field: String,
    pub tgt_col: String,
    pub tgt_field: String,
}

#[derive(Debug, Clone)]
pub struct DaySummary {
    pub date: NaiveDate,
    pub count: usize,
    pub first_start: Option<NaiveDateTime>,
    pub last_end: Option<NaiveDateTime>,
    /// số hồ sơ dời từ ngày trước sang (do vượt 23:59)
    pub moved_in: usize,
}

#[derive(Debug, Clone)]
pub struct Output {
    pub rows: Vec<Vec<String>>,
    pub issues: Vec<Issue>,
    pub mapping: Vec<MapEntry>,
    pub days: Vec<DaySummary>,
}

pub const DT_FMT: &str = "%H:%M %d/%m/%Y";
const D_FMT: &str = "%d/%m/%Y";

pub fn parse_date(s: &str) -> Option<(NaiveDate, Option<NaiveTime>)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    for f in ["%H:%M %d/%m/%Y", "%H:%M:%S %d/%m/%Y", "%d/%m/%Y %H:%M", "%d/%m/%Y %H:%M:%S", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%d %H:%M:%S"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, f) {
            return Some((dt.date(), Some(dt.time())));
        }
    }
    for f in ["%d/%m/%Y", "%d-%m-%Y", "%d.%m.%Y", "%Y-%m-%d", "%Y/%m/%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            if d.year() > 1900 {
                return Some((d, None));
            }
        }
    }
    None
}

pub fn age_at(birth: NaiveDate, at: NaiveDate) -> i32 {
    let mut a = at.year() - birth.year();
    if (at.month(), at.day()) < (birth.month(), birth.day()) {
        a -= 1;
    }
    a
}

/// Xếp giờ khám: mỗi ngày bắt đầu từ `start`, mỗi ca cách nhau theo `interval`.
/// Ca nào kết thúc sau 23:59 thì dời sang ngày hôm sau (bắt đầu lại từ `start`),
/// xếp trước các hồ sơ vốn của ngày đó.
pub fn schedule(dates: &[Option<NaiveDate>], opt: &Options) -> (Vec<Option<(NaiveDateTime, NaiveDateTime)>>, Vec<DaySummary>) {
    let mut rng = fastrand::Rng::with_seed(opt.seed);
    let lanes = opt.lanes.max(1) as usize;
    let mut out = vec![None; dates.len()];
    // giữ thứ tự dòng trong cùng một ngày, các ngày theo thứ tự thời gian
    let mut idxs: Vec<usize> = (0..dates.len()).filter(|&i| dates[i].is_some()).collect();
    idxs.sort_by_key(|&i| (dates[i].unwrap(), i));

    let mut days: Vec<DaySummary> = Vec::new();
    let mut cur: Option<NaiveDate> = None;
    let mut clocks: Vec<NaiveDateTime> = Vec::new();
    for i in idxs {
        let d = dates[i].unwrap();
        if cur.is_none_or(|c| d > c) {
            cur = Some(d);
            clocks = vec![d.and_time(opt.start); lanes];
        }
        let mins = match opt.interval {
            Interval::Fixed(n) => n.max(1),
            Interval::Random(a, b) => {
                let (a, b) = (a.min(b).max(1), a.max(b).max(1));
                rng.u32(a..=b)
            }
        };
        let dur = chrono::Duration::minutes(mins as i64);
        let mut lane = (0..lanes).min_by_key(|&l| clocks[l]).unwrap();
        let day = cur.unwrap();
        if clocks[lane] + dur > day.and_hms_opt(23, 59, 0).unwrap() && clocks[lane] > day.and_time(opt.start)
        {
            // hết ngày -> sang ngày hôm sau
            let next = day.succ_opt().unwrap();
            cur = Some(next);
            clocks = vec![next.and_time(opt.start); lanes];
            lane = 0;
        }
        let day = cur.unwrap();
        let s = clocks[lane];
        let e = s + dur;
        clocks[lane] = e;
        out[i] = Some((s, e));
        if days.last().is_none_or(|x| x.date != day) {
            days.push(DaySummary { date: day, count: 0, first_start: None, last_end: None, moved_in: 0 });
        }
        let sum = days.last_mut().unwrap();
        sum.count += 1;
        if d < day {
            sum.moved_in += 1;
        }
        sum.first_start = Some(sum.first_start.map_or(s, |x| x.min(s)));
        sum.last_end = Some(sum.last_end.map_or(e, |x| x.max(e)));
    }
    (out, days)
}

fn aliases(code: &str, nth: usize) -> Vec<String> {
    let mut v = Vec::new();
    if nth == 0 {
        v.push(code.to_string());
    }
    let groups: &[&[&str]] = &[
        &["DIEN_THOAI_NGH", "DIEN_THOAI_NGUOI_DI_CUNG"],
        &["NGUOI_GIAM_HO", "HO_TEN_NGUOI_DI_CUNG"],
        &["SO_CCCD_NGH", "SO_CCCD_NGUOI_DI_CUNG"],
        &["CAC_VAN_DE_SUC_KHOE", "CAC_BENH_TAT_NEU_CO"],
        &["CHIEU_CAO", "CHIEU_DAI"],
    ];
    for g in groups {
        if g.contains(&code) {
            v.extend(g.iter().filter(|c| **c != code).map(|c| c.to_string()));
        }
    }
    if code == "DIEN_THOAI" && nth > 0 {
        v.extend(["DIEN_THOAI_NGH".to_string(), "DIEN_THOAI_NGUOI_DI_CUNG".to_string()]);
    }
    if let Some(r) = code.strip_prefix("NHI_KHOA_") {
        v.push(format!("NOI_KHOA_{r}"));
    }
    if let Some(r) = code.strip_prefix("NOI_KHOA_") {
        v.push(format!("NHI_KHOA_{r}"));
    }
    v
}

/// Ghép cột nguồn -> cột template. Trả về (target idx -> source idx).
pub fn build_mapping(src: &Source, tpl: &Template) -> (HashMap<usize, usize>, Vec<MapEntry>, Vec<usize>) {
    let mut by_code: HashMap<&str, usize> = HashMap::new();
    for c in &tpl.columns {
        if !c.code.is_empty() {
            by_code.entry(c.code.as_str()).or_insert(c.idx);
        }
    }
    let mut used: HashSet<usize> = HashSet::new();
    let mut map: HashMap<usize, usize> = HashMap::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut unmapped = Vec::new();
    for (s, code) in src.codes.iter().enumerate() {
        let mut target = None;
        if !code.is_empty() {
            let nth = *seen.get(code.as_str()).unwrap_or(&0);
            seen.insert(code.as_str(), nth + 1);
            for cand in aliases(code, nth) {
                if let Some(&t) = by_code.get(cand.as_str()) {
                    if !used.contains(&t) {
                        target = Some(t);
                        break;
                    }
                }
            }
        }
        if target.is_none() {
            let tk = title_key(&src.titles[s]);
            if !tk.is_empty() {
                target = tpl.columns.iter().find(|c| !used.contains(&c.idx) && title_key(&c.title) == tk).map(|c| c.idx);
            }
        }
        match target {
            Some(t) => {
                used.insert(t);
                map.insert(t, s);
            }
            None => unmapped.push(s),
        }
    }
    let mut entries: Vec<MapEntry> = map
        .iter()
        .map(|(&t, &s)| MapEntry {
            src_col: col_letter(s),
            src_field: if src.codes[s].is_empty() { src.titles[s].clone() } else { src.codes[s].clone() },
            tgt_col: col_letter(t),
            tgt_field: if tpl.columns[t].code.is_empty() { tpl.columns[t].title.clone() } else { tpl.columns[t].code.clone() },
        })
        .collect();
    entries.sort_by_key(|e| crate::xlsx::col_index(&e.tgt_col));
    (map, entries, unmapped)
}

const UPPER_FIELDS: &[&str] = &["HO_TEN", "NGUOI_GIAM_HO", "HO_TEN_NGUOI_DI_CUNG"];
const SPECIAL: &[&str] = &["NGAY_VAO", "TINH_CU_TRU", "MATINH_CU_TRU", "XA_CU_TRU", "MAXA_CU_TRU", "BAC_SI_KET_LUAN", "ID_BAC_SI_KET_LUAN", "THOI_GIAN_KET_THUC_KHAM"];

struct Geo {
    provinces: Vec<(String, String, String, String)>, // code, name, code_key, admin_key
    wards: Vec<(String, String, String, String, String)>, // tinh code_key, code, name, code_key, admin_key
    cache: HashMap<(String, String), Result<(usize, Option<usize>), String>>,
}

impl Geo {
    fn new(t: &Template) -> Self {
        Geo {
            provinces: t.provinces.iter().map(|(c, n)| (c.clone(), n.clone(), code_key(c), admin_key(n))).collect(),
            wards: t
                .wards
                .iter()
                .map(|(p, c, n)| (code_key(p), c.clone(), n.clone(), code_key(c), admin_key(n)))
                .collect(),
            cache: HashMap::new(),
        }
    }

    fn find_province(&self, v: &str) -> Option<usize> {
        if is_digits(v) {
            let k = code_key(v);
            return self.provinces.iter().position(|p| p.2 == k);
        }
        let nl = nfc_lower(v);
        if let Some(i) = self.provinces.iter().position(|p| nfc_lower(&p.1) == nl) {
            return Some(i);
        }
        let k = admin_key(v);
        let hits: Vec<usize> = (0..self.provinces.len()).filter(|&i| self.provinces[i].3 == k).collect();
        if hits.len() == 1 { Some(hits[0]) } else { None }
    }

    /// (tỉnh, xã) -> (idx tỉnh, idx xã)
    fn resolve(&mut self, tinh: &str, xa: &str) -> Result<(usize, Option<usize>), String> {
        let key = (tinh.to_string(), xa.to_string());
        if let Some(r) = self.cache.get(&key) {
            return r.clone();
        }
        let r = self.resolve_inner(tinh, xa);
        self.cache.insert(key, r.clone());
        r
    }

    fn resolve_inner(&self, tinh: &str, xa: &str) -> Result<(usize, Option<usize>), String> {
        let mut p = if tinh.is_empty() { None } else { self.find_province(tinh) };
        if !tinh.is_empty() && p.is_none() {
            return Err(format!("Không tìm thấy tỉnh/thành phố \"{tinh}\" trong danh mục dmtinh"));
        }
        if xa.is_empty() {
            return p.map(|p| (p, None)).ok_or_else(|| "Thiếu tỉnh/thành phố".to_string());
        }
        let cands: Vec<usize> = if is_digits(xa) {
            let k = code_key(xa);
            (0..self.wards.len()).filter(|&i| self.wards[i].3 == k).collect()
        } else {
            let nl = nfc_lower(xa);
            let exact: Vec<usize> = (0..self.wards.len()).filter(|&i| nfc_lower(&self.wards[i].2) == nl).collect();
            let ak = admin_key(xa);
            let loose: Vec<usize> = (0..self.wards.len()).filter(|&i| self.wards[i].4 == ak).collect();
            let filt = |v: Vec<usize>| -> Vec<usize> {
                match p {
                    Some(pi) => v.into_iter().filter(|&i| self.wards[i].0 == self.provinces[pi].2).collect(),
                    None => v,
                }
            };
            let e = filt(exact);
            if !e.is_empty() { e } else { filt(loose) }
        };
        let cands: Vec<usize> = match p {
            Some(pi) => cands.into_iter().filter(|&i| self.wards[i].0 == self.provinces[pi].2).collect(),
            None => cands,
        };
        match cands.len() {
            0 => Err(match p {
                Some(pi) => format!("Không tìm thấy xã/phường \"{xa}\" thuộc {} trong danh mục dmxa", self.provinces[pi].1),
                None => format!("Không tìm thấy xã/phường \"{xa}\" trong danh mục dmxa"),
            }),
            1 => {
                let w = cands[0];
                if p.is_none() {
                    p = self.provinces.iter().position(|x| x.2 == self.wards[w].0);
                }
                p.map(|p| (p, Some(w))).ok_or_else(|| "Không xác định được tỉnh của xã".to_string())
            }
            _ => Err(format!("Xã/phường \"{xa}\" trùng tên ở nhiều tỉnh, cần ghi rõ tỉnh")),
        }
    }
}

pub fn convert(src: &Source, tpl: &Template, opt: &Options) -> Output {
    let (map, mapping, unmapped) = build_mapping(src, tpl);
    let ncol = tpl.columns.len();
    let mut issues: Vec<Issue> = Vec::new();
    let col_of = |code: &str| tpl.col_by_code(code).map(|c| c.idx);
    let src_val = |row: &crate::source::SrcRow, code: &str| -> String {
        col_of(code).and_then(|t| map.get(&t)).map(|&s| row.get(s).trim().to_string()).unwrap_or_default()
    };

    for &s in &unmapped {
        if src.codes[s].is_empty() && src.titles[s].trim().is_empty() {
            continue; // cột STT không tiêu đề
        }
        if src.rows.iter().any(|r| !r.get(s).trim().is_empty()) {
            let f = if src.codes[s].is_empty() { src.titles[s].clone() } else { src.codes[s].clone() };
            issues.push(Issue {
                level: Level::ThongTin,
                src_row: None,
                tt: None,
                ho_ten: String::new(),
                column: col_letter(s),
                field: f,
                value: String::new(),
                msg: "Cột nguồn có dữ liệu nhưng template không có cột tương ứng - bỏ qua".into(),
            });
        }
    }

    // Lịch khám
    let exam_dates: Vec<Option<NaiveDate>> =
        src.rows.iter().map(|r| parse_date(&src_val(r, "NGAY_VAO")).map(|(d, _)| d)).collect();
    let (times, days) = schedule(&exam_dates, opt);

    let tt_col = tpl.columns.iter().find(|c| c.code.is_empty() && tone_key(&c.title) == "tt").map(|c| c.idx).or(Some(0));
    let mut geo = Geo::new(tpl);
    let doctor_sel: Option<(String, String)> = opt.doctor.as_ref().and_then(|n| {
        tpl.doctors.iter().find(|(_, d)| d == n || tone_key(d) == tone_key(n)).cloned()
    });
    if let Some(n) = &opt.doctor {
        if doctor_sel.is_none() && col_of("BAC_SI_KET_LUAN").is_some() {
            issues.push(Issue {
                level: Level::CanhBao,
                src_row: None,
                tt: None,
                ho_ten: String::new(),
                column: String::new(),
                field: "BAC_SI_KET_LUAN".into(),
                value: n.clone(),
                msg: "Bác sĩ đã chọn không có trong danh mục của template này".into(),
            });
        }
    }

    let mut rows_out = Vec::with_capacity(src.rows.len());
    for (ri, row) in src.rows.iter().enumerate() {
        let mut out = vec![String::new(); ncol];
        let tt = ri + 1;
        let ho_ten = nfc_lower(&src_val(row, "HO_TEN")).to_uppercase();
        let push = |issues: &mut Vec<Issue>, level: Level, col: Option<usize>, field: &str, value: &str, msg: String| {
            issues.push(Issue {
                level,
                src_row: Some(row.excel_row),
                tt: Some(tt),
                ho_ten: ho_ten.clone(),
                column: col.map(col_letter).unwrap_or_default(),
                field: field.to_string(),
                value: value.to_string(),
                msg,
            });
        };

        for (&t, &s) in &map {
            let col = &tpl.columns[t];
            if SPECIAL.contains(&col.code.as_str()) {
                continue;
            }
            let raw = row.get(s).trim();
            if raw.is_empty() {
                continue;
            }
            let mut v = raw.to_string();
            let code = col.code.as_str();
            let field = if code.is_empty() { col.title.as_str() } else { code };
            if UPPER_FIELDS.contains(&code) {
                v = nfc_lower(&v).to_uppercase();
            }
            if code.starts_with("SO_CCCD") {
                let clean: String = v.chars().filter(|c| !c.is_whitespace()).collect();
                let clean = clean.strip_suffix(".0").unwrap_or(&clean).to_string();
                v = if is_digits(&clean) && clean.len() == 11 { format!("0{clean}") } else { clean };
                if !(is_digits(&v) && (v.len() == 12 || v.len() == 9)) {
                    push(&mut issues, Level::CanhBao, Some(t), field, raw, "Số CCCD/định danh không đủ 12 số (hoặc 9 số CMND)".into());
                }
            }
            let hint_l = col.hint.to_uppercase();
            let is_date = matches!(code, "NGAY_SINH" | "NGAYCAP_CCCD") || (hint_l.contains("DD/MM/YYYY") && !hint_l.contains("HH:MM"));
            if is_date {
                match parse_date(&v) {
                    Some((d, _)) => v = d.format(D_FMT).to_string(),
                    None => push(&mut issues, Level::CanhBao, Some(t), field, raw, "Ngày không đúng định dạng DD/MM/YYYY".into()),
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
                        push(&mut issues, Level::CanhBao, Some(t), field, raw, format!("Giá trị không có trong danh mục ({})", sample.join(", ")));
                    }
                }
            }
            out[t] = v;
        }

        if let Some(c) = tt_col {
            out[c] = tt.to_string();
        }

        // Ngày khám + giờ
        let ngay_vao_raw = src_val(row, "NGAY_VAO");
        if let Some(c) = col_of("NGAY_VAO") {
            match (exam_dates[ri], times[ri]) {
                (Some(d), Some((s, _))) => {
                    out[c] = s.format(DT_FMT).to_string();
                    if s.date() != d {
                        push(&mut issues, Level::CanhBao, Some(c), "NGAY_VAO", &ngay_vao_raw,
                            format!("Ngày {} quá nhiều hồ sơ, vượt 23:59 nên dời sang ngày sau", d.format(D_FMT)));
                    }
                }
                _ => {
                    out[c] = ngay_vao_raw.clone();
                    push(&mut issues, Level::CanhBao, Some(c), "NGAY_VAO", &ngay_vao_raw, "Thiếu hoặc sai ngày khám".into());
                }
            }
        }
        if let Some(c) = col_of("THOI_GIAN_KET_THUC_KHAM") {
            let raw = src_val(row, "THOI_GIAN_KET_THUC_KHAM");
            if !raw.is_empty() {
                match parse_date(&raw) {
                    Some((d, Some(t))) => out[c] = d.and_time(t).format(DT_FMT).to_string(),
                    _ => {
                        out[c] = raw.clone();
                        push(&mut issues, Level::CanhBao, Some(c), "THOI_GIAN_KET_THUC_KHAM", &raw, "Sai định dạng HH:mm DD/MM/YYYY".into());
                    }
                }
            } else if let Some((_, e)) = times[ri] {
                out[c] = e.format(DT_FMT).to_string();
            }
        }

        // Tỉnh / xã
        let pick = |codes: &[&str]| -> String {
            codes.iter().flat_map(|c| src.cols_with_code(c)).map(|s| row.get(s).trim().to_string()).find(|v| !v.is_empty()).unwrap_or_default()
        };
        let tinh_raw = pick(&["TINH_CU_TRU", "MATINH_CU_TRU"]);
        let xa_raw = pick(&["XA_CU_TRU", "MAXA_CU_TRU"]);
        if col_of("TINH_CU_TRU").is_some() && (!tinh_raw.is_empty() || !xa_raw.is_empty()) {
            match geo.resolve(&tinh_raw, &xa_raw) {
                Ok((p, w)) => {
                    let pv = &geo.provinces[p];
                    if let Some(c) = col_of("TINH_CU_TRU") { out[c] = pv.1.clone(); }
                    if let Some(c) = col_of("MATINH_CU_TRU") { out[c] = pv.0.clone(); }
                    if let Some(w) = w {
                        let wv = &geo.wards[w];
                        if let Some(c) = col_of("XA_CU_TRU") { out[c] = wv.2.clone(); }
                        if let Some(c) = col_of("MAXA_CU_TRU") { out[c] = wv.1.clone(); }
                    }
                }
                Err(e) => {
                    if let Some(c) = col_of("TINH_CU_TRU") { out[c] = tinh_raw.clone(); }
                    if let Some(c) = col_of("XA_CU_TRU") { out[c] = xa_raw.clone(); }
                    push(&mut issues, Level::CanhBao, col_of("TINH_CU_TRU"), "TINH_CU_TRU/XA_CU_TRU", &format!("{tinh_raw} / {xa_raw}"), e);
                }
            }
        }

        // Bác sĩ
        if let Some(bc) = col_of("BAC_SI_KET_LUAN") {
            let chosen = match &doctor_sel {
                Some(d) => Some(d.clone()),
                None => {
                    let raw = src_val(row, "BAC_SI_KET_LUAN");
                    if raw.is_empty() {
                        None
                    } else {
                        let f = tpl.doctors.iter().find(|(_, n)| n == &raw || tone_key(n) == tone_key(&raw) || tone_key(n).ends_with(&tone_key(&raw))).cloned();
                        if f.is_none() {
                            out[bc] = raw.clone();
                            push(&mut issues, Level::CanhBao, Some(bc), "BAC_SI_KET_LUAN", &raw, "Bác sĩ không có trong danh mục".into());
                        }
                        f
                    }
                }
            };
            if let Some((id, n)) = chosen {
                out[bc] = n;
                if let Some(c) = col_of("ID_BAC_SI_KET_LUAN") {
                    out[c] = id;
                }
            }
        }

        // Trường bắt buộc
        for col in &tpl.columns {
            if col.required && out[col.idx].trim().is_empty() {
                let field = if col.code.is_empty() { &col.title } else { &col.code };
                if col.code == "NGAY_VAO" {
                    continue; // đã báo ở trên
                }
                push(&mut issues, Level::CanhBao, Some(col.idx), field, "", format!("Thiếu trường bắt buộc: {}", col.title.trim_end_matches('*').trim()));
            }
        }

        // Tuổi so với nhóm template
        if let (Some(c), Some(exam)) = (col_of("NGAY_SINH"), times[ri].map(|t| t.0.date()).or(exam_dates[ri])) {
            if let Some((b, _)) = parse_date(&out[c]) {
                let age = age_at(b, exam);
                if !tpl.group.age_ok(age) {
                    push(&mut issues, Level::CanhBao, Some(c), "NGAY_SINH", &out[c],
                        format!("{age} tuổi tại ngày khám - không thuộc nhóm \"{}\" (đúng nhóm: {})", tpl.group.label(), Group::for_age(age).label()));
                }
            }
        }

        // Người giám hộ trùng chính người khám
        for (a, b, what) in [
            ("HO_TEN", "NGUOI_GIAM_HO", "Tên người giám hộ trùng tên người khám"),
            ("HO_TEN", "HO_TEN_NGUOI_DI_CUNG", "Tên người đi cùng trùng tên trẻ"),
            ("SO_CCCD", "SO_CCCD_NGH", "CCCD người giám hộ trùng CCCD người khám"),
            ("SO_CCCD", "SO_CCCD_NGUOI_DI_CUNG", "CCCD người đi cùng trùng CCCD của trẻ"),
        ] {
            if let (Some(ca), Some(cb)) = (col_of(a), col_of(b)) {
                if !out[ca].is_empty() && nfc_lower(&out[ca]) == nfc_lower(&out[cb]) {
                    push(&mut issues, Level::CanhBao, Some(cb), b, &out[cb], what.into());
                }
            }
        }

        // Địa chỉ nghi lỗi
        if let Some(c) = col_of("DIA_CHI") {
            let re = regex::Regex::new(r"^\s*\d+\s*-\s*.+;\s*\d+\s*$").unwrap();
            if re.is_match(&out[c]) {
                push(&mut issues, Level::CanhBao, Some(c), "DIA_CHI", &out[c], "Địa chỉ có vẻ bị nhập nhầm (giống mã đối tượng)".into());
            }
        }

        rows_out.push(out);
    }

    // CCCD trùng trong file
    if let Some(c) = col_of("SO_CCCD") {
        let mut seen: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, r) in rows_out.iter().enumerate() {
            if !r[c].is_empty() {
                seen.entry(r[c].clone()).or_default().push(i);
            }
        }
        for (v, idxs) in seen {
            if idxs.len() > 1 {
                for &i in &idxs {
                    let others: Vec<String> = idxs.iter().filter(|&&j| j != i).map(|&j| src.rows[j].excel_row.to_string()).collect();
                    let name_col = col_of("HO_TEN");
                    issues.push(Issue {
                        level: Level::CanhBao,
                        src_row: Some(src.rows[i].excel_row),
                        tt: Some(i + 1),
                        ho_ten: name_col.map(|n| rows_out[i][n].clone()).unwrap_or_default(),
                        column: col_letter(c),
                        field: "SO_CCCD".into(),
                        value: format!("{v} (trùng dòng nguồn {})", others.join(", ")),
                        msg: "CCCD trùng với hồ sơ khác trong file".into(),
                    });
                }
            }
        }
    }

    issues.sort_by_key(|i| (i.src_row.unwrap_or(0), i.level));
    Output { rows: rows_out, issues, mapping, days }
}

/// Đoán nhóm tuổi của file nguồn theo đa số.
pub fn guess_group(src: &Source) -> Option<Group> {
    let col = |code: &str| src.codes.iter().position(|c| c == code);
    let (b, v) = (col("NGAY_SINH")?, col("NGAY_VAO"));
    let mut count: HashMap<u8, (usize, Group)> = HashMap::new();
    for r in &src.rows {
        let Some((birth, _)) = parse_date(r.get(b)) else { continue };
        let exam = v.and_then(|v| parse_date(r.get(v))).map(|x| x.0).unwrap_or_else(|| chrono::Local::now().date_naive());
        let g = Group::for_age(age_at(birth, exam));
        count.entry(g as u8).or_insert((0, g)).0 += 1;
    }
    let total: usize = count.values().map(|x| x.0).sum();
    // chỉ tin khi một nhóm chiếm đa số rõ ràng
    count.into_values().max_by_key(|x| x.0).filter(|x| x.0 * 10 > total * 6).map(|x| x.1)
}

/// Test chốt hành vi hiện tại của `convert` (trước khi tách luật sang validate.rs).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Group;
    use crate::testutil::{options, source, tpl};

    const CODES: &[&str] = &[
        "NGAY_VAO", "HO_TEN", "GIOI_TINH", "NGAY_SINH", "MA_DAN_TOC", "SO_CCCD", "TINH_CU_TRU", "XA_CU_TRU", "DIA_CHI",
    ];

    /// Một dòng hợp lệ, nhóm 6 đến dưới 18 tuổi (sinh 2015, khám 2026)
    fn ok_row() -> Vec<&'static str> {
        vec!["20/11/2026", "nguyễn văn a", "Nam", "15/03/2015", "Kinh", "012345678901", "Hà Nội", "Ba Đình", "Số 1 ngõ 2"]
    }

    fn with(mut row: Vec<&'static str>, code: &str, v: &'static str) -> Vec<&'static str> {
        row[CODES.iter().position(|c| *c == code).unwrap()] = v;
        row
    }

    fn run(rows: &[Vec<&'static str>]) -> Output {
        let refs: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
        convert(&source(CODES, &refs), tpl(Group::Tu6Den18), &options())
    }

    fn val<'a>(out: &'a Output, row: usize, code: &str) -> &'a str {
        let c = tpl(Group::Tu6Den18).col_by_code(code).unwrap().idx;
        &out.rows[row][c]
    }

    fn msgs(out: &Output, field: &str) -> Vec<String> {
        out.issues.iter().filter(|i| i.field == field).map(|i| i.msg.clone()).collect()
    }

    #[test]
    fn ho_ten_is_upper_cased() {
        let out = run(&[ok_row()]);
        assert_eq!(val(&out, 0, "HO_TEN"), "NGUYỄN VĂN A");
    }

    #[test]
    fn cccd_with_11_digits_gets_leading_zero() {
        let out = run(&[with(ok_row(), "SO_CCCD", "12345678901")]);
        assert_eq!(val(&out, 0, "SO_CCCD"), "012345678901");
        assert!(msgs(&out, "SO_CCCD").is_empty());
    }

    #[test]
    fn cccd_with_wrong_length_is_warned() {
        let out = run(&[with(ok_row(), "SO_CCCD", "12345")]);
        assert_eq!(msgs(&out, "SO_CCCD"), vec!["Số CCCD/định danh không đủ 12 số (hoặc 9 số CMND)".to_string()]);
    }

    #[test]
    fn invalid_birth_date_is_warned() {
        let out = run(&[with(ok_row(), "NGAY_SINH", "31/02/2015")]);
        assert!(msgs(&out, "NGAY_SINH").contains(&"Ngày không đúng định dạng DD/MM/YYYY".to_string()));
    }

    #[test]
    fn list_value_is_normalized_to_catalog_spelling() {
        let out = run(&[with(ok_row(), "GIOI_TINH", "nam")]);
        assert_eq!(val(&out, 0, "GIOI_TINH"), "Nam");
        assert!(msgs(&out, "GIOI_TINH").is_empty());
    }

    #[test]
    fn list_value_outside_catalog_is_warned() {
        let out = run(&[with(ok_row(), "GIOI_TINH", "xyz")]);
        let m = msgs(&out, "GIOI_TINH");
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("Giá trị không có trong danh mục"), "{m:?}");
    }

    #[test]
    fn missing_required_field_is_warned() {
        let out = run(&[with(ok_row(), "HO_TEN", "")]);
        assert!(msgs(&out, "HO_TEN").iter().any(|m| m.starts_with("Thiếu trường bắt buộc")));
    }

    #[test]
    fn duplicate_cccd_is_warned_on_both_rows() {
        let out = run(&[ok_row(), ok_row()]);
        let dup: Vec<_> = out.issues.iter().filter(|i| i.msg == "CCCD trùng với hồ sơ khác trong file").collect();
        assert_eq!(dup.len(), 2);
    }

    #[test]
    fn age_outside_template_group_is_warned() {
        let out = run(&[with(ok_row(), "NGAY_SINH", "01/01/2000")]);
        assert!(msgs(&out, "NGAY_SINH").iter().any(|m| m.contains("không thuộc nhóm")), "{:?}", out.issues);
    }

    #[test]
    fn exam_time_is_scheduled_from_start_with_interval() {
        let out = run(&[ok_row(), with(ok_row(), "SO_CCCD", "012345678902")]);
        assert_eq!(val(&out, 0, "NGAY_VAO"), "07:00 20/11/2026");
        assert_eq!(val(&out, 1, "NGAY_VAO"), "07:05 20/11/2026");
        assert_eq!(val(&out, 1, "THOI_GIAN_KET_THUC_KHAM"), "07:10 20/11/2026");
    }

    #[test]
    fn province_and_ward_are_resolved_with_codes() {
        let out = run(&[ok_row()]);
        assert_eq!(val(&out, 0, "TINH_CU_TRU"), "Thành phố Hà Nội");
        assert_eq!(val(&out, 0, "MATINH_CU_TRU"), "01");
        assert_eq!(val(&out, 0, "XA_CU_TRU"), "Phường Ba Đình");
        assert!(msgs(&out, "TINH_CU_TRU/XA_CU_TRU").is_empty());
    }
}
