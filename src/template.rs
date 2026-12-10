//! Đọc template import: cột, danh mục (data validation), tỉnh/xã, bác sĩ.

use crate::normalize::{code_key, ListSpec};
use crate::xlsx::{col_index, first_sheet_path, parse_cell_ref, read_zip_text, xml_unescape, Grid};
use calamine::{open_workbook_auto, Reader};
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Duoi6,
    Tu6Den18,
    Tren18,
}

impl Group {
    pub fn label(&self) -> &'static str {
        match self {
            Group::Duoi6 => "Dưới 6 tuổi",
            Group::Tu6Den18 => "6 đến dưới 18 tuổi",
            Group::Tren18 => "Từ 18 tuổi trở lên",
        }
    }
    pub fn short(&self) -> &'static str {
        match self {
            Group::Duoi6 => "duoi6",
            Group::Tu6Den18 => "6-den-duoi-18",
            Group::Tren18 => "tren-18",
        }
    }
    pub fn age_ok(&self, age: i32) -> bool {
        match self {
            Group::Duoi6 => age < 6,
            Group::Tu6Den18 => (6..18).contains(&age),
            Group::Tren18 => age >= 18,
        }
    }
    pub fn for_age(age: i32) -> Group {
        if age < 6 {
            Group::Duoi6
        } else if age < 18 {
            Group::Tu6Den18
        } else {
            Group::Tren18
        }
    }
}

#[derive(Debug, Clone)]
pub struct Column {
    pub idx: usize,
    pub code: String,
    pub title: String,
    pub hint: String,
    pub required: bool,
    pub list: Option<ListSpec>,
    pub formula: Option<String>,
    pub style: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Template {
    pub path: PathBuf,
    pub file_name: String,
    pub group: Group,
    pub sheet_name: String,
    pub sheet_path: String,
    pub sheet_xml: String,
    pub row4_attrs: String,
    pub columns: Vec<Column>,
    /// (mã tỉnh, tên tỉnh)
    pub provinces: Vec<(String, String)>,
    /// (mã tỉnh, mã xã, tên xã)
    pub wards: Vec<(String, String, String)>,
    /// (ID, tên hiển thị)
    pub doctors: Vec<(String, String)>,
}

impl Template {
    pub fn col_by_code(&self, code: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.code == code)
    }
}

struct Dv {
    ranges: Vec<(usize, usize, usize, usize)>, // c1, r1, c2, r2
    formula: String,
}

fn parse_sqref(s: &str) -> Vec<(usize, usize, usize, usize)> {
    s.split_whitespace()
        .filter_map(|p| {
            let mut it = p.split(':');
            let a = parse_cell_ref(it.next()?)?;
            let b = match it.next() {
                Some(x) => parse_cell_ref(x)?,
                None => a,
            };
            Some((a.0, a.1, b.0, b.1))
        })
        .collect()
}

