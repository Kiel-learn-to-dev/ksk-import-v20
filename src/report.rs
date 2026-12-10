//! File báo lỗi (xlsx riêng, không đụng vào file import).

use crate::convert::{Issue, Level, Output};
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
