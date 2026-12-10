# Kế hoạch: Kiểm tra & sửa file import V20 trước khi import

## Tổng quan

Thêm chế độ **"Kiểm tra & sửa file import"** cho KSK import V20. Người dùng đưa vào một file import theo template V20 (do app tạo, đã sửa tay bằng Excel, hoặc người khác tự làm) và nhận kết luận **"Sẵn sàng import"** hoặc **"Còn N lỗi chặn"**.

App có thể:
- tự sửa các lỗi chắc chắn sửa được;
- xếp lại giờ khám theo kiểu **dồn lịch**;
- chia file thành nhiều lô nhỏ.

Mục đích là chặn file lỗi ngay trên máy người dùng, trước khi file được đẩy lên hệ thống V20.

## Quyết định thiết kế

- **Một bộ luật duy nhất (`validate.rs`).** Cả chuyển đổi lẫn kiểm tra đều dùng chung bộ luật này, nên không có hai nơi kiểm tra khác nhau. Trước khi tách luật ra khỏi `convert.rs`, phải viết test chốt hành vi hiện tại (characterization test). Sau khi tách, kết quả chuyển đổi phải giữ nguyên.
- **Đọc file import có kiểu ô.** Mỗi ô ghi lại cả giá trị dạng chữ lẫn kiểu gốc (Chữ / Số / Ngày / Công thức / Trống). Đây là cách phát hiện các ô Excel đã tự đổi kiểu, ví dụ CCCD thành số hoặc ngày thành số serial. Luật kiểm tra chạy trên một lưới dữ liệu trong bộ nhớ, nên phần lớn test không cần file xlsx.
- **Ghi file sạch bằng `writer::write` có sẵn.** Hàm này ghi mọi ô dạng chữ và giữ nguyên style, danh mục, công thức của template. File gốc không bao giờ bị ghi đè; kết quả lưu ra `<tên>_sach.xlsx` và `<tên>_lo01.xlsx`, `<tên>_lo02.xlsx`…
- **Hai mức nghiêm trọng mới:**
  - **Lỗi** (chặn import): sai cấu trúc; thiếu trường bắt buộc; sai định dạng ngày hoặc CCCD; giá trị không có trong danh mục; ô sai kiểu.
  - **Cảnh báo:** các trường hợp còn lại, ví dụ trùng CCCD trong file, tuổi lệch nhóm, dữ liệu nghi nhập nhầm.

  Mức của từng luật nằm trong một bảng riêng, để sau này chỉnh theo thông báo lỗi thật của V20 mà không phải sửa code luật.
- **Xếp giờ có hai chế độ:**
  - **Dồn lịch** (mặc định, theo yêu cầu): trong mỗi ngày, giữ thứ tự theo giờ cũ; các dòng thiếu giờ xếp xuống cuối ngày. Sau đó gán lại giờ liền nhau từ giờ bắt đầu, theo số bàn và thời lượng ca đang chọn. Vì vậy khi tăng số bàn, lịch tự gọn lại.
  - **Chỉ lấp dòng thiếu giờ:** giữ nguyên giờ hợp lệ; dòng thiếu giờ được xếp vào sau ca cuối cùng của bàn rảnh sớm nhất trong ngày.

  Quy tắc vượt 23:59 thì dời sang ngày sau giữ nguyên như hiện nay.
- **Thứ tự xử lý:** sửa tự động → xếp giờ → chia lô → kiểm tra lại từng file đã ghi.
- **Test chạy với template thật** trong `../template v20`. Dữ liệu nguồn trong test là dữ liệu giả do test tự tạo; không đưa dữ liệu người khám thật vào repo hay vào test.
- **Git:** repo đặt ở `ksk-convert/` và chỉ chứa code. `.gitignore` loại bỏ `target/` và mọi file `*.xlsx`, `*.exe`.

## Thứ tự phụ thuộc

```
T1 test chốt hành vi chuyển đổi
 └─ T2 tách luật -> validate.rs
     └─ T3 mức Lỗi/Cảnh báo
         ├─ T4 đọc file import + kiểm cấu trúc
         │   └─ T5 luật kiểu ô + kiểm tra toàn file
         │       ├─ T6 --check + file báo lỗi kiểm tra
         │       └─ T7 sửa tự động -> _sach.xlsx
         │           └─ T8 xếp giờ (dồn lịch / lấp dòng thiếu) + luật giờ
         │               └─ T9 chia lô + --fix
         └─ T10 tự kiểm lại sau chuyển đổi (cần T5)
T11 GUI: trang kiểm tra (cần T6)
 └─ T12 GUI: sửa + xếp giờ + chia lô (cần T9)
```

## Danh sách việc

### Giai đoạn 1: Nền móng

