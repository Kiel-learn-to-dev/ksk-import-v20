//! Tiện ích cho test: nạp template thật trong `../template v20`, dựng file nguồn giả trong bộ nhớ.
//! Không dùng dữ liệu người khám thật.

use crate::convert::{Interval, Options};
use crate::source::{Source, SrcRow};
use crate::template::{self, Group, Template};
use chrono::NaiveTime;
use std::path::PathBuf;
use std::sync::OnceLock;

pub fn template_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("template v20")
}

/// Nạp 3 template một lần cho cả bộ test.
pub fn templates() -> &'static [Template] {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        let (t, errs) = template::load_dir(&template_dir());
        assert!(errs.is_empty(), "lỗi nạp template: {errs:?}");
        assert_eq!(t.len(), 3, "cần đủ 3 template trong {}", template_dir().display());
        t
    })
}

pub fn tpl(g: Group) -> &'static Template {
    templates().iter().find(|t| t.group == g).expect("thiếu template")
}

/// File nguồn giả: dòng mã trường = `codes`, mỗi dòng dữ liệu là một mảng giá trị theo đúng thứ tự đó.
pub fn source(codes: &[&str], rows: &[&[&str]]) -> Source {
    Source {
        path: PathBuf::from("gia_lap.xlsx"),
        sheet_name: "Sheet1".into(),
        codes: codes.iter().map(|s| s.to_string()).collect(),
        titles: codes.iter().map(|s| s.to_string()).collect(),
        rows: rows
            .iter()
            .enumerate()
            .map(|(i, r)| SrcRow { excel_row: i + 3, cells: r.iter().map(|s| s.to_string()).collect() })
            .collect(),
    }
}

pub fn options() -> Options {
    Options {
        start: NaiveTime::from_hms_opt(7, 0, 0).unwrap(),
        interval: Interval::Fixed(5),
        lanes: 1,
        doctor: None,
        seed: 1,
    }
}

