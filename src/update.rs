//! Cập nhật từ GitHub Releases: kiểm tra bản mới, tải exe, thay exe đang chạy.
//!
//! Dùng WinHTTP có sẵn trong Windows: theo proxy hệ thống và kho chứng chỉ của Windows
//! (máy trạm y tế hay sau proxy / tường lửa soi TLS), không cần thêm thư viện TLS.
//! Không gọi GitHub API (không JSON, không bị giới hạn lượt gọi):
//! - bản mới nhất: GET github.com/<repo>/releases/latest, KHÔNG theo chuyển hướng,
//!   lấy tag trong header Location (…/releases/tag/v0.2.0);
//! - tải: github.com/<repo>/releases/download/<tag>/<ASSET>, theo chuyển hướng.
//!
//! Thay exe: Windows không cho ghi đè exe đang chạy nhưng cho đổi tên. Tải về `<exe>.new`,
//! đổi exe đang chạy thành `<exe>.old`, đổi `.new` thành tên exe, chạy exe mới rồi thoát.
//! Lần chạy sau xoá `.old`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const REPO: &str = "Kiel-learn-to-dev/ksk-import-v20";
/// Tên file exe đính kèm mỗi bản phát hành
pub const ASSET: &str = "KSK-import-V20.exe";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const HOST: &str = "github.com";

pub type Version = (u32, u32, u32);

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub version: Version,
}

impl Release {
    pub fn is_newer(&self) -> bool {
        parse_version(VERSION).is_some_and(|cur| self.version > cur)
    }
}

pub fn releases_page() -> String {
    format!("https://{HOST}/{REPO}/releases/latest")
}

/// "v0.2.0", "0.2", "V1.2.3" -> (0,2,0) ... So sánh theo số, không theo chuỗi (0.1.10 > 0.1.9).
pub fn parse_version(s: &str) -> Option<Version> {
    let s = s.trim();
    let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
    let mut it = s.split('.');
    let mut num = || -> Option<u32> {
        match it.next() {
            Some(p) => p.parse().ok(),
            None => Some(0),
        }
    };
    let v = (num()?, num()?, num()?);
    it.next().is_none().then_some(v).filter(|_| !s.is_empty())
}

/// Tag trong header Location của …/releases/latest.
/// Chưa có bản phát hành nào thì GitHub chuyển về …/releases (không có tag) -> None.
pub fn tag_from_location(loc: &str) -> Option<String> {
    let (_, rest) = loc.split_once("/releases/tag/")?;
    let tag = rest.split(['?', '#', '/']).next()?.trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

/// Hỏi GitHub bản phát hành mới nhất.
pub fn latest() -> Result<Release, String> {
    let r = http::get(HOST, &format!("/{REPO}/releases/latest"), false, &mut |_, _| {})?;
    match r.status {
        301 | 302 | 303 | 307 | 308 => {
            let loc = r.location.unwrap_or_default();
            let tag = tag_from_location(&loc).ok_or("Chưa có bản phát hành nào trên GitHub")?;
            let version = parse_version(&tag).ok_or(format!("Tag bản phát hành không đúng dạng số phiên bản: {tag}"))?;
            Ok(Release { tag, version })
        }
        404 => Err(format!("Không tìm thấy kho {REPO} trên GitHub")),
        s => Err(format!("GitHub trả về mã {s} khi kiểm tra bản mới")),
    }
}

/// Tải exe của bản `rel` về `<exe>.new` (cùng thư mục với exe đang chạy).
/// `progress(đã tải, tổng)`; tổng = 0 nếu máy chủ không báo.
pub fn download(rel: &Release, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = format!("/{REPO}/releases/download/{}/{ASSET}", rel.tag);
    let r = http::get(HOST, &path, true, progress)?;
    if r.status != 200 {
        return Err(format!("Không tải được {ASSET} của bản {} (mã {})", rel.tag, r.status));
    }
    if let Some(n) = r.length
        && n != r.body.len() as u64
    {
        return Err(format!("Tải thiếu: được {} / {} byte", r.body.len(), n));
    }
    if r.body.len() < 64 * 1024 || !r.body.starts_with(b"MZ") {
        return Err("File tải về không phải chương trình Windows hợp lệ".into());
    }
    let new = sibling(&exe, ".new");
    std::fs::write(&new, &r.body).map_err(|e| format!("Không ghi được {}: {e}", new.display()))?;
    Ok(new)
}

/// Thay exe đang chạy bằng `new`. Trả về đường dẫn exe (đã là bản mới).
pub fn install(new: &Path) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    swap(&exe, new)?;
    Ok(exe)
}

