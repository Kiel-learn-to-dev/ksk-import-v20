//! Đọc file import (đã ở dạng template V20) để kiểm tra trước khi nhập vào hệ thống.
//! Nhận template khớp nhất theo dòng mã cột, đọc dữ liệu từ dòng 4 kèm kiểu ô,
//! và báo lỗi cấu trúc A1-A3.
// Dùng từ T7 (kiểm tra toàn file) / T8 (--check).
#![cfg_attr(not(test), allow(dead_code))]

use crate::source::title_key;
use crate::template::Template;
use crate::validate::clean_spaces;
use crate::xlsx::{data_to_string, Grid};
use calamine::{open_workbook_auto, Data, Reader};
use std::path::{Path, PathBuf};

/// Dòng (0-based) của tiêu đề, mã cột, hướng dẫn và dòng dữ liệu đầu tiên trong template.
const TITLE_ROW: usize = 0;
const CODE_ROW: usize = 1;
const HINT_ROW: usize = 2;
const DATA_ROW: usize = 3;
/// Tỉ lệ mã cột khớp tối thiểu để nhận ra template.
const MIN_MATCH: f64 = 0.8;

/// Kiểu ô Excel như đã lưu trong file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellKind {
    Empty,
    Text,
    Number,
    Date,
    Bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    pub kind: CellKind,
}

#[derive(Debug, Clone)]
pub struct ImportRow {
    /// số dòng Excel (1-based)
    pub excel_row: usize,
    /// các ô theo thứ tự cột trong file
    pub cells: Vec<Cell>,
}

/// Lỗi cấu trúc file (A1-A3).
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub rule: &'static str,
    pub msg: String,
}

#[derive(Debug, Clone)]
pub struct ImportFile {
    pub path: PathBuf,
    pub sheet_name: String,
    /// chỉ số template khớp (None = A1, không nhận ra)
    pub template: Option<usize>,
    /// dòng mã cột (0-based) tìm thấy trong file
    pub code_row: usize,
    /// mã cột theo thứ tự trong file
    pub codes: Vec<String>,
    /// với mỗi cột template: cột tương ứng trong file (nếu có)
    pub col_of: Vec<Option<usize>>,
    pub rows: Vec<ImportRow>,
    pub problems: Vec<Problem>,
}

impl ImportFile {
    /// Các ô của một dòng theo thứ tự cột template (cột thiếu = ô trống).
    pub fn in_template_order<'a>(&self, row: &'a ImportRow) -> Vec<Option<&'a Cell>> {
        self.col_of.iter().map(|c| c.and_then(|i| row.cells.get(i))).collect()
    }
}

fn kind_of(d: &Data) -> CellKind {
    match d {
        Data::Empty | Data::Error(_) => CellKind::Empty,
        Data::String(s) if s.trim().is_empty() => CellKind::Empty,
        Data::String(_) => CellKind::Text,
        Data::Int(_) | Data::Float(_) => CellKind::Number,
        Data::DateTime(_) | Data::DateTimeIso(_) | Data::DurationIso(_) => CellKind::Date,
        Data::Bool(_) => CellKind::Bool,
    }
}

/// Tỉ lệ mã cột của template có mặt trong dòng.
fn match_ratio(row: &[String], tpl: &Template) -> f64 {
    let n = tpl.columns.len().max(1);
    let hit = tpl.columns.iter().filter(|c| row.iter().any(|v| v.trim() == c.code)).count();
    hit as f64 / n as f64
}

fn same_text(a: &str, b: &str) -> bool {
    title_key(&clean_spaces(a)) == title_key(&clean_spaces(b))
}

