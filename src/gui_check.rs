//! Dữ liệu cho trang "Kiểm tra & sửa file import" của giao diện (không dính Win32, để test được).

use crate::check::{self, CheckResult};
use crate::convert::Level;
use crate::import_file::{self, ImportFile};
use crate::report;
use crate::template::Template;
use std::path::{Path, PathBuf};

/// Số dòng lỗi tối đa hiện trong bảng (phần còn lại xem trong file báo lỗi) - giữ giao diện nhẹ.
pub const MAX_ROWS: usize = 3000;

/// Màu chữ của một dòng trong bảng.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Red,
    Orange,
    Green,
    Gray,
}

/// Lọc bảng lỗi theo mức.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Errors,
    Warnings,
}

pub struct CheckItem {
    pub path: PathBuf,
    pub result: Result<(ImportFile, CheckResult), String>,
}

/// Một dòng của bảng: các ô, màu, có in đậm không.
pub type Row = (Vec<String>, Tone, bool);

pub fn check_path(path: &Path, templates: &[Template], lanes: u32) -> CheckItem {
    let result = import_file::read(path, templates).map(|f| {
        let r = check::check(&f, templates, lanes);
        (f, r)
    });
    CheckItem { path: path.to_path_buf(), result }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Dòng của bảng file: File | Template | Số dòng | Lỗi | Cảnh báo | Kết luận
pub fn file_row(item: &CheckItem, templates: &[Template]) -> Row {
    let name = file_name(&item.path);
    match &item.result {
        Err(e) => (vec![name, String::new(), String::new(), String::new(), String::new(), format!("✖ {e}")], Tone::Red, true),
        Ok((_, r)) => {
            let tpl = r.template.and_then(|i| templates.get(i)).map(|t| t.group.label().to_string()).unwrap_or_else(|| "(không nhận ra)".into());
            let (verdict, tone) = if r.ready {
                ("✔ Sẵn sàng import".to_string(), Tone::Green)
            } else {
                (format!("✖ Chưa import được - còn {} lỗi", r.errors), Tone::Red)
            };
            (vec![name, tpl, r.rows.to_string(), r.errors.to_string(), r.warnings.to_string(), verdict], tone, true)
        }
    }
}

/// Dòng của bảng lỗi: Ô | Mức | Luật | Trường | Giá trị | Nội dung | Sửa tự động
pub fn issue_rows(item: &CheckItem, filter: Filter) -> Vec<Row> {
    let Ok((_, r)) = &item.result else { return Vec::new() };
    let keep = |l: Level| match filter {
        Filter::All => true,
        Filter::Errors => l == Level::Loi,
        Filter::Warnings => l == Level::CanhBao,
    };
    let matching: Vec<_> = r.issues.iter().filter(|i| keep(i.level)).collect();
    let mut rows: Vec<Row> = matching
        .iter()
        .take(MAX_ROWS)
        .map(|i| {
            let tone = match i.level {
                Level::Loi => Tone::Red,
                Level::CanhBao => Tone::Orange,
                Level::ThongTin => Tone::Normal,
            };
            let fix = match &i.fix {
                Some(v) => format!("Có → {v}"),
                None => "Không".into(),
            };
            (vec![i.cell.clone(), i.level.label().into(), i.rule.into(), i.field.clone(), i.value.clone(), i.msg.clone(), fix], tone, false)
        })
        .collect();
    if matching.len() > MAX_ROWS {
        let more = matching.len() - MAX_ROWS;
        let note = format!("… còn {more} dòng nữa - bấm \"Xuất báo lỗi\" để xem đầy đủ");
        rows.push((vec![String::new(), String::new(), String::new(), String::new(), String::new(), note, String::new()], Tone::Gray, false));
    }
    rows
}

/// File đã đúng dạng template import V20 (nhận ra template, đủ cột đúng thứ tự):
/// mở thẳng ở trang kiểm tra thay vì trang chuyển đổi.
pub fn is_import_file(path: &Path, templates: &[Template]) -> bool {
    import_file::read(path, templates)
        .is_ok_and(|f| f.template.is_some() && !f.problems.iter().any(|p| matches!(p.rule, "A1" | "A2")))
}

/// Ghi file báo lỗi `<tên>_kiemtra.xlsx`, trả về đường dẫn.
pub fn export_report(item: &CheckItem, templates: &[Template]) -> Result<PathBuf, String> {
    let (f, r) = item.result.as_ref().map_err(|e| e.clone())?;
    let p = check::report_path(&item.path);
    report::write_check(&p, f, r.template.and_then(|i| templates.get(i)), r, None)?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Group;
    use crate::testutil::{templates, tpl, valid_row, Tmp};

    fn t() -> &'static Template {
        tpl(Group::Tu6Den18)
    }

    fn item(name: &str, rows: &[Vec<String>]) -> (Tmp, CheckItem) {
        let tmp = Tmp::new(name);
        crate::writer::write(t(), rows, &tmp.0).unwrap();
        let it = check_path(&tmp.0, templates(), 1);
        (tmp, it)
    }

    fn bad_row() -> Vec<String> {
        let mut r = valid_row();
        r[t().col_by_code("HO_TEN").unwrap().idx] = String::new(); // C1 lỗi
        r[t().col_by_code("CHI_SO_BMI").unwrap().idx] = "30".into(); // F8 cảnh báo
        r
    }

    #[test]
    fn clean_file_row_says_ready_in_green() {
        let (_tmp, it) = item("gc_clean", &[valid_row()]);
        let (cells, tone, bold) = file_row(&it, templates());
        assert_eq!(cells[1], t().group.label());
        assert_eq!(cells[2], "1");
        assert_eq!((cells[3].as_str(), cells[4].as_str()), ("0", "0"));
        assert!(cells[5].contains("Sẵn sàng import"), "{}", cells[5]);
        assert_eq!((tone, bold), (Tone::Green, true));
        assert!(issue_rows(&it, Filter::All).is_empty());
    }

    #[test]
    fn file_with_errors_is_red_and_issues_filter_by_level() {
        let (_tmp, it) = item("gc_bad", &[valid_row(), bad_row()]);
        let (cells, tone, _) = file_row(&it, templates());
        assert_eq!(tone, Tone::Red);
        assert!(cells[5].contains("Chưa import được"), "{}", cells[5]);

        let all = issue_rows(&it, Filter::All);
        let errs = issue_rows(&it, Filter::Errors);
        let warns = issue_rows(&it, Filter::Warnings);
        assert_eq!(all.len(), errs.len() + warns.len());
        assert!(errs.iter().all(|r| r.0[1] == "Lỗi" && r.1 == Tone::Red));
        assert!(warns.iter().all(|r| r.0[1] == "Cảnh báo" && r.1 == Tone::Orange));
        let ho_ten = format!("{}5", crate::xlsx::col_letter(t().col_by_code("HO_TEN").unwrap().idx));
        assert!(errs.iter().any(|r| r.0[0] == ho_ten && r.0[2] == "C1" && r.0[3] == "HO_TEN"), "{errs:?}");
        assert!(warns.iter().any(|r| r.0[2] == "F8"));
    }

    #[test]
    fn issue_table_is_capped_with_a_note_row() {
        let rows: Vec<Vec<String>> = (0..MAX_ROWS + 10).map(|_| bad_row()).collect();
        let (_tmp, it) = item("gc_cap", &rows);
        let n = match &it.result {
            Ok((_, r)) => r.issues.len(),
            Err(e) => panic!("{e}"),
        };
        assert!(n > MAX_ROWS);
        let shown = issue_rows(&it, Filter::All);
        assert_eq!(shown.len(), MAX_ROWS + 1);
        assert_eq!(shown[MAX_ROWS].1, Tone::Gray);
        assert!(shown[MAX_ROWS].0[5].contains(&(n - MAX_ROWS).to_string()), "{:?}", shown[MAX_ROWS].0);
    }

    #[test]
    fn unreadable_file_is_a_red_row() {
        let tmp = Tmp::new("gc_missing");
        let it = check_path(&tmp.0, templates(), 1);
        let (cells, tone, _) = file_row(&it, templates());
        assert_eq!(tone, Tone::Red);
        assert!(!cells[5].is_empty());
        assert!(issue_rows(&it, Filter::All).is_empty());
    }

    #[test]
    fn template_shaped_file_is_an_import_file_but_source_file_is_not() {
        let (tmp, _) = item("gc_isimport", &[bad_row()]);
        assert!(is_import_file(&tmp.0, templates()));
        let other = Tmp::new("gc_notimport");
        let mut wb = rust_xlsxwriter::Workbook::new();
        let ws = wb.add_worksheet();
        for (c, code) in ["HO_TEN", "NGAY_SINH", "SO_CCCD"].iter().enumerate() {
            ws.write_string(0, c as u16, *code).unwrap();
        }
        wb.save(&other.0).unwrap();
        assert!(!is_import_file(&other.0, templates()));
        assert!(!is_import_file(&Tmp::new("gc_nofile").0, templates()));
    }

    #[test]
    fn export_writes_kiemtra_next_to_file() {
        let (tmp, it) = item("gc_export", &[bad_row()]);
        let p = export_report(&it, templates()).unwrap();
        let _rep = Tmp(p.clone());
        assert_eq!(p, check::report_path(&tmp.0));
        assert!(p.exists());
    }
}
