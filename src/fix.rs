//! Sửa tự động file import theo template: áp dụng mọi luật có cờ sửa tự động,
//! ghi nhật ký thay đổi, ghi file `<tên>_sach.xlsx` (không đụng file gốc) rồi kiểm tra lại.
#![cfg_attr(not(test), allow(dead_code))]

use crate::check::{check, CheckResult};
use crate::convert::{parse_date, reschedule, DaySummary, Mode, Options, Slot, DT_FMT};
use crate::convert::Level;
use crate::normalize::tone_key;
use chrono::NaiveDateTime;
use crate::import_file::read;
use crate::validate;
use crate::xlsx::col_letter;
use crate::writer;
use crate::import_file::ImportFile;
use crate::template::Template;
use std::path::{Path, PathBuf};

/// Một ô đã được sửa.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub cell: String,
    pub field: String,
    pub old: String,
    pub new: String,
    /// các luật đã sửa ô này (ví dụ "G1, E3")
    pub rules: String,
}

#[derive(Debug, Clone)]
pub struct FixResult {
    pub out_file: PathBuf,
    pub changes: Vec<Change>,
    /// kết quả kiểm tra lại file đã sửa
    pub after: CheckResult,
    /// lịch theo ngày sau khi xếp lại giờ (rỗng nếu không xếp)
    pub days: Vec<DaySummary>,
    /// các lô `<tên>_loNN.xlsx` (rỗng nếu không chia)
    pub lots: Vec<Lot>,
    /// file `<tên>_loi.xlsx` và số dòng (khi tách dòng lỗi và có dòng lỗi)
    pub error_file: Option<(PathBuf, usize)>,
    /// file lô / dòng lỗi cũ của lần chạy trước đã xoá
    pub removed: Vec<PathBuf>,
}

/// File đã sửa: `<tên>_sach.xlsx` cạnh file import.
pub fn clean_path(file: &Path) -> PathBuf {
    sibling(file, "_sach")
}

#[derive(Debug, Clone)]
pub struct FixOptions {
    /// số bàn khám (để kiểm tra lại số ca trùng giờ)
    pub lanes: u32,
    /// xếp lại giờ khám: (giờ bắt đầu, thời lượng ca, số bàn...) và cách xếp; None = giữ giờ
    pub schedule: Option<(Options, Mode)>,
    /// chia lô: số dòng mỗi lô (None = không chia)
    pub lot: Option<usize>,
    /// khi chia lô: tách các dòng còn Lỗi ra `<tên>_loi.xlsx`
    pub split_errors: bool,
}

impl FixOptions {
    pub fn lanes(lanes: u32) -> Self {
        FixOptions { lanes, schedule: None, lot: None, split_errors: false }
    }
}

/// Số dòng mỗi lô mặc định (để nhẹ hệ thống khi import)
pub const LOT: usize = 500;

/// Một lô đã ghi.
#[derive(Debug, Clone)]
pub struct Lot {
    pub file: PathBuf,
    pub rows: usize,
    /// kết quả kiểm tra lại lô
    pub after: CheckResult,
}

/// File cạnh file import: `<tên><suffix>.xlsx`
fn sibling(file: &Path, suffix: &str) -> PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    file.with_file_name(format!("{stem}{suffix}.xlsx"))
}

/// Xoá file lô / file dòng lỗi của lần chạy trước (`<tên>_loNN.xlsx`, `<tên>_loi.xlsx`)
/// để không ai import nhầm lô cũ. Chỉ xoá đúng tên tool tạo ra.
fn remove_stale(file: &Path) -> Result<Vec<PathBuf>, String> {
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let re = regex::Regex::new(&format!(r"^{}_(lo\d{{2,}}|loi)\.xlsx$", regex::escape(&stem))).unwrap();
    let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut removed = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| format!("Không đọc được thư mục {}: {e}", dir.display()))?.flatten() {
        if e.file_type().is_ok_and(|t| t.is_file()) && re.is_match(&e.file_name().to_string_lossy()) {
            std::fs::remove_file(e.path()).map_err(|er| format!("Không xoá được lô cũ {} (đang mở trong Excel?): {er}", e.path().display()))?;
            removed.push(e.path());
        }
    }
    removed.sort();
    Ok(removed)
}

