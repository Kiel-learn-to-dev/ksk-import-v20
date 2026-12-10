#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod check;
mod convert;
mod fields;
mod fix;
mod gui;
mod gui_check;
mod import_file;
mod job;
mod normalize;
mod report;
mod source;
mod template;
mod update;
mod validate;
mod writer;
mod xlsx;
#[cfg(test)]
mod testutil;

use chrono::NaiveTime;
use convert::{Interval, Level, Options};
use std::path::PathBuf;

/// Chạy dòng lệnh, trả về mã thoát (với `--check`: 0 = sẵn sàng import, 2 = còn lỗi).
fn cli(args: &[String]) -> Result<i32, String> {
    if args.iter().any(|a| a == "--version") {
        println!("KSK import V20 v{}", update::VERSION);
        return Ok(0);
    }
    if args.iter().any(|a| a == "--update") {
        return cli_update();
    }
    let mut src: Option<PathBuf> = None;
    let mut check_only = false;
    let mut fix_mode = false;
    let mut sched: Option<convert::Mode> = None;
    let mut lot: Option<usize> = None;
    let mut split_errors = false;
    let mut dir = job::default_template_dir();
    let mut opt = Options {
        start: NaiveTime::from_hms_opt(7, 0, 0).unwrap(),
        interval: Interval::Random(3, 5),
        lanes: 1,
        doctor: None,
        seed: 42,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("Thiếu giá trị cho {a}"));
        match a.as_str() {
            "--cli" => {}
            "--check" => check_only = true,
            "--fix" => fix_mode = true,
            "--lo" => {
                lot = Some(val()?.parse().map_err(|_| "sai --lo (số dòng mỗi lô)")?);
                fix_mode = true;
            }
            "--tach-loi" => {
                split_errors = true;
                lot = lot.or(Some(fix::LOT));
                fix_mode = true;
            }
            "--schedule" | "--lich" => {
                sched = Some(match val()?.as_str() {
                    "compact" | "don" => convert::Mode::Compact,
                    "fill" | "lap" => convert::Mode::FillOnly,
                    v => return Err(format!("--schedule {v}: dùng compact (dồn lịch) hoặc fill (chỉ lấp)")),
                });
                fix_mode = true;
            }
            "--template-dir" => dir = Some(PathBuf::from(val()?)),
            "--start" => opt.start = NaiveTime::parse_from_str(&val()?, "%H:%M").map_err(|e| e.to_string())?,
            "--fixed" => opt.interval = Interval::Fixed(val()?.parse().map_err(|_| "sai --fixed")?),
            "--random" => {
                let v = val()?;
                let (a, b) = v.split_once('-').ok_or("--random a-b")?;
                opt.interval = Interval::Random(a.parse().map_err(|_| "sai")?, b.parse().map_err(|_| "sai")?);
            }
            "--lanes" => opt.lanes = val()?.parse().map_err(|_| "sai --lanes")?,
            "--doctor" => opt.doctor = Some(val()?),
            other => src = Some(PathBuf::from(other)),
        }
    }
    let dir = dir.ok_or("Không tìm thấy thư mục template")?;
    let (tpls, errs) = template::load_dir(&dir);
    for e in errs {
        eprintln!("! {e}");
    }
    for t in &tpls {
        let nl = t.columns.iter().filter(|c| c.list.is_some()).count();
        println!("Template {} [{}]: {} cột, {} cột có danh mục, {} tỉnh, {} xã, {} bác sĩ", t.file_name, t.group.label(), t.columns.len(), nl, t.provinces.len(), t.wards.len(), t.doctors.len());
    }
    let src_path = src.ok_or("Thiếu file nguồn")?;
    if check_only || fix_mode {
        let fo = fix::FixOptions { lanes: opt.lanes, schedule: sched.map(|m| (opt.clone(), m)), lot, split_errors };
        return run_check(&src_path, &tpls, &fo, fix_mode);
    }
    let src = job::load_source(&src_path, &tpls)?;
    println!("Nguồn: sheet {}, {} dòng", src.sheet_name, src.rows.len());
    let ti = job::pick_template(&src, &tpls).ok_or("Không chọn được template")?;
    println!("Template chọn: {}", tpls[ti].file_name);
    let r = job::run(&src, &tpls[ti], &opt)?;
    println!("Ghi: {}\nBáo lỗi: {}", r.out_file.display(), r.report_file.display());
    println!("Lỗi (chặn import): {}", r.count(Level::Loi));
    println!("Cảnh báo: {}", r.count(Level::CanhBao));
    for d in &r.output.days {
        println!("  {} : {} hồ sơ, {:?} -> {:?}, dời từ ngày trước {}", d.date, d.count, d.first_start.map(|t| t.time()), d.last_end.map(|t| t.time()), d.moved_in);
    }
    for (l, f, m, n) in report::summarize(&r.output.issues) {
        println!("  [{}] {f}: {m} x{n}", l.label());
    }
    Ok(0)
}