#### Task 1: Khởi tạo git + test chốt hành vi chuyển đổi
**Mô tả:**
- Khởi tạo git repo kèm `.gitignore`, rồi commit trạng thái hiện tại làm mốc.
- Thêm module `testutil` (chỉ biên dịch khi test) gồm: nạp template thật và tạo `Source` giả trong bộ nhớ.
- Viết test chốt hành vi hiện tại của `convert::convert`: giá trị các ô đầu ra và các cảnh báo tóm tắt, cho các tình huống CCCD 11 số, ngày sai, giá trị ngoài danh mục, thiếu trường bắt buộc, trùng CCCD và tuổi lệch nhóm.

**Tiêu chí nghiệm thu:**
- [x] `cargo test` chạy và pass, có ít nhất 6 test mới cho `convert`
- [x] Test không dùng file dữ liệu thật

**Kiểm chứng:** `cargo test`, `cargo build --release`
**Phụ thuộc:** không | **File:** `.gitignore`, `src/testutil.rs`, `src/convert.rs` (tests), `src/main.rs` | **Cỡ:** S

#### Task 2: Tách bộ luật ra `validate.rs`
**Mô tả:**
- Chuyển các luật trong `convert.rs` sang module mới `validate.rs`:
  - chuẩn hoá và kiểm tra từng ô: viết hoa, CCCD, ngày, danh mục;
  - kiểm tra theo dòng: trường bắt buộc, tuổi so với nhóm, người giám hộ trùng, địa chỉ nghi lỗi;
  - kiểm tra toàn file: trùng CCCD.
- `convert` gọi lại các luật này.

**Tiêu chí nghiệm thu:**
- [ ] Toàn bộ test của Task 1 pass, không sửa kỳ vọng
- [ ] Chạy `--cli` trên file thật vẫn ra 8783 cảnh báo với bảng tóm tắt giống hệt trước

**Phụ thuộc:** T1 | **File:** `src/validate.rs`, `src/convert.rs`, `src/main.rs` | **Cỡ:** M

#### Task 3: Thêm mức Lỗi (chặn import)
**Mô tả:**
- Thêm `Level::Loi` và một bảng gán mức cho từng luật (rule id → mức).
- File báo lỗi và GUI hiển thị mức Lỗi màu đỏ, xếp trước Cảnh báo.

**Tiêu chí nghiệm thu:**
- [ ] Test: thiếu trường bắt buộc, ngày sai, ngoài danh mục, CCCD sai được xếp mức Lỗi; trùng CCCD và tuổi lệch nhóm vẫn là Cảnh báo
- [ ] Màn kết quả của GUI hiển thị số Lỗi và số Cảnh báo tách riêng

**Phụ thuộc:** T2 | **File:** `src/convert.rs`, `src/validate.rs`, `src/report.rs`, `src/gui.rs` | **Cỡ:** S

### Mốc kiểm tra: Nền móng
- [ ] `cargo test` pass, build release sạch
- [ ] Kết quả chuyển đổi trên file thật giống trước, chỉ khác nhãn mức

### Giai đoạn 2: Kiểm tra file import

#### Task 4: Đọc file import + kiểm tra cấu trúc
**Mô tả:** module `import_file.rs`:
- Mở xlsx, tìm dòng mã cột và chọn template khớp nhiều cột nhất.
- Đọc từng dòng dữ liệu dạng `Cell { text, kind }`, giữ số dòng Excel.
- Báo lỗi cấu trúc: thiếu cột, thừa cột, sai thứ tự cột, không nhận ra template.

**Tiêu chí nghiệm thu:**
- [ ] Đọc đúng file do `writer::write` tạo: đúng template, đúng số dòng, mọi ô có kiểu Chữ
- [ ] File có ô số hoặc ngày thật (tạo bằng rust_xlsxwriter) được nhận đúng kiểu Số / Ngày
- [ ] Cột bị xoá hoặc đổi chỗ thì báo Lỗi cấu trúc, có tên cột

**Phụ thuộc:** T3 | **File:** `src/import_file.rs`, `src/main.rs` | **Cỡ:** M

#### Task 5: Luật kiểu ô + kiểm tra toàn file
**Mô tả:** hàm `check(&ImportFile, &Template) -> CheckResult` gồm:
- luật kiểu ô: cột dạng chữ (CCCD, điện thoại, mã) mà ô là Số; ngày là serial hoặc kiểu Ngày; ô có công thức; khoảng trắng đầu/cuối; ký tự ẩn; xuống dòng trong ô;
- toàn bộ luật của `validate.rs` theo vị trí ô Excel (ví dụ `F12`).

