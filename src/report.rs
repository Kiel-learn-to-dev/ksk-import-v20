//! File báo lỗi (xlsx riêng, không đụng vào file import).

use crate::check::CheckResult;
use crate::convert::{Issue, Level, Output};
use crate::fix::Change;
use crate::import_file::ImportFile;
use crate::validate;
use crate::source::Source;
use crate::template::Template;
use rust_xlsxwriter::{Color, Format, FormatBorder, Workbook};
use std::collections::BTreeMap;
use std::path::Path;

fn e<T>(r: Result<T, rust_xlsxwriter::XlsxError>) -> Result<(), String> {
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Gộp lỗi theo (mức, trường, nội dung) để hiển thị tóm tắt.
pub fn summarize(issues: &[Issue]) -> Vec<(Level, String, String, usize)> {
    let mut m: BTreeMap<(Level, String, String), usize> = BTreeMap::new();
    for i in issues {
        *m.entry((i.level, i.field.clone(), i.msg.clone())).or_default() += 1;
    }
    let mut v: Vec<_> = m.into_iter().map(|((l, f, msg), n)| (l, f, msg, n)).collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then(b.3.cmp(&a.3)));
    v
}

pub fn write(path: &Path, src: &Source, tpl: &Template, out: &Output, out_file: &Path) -> Result<(), String> {
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold().set_background_color(Color::RGB(0xD9E1F2)).set_border(FormatBorder::Thin);
    let orange = Format::new().set_font_color(Color::RGB(0xB45F06));
    let red = Format::new().set_font_color(Color::RGB(0xC00000)).set_bold();
    let plain = Format::new();
    let level_fmt = |l: Level| match l {
        Level::Loi => &red,
        Level::CanhBao => &orange,
        Level::ThongTin => &plain,
    };

    // Tóm tắt
    let ws = wb.add_worksheet();
    e(ws.set_name("Tóm tắt"))?;
    let n_err = out.issues.iter().filter(|i| i.level == Level::Loi).count();
    let n_warn = out.issues.iter().filter(|i| i.level == Level::CanhBao).count();
    let info = [
        ("File nguồn", src.path.display().to_string()),
        ("Sheet nguồn", src.sheet_name.clone()),
        ("Template", tpl.file_name.clone()),
        ("Nhóm", tpl.group.label().to_string()),
        ("File kết quả", out_file.display().to_string()),
        ("Số hồ sơ", out.rows.len().to_string()),
        ("Số lỗi (chặn import)", n_err.to_string()),
        ("Số cảnh báo", n_warn.to_string()),
    ];
    for (r, (k, v)) in info.iter().enumerate() {
        e(ws.write_string_with_format(r as u32, 0, *k, &bold))?;
        e(ws.write_string(r as u32, 1, v))?;
    }
    let mut r = info.len() as u32 + 1;
    e(ws.write_string_with_format(r, 0, "Lịch khám theo ngày", &bold))?;
    r += 1;
    for (c, h) in ["Ngày", "Số hồ sơ", "Giờ đầu", "Giờ cuối", "Dời từ ngày trước"].iter().enumerate() {
        e(ws.write_string_with_format(r, c as u16, *h, &bold))?;
    }
    for d in &out.days {
        r += 1;
        e(ws.write_string(r, 0, d.date.format("%d/%m/%Y").to_string()))?;
        e(ws.write_number(r, 1, d.count as f64))?;
        e(ws.write_string(r, 2, d.first_start.map(|t| t.format("%H:%M").to_string()).unwrap_or_default()))?;
        e(ws.write_string(r, 3, d.last_end.map(|t| t.format("%H:%M").to_string()).unwrap_or_default()))?;
        e(ws.write_number(r, 4, d.moved_in as f64))?;
    }
    r += 2;
    e(ws.write_string_with_format(r, 0, "Tổng hợp lỗi và cảnh báo", &bold))?;
    r += 1;
    for (c, h) in ["Mức", "Trường", "Nội dung", "Số dòng"].iter().enumerate() {
        e(ws.write_string_with_format(r, c as u16, *h, &bold))?;
    }
    for (l, f, m, n) in summarize(&out.issues) {
        r += 1;
        e(ws.write_string_with_format(r, 0, l.label(), level_fmt(l)))?;
        e(ws.write_string(r, 1, &f))?;
        e(ws.write_string(r, 2, &m))?;
        e(ws.write_number(r, 3, n as f64))?;
    }
    e(ws.set_column_width(0, 22))?;
    e(ws.set_column_width(1, 28))?;
    e(ws.set_column_width(2, 80))?;

    // Chi tiết
    let ws = wb.add_worksheet();
    e(ws.set_name("Chi tiết"))?;
    let heads = ["Mức", "Luật", "Dòng nguồn", "TT (file import)", "Họ tên", "Cột (file import)", "Trường", "Giá trị gốc", "Nội dung"];
    for (c, h) in heads.iter().enumerate() {
        e(ws.write_string_with_format(0, c as u16, *h, &bold))?;
    }
    for (i, is) in out.issues.iter().enumerate() {
        let r = i as u32 + 1;
        e(ws.write_string_with_format(r, 0, is.level.label(), level_fmt(is.level)))?;
        e(ws.write_string(r, 1, is.rule))?;
        if let Some(x) = is.src_row {
            e(ws.write_number(r, 2, x as f64))?;
        }
        if let Some(x) = is.tt {
            e(ws.write_number(r, 3, x as f64))?;
        }
        e(ws.write_string(r, 4, &is.ho_ten))?;
        e(ws.write_string(r, 5, &is.column))?;
        e(ws.write_string(r, 6, &is.field))?;
        e(ws.write_string(r, 7, &is.value))?;
        e(ws.write_string(r, 8, &is.msg))?;
    }
    for (c, w) in [10, 7, 11, 14, 28, 14, 26, 30, 90].iter().enumerate() {
        e(ws.set_column_width(c as u16, *w))?;
    }
    if !out.issues.is_empty() {
        e(ws.autofilter(0, 0, out.issues.len() as u32, 8))?;
    }
    e(ws.set_freeze_panes(1, 0))?;

    // Ghép cột
    let ws = wb.add_worksheet();
    e(ws.set_name("Ghép cột"))?;
    for (c, h) in ["Cột nguồn", "Trường nguồn", "Cột template", "Trường template"].iter().enumerate() {
        e(ws.write_string_with_format(0, c as u16, *h, &bold))?;
    }
    for (i, m) in out.mapping.iter().enumerate() {
        let r = i as u32 + 1;
        e(ws.write_string(r, 0, &m.src_col))?;
        e(ws.write_string(r, 1, &m.src_field))?;
        e(ws.write_string(r, 2, &m.tgt_col))?;
        e(ws.write_string(r, 3, &m.tgt_field))?;
    }
    e(ws.set_column_width(1, 30))?;
    e(ws.set_column_width(3, 30))?;

    wb.save(path).map_err(|e| format!("Không ghi được file báo lỗi {} (đang mở trong Excel?): {e}", path.display()))
}