/// exe -> exe.old, new -> exe; hỏng giữa chừng thì trả exe cũ về chỗ.
fn swap(exe: &Path, new: &Path) -> Result<(), String> {
    let old = sibling(exe, ".old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old).map_err(|e| {
        format!("Không thay được file trong thư mục {} ({e}). Hãy chép thư mục chương trình ra nơi ghi được (ví dụ Desktop) hoặc tải bản mới bằng tay.", dir_of(exe))
    })?;
    if let Err(e) = std::fs::rename(new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(format!("Không đặt được bản mới vào chỗ cũ: {e}"));
    }
    Ok(())
}

/// Chạy exe (bản mới) trong một tiến trình riêng.
pub fn launch(exe: &Path) -> Result<(), String> {
    std::process::Command::new(exe).spawn().map(|_| ()).map_err(|e| format!("Không chạy được bản mới: {e}"))
}

/// Xoá `<exe>.old` / `<exe>.new` còn sót. Bản cũ có thể còn đang thoát nên thử lại vài lần ở luồng riêng.
pub fn cleanup() {
    let Ok(exe) = std::env::current_exe() else { return };
    let files: Vec<PathBuf> = [".old", ".new"].iter().map(|s| sibling(&exe, s)).filter(|p| std::fs::remove_file(p).is_err() && p.exists()).collect();
    if files.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            if files.iter().all(|p| std::fs::remove_file(p).is_ok() || !p.exists()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut s: OsString = exe.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

fn dir_of(p: &Path) -> String {
    p.parent().map(|d| d.display().to_string()).unwrap_or_default()
}

/// GET qua HTTPS bằng WinHTTP (đồng bộ; gọi ở luồng nền).
mod http {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Networking::WinHttp::*;

    /// Giới hạn kích thước tải về (exe vài MB)
    const MAX_BODY: usize = 64 << 20;

    pub struct Resp {
        pub status: u32,
        pub location: Option<String>,
        pub length: Option<u64>,
        pub body: Vec<u8>,
    }

    struct H(*mut c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn err(step: &str) -> String {
        let code = unsafe { GetLastError() };
        let why = match code {
            12002 => "hết thời gian chờ",
            12007 => "không phân giải được tên máy chủ (máy có mạng không?)",
            12029 | 12030 => "không kết nối được máy chủ",
            12175 => "lỗi chứng chỉ bảo mật (kiểm tra giờ hệ thống / tường lửa)",
            12180 => "không lấy được cấu hình proxy",
            _ => "",
        };
        if why.is_empty() { format!("Lỗi mạng khi {step} (mã {code})") } else { format!("Lỗi mạng khi {step}: {why} (mã {code})") }
    }

    /// Header dạng chữ của yêu cầu đã nhận phản hồi; không có thì None.
    fn header(req: *mut c_void, level: u32) -> Option<String> {
        unsafe {
            let mut len: u32 = 0;
            WinHttpQueryHeaders(req, level, null(), null_mut(), &mut len, null_mut());
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u16; len as usize / 2 + 1];
            if WinHttpQueryHeaders(req, level, null(), buf.as_mut_ptr() as *mut c_void, &mut len, null_mut()) == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize / 2]))
        }
    }

    pub fn get(host: &str, path: &str, follow: bool, progress: &mut dyn FnMut(u64, u64)) -> Result<Resp, String> {
        unsafe {
            let agent = w(&format!("ksk-import-v20/{}", super::VERSION));
            let mut ses = H(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
            if ses.0.is_null() {
                // Windows cũ (trước 8.1) không có AUTOMATIC_PROXY
                ses = H(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null(), null(), 0));
            }
            if ses.0.is_null() {
                return Err(err("khởi tạo WinHTTP"));
            }
            WinHttpSetTimeouts(ses.0, 15_000, 15_000, 30_000, 60_000);
            let con = H(WinHttpConnect(ses.0, w(host).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0));
            if con.0.is_null() {
                return Err(err("kết nối"));
            }
            let req = H(WinHttpOpenRequest(con.0, w("GET").as_ptr(), w(path).as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE));
            if req.0.is_null() {
                return Err(err("tạo yêu cầu"));
            }
            if !follow {
                let v: u32 = WINHTTP_DISABLE_REDIRECTS;
                WinHttpSetOption(req.0, WINHTTP_OPTION_DISABLE_FEATURE, &v as *const u32 as *const c_void, 4);
            }
            if WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0 {
                return Err(err("gửi yêu cầu"));
            }
            if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
                return Err(err("nhận phản hồi"));
            }
            let mut status: u32 = 0;
            let mut len = 4u32;
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                null_mut(),
            );
            let location = header(req.0, WINHTTP_QUERY_LOCATION);
            let length = header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.trim().parse::<u64>().ok());
            let mut body = Vec::new();
            if status == 200 {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let mut n: u32 = 0;
                    if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut n) == 0 {
                        return Err(err("tải dữ liệu"));
                    }
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&buf[..n as usize]);
                    if body.len() > MAX_BODY {
                        return Err("File tải về quá lớn".into());
                    }
                    progress(body.len() as u64, length.unwrap_or(0));
                }
            }
            Ok(Resp { status, location, length, body })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_parse_and_compare() {
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("V1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("3"), Some((3, 0, 0)));
        assert_eq!(parse_version(" 0.1.10 "), Some((0, 1, 10)));
        assert!(parse_version("0.1.10").unwrap() > parse_version("0.1.9").unwrap());
        for bad in ["", "v", "abc", "1.2.3.4", "1.x", "v1.2-beta"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        assert!(parse_version(VERSION).is_some(), "Cargo version phải đọc được");
    }

    #[test]
    fn newer_only_when_greater() {
        let cur = parse_version(VERSION).unwrap();
        let rel = |v: Version| Release { tag: format!("v{}.{}.{}", v.0, v.1, v.2), version: v };
        assert!(!rel(cur).is_newer());
        assert!(rel((cur.0, cur.1, cur.2 + 1)).is_newer());
        assert!(rel((cur.0 + 1, 0, 0)).is_newer());
        if cur.2 > 0 {
            assert!(!rel((cur.0, cur.1, cur.2 - 1)).is_newer());
        }
    }

    #[test]
    fn tag_in_location() {
        let base = "https://github.com/Kiel-learn-to-dev/ksk-import-v20/releases";
        assert_eq!(tag_from_location(&format!("{base}/tag/v0.2.0")).as_deref(), Some("v0.2.0"));
        assert_eq!(tag_from_location(&format!("{base}/tag/v1.0.0?x=1")).as_deref(), Some("v1.0.0"));
        assert_eq!(tag_from_location(base), None);
        assert_eq!(tag_from_location(&format!("{base}/tag/")), None);
    }

    #[test]
    fn swap_replaces_and_keeps_old() {
        let dir = std::env::temp_dir().join(format!("ksk-upd-{}", fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("app.exe");
        let new = sibling(&exe, ".new");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(sibling(&exe, ".old")).unwrap(), b"old");
        assert!(!new.exists());
        // lần 2: .old cũ bị thay
        std::fs::write(&new, b"newer").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
        assert_eq!(std::fs::read(sibling(&exe, ".old")).unwrap(), b"new");
        // thiếu file mới: exe giữ nguyên
        assert!(swap(&exe, &dir.join("khong-co.new")).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
