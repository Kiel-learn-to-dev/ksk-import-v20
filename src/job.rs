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

/// Tự kiểm tra file vừa ghi: chỉ giữ Lỗi nhóm A, B, G (lỗi do chính app khi ghi file,
/// không phải lỗi dữ liệu gốc - những lỗi đó đã có trong kết quả chuyển đổi).
pub fn self_check(tpl: &Template, out_file: &Path, lanes: u32) -> Result<Vec<convert::Issue>, String> {
    let tpls = std::slice::from_ref(tpl);
    let f = crate::import_file::read(out_file, tpls)?;
    let res = crate::check::check(&f, tpls, lanes);
    Ok(res
        .issues
        .into_iter()
        .filter(|i| i.level == Level::Loi && matches!(&i.rule[..1], "A" | "B" | "G"))
        .map(|i| convert::Issue {
            level: i.level,
            rule: i.rule,
            src_row: None,
            tt: (i.excel_row >= 4).then(|| i.excel_row - 3),
            ho_ten: String::new(),
            column: i.cell,
            field: i.field,
            value: i.value,
            msg: format!("Tự kiểm tra file kết quả: {}", i.msg),
        })
        .collect())
}

pub fn run(src: &Source, tpl: &Template, opt: &Options) -> Result<JobResult, String> {
    let mut output = convert::convert(src, tpl, opt);
    let (out_file, report_file) = output_paths(&src.path, tpl.group);
    crate::writer::write(tpl, &output.rows, &out_file)?;
    output.issues.extend(self_check(tpl, &out_file, opt.lanes)?);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{like_template, options, source, tpl, Tmp};

    #[test]
    fn converted_file_rechecks_without_app_errors_a_b_g() {
        let t = tpl(Group::Tu6Den18);
        let mut src = source(
            &["NGAY_VAO", "HO_TEN", "GIOI_TINH", "NGAY_SINH", "SO_CCCD", "DIEN_THOAI"],
            &[&["20/11/2026", "  nguyễn văn a ", "nam", "15/03/2015", "12345678901", "912345678"], &["20/11/2026", "trần thị b", "Nữ", "01/02/2016", "012345678902", ""]],
        );
        let tmp = Tmp::new("job_src");
        src.path = tmp.0.clone();
        let r = run(&src, t, &options()).unwrap();
        let _out = (Tmp(r.out_file.clone()), Tmp(r.report_file.clone()));
        let app: Vec<_> = r.output.issues.iter().filter(|i| matches!(&i.rule[..1], "A" | "B" | "G") && i.level == Level::Loi).collect();
        assert!(app.is_empty(), "{app:?}");
        assert!(self_check(t, &r.out_file, 1).unwrap().is_empty());
    }

    #[test]
    fn self_check_reports_cell_type_errors_made_by_the_app() {
        let t = tpl(Group::Tu6Den18);
        let order: Vec<usize> = (0..t.columns.len()).collect();
        let cao = t.col_by_code("CHIEU_CAO").unwrap().idx as u16;
        let tmp = like_template(t, "job_selfcheck", &order, |ws| {
            ws.write_number(3, cao, 160.0).unwrap();
        });
        let found = self_check(t, &tmp.0, 1).unwrap();
        assert_eq!(found.iter().map(|i| (i.rule, i.field.as_str())).collect::<Vec<_>>(), vec![("B4", "CHIEU_CAO")]);
        assert_eq!(found[0].level, Level::Loi);
        assert_eq!(found[0].tt, Some(1));
    }
}
