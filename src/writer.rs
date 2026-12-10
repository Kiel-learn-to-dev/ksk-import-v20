//! Ghi file kết quả: chép nguyên template, chỉ thay phần dữ liệu của sheet chính.

use crate::template::Template;
use crate::xlsx::{col_letter, xml_escape};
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
            if v.is_empty() {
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
