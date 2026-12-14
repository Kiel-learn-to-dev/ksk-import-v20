# Kế hoạch: Kiểm tra & sửa file import V20 trước khi import (bản 2)

## Tổng quan

Thêm chế độ **"Kiểm tra & sửa file import"** cho KSK import V20. Đầu vào là một file import theo template V20: do app tạo, đã sửa tay bằng Excel, hoặc do người khác tự làm. Kết quả là kết luận **"Sẵn sàng import"** hoặc **"Còn N lỗi chặn"**.

App còn có thể:
- tự sửa các lỗi sửa được;
- xếp lại giờ khám theo kiểu **dồn lịch**;
- chia file thành các lô tối đa **500 dòng**.

Mục đích là chặn file lỗi ngay trên máy người dùng, không để chúng gửi lên hệ thống V20.

Các luật kiểm tra lấy **từ chính template**: dấu `*` ở tiêu đề, danh mục (data validation dạng list) và dòng hướng dẫn (dòng 3). App áp dụng cùng bộ luật này cho cả lúc chuyển đổi và lúc kiểm tra.

## Quyết định đã chốt

| Vấn đề | Quyết định |
|---|---|
| Loại lỗi | Đọc từ template, xem mục "Danh mục luật" bên dưới |
| Số dòng mỗi lô | **500** |
| Ngày dạng số serial / ô kiểu Date của Excel | **Không chấp nhận.** Phải là chữ đúng định dạng template; sửa tự động thành chữ |
| Tăng số bàn khi ngày đã có giờ | **Dồn lịch lại** |
| Nguyên tắc chung | **Bắt buộc giống template.** Khác template thì sửa cho giống (sửa tự động nếu chắc chắn); không sửa được thì là Lỗi chặn import. Tool sinh ra để ngăn trạm y tế gom dữ liệu từ nhiều nguồn mà không kiểm tra lại |
| Dấu thập phân | **Theo đúng từng cột của template**: cột nào hướng dẫn/ví dụ dùng dấu chấm thì dấu chấm, cột nào ví dụ dùng dấu phẩy thì dấu phẩy. Sai dấu → Lỗi, sửa tự động |
| Mạch | **Một số nguyên** (lần/phút, ví dụ `80`), không phải khoảng — người dùng chốt lại 10/12/2026 (thay các quyết định "số-số" trước đó). `80.0`, `80 l/p`, `80 lần/phút` → sửa tự động thành `80`; khoảng cũ (`75 - 85`, `60-80`, do bản 0.2.x ghi) → sửa tự động thành số giữa; chữ / số lẻ → Lỗi, trạm phải nhập lại |

## Quyết định thiết kế

- **Một bộ luật duy nhất (`validate.rs`).** Chuyển đổi và kiểm tra dùng chung bộ luật này. Mỗi luật có mã (rule id), mức (Lỗi / Cảnh báo) và cờ "sửa tự động được". Mức của luật nằm trong **một bảng**, chỉnh lại không phải sửa logic.
- **Loại trường (FieldKind)** được suy ra từ template:
  - hướng dẫn có `HH:mm DD/MM/YYYY` → ngày giờ;
  - hướng dẫn có `DD/MM/YYYY` → ngày;
  - hướng dẫn có `(IN HOA)` → chữ in hoa;
  - cột có danh mục → danh mục;
  - còn lại tra theo một bảng mã cột: CCCD, điện thoại, số thập phân, huyết áp, mạch, ICD-10, mã tỉnh/xã.
- **Đọc file import có kiểu ô.** Mỗi ô có `{ text, kind: Chữ | Số | Ngày | Công thức | Trống }`. Luật chạy trên lưới dữ liệu trong bộ nhớ, nên phần lớn test không cần file xlsx.
- **Ghi file bằng `writer::write` có sẵn.** Hàm này ghi mọi ô dạng chữ và giữ style, danh mục, công thức của template. **Không bao giờ ghi đè file gốc.**
- **Thứ tự xử lý:** sửa tự động → xếp giờ → chia lô → kiểm tra lại từng file đã ghi.
- **Test:** dùng template thật trong `../template v20` và dữ liệu giả. Không đưa dữ liệu người khám thật vào repo; `.gitignore` đã loại mọi file `*.xlsx`.
- **Bám sát hành vi cũ:** task tách luật (T2) không được làm đổi kết quả chuyển đổi. Các luật mới (T4, T5) sẽ làm tăng số cảnh báo khi chuyển đổi; điều này là chủ ý và được ghi rõ trong commit.

