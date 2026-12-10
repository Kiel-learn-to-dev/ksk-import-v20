//! Kiểm tra toàn bộ file import theo template: cấu trúc (A), kiểu ô (B), vệ sinh (G),
//! rồi các luật C-F, báo theo vị trí ô Excel (ví dụ `H12`).
#![cfg_attr(not(test), allow(dead_code))]

use crate::convert::{Level, DT_FMT};
use crate::fields::{kind, Kind};
use crate::import_file::{Cell, CellKind, ImportFile};
use crate::normalize::is_digits;
use crate::template::{Column, Template};
use crate::validate::{self, level_of};
use crate::xlsx::col_letter;
use chrono::{Duration, NaiveDate, NaiveDateTime};

/// Một vấn đề trong file import.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    /// ô Excel (ví dụ "H12"); rỗng với lỗi cấu trúc
    pub cell: String,
    /// số dòng Excel (0 với lỗi cấu trúc)
    pub excel_row: usize,
    pub rule: &'static str,
    pub level: Level,
    pub field: String,
    pub value: String,
    pub msg: String,
    /// giá trị đúng để sửa tự động (nếu có)
    pub fix: Option<String>,
    /// (chỉ số dòng dữ liệu, cột template); None với lỗi cấu trúc
    pub at: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Default)]
pub struct CheckResult {
    /// chỉ số template khớp
    pub template: Option<usize>,
    /// số dòng dữ liệu
    pub rows: usize,
    pub issues: Vec<Issue>,
    pub errors: usize,
    pub warnings: usize,
    /// không còn Lỗi nào: có thể import
    pub ready: bool,
    /// giá trị từng dòng theo cột template, đã chuẩn hoá ở mức ô (B, G, E, D2)
    pub values: Vec<Vec<String>>,
}

/// File báo lỗi kiểm tra: `<tên>_kiemtra.xlsx` cạnh file import.
pub fn report_path(file: &std::path::Path) -> std::path::PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    file.with_file_name(format!("{stem}_kiemtra.xlsx"))
}

/// Số serial ngày của Excel -> chữ theo định dạng cột (ngày hoặc giờ ngày).
fn from_serial(v: f64, with_time: bool) -> Option<String> {
    if !(1.0..2_958_466.0).contains(&v) {
        return None;
    }
    let base = NaiveDate::from_ymd_opt(1899, 12, 30)?.and_hms_opt(0, 0, 0)?;
    let dt = base + Duration::seconds((v * 86_400.0).round() as i64);
    Some(if with_time { dt.format(DT_FMT).to_string() } else { dt.format(validate::D_FMT).to_string() })
}

/// Luật kiểu ô (B): ô không phải chữ hoặc có công thức.
/// Trả về chữ để đưa vào kiểm tra tiếp, và (luật, nội dung) nếu có vấn đề.
fn cell_type(col: &Column, cell: &Cell) -> (String, Option<(&'static str, &'static str)>) {
    let text = cell.text.clone();
    if cell.formula && col.formula.is_none() {
        return (text, Some(("B3", "Ô chứa công thức - phải là giá trị")));
    }
    let k = kind(col);
    match cell.kind {
        CellKind::Number => match k {
            Kind::Cccd | Kind::Phone | Kind::ProvinceCode | Kind::WardCode => {
                let width = match k {
                    Kind::Phone => 10,
                    Kind::ProvinceCode => 2,
                    Kind::WardCode => 5,
                    _ => 0, // CCCD: bù số 0 khi kiểm tra định dạng (11 số)
                };
                let t = if is_digits(&text) && text.len() < width && width - text.len() <= 1 + (k != Kind::Phone) as usize * 4 {
                    format!("{text:0>width$}")
                } else {
                    text
                };
                (t, Some(("B1", "Ô kiểu Số làm mất số 0 đầu - phải là chữ")))
            }
            Kind::Date | Kind::DateTime => match text.parse::<f64>().ok().and_then(|v| from_serial(v, k == Kind::DateTime)) {
                Some(t) => (t, Some(("B2", "Ô là số serial ngày - phải là chữ đúng định dạng"))),
                None => (text, Some(("B4", "Ô kiểu Số - phải là chữ"))),
            },
            _ => (text, Some(("B4", "Ô kiểu Số - phải là chữ"))),
        },
        CellKind::Date => (text, Some(("B2", "Ô kiểu Ngày - phải là chữ đúng định dạng"))),
        CellKind::Bool => (text, Some(("B4", "Ô kiểu Đúng/Sai - phải là chữ"))),
        CellKind::Text | CellKind::Empty => (text, None),
    }
}