/// Tổng hợp kết quả kiểm tra theo luật: (luật, mức, mô tả, số ô, số ô sửa tự động được), Lỗi trước.
pub fn summarize_check(res: &CheckResult) -> Vec<(&'static str, Level, &'static str, usize, usize)> {
    let mut m: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
    for i in &res.issues {
        let e = m.entry(i.rule).or_default();
        e.0 += 1;
        e.1 += i.fix.is_some() as usize;
    }
    let mut v: Vec<_> = m
        .into_iter()
        .map(|(id, (n, f))| (id, validate::level_of(id), validate::rule(id).desc, n, f))
        .collect();
    v.sort_by(|a, b| a.1.cmp(&b.1).then(b.3.cmp(&a.3)));
    v
}

/// File báo lỗi kiểm tra file import: sheet Tóm tắt (theo luật) và Chi tiết (theo ô).
/// `changes` (khi đã sửa tự động): thêm sheet "Đã sửa" (ô, trường, cũ -> mới, luật).
pub fn write_check(path: &Path, file: &ImportFile, tpl: Option<&Template>, res: &CheckResult, changes: Option<&[Change]>) -> Result<(), String> {
    let mut wb = Workbook::new();
    let bold = Format::new().set_bold().set_background_color(Color::RGB(0xD9E1F2)).set_border(FormatBorder::Thin);
    let orange = Format::new().set_font_color(Color::RGB(0xB45F06));
    let red = Format::new().set_font_color(Color::RGB(0xC00000)).set_bold();
    let green = Format::new().set_font_color(Color::RGB(0x2E7D32)).set_bold();
    let plain = Format::new();
    let level_fmt = |l: Level| match l {
        Level::Loi => &red,
        Level::CanhBao => &orange,
        Level::ThongTin => &plain,
    };

    let ws = wb.add_worksheet();
    e(ws.set_name("Tóm tắt"))?;
    let verdict = if res.ready { "SẴN SÀNG IMPORT" } else { "CHƯA IMPORT ĐƯỢC - còn lỗi" };
    let info = [
        ("File kiểm tra", file.path.display().to_string()),
        ("Sheet", file.sheet_name.clone()),
        ("Template", tpl.map(|t| t.file_name.clone()).unwrap_or_else(|| "(không nhận ra)".into())),
        ("Nhóm", tpl.map(|t| t.group.label().to_string()).unwrap_or_default()),
        ("Số dòng dữ liệu", res.rows.to_string()),
        ("Số lỗi (chặn import)", res.errors.to_string()),
        ("Số cảnh báo", res.warnings.to_string()),
    ];
    e(ws.write_string_with_format(0, 0, "Kết luận", &bold))?;
    e(ws.write_string_with_format(0, 1, verdict, if res.ready { &green } else { &red }))?;
    for (r, (k, v)) in info.iter().enumerate() {
        e(ws.write_string_with_format(r as u32 + 1, 0, *k, &bold))?;
        e(ws.write_string(r as u32 + 1, 1, v))?;
    }
    let mut r = info.len() as u32 + 2;
    for (c, h) in ["Luật", "Mức", "Mô tả", "Số ô", "Sửa tự động được"].iter().enumerate() {
        e(ws.write_string_with_format(r, c as u16, *h, &bold))?;
    }
    for (id, l, desc, n, f) in summarize_check(res) {
        r += 1;
        e(ws.write_string(r, 0, id))?;
        e(ws.write_string_with_format(r, 1, l.label(), level_fmt(l)))?;
        e(ws.write_string(r, 2, desc))?;
        e(ws.write_number(r, 3, n as f64))?;
        e(ws.write_number(r, 4, f as f64))?;
    }
    for (c, w) in [22, 60, 70, 10, 16].iter().enumerate() {
        e(ws.set_column_width(c as u16, *w))?;
    }

    let ws = wb.add_worksheet();
    e(ws.set_name("Chi tiết"))?;
    let heads = ["Ô", "Mức", "Luật", "Trường", "Giá trị", "Nội dung", "Sửa tự động", "Giá trị đúng"];
    for (c, h) in heads.iter().enumerate() {
        e(ws.write_string_with_format(0, c as u16, *h, &bold))?;
    }
    for (i, is) in res.issues.iter().enumerate() {
        let r = i as u32 + 1;
        e(ws.write_string(r, 0, &is.cell))?;
        e(ws.write_string_with_format(r, 1, is.level.label(), level_fmt(is.level)))?;
        e(ws.write_string(r, 2, is.rule))?;
        e(ws.write_string(r, 3, &is.field))?;
        e(ws.write_string(r, 4, &is.value))?;
        e(ws.write_string(r, 5, &is.msg))?;
        e(ws.write_string(r, 6, if is.fix.is_some() { "Có" } else { "Không" }))?;
        e(ws.write_string(r, 7, is.fix.as_deref().unwrap_or("")))?;
    }
    for (c, w) in [8, 10, 7, 26, 30, 80, 12, 30].iter().enumerate() {
        e(ws.set_column_width(c as u16, *w))?;
    }
    if !res.issues.is_empty() {
        e(ws.autofilter(0, 0, res.issues.len() as u32, 7))?;
    }
    e(ws.set_freeze_panes(1, 0))?;

    if let Some(changes) = changes {
        let ws = wb.add_worksheet();
        e(ws.set_name("Đã sửa"))?;
        for (c, h) in ["Ô", "Trường", "Giá trị cũ", "Giá trị mới", "Luật"].iter().enumerate() {
            e(ws.write_string_with_format(0, c as u16, *h, &bold))?;
        }
        for (i, ch) in changes.iter().enumerate() {
            let r = i as u32 + 1;
            e(ws.write_string(r, 0, &ch.cell))?;
            e(ws.write_string(r, 1, &ch.field))?;
            e(ws.write_string(r, 2, &ch.old))?;
            e(ws.write_string(r, 3, &ch.new))?;
            e(ws.write_string(r, 4, &ch.rules))?;
        }
        for (c, w) in [8, 26, 35, 35, 14].iter().enumerate() {
            e(ws.set_column_width(c as u16, *w))?;
        }
        e(ws.set_freeze_panes(1, 0))?;
    }

    wb.save(path).map_err(|e| format!("Không ghi được file báo lỗi {} (đang mở trong Excel?): {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(rule: &'static str, level: Level, field: &str) -> Issue {
        Issue { level, rule, src_row: Some(5), tt: Some(1), ho_ten: String::new(), column: "A".into(), field: field.into(), value: String::new(), msg: "m".into() }
    }

    #[test]
    fn summary_lists_errors_before_warnings() {
        let issues = vec![
            issue("F6", Level::CanhBao, "NGAY_SINH"),
            issue("F6", Level::CanhBao, "NGAY_SINH"),
            issue("C1", Level::Loi, "HO_TEN"),
        ];
        let s = summarize(&issues);
        assert_eq!(s[0].0, Level::Loi);
        assert_eq!(s[1].0, Level::CanhBao);
    }
}