## Danh mục luật (đọc từ 3 template)

Ký hiệu: **L** = Lỗi (chặn import), **CB** = Cảnh báo, **TĐ** = sửa tự động được.

### A. Cấu trúc file (L)
- A1. Không nhận ra template: không thấy dòng mã cột, hoặc khớp dưới 80% số cột.
- A2. Thiếu cột, thừa cột, hoặc sai thứ tự cột so với template.
- A3. Dòng tiêu đề / mã cột / hướng dẫn bị sửa; dữ liệu không bắt đầu từ dòng 4.

### B. Kiểu ô: đúng theo template, mọi ô phải là chữ
- B1. Ô kiểu **Số** ở cột cần giữ số 0 đầu (CCCD, điện thoại, mã tỉnh `01`, mã xã `00167`) → L, TĐ (bù số 0 cho CCCD 11 số, mã tỉnh 1 số, mã xã dưới 5 số).
- B2. Ô kiểu **Ngày** hoặc số serial ở cột ngày / ngày giờ → L, TĐ (đổi về `DD/MM/YYYY` hoặc `HH:mm DD/MM/YYYY`).
- B3. Ô có **công thức**, trừ các cột mà template vốn có công thức (ví dụ `ID_BAC_SI_KET_LUAN`) → L, TĐ (thay bằng giá trị).
- B4. Ô kiểu Số ở các cột còn lại → L, TĐ (đổi sang chữ).

### C. Bắt buộc
- C1. Cột có `*` trong tiêu đề bị trống → L.

### D. Danh mục
- D1. Giá trị không có trong danh mục, ví dụ: giới tính, 56 dân tộc, 35 tỉnh, 3006 xã/phường, 1035 nghề nghiệp, 16 đối tượng, nguồn chi trả, loại KCB, các cột "Mã 0/1/99…", thị lực `10/10`, phân loại sức khoẻ / thể lực, bác sĩ → L.
- D2. Giá trị đúng nhưng khác chính tả hoặc nhập bằng mã (`1` → `Có`, `nam` → `Nam`) → L, TĐ.

### E. Định dạng theo hướng dẫn của template
- E1. `NGAY_VAO`, `THOI_GIAN_KET_THUC_KHAM` không theo `HH:mm DD/MM/YYYY` → L (TĐ nếu đọc được ngày giờ ở dạng khác). Riêng `THOI_GIAN_KET_THUC_KHAM` không đọc được: TĐ theo giờ khám của dòng (còn đọc được giờ như `7h05` thì lấy giờ đó + ngày khám; không thì giờ khám + thời lượng ca tiêu biểu của file, mặc định 4 phút) — yêu cầu người dùng 10/12/2026.
- E2. `NGAY_SINH`, `NGAYCAP_CCCD` không theo `DD/MM/YYYY` → L (TĐ tương tự).
- E3. Họ tên không in hoa (`HO_TEN`, `NGUOI_GIAM_HO`, `HO_TEN_NGUOI_DI_CUNG`) → L, TĐ.
- E4. CCCD / mã định danh không đủ 12 số (hoặc 9 số CMND): `SO_CCCD`, `SO_CCCD_NGH`, `SO_CCCD_NGUOI_DI_CUNG` → L.
- E5. Số điện thoại không phải 10 số bắt đầu bằng 0: `DIEN_THOAI`, `DIEN_THOAI_NGH`, `DIEN_THOAI_NGUOI_DI_CUNG` → L (TĐ: bỏ khoảng trắng / dấu chấm; số 9 chữ số thì bù số 0).
- E6. Cột số dùng **sai dấu thập phân so với template** → L, TĐ (đổi dấu). Dấu của từng cột:
  - **dấu chấm:** `CHIEU_CAO` (hướng dẫn ghi rõ dấu chấm, tối đa 2 chữ số thập phân), cùng các cột đo lường không có ví dụ dùng dấu phẩy: `CAN_NANG`, `CHIEU_DAI`, `VONG_DAU`, `CHU_VI_VONG_CANH_TAY`, `TUAN_THAI`, `CHIEU_DAI_TUOI_SD`, `CAN_NANG_TUOI_SD`;
  - **dấu phẩy** (theo ví dụ của template): `CHI_SO_BMI` (23,43), `NHIET_DO` (36,8), `TAI_*_NOI_THAM` (0,5), `TAI_*_NOI_THUONG` (cùng nhóm thính lực).
