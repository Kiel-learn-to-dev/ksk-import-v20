//! Tiện ích đọc xlsx: tên cột, escape XML, đọc file trong zip, lưới giá trị.

use calamine::{Data, Range};
use chrono::Timelike;
use std::io::Read;
use std::path::Path;

pub fn col_letter(mut idx: usize) -> String {
    let mut s = Vec::new();
    idx += 1;
    while idx > 0 {
        let r = (idx - 1) % 26;
        s.push(b'A' + r as u8);
        idx = (idx - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

pub fn col_index(letters: &str) -> Option<usize> {
    let mut n = 0usize;
    for c in letters.chars() {
        if !c.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
    }
    if n == 0 { None } else { Some(n - 1) }
}

/// "AB12" -> (col 0-based, row 1-based)
pub fn parse_cell_ref(r: &str) -> Option<(usize, usize)> {
    let r = r.replace('$', "");
    let split = r.find(|c: char| c.is_ascii_digit())?;
    let (l, d) = r.split_at(split);
    Some((col_index(l)?, d.parse().ok()?))
}

pub fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\t' | '\n' | '\r' => o.push(c),
            c if (c as u32) < 0x20 => {}
            c => o.push(c),
        }
    }
    o
}

pub fn read_zip_text(path: &Path, name: &str) -> Result<String, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("File không phải xlsx hợp lệ: {e}"))?;
    let mut e = z.by_name(name).map_err(|e| format!("Thiếu {name} trong xlsx: {e}"))?;
    let mut s = String::new();
    e.read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(s.trim_start_matches('\u{feff}').to_string())
}

/// Tìm sheet đầu tiên: (tên sheet, đường dẫn xml trong zip)
pub fn first_sheet_path(path: &Path) -> Result<(String, String), String> {
    let wb = read_zip_text(path, "xl/workbook.xml")?;
    let rels = read_zip_text(path, "xl/_rels/workbook.xml.rels")?;
    let re = regex::Regex::new(r#"<sheet\s[^>]*?name="([^"]*)"[^>]*?r:id="([^"]*)""#).unwrap();
    let cap = re.captures(&wb).ok_or("Không tìm thấy sheet trong workbook.xml")?;
    let name = xml_unescape(&cap[1]);
    let rid = cap[2].to_string();
    let rel_re = regex::Regex::new(r#"<Relationship\s[^>]*>"#).unwrap();
    for m in rel_re.find_iter(&rels) {
        let t = m.as_str();
        if t.contains(&format!("Id=\"{rid}\"")) {
            let tr = regex::Regex::new(r#"Target="([^"]*)""#).unwrap();
            let target = tr.captures(t).ok_or("Relationship thiếu Target")?[1].to_string();
            let p = if let Some(abs) = target.strip_prefix('/') {
                abs.to_string()
            } else {
                format!("xl/{target}")
            };
            return Ok((name, p));
        }
    }
    Err(format!("Không tìm thấy đường dẫn sheet {name}"))
}

/// Chuyển một ô calamine thành chuỗi.
pub fn data_to_string(d: &Data) -> String {
    match d {
        Data::Empty | Data::Error(_) => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Int(i) => i.to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                let s = format!("{f}");
                s
            }
        }
        Data::Bool(b) => if *b { "1".into() } else { "0".into() },
        Data::DateTime(dt) => match dt.as_datetime() {
            Some(ndt) => {
                if ndt.hour() == 0 && ndt.minute() == 0 {
                    ndt.format("%d/%m/%Y").to_string()
                } else {
                    ndt.format("%H:%M %d/%m/%Y").to_string()
                }
            }
            None => String::new(),
        },
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
    }
}

/// Lưới giá trị chuỗi theo toạ độ tuyệt đối (0-based).
#[derive(Debug, Clone, Default)]
pub struct Grid {
    pub cells: Vec<Vec<String>>,
}

impl Grid {
    pub fn from_range(r: &Range<Data>) -> Self {
        let (sr, sc) = r.start().unwrap_or((0, 0));
        let (sr, sc) = (sr as usize, sc as usize);
        let mut cells: Vec<Vec<String>> = vec![Vec::new(); sr];
        for row in r.rows() {
            let mut v = vec![String::new(); sc];
            v.extend(row.iter().map(data_to_string));
            while v.last().is_some_and(|s| s.is_empty()) {
                v.pop();
            }
            cells.push(v);
        }
        Grid { cells }
    }
    pub fn get(&self, row: usize, col: usize) -> &str {
        self.cells.get(row).and_then(|r| r.get(col)).map(|s| s.as_str()).unwrap_or("")
    }
    pub fn height(&self) -> usize {
        self.cells.len()
    }
    pub fn width(&self) -> usize {
        self.cells.iter().map(|r| r.len()).max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letters() {
        assert_eq!(col_letter(0), "A");
        assert_eq!(col_letter(25), "Z");
        assert_eq!(col_letter(26), "AA");
        assert_eq!(col_letter(71), "BT");
        assert_eq!(col_index("BT"), Some(71));
        assert_eq!(parse_cell_ref("$B$9"), Some((1, 9)));
    }
}
