//! Chuẩn hoá chuỗi tiếng Việt để so khớp giá trị với danh mục.

use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

/// NFC, chữ thường, gộp khoảng trắng.
pub fn nfc_lower(s: &str) -> String {
    let s: String = s.nfc().collect::<String>().to_lowercase();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_tone_mark(c: char) -> bool {
    matches!(c, '\u{300}' | '\u{301}' | '\u{303}' | '\u{309}' | '\u{323}')
}

/// Khoá so khớp không phụ thuộc vị trí đặt dấu thanh ("khỏe" == "khoẻ"),
/// không phân biệt hoa thường, coi "-" và "_" như khoảng trắng.
pub fn tone_key(s: &str) -> String {
    let base = nfc_lower(&s.replace(['-', '_'], " "));
    let mut out = String::new();
    for (i, w) in base.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut letters = String::new();
        let mut tones: Vec<char> = Vec::new();
        for c in w.nfd() {
            if is_tone_mark(c) {
                tones.push(c);
            } else {
                letters.push(c);
            }
        }
        tones.sort();
        out.push_str(&letters);
        out.extend(tones);
    }
    out
}

const ADMIN_PREFIXES: &[&str] = &[
    "thành phố ",
    "tỉnh ",
    "phường ",
    "xã ",
    "thị trấn ",
    "đặc khu ",
    "tp. ",
    "tp ",
    "p. ",
    "x. ",
];

/// Bỏ tiền tố hành chính ("Thành phố", "Tỉnh", "Phường", "Xã"...).
pub fn strip_admin(s: &str) -> String {
    let l = nfc_lower(s);
    for p in ADMIN_PREFIXES {
        if let Some(rest) = l.strip_prefix(p) {
            return rest.trim().to_string();
        }
    }
    l
}

pub fn admin_key(s: &str) -> String {
    tone_key(&strip_admin(s))
}

/// Chuẩn hoá mã: bỏ khoảng trắng, ".0" và số 0 ở đầu nếu là số.
pub fn code_key(s: &str) -> String {
    let t = s.trim();
    let t = t.strip_suffix(".0").unwrap_or(t);
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        let z = t.trim_start_matches('0');
        if z.is_empty() { "0".to_string() } else { z.to_string() }
    } else {
        nfc_lower(t)
    }
}

pub fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// Danh mục giá trị hợp lệ của một cột (từ data validation của template).
#[derive(Debug, Clone, Default)]
pub struct ListSpec {
    pub source: String,
    pub items: Vec<String>,
    /// mã (đã code_key) -> item
    pub codes: HashMap<String, String>,
}

impl ListSpec {
    pub fn new(source: String, items: Vec<String>) -> Self {
        let mut seen = std::collections::HashSet::new();
        let items = items
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && seen.insert(s.clone()))
            .collect();
        ListSpec { source, items, codes: HashMap::new() }
    }

    /// Tìm item khớp một nhãn (dùng khi dựng bảng mã từ hướng dẫn).
    pub fn find_label(&self, label: &str) -> Option<String> {
        let k = tone_key(label);
        let hits: Vec<&String> = self.items.iter().filter(|i| tone_key(i) == k).collect();
        if hits.len() == 1 { Some(hits[0].clone()) } else { None }
    }

    pub fn resolve(&self, v: &str) -> Option<String> {
        let v = v.trim();
        if v.is_empty() {
            return Some(String::new());
        }
        if let Some(i) = self.items.iter().find(|i| i.as_str() == v) {
            return Some(i.clone());
        }
        let nl = nfc_lower(v);
        if let Some(i) = self.items.iter().find(|i| nfc_lower(i) == nl) {
            return Some(i.clone());
        }
        if let Some(i) = self.codes.get(&code_key(v)) {
            return Some(i.clone());
        }
        let tk = tone_key(v);
        let hits: Vec<&String> = self.items.iter().filter(|i| tone_key(i) == tk).collect();
        if hits.len() == 1 {
            return Some(hits[0].clone());
        }
        let ak = admin_key(v);
        let hits: Vec<&String> = self.items.iter().filter(|i| admin_key(i) == ak).collect();
        if hits.len() == 1 {
            return Some(hits[0].clone());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tone_placement() {
        assert_eq!(tone_key("Khám sức khỏe định kỳ"), tone_key("Khám sức khoẻ định kỳ"));
        assert_ne!(tone_key("Có"), tone_key("Cô"));
        assert_eq!(tone_key("BÌnh thường"), tone_key("Bình thường"));
    }
    #[test]
    fn admin() {
        assert_eq!(admin_key("Đồng Nai"), admin_key("Thành phố Đồng Nai"));
        assert_eq!(admin_key("Bảo Vinh"), admin_key("Phường Bảo Vinh"));
    }
    #[test]
    fn resolve_codes() {
        let mut l = ListSpec::new("x".into(), vec!["Không".into(), "Có".into()]);
        l.codes.insert("0".into(), "Không".into());
        l.codes.insert("1".into(), "Có".into());
        assert_eq!(l.resolve("1").as_deref(), Some("Có"));
        assert_eq!(l.resolve("không").as_deref(), Some("Không"));
        assert_eq!(l.resolve("abc"), None);
    }
}
