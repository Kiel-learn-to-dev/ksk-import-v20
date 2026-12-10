//! Dữ liệu cho trang "Kiểm tra & sửa file import" của giao diện (không dính Win32, để test được).

use crate::check::{self, CheckResult};
use crate::convert::{DaySummary, Level, Mode, Options};
use crate::fix::{self, FixOptions};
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
    /// kết quả lần "Lưu file sạch" gần nhất
    pub saved: Option<Saved>,
}

/// Một dòng của bảng: các ô, màu, có in đậm không.
pub type Row = (Vec<String>, Tone, bool);

pub fn check_path(path: &Path, templates: &[Template], lanes: u32) -> CheckItem {
    let result = import_file::read(path, templates).map(|f| {
        let r = check::check(&f, templates, lanes);
        (f, r)
    });
    CheckItem { path: path.to_path_buf(), result, saved: None }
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

/// Kết quả "Lưu file sạch".
pub struct Saved {
    /// số ô đã sửa
    pub changes: usize,
    /// file báo lỗi của file sạch (kèm sheet "Đã sửa")
    pub report: PathBuf,
    /// bảng file đầu ra: File | Số dòng | Lỗi | Cảnh báo | Kết luận
    pub rows: Vec<Row>,
}

/// Lịch theo ngày nếu xếp lại giờ với `opt` / `mode` (giống hệt lúc lưu).
pub fn preview(item: &CheckItem, templates: &[Template], opt: &Options, mode: Mode) -> Vec<DaySummary> {
    let Ok((_, r)) = &item.result else { return Vec::new() };
    let Some(tpl) = r.template.and_then(|i| templates.get(i)) else { return Vec::new() };
    let mut values = r.values.clone();
    fix::reschedule_values(tpl, &mut values, opt, mode).1
}

/// Dòng bảng lịch: Ngày | Số hồ sơ | Bắt đầu | Kết thúc | Ghi chú
pub fn schedule_rows(days: &[DaySummary]) -> Vec<Row> {
    let hm = |t: Option<chrono::NaiveDateTime>| t.map(|t| t.format("%H:%M").to_string()).unwrap_or("-".into());
    let five_pm = chrono::NaiveTime::from_hms_opt(17, 0, 0).unwrap();
    days.iter()
        .map(|d| {
            let (note, tone) = if d.moved_in > 0 {
                (format!("gồm {} hồ sơ dời từ ngày trước (vượt 23:59)", d.moved_in), Tone::Orange)
            } else if d.last_end.is_some_and(|t| t.time() > five_pm) {
                ("kết thúc sau 17:00".to_string(), Tone::Orange)
            } else {
                (String::new(), Tone::Normal)
            };
            (vec![d.date.format("%d/%m/%Y").to_string(), d.count.to_string(), hm(d.first_start), hm(d.last_end), note], tone, false)
        })
        .collect()
}

/// Dòng bảng file đầu ra theo kết quả kiểm tra lại
fn out_row(path: &Path, rows: usize, r: &CheckResult) -> Row {
    let (verdict, tone) = if r.ready {
        ("✔ Sẵn sàng import".to_string(), Tone::Green)
    } else {
        (format!("✖ Còn {} lỗi", r.errors), Tone::Red)
    };
    (vec![file_name(path), rows.to_string(), r.errors.to_string(), r.warnings.to_string(), verdict], tone, true)
}

/// Sửa tự động (+ xếp giờ, chia lô theo `fo`), ghi các file đầu ra và kiểm tra lại từng file.
pub fn save(item: &CheckItem, templates: &[Template], fo: &FixOptions) -> Result<Saved, String> {
    let (f, res) = item.result.as_ref().map_err(|e| e.clone())?;
    let r = fix::fix(f, templates, res, fo)?;
    let clean = import_file::read(&r.out_file, templates)?;
    let report = check::report_path(&r.out_file);
    report::write_check(&report, &clean, r.after.template.and_then(|i| templates.get(i)), &r.after, Some(&r.changes))?;
    let mut rows = vec![out_row(&r.out_file, r.after.rows, &r.after)];
    rows.extend(r.lots.iter().map(|l| out_row(&l.file, l.rows, &l.after)));
    if let Some((p, n)) = &r.error_file {
        rows.push((vec![file_name(p), n.to_string(), String::new(), String::new(), "✖ Dòng còn lỗi - phải sửa tay".into()], Tone::Red, true));
    }
    Ok(Saved { changes: r.changes.len(), report, rows })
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

    // ---- Lưu file sạch (T14) ----

    /// 6 dòng cùng ngày, giờ lộn xộn / trùng / thiếu
    fn timed_rows() -> Vec<Vec<String>> {
        let vao = t().col_by_code("NGAY_VAO").unwrap().idx;
        let kt = t().col_by_code("THOI_GIAN_KET_THUC_KHAM").unwrap().idx;
        let cccd = t().col_by_code("SO_CCCD").unwrap().idx;
        ["09:00", "07:10", "", "08:00", "07:10", "10:30"]
            .iter()
            .enumerate()
            .map(|(i, hm)| {
                let mut r = valid_row();
                r[cccd] = format!("{:012}", 100_000_000_000u64 + i as u64);
                r[vao] = if hm.is_empty() { "20/11/2026".into() } else { format!("{hm} 20/11/2026") };
                r[kt] = String::new();
                r
            })
            .collect()
    }

    fn opts() -> Options {
        Options { interval: crate::convert::Interval::Random(3, 7), lanes: 2, seed: 7, ..crate::testutil::options() }
    }

    fn cleanup(tmp: &Tmp, s: &Saved) -> Vec<Tmp> {
        let mut v: Vec<Tmp> = ["_sach", "_sach_kiemtra", "_lo01", "_lo02", "_lo03", "_loi"]
            .iter()
            .map(|x| Tmp(tmp.0.with_file_name(format!("{}{x}.xlsx", tmp.0.file_stem().unwrap().to_string_lossy()))))
            .collect();
        v.push(Tmp(s.report.clone()));
        v
    }

    #[test]
    fn preview_schedule_matches_saved_file() {
        let (tmp, it) = item("gc_prev", &timed_rows());
        for mode in [Mode::Compact, Mode::FillOnly] {
            let days = preview(&it, templates(), &opts(), mode);
            assert!(!days.is_empty());
            let fo = FixOptions { lanes: 2, schedule: Some((opts(), mode)), lot: None, split_errors: false };
            let saved = save(&it, templates(), &fo).unwrap();
            let _c = cleanup(&tmp, &saved);
            // đọc lại file sạch: giờ đầu / cuối theo ngày khớp xem trước
            let f = import_file::read(&check::report_path(&tmp.0).with_file_name(format!("{}_sach.xlsx", tmp.0.file_stem().unwrap().to_string_lossy())), templates()).unwrap();
            let vao = t().col_by_code("NGAY_VAO").unwrap().idx;
            let kt = t().col_by_code("THOI_GIAN_KET_THUC_KHAM").unwrap().idx;
            let dt = |s: &str| chrono::NaiveDateTime::parse_from_str(s, crate::convert::DT_FMT).unwrap();
            let starts: Vec<_> = f.rows.iter().map(|r| dt(&f.in_template_order(r)[vao].unwrap().text)).collect();
            let ends: Vec<_> = f.rows.iter().map(|r| dt(&f.in_template_order(r)[kt].unwrap().text)).collect();
            assert_eq!(days.iter().map(|d| d.count).sum::<usize>(), 6, "{mode:?}");
            assert_eq!(days[0].first_start, starts.iter().min().copied(), "{mode:?}");
            assert_eq!(days[0].last_end, ends.iter().max().copied(), "{mode:?}");
            assert_eq!(schedule_rows(&days).len(), days.len());
        }
    }

    #[test]
    fn save_lists_every_output_file_with_its_verdict() {
        let mut rows = timed_rows();
        rows[1] = bad_row(); // còn lỗi C1 sau khi sửa
        let (tmp, it) = item("gc_save", &rows);
        let fo = FixOptions { lanes: 2, schedule: Some((opts(), Mode::Compact)), lot: Some(3), split_errors: true };
        let s = save(&it, templates(), &fo).unwrap();
        let _c = cleanup(&tmp, &s);
        let names: Vec<&str> = s.rows.iter().map(|r| r.0[0].as_str()).collect();
        assert_eq!(names.len(), 4, "{names:?}"); // _sach, _lo01, _lo02, _loi
        assert!(names[0].ends_with("_sach.xlsx") && names[1].ends_with("_lo01.xlsx") && names[2].ends_with("_lo02.xlsx") && names[3].ends_with("_loi.xlsx"), "{names:?}");
        assert_eq!(s.rows[1].1, Tone::Green);
        assert_eq!(s.rows[1].0[1], "3");
        assert_eq!(s.rows[3].1, Tone::Red);
        assert_eq!(s.rows[3].0[1], "1");
        assert!(s.changes > 0);
        assert!(s.report.exists());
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