/// Đọc file import, chọn template khớp nhất và kiểm tra cấu trúc.
pub fn read(path: &Path, templates: &[Template]) -> Result<ImportFile, String> {
    let mut wb = open_workbook_auto(path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
    // (tỉ lệ khớp, sheet, dòng mã cột, template)
    let mut best: Option<(f64, String, usize, usize)> = None;
    let mut ranges = Vec::new();
    for name in wb.sheet_names() {
        let Ok(r) = wb.worksheet_range(&name) else { continue };
        let g = Grid::from_range(&r);
        for hr in 0..g.height().min(8) {
            for (ti, t) in templates.iter().enumerate() {
                let score = match_ratio(&g.cells[hr], t);
                if score > 0.0 && best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, name.clone(), hr, ti));
                }
            }
        }
        ranges.push((name, r, g));
    }

    let first = ranges.first().map(|r| r.0.clone()).unwrap_or_default();
    let mut file = ImportFile {
        path: path.to_path_buf(),
        sheet_name: first,
        template: None,
        code_row: CODE_ROW,
        codes: Vec::new(),
        col_of: Vec::new(),
        rows: Vec::new(),
        problems: Vec::new(),
    };
    let Some((score, sheet, hr, ti)) = best.clone().filter(|b| b.0 >= MIN_MATCH) else {
        let pct = best.map(|b| (b.0 * 100.0).round()).unwrap_or(0.0);
        file.problems.push(Problem {
            rule: "A1",
            msg: format!("Không nhận ra template: dòng mã cột chỉ khớp {pct}% (cần từ {}%)", MIN_MATCH * 100.0),
        });
        return Ok(file);
    };
    let _ = score;
    let tpl = &templates[ti];
    let (_, range, grid) = ranges.into_iter().find(|r| r.0 == sheet).expect("sheet đã đọc");
    file.sheet_name = sheet;
    file.template = Some(ti);
    file.code_row = hr;
    file.codes = grid.cells[hr].iter().map(|s| s.trim().to_string()).collect();
    file.col_of = tpl.columns.iter().map(|c| file.codes.iter().position(|v| *v == c.code)).collect();

    structure(&mut file, tpl, &grid);

    // Dữ liệu: ngay sau dòng hướng dẫn
    let (sr, sc) = range.start().map(|(r, c)| (r as usize, c as usize)).unwrap_or((0, 0));
    let width = file.codes.len();
    for (i, row) in range.rows().enumerate() {
        let r = sr + i;
        if r < hr + 2 {
            continue;
        }
        let mut cells = vec![Cell { text: String::new(), kind: CellKind::Empty }; width.max(sc + row.len())];
        for (j, d) in row.iter().enumerate() {
            cells[sc + j] = Cell { text: data_to_string(d), kind: kind_of(d) };
        }
        if cells.iter().all(|c| c.kind == CellKind::Empty) {
            continue;
        }
        cells.truncate(width.max(1));
        file.rows.push(ImportRow { excel_row: r + 1, cells });
    }
    Ok(file)
}

