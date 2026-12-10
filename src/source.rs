//! Đọc file Excel nguồn: tìm dòng mã trường, dòng dữ liệu.

use crate::normalize::nfc_lower;
use crate::xlsx::Grid;
use calamine::{open_workbook_auto, Reader};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct SrcRow {
    /// Số dòng trong Excel (1-based)
    pub excel_row: usize,
    pub cells: Vec<String>,
}

impl SrcRow {
    pub fn get(&self, c: usize) -> &str {
        self.cells.get(c).map(|s| s.as_str()).unwrap_or("")
    }
}

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub sheet_name: String,
    /// Mã trường theo cột (rỗng nếu không có)
    pub codes: Vec<String>,
    /// Tiêu đề theo cột
    pub titles: Vec<String>,
    pub rows: Vec<SrcRow>,
}

impl Source {
    pub fn cols_with_code(&self, code: &str) -> Vec<usize> {
        self.codes.iter().enumerate().filter(|(_, c)| c.as_str() == code).map(|(i, _)| i).collect()
    }
}

fn looks_hint_row(cells: &[String]) -> bool {
    cells.iter().any(|c| {
        let l = nfc_lower(c);
        l.contains("vd:") || l.contains("nhập ") || l.starts_with("nhập") || l.contains("trường bắt buộc")
            || l == "số thứ tự" || l.contains("định dạng") || l.starts_with("ghi ")
    })
}

/// known_codes: tập mã trường của tất cả template; known_titles: tiêu đề (đã chuẩn hoá).
pub fn load(path: &Path, known_codes: &HashSet<String>, known_titles: &HashSet<String>) -> Result<Source, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
    let mut best: Option<(usize, String, Grid, usize, bool)> = None; // score, sheet, grid, header row, by_code
    for name in wb.sheet_names() {
        let Ok(r) = wb.worksheet_range(&name) else { continue };
        let g = Grid::from_range(&r);
        for hr in 0..g.height().min(8) {
            let row = &g.cells[hr];
            let by_code = row.iter().filter(|c| known_codes.contains(c.trim())).count();
            let by_title = row.iter().filter(|c| known_titles.contains(&title_key(c))).count();
            // dòng mã trường được ưu tiên hơn dòng tiêu đề
            let (score, is_code) = if by_code >= 3 { (by_code * 2, true) } else { (by_title, false) };
            if score >= 3 && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, name.clone(), g.clone(), hr, is_code));
            }
        }
    }
    let (_, sheet_name, g, hr, by_code) =
        best.ok_or("Không tìm thấy dòng tiêu đề/mã trường khớp với template trong file nguồn")?;
    let width = g.width();
    let header = &g.cells[hr];
    let mut codes = vec![String::new(); width];
    let mut titles = vec![String::new(); width];
    for c in 0..width {
        let v = header.get(c).map(|s| s.trim().to_string()).unwrap_or_default();
        if by_code {
            if known_codes.contains(&v) {
                codes[c] = v;
            }
            if hr > 0 {
                titles[c] = g.get(hr - 1, c).to_string();
            }
        } else {
            titles[c] = v;
        }
    }
    let mut start = hr + 1;
    while start < g.height() && looks_hint_row(&g.cells[start]) {
        start += 1;
    }
    let mut rows = Vec::new();
    for r in start..g.height() {
        let cells = &g.cells[r];
        // bỏ dòng trống (chỉ có STT hoặc không có gì)
        if cells.iter().skip(1).all(|c| c.trim().is_empty()) {
            continue;
        }
        let mut v = cells.clone();
        v.resize(width, String::new());
        rows.push(SrcRow { excel_row: r + 1, cells: v });
    }
    Ok(Source { path: path.to_path_buf(), sheet_name, codes, titles, rows })
}

pub fn title_key(s: &str) -> String {
    crate::normalize::tone_key(s.replace('*', " ").trim())
}
