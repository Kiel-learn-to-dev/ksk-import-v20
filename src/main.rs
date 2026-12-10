#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod check;
mod convert;
mod fields;
mod gui;
mod import_file;
mod job;
mod normalize;
mod report;
mod source;
mod template;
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
    let mut src: Option<PathBuf> = None;
    let mut check_only = false;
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
    if check_only {
        return run_check(&src_path, &tpls, opt.lanes);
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
fn run_check(path: &std::path::Path, tpls: &[template::Template], lanes: u32) -> Result<i32, String> {
    let f = import_file::read(path, tpls)?;
    let res = check::check(&f, tpls, lanes);
    let tpl = res.template.map(|i| &tpls[i]);
    println!("Kiểm tra: {} (sheet {})", path.display(), f.sheet_name);
    println!("Template: {}", tpl.map(|t| t.file_name.as_str()).unwrap_or("(không nhận ra)"));
    println!("Số dòng dữ liệu: {}", res.rows);
    println!("Lỗi (chặn import): {}", res.errors);
    println!("Cảnh báo: {}", res.warnings);
    for (id, l, desc, n, fx) in report::summarize_check(&res) {
        println!("  [{}] {id} {desc}: {n} ô ({fx} sửa tự động được)", l.label());
    }
    let rep = check::report_path(path);
    report::write_check(&rep, &f, tpl, &res)?;
    println!("Báo lỗi: {}", rep.display());
    println!("{}", if res.ready { "KẾT LUẬN: SẴN SÀNG IMPORT" } else { "KẾT LUẬN: CHƯA IMPORT ĐƯỢC - còn lỗi" });
    Ok(if res.ready { 0 } else { 2 })
}

fn main() {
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
