//! Chạy một lần chuyển đổi: nguồn + template -> file import + file báo lỗi.

use crate::convert::{self, Level, Options, Output};
use crate::source::{self, Source};
use crate::template::{Group, Template};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct JobResult {
    pub out_file: PathBuf,
    pub report_file: PathBuf,
    pub output: Output,
}

impl JobResult {
    pub fn count(&self, l: Level) -> usize {
        self.output.issues.iter().filter(|i| i.level == l).count()
    }
}

pub fn known_sets(tpls: &[Template]) -> (HashSet<String>, HashSet<String>) {
    let mut codes = HashSet::new();
    let mut titles = HashSet::new();
    for t in tpls {
        for c in &t.columns {
            if !c.code.is_empty() {
                codes.insert(c.code.clone());
            }
            if !c.title.is_empty() {
                titles.insert(source::title_key(&c.title));
            }
        }
    }
    // mã trường chỉ có ở file nguồn cũ, vẫn nhận làm dòng mã
    for extra in ["MA_CSKCB", "MA_GTIN_CSKCB", "NGUOI_GIAM_HO", "SO_CCCD_NGH", "DIEN_THOAI_NGH"] {
        codes.insert(extra.to_string());
    }
    (codes, titles)
}

pub fn load_source(path: &Path, tpls: &[Template]) -> Result<Source, String> {
    let (codes, titles) = known_sets(tpls);
    source::load(path, &codes, &titles)
}

/// Chọn template: theo tuổi (đa số), nếu không được thì theo số cột khớp mã.
pub fn pick_template(src: &Source, tpls: &[Template]) -> Option<usize> {
    if let Some(g) = convert::guess_group(src) {
        if let Some(i) = tpls.iter().position(|t| t.group == g) {
            return Some(i);
        }
    }
    let codes: HashSet<&String> = src.codes.iter().filter(|c| !c.is_empty()).collect();
    tpls.iter()
        .enumerate()
        .max_by_key(|(_, t)| t.columns.iter().filter(|c| codes.contains(&c.code)).count())
        .map(|(i, _)| i)
}

pub fn output_paths(src: &Path, group: Group) -> (PathBuf, PathBuf) {
    let dir = src.parent().unwrap_or(Path::new("."));
    let stem = src.file_stem().map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_else(|| "ksk".into());
    (
        dir.join(format!("{stem}_import_{}.xlsx", group.short())),
        dir.join(format!("{stem}_baoloi.xlsx")),
    )
}

pub fn run(src: &Source, tpl: &Template, opt: &Options) -> Result<JobResult, String> {
    let output = convert::convert(src, tpl, opt);
    let (out_file, report_file) = output_paths(&src.path, tpl.group);
    crate::writer::write(tpl, &output.rows, &out_file)?;
    crate::report::write(&report_file, src, tpl, &output, &out_file)?;
    Ok(JobResult { out_file, report_file, output })
}

/// Thư mục template: cạnh file exe, hoặc thư mục hiện tại.
pub fn default_template_dir() -> Option<PathBuf> {
    let mut bases = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..4 {
            if let Some(d) = p {
                bases.push(d.clone());
                p = d.parent().map(|x| x.to_path_buf());
            }
        }
    }
    if let Ok(c) = std::env::current_dir() {
        bases.push(c);
    }
    for b in bases {
        for name in ["template v20", "templates", "template"] {
            let d = b.join(name);
            if d.is_dir() {
                return Some(d);
            }
        }
    }
    None
}