/// A2: thiếu / thừa / sai thứ tự cột; A3: tiêu đề, hướng dẫn bị sửa hoặc lệch dòng.
fn structure(file: &mut ImportFile, tpl: &Template, g: &Grid) {
    let mut add = |rule, msg: String| file.problems.push(Problem { rule, msg });

    if file.code_row != CODE_ROW {
        add("A3", format!("Dòng mã cột ở dòng {} (template: dòng {}) - dữ liệu phải bắt đầu từ dòng {}", file.code_row + 1, CODE_ROW + 1, DATA_ROW + 1));
    }

    let missing: Vec<&str> = tpl.columns.iter().filter(|c| file.col_of[c.idx].is_none()).map(|c| c.code.as_str()).collect();
    if !missing.is_empty() {
        add("A2", format!("Thiếu cột: {}", missing.join(", ")));
    }
    let extra: Vec<&str> = file
        .codes
        .iter()
        .filter(|v| !v.is_empty() && tpl.col_by_code(v).is_none())
        .map(|v| v.as_str())
        .collect();
    if !extra.is_empty() {
        add("A2", format!("Thừa cột không có trong template: {}", extra.join(", ")));
    }
    let moved: Vec<String> = tpl
        .columns
        .iter()
        .filter_map(|c| file.col_of[c.idx].filter(|&f| f != c.idx).map(|f| (c, f)))
        .filter(|_| missing.is_empty() && extra.is_empty())
        .map(|(c, f)| format!("{} (đang ở cột {}, đúng là cột {})", c.code, crate::xlsx::col_letter(f), crate::xlsx::col_letter(c.idx)))
        .collect();
    if !moved.is_empty() {
        add("A2", format!("Sai thứ tự cột: {}", moved.join(", ")));
    } else if missing.is_empty() && extra.is_empty() {
        // thứ tự đúng nhưng có cột trống xen giữa
        let order: Vec<usize> = file.col_of.iter().flatten().copied().collect();
        if order.windows(2).any(|w| w[0] > w[1]) {
            add("A2", "Sai thứ tự cột".into());
        }
    }

    // A3: tiêu đề và hướng dẫn (chỉ so khi dòng mã cột đúng chỗ)
    if file.code_row == CODE_ROW {
        let changed = |row: usize, f: &dyn Fn(&crate::template::Column) -> &str| -> Vec<String> {
            tpl.columns
                .iter()
                .filter_map(|c| file.col_of[c.idx].map(|fc| (c, fc)))
                .filter(|(c, fc)| !same_text(g.get(row, *fc), f(c)))
                .map(|(c, _)| c.code.clone())
                .collect()
        };
        let t = changed(TITLE_ROW, &|c| c.title.as_str());
        let h = changed(HINT_ROW, &|c| c.hint.as_str());
        if !t.is_empty() {
            file.problems.push(Problem { rule: "A3", msg: format!("Dòng tiêu đề bị sửa ở cột: {}", t.join(", ")) });
        }
        if !h.is_empty() {
            file.problems.push(Problem { rule: "A3", msg: format!("Dòng hướng dẫn bị sửa ở cột: {}", h.join(", ")) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Group;
    use crate::testutil::{templates, tpl};
    use crate::writer;
    use rust_xlsxwriter::{ExcelDateTime, Format, Workbook};

    /// File tạm trong thư mục tạm của hệ thống, xoá khi ra khỏi phạm vi.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            Tmp(std::env::temp_dir().join(format!("ksk_test_{}_{name}.xlsx", std::process::id())))
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn t() -> &'static Template {
        tpl(Group::Tu6Den18)
    }

    fn blank_rows(n: usize) -> Vec<Vec<String>> {
        (0..n)
            .map(|i| {
                let mut r = vec![String::new(); t().columns.len()];
                r[t().col_by_code("HO_TEN").unwrap().idx] = format!("NGUYỄN VĂN {i}");
                r[t().col_by_code("SO_CCCD").unwrap().idx] = "012345678901".into();
                r
            })
            .collect()
    }

    fn rules(f: &ImportFile) -> Vec<&'static str> {
        f.problems.iter().map(|p| p.rule).collect()
    }

    /// Ghi 3 dòng đầu như template theo thứ tự cột `order` (chỉ số cột template), rồi gọi `data`.
    fn handmade(name: &str, order: &[usize], data: impl Fn(&mut rust_xlsxwriter::Worksheet)) -> Tmp {
        let tmp = Tmp::new(name);
        let mut wb = Workbook::new();
        let ws = wb.add_worksheet();
        for (fc, &tc) in order.iter().enumerate() {
            let c = &t().columns[tc];
            let fc = fc as u16;
            ws.write_string(0, fc, &c.title).unwrap();
            ws.write_string(1, fc, &c.code).unwrap();
            ws.write_string(2, fc, &c.hint).unwrap();
        }
        data(ws);
        wb.save(&tmp.0).unwrap();
        tmp
    }

    fn all_cols() -> Vec<usize> {
        (0..t().columns.len()).collect()
    }

    #[test]
    fn file_written_by_tool_is_recognized_with_all_text_cells() {
        let tmp = Tmp::new("writer");
        writer::write(t(), &blank_rows(3), &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        assert_eq!(f.template.map(|i| templates()[i].group), Some(Group::Tu6Den18));
        assert!(f.problems.is_empty(), "{:?}", f.problems);
        assert_eq!(f.rows.len(), 3);
        assert_eq!(f.rows[0].excel_row, 4);
        assert!(f.rows.iter().flat_map(|r| &r.cells).all(|c| matches!(c.kind, CellKind::Text | CellKind::Empty)));
        let row = f.in_template_order(&f.rows[2]);
        assert_eq!(row[t().col_by_code("HO_TEN").unwrap().idx].unwrap().text, "NGUYỄN VĂN 2");
    }

    #[test]
    fn number_and_real_date_cells_keep_their_kind() {
        let cccd = t().col_by_code("SO_CCCD").unwrap().idx as u16;
        let sinh = t().col_by_code("NGAY_SINH").unwrap().idx as u16;
        let ten = t().col_by_code("HO_TEN").unwrap().idx as u16;
        let tmp = handmade("kinds", &all_cols(), |ws| {
            ws.write_number(3, cccd, 12345678901.0).unwrap();
            let d = ExcelDateTime::from_ymd(2015, 3, 15).unwrap();
            ws.write_datetime_with_format(3, sinh, &d, &Format::new().set_num_format("dd/mm/yyyy")).unwrap();
            ws.write_string(3, ten, "NGUYỄN VĂN A").unwrap();
        });
        let f = read(&tmp.0, templates()).unwrap();
        assert!(f.problems.is_empty(), "{:?}", f.problems);
        let row = f.in_template_order(&f.rows[0]);
        let get = |code: &str| row[t().col_by_code(code).unwrap().idx].unwrap().clone();
        assert_eq!(get("SO_CCCD").kind, CellKind::Number);
        assert_eq!(get("NGAY_SINH").kind, CellKind::Date);
        assert_eq!(get("HO_TEN").kind, CellKind::Text);
    }

    #[test]
    fn removed_column_is_reported_a2_with_its_code() {
        let mut order = all_cols();
        order.retain(|&i| t().columns[i].code != "CHIEU_CAO");
        let tmp = handmade("missing", &order, |_| {});
        let f = read(&tmp.0, templates()).unwrap();
        assert_eq!(rules(&f), vec!["A2"]);
        assert!(f.problems[0].msg.contains("CHIEU_CAO"), "{}", f.problems[0].msg);
    }

    #[test]
    fn swapped_columns_are_reported_a2_with_their_codes() {
        let mut order = all_cols();
        let (a, b) = (t().col_by_code("CHIEU_CAO").unwrap().idx, t().col_by_code("CAN_NANG").unwrap().idx);
        order.swap(a, b);
        let tmp = handmade("swapped", &order, |_| {});
        let f = read(&tmp.0, templates()).unwrap();
        assert_eq!(rules(&f), vec!["A2"]);
        let m = &f.problems[0].msg;
        assert!(m.contains("CHIEU_CAO") && m.contains("CAN_NANG"), "{m}");
    }

    #[test]
    fn each_real_template_is_recognized_as_itself_without_problems() {
        for (i, tp) in templates().iter().enumerate() {
            let f = read(&tp.path, templates()).unwrap();
            assert_eq!(f.template, Some(i), "{}", tp.file_name);
            assert!(f.problems.is_empty(), "{}: {:?}", tp.file_name, f.problems);
        }
    }

    #[test]
    fn unrelated_file_is_a1() {
        let tmp = Tmp::new("other");
        let mut wb = Workbook::new();
        wb.add_worksheet().write_string(0, 0, "Họ tên").unwrap();
        wb.save(&tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        assert_eq!(rules(&f), vec!["A1"]);
        assert!(f.template.is_none() && f.rows.is_empty());
    }

    #[test]
    fn edited_hint_row_is_a3() {
        let hint_col = t().col_by_code("CHIEU_CAO").unwrap().idx as u16;
        let tmp = handmade("hint", &all_cols(), |ws| {
            ws.write_string(2, hint_col, "ghi gì cũng được").unwrap();
        });
        let f = read(&tmp.0, templates()).unwrap();
        assert_eq!(rules(&f), vec!["A3"]);
        assert!(f.problems[0].msg.contains("CHIEU_CAO"));
    }
}