**Tiêu chí nghiệm thu:**
- [ ] File app vừa xuất ra thì không có Lỗi kiểu ô
- [ ] Mỗi luật kiểu ô có một test riêng, báo đúng ô
- [ ] `CheckResult` cho biết `ready` (không còn Lỗi), số Lỗi và số Cảnh báo

**Phụ thuộc:** T4 | **File:** `src/check.rs`, `src/validate.rs` | **Cỡ:** M

#### Task 6: `--check` trên dòng lệnh + file báo lỗi kiểm tra
**Mô tả:**
- `--cli --check file.xlsx` in kết luận và bảng tóm tắt; mã thoát 0 nếu sẵn sàng import, 2 nếu còn Lỗi.
- Ghi file `<tên>_kiemtra.xlsx` gồm sheet Tóm tắt và sheet Chi tiết (ô, mức, trường, giá trị, nội dung).

**Tiêu chí nghiệm thu:**
- [ ] Test mã thoát cho file sạch và file có lỗi
- [ ] Đọc lại được file báo lỗi, đúng số dòng lỗi

**Phụ thuộc:** T5 | **File:** `src/main.rs`, `src/report.rs` | **Cỡ:** S

### Mốc kiểm tra: Kiểm tra file
- [ ] `--check` trên file app vừa xuất → sẵn sàng import
- [ ] Mở file đó bằng Excel, gõ lại một CCCD và một ngày rồi lưu → `--check` phát hiện đúng ô (kiểm tay)

### Giai đoạn 3: Sửa tự động, xếp giờ, chia lô

#### Task 7: Sửa tự động → `_sach.xlsx`
**Mô tả:** module `fix.rs`:
- Số → chữ; CCCD 11 số thì bù số 0 ở đầu.
- Ngày serial / kiểu Ngày → `DD/MM/YYYY` hoặc `HH:mm DD/MM/YYYY` tuỳ cột.
- Cắt khoảng trắng, bỏ ký tự ẩn, đưa giá trị danh mục về đúng chính tả trong danh mục.
- Ghi nhật ký thay đổi (ô, giá trị cũ → mới).
- Ghi file bằng `writer::write`, rồi chạy kiểm tra lại trên file vừa ghi.

**Tiêu chí nghiệm thu:**
- [ ] File chỉ có lỗi sửa được → sau khi sửa: sẵn sàng import
- [ ] Lỗi không sửa được (thiếu trường bắt buộc, ngoài danh mục) vẫn còn và được báo
- [ ] File gốc không bị đổi (so sánh hash trong test)

**Phụ thuộc:** T5 | **File:** `src/fix.rs`, `src/main.rs` | **Cỡ:** M

#### Task 8: Xếp giờ khám (dồn lịch / chỉ lấp dòng thiếu) + luật kiểm giờ
**Mô tả:**
- Thêm `reschedule(entries, opt, mode)` vào `convert.rs`, dùng lại vòng lặp của `schedule`:
  - **Dồn lịch:** trong mỗi ngày giữ thứ tự theo giờ cũ, dòng thiếu giờ xếp cuối, gán lại giờ liền nhau;
  - **Chỉ lấp:** giữ giờ hợp lệ, xếp dòng thiếu vào sau ca cuối của bàn rảnh sớm nhất.
- Ghi lại `NGAY_VAO` và `THOI_GIAN_KET_THUC_KHAM`.
- Luật kiểm giờ mới: số ca trùng giờ vượt số bàn khám; giờ kết thúc sớm hơn giờ khám; giờ khám trước giờ bắt đầu.

**Tiêu chí nghiệm thu:**
- [ ] Dồn lịch: 1 bàn → 2 bàn thì giờ kết thúc cuối ngày giảm khoảng một nửa, thứ tự trong ngày giữ nguyên
- [ ] Chỉ lấp: các dòng có giờ hợp lệ giữ nguyên giờ, dòng thiếu nhận giờ không trùng
- [ ] Vượt 23:59 thì dời sang ngày sau và có cảnh báo, giống `schedule`
- [ ] Dòng thiếu hoặc sai **ngày** thì không đoán ngày mà báo Lỗi

**Phụ thuộc:** T7 | **File:** `src/convert.rs`, `src/fix.rs`, `src/check.rs` | **Cỡ:** M

#### Task 9: Chia lô + `--fix` trên dòng lệnh
**Mô tả:**
- Chia file sau khi đã sửa và xếp giờ thành các lô tối đa N dòng (`_lo01.xlsx`, …). STT đánh lại từ 1 trong mỗi lô.
- Tuỳ chọn tách các dòng còn Lỗi ra file `_loi.xlsx`.
- Dòng lệnh: `--fix file [--lich don|lap] [--lo N] [--tach-loi]`.

