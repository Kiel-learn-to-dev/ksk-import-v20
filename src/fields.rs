//! Loại dữ liệu của từng cột template, suy ra từ dòng hướng dẫn và mã cột.

use crate::template::Column;

/// Dấu thập phân mà template yêu cầu cho cột số
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sep {
    Dot,
    Comma,
}

impl Sep {
    pub fn ch(self) -> char {
        match self {
            Sep::Dot => '.',
            Sep::Comma => ',',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// HH:mm DD/MM/YYYY
    DateTime,
    /// DD/MM/YYYY
    Date,
    /// Họ tên viết IN HOA
    UpperName,
    Cccd,
    Phone,
    Number(Sep),
    /// số/số, ví dụ 120/80
    BloodPressure,
    /// mạch (lần/phút): "số-số" (75-85) hoặc một số (80), theo lựa chọn trên giao diện
    Pulse,
    /// Mã ICD-10, nhiều mã phân cách bằng ;
    Icd,
    /// 2 chữ số, ví dụ 01
    ProvinceCode,
    /// 5 chữ số, ví dụ 00167
    WardCode,
    /// Cột có danh mục (data validation dạng list)
    List,
}

/// Cột số dùng dấu chấm thập phân: CHIEU_CAO ghi rõ trong hướng dẫn, các cột đo lường khác
/// không có ví dụ dùng dấu phẩy.
const NUM_DOT: &[&str] = &[
    "CHIEU_CAO", "CAN_NANG", "CHIEU_DAI", "VONG_DAU", "CHU_VI_VONG_CANH_TAY", "TUAN_THAI",
    "CHIEU_DAI_TUOI_SD", "CAN_NANG_TUOI_SD", "NHIP_THO",
];
/// Cột số dùng dấu phẩy thập phân, theo ví dụ của template (23,43 / 36,8 / 0,5)
const NUM_COMMA: &[&str] = &[
    "CHI_SO_BMI", "NHIET_DO", "TAI_TRAI_NOI_THUONG", "TAI_TRAI_NOI_THAM", "TAI_PHAI_NOI_THUONG", "TAI_PHAI_NOI_THAM",
];

pub fn kind(col: &Column) -> Kind {
    let code = col.code.as_str();
    let hint = col.hint.to_uppercase();
    if col.list.is_some() {
        return Kind::List;
    }
    if hint.contains("HH:MM DD/MM/YYYY") {
        return Kind::DateTime;
    }
    if hint.contains("DD/MM/YYYY") || matches!(code, "NGAY_SINH" | "NGAYCAP_CCCD") {
        return Kind::Date;
    }
    if hint.contains("(IN HOA)") {
        return Kind::UpperName;
    }
    match code {
        c if c.starts_with("SO_CCCD") => Kind::Cccd,
        c if c.starts_with("DIEN_THOAI") => Kind::Phone,
        c if NUM_DOT.contains(&c) => Kind::Number(Sep::Dot),
        c if NUM_COMMA.contains(&c) => Kind::Number(Sep::Comma),
        "HUYET_AP" => Kind::BloodPressure,
        "MACH" => Kind::Pulse,
        "MATINH_CU_TRU" => Kind::ProvinceCode,
        "MAXA_CU_TRU" => Kind::WardCode,
        _ if hint.contains("ICD-10") => Kind::Icd,
        _ => Kind::Text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::templates;

    /// Loại của mọi cột có mã, trong cả 3 template
    fn all_kinds() -> Vec<(String, Kind)> {
        templates()
            .iter()
            .flat_map(|t| t.columns.iter().filter(|c| !c.code.is_empty()).map(|c| (c.code.clone(), kind(c))))
            .collect()
    }

    #[test]
    fn special_columns_get_the_kind_from_the_plan() {
        let expected: &[(&str, Kind)] = &[
            ("NGAY_VAO", Kind::DateTime),
            ("THOI_GIAN_KET_THUC_KHAM", Kind::DateTime),
            ("NGAY_SINH", Kind::Date),
            ("NGAYCAP_CCCD", Kind::Date),
            ("HO_TEN", Kind::UpperName),
            ("NGUOI_GIAM_HO", Kind::UpperName),
            ("HO_TEN_NGUOI_DI_CUNG", Kind::UpperName),
            ("SO_CCCD", Kind::Cccd),
            ("SO_CCCD_NGH", Kind::Cccd),
            ("SO_CCCD_NGUOI_DI_CUNG", Kind::Cccd),
            ("DIEN_THOAI", Kind::Phone),
            ("DIEN_THOAI_NGH", Kind::Phone),
            ("DIEN_THOAI_NGUOI_DI_CUNG", Kind::Phone),
            ("CHIEU_CAO", Kind::Number(Sep::Dot)),
            ("CAN_NANG", Kind::Number(Sep::Dot)),
            ("CHIEU_DAI", Kind::Number(Sep::Dot)),
            ("VONG_DAU", Kind::Number(Sep::Dot)),
            ("CHU_VI_VONG_CANH_TAY", Kind::Number(Sep::Dot)),
            ("TUAN_THAI", Kind::Number(Sep::Dot)),
            ("NHIP_THO", Kind::Number(Sep::Dot)),
            ("CHI_SO_BMI", Kind::Number(Sep::Comma)),
            ("NHIET_DO", Kind::Number(Sep::Comma)),
            ("TAI_TRAI_NOI_THAM", Kind::Number(Sep::Comma)),
            ("TAI_PHAI_NOI_THUONG", Kind::Number(Sep::Comma)),
            ("HUYET_AP", Kind::BloodPressure),
            ("MACH", Kind::Pulse),
            ("MATINH_CU_TRU", Kind::ProvinceCode),
            ("MAXA_CU_TRU", Kind::WardCode),
            ("KET_LUAN_BENH", Kind::Icd),
            ("TSGD_MA_BENH", Kind::Icd),
            ("TSBT_MA_BENH", Kind::Icd),
            ("GIOI_TINH", Kind::List),
            ("KHONG_KINH_MAT_PHAI", Kind::List),
        ];
        let all = all_kinds();
        for (code, k) in expected {
            let got: Vec<&Kind> = all.iter().filter(|(c, _)| c == code).map(|(_, k)| k).collect();
            assert!(!got.is_empty(), "không thấy cột {code}");
            assert!(got.iter().all(|g| *g == k), "{code}: {got:?} != {k:?}");
        }
    }

    #[test]
    fn other_columns_without_catalog_are_plain_text() {
        let plain = ["LY_DO_VV", "DIA_CHI", "NOICAP_CCCD", "BENH_DANG_DIEU_TRI", "GHI_RO_VAN_DE_SUC_KHOE", "ID_BAC_SI_KET_LUAN"];
        for (code, k) in all_kinds() {
            if plain.contains(&code.as_str()) {
                assert_eq!(k, Kind::Text, "{code}");
            }
        }
    }
}