- E7. Cột số có giá trị không phải số (chữ, ký tự lạ) → L.
- E8. `HUYET_AP` không theo dạng `số/số` (ví dụ `120/80`) → L.
- E9. `MACH` không theo định dạng người dùng chọn (nút "Mạch" trên giao diện, áp dụng cả 3 loại phiếu; mặc định `số-số` theo hướng dẫn template) → L. Dạng `số-số`: `80` → TĐ `75-85` (x±5), `75 - 85` / `85-75` → TĐ `75-85`. Dạng một số: `80.0`, `80 l/p` → TĐ `80`; khoảng `75 - 85` → TĐ số giữa. Chữ → L, không sửa tự động.
- E10. Mã tỉnh không phải 2 số, mã xã không phải 5 số → L.
- E11. Mã ICD-10 sai dạng: chữ cái + 2 số (+ `.x`), nhiều mã phân cách bằng `;` → L. Mã triệu chứng cũng thuộc ICD-10 (R00–R99), nên dùng chung một mẫu. Phân cách bằng `,` hoặc khoảng trắng, hoặc viết thường → TĐ.

### F. Logic giữa các trường
- F1. Mã tỉnh không khớp tên tỉnh; xã không thuộc tỉnh; mã xã không khớp tên xã → L, TĐ (điền lại từ danh mục).
- F2. `ID_BAC_SI_KET_LUAN` không khớp bác sĩ → L, TĐ.
- F3. Ngày sinh sau ngày khám; ngày cấp CCCD trước ngày sinh hoặc sau ngày khám → L.
- F4. Giờ kết thúc khám không sau giờ khám → L, TĐ (bằng xếp giờ; không xếp giờ thì giờ khám + thời lượng ca tiêu biểu).
- F5. Số ca trùng giờ trong cùng ngày vượt số bàn khám → CB, TĐ (bằng xếp giờ).
- F6. Tuổi tại ngày khám không thuộc nhóm của template → CB (luật đã có).
- F7. Chọn "Có" nhưng bỏ trống trường chi tiết đi kèm → CB. Các cặp:
  - `TSGD_MAC_BENH` → `TSGD_MA_BENH`; `TSBT_MAC_BENH` → `TSBT_MA_BENH`;
  - `TSBT_DANG_DIEU_TRI_BENH` → `BENH_DANG_DIEU_TRI` / `TSBT_MA_BENH`; `TSBT_BENH_KHAC` → `TSBT_MA_BENH_KHAC`;
  - `SAN_KHOA` = Không → `SAN_KHOA_KHONG_BT`; `TIEM_CHUNG_CAC_LOAI_KHAC` = Được tiêm → `TIEM_CHUNG_VAC_XIN_KHAC`;
  - `VAN_DE_SUC_KHOE` → `GHI_RO_VAN_DE_SUC_KHOE`; `TSBT_THAI_SAN` → `TSBT_MA_BENH_THAI_SAN`.
- F8. BMI lệch quá 0,5 so với cân nặng / (chiều cao tính bằng m)² → CB.
- F9. Chỉ số ngoài khoảng hợp lý → CB: chiều cao 30–250 cm, cân nặng 1–300 kg, nhiệt độ 34–43 °C, huyết áp tâm thu 50–260 / tâm trương 30–160, mạch 30–220.
- F10. CCCD trùng trong file; người giám hộ / người đi cùng trùng chính người khám; địa chỉ giống mã đối tượng → CB (luật đã có).
- F11. Hồ sơ dời sang ngày sau vì vượt 23:59 → CB (luật đã có).

### I. Thông tin
- I1. Cột nguồn có dữ liệu nhưng template không có cột tương ứng → bỏ qua, chỉ thông báo.

### G. Vệ sinh dữ liệu
- G1. Khoảng trắng ở đầu/cuối, khoảng trắng kép, ký tự ẩn (zero-width, NBSP), xuống dòng trong ô → L, TĐ.

## Thứ tự phụ thuộc

```
T1 ✔ test chốt hành vi
 └─ T2 tách luật -> validate.rs
     └─ T3 bảng luật + mức Lỗi/Cảnh báo
         ├─ T4 luật định dạng E (áp dụng cả lúc chuyển đổi)
         │   └─ T5 luật logic F
         └─ T6 đọc file import + cấu trúc A        (cần T3)
             └─ T7 luật kiểu ô B + vệ sinh G + kiểm tra toàn file  (cần T5)
                 ├─ T8 --check + file báo lỗi kiểm tra
                 ├─ T9 sửa tự động -> _sach.xlsx
                 │   └─ T10 xếp giờ (dồn lịch / chỉ lấp)
                 │       └─ T11 chia lô 500 + --fix
                 └─ T12 tự kiểm tra lại sau chuyển đổi
T13 GUI: trang kiểm tra (cần T8)
 └─ T14 GUI: sửa + xếp giờ + chia lô (cần T11)
```