/// Ghi các dòng (đánh lại STT từ 1) rồi kiểm tra lại.
fn write_part(tpl: &Template, templates: &[Template], rows: &[&Vec<String>], path: &Path, lanes: u32) -> Result<CheckResult, String> {
    let tt = tpl.columns.iter().find(|c| c.code.is_empty() && tone_key(&c.title) == "tt").map(|c| c.idx);
    let rows: Vec<Vec<String>> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut r = (*r).clone();
            if let Some(c) = tt {
                r[c] = (i + 1).to_string();
            }
            r
        })
        .collect();
    writer::write(tpl, &rows, path)?;
    Ok(check(&read(path, templates)?, templates, lanes))
}

/// Nhãn trong nhật ký cho ô được xếp lại giờ
const SCHED: &str = "Xếp lịch";

/// Xếp lại NGAY_VAO / THOI_GIAN_KET_THUC_KHAM trong `values`.
/// Trả về các ô đã xếp (dòng, cột, nhãn) và tóm tắt theo ngày. Dòng thiếu / sai ngày giữ nguyên.
pub fn reschedule_values(tpl: &Template, values: &mut [Vec<String>], opt: &Options, mode: Mode) -> (Vec<(usize, usize, String)>, Vec<DaySummary>) {
    let Some(sc) = tpl.col_by_code("NGAY_VAO").map(|c| c.idx) else { return (Vec::new(), Vec::new()) };
    let ec = tpl.col_by_code("THOI_GIAN_KET_THUC_KHAM").map(|c| c.idx);
    let dt = |s: &str| NaiveDateTime::parse_from_str(s.trim(), DT_FMT).ok();
    let slots: Vec<Slot> = values
        .iter()
        .map(|r| Slot {
            date: parse_date(&r[sc]).map(|(d, _)| d),
            time: dt(&r[sc]).zip(ec.and_then(|ec| dt(&r[ec]))),
        })
        .collect();
    let (times, days) = reschedule(&slots, opt, mode);
    let mut marks = Vec::new();
    for (r, t) in times.iter().enumerate() {
        let Some((s, e)) = t else { continue };
        let moved = slots[r].date.is_some_and(|d| d < s.date());
        let label = if moved { format!("{SCHED}, F11") } else { SCHED.to_string() };
        for (c, v) in [(Some(sc), s), (ec, e)] {
            if let Some(c) = c {
                values[r][c] = v.format(DT_FMT).to_string();
                marks.push((r, c, label.clone()));
            }
        }
    }
    (marks, days)
}