**Tiêu chí nghiệm thu:**
- [ ] 1.200 dòng với N = 500 → 3 lô có 500 / 500 / 200 dòng, mỗi lô kiểm tra lại đều sẵn sàng import
- [ ] Có `--tach-loi` thì các lô không chứa dòng Lỗi; file `_loi` chứa đủ các dòng đó

**Phụ thuộc:** T8 | **File:** `src/fix.rs`, `src/main.rs` | **Cỡ:** S

#### Task 10: Tự kiểm tra lại sau khi chuyển đổi
**Mô tả:** sau `job::run`, đọc lại file vừa ghi và chạy `check`. Nếu có Lỗi kiểu ô hoặc lỗi cấu trúc (tức lỗi của chính app) thì đưa thêm vào kết quả.

**Tiêu chí nghiệm thu:**
- [ ] Test: chuyển đổi dữ liệu giả → kiểm tra lại không có Lỗi kiểu ô hay lỗi cấu trúc

**Phụ thuộc:** T5 | **File:** `src/job.rs` | **Cỡ:** S

### Mốc kiểm tra: Lõi hoàn chỉnh
- [ ] `cargo test` pass; chuỗi `--fix --lich don --lo 500` trên file thật cho ra các lô đều sẵn sàng import (trừ các dòng thiếu dữ liệu gốc)

### Giai đoạn 4: Giao diện

#### Task 11: GUI – trang "Kiểm tra & sửa file import"
**Mô tả:**
- Thêm thanh chọn trang trên cùng: "Chuyển đổi" / "Kiểm tra & sửa".
- Trang kiểm tra gồm: chọn hoặc kéo thả file import, bảng file (template, số dòng, kết luận xanh/đỏ), bảng lỗi theo ô, nút xuất báo lỗi và mở file.

**Tiêu chí nghiệm thu:**
- [ ] Kéo file vào trang kiểm tra thì hiện kết luận và bảng lỗi
- [ ] Đổi DPI khi kéo sang màn khác không vỡ giao diện
- [ ] RAM khi nghỉ dưới 60 MB

**Phụ thuộc:** T6 | **File:** `src/gui.rs` (có thể tách `src/gui/check_page.rs`) | **Cỡ:** M

#### Task 12: GUI – sửa tự động, xếp giờ, chia lô
**Mô tả:**
- Trang kiểm tra có thêm: ô "Sửa tự động"; khung giờ khám (dùng chung với trang chuyển đổi) kèm chọn chế độ Dồn lịch / Chỉ lấp; ô "Chia lô N dòng"; ô "Tách dòng lỗi".
- Bảng xem trước lịch cập nhật ngay khi đổi tuỳ chọn; nút "Lưu file sạch".

**Tiêu chí nghiệm thu:**
- [ ] Xem trước lịch khớp với file được lưu
- [ ] Sau khi lưu, app tự kiểm tra lại và hiện kết luận cho từng file đầu ra

**Phụ thuộc:** T9, T11 | **File:** `src/gui.rs` | **Cỡ:** M

### Mốc kiểm tra: Hoàn thành
- [ ] Mọi tiêu chí nghiệm thu đạt; `cargo test` pass; build release sạch
- [ ] Kiểm tay trên 2 màn hình (100% / 175%)
- [ ] Người dùng duyệt

## Rủi ro

| Rủi ro | Mức | Giảm thiểu |
|---|---|---|
| Tách luật làm đổi kết quả chuyển đổi | Cao | Chốt hành vi bằng test ở T1 trước khi tách; so sánh `--cli` trên file thật |
| Phân mức Lỗi/Cảnh báo chưa khớp với V20 | Trung bình | Mức nằm trong một bảng, chỉnh dễ khi có lỗi thật của V20 |
| Giới hạn số dòng mỗi lần import của V20 chưa rõ | Trung bình | N là tuỳ chọn, mặc định 500 |
| File người khác làm có cấu trúc rất lệch | Thấp | Không nhận ra template thì báo Lỗi cấu trúc rồi dừng, không cố đoán |
| `gui.rs` phình to | Thấp | Tách module trang kiểm tra ở T11 |

## Câu hỏi còn mở (đang dùng mặc định, chỉnh được về sau)
1. V20 báo những lỗi gì khi import thất bại? → mặc định phân mức như mục "Hai mức nghiêm trọng mới" ở trên.
2. Giới hạn số dòng mỗi lần import? → mặc định 500.
3. V20 có nhận ngày dạng số serial không? → mặc định coi là Lỗi, sửa tự động thành chữ.
4. Có kiểm tra file người khác làm không? → có, nhưng file không nhận ra template thì dừng.
5. Tăng số bàn khám khi ngày đã có giờ sẵn → **dồn lịch lại** (đã chốt).