## Danh sách việc

### Giai đoạn 1: Nền móng và bộ luật

#### Task 1: Khởi tạo git + test chốt hành vi chuyển đổi ✔
- [x] `cargo test` pass, có 11 test mới cho `convert`
- [x] Test không dùng dữ liệu thật

#### Task 2: Tách bộ luật ra `validate.rs` ✔
**Mô tả:** chuyển các luật hiện nằm trong `convert.rs` sang `validate.rs`:
- chuẩn hoá và kiểm tra từng ô: in hoa, CCCD, ngày, danh mục;
- kiểm tra theo dòng: bắt buộc, tuổi, giám hộ trùng, địa chỉ;
- kiểm tra toàn file: trùng CCCD.

Hàm luật nhận dữ liệu **theo cột của template**, nên dùng lại được cho file import. `convert` gọi lại các luật này.

**Tiêu chí nghiệm thu:**
- [x] 11 test của T1 pass, không sửa kỳ vọng
- [x] Chạy `--cli` trên file thật vẫn ra **8783 cảnh báo**, bảng tóm tắt giống hệt trước

**Phụ thuộc:** T1 | **File:** `src/validate.rs`, `src/convert.rs`, `src/main.rs` | **Cỡ:** M

#### Task 3: Bảng luật + mức Lỗi / Cảnh báo ✔
**Mô tả:**
- Thêm `Level::Loi` và `Issue.rule` (mã luật).
- Bảng `RULES`: mã → (mức, sửa tự động được, mô tả).
- File báo lỗi và GUI hiện Lỗi màu đỏ, xếp trước Cảnh báo, đếm riêng hai loại.

**Tiêu chí nghiệm thu:**
- [x] Test: C1, D1, E2, E4 ra mức Lỗi; F6, F10 ra mức Cảnh báo
- [x] Tổng số Lỗi + Cảnh báo trên file thật vẫn là 8783 (5244 Lỗi + 3539 Cảnh báo)

**Phụ thuộc:** T2 | **File:** `src/convert.rs`, `src/validate.rs`, `src/report.rs`, `src/gui.rs` | **Cỡ:** M

#### Task 4: Luật định dạng theo template (E) ✔
**Mô tả:**
- Suy `FieldKind` cho từng cột từ hướng dẫn và bảng mã cột.
- Viết các luật E1–E11; mỗi luật có test cho ít nhất một giá trị đúng và một giá trị sai.
- Luật áp dụng cả lúc chuyển đổi: những gì sửa được thì chuẩn hoá luôn, ví dụ chiều cao `160,5` → `160.5`.

**Tiêu chí nghiệm thu:**
- [x] Mỗi luật E có test đúng/sai (kèm G1, D2)
- [x] `FieldKind` của 3 template khớp bảng trong kế hoạch (test duyệt toàn bộ cột)

**Phụ thuộc:** T3 | **File:** `src/validate.rs`, `src/fields.rs` | **Cỡ:** M

#### Task 5: Luật logic giữa các trường (F) ✔
**Mô tả:** viết F1–F5, F7–F9; F6 và F10 đã có từ trước.

**Tiêu chí nghiệm thu:**
- [ ] Mỗi luật có test; trường hợp hợp lệ không bị báo nhầm

**Phụ thuộc:** T4 | **File:** `src/validate.rs` | **Cỡ:** M

### Mốc kiểm tra: Nền móng
- [ ] `cargo test` pass, build release sạch
- [ ] Chạy trên file thật: số liệu mới được giải thích theo từng luật, và người dùng duyệt danh sách lỗi mới

### Giai đoạn 2: Kiểm tra file import

#### Task 6: Đọc file import + kiểm tra cấu trúc (A) ✔
**Mô tả:** module `import_file.rs`:
- tìm dòng mã cột và chọn template khớp nhất;
- đọc dữ liệu từ dòng 4 thành `Cell { text, kind }`, giữ số dòng Excel;
- báo A1–A3.