fn parse_dvs(xml: &str) -> Vec<Dv> {
    let mut out = Vec::new();
    let re = Regex::new(r#"(?s)<dataValidation\b([^>]*?)(?:/>|>(.*?)</dataValidation>)"#).unwrap();
    let attr_sq = Regex::new(r#"sqref="([^"]*)""#).unwrap();
    let f1 = Regex::new(r#"(?s)<formula1>(.*?)</formula1>"#).unwrap();
    for c in re.captures_iter(xml) {
        let attrs = &c[1];
        if !attrs.contains("type=\"list\"") {
            continue;
        }
        let (Some(sq), Some(body)) = (attr_sq.captures(attrs), c.get(2)) else { continue };
        let Some(f) = f1.captures(body.as_str()) else { continue };
        out.push(Dv { ranges: parse_sqref(&sq[1]), formula: xml_unescape(&f[1]) });
    }
    let re14 = Regex::new(r#"(?s)<x14:dataValidation\b([^>]*)>(.*?)</x14:dataValidation>"#).unwrap();
    let xf = Regex::new(r#"(?s)<xm:f>(.*?)</xm:f>"#).unwrap();
    let xs = Regex::new(r#"(?s)<xm:sqref>(.*?)</xm:sqref>"#).unwrap();
    for c in re14.captures_iter(xml) {
        if !c[1].contains("type=\"list\"") {
            continue;
        }
        let body = &c[2];
        if let (Some(f), Some(s)) = (xf.captures(body), xs.captures(body)) {
            out.push(Dv { ranges: parse_sqref(&s[1]), formula: xml_unescape(&f[1]) });
        }
    }
    out
}

struct Book {
    wb: calamine::Sheets<std::io::BufReader<std::fs::File>>,
    cache: HashMap<String, Grid>,
    names: Vec<(String, String)>,
}

impl Book {
    fn grid(&mut self, sheet: &str) -> Option<&Grid> {
        if !self.cache.contains_key(sheet) {
            let real = self.wb.sheet_names().into_iter().find(|n| n.eq_ignore_ascii_case(sheet))?;
            let r = self.wb.worksheet_range(&real).ok()?;
            self.cache.insert(sheet.to_string(), Grid::from_range(&r));
        }
        self.cache.get(sheet)
    }

    fn name_text(&self, name: &str) -> Option<String> {
        self.names.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, t)| t.clone())
    }

    /// Đọc danh mục từ công thức của data validation.
    fn resolve_list(&mut self, formula: &str, depth: u32) -> Option<ListSpec> {
        let f = formula.trim().trim_start_matches('=');
        if let Some(inner) = f.strip_prefix('"') {
            let inner = inner.trim_end_matches('"');
            return Some(ListSpec::new(f.to_string(), inner.split(',').map(|s| s.to_string()).collect()));
        }
        if f.contains('[') {
            return None; // tham chiếu file ngoài
        }
        if depth < 3 {
            if let Some(t) = self.name_text(f) {
                let mut l = self.resolve_list(&t, depth + 1)?;
                l.source = f.to_string();
                return Some(l);
            }
        }
        let off = Regex::new(r#"(?i)^OFFSET\(\s*'?([^'!]+)'?!\$?([A-Z]+)\$?(\d+)"#).unwrap();
        if let Some(c) = off.captures(f) {
            let sheet = c[1].to_string();
            let col = col_index(&c[2])?;
            let r1: usize = c[3].parse().ok()?;
            let g = self.grid(&sheet)?;
            let mut r2 = r1;
            while !g.get(r2, col).is_empty() {
                r2 += 1;
            }
            return Some(self.range_list(f, &sheet, col, r1, r2));
        }
        let rng = Regex::new(r#"^'?([^'!]+)'?!\$?([A-Z]+)\$?(\d+)(?::\$?([A-Z]+)\$?(\d+))?$"#).unwrap();
        if let Some(c) = rng.captures(f) {
            let sheet = c[1].to_string();
            let col = col_index(&c[2])?;
            let r1: usize = c[3].parse().ok()?;
            let r2: usize = c.get(5).and_then(|m| m.as_str().parse().ok()).unwrap_or(r1);
            return Some(self.range_list(f, &sheet, col, r1, r2));
        }
        None
    }

    /// Danh mục từ một cột (dòng r1..=r2, 1-based), kèm cột mã liền kề nếu có.
    fn range_list(&mut self, src: &str, sheet: &str, col: usize, r1: usize, r2: usize) -> ListSpec {
        let Some(g) = self.grid(sheet) else { return ListSpec::new(src.into(), vec![]) };
        let rows: Vec<usize> = (r1.saturating_sub(1)..r2).filter(|&r| !g.get(r, col).is_empty()).collect();
        let items: Vec<String> = rows.iter().map(|&r| g.get(r, col).to_string()).collect();
        let mut codes = HashMap::new();
        let looks_code = |s: &str| !s.is_empty() && s.len() <= 10 && s.chars().all(|c| c.is_ascii_alphanumeric());
        for side in [col.checked_sub(1), Some(col + 1)].into_iter().flatten() {
            let pairs: Vec<(String, String)> = rows
                .iter()
                .map(|&r| (g.get(r, side).to_string(), g.get(r, col).to_string()))
                .filter(|(c, i)| looks_code(c) && c != i)
                .collect();
            if !rows.is_empty() && pairs.len() * 10 >= rows.len() * 8 {
                for (c, i) in pairs {
                    codes.entry(code_key(&c)).or_insert(i);
                }
                break;
            }
        }
        let mut l = ListSpec::new(src.into(), items);
        l.codes = codes;
        l
    }
}

fn detect_group(file_name: &str, sheet: &str) -> Option<Group> {
    let f = crate::normalize::nfc_lower(file_name);
    let s = crate::normalize::nfc_lower(sheet);
    for t in [&f, &s] {
        if t.contains("6-den") || t.contains("6>") || t.contains("6 đến") || t.contains("6-18") {
            return Some(Group::Tu6Den18);
        }
    }
    for t in [&f, &s] {
        if t.contains("duoi6") || t.contains("duoi 6") || t.contains("dưới 6") || t.contains("duoi-6") {
            return Some(Group::Duoi6);
        }
        if t.contains("tren") || t.contains("trên") {
            return Some(Group::Tren18);
        }
    }
    None
}

pub fn load(path: &Path) -> Result<Template, String> {
    let file_name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let (sheet_name, sheet_path) = first_sheet_path(path)?;
    let group = detect_group(&file_name, &sheet_name)
        .ok_or_else(|| format!("Không xác định được nhóm tuổi của template {file_name}"))?;
    let sheet_xml = read_zip_text(path, &sheet_path)?;
    let wb = open_workbook_auto(path).map_err(|e| format!("Lỗi đọc {file_name}: {e}"))?;
    let names = wb.defined_names().to_vec();
    let mut book = Book { wb, cache: HashMap::new(), names };

    let main = book.grid(&sheet_name).cloned().ok_or("Không đọc được sheet chính")?;
    let width = (0..3).map(|r| main.cells.get(r).map(|v| v.len()).unwrap_or(0)).max().unwrap_or(0);

    // Dòng 4: style + công thức
    let row_re = Regex::new(r#"(?s)<row r="4"([^>]*)>(.*?)</row>"#).unwrap();
    let cell_re = Regex::new(r#"(?s)<c r="([A-Z]+)4"([^>]*?)(?:/>|>(.*?)</c>)"#).unwrap();
    let s_re = Regex::new(r#"\bs="(\d+)""#).unwrap();
    let f_re = Regex::new(r#"(?s)<f>(.*?)</f>"#).unwrap();
    let mut styles: HashMap<usize, String> = HashMap::new();
    let mut formulas: HashMap<usize, String> = HashMap::new();
    let mut row4_attrs = String::new();
    if let Some(c) = row_re.captures(&sheet_xml) {
        row4_attrs = c[1].trim().to_string();
        for cc in cell_re.captures_iter(&c[2]) {
            let Some(ci) = col_index(&cc[1]) else { continue };
            if let Some(s) = s_re.captures(&cc[2]) {
                styles.insert(ci, s[1].to_string());
            }
            if let Some(inner) = cc.get(3) {
                if let Some(f) = f_re.captures(inner.as_str()) {
                    formulas.insert(ci, xml_unescape(&f[1]));
                }
            }
        }
    }

    let dvs = parse_dvs(&sheet_xml);
    let hint_re = Regex::new(r#"(?i)mã\s*["“'”]?\s*(\d+)\s*["”'“]?\s*[:=]\s*([^\n|"“”]+)"#).unwrap();

    let mut columns = Vec::new();
    for c in 0..width {
        let title = main.get(0, c).to_string();
        let code = main.get(1, c).trim().to_string();
        let hint = main.get(2, c).to_string();
        let dv = dvs.iter().find(|d| d.ranges.iter().any(|&(c1, r1, c2, r2)| c1 <= c && c <= c2 && r1 <= 4 && 4 <= r2));
        let mut list = dv.and_then(|d| book.resolve_list(&d.formula, 0));
        if let Some(l) = list.as_mut() {
            if l.items.is_empty() {
                // danh mục rỗng (vd. phụ thuộc tỉnh) -> bỏ qua
            } else {
                let mut found: HashMap<String, Option<String>> = HashMap::new();
                for cap in hint_re.captures_iter(&hint) {
                    let k = code_key(&cap[1]);
                    let label = cap[2].trim();
                    // Excel tách danh mục inline theo dấu phẩy ("Sứt môi,chẻ vòm" -> "Sứt môi")
                    let item = l.find_label(label).or_else(|| l.find_label(label.split(',').next().unwrap_or("")));
                    let e = found.entry(k).or_insert(item.clone());
                    if *e != item {
                        *e = None; // mã trùng nhãn khác nhau -> bỏ
                    }
                }
                for (k, v) in found {
                    if let Some(v) = v {
                        l.codes.entry(k).or_insert(v);
                    }
                }
            }
        }
        // Danh mục Có/Không: luôn nhận mã 0 = Không, 1 = Có
        if let Some(l) = list.as_mut() {
            if let (Some(k), Some(c)) = (l.find_label("Không"), l.find_label("Có")) {
                l.codes.entry("0".into()).or_insert(k);
                l.codes.entry("1".into()).or_insert(c);
            }
        }
        let list = list.filter(|l| !l.items.is_empty());
        columns.push(Column {
            idx: c,
            required: title.contains('*'),
            code,
            title: title.replace('\n', " ").trim().to_string(),
            hint,
            list,
            formula: formulas.get(&c).cloned(),
            style: styles.get(&c).cloned(),
        });
    }

    let mut provinces = Vec::new();
    if let Some(g) = book.grid("dmtinh") {
        for r in 1..g.height() {
            let (a, b) = (g.get(r, 0), g.get(r, 1));
            if !a.is_empty() && !b.is_empty() {
                provinces.push((a.to_string(), b.to_string()));
            }
        }
    }
    let mut wards = Vec::new();
    if let Some(g) = book.grid("dmxa") {
        for r in 1..g.height() {
            let (a, b, c) = (g.get(r, 0), g.get(r, 1), g.get(r, 2));
            if !a.is_empty() && !b.is_empty() && !c.is_empty() {
                wards.push((a.to_string(), b.to_string(), c.to_string()));
            }
        }
    }

    // Bác sĩ: suy ra từ công thức cột ID_BAC_SI_KET_LUAN
    let mut doctors = Vec::new();
    let idx_re = Regex::new(
        r#"(?i)INDEX\(\s*'?([^'!(]+)'?!\$?([A-Z]+)\$?\d+:\$?[A-Z]+\$?\d+\s*,\s*MATCH\([^,]+,\s*'?[^'!]+'?!\$?([A-Z]+)"#,
    )
    .unwrap();
    if let Some(f) = columns.iter().find(|c| c.code == "ID_BAC_SI_KET_LUAN").and_then(|c| c.formula.clone()) {
        if let Some(cap) = idx_re.captures(&f) {
            let sheet = cap[1].to_string();
            let (idc, namec) = (col_index(&cap[2]), col_index(&cap[3]));
            if let (Some(idc), Some(namec), Some(g)) = (idc, namec, book.grid(&sheet)) {
                for r in 1..g.height() {
                    let (id, n) = (g.get(r, idc), g.get(r, namec));
                    if !id.is_empty() && !n.is_empty() {
                        doctors.push((id.to_string(), n.to_string()));
                    }
                }
            }
        }
    }
    if doctors.is_empty() {
        if let Some(l) = columns.iter().find(|c| c.code == "BAC_SI_KET_LUAN").and_then(|c| c.list.as_ref()) {
            let rev: HashMap<&String, &String> = l.codes.iter().map(|(k, v)| (v, k)).collect();
            for i in &l.items {
                doctors.push((rev.get(i).map(|s| s.to_string()).unwrap_or_default(), i.clone()));
            }
        }
    }

    Ok(Template {
        path: path.to_path_buf(),
        file_name,
        group,
        sheet_name,
        sheet_path,
        sheet_xml,
        row4_attrs,
        columns,
        provinces,
        wards,
        doctors,
    })
}

/// Tìm các template trong thư mục (bỏ file khoá "~$").
pub fn load_dir(dir: &Path) -> (Vec<Template>, Vec<String>) {
    let mut ts = Vec::new();
    let mut errs = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        errs.push(format!("Không đọc được thư mục {}", dir.display()));
        return (ts, errs);
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            n.to_lowercase().ends_with(".xlsx") && !n.starts_with("~$")
        })
        .collect();
    paths.sort();
    for p in paths {
        match load(&p) {
            Ok(t) => {
                if let Some(old) = ts.iter().position(|x: &Template| x.group == t.group) {
                    errs.push(format!(
                        "Có 2 template cùng nhóm {}: dùng {} (bỏ {})",
                        t.group.label(),
                        t.file_name,
                        ts[old].file_name
                    ));
                    ts.remove(old);
                }
                ts.push(t)
            }
            Err(e) => errs.push(e),
        }
    }
    ts.sort_by_key(|t| t.group as u8);
    (ts, errs)
}
