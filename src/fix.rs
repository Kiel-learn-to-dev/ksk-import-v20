//! Sửa tự động file import theo template: áp dụng mọi luật có cờ sửa tự động,
//! ghi nhật ký thay đổi, ghi file `<tên>_sach.xlsx` (không đụng file gốc) rồi kiểm tra lại.
#![cfg_attr(not(test), allow(dead_code))]

use crate::check::{check, CheckResult};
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
}

/// File đã sửa: `<tên>_sach.xlsx` cạnh file import.
pub fn clean_path(file: &Path) -> PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    file.with_file_name(format!("{stem}_sach.xlsx"))
}

/// Sửa file import theo kết quả kiểm tra `res`, ghi `<tên>_sach.xlsx` rồi kiểm tra lại.
/// Cấu trúc sai (A1/A2) thì không sửa.
pub fn fix(file: &ImportFile, templates: &[Template], res: &CheckResult, lanes: u32) -> Result<FixResult, String> {
    let ti = res.template.ok_or("Không nhận ra template của file - không sửa tự động được")?;
    if file.problems.iter().any(|p| matches!(p.rule, "A1" | "A2")) {
        return Err("Cấu trúc file sai (thiếu / thừa / sai thứ tự cột) - phải sửa cấu trúc trước".into());
    }
    let tpl = &templates[ti];

    // Mức ô (B, G, E, D2): đã có trong giá trị chuẩn hoá. Mức dòng (F1, F2): áp đề xuất.
    let mut values = res.values.clone();
    for i in &res.issues {
        if let (Some(v), Some((r, c))) = (&i.fix, i.at) {
            if i.rule.starts_with('F') && validate::rule(i.rule).fixable {
                values[r][c] = v.clone();
            }
        }
    }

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
    Ok(FixResult { out_file, changes, after })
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
        let r = fix(&f, templates(), &before, 1).unwrap();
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

    #[test]
    fn broken_structure_is_not_fixed() {
        let mut order: Vec<usize> = (0..t().columns.len()).collect();
        order.retain(|&i| t().columns[i].code != "CHIEU_CAO");
        let tmp = like_template(t(), "fix_a2", &order, |ws| {
            ws.write_string(3, 0, "x").unwrap();
        });
        let f = read(&tmp.0, templates()).unwrap();
        let res = check(&f, templates(), 1);
        assert!(fix(&f, templates(), &res, 1).is_err());
        assert!(!clean_path(&tmp.0).exists());
    }
}
