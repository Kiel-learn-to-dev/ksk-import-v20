# Phát hành và tự cập nhật

## App tự cập nhật thế nào
- Mỗi lần mở, app hỏi GitHub ở luồng nền: `github.com/Kiel-learn-to-dev/ksk-import-v20/releases/latest`.
  Chỉ hỏi người dùng khi có bản mới hơn; lỗi mạng thì im lặng.
- Nút **Kiểm tra cập nhật** ở thanh trên: luôn báo kết quả, lỗi thì mời mở trang tải về.
- Đồng ý cập nhật: tải `KSK-import-V20.exe` của bản mới về `<exe>.new` cạnh exe đang chạy,
  đổi exe đang chạy thành `<exe>.old`, đặt bản mới vào chỗ cũ, chạy bản mới rồi thoát.
  Lần chạy sau xoá `.old`.
- Chỉ thay file exe; thư mục template giữ nguyên.
- Thư mục chương trình không ghi được (ví dụ Program Files) → báo lỗi, mời tải bằng tay.
- Dòng lệnh: `--cli --version`, `--cli --update` (tải và thay exe, không tự chạy lại).
- So sánh phiên bản theo số: tag `v0.2.10` > `v0.2.9`. Tag phải có dạng `vX.Y.Z`.

## Các bước phát hành
1. Tăng `version` trong `Cargo.toml` (ví dụ `0.2.0` → `0.2.1`), commit.
2. `pwsh ./release.ps1 -Notes "Nội dung thay đổi"`:
   chạy test, build release, chép exe ra `../dist/KSK-import-V20.exe`, push, tạo Release `v<version>` đính kèm exe.
   Gọi từ trong PowerShell (`& .\release.ps1 -Notes $n`). Không dùng `pwsh -File ... -Notes "- ..."`:
   ghi chú bắt đầu bằng `-` sẽ bị hiểu là tên tham số và script dừng.
3. Tên file đính kèm phải đúng `KSK-import-V20.exe` (khớp `update::ASSET`).

## Lưu ý
- Proxy đòi đăng nhập (mã 407): lần kiểm tra lúc mở im lặng; nút kiểm tra báo lỗi và mời mở trang tải về.
- Máy đang dùng bản trước v0.2.0 chưa có tính năng cập nhật: phải chép v0.2.0 bằng tay một lần.
- Repo public: không đưa dữ liệu người khám thật vào repo (`.gitignore` đã loại `*.xlsx`).