**Tiêu chí nghiệm thu:**
- [ ] File do `writer::write` tạo: nhận đúng template, đúng số dòng, mọi ô là Chữ
- [ ] File có ô Số / Ngày thật (tạo bằng rust_xlsxwriter): nhận đúng kiểu
- [ ] Xoá hoặc đổi chỗ cột thì báo A2, có tên cột

**Phụ thuộc:** T3 | **File:** `src/import_file.rs` | **Cỡ:** M

#### Task 7: Luật kiểu ô (B) + vệ sinh (G) + kiểm tra toàn file ✔
**Mô tả:** `check(&ImportFile, &Template) -> CheckResult`: chạy B, G rồi toàn bộ luật C–F theo vị trí ô (ví dụ `H12`).

**Tiêu chí nghiệm thu:**
- [ ] File app vừa xuất ra không có Lỗi nhóm A, B, G
- [ ] Mỗi luật B và G có test báo đúng ô
- [ ] `CheckResult` có `ready`, số Lỗi và số Cảnh báo

**Phụ thuộc:** T5, T6 | **File:** `src/check.rs` | **Cỡ:** M

#### Task 8: `--check` trên dòng lệnh + file báo lỗi kiểm tra ✔
**Mô tả:**
- `--cli --check file.xlsx`: in kết luận và tóm tắt; mã thoát 0 nếu sẵn sàng import, 2 nếu còn Lỗi.
- Ghi file `<tên>_kiemtra.xlsx`: sheet Tóm tắt (theo luật) và sheet Chi tiết (ô, mức, mã luật, trường, giá trị, nội dung, sửa tự động được hay không).

**Tiêu chí nghiệm thu:**
- [ ] Test mã thoát với file sạch và file có lỗi
- [ ] File báo lỗi có đúng số dòng lỗi

**Phụ thuộc:** T7 | **File:** `src/main.rs`, `src/report.rs` | **Cỡ:** S

### Mốc kiểm tra: Kiểm tra file
- [ ] `--check` trên file app vừa xuất ra báo sẵn sàng import (trừ các lỗi dữ liệu gốc)
- [ ] Kiểm tay: mở file bằng Excel, gõ lại CCCD và ngày rồi lưu → `--check` báo đúng ô

### Giai đoạn 3: Sửa tự động, xếp giờ, chia lô

#### Task 9: Sửa tự động → `_sach.xlsx` ✔
**Mô tả:** module `fix.rs` áp dụng mọi luật có cờ sửa tự động (B, D2, E1–E3, E5, E6, F1, F2, G1), ghi nhật ký thay đổi (ô, giá trị cũ → mới), ghi file bằng `writer::write` rồi kiểm tra lại.

**Tiêu chí nghiệm thu:**
- [ ] File chỉ có lỗi sửa được → sau khi sửa: sẵn sàng import
- [ ] Lỗi không sửa được vẫn còn và được báo
- [ ] File gốc không đổi (so sánh hash)

**Phụ thuộc:** T7 | **File:** `src/fix.rs`, `src/main.rs` | **Cỡ:** M

#### Task 10: Xếp giờ khám (dồn lịch / chỉ lấp) ✔
**Mô tả:** thêm `reschedule(entries, opt, mode)` vào `convert.rs`, dùng lại vòng lặp của `schedule`:
- **Dồn lịch** (mặc định): trong mỗi ngày giữ thứ tự theo giờ cũ, dòng thiếu giờ xếp cuối, gán lại giờ liền nhau từ giờ bắt đầu, theo số bàn và thời lượng ca.
- **Chỉ lấp:** giữ giờ hợp lệ, dòng thiếu giờ xếp sau ca cuối của bàn rảnh sớm nhất.

Ghi lại `NGAY_VAO` và `THOI_GIAN_KET_THUC_KHAM`; vượt 23:59 thì dời sang ngày sau, có cảnh báo.

**Tiêu chí nghiệm thu:**
- [ ] Dồn lịch: 1 bàn → 2 bàn thì giờ kết thúc cuối ngày giảm khoảng một nửa, thứ tự trong ngày giữ nguyên
- [ ] Chỉ lấp: giờ hợp lệ giữ nguyên, dòng thiếu nhận giờ không trùng
- [ ] Thiếu hoặc sai **ngày** thì không đoán, báo Lỗi
- [ ] Sau khi xếp, F4 và F5 sạch

**Phụ thuộc:** T9 | **File:** `src/convert.rs`, `src/fix.rs` | **Cỡ:** M