/// Kiểm tra toàn bộ file import. `lanes` = số bàn khám (để xét số ca trùng giờ).
/// Lỗi cấu trúc A1/A2 thì dừng, không kiểm tra từng dòng.
pub fn check(file: &ImportFile, templates: &[Template], lanes: u32) -> CheckResult {
    let mut res = CheckResult { template: file.template, rows: file.rows.len(), ..Default::default() };
    for p in &file.problems {
        res.issues.push(Issue {
            cell: String::new(),
            excel_row: 0,
            rule: p.rule,
            level: level_of(p.rule),
            field: String::new(),
            value: String::new(),
            msg: p.msg.clone(),
            fix: None,
            at: None,
        });
    }
    let stop = file.problems.iter().any(|p| matches!(p.rule, "A1" | "A2"));
    if let (Some(ti), false) = (file.template, stop) {
        res.values = rows(file, &templates[ti], lanes, &mut res.issues);
    }
    res.errors = res.issues.iter().filter(|i| i.level == Level::Loi).count();
    res.warnings = res.issues.iter().filter(|i| i.level == Level::CanhBao).count();
    res.ready = res.template.is_some() && res.errors == 0;
    res
}

fn rows(file: &ImportFile, tpl: &Template, lanes: u32, issues: &mut Vec<Issue>) -> Vec<Vec<String>> {
    let cref = |tc: usize, r: usize| file.col_of[tc].map(|fc| format!("{}{r}", col_letter(fc))).unwrap_or_default();
    let mut values: Vec<Vec<String>> = Vec::with_capacity(file.rows.len());
    let mut found: Vec<(usize, usize, Issue)> = Vec::new(); // (dòng, cột template, vấn đề)
    let push = |found: &mut Vec<(usize, usize, Issue)>, ri: usize, f: validate::Found| {
        let r = file.rows[ri].excel_row;
        let issue = Issue {
            cell: cref(f.col, r),
            excel_row: r,
            rule: f.rule,
            level: f.level,
            field: f.field,
            value: f.value,
            msg: f.msg,
            fix: f.fix,
            at: Some((ri, f.col)),
        };
        found.push((r, f.col, issue));
    };

    for (r, row) in file.rows.iter().enumerate() {
        let cells = file.in_template_order(row);
        let mut out = vec![String::new(); tpl.columns.len()];
        for col in &tpl.columns {
            let Some(cell) = cells[col.idx] else { continue };
            let (text, b) = cell_type(col, cell);
            let (v, fs) = validate::cell(col, &text);
            if let Some((rule, msg)) = b {
                let base = validate::Found {
                    rule,
                    level: level_of(rule),
                    col: col.idx,
                    field: validate::field_name(col).to_string(),
                    value: cell.text.clone(),
                    msg: msg.to_string(),
                    fixed: false,
                    fix: Some(v.clone()),
                };
                push(&mut found, r, base);
            }
            for f in fs {
                if b.is_none_or(|(rule, _)| rule != f.rule) {
                    push(&mut found, r, f);
                }
            }
            out[col.idx] = v;
        }
        // NGAY_VAO bắt buộc trong file import
        if let Some(c) = tpl.col_by_code("NGAY_VAO") {
            if out[c.idx].is_empty() {
                let f = validate::Found {
                    rule: "C1",
                    level: level_of("C1"),
                    col: c.idx,
                    field: c.code.clone(),
                    value: String::new(),
                    msg: format!("Thiếu trường bắt buộc: {}", c.title.trim_end_matches('*').trim()),
                    fixed: false,
                    fix: None,
                };
                push(&mut found, r, f);
            }
        }
        let exam = tpl
            .col_by_code("NGAY_VAO")
            .and_then(|c| NaiveDateTime::parse_from_str(&out[c.idx], DT_FMT).ok())
            .map(|d| d.date());
        for f in validate::row(tpl, &out, exam) {
            push(&mut found, r, f);
        }
        values.push(out);
    }

    for d in validate::duplicate_cccd(tpl, &values) {
        let r = file.rows[d.row].excel_row;
        let others: Vec<String> = d.others.iter().map(|&j| file.rows[j].excel_row.to_string()).collect();
        let issue = Issue {
            cell: cref(d.col, r),
            excel_row: r,
            rule: "F10",
            level: level_of("F10"),
            field: "SO_CCCD".into(),
            value: d.value.clone(),
            msg: format!("CCCD trùng với dòng {}", others.join(", ")),
            fix: None,
            at: Some((d.row, d.col)),
        };
        found.push((r, d.col, issue));
    }
    for (i, f) in validate::overlaps(tpl, &values, lanes) {
        push(&mut found, i, f);
    }
    // giờ kết thúc khám sai định dạng / không sau giờ khám: đề xuất sửa theo giờ khám
    if let Some(ec) = tpl.col_by_code("THOI_GIAN_KET_THUC_KHAM").map(|c| c.idx) {
        for (i, rule, new) in validate::end_time_fixes(tpl, &values) {
            for (_, _, is) in found.iter_mut().filter(|(_, c, is)| *c == ec && is.at == Some((i, ec)) && is.rule == rule && is.fix.is_none()) {
                is.msg = format!("{} - sửa theo giờ khám thành \"{new}\"", is.msg);
                is.fix = Some(new.clone());
            }
        }
    }

    found.sort_by_key(|(r, c, _)| (*r, file.col_of[*c].unwrap_or(usize::MAX)));
    issues.extend(found.into_iter().map(|(_, _, i)| i));
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_file::read;
    use crate::template::Group;
    use crate::testutil::{like_template, templates, tpl, valid_row, Tmp};
    use crate::writer;
    use crate::xlsx::col_letter;
    use rust_xlsxwriter::{ExcelDateTime, Format, Formula, Worksheet};

    fn t() -> &'static Template {
        tpl(Group::Tu6Den18)
    }
    fn idx(code: &str) -> usize {
        t().col_by_code(code).unwrap().idx
    }
    /// Ô Excel của cột `code` ở dòng Excel `row` (file có cột đúng thứ tự template)
    fn at(code: &str, row: usize) -> String {
        format!("{}{row}", col_letter(idx(code)))
    }

    /// File do app xuất ra với các dòng cho trước
    fn app_file(name: &str, rows: &[Vec<String>]) -> (Tmp, CheckResult) {
        let tmp = Tmp::new(name);
        writer::write(t(), rows, &tmp.0).unwrap();
        let f = read(&tmp.0, templates()).unwrap();
        let r = check(&f, templates(), 1);
        (tmp, r)
    }

    /// File tự dựng: dòng 4 là `valid_row()` dạng chữ, rồi `data` ghi đè một số ô
    fn hand_file(name: &str, data: impl Fn(&mut Worksheet)) -> CheckResult {
        let order: Vec<usize> = (0..t().columns.len()).collect();
        let tmp = like_template(t(), name, &order, |ws| {
            for (c, v) in valid_row().iter().enumerate() {
                if !v.is_empty() {
                    ws.write_string(3, c as u16, v).unwrap();
                }
            }
            data(ws);
        });
        let f = read(&tmp.0, templates()).unwrap();
        check(&f, templates(), 1)
    }

    fn hits<'a>(r: &'a CheckResult, rule: &str) -> Vec<&'a Issue> {
        r.issues.iter().filter(|i| i.rule == rule).collect()
    }

    #[test]
    fn file_just_written_by_app_has_no_a_b_g_errors_and_is_ready() {
        let (_tmp, r) = app_file("app", &[valid_row()]);
        let bad: Vec<_> = r.issues.iter().filter(|i| matches!(&i.rule[..1], "A" | "B" | "G")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(r.template.map(|i| templates()[i].group), Some(Group::Tu6Den18));
        assert_eq!(r.rows, 1);
        assert!(r.ready, "{:?}", r.issues);
        assert_eq!(r.errors, 0);
    }

    #[test]
    fn b1_number_cell_losing_leading_zero_is_reported_at_its_cell() {
        let r = hand_file("b1", |ws| {
            ws.write_number(3, idx("SO_CCCD") as u16, 12345678901.0).unwrap();
            ws.write_number(3, idx("MATINH_CU_TRU") as u16, 1.0).unwrap();
        });
        let b1 = hits(&r, "B1");
        assert_eq!(b1.len(), 2, "{b1:?}");
        assert_eq!((b1[0].cell.as_str(), b1[0].fix.as_deref()), (at("SO_CCCD", 4).as_str(), Some("012345678901")));
        assert_eq!(b1[0].level, Level::Loi);
        assert_eq!(b1[1].cell, at("MATINH_CU_TRU", 4));
        assert_eq!(b1[1].fix.as_deref(), Some(format!("{:0>2}", 1).as_str()));
        assert!(!r.ready);
    }

    #[test]
    fn b2_real_date_or_serial_in_date_column_is_reported_with_text_fix() {
        let r = hand_file("b2", |ws| {
            let d = ExcelDateTime::from_ymd(2015, 3, 15).unwrap();
            ws.write_datetime_with_format(3, idx("NGAY_SINH") as u16, &d, &Format::new().set_num_format("dd/mm/yyyy")).unwrap();
            // 45292 = 01/01/2024 dạng số serial
            ws.write_number(3, idx("NGAYCAP_CCCD") as u16, 45292.0).unwrap();
        });
        let b2 = hits(&r, "B2");
        assert_eq!(b2.len(), 2, "{b2:?}");
        assert_eq!((b2[0].cell.as_str(), b2[0].fix.as_deref()), (at("NGAY_SINH", 4).as_str(), Some("15/03/2015")));
        assert_eq!((b2[1].cell.as_str(), b2[1].fix.as_deref()), (at("NGAYCAP_CCCD", 4).as_str(), Some("01/01/2024")));
    }

    #[test]
    fn b3_formula_cell_is_reported() {
        let r = hand_file("b3", |ws| {
            ws.write_formula(3, idx("HO_TEN") as u16, Formula::new("=\"NGUYỄN VĂN A\"").set_result("NGUYỄN VĂN A")).unwrap();
        });
        let b3 = hits(&r, "B3");
        assert_eq!(b3.len(), 1, "{:?}", r.issues);
        assert_eq!((b3[0].cell.as_str(), b3[0].fix.as_deref()), (at("HO_TEN", 4).as_str(), Some("NGUYỄN VĂN A")));
    }

    #[test]
    fn b4_number_cell_in_other_column_is_reported() {
        let r = hand_file("b4", |ws| {
            ws.write_number(3, idx("CHIEU_CAO") as u16, 160.0).unwrap();
        });
        let b4 = hits(&r, "B4");
        assert_eq!(b4.len(), 1, "{:?}", r.issues);
        assert_eq!((b4[0].cell.as_str(), b4[0].fix.as_deref()), (at("CHIEU_CAO", 4).as_str(), Some("160")));
    }

    #[test]
    fn g1_extra_spaces_are_reported_at_their_cell() {
        let r = hand_file("g1", |ws| {
            ws.write_string(3, idx("HO_TEN") as u16, "NGUYỄN VĂN A ").unwrap();
        });
        let g1 = hits(&r, "G1");
        assert_eq!(g1.len(), 1, "{:?}", r.issues);
        assert_eq!((g1[0].cell.as_str(), g1[0].fix.as_deref()), (at("HO_TEN", 4).as_str(), Some("NGUYỄN VĂN A")));
    }

    #[test]
    fn row_rules_are_reported_at_cells_and_counted() {
        let mut bad = valid_row();
        bad[idx("CHI_SO_BMI")] = "30".into(); // F8 cảnh báo
        bad[idx("HO_TEN")] = String::new(); // C1 lỗi
        let (_tmp, r) = app_file("rows", &[valid_row(), bad]);
        assert_eq!(hits(&r, "C1").iter().map(|i| i.cell.clone()).collect::<Vec<_>>(), vec![at("HO_TEN", 5)]);
        assert_eq!(hits(&r, "F8")[0].cell, at("CHI_SO_BMI", 5));
        assert_eq!(r.errors, r.issues.iter().filter(|i| i.level == Level::Loi).count());
        assert_eq!(r.warnings, r.issues.iter().filter(|i| i.level == Level::CanhBao).count());
        assert!(r.errors >= 1 && r.warnings >= 1);
        assert!(!r.ready);
    }

    #[test]
    fn missing_exam_time_is_c1() {
        let mut row = valid_row();
        row[idx("NGAY_VAO")] = String::new();
        let (_tmp, r) = app_file("ngayvao", &[row]);
        assert_eq!(hits(&r, "C1").iter().map(|i| i.cell.clone()).collect::<Vec<_>>(), vec![at("NGAY_VAO", 4)]);
    }

    #[test]
    fn duplicates_and_overlaps_across_rows_are_reported() {
        let (_tmp, r) = app_file("dups", &[valid_row(), valid_row()]);
        let f10: Vec<_> = hits(&r, "F10").iter().map(|i| i.cell.clone()).collect();
        assert_eq!(f10, vec![at("SO_CCCD", 4), at("SO_CCCD", 5)]);
        assert_eq!(hits(&r, "F5").iter().map(|i| i.cell.clone()).collect::<Vec<_>>(), vec![at("NGAY_VAO", 5)]);
    }

    #[test]
    fn broken_structure_stops_before_row_checks() {
        let mut order: Vec<usize> = (0..t().columns.len()).collect();
        order.retain(|&i| t().columns[i].code != "CHIEU_CAO");
        let tmp = like_template(t(), "a2", &order, |ws| {
            ws.write_string(3, 0, "x").unwrap();
        });
        let r = check(&read(&tmp.0, templates()).unwrap(), templates(), 1);
        assert_eq!(r.issues.iter().map(|i| i.rule).collect::<Vec<_>>(), vec!["A2"]);
        assert!(!r.ready);
    }
}
