#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod convert;
mod gui;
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

fn cli(args: &[String]) -> Result<(), String> {
    let mut src: Option<PathBuf> = None;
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
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--cli") {
        if let Err(e) = cli(&args) {
            eprintln!("LỖI: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = gui::run() {
        eprintln!("{e}");
    }
}