#### Task 11: Chia lô 500 dòng + `--fix` trên dòng lệnh ✔
**Mô tả:**
- Chia sau khi sửa và xếp giờ: `_lo01.xlsx`, `_lo02.xlsx`…, mặc định 500 dòng, STT đánh lại từ 1 trong mỗi lô.
- Tuỳ chọn tách các dòng còn Lỗi ra `_loi.xlsx`.
- Dòng lệnh: `--fix file [--lich don|lap] [--lo 500] [--tach-loi]`.

**Tiêu chí nghiệm thu:**
- [ ] 1.200 dòng → 3 lô 500 / 500 / 200, mỗi lô kiểm tra lại đều sẵn sàng import
- [ ] Có `--tach-loi`: các lô không còn dòng Lỗi; file `_loi` có đủ các dòng đó

**Phụ thuộc:** T10 | **File:** `src/fix.rs`, `src/main.rs` | **Cỡ:** S

#### Task 12: Tự kiểm tra lại sau khi chuyển đổi ✔
**Mô tả:** sau `job::run`, đọc lại file vừa ghi và chạy `check`. Nếu có Lỗi nhóm A, B, G (lỗi do chính app) thì đưa vào kết quả.

**Tiêu chí nghiệm thu:**
- [ ] Test: chuyển đổi dữ liệu giả → kiểm tra lại không có Lỗi nhóm A, B, G

**Phụ thuộc:** T7 | **File:** `src/job.rs` | **Cỡ:** S

### Mốc kiểm tra: Lõi hoàn chỉnh
- [ ] `cargo test` pass
- [ ] `--fix --lich don --lo 500` trên file thật cho ra các lô đều sẵn sàng import (trừ dòng thiếu dữ liệu gốc)

### Giai đoạn 4: Giao diện

#### Task 13: GUI – trang "Kiểm tra & sửa file import" ✔
**Mô tả:**
- Thanh chọn trang: "Chuyển đổi" / "Kiểm tra & sửa".
- Kéo thả file vào; bảng file (template, số dòng, kết luận xanh/đỏ); bảng lỗi theo ô, lọc theo mức; nút xuất báo lỗi và mở file.

**Tiêu chí nghiệm thu:**
- [ ] Kéo file vào thì hiện kết luận và danh sách lỗi
- [ ] Đổi DPI giữa 2 màn hình không vỡ giao diện; RAM khi nghỉ dưới 60 MB

**Phụ thuộc:** T8 | **File:** `src/gui.rs`, `src/gui_check.rs` | **Cỡ:** M

#### Task 14: GUI – sửa tự động, xếp giờ, chia lô ✔
**Mô tả:**
- Ô "Sửa tự động"; khung giờ khám (dùng chung với trang chuyển đổi) kèm chế độ Dồn lịch / Chỉ lấp; "Chia lô [500] dòng"; "Tách dòng lỗi".
- Bảng xem trước lịch cập nhật ngay khi đổi tuỳ chọn; nút "Lưu file sạch".

**Tiêu chí nghiệm thu:**
- [ ] Lịch xem trước khớp với file được lưu
- [ ] Sau khi lưu, hiện kết luận kiểm tra lại cho từng file đầu ra

**Phụ thuộc:** T11, T13 | **File:** `src/gui.rs`, `src/gui_check.rs` | **Cỡ:** M

### Mốc kiểm tra: Hoàn thành
- [ ] Mọi tiêu chí nghiệm thu đạt; `cargo test` pass; build release sạch
- [ ] Kiểm tay trên 2 màn hình (100% / 175%)
- [ ] Người dùng duyệt

## Rủi ro

| Rủi ro | Mức | Giảm thiểu |
|---|---|---|
| Tách luật làm đổi kết quả chuyển đổi | Cao | Test chốt ở T1; T2 phải giữ đúng 8783 cảnh báo |
| Luật mới báo nhầm hàng loạt trên dữ liệu thật | Trung bình | Mốc "Nền móng": chạy trên file thật, người dùng duyệt từng luật; mức nằm trong bảng, chỉnh nhanh |
| Hướng dẫn template không nhất quán giữa các cột (dấu thập phân) | Trung bình | Đã chốt: theo từng cột; bảng dấu của từng cột có test riêng |
| File người khác làm lệch cấu trúc nhiều | Thấp | Báo A1/A2 rồi dừng, không đoán |
| `gui.rs` phình to | Thấp | Tách `gui_check.rs` ở T13 |

## Câu hỏi còn mở
Không còn. Mọi quyết định đã chốt ở bảng "Quyết định đã chốt".