/// `--check`: kiểm tra file import, in kết luận + tóm tắt, ghi `<tên>_kiemtra.xlsx`.
/// `--fix`: sửa tự động sang `<tên>_sach.xlsx`, báo lỗi của file đã sửa kèm sheet "Đã sửa".
fn run_check(path: &std::path::Path, tpls: &[template::Template], fo: &fix::FixOptions, fix_mode: bool) -> Result<i32, String> {
    let lanes = fo.lanes;
    let print = |path: &std::path::Path, f: &import_file::ImportFile, res: &check::CheckResult| {
        let tpl = res.template.map(|i| &tpls[i]);
        println!("Kiểm tra: {} (sheet {})", path.display(), f.sheet_name);
        println!("Template: {}", tpl.map(|t| t.file_name.as_str()).unwrap_or("(không nhận ra)"));
        println!("Số dòng dữ liệu: {}", res.rows);
        println!("Lỗi (chặn import): {}", res.errors);
        println!("Cảnh báo: {}", res.warnings);
        for (id, l, desc, n, fx) in report::summarize_check(res) {
            println!("  [{}] {id} {desc}: {n} ô ({fx} sửa tự động được)", l.label());
        }
    };
    let mut f = import_file::read(path, tpls)?;
    let mut res = check::check(&f, tpls, lanes);
    print(path, &f, &res);
    let mut changes = None;
    let mut path = path.to_path_buf();
    if fix_mode {
        let r = fix::fix(&f, tpls, &res, fo)?;
        println!("\nĐã sửa {} ô -> {}", r.changes.len(), r.out_file.display());
        for p in &r.removed {
            println!("  Đã xoá lô cũ: {}", p.display());
        }
        for l in &r.lots {
            println!("  Lô {} : {} dòng, {}", l.file.display(), l.rows, if l.after.ready { "sẵn sàng import".to_string() } else { format!("còn {} lỗi", l.after.errors) });
        }
        if let Some((p, n)) = &r.error_file {
            println!("  Dòng còn lỗi: {} dòng -> {}", n, p.display());
        }
        for d in &r.days {
            println!("  {} : {} hồ sơ, {:?} -> {:?}, dời từ ngày trước {}", d.date, d.count, d.first_start.map(|t| t.time()), d.last_end.map(|t| t.time()), d.moved_in);
        }
        f = import_file::read(&r.out_file, tpls)?;
        res = r.after;
        path = r.out_file;
        changes = Some(r.changes);
        print(&path, &f, &res);
    }
    let tpl = res.template.map(|i| &tpls[i]);
    let rep = check::report_path(&path);
    report::write_check(&rep, &f, tpl, &res, changes.as_deref())?;
    println!("Báo lỗi: {}", rep.display());
    println!("{}", if res.ready { "KẾT LUẬN: SẴN SÀNG IMPORT" } else { "KẾT LUẬN: CHƯA IMPORT ĐƯỢC - còn lỗi" });
    Ok(if res.ready { 0 } else { 2 })
}

