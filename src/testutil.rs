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


/// File tạm trong thư mục tạm của hệ thống, xoá khi ra khỏi phạm vi.
pub struct Tmp(pub PathBuf);
impl Tmp {
    pub fn new(name: &str) -> Self {
        Tmp(std::env::temp_dir().join(format!("ksk_test_{}_{name}.xlsx", std::process::id())))
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// File xlsx tự dựng: 3 dòng đầu như template `t` theo thứ tự cột `order` (chỉ số cột template),
/// rồi `data` ghi dữ liệu (dòng 0-based 3 = dòng Excel 4).
pub fn like_template(t: &Template, name: &str, order: &[usize], data: impl Fn(&mut rust_xlsxwriter::Worksheet)) -> Tmp {
    let tmp = Tmp::new(name);
    let mut wb = rust_xlsxwriter::Workbook::new();
    let ws = wb.add_worksheet();
    for (fc, &tc) in order.iter().enumerate() {
        let c = &t.columns[tc];
        let fc = fc as u16;
        ws.write_string(0, fc, &c.title).unwrap();
        ws.write_string(1, fc, &c.code).unwrap();
        ws.write_string(2, fc, &c.hint).unwrap();
    }
    data(ws);
    wb.save(&tmp.0).unwrap();
    tmp
}

/// Dòng hợp lệ đầy đủ, có địa giới / bác sĩ / chỉ số thật lấy từ danh mục của template
pub fn valid_row() -> Vec<String> {
    let t = tpl(Group::Tu6Den18);
    let mut r = vec![String::new(); t.columns.len()];
    let mut set = |code: &str, v: &str| r[t.col_by_code(code).unwrap().idx] = v.to_string();
    let (tinh_code, tinh_name) = t.provinces[0].clone();
    let (_, xa_code, xa_name) = t.wards.iter().find(|w| w.0 == tinh_code).unwrap().clone();
    let (bs_id, bs_name) = t.doctors[0].clone();
    set("NGAY_VAO", "07:00 20/11/2026");
    set("THOI_GIAN_KET_THUC_KHAM", "07:05 20/11/2026");
    set("HO_TEN", "NGUYỄN VĂN A");
    set("NGAY_SINH", "15/03/2015");
    set("SO_CCCD", "012345678901");
    set("NGAYCAP_CCCD", "01/06/2024");
    set("TINH_CU_TRU", &tinh_name);
    set("MATINH_CU_TRU", &tinh_code);
    set("XA_CU_TRU", &xa_name);
    set("MAXA_CU_TRU", &xa_code);
    set("BAC_SI_KET_LUAN", &bs_name);
    set("ID_BAC_SI_KET_LUAN", &bs_id);
    set("TSGD_MAC_BENH", "Có");
    set("TSGD_MA_BENH", "J45");
    set("CHIEU_CAO", "160");
    set("CAN_NANG", "60");
    set("CHI_SO_BMI", "23,44");
    set("HUYET_AP", "120/80");
    set("MACH", "60 - 80");
    set("DIA_CHI", "SỐ 1 ĐƯỜNG A");
    set("LY_DO_VV", "Khám sức khỏe định kỳ");
    // các trường bắt buộc còn trống: lấy mục đầu của danh mục template
    for c in &t.columns {
        if c.required && r[c.idx].is_empty() {
            if let Some(item) = c.list.as_ref().and_then(|l| l.items.first()) {
                r[c.idx] = item.clone();
            }
        }
    }
    r
}