/// Sửa file import theo kết quả kiểm tra `res`, ghi `<tên>_sach.xlsx` rồi kiểm tra lại.
/// Cấu trúc sai (A1/A2) thì không sửa.
pub fn fix(file: &ImportFile, templates: &[Template], res: &CheckResult, fo: &FixOptions) -> Result<FixResult, String> {
    let ti = res.template.ok_or("Không nhận ra template của file - không sửa tự động được")?;
    if file.problems.iter().any(|p| matches!(p.rule, "A1" | "A2")) {
        return Err("Cấu trúc file sai (thiếu / thừa / sai thứ tự cột) - phải sửa cấu trúc trước".into());
    }
    let tpl = &templates[ti];

    // Mức ô (B, G, E, D2): đã có trong giá trị chuẩn hoá. Mức dòng (F1, F2, F4) và giờ kết thúc
    // khám sai định dạng (E1, đề xuất theo giờ khám): áp đề xuất.
    let end_col = tpl.col_by_code("THOI_GIAN_KET_THUC_KHAM").map(|c| c.idx);
    let mut values = res.values.clone();
    for i in &res.issues {
        if let (Some(v), Some((r, c))) = (&i.fix, i.at) {
            if (i.rule.starts_with('F') || (i.rule == "E1" && Some(c) == end_col)) && validate::rule(i.rule).fixable {
                values[r][c] = v.clone();
            }
        }
    }

    let (marks, days) = match &fo.schedule {
        Some((opt, mode)) => reschedule_values(tpl, &mut values, opt, *mode),
        None => (Vec::new(), Vec::new()),
    };
    let lanes = fo.schedule.as_ref().map_or(fo.lanes, |(o, _)| o.lanes);

    let mut changes = Vec::new();
    for (r, row) in file.rows.iter().enumerate() {
        let cells = file.in_template_order(row);
        for col in &tpl.columns {
            let (c, fc) = (col.idx, file.col_of[col.idx]);
            let old = cells[c].map(|x| x.text.clone()).unwrap_or_default();
            let mut rules: Vec<&str> = Vec::new();
            for i in res.issues.iter().filter(|i| i.at == Some((r, c)) && i.fix.is_some()) {
                if validate::rule(i.rule).fixable && !rules.contains(&i.rule) {
                    rules.push(i.rule);
                }
            }
            if let Some((_, _, label)) = marks.iter().find(|m| m.0 == r && m.1 == c) {
                if old != values[r][c] {
                    rules.push(label.as_str());
                }
            }
            if old != values[r][c] || !rules.is_empty() {
                changes.push(Change {
                    cell: fc.map(|fc| format!("{}{}", col_letter(fc), row.excel_row)).unwrap_or_default(),
                    field: validate::field_name(col).to_string(),
                    old,
                    new: values[r][c].clone(),
                    rules: rules.join(", "),
                });
            }
        }
    }

    let out_file = clean_path(&file.path);
    if out_file == file.path {
        return Err("Tên file đã sửa trùng file gốc".into());
    }
    writer::write(tpl, &values, &out_file)?;
    let after = check(&read(&out_file, templates)?, templates, lanes);

    // Chia lô
    let mut lots = Vec::new();
    let mut error_file = None;
    let mut removed = Vec::new();
    if let Some(n) = fo.lot {
        removed = remove_stale(&file.path)?;
        let bad: std::collections::HashSet<usize> =
            after.issues.iter().filter(|i| i.level == Level::Loi).filter_map(|i| i.at.map(|a| a.0)).collect();
        let (good, err): (Vec<(usize, &Vec<String>)>, Vec<_>) =
            values.iter().enumerate().partition(|(i, _)| !fo.split_errors || !bad.contains(i));
        for (k, chunk) in good.chunks(n.max(1)).enumerate() {
            let rows: Vec<&Vec<String>> = chunk.iter().map(|(_, r)| *r).collect();
            let file_k = sibling(&file.path, &format!("_lo{:02}", k + 1));
            let after = write_part(tpl, templates, &rows, &file_k, lanes)?;
            lots.push(Lot { file: file_k, rows: rows.len(), after });
        }
        if !err.is_empty() {
            let rows: Vec<&Vec<String>> = err.iter().map(|(_, r)| *r).collect();
            let p = sibling(&file.path, "_loi");
            write_part(tpl, templates, &rows, &p, lanes)?;
            error_file = Some((p, rows.len()));
        }
    }
    Ok(FixResult { out_file, changes, after, days, lots, error_file, removed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::Group;
    use crate::testutil::{like_template, templates, tpl, valid_row, Tmp};
    use crate::xlsx::col_letter;
    use rust_xlsxwriter::{ExcelDateTime, Format, Worksheet};

    fn t() -> &'static Template {
        tpl(Group::Tu6Den18)
    }
    fn idx(code: &str) -> usize {
        t().col_by_code(code).unwrap().idx
    }
    fn at(code: &str, row: usize) -> String {
        format!("{}{row}", col_letter(idx(code)))
    }

    /// File tự dựng: dòng 4 là `valid_row()` dạng chữ, rồi `data` ghi đè một số ô
    fn hand_file(name: &str, data: impl Fn(&mut Worksheet)) -> Tmp {
        let order: Vec<usize> = (0..t().columns.len()).collect();
        like_template(t(), name, &order, |ws| {
            for (c, v) in valid_row().iter().enumerate() {
                if !v.is_empty() {
                    ws.write_string(3, c as u16, v).unwrap();
                }
            }
            data(ws);
        })
    }

    /// Các lỗi đều sửa được: B1, B2, G1+E3, D2, F1, F2
    fn fixable(ws: &mut Worksheet) {
        ws.write_number(3, idx("SO_CCCD") as u16, 12345678901.0).unwrap();
        let d = ExcelDateTime::from_ymd(2015, 3, 15).unwrap();
        ws.write_datetime_with_format(3, idx("NGAY_SINH") as u16, &d, &Format::new().set_num_format("dd/mm/yyyy")).unwrap();
        ws.write_string(3, idx("HO_TEN") as u16, " nguyễn  văn a").unwrap();
        ws.write_string(3, idx("GIOI_TINH") as u16, "nam").unwrap();
        ws.write_string(3, idx("MATINH_CU_TRU") as u16, "99").unwrap();
        ws.write_string(3, idx("ID_BAC_SI_KET_LUAN") as u16, "0").unwrap();
    }

    fn run(tmp: &Tmp) -> (CheckResult, FixResult, Tmp) {
        let f = read(&tmp.0, templates()).unwrap();
        let before = check(&f, templates(), 1);
        let r = fix(&f, templates(), &before, &FixOptions::lanes(1)).unwrap();
        let out = Tmp(r.out_file.clone());
        (before, r, out)
    }

    #[test]
    fn file_with_only_fixable_errors_is_ready_after_fixing() {
        let tmp = hand_file("fix_ok", fixable);
        let (before, r, out) = run(&tmp);
        assert!(!before.ready);
        assert!(r.after.ready, "{:?}", r.after.issues);
        assert_eq!(out.0, clean_path(&tmp.0));

        // giá trị sau khi sửa, đọc lại từ file _sach
        let f = read(&out.0, templates()).unwrap();
        let row = f.in_template_order(&f.rows[0]);
        let v = |code: &str| row[idx(code)].map(|c| c.text.clone()).unwrap_or_default();
        let good = valid_row();
        for code in ["SO_CCCD", "NGAY_SINH", "HO_TEN", "MATINH_CU_TRU", "ID_BAC_SI_KET_LUAN"] {
            let want = if code == "SO_CCCD" { "012345678901".to_string() } else { good[idx(code)].clone() };
            assert_eq!(v(code), want, "{code}");
        }
        assert_eq!(v("GIOI_TINH"), "Nam");

        // nhật ký: đúng ô, giá trị cũ -> mới
        let ch = r.changes.iter().find(|c| c.cell == at("HO_TEN", 4)).expect("đổi HO_TEN");
        assert_eq!((ch.old.as_str(), ch.new.as_str()), (" nguyễn  văn a", "NGUYỄN VĂN A"));
        assert!(ch.rules.contains("G1") && ch.rules.contains("E3"), "{}", ch.rules);
        assert!(r.changes.iter().any(|c| c.cell == at("MATINH_CU_TRU", 4) && c.rules.contains("F1")));
        assert!(r.changes.iter().any(|c| c.cell == at("ID_BAC_SI_KET_LUAN", 4) && c.rules.contains("F2")));
    }

    #[test]
    fn unfixable_errors_remain_reported_after_fixing() {
        let tmp = hand_file("fix_left", |ws| {
            fixable(ws);
            ws.clear_cell(3, idx("LY_DO_VV") as u16); // C1
            ws.write_string(3, idx("HUYET_AP") as u16, "120").unwrap(); // E8
        });
        let (_, r, _out) = run(&tmp);
        assert!(!r.after.ready);
        let left: Vec<_> = r.after.issues.iter().map(|i| (i.rule, i.cell.clone())).collect();
        assert!(left.contains(&("C1", at("LY_DO_VV", 4))), "{left:?}");
        assert!(left.contains(&("E8", at("HUYET_AP", 4))), "{left:?}");
        assert!(r.after.issues.iter().all(|i| matches!(i.rule, "C1" | "E8")), "{left:?}");
    }

    #[test]
    fn original_file_is_not_modified() {
        let tmp = hand_file("fix_orig", fixable);
        let before = std::fs::read(&tmp.0).unwrap();
        let (_, _r, _out) = run(&tmp);
        assert_eq!(std::fs::read(&tmp.0).unwrap(), before);
    }

    // ---- Xếp lại giờ khám (T10) ----

    fn time_rows() -> Vec<Vec<String>> {
        let set = |code: &str, v: &str| {
            let mut r = valid_row();
            r[idx(code)] = v.to_string();
            r
        };
        vec![
            valid_row(),                                           // 07:00-07:05
            valid_row(),                                           // trùng giờ -> F5 (1 bàn)
            set("THOI_GIAN_KET_THUC_KHAM", "06:00 20/11/2026"),    // kết thúc trước bắt đầu -> F4
            set("NGAY_VAO", "20/11/2026"),                         // có ngày, thiếu giờ
            set("NGAY_VAO", ""),                                   // thiếu ngày -> không đoán
        ]
    }

    fn fix_times(name: &str, mode: Mode) -> (CheckResult, FixResult, Tmp, Tmp) {
        let tmp = Tmp::new(name);
        crate::writer::write(t(), &time_rows(), &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        let before = check(&f, templates(), 1);
        let sched = Options { lanes: 1, ..crate::testutil::options() };
        let r = fix(&f, templates(), &before, &FixOptions { schedule: Some((sched, mode)), ..FixOptions::lanes(1) }).unwrap();
        let out = Tmp(r.out_file.clone());
        (before, r, tmp, out)
    }

    #[test]
    fn bad_end_time_fixed_from_exam_time_without_rescheduling() {
        let set = |v: &str| {
            let mut r = valid_row();
            r[idx("THOI_GIAN_KET_THUC_KHAM")] = v.to_string();
            r[idx("NGAY_VAO")] = "08:00 20/11/2026".into();
            r
        };
        let rows = vec![valid_row(), set("8h03"), set("20/11/2026"), set("07:30 20/11/2026")];
        let tmp = Tmp::new("fix_end_time");
        crate::writer::write(t(), &rows, &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        let before = check(&f, templates(), 1);
        let e = idx("THOI_GIAN_KET_THUC_KHAM");
        let sug: Vec<_> = before.issues.iter().filter(|i| i.at.is_some_and(|a| a.1 == e)).map(|i| (i.rule, i.fix.clone())).collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(sug, vec![("E1", s("08:03 20/11/2026")), ("E1", s("08:05 20/11/2026")), ("F4", s("08:05 20/11/2026"))]);
        let r = fix(&f, templates(), &before, &FixOptions::lanes(1)).unwrap();
        let _out = Tmp(r.out_file.clone());
        let bad: Vec<_> = r.after.issues.iter().filter(|i| matches!(i.rule, "E1" | "F4")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        // giờ khám giữ nguyên
        assert!(r.after.values[1..].iter().all(|v| v[idx("NGAY_VAO")] == "08:00 20/11/2026"));
        assert_eq!(r.after.values[1][e], "08:03 20/11/2026");
        assert!(r.changes.iter().any(|c| c.cell == at("THOI_GIAN_KET_THUC_KHAM", 6) && c.rules.contains("E1")));
    }

    fn rules_at(r: &CheckResult, code: &str) -> Vec<(&'static str, usize)> {
        r.issues.iter().filter(|i| i.field == code).map(|i| (i.rule, i.excel_row)).collect()
    }

    #[test]
    fn compact_reschedule_clears_f4_f5_and_keeps_missing_date_as_error() {
        let (before, r, _a, _b) = fix_times("fix_compact", Mode::Compact);
        assert!(before.issues.iter().any(|i| i.rule == "F4") && before.issues.iter().any(|i| i.rule == "F5"));
        let bad: Vec<_> = r.after.issues.iter().filter(|i| matches!(i.rule, "F4" | "F5" | "E1")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        // dòng thiếu ngày (dòng Excel 8) vẫn báo lỗi, không bị đoán ngày
        assert_eq!(rules_at(&r.after, "NGAY_VAO"), vec![("C1", 8)]);
        assert!(r.changes.iter().any(|c| c.cell == at("NGAY_VAO", 5) && c.rules.contains("Xếp lịch")));
    }

    #[test]
    fn fill_only_reschedule_keeps_valid_times() {
        let (_, r, _a, out) = fix_times("fix_fill", Mode::FillOnly);
        let f = read(&out.0, templates()).unwrap();
        let v = |row: usize, code: &str| f.in_template_order(&f.rows[row])[idx(code)].map(|c| c.text.clone()).unwrap_or_default();
        assert_eq!(v(0, "NGAY_VAO"), "07:00 20/11/2026");
        assert_eq!(v(0, "THOI_GIAN_KET_THUC_KHAM"), "07:05 20/11/2026");
        let bad: Vec<_> = r.after.issues.iter().filter(|i| matches!(i.rule, "F4" | "E1")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(rules_at(&r.after, "NGAY_VAO").iter().filter(|x| x.0 == "C1").count(), 1);
    }

    // ---- Chia lô (T11) ----

    /// 1.200 dòng hợp lệ, CCCD khác nhau; `bad` = các dòng bỏ trống HO_TEN (Lỗi C1)
    fn many_rows(bad: &[usize]) -> Vec<Vec<String>> {
        (0..1200)
            .map(|i| {
                let mut r = valid_row();
                r[idx("SO_CCCD")] = format!("{:012}", 100_000_000_000u64 + i as u64);
                if bad.contains(&i) {
                    r[idx("HO_TEN")] = String::new();
                }
                r
            })
            .collect()
    }

    fn split_run(name: &str, rows: &[Vec<String>], split_errors: bool) -> (FixResult, Vec<Tmp>) {
        let tmp = Tmp::new(name);
        crate::writer::write(t(), rows, &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        let res = check(&f, templates(), 99);
        let fo = FixOptions { lanes: 99, schedule: None, lot: Some(500), split_errors };
        let r = fix(&f, templates(), &res, &fo).unwrap();
        let mut keep = vec![tmp, Tmp(r.out_file.clone())];
        keep.extend(r.lots.iter().map(|l| Tmp(l.file.clone())));
        keep.extend(r.error_file.iter().map(|(p, _)| Tmp(p.clone())));
        (r, keep)
    }

    fn tt_of(path: &Path) -> Vec<String> {
        let f = read(path, templates()).unwrap();
        f.rows.iter().map(|r| r.cells[0].text.clone()).collect()
    }

    #[test]
    fn rows_are_split_into_lots_of_500_each_ready_and_renumbered() {
        let (r, _keep) = split_run("lots", &many_rows(&[]), false);
        assert_eq!(r.lots.iter().map(|l| l.rows).collect::<Vec<_>>(), vec![500, 500, 200]);
        for l in &r.lots {
            assert!(l.after.ready, "{}: {:?}", l.file.display(), l.after.issues.first());
            assert_eq!(l.after.rows, l.rows);
        }
        assert!(r.lots[1].file.to_string_lossy().ends_with("_lo02.xlsx"));
        let tt = tt_of(&r.lots[1].file);
        assert_eq!((tt[0].as_str(), tt[499].as_str()), ("1", "500"));
        assert!(r.error_file.is_none());
    }

    #[test]
    fn split_errors_moves_rows_with_errors_to_loi_file() {
        let (r, _keep) = split_run("lots_err", &many_rows(&[10, 700]), true);
        assert_eq!(r.lots.iter().map(|l| l.rows).collect::<Vec<_>>(), vec![500, 500, 198]);
        assert!(r.lots.iter().all(|l| l.after.ready));
        let (p, n) = r.error_file.clone().unwrap();
        assert_eq!(n, 2);
        assert!(p.to_string_lossy().ends_with("_loi.xlsx"));
        let f = read(&p, templates()).unwrap();
        assert_eq!(f.rows.len(), 2);
        assert_eq!(tt_of(&p), vec!["1", "2"]);
    }

    #[test]
    fn without_split_errors_rows_with_errors_stay_in_lots() {
        let (r, _keep) = split_run("lots_keep", &many_rows(&[10]), false);
        assert_eq!(r.lots.iter().map(|l| l.rows).collect::<Vec<_>>(), vec![500, 500, 200]);
        assert!(!r.lots[0].after.ready && r.lots[1].after.ready);
    }

    #[test]
    fn stale_lot_and_error_files_from_previous_run_are_removed() {
        let tmp = Tmp::new("lots_stale");
        let stale: Vec<Tmp> = ["_lo04", "_lo12", "_loi"].iter().map(|s| Tmp(sibling(&tmp.0, s))).collect();
        let other = Tmp(sibling(&tmp.0, "_lo04_ghichu")); // không phải file lô của tool -> giữ
        for f in stale.iter().chain([&other]) {
            std::fs::write(&f.0, b"cu").unwrap();
        }
        crate::writer::write(t(), &many_rows(&[]), &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        let res = check(&f, templates(), 99);
        let fo = FixOptions { lanes: 99, schedule: None, lot: Some(500), split_errors: true };
        let r = fix(&f, templates(), &res, &fo).unwrap();
        let _keep: Vec<Tmp> = r.lots.iter().map(|l| Tmp(l.file.clone())).chain([Tmp(r.out_file.clone())]).collect();
        assert_eq!(r.lots.len(), 3);
        for s in &stale {
            assert!(!s.0.exists(), "còn file cũ {}", s.0.display());
        }
        assert!(other.0.exists());
        assert_eq!(r.removed.len(), 3);
    }

    #[test]
    fn broken_structure_is_not_fixed() {
        let mut order: Vec<usize> = (0..t().columns.len()).collect();
        order.retain(|&i| t().columns[i].code != "CHIEU_CAO");
        let tmp = like_template(t(), "fix_a2", &order, |ws| {
            ws.write_string(3, 0, "x").unwrap();
        });
        let f = read(&tmp.0, templates()).unwrap();
        let res = check(&f, templates(), 1);
        assert!(fix(&f, templates(), &res, &FixOptions::lanes(1)).is_err());
        assert!(!clean_path(&tmp.0).exists());
    }
}
