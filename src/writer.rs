//! Ghi file kết quả: chép nguyên template, chỉ thay phần dữ liệu của sheet chính.

use crate::template::Template;
use crate::xlsx::{col_letter, shift_formula_rows, xml_escape};
use regex::Regex;
use std::io::{Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;

fn build_sheet_xml(tpl: &Template, rows: &[Vec<String>]) -> Result<String, String> {
    let xml = &tpl.sheet_xml;
    let sd_start = xml.find("<sheetData").ok_or("Template thiếu <sheetData>")?;
    let open_end = sd_start + xml[sd_start..].find('>').ok_or("XML hỏng")? + 1;
    let self_closing = xml[..open_end].ends_with("/>");
    let (body, after) = if self_closing {
        ("", &xml[open_end..])
    } else {
        let close = xml.find("</sheetData>").ok_or("XML hỏng")?;
        (&xml[open_end..close], &xml[close + "</sheetData>".len()..])
    };

    let mut out = String::with_capacity(xml.len() + rows.len() * 2000);
    out.push_str(&xml[..sd_start]);
    out.push_str("<sheetData>");

    // giữ dòng 1-3 (tiêu đề, mã trường, hướng dẫn)
    let row_re = Regex::new(r#"(?s)<row r="(\d+)"[^>]*?(?:/>|>.*?</row>)"#).unwrap();
    for m in row_re.captures_iter(body) {
        let r: usize = m[1].parse().unwrap_or(0);
        if r <= 3 {
            out.push_str(m.get(0).unwrap().as_str());
        }
    }

    let attrs = Regex::new(r#"\s*\br="\d+""#).unwrap().replace(&tpl.row4_attrs, "").to_string();
    let ncol = tpl.columns.len();
    for (i, row) in rows.iter().enumerate() {
        let r = i + 4;
        out.push_str(&format!("<row r=\"{r}\""));
        if !attrs.is_empty() {
            out.push(' ');
            out.push_str(&attrs);
        }
        out.push('>');
        for c in 0..ncol {
            let v = row.get(c).map(|s| s.as_str()).unwrap_or("");
            let style = tpl.columns[c].style.as_ref().map(|s| format!(" s=\"{s}\"")).unwrap_or_default();
            let cref = format!("{}{r}", col_letter(c));
            if let Some(f) = &tpl.columns[c].formula {
                // cột template có công thức (mã tỉnh, mã xã, ID bác sĩ...): giữ công thức, dời theo dòng;
                // giá trị app đã tính ghi làm giá trị lưu sẵn để chương trình đọc không tính công thức vẫn thấy
                let f = xml_escape(&shift_formula_rows(f, r as i64 - 4));
                if v.is_empty() {
                    out.push_str(&format!("<c r=\"{cref}\"{style}><f>{f}</f></c>"));
                } else {
                    out.push_str(&format!("<c r=\"{cref}\"{style} t=\"str\"><f>{f}</f><v>{}</v></c>", xml_escape(v)));
                }
            } else if v.is_empty() {
                if !style.is_empty() {
                    out.push_str(&format!("<c r=\"{cref}\"{style}/>"));
                }
            } else {
                out.push_str(&format!(
                    "<c r=\"{cref}\"{style} t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml_escape(v)
                ));
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData>");
    out.push_str(after);

    let last_row = (rows.len() + 3).max(3);
    let dim = format!("<dimension ref=\"A1:{}{}\"", col_letter(ncol.saturating_sub(1)), last_row);
    let out = Regex::new(r#"<dimension ref="[^"]*""#).unwrap().replace(&out, dim.as_str()).to_string();
    Ok(out)
}

pub fn write(tpl: &Template, rows: &[Vec<String>], out_path: &Path) -> Result<(), String> {
    let sheet = build_sheet_xml(tpl, rows)?;
    let f = std::fs::File::open(&tpl.path).map_err(|e| format!("Không mở được template: {e}"))?;
    let mut za = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;

    let tmp = out_path.with_extension("tmp");
    let of = std::fs::File::create(&tmp).map_err(|e| format!("Không tạo được file {}: {e}", tmp.display()))?;
    let mut zw = zip::ZipWriter::new(std::io::BufWriter::new(of));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let has_calc = za.file_names().any(|n| n.as_deref().ok() == Some("xl/calcChain.xml"));

    let res: Result<(), String> = (|| {
        for i in 0..za.len() {
            let name = za.by_index_raw(i).map_err(|e| e.to_string())?.name().map_err(|e| e.to_string())?.to_string();
            if name == tpl.sheet_path {
                zw.start_file(name.as_str(), opts).map_err(|e| e.to_string())?;
                zw.write_all(sheet.as_bytes()).map_err(|e| e.to_string())?;
            } else if name == "xl/calcChain.xml" {
                continue;
            } else if has_calc && (name == "[Content_Types].xml" || name == "xl/_rels/workbook.xml.rels") {
                let mut s = String::new();
                za.by_index(i).map_err(|e| e.to_string())?.read_to_string(&mut s).map_err(|e| e.to_string())?;
                let s = Regex::new(r#"<Override[^>]*calcChain[^>]*/>|<Relationship[^>]*calcChain[^>]*/>"#).unwrap().replace_all(&s, "");
                zw.start_file(name.as_str(), opts).map_err(|e| e.to_string())?;
                zw.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
            } else {
                let f = za.by_index_raw(i).map_err(|e| e.to_string())?;
                zw.raw_copy_file(f).map_err(|e| e.to_string())?;
            }
        }
        zw.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, out_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Không ghi được {} (file đang mở trong Excel?): {e}", out_path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::check;
    use crate::import_file::read;
    use crate::template::Group;
    use crate::testutil::{templates, tpl, valid_row, Tmp};

    #[test]
    fn formula_columns_of_template_keep_formula_shifted_per_row_with_cached_value() {
        let t = tpl(Group::Tu6Den18);
        let rows = vec![valid_row(), valid_row()];
        let out = Tmp::new("writer_formula");
        write(t, &rows, &out.0).unwrap();
        let xml = crate::xlsx::read_zip_text(&out.0, &t.sheet_path).unwrap();
        let cols: Vec<_> = t.columns.iter().filter(|c| c.formula.is_some()).collect();
        assert!(cols.iter().any(|c| c.code == "ID_BAC_SI_KET_LUAN"), "template phải có công thức ở ID bác sĩ");
        for c in &cols {
            let l = col_letter(c.idx);
            for (i, r) in [4usize, 5].iter().enumerate() {
                let f = xml_escape(&shift_formula_rows(c.formula.as_ref().unwrap(), *r as i64 - 4));
                let want = format!("<c r=\"{l}{r}\"");
                let at = xml.find(&want).unwrap_or_else(|| panic!("thiếu ô {l}{r}"));
                let cell = &xml[at..at + xml[at..].find("</c>").unwrap()];
                assert!(cell.contains(&format!("<f>{f}</f>")), "{l}{r}: {cell}");
                assert!(cell.contains(&format!("<v>{}</v>", xml_escape(&rows[i][c.idx]))), "{l}{r}: {cell}");
            }
        }
        // dòng 5 tham chiếu ô dòng 5
        let id = t.col_by_code("ID_BAC_SI_KET_LUAN").unwrap();
        let bs = col_letter(t.col_by_code("BAC_SI_KET_LUAN").unwrap().idx);
        assert!(shift_formula_rows(id.formula.as_ref().unwrap(), 1).contains(&format!("{bs}5")));
        // đọc lại: giá trị vẫn đúng, công thức ở cột template có công thức không bị báo B3
        let f = read(&out.0, templates()).unwrap();
        let res = check(&f, templates(), 1);
        assert!(res.ready, "{:?}", res.issues);
        assert_eq!(res.values[1][id.idx], rows[1][id.idx]);
    }
}