/// `--cli --update`: tải và thay exe bằng bản mới nhất trên GitHub (không tự chạy lại).
fn cli_update() -> Result<i32, String> {
    println!("Đang dùng v{}. Kiểm tra {} ...", update::VERSION, update::releases_page());
    let rel = update::latest()?;
    if !rel.is_newer() {
        println!("Đã là bản mới nhất (bản trên GitHub: {}).", rel.tag);
        return Ok(0);
    }
    println!("Có bản mới {}. Đang tải...", rel.tag);
    let new = update::download(&rel, &mut |_, _| {})?;
    let exe = update::install(&new)?;
    println!("Đã cập nhật {} lên {}.", exe.display(), rel.tag);
    Ok(0)
}

fn main() {
    update::cleanup();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--cli") {
        match cli(&args) {
            Ok(code) => std::process::exit(code),
            Err(e) => {
                eprintln!("LỖI: {e}");
                std::process::exit(1);
            }
        }
    }
    if let Err(e) = gui::run() {
        eprintln!("{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{template_dir, tpl, valid_row, Tmp};
    use calamine::{open_workbook_auto, Reader};

    fn args(file: &std::path::Path) -> Vec<String> {
        ["--cli", "--check", "--template-dir"].iter().map(|s| s.to_string())
            .chain([template_dir().display().to_string(), file.display().to_string()])
            .collect()
    }

    /// Ghi file import bằng app, chạy `--cli --check`; trả về (mã thoát, số dòng sheet Chi tiết, số vấn đề)
    fn run_check(name: &str, rows: &[Vec<String>]) -> (i32, usize) {
        let t = tpl(template::Group::Tu6Den18);
        let tmp = Tmp::new(name);
        writer::write(t, rows, &tmp.0).unwrap();
        let code = cli(&args(&tmp.0)).unwrap();
        let rep = Tmp(check::report_path(&tmp.0));
        let mut wb = open_workbook_auto(&rep.0).unwrap();
        let detail = wb.worksheet_range("Chi tiết").unwrap();
        (code, detail.height() - 1)
    }

    #[test]
    fn fix_writes_clean_file_and_change_log_and_exits_0_when_all_fixed() {
        let t = tpl(template::Group::Tu6Den18);
        let mut row = valid_row();
        row[t.col_by_code("HO_TEN").unwrap().idx] = "nguyễn văn a".into(); // E3
        row[t.col_by_code("GIOI_TINH").unwrap().idx] = "nam".into(); // D2
        let tmp = Tmp::new("cli_fix");
        writer::write(t, &[row], &tmp.0).unwrap();
        let mut a = args(&tmp.0);
        a.insert(1, "--fix".into());
        let code = cli(&a).unwrap();
        let clean = Tmp(fix::clean_path(&tmp.0));
        let rep = Tmp(check::report_path(&clean.0));
        assert_eq!(code, 0);
        let mut wb = open_workbook_auto(&rep.0).unwrap();
        assert_eq!(wb.worksheet_range("Đã sửa").unwrap().height() - 1, 2);
        assert_eq!(wb.worksheet_range("Chi tiết").unwrap().height() - 1, 0);
    }

    #[test]
    fn check_clean_file_exits_0_with_empty_detail() {
        assert_eq!(run_check("cli_clean", &[valid_row()]), (0, 0));
    }

    #[test]
    fn check_file_with_errors_exits_2_and_report_lists_every_issue() {
        let t = tpl(template::Group::Tu6Den18);
        let mut bad = valid_row();
        bad[t.col_by_code("HO_TEN").unwrap().idx] = String::new(); // C1
        bad[t.col_by_code("CHI_SO_BMI").unwrap().idx] = "30".into(); // F8
        let tmp = Tmp::new("cli_bad_src");
        writer::write(t, &[valid_row(), bad.clone()], &tmp.0).unwrap();
        let f = import_file::read(&tmp.0, testutil::templates()).unwrap();
        let expected = check::check(&f, testutil::templates(), 1).issues.len();
        assert!(expected >= 2);
        assert_eq!(run_check("cli_bad", &[valid_row(), bad]), (2, expected));
    }
}
