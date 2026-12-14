//! Giao diện Win32 gốc (user32 + comctl32 v6), nền sáng, không dùng GPU.
#![allow(unsafe_op_in_unsafe_fn, clippy::missing_safety_doc)]

use crate::convert::{self, Interval, Level, Mode, Options};
use crate::fix::FixOptions;
use crate::gui_check::{self, CheckItem, Filter, Tone};
use crate::job::{self, JobResult};
use crate::report;
use crate::source::Source;
use crate::template::{self, Template};
use crate::update;
use crate::validate::{self, PulseFmt};
use chrono::NaiveTime;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ---------- hằng số ----------

const ID_TPL_DIR: u16 = 101;
const ID_TPL_RELOAD: u16 = 102;
const ID_ADD: u16 = 201;
const ID_REMOVE: u16 = 202;
const ID_CLEAR: u16 = 203;
const ID_LV_FILES: u16 = 204;
const ID_CB_TPL: u16 = 205;
const ID_START: u16 = 301;
const ID_LANES: u16 = 302;
const ID_RB_FIXED: u16 = 303;
const ID_FIXED: u16 = 304;
const ID_RB_RANDOM: u16 = 305;
const ID_RMIN: u16 = 306;
const ID_RMAX: u16 = 307;
const ID_REROLL: u16 = 308;
const ID_DOCTOR: u16 = 401;
const ID_RUN: u16 = 402;
const ID_TAB: u16 = 501;
const ID_LV_SCHED: u16 = 502;
const ID_LV_RES: u16 = 503;
const ID_OPEN_OUT: u16 = 504;
const ID_OPEN_REP: u16 = 505;
const ID_OPEN_DIR: u16 = 506;
const ID_PAGE: u16 = 601;
const ID_CHK_ADD: u16 = 611;
const ID_CHK_REMOVE: u16 = 612;
const ID_CHK_CLEAR: u16 = 613;
const ID_LV_CHK_FILES: u16 = 614;
const ID_CHK_FILTER: u16 = 615;
const ID_CHK_EXPORT: u16 = 616;
const ID_CHK_OPEN: u16 = 617;
const ID_CHK_DIR: u16 = 618;
const ID_LV_CHK_ISSUES: u16 = 619;
const ID_CHK_TAB: u16 = 620;
const ID_LV_CHK_SCHED: u16 = 621;
const ID_LV_CHK_OUT: u16 = 622;
const ID_CB_SCHED: u16 = 623;
const ID_RB_COMPACT: u16 = 624;
const ID_RB_FILL: u16 = 625;
const ID_CB_LOT: u16 = 626;
const ID_LOT_N: u16 = 627;
const ID_CB_SPLIT: u16 = 628;
const ID_CHK_SAVE: u16 = 629;
const ID_RB_PULSE_ONE: u16 = 630;
const ID_RB_PULSE_RANGE: u16 = 631;
const ID_UPDATE: u16 = 701;
/// Luồng cập nhật gửi kết quả về cửa sổ chính; lparam = Box<UpdMsg>
const WM_APP_UPDATE: u32 = WM_APP + 1;
const UPDATE_TEXT: &str = "Kiểm tra cập nhật";

const TITLE_CONVERT: &str = "Chuyển file Excel khám sức khoẻ sang template import V20";
const TITLE_CHECK: &str = "Kiểm tra file import V20 trước khi đưa lên hệ thống";

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}
const RED: u32 = rgb(200, 30, 30);
const ORANGE: u32 = rgb(190, 110, 0);
const GREEN: u32 = rgb(20, 130, 50);
const GRAY: u32 = rgb(110, 110, 110);
const ACCENT: u32 = rgb(0, 84, 153);

/// Cột trái rộng cố định (DIP)
const LEFT_W: i32 = 500;
const M: i32 = 12;

// ---------- tiện ích ----------

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Đường dẫn tuyệt đối, dấu \ kiểu Windows (explorer không hiểu "/" hay đường dẫn tương đối)
fn win_path(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    abs.display().to_string().replace('/', "\\")
}

fn open_path(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer").raw_arg(format!("\"{}\"", win_path(p))).spawn();
}

/// Mở thư mục chứa file và chọn sẵn file đó.
/// Phải truyền nguyên dạng /select,"đường dẫn": nếu để Rust tự đặt ngoặc kép bao cả
/// tham số thì explorer không hiểu và mở thư mục Documents.
fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", win_path(p))).spawn();
}

unsafe fn send(h: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    SendMessageW(h, msg, wp, lp)
}

unsafe fn set_text(h: HWND, s: &str) {
    SetWindowTextW(h, w(s).as_ptr());
}

unsafe fn get_text(h: HWND) -> String {
    let n = GetWindowTextLengthW(h);
    let mut buf = vec![0u16; n as usize + 1];
    let got = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}

unsafe fn enable(h: HWND, on: bool) {
    EnableWindow(h, on as i32);
}

unsafe fn show(h: HWND, on: bool) {
    ShowWindow(h, if on { SW_SHOW } else { SW_HIDE });
}

unsafe fn checked(h: HWND) -> bool {
    send(h, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED
}

unsafe fn set_check(h: HWND, on: bool) {
    send(h, BM_SETCHECK, if on { BST_CHECKED as usize } else { 0 }, 0);
}

/// Đọc số nguyên trong ô nhập, giới hạn trong [lo, hi]
unsafe fn read_int(h: HWND, lo: u32, hi: u32) -> u32 {
    get_text(h).trim().parse::<u32>().unwrap_or(lo).clamp(lo, hi)
}

// ---------- màu chữ (dùng ở WM_CTLCOLORSTATIC và custom draw) ----------

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static COLORS: RefCell<HashMap<usize, u32>> = RefCell::new(HashMap::new());
    static BOLD: Cell<HFONT> = const { Cell::new(null_mut()) };
}

fn set_color(h: HWND, c: Option<u32>) {
    COLORS.with(|m| {
        let mut m = m.borrow_mut();
        match c {
            Some(c) => m.insert(h as usize, c),
            None => m.remove(&(h as usize)),
        };
    });
    unsafe {
        InvalidateRect(h, null(), 1);
    }
}

/// lParam của một dòng ListView: bit 0-23 màu, bit 24 = có màu, bit 25 = chữ đậm, bit 32.. = chỉ số file + 1
fn tag(color: Option<u32>, bold: bool, file: Option<usize>) -> isize {
    let mut v: u64 = 0;
    if let Some(c) = color {
        v |= (c as u64 & 0xFF_FFFF) | 1 << 24;
    }
    if bold {
        v |= 1 << 25;
    }
    if let Some(f) = file {
        v |= ((f as u64) + 1) << 32;
    }
    v as isize
}

fn tag_file(p: isize) -> Option<usize> {
    let f = (p as u64) >> 32;
    (f > 0).then(|| (f - 1) as usize)
}

// ---------- ListView ----------

unsafe fn lv_setup(lv: HWND, cols: &[(&str, bool)]) {
    send(
        lv,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        0,
        (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP) as isize,
    );
    SetWindowTheme(lv, w("Explorer").as_ptr(), null());
    for (i, (name, right)) in cols.iter().enumerate() {
        let mut t = w(name);
        let mut c: LVCOLUMNW = zeroed();
        c.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT;
        c.fmt = if *right { LVCFMT_RIGHT } else { LVCFMT_LEFT };
        c.cx = 100;
        c.pszText = t.as_mut_ptr();
        send(lv, LVM_INSERTCOLUMNW, i, &c as *const _ as isize);
    }
}

/// Chia lại độ rộng cột theo tỉ lệ, cột cuối lấy phần còn lại
unsafe fn lv_cols(lv: HWND, fracs: &[f32], dpi: u32) {
    let mut rc: RECT = zeroed();
    GetClientRect(lv, &mut rc);
    let total = (rc.right - GetSystemMetricsForDpi(SM_CXVSCROLL, dpi)).max(100);
    let mut used = 0;
    for (i, f) in fracs.iter().enumerate() {
        let cw = if i + 1 == fracs.len() { (total - used).max(40) } else { (total as f32 * f) as i32 };
        used += cw;
        send(lv, LVM_SETCOLUMNWIDTH, i, cw as isize);
    }
}

unsafe fn lv_add(lv: HWND, cells: &[String], param: isize) -> usize {
    let n = send(lv, LVM_GETITEMCOUNT, 0, 0) as i32;
    let mut t0 = w(&cells[0]);
    let mut it: LVITEMW = zeroed();
    it.mask = LVIF_TEXT | LVIF_PARAM;
    it.iItem = n;
    it.pszText = t0.as_mut_ptr();
    it.lParam = param;
    let row = send(lv, LVM_INSERTITEMW, 0, &it as *const _ as isize) as usize;
    for (i, c) in cells.iter().enumerate().skip(1) {
        let mut t = w(c);
        let mut si: LVITEMW = zeroed();
        si.iSubItem = i as i32;
        si.pszText = t.as_mut_ptr();
        send(lv, LVM_SETITEMTEXTW, row, &si as *const _ as isize);
    }
    row
}

unsafe fn lv_selected(lv: HWND) -> Vec<usize> {
    let mut v = Vec::new();
    let mut i: isize = -1;
    loop {
        i = send(lv, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            break;
        }
        v.push(i as usize);
    }
    v
}

unsafe fn lv_select(lv: HWND, row: usize) {
    let mut it: LVITEMW = zeroed();
    it.stateMask = LVIS_SELECTED;
    it.state = LVIS_SELECTED;
    send(lv, LVM_SETITEMSTATE, row, &it as *const _ as isize);
}

unsafe fn lv_param(lv: HWND, row: usize) -> isize {
    let mut it: LVITEMW = zeroed();
    it.mask = LVIF_PARAM;
    it.iItem = row as i32;
    send(lv, LVM_GETITEMW, 0, &mut it as *mut _ as isize);
    it.lParam
}

unsafe fn lv_begin(lv: HWND) {
    send(lv, WM_SETREDRAW, 0, 0);
    send(lv, LVM_DELETEALLITEMS, 0, 0);
}

unsafe fn lv_end(lv: HWND) {
    send(lv, WM_SETREDRAW, 1, 0);
    InvalidateRect(lv, null(), 1);
}

// ---------- trạng thái ----------

struct FileItem {
    path: PathBuf,
    source: Result<Source, String>,
    tpl: Option<usize>,
    result: Option<Result<JobResult, String>>,
}

#[derive(Clone, Copy)]
struct Ui {
    main: HWND,
    title: HWND,
    tpl_path: HWND,
    tpl_dir: HWND,
    tpl_reload: HWND,
    tpl_lines: [HWND; 4],
    add: HWND,
    remove: HWND,
    clear: HWND,
    drop_hint: HWND,
    lv_files: HWND,
    tpl_for: HWND,
    cb_tpl: HWND,
    lbl_start: HWND,
    start: HWND,
    lbl_lanes: HWND,
    lanes: HWND,
    ud_lanes: HWND,
    rb_fixed: HWND,
    fixed: HWND,
    ud_fixed: HWND,
    fixed_unit: HWND,
    rb_random: HWND,
    rmin: HWND,
    ud_rmin: HWND,
    lbl_to: HWND,
    rmax: HWND,
    ud_rmax: HWND,
    rand_unit: HWND,
    reroll: HWND,
    note: HWND,
    // định dạng mạch, dùng chung 2 trang
    lbl_pulse: HWND,
    rb_pulse_one: HWND,
    rb_pulse_range: HWND,
    doctor: HWND,
    run: HWND,
    tab: HWND,
    lv_sched: HWND,
    lv_res: HWND,
    open_out: HWND,
    open_rep: HWND,
    open_dir: HWND,
    res_hint: HWND,
    // trang "Kiểm tra & sửa"
    page_tab: HWND,
    chk_add: HWND,
    chk_remove: HWND,
    chk_clear: HWND,
    chk_hint: HWND,
    lv_chk_files: HWND,
    chk_filter_lbl: HWND,
    chk_filter: HWND,
    chk_export: HWND,
    chk_open: HWND,
    chk_dir: HWND,
    chk_status: HWND,
    lv_chk_issues: HWND,
    chk_tab: HWND,
    lv_chk_sched: HWND,
    lv_chk_out: HWND,
    chk_note: HWND,
    cb_sched: HWND,
    rb_compact: HWND,
    rb_fill: HWND,
    cb_lot: HWND,
    lot_n: HWND,
    ud_lot: HWND,
    lot_unit: HWND,
    cb_split: HWND,
    chk_save: HWND,
    // thanh trên, hiện ở cả 2 trang
    ver: HWND,
    upd: HWND,
}

impl Ui {
    /// Control của trang chuyển đổi (trừ 2 bảng trong tab, ẩn hiện theo tab)
    fn convert_page(&self) -> Vec<HWND> {
        let mut v = vec![
            self.tpl_path, self.tpl_dir, self.tpl_reload, self.add, self.remove, self.clear, self.drop_hint, self.lv_files, self.tpl_for,
            self.cb_tpl, self.doctor, self.run, self.tab,
        ];
        v.extend(self.tpl_lines);
        v
    }
    /// Khung giờ khám dùng chung cho cả 2 trang
    fn time_controls(&self) -> Vec<HWND> {
        vec![
            self.lbl_start, self.start, self.lbl_lanes, self.lanes, self.ud_lanes, self.rb_fixed, self.fixed, self.ud_fixed, self.fixed_unit,
            self.rb_random, self.rmin, self.ud_rmin, self.lbl_to, self.rmax, self.ud_rmax, self.rand_unit, self.reroll, self.note,
        ]
    }
    /// Chọn định dạng mạch, dùng chung cho cả 2 trang
    fn pulse_controls(&self) -> Vec<HWND> {
        vec![self.lbl_pulse, self.rb_pulse_one, self.rb_pulse_range]
    }
    /// Control của trang kiểm tra (trừ các bảng trong tab, ẩn hiện theo tab)
    fn check_page(&self) -> Vec<HWND> {
        vec![
            self.chk_add, self.chk_remove, self.chk_clear, self.chk_hint, self.lv_chk_files, self.chk_export, self.chk_open, self.chk_dir,
            self.chk_status, self.chk_tab, self.chk_note, self.cb_sched, self.rb_compact, self.rb_fill, self.cb_lot, self.lot_n, self.ud_lot,
            self.lot_unit, self.cb_split, self.chk_save,
        ]
    }
}

fn tone_color(t: Tone) -> Option<u32> {
    match t {
        Tone::Normal => None,
        Tone::Red => Some(RED),
        Tone::Orange => Some(ORANGE),
        Tone::Green => Some(GREEN),
        Tone::Gray => Some(GRAY),
    }
}

struct State {
    ui: Ui,
    all: Vec<HWND>,
    font: HFONT,
    bold: HFONT,
    big: HFONT,
    dpi: u32,
    tab: usize,
    /// Khung các mục (toạ độ thật) + tiêu đề, vẽ trong WM_PAINT
    sections: Vec<(RECT, &'static str)>,
    tpl_dir: Option<PathBuf>,
    templates: Vec<Template>,
    tpl_errors: Vec<String>,
    files: Vec<FileItem>,
    doctors: Vec<String>,
    seed: u64,
    /// 0 = chuyển đổi, 1 = kiểm tra & sửa
    page: usize,
    checks: Vec<CheckItem>,
    /// tab dưới của trang kiểm tra: 0 lỗi, 1 lịch, 2 file đã lưu
    chk_tab: usize,
}

/// Mượn trạng thái; nếu đang được mượn (thông báo phát sinh trong lúc cập nhật) thì bỏ qua.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

impl State {
    fn px(&self, v: i32) -> i32 {
        (v as f32 * self.dpi as f32 / 96.0).round() as i32
    }

    unsafe fn make_fonts(&mut self) {
        for f in [self.font, self.bold, self.big] {
            if !f.is_null() {
                DeleteObject(f);
            }
        }
        let face = w("Segoe UI");
        let mk = |size: i32, bold: bool| {
            CreateFontW(
                -size,
                0,
                0,
                0,
                if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                face.as_ptr(),
            )
        };
        self.font = mk(self.px(13), false);
        self.bold = mk(self.px(13), true);
        self.big = mk(self.px(20), true);
        BOLD.with(|b| b.set(self.bold));
        let u = self.ui;
        for &h in &self.all {
            let f = if h == u.title {
                self.big
            } else if h == u.run || h == u.chk_save {
                self.bold
            } else {
                self.font
            };
            send(h, WM_SETFONT, f as usize, 1);
        }
    }

    // ----- dữ liệu -----

    fn reload_templates(&mut self) {
        self.templates.clear();
        self.tpl_errors.clear();
        match &self.tpl_dir {
            Some(d) => {
                let (t, e) = template::load_dir(d);
                self.templates = t;
                self.tpl_errors = e;
                if self.templates.is_empty() {
                    self.tpl_errors.push("Không có template nào trong thư mục này".into());
                }
            }
            None => self.tpl_errors.push("Chưa tìm thấy thư mục template (đặt thư mục \"template v20\" cạnh file exe)".into()),
        }
        let paths: Vec<PathBuf> = self.files.drain(..).map(|f| f.path).collect();
        for p in paths {
            self.add_file(p);
        }
        unsafe {
            self.refresh_templates_ui();
            self.refresh_files_ui(&[]);
        }
    }

    fn add_file(&mut self, p: PathBuf) {
        if file_name(&p).starts_with("~$") || self.files.iter().any(|f| f.path == p) {
            return;
        }
        let source = job::load_source(&p, &self.templates);
        let tpl = source.as_ref().ok().and_then(|s| job::pick_template(s, &self.templates));
        self.files.push(FileItem { path: p, source, tpl, result: None });
    }

    /// Thêm file; thư mục thì lấy các file .xlsx bên trong
    fn add_paths(&mut self, paths: Vec<PathBuf>) {
        for p in paths {
            if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    let mut v: Vec<PathBuf> = rd
                        .flatten()
                        .map(|e| e.path())
                        .filter(|ep| ep.extension().is_some_and(|x| x.eq_ignore_ascii_case("xlsx")))
                        .collect();
                    v.sort();
                    for ep in v {
                        self.add_file(ep);
                    }
                }
            } else {
                self.add_file(p);
            }
        }
    }

    unsafe fn options(&self) -> Result<Options, String> {
        let u = &self.ui;
        let start = NaiveTime::parse_from_str(get_text(u.start).trim(), "%H:%M")
            .map_err(|_| "Giờ bắt đầu phải có dạng HH:mm, ví dụ 07:00".to_string())?;
        let random = checked(u.rb_random);
        let (a, b) = (read_int(u.rmin, 1, 240), read_int(u.rmax, 1, 240));
        let di = send(u.doctor, CB_GETCURSEL, 0, 0);
        Ok(Options {
            start,
            interval: if random { Interval::Random(a.min(b), a.max(b)) } else { Interval::Fixed(read_int(u.fixed, 1, 240)) },
            lanes: read_int(u.lanes, 1, 50),
            doctor: if di > 0 { self.doctors.get(di as usize - 1).cloned() } else { None },
            seed: self.seed,
        })
    }

    unsafe fn run_all(&mut self) {
        let opt = match self.options() {
            Ok(o) => o,
            Err(e) => {
                for f in &mut self.files {
                    f.result = Some(Err(e.clone()));
                }
                return;
            }
        };
        for f in &mut self.files {
            f.result = match (&f.source, f.tpl) {
                (Ok(s), Some(t)) => Some(job::run(s, &self.templates[t], &opt)),
                (Ok(_), None) => Some(Err("Chưa chọn template".into())),
                (Err(_), _) => None,
            };
        }
    }

    /// File kết quả đang chọn trong bảng kết quả (mặc định: file đầu tiên chạy thành công)
    unsafe fn result_target(&self) -> Option<&JobResult> {
        let ok = |i: usize| self.files.get(i).and_then(|f| f.result.as_ref()).and_then(|r| r.as_ref().ok());
        if let Some(&row) = lv_selected(self.ui.lv_res).first() {
            if let Some(r) = tag_file(lv_param(self.ui.lv_res, row)).and_then(ok) {
                return Some(r);
            }
        }
        (0..self.files.len()).find_map(ok)
    }

    // ----- trang kiểm tra -----

    /// Thêm file import để kiểm tra; thư mục thì lấy các file .xlsx bên trong (bỏ file báo lỗi của app)
    unsafe fn add_check_paths(&mut self, paths: Vec<PathBuf>) {
        let mut list = Vec::new();
        for p in paths {
            if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(&p) {
                    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|ep| ep.extension().is_some_and(|x| x.eq_ignore_ascii_case("xlsx"))).collect();
                    v.sort();
                    list.extend(v);
                }
            } else {
                list.push(p);
            }
        }
        let lanes = read_int(self.ui.lanes, 1, 50);
        for p in list {
            let n = file_name(&p);
            if n.starts_with("~$") || n.ends_with("_kiemtra.xlsx") || n.ends_with("_baoloi.xlsx") {
                continue;
            }
            // file đã có thì kiểm tra lại (có thể vừa được sửa)
            let item = gui_check::check_path(&p, &self.templates, lanes);
            match self.checks.iter_mut().find(|c| c.path == p) {
                Some(c) => *c = item,
                None => self.checks.push(item),
            }
        }
    }

    unsafe fn refresh_checks_ui(&self, sel: Option<usize>) {
        let lv = self.ui.lv_chk_files;
        lv_begin(lv);
        for (i, c) in self.checks.iter().enumerate() {
            let (cells, tone, bold) = gui_check::file_row(c, &self.templates);
            lv_add(lv, &cells, tag(tone_color(tone), bold, Some(i)));
        }
        if let Some(i) = sel.filter(|&i| i < self.checks.len()).or(if self.checks.is_empty() { None } else { Some(0) }) {
            lv_select(lv, i);
        }
        lv_end(lv);
        self.refresh_check_issues();
    }

    unsafe fn check_target(&self) -> Option<&CheckItem> {
        let i = lv_selected(self.ui.lv_chk_files).first().copied().unwrap_or(0);
        self.checks.get(i)
    }

    unsafe fn refresh_check_issues(&self) {
        let u = &self.ui;
        let filter = match send(u.chk_filter, CB_GETCURSEL, 0, 0) {
            1 => Filter::Errors,
            2 => Filter::Warnings,
            _ => Filter::All,
        };
        let lv = u.lv_chk_issues;
        lv_begin(lv);
        let target = self.check_target();
        if let Some(c) = target {
            for (cells, tone, bold) in gui_check::issue_rows(c, filter) {
                lv_add(lv, &cells, tag(tone_color(tone), bold, None));
            }
        }
        lv_end(lv);
        let (status, color) = match target {
            None => ("Kéo thả file import (.xlsx) vào cửa sổ, hoặc bấm \"Chọn file...\"".to_string(), GRAY),
            Some(c) => {
                let (cells, tone, _) = gui_check::file_row(c, &self.templates);
                (format!("{}:  {}", cells[0], cells[5]), tone_color(tone).unwrap_or(GRAY))
            }
        };
        set_text(u.chk_status, &status);
        set_color(u.chk_status, Some(color));
        let has = target.is_some();
        enable(u.chk_export, target.is_some_and(|c| c.result.is_ok()));
        for h in [u.chk_open, u.chk_dir] {
            enable(h, has);
        }
        enable(u.chk_remove, has);
        enable(u.chk_clear, !self.checks.is_empty());
        self.refresh_check_schedule();
        self.refresh_check_outputs();
        self.update_check_enabled();
    }

    /// Tuỳ chọn lưu file sạch theo các ô trên trang kiểm tra
    unsafe fn fix_options(&self) -> Result<FixOptions, String> {
        let u = &self.ui;
        let opt = self.options()?;
        let mode = if checked(u.rb_fill) { Mode::FillOnly } else { Mode::Compact };
        Ok(FixOptions {
            lanes: opt.lanes,
            schedule: checked(u.cb_sched).then(|| (opt.clone(), mode)),
            lot: checked(u.cb_lot).then(|| read_int(u.lot_n, 1, 100_000) as usize),
            split_errors: checked(u.cb_lot) && checked(u.cb_split),
        })
    }

    unsafe fn refresh_check_schedule(&self) {
        let u = &self.ui;
        let lv = u.lv_chk_sched;
        lv_begin(lv);
        let gray = |s: &str| (vec![String::new(), String::new(), String::new(), String::new(), s.to_string()], Tone::Gray, false);
        let rows = match (self.check_target(), self.fix_options()) {
            (None, _) => vec![],
            (_, Err(e)) => vec![(vec![String::new(), String::new(), String::new(), String::new(), e], Tone::Red, false)],
            (Some(c), Ok(fo)) => match &fo.schedule {
                None => vec![gray("Không xếp lại giờ khám - giữ nguyên giờ trong file")],
                Some((o, m)) => {
                    let days = gui_check::preview(c, &self.templates, o, *m);
                    if days.is_empty() { vec![gray("Không có dòng nào có ngày khám hợp lệ")] } else { gui_check::schedule_rows(&days) }
                }
            },
        };
        for (cells, tone, bold) in rows {
            lv_add(lv, &cells, tag(tone_color(tone), bold, None));
        }
        lv_end(lv);
    }

    unsafe fn refresh_check_outputs(&self) {
        let lv = self.ui.lv_chk_out;
        lv_begin(lv);
        if let Some(s) = self.check_target().and_then(|c| c.saved.as_ref()) {
            for (cells, tone, bold) in &s.rows {
                lv_add(lv, cells, tag(tone_color(*tone), *bold, None));
            }
        }
        lv_end(lv);
    }

    unsafe fn update_check_enabled(&self) {
        let u = &self.ui;
        let sched = checked(u.cb_sched);
        enable(u.rb_compact, sched);
        enable(u.rb_fill, sched);
        let lot = checked(u.cb_lot);
        for h in [u.lot_n, u.ud_lot, u.lot_unit, u.cb_split] {
            enable(h, lot);
        }
        let ok = self.check_target().is_some_and(|c| c.result.as_ref().is_ok_and(|(f, _)| f.template.is_some()));
        enable(u.chk_save, ok && self.fix_options().is_ok());
    }

    unsafe fn show_check_tab(&self) {
        let u = &self.ui;
        let on = self.page == 1;
        for (i, hs) in [vec![u.chk_filter_lbl, u.chk_filter, u.lv_chk_issues], vec![u.lv_chk_sched], vec![u.lv_chk_out]].iter().enumerate() {
            for &h in hs {
                show(h, on && self.chk_tab == i);
            }
        }
    }

    unsafe fn show_page(&self) {
        let u = &self.ui;
        for h in u.convert_page() {
            show(h, self.page == 0);
        }
        for h in u.check_page() {
            show(h, self.page == 1);
        }
        self.show_check_tab();
        for h in u.time_controls().into_iter().chain(u.pulse_controls()) {
            show(h, true);
        }
        set_text(u.title, if self.page == 0 { TITLE_CONVERT } else { TITLE_CHECK });
        if self.page == 0 {
            self.show_tab();
        } else {
            for h in [u.lv_sched, u.lv_res, u.open_out, u.open_rep, u.open_dir, u.res_hint] {
                show(h, false);
            }
        }
    }

    // ----- cập nhật giao diện -----

    unsafe fn refresh_templates_ui(&mut self) {
        let u = self.ui;
        set_text(u.tpl_path, &self.tpl_dir.as_ref().map(|d| win_path(d)).unwrap_or_else(|| "(chưa có)".into()));
        let mut lines: Vec<(String, Option<u32>)> = self
            .templates
            .iter()
            .map(|t| (format!("✔  {}  —  {}  ({} cột)", t.group.label(), t.file_name, t.columns.len()), None))
            .collect();
        lines.extend(self.tpl_errors.iter().map(|e| (format!("✖  {e}"), Some(RED))));
        if lines.len() > u.tpl_lines.len() {
            let rest: Vec<String> = lines.drain(u.tpl_lines.len() - 1..).map(|l| l.0).collect();
            lines.push((rest.join("   "), Some(RED)));
        }
        for (i, &h) in u.tpl_lines.iter().enumerate() {
            let (t, c) = lines.get(i).cloned().unwrap_or_default();
            set_text(h, &t);
            set_color(h, c);
        }
        // template cho từng file
        send(u.cb_tpl, CB_RESETCONTENT, 0, 0);
        for t in &self.templates {
            send(u.cb_tpl, CB_ADDSTRING, 0, w(t.group.label()).as_ptr() as isize);
        }
        // bác sĩ: giữ lựa chọn cũ nếu còn
        let cur = {
            let i = send(u.doctor, CB_GETCURSEL, 0, 0);
            if i > 0 { self.doctors.get(i as usize - 1).cloned() } else { None }
        };
        let docs: Vec<(String, String)> = self.templates.first().map(|t| t.doctors.clone()).unwrap_or_default();
        self.doctors = docs.iter().map(|(_, n)| n.clone()).collect();
        send(u.doctor, CB_RESETCONTENT, 0, 0);
        send(u.doctor, CB_ADDSTRING, 0, w("(để trống / lấy theo file nguồn)").as_ptr() as isize);
        for (id, n) in &docs {
            send(u.doctor, CB_ADDSTRING, 0, w(&format!("{n}   (ID {id})")).as_ptr() as isize);
        }
        let sel = cur.and_then(|c| self.doctors.iter().position(|d| *d == c)).map(|i| i + 1).unwrap_or(0);
        send(u.doctor, CB_SETCURSEL, sel, 0);
    }

    unsafe fn refresh_files_ui(&mut self, keep_sel: &[usize]) {
        let lv = self.ui.lv_files;
        lv_begin(lv);
        for f in &self.files {
            let name = file_name(&f.path);
            match &f.source {
                Ok(s) => {
                    let t = f.tpl.map(|t| self.templates[t].group.label()).unwrap_or("(chưa chọn)");
                    let c = if f.tpl.is_none() { Some(ORANGE) } else { None };
                    lv_add(lv, &[name, s.sheet_name.clone(), s.rows.len().to_string(), t.into()], tag(c, false, None));
                }
                Err(e) => {
                    lv_add(lv, &[name, e.clone(), String::new(), String::new()], tag(Some(RED), false, None));
                }
            }
        }
        for &i in keep_sel {
            if i < self.files.len() {
                lv_select(lv, i);
            }
        }
        lv_end(lv);
        self.update_tpl_combo();
        self.refresh_schedule();
        self.refresh_results();
        self.update_enabled();
    }

    unsafe fn update_tpl_combo(&self) {
        let u = &self.ui;
        let sel: Vec<&FileItem> = lv_selected(u.lv_files)
            .into_iter()
            .filter_map(|i| self.files.get(i))
            .filter(|f| f.source.is_ok())
            .collect();
        let cur = sel.first().and_then(|f| f.tpl).map(|t| t as isize).unwrap_or(-1);
        send(u.cb_tpl, CB_SETCURSEL, cur as usize, 0);
        enable(u.cb_tpl, !sel.is_empty());
        enable(u.tpl_for, !sel.is_empty());
    }

    unsafe fn refresh_schedule(&self) {
        let u = &self.ui;
        let lv = u.lv_sched;
        lv_begin(lv);
        match self.options() {
            Err(e) => {
                set_text(u.note, &e);
                set_color(u.note, Some(RED));
            }
            Ok(o) => {
                set_text(u.note, "Thời gian kết thúc khám = giờ khám + thời lượng ca đó.");
                set_color(u.note, Some(GRAY));
                let five_pm = NaiveTime::from_hms_opt(17, 0, 0).unwrap();
                let hm = |t: Option<chrono::NaiveDateTime>| t.map(|t| t.format("%H:%M").to_string()).unwrap_or("-".into());
                for f in &self.files {
                    let Ok(s) = &f.source else { continue };
                    let Some(vc) = s.codes.iter().position(|c| c == "NGAY_VAO") else { continue };
                    let dates: Vec<_> = s.rows.iter().map(|r| convert::parse_date(r.get(vc)).map(|d| d.0)).collect();
                    let (_, days) = convert::schedule(&dates, &o);
                    let name = file_name(&f.path);
                    for d in days {
                        let (note, c) = if d.moved_in > 0 {
                            (format!("gồm {} hồ sơ dời từ ngày trước (vượt 23:59)", d.moved_in), Some(ORANGE))
                        } else if d.last_end.is_some_and(|t| t.time() > five_pm) {
                            ("kết thúc sau 17:00".to_string(), Some(ORANGE))
                        } else {
                            (String::new(), None)
                        };
                        let cells = [
                            name.clone(),
                            d.date.format("%d/%m/%Y").to_string(),
                            d.count.to_string(),
                            hm(d.first_start),
                            hm(d.last_end),
                            note,
                        ];
                        lv_add(lv, &cells, tag(c, false, None));
                    }
                    let bad = dates.iter().filter(|d| d.is_none()).count();
                    if bad > 0 {
                        let cells = [name.clone(), "-".into(), bad.to_string(), "".into(), "".into(), "hồ sơ thiếu/sai ngày khám".into()];
                        lv_add(lv, &cells, tag(Some(RED), false, None));
                    }
                }
            }
        }
        lv_end(lv);
    }

    unsafe fn refresh_results(&self) {
        let lv = self.ui.lv_res;
        lv_begin(lv);
        for (i, f) in self.files.iter().enumerate() {
            let Some(res) = &f.result else { continue };
            let name = file_name(&f.path);
            match res {
                Err(e) => {
                    lv_add(lv, &[name, "✖ Lỗi".into(), String::new(), e.clone(), String::new()], tag(Some(RED), true, Some(i)));
                }
                Ok(r) => {
                    let ne = r.count(Level::Loi);
                    let nw = r.count(Level::CanhBao);
                    let msg = format!("→ {}   ({} hồ sơ, {} lỗi chặn import, {} cảnh báo)", file_name(&r.out_file), r.output.rows.len(), ne, nw);
                    let (state, c) = if ne > 0 { ("✖ Còn lỗi", RED) } else { ("✔ Xong", GREEN) };
                    lv_add(lv, &[name, state.into(), String::new(), msg, String::new()], tag(Some(c), true, Some(i)));
                    for (l, fld, m, n) in report::summarize(&r.output.issues) {
                        let c = match l {
                            Level::Loi => Some(RED),
                            Level::CanhBao => Some(ORANGE),
                            Level::ThongTin => None,
                        };
                        lv_add(lv, &[String::new(), l.label().into(), fld.to_string(), m.to_string(), n.to_string()], tag(c, false, Some(i)));
                    }
                }
            }
        }
        lv_end(lv);
    }

    unsafe fn update_enabled(&self) {
        let u = &self.ui;
        let random = checked(u.rb_random);
        for h in [u.fixed, u.ud_fixed, u.fixed_unit] {
            enable(h, !random);
        }
        for h in [u.rmin, u.ud_rmin, u.lbl_to, u.rmax, u.ud_rmax, u.rand_unit, u.reroll] {
            enable(h, random);
        }
        let can_run = self.options().is_ok() && self.files.iter().any(|f| f.source.is_ok() && f.tpl.is_some());
        enable(u.run, can_run);
        enable(u.remove, !lv_selected(u.lv_files).is_empty());
        enable(u.clear, !self.files.is_empty());
        let has = self.result_target().is_some();
        for h in [u.open_out, u.open_rep, u.open_dir] {
            enable(h, has);
        }
    }

    unsafe fn show_tab(&self) {
        let u = &self.ui;
        show(u.lv_sched, self.tab == 0);
        for h in [u.lv_res, u.open_out, u.open_rep, u.open_dir, u.res_hint] {
            show(h, self.tab == 1);
        }
    }

    // ----- bố cục (đơn vị DIP, nhân theo DPI) -----

    unsafe fn layout(&mut self) {
        let u = &self.ui;
        let mut rc: RECT = zeroed();
        GetClientRect(u.main, &mut rc);
        let s = self.dpi as f32 / 96.0;
        let cw = (rc.right as f32 / s) as i32;
        let ch = (rc.bottom as f32 / s) as i32;
        let put = |h: HWND, x: i32, y: i32, ww: i32, hh: i32| {
            MoveWindow(h, self.px(x), self.px(y), self.px(ww.max(0)), self.px(hh.max(0)), 1);
        };
        let mut secs: Vec<(RECT, &'static str)> = Vec::new();
        let mut sec = |x: i32, y: i32, ww: i32, hh: i32, t: &'static str| {
            let r = RECT { left: self.px(x), top: self.px(y), right: self.px(x + ww), bottom: self.px(y + hh) };
            secs.push((r, t));
        };

        let pw = 330;
        let (uw, vw) = (130, 56);
        let ux = cw - M - pw - 8 - uw;
        put(u.title, M, 8, ux - vw - 2 * M, 32);
        put(u.ver, ux - vw - 6, 11, vw, 28);
        put(u.upd, ux, 11, uw, 28);
        put(u.page_tab, cw - M - pw, 10, pw, 30);
        let top = 48;
        if self.page == 1 {
            self.layout_check(cw, ch, top, &mut secs);
            self.sections = secs;
            InvalidateRect(self.ui.main, null(), 1);
            return;
        }

        // --- cột trái ---
        let lx = M;
        let ix = lx + 12; // lề trong group
        let iw = LEFT_W - 24;

        // 1. Template
        let g1h = 160;
        sec(lx, top, LEFT_W, g1h, "1. Thư mục template");
        let y = top + 34;
        put(u.tpl_dir, ix + iw - 196, y, 116, 28);
        put(u.tpl_reload, ix + iw - 74, y, 74, 28);
        put(u.tpl_path, ix, y, iw - 204, 28);
        for (i, &h) in u.tpl_lines.iter().enumerate() {
            put(h, ix, y + 34 + i as i32 * 22, iw, 22);
        }

        // 3. Giờ khám
        let y3 = top + g1h + 8;
        let g3h = 168;
        sec(lx, y3, LEFT_W, g3h, "3. Giờ khám  (NGAY_VAO = giờ + ngày khám trong file nguồn)");
        self.layout_time(ix, iw, y3 + 34);

        // 4. Bác sĩ
        let y4 = y3 + g3h + 8;
        let g4h = 106;
        sec(lx, y4, LEFT_W, g4h, "4. Bác sĩ kết luận & định dạng mạch");
        put(u.doctor, ix, y4 + 36, iw, 300);
        self.layout_pulse(ix, y4 + 70);

        // Nút chạy
        let y5 = y4 + g4h + 10;
        put(u.run, lx, y5, LEFT_W, 40);
        let top_h = y5 + 40 - top;

        // --- cột phải: 2. File nguồn ---
        let rx = lx + LEFT_W + M;
        let rw = cw - rx - M;
        sec(rx, top, rw, top_h, "2. File Excel nguồn");
        let rix = rx + 12;
        let riw = rw - 24;
        let y = top + 34;
        put(u.add, rix, y, 100, 28);
        put(u.remove, rix + 106, y, 118, 28);
        put(u.clear, rix + 230, y, 70, 28);
        put(u.drop_hint, rix + 310, y, riw - 310, 28);
        let lv_y = y + 36;
        let bottom = top + top_h - 12;
        put(u.lv_files, rix, lv_y, riw, bottom - 34 - lv_y);
        put(u.tpl_for, rix, bottom - 27, 190, 26);
        put(u.cb_tpl, rix + 190, bottom - 28, 230, 300);
        lv_cols(u.lv_files, &[0.42, 0.2, 0.12, 0.26], self.dpi);

        // --- dưới: tab ---
        let ty = top + top_h + 10;
        put(u.tab, M, ty, cw - 2 * M, ch - ty - M);
        let mut tr: RECT = zeroed();
        GetWindowRect(u.tab, &mut tr);
        MapWindowPoints(null_mut(), u.main, &mut tr as *mut RECT as *mut POINT, 2);
        send(u.tab, TCM_ADJUSTRECT, 0, &mut tr as *mut _ as isize);
        let (x0, y0, x1, y1) = (tr.left + self.px(4), tr.top + self.px(4), tr.right - self.px(4), tr.bottom - self.px(4));
        MoveWindow(u.lv_sched, x0, y0, x1 - x0, y1 - y0, 1);
        let bh = self.px(28);
        let mut bx = x0;
        for (h, bw) in [(u.open_out, 130), (u.open_rep, 130), (u.open_dir, 110)] {
            MoveWindow(h, bx, y0, self.px(bw), bh, 1);
            bx += self.px(bw + 6);
        }
        MoveWindow(u.res_hint, bx + self.px(6), y0, (x1 - bx - self.px(6)).max(0), bh, 1);
        let ly = y0 + bh + self.px(6);
        MoveWindow(u.lv_res, x0, ly, x1 - x0, y1 - ly, 1);
        lv_cols(u.lv_sched, &[0.32, 0.12, 0.1, 0.09, 0.09, 0.28], self.dpi);
        lv_cols(u.lv_res, &[0.24, 0.1, 0.14, 0.44, 0.08], self.dpi);
        self.sections = secs;
        // vẽ lại nền + khung của cửa sổ chính (các control con tự vẽ lại khi MoveWindow)
        InvalidateRect(self.ui.main, null(), 1);
    }

    /// Bố cục trang kiểm tra (đơn vị DIP).
    unsafe fn layout_check(&self, cw: i32, ch: i32, top: i32, secs: &mut Vec<(RECT, &'static str)>) {
        let u = &self.ui;
        let put = |h: HWND, x: i32, y: i32, ww: i32, hh: i32| {
            MoveWindow(h, self.px(x), self.px(y), self.px(ww.max(0)), self.px(hh.max(0)), 1);
        };
        let mut sec = |x: i32, y: i32, ww: i32, hh: i32, t: &'static str| {
            secs.push((RECT { left: self.px(x), top: self.px(y), right: self.px(x + ww), bottom: self.px(y + hh) }, t));
        };
        // --- cột trái: sửa & lưu ---
        let lx = M;
        let (ix, iw) = (lx + 12, LEFT_W - 24);
        let bottom = ch - M;
        sec(lx, top, LEFT_W, bottom - top, "Sửa tự động & lưu file sạch");
        let mut y = top + 34;
        put(u.chk_note, ix, y, iw, 40);
        y += 46;
        self.layout_pulse(ix, y);
        y += 32;
        put(u.cb_sched, ix, y, 150, 26);
        put(u.rb_compact, ix + 160, y, 110, 26);
        put(u.rb_fill, ix + 280, y, 110, 26);
        y = self.layout_time(ix, iw, y + 32);
        y += 10;
        put(u.cb_lot, ix, y, 100, 26);
        put(u.lot_n, ix + 110, y, 64, 26);
        put(u.ud_lot, ix + 174, y, 20, 26);
        put(u.lot_unit, ix + 200, y, 80, 26);
        y += 32;
        put(u.cb_split, ix, y, iw, 26);
        put(u.chk_save, ix, (y + 40).max(bottom - 52), iw, 40);

        // --- cột phải: file + tab ---
        let rx = lx + LEFT_W + M;
        let rw = cw - rx - M;
        let (rix, riw) = (rx + 12, rw - 24);
        let h1 = ((ch - top) * 2 / 5).clamp(200, 300);
        sec(rx, top, rw, h1, "File import cần kiểm tra");
        let y = top + 34;
        put(u.chk_add, rix, y, 100, 28);
        put(u.chk_remove, rix + 106, y, 118, 28);
        put(u.chk_clear, rix + 230, y, 70, 28);
        put(u.chk_hint, rix + 310, y, riw - 310, 28);
        let by = top + h1 - 12 - 28;
        put(u.lv_chk_files, rix, y + 36, riw, by - 6 - (y + 36));
        put(u.chk_export, rix, by, 110, 28);
        put(u.chk_open, rix + 116, by, 80, 28);
        put(u.chk_dir, rix + 202, by, 100, 28);
        put(u.chk_status, rix + 310, by, riw - 310, 28);
        lv_cols(u.lv_chk_files, &[0.34, 0.16, 0.1, 0.09, 0.1, 0.21], self.dpi);

        let ty = top + h1 + 8;
        put(u.chk_tab, rx, ty, rw, bottom - ty);
        let mut tr: RECT = zeroed();
        GetWindowRect(u.chk_tab, &mut tr);
        MapWindowPoints(null_mut(), u.main, &mut tr as *mut RECT as *mut POINT, 2);
        send(u.chk_tab, TCM_ADJUSTRECT, 0, &mut tr as *mut _ as isize);
        let (x0, y0, x1, y1) = (tr.left + self.px(4), tr.top + self.px(4), tr.right - self.px(4), tr.bottom - self.px(4));
        let bh = self.px(28);
        MoveWindow(u.chk_filter_lbl, x0, y0, self.px(40), bh, 1);
        MoveWindow(u.chk_filter, x0 + self.px(42), y0, self.px(170), self.px(300), 1);
        let ly = y0 + bh + self.px(6);
        MoveWindow(u.lv_chk_issues, x0, ly, x1 - x0, y1 - ly, 1);
        MoveWindow(u.lv_chk_sched, x0, y0, x1 - x0, y1 - y0, 1);
        MoveWindow(u.lv_chk_out, x0, y0, x1 - x0, y1 - y0, 1);
        lv_cols(u.lv_chk_issues, &[0.07, 0.08, 0.05, 0.17, 0.16, 0.33, 0.14], self.dpi);
        lv_cols(u.lv_chk_sched, &[0.18, 0.12, 0.12, 0.12, 0.46], self.dpi);
        lv_cols(u.lv_chk_out, &[0.4, 0.1, 0.1, 0.1, 0.3], self.dpi);
    }

    /// Hàng chọn định dạng mạch (dùng chung 2 trang) ở `y` (DIP).
    unsafe fn layout_pulse(&self, ix: i32, y: i32) {
        let u = &self.ui;
        let put = |h: HWND, x: i32, ww: i32| MoveWindow(h, self.px(x), self.px(y), self.px(ww), self.px(26), 1);
        put(u.lbl_pulse, ix, 150);
        put(u.rb_pulse_range, ix + 150, 150);
        put(u.rb_pulse_one, ix + 310, 150);
    }

    /// Khung giờ khám (dùng chung 2 trang) bắt đầu ở `y` (DIP); trả về y cuối.
    unsafe fn layout_time(&self, ix: i32, iw: i32, y: i32) -> i32 {
        let u = &self.ui;
        let put = |h: HWND, x: i32, y: i32, ww: i32, hh: i32| {
            MoveWindow(h, self.px(x), self.px(y), self.px(ww.max(0)), self.px(hh.max(0)), 1);
        };
        put(u.lbl_start, ix, y, 150, 26);
        put(u.start, ix + 150, y, 64, 26);
        put(u.lbl_lanes, ix + 240, y, 160, 26);
        put(u.lanes, ix + 400, y, 46, 26);
        put(u.ud_lanes, ix + 446, y, 20, 26);
        let y = y + 32;
        put(u.rb_fixed, ix, y, 140, 26);
        put(u.fixed, ix + 150, y, 46, 26);
        put(u.ud_fixed, ix + 196, y, 20, 26);
        put(u.fixed_unit, ix + 222, y, 70, 26);
        let y = y + 32;
        put(u.rb_random, ix, y, 140, 26);
        put(u.rmin, ix + 150, y, 46, 26);
        put(u.ud_rmin, ix + 196, y, 20, 26);
        put(u.lbl_to, ix + 222, y, 34, 26);
        put(u.rmax, ix + 256, y, 46, 26);
        put(u.ud_rmax, ix + 302, y, 20, 26);
        put(u.rand_unit, ix + 328, y, 60, 26);
        put(u.reroll, ix + iw - 80, y, 80, 28);
        put(u.note, ix, y + 34, iw, 22);
        y + 34 + 22
    }

    /// Vẽ khung bo góc + tiêu đề cho từng mục. Tự vẽ thay cho BS_GROUPBOX vì groupbox
    /// không xoá nền bên trong: khi đổi DPI (kéo sang màn hình khác) chữ cũ bị đọng lại.
    unsafe fn paint(&self, hdc: HDC) {
        let pen = CreatePen(PS_SOLID, self.px(1).max(1), rgb(208, 213, 221));
        let old_pen = SelectObject(hdc, pen);
        let old_brush = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let old_font = SelectObject(hdc, self.bold);
        SetBkMode(hdc, TRANSPARENT as _);
        SetTextColor(hdc, ACCENT);
        let rad = self.px(10);
        for (r, t) in &self.sections {
            RoundRect(hdc, r.left, r.top, r.right, r.bottom, rad, rad);
            let mut tr = RECT { left: r.left + self.px(12), top: r.top + self.px(6), right: r.right - self.px(12), bottom: r.top + self.px(30) };
            let tw = w(t);
            DrawTextW(hdc, tw.as_ptr(), -1, &mut tr, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
        SelectObject(hdc, old_font);
        SelectObject(hdc, old_brush);
        SelectObject(hdc, old_pen);
        DeleteObject(pen);
    }
}

// ---------- hộp thoại ----------

unsafe extern "system" fn bff_cb(h: HWND, msg: u32, _lp: LPARAM, data: LPARAM) -> i32 {
    if msg == BFFM_INITIALIZED && data != 0 {
        send(h, BFFM_SETSELECTIONW, 1, data);
    }
    0
}

unsafe fn pick_folder(owner: HWND, init: Option<PathBuf>) -> Option<PathBuf> {
    let init_w = init.map(|p| w(&win_path(&p)));
    let title = w("Chọn thư mục chứa các file template V20");
    let mut disp = [0u16; 260];
    let mut bi: BROWSEINFOW = zeroed();
    bi.hwndOwner = owner;
    bi.pszDisplayName = disp.as_mut_ptr();
    bi.lpszTitle = title.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    bi.lpfn = Some(bff_cb);
    bi.lParam = init_w.as_ref().map(|v| v.as_ptr() as isize).unwrap_or(0);
    let pidl = SHBrowseForFolderW(&bi);
    if pidl.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr());
    CoTaskMemFree(pidl as *const _);
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(PathBuf::from(OsString::from_wide(&buf[..n])))
}

unsafe fn pick_files(owner: HWND) -> Option<Vec<PathBuf>> {
    let mut buf = vec![0u16; 1 << 16];
    let filter: Vec<u16> = "Excel (*.xlsx; *.xlsm; *.xls)\0*.xlsx;*.xlsm;*.xls\0Tất cả file\0*.*\0\0".encode_utf16().collect();
    let title = w("Chọn file Excel nguồn");
    let mut of: OPENFILENAMEW = zeroed();
    of.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    of.hwndOwner = owner;
    of.lpstrFilter = filter.as_ptr();
    of.lpstrFile = buf.as_mut_ptr();
    of.nMaxFile = buf.len() as u32;
    of.lpstrTitle = title.as_ptr();
    of.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
    if GetOpenFileNameW(&mut of) == 0 {
        return None;
    }
    // một file: "đường dẫn\0\0"; nhiều file: "thư mục\0file1\0file2\0\0"
    let parts: Vec<OsString> = buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).map(OsString::from_wide).collect();
    match parts.len() {
        0 => None,
        1 => Some(vec![PathBuf::from(&parts[0])]),
        _ => Some(parts[1..].iter().map(|f| Path::new(&parts[0]).join(f)).collect()),
    }
}

// ---------- xử lý thông điệp ----------

fn loword(v: usize) -> u16 {
    (v & 0xFFFF) as u16
}
fn hiword(v: usize) -> u16 {
    ((v >> 16) & 0xFFFF) as u16
}

unsafe fn on_command(h: HWND, id: u16, code: u32) {
    match id {
        ID_UPDATE if code == BN_CLICKED => start_update_check(h, true),
        ID_TPL_DIR if code == BN_CLICKED => {
            let init = with_state(|st| st.tpl_dir.clone()).flatten();
            if let Some(d) = pick_folder(h, init) {
                with_state(|st| {
                    st.tpl_dir = Some(d);
                    st.reload_templates();
                });
            }
        }
        ID_TPL_RELOAD if code == BN_CLICKED => {
            with_state(|st| st.reload_templates());
        }
        ID_ADD if code == BN_CLICKED => {
            if let Some(ps) = pick_files(h) {
                with_state(|st| {
                    st.add_paths(ps);
                    st.refresh_files_ui(&[]);
                });
            }
        }
        ID_REMOVE if code == BN_CLICKED => {
            with_state(|st| {
                let mut sel = lv_selected(st.ui.lv_files);
                sel.sort_unstable_by(|a, b| b.cmp(a));
                for i in sel {
                    if i < st.files.len() {
                        st.files.remove(i);
                    }
                }
                st.refresh_files_ui(&[]);
            });
        }
        ID_CLEAR if code == BN_CLICKED => {
            with_state(|st| {
                st.files.clear();
                st.refresh_files_ui(&[]);
            });
        }
        ID_CB_TPL if code == CBN_SELCHANGE => {
            with_state(|st| {
                let t = send(st.ui.cb_tpl, CB_GETCURSEL, 0, 0);
                if t < 0 {
                    return;
                }
                let sel = lv_selected(st.ui.lv_files);
                for &i in &sel {
                    if let Some(f) = st.files.get_mut(i) {
                        if f.source.is_ok() {
                            f.tpl = Some(t as usize);
                            f.result = None;
                        }
                    }
                }
                st.refresh_files_ui(&sel);
            });
        }
        ID_START | ID_LANES | ID_FIXED | ID_RMIN | ID_RMAX if code == EN_CHANGE => {
            with_state(|st| {
                st.refresh_schedule();
                st.update_enabled();
                st.refresh_check_schedule();
                st.update_check_enabled();
            });
        }
        ID_RB_FIXED | ID_RB_RANDOM if code == BN_CLICKED => {
            with_state(|st| {
                set_check(st.ui.rb_fixed, id == ID_RB_FIXED);
                set_check(st.ui.rb_random, id == ID_RB_RANDOM);
                st.refresh_schedule();
                st.update_enabled();
                st.refresh_check_schedule();
                st.update_check_enabled();
            });
        }
        ID_REROLL if code == BN_CLICKED => {
            with_state(|st| {
                st.seed = fastrand::u64(..);
                st.refresh_schedule();
                st.refresh_check_schedule();
            });
        }
        ID_RB_PULSE_ONE | ID_RB_PULSE_RANGE if code == BN_CLICKED => {
            let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            with_state(|st| {
                set_check(st.ui.rb_pulse_one, id == ID_RB_PULSE_ONE);
                set_check(st.ui.rb_pulse_range, id == ID_RB_PULSE_RANGE);
                validate::set_pulse_fmt(if id == ID_RB_PULSE_ONE { PulseFmt::Single } else { PulseFmt::Range });
                // kiểm tra lại các file trên trang kiểm tra theo định dạng mới;
                // trang chuyển đổi áp dụng ở lần bấm "Chuyển đổi" tiếp theo
                if !st.checks.is_empty() {
                    let sel = lv_selected(st.ui.lv_chk_files).first().copied();
                    let paths = st.checks.iter().map(|c| c.path.clone()).collect();
                    st.add_check_paths(paths);
                    st.refresh_checks_ui(sel);
                }
            });
            SetCursor(old);
        }
        ID_RB_COMPACT | ID_RB_FILL if code == BN_CLICKED => {
            with_state(|st| {
                set_check(st.ui.rb_compact, id == ID_RB_COMPACT);
                set_check(st.ui.rb_fill, id == ID_RB_FILL);
                st.refresh_check_schedule();
            });
        }
        ID_CB_SCHED | ID_CB_LOT | ID_CB_SPLIT if code == BN_CLICKED => {
            with_state(|st| {
                st.update_check_enabled();
                st.refresh_check_schedule();
            });
        }
        ID_LOT_N if code == EN_CHANGE => {
            with_state(|st| st.update_check_enabled());
        }
        ID_CHK_SAVE if code == BN_CLICKED => {
            let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            let err = with_state(|st| {
                let i = lv_selected(st.ui.lv_chk_files).first().copied().unwrap_or(0);
                let fo = match st.fix_options() {
                    Ok(f) => f,
                    Err(e) => return Some(e),
                };
                let c = st.checks.get(i)?;
                match gui_check::save(c, &st.templates, &fo) {
                    Ok(s) => {
                        let msg = format!("Đã sửa {} ô. Báo lỗi file sạch: {}", s.changes, file_name(&s.report));
                        st.checks[i].saved = Some(s);
                        st.refresh_check_outputs();
                        st.chk_tab = 2;
                        send(st.ui.chk_tab, TCM_SETCURSEL, 2, 0);
                        st.show_check_tab();
                        set_text(st.ui.chk_status, &msg);
                        set_color(st.ui.chk_status, Some(ACCENT));
                        None
                    }
                    Err(e) => Some(e),
                }
            })
            .flatten();
            SetCursor(old);
            if let Some(e) = err {
                MessageBoxW(h, w(&e).as_ptr(), w("Không lưu được file sạch").as_ptr(), MB_OK | MB_ICONWARNING);
            }
        }
        ID_RUN if code == BN_CLICKED => {
            let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            with_state(|st| {
                st.run_all();
                st.refresh_results();
                st.tab = 1;
                send(st.ui.tab, TCM_SETCURSEL, 1, 0);
                st.show_tab();
                st.update_enabled();
            });
            SetCursor(old);
        }
        ID_CHK_ADD if code == BN_CLICKED => {
            if let Some(ps) = pick_files(h) {
                let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
                with_state(|st| {
                    let n = st.checks.len();
                    st.add_check_paths(ps);
                    st.refresh_checks_ui(Some(n));
                });
                SetCursor(old);
            }
        }
        ID_CHK_REMOVE if code == BN_CLICKED => {
            with_state(|st| {
                if let Some(&i) = lv_selected(st.ui.lv_chk_files).first() {
                    if i < st.checks.len() {
                        st.checks.remove(i);
                    }
                }
                st.refresh_checks_ui(None);
            });
        }
        ID_CHK_CLEAR if code == BN_CLICKED => {
            with_state(|st| {
                st.checks.clear();
                st.refresh_checks_ui(None);
            });
        }
        ID_CHK_FILTER if code == CBN_SELCHANGE => {
            with_state(|st| st.refresh_check_issues());
        }
        ID_CHK_EXPORT | ID_CHK_OPEN | ID_CHK_DIR if code == BN_CLICKED => {
            let msg = with_state(|st| {
                let c = st.check_target()?;
                match id {
                    ID_CHK_EXPORT => match gui_check::export_report(c, &st.templates) {
                        Ok(p) => {
                            open_path(&p);
                            None
                        }
                        Err(e) => Some(e),
                    },
                    ID_CHK_OPEN => {
                        open_path(&c.path);
                        None
                    }
                    _ => {
                        reveal(&c.path);
                        None
                    }
                }
            })
            .flatten();
            if let Some(e) = msg {
                MessageBoxW(h, w(&e).as_ptr(), w("Không xuất được báo lỗi").as_ptr(), MB_OK | MB_ICONWARNING);
            }
        }
        ID_OPEN_OUT | ID_OPEN_REP | ID_OPEN_DIR if code == BN_CLICKED => {
            with_state(|st| {
                if let Some(r) = st.result_target() {
                    match id {
                        ID_OPEN_OUT => open_path(&r.out_file),
                        ID_OPEN_REP => open_path(&r.report_file),
                        _ => reveal(&r.out_file),
                    }
                }
            });
        }
        _ => {}
    }
}

unsafe fn on_notify(lp: LPARAM) -> LRESULT {
    let hdr = &*(lp as *const NMHDR);
    let id = hdr.idFrom as u16;
    match hdr.code {
        NM_CUSTOMDRAW if matches!(id, ID_LV_FILES | ID_LV_SCHED | ID_LV_RES | ID_LV_CHK_FILES | ID_LV_CHK_ISSUES | ID_LV_CHK_SCHED | ID_LV_CHK_OUT) => {
            let cd = &mut *(lp as *mut NMLVCUSTOMDRAW);
            match cd.nmcd.dwDrawStage {
                CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW as LRESULT,
                CDDS_ITEMPREPAINT => {
                    let p = cd.nmcd.lItemlParam as u64;
                    if p & 1 << 24 != 0 {
                        cd.clrText = (p & 0xFF_FFFF) as u32;
                    }
                    if p & 1 << 25 != 0 {
                        SelectObject(cd.nmcd.hdc, BOLD.with(|b| b.get()));
                    }
                    CDRF_NEWFONT as LRESULT
                }
                _ => CDRF_DODEFAULT as LRESULT,
            }
        }
        LVN_ITEMCHANGED if id == ID_LV_CHK_FILES => {
            let nm = &*(lp as *const NMLISTVIEW);
            if nm.uNewState & LVIS_SELECTED != 0 && nm.uOldState & LVIS_SELECTED == 0 {
                with_state(|st| st.refresh_check_issues());
            }
            0
        }
        LVN_ITEMCHANGED => {
            with_state(|st| {
                if id == ID_LV_FILES {
                    st.update_tpl_combo();
                }
                st.update_enabled();
            });
            0
        }
        TCN_SELCHANGE if id == ID_CHK_TAB => {
            with_state(|st| {
                st.chk_tab = send(st.ui.chk_tab, TCM_GETCURSEL, 0, 0).max(0) as usize;
                st.show_check_tab();
            });
            0
        }
        TCN_SELCHANGE if id == ID_PAGE => {
            with_state(|st| {
                st.page = send(st.ui.page_tab, TCM_GETCURSEL, 0, 0).max(0) as usize;
                st.show_page();
                st.layout();
            });
            0
        }
        TCN_SELCHANGE if id == ID_TAB => {
            with_state(|st| {
                st.tab = send(st.ui.tab, TCM_GETCURSEL, 0, 0).max(0) as usize;
                st.show_tab();
            });
            0
        }
        _ => 0,
    }
}

unsafe fn is_edit(h: HWND) -> bool {
    let mut buf = [0u16; 16];
    let n = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize]).eq_ignore_ascii_case("edit")
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            with_state(|st| st.layout());
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let hdc = BeginPaint(h, &mut ps);
            with_state(|st| st.paint(hdc));
            EndPaint(h, &ps);
            0
        }
        WM_GETMINMAXINFO => {
            let dpi = GetDpiForWindow(h).max(96) as i32;
            let mmi = &mut *(lp as *mut MINMAXINFO);
            mmi.ptMinTrackSize = POINT { x: 940 * dpi / 96, y: 700 * dpi / 96 };
            0
        }
        WM_DPICHANGED => {
            let dpi = hiword(wp) as u32;
            with_state(|st| {
                st.dpi = dpi;
                st.make_fonts();
            });
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            // nếu kích thước không đổi thì WM_SIZE không tới: tự bố trí lại rồi vẽ lại toàn bộ
            with_state(|st| st.layout());
            RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
            0
        }
        WM_CTLCOLORSTATIC => {
            let ctl = lp as HWND;
            if is_edit(ctl) {
                return DefWindowProcW(h, msg, wp, lp);
            }
            let hdc = wp as HDC;
            let c = COLORS.with(|m| m.borrow().get(&(ctl as usize)).copied());
            SetTextColor(hdc, c.unwrap_or(GetSysColor(COLOR_WINDOWTEXT)));
            SetBkColor(hdc, GetSysColor(COLOR_WINDOW));
            GetSysColorBrush(COLOR_WINDOW) as LRESULT
        }
        WM_COMMAND => {
            if lp != 0 {
                on_command(h, loword(wp), hiword(wp) as u32);
            }
            0
        }
        WM_NOTIFY => on_notify(lp),
        WM_DROPFILES => {
            let hd = wp as HDROP;
            let n = DragQueryFileW(hd, u32::MAX, null_mut(), 0);
            let mut paths = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(hd, i, null_mut(), 0);
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(hd, i, buf.as_mut_ptr(), len + 1);
                paths.push(PathBuf::from(OsString::from_wide(&buf[..len as usize])));
            }
            DragFinish(hd);
            let old = SetCursor(LoadCursorW(null_mut(), IDC_WAIT));
            with_state(|st| {
                if st.page == 1 {
                    let n = st.checks.len();
                    st.add_check_paths(paths);
                    st.refresh_checks_ui(Some(n));
                } else {
                    st.add_paths(paths);
                    st.refresh_files_ui(&[]);
                }
            });
            SetCursor(old);
            0
        }
        WM_APP_UPDATE => {
            if lp != 0 {
                on_update_msg(h, *Box::from_raw(lp as *mut UpdMsg));
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ---------- cập nhật từ GitHub ----------
// Mạng chạy ở luồng nền; kết quả gửi về cửa sổ chính bằng WM_APP_UPDATE (lparam = Box<UpdMsg>).
// Hộp thoại chỉ mở ở đây, ngoài with_state (vòng lặp modal cần mượn được trạng thái để vẽ / bố trí).

enum UpdMsg {
    Checked { manual: bool, res: Result<update::Release, String> },
    Progress(u64, u64),
    Downloaded(Result<PathBuf, String>),
}

/// Đang kiểm tra / tải: bỏ qua lần bấm thêm
static UPD_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn post_upd(main: usize, m: UpdMsg) {
    let p = Box::into_raw(Box::new(m));
    // cửa sổ đã đóng thì PostMessage hỏng: tự giải phóng
    if unsafe { PostMessageW(main as HWND, WM_APP_UPDATE, 0, p as isize) } == 0 {
        drop(unsafe { Box::from_raw(p) });
    }
}

unsafe fn upd_button(main: HWND, text: &str, on: bool) {
    let b = GetDlgItem(main, ID_UPDATE as i32);
    set_text(b, text);
    enable(b, on);
}

unsafe fn msg_box(main: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    MessageBoxW(main, w(text).as_ptr(), w("Cập nhật KSK import V20").as_ptr(), flags)
}

/// Báo lỗi và đề nghị mở trang tải về trên GitHub.
unsafe fn offer_release_page(main: HWND, text: &str) {
    let q = format!("{text}\n\nMở trang tải bản mới trên GitHub?");
    if msg_box(main, &q, MB_YESNO | MB_ICONWARNING) == IDYES {
        ShellExecuteW(main, w("open").as_ptr(), w(&update::releases_page()).as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

unsafe fn start_update_check(main: HWND, manual: bool) {
    use std::sync::atomic::Ordering::SeqCst;
    if UPD_BUSY.swap(true, SeqCst) {
        return;
    }
    upd_button(main, "Đang kiểm tra...", false);
    let m = main as usize;
    std::thread::spawn(move || post_upd(m, UpdMsg::Checked { manual, res: update::latest() }));
}

unsafe fn start_download(main: HWND, rel: update::Release) {
    upd_button(main, "Đang tải...", false);
    let m = main as usize;
    std::thread::spawn(move || {
        let mut last = u64::MAX;
        let res = update::download(&rel, &mut |done, total| {
            let pct = if total > 0 { done * 100 / total } else { 0 };
            if total > 0 && pct != last {
                last = pct;
                post_upd(m, UpdMsg::Progress(done, total));
            }
        });
        post_upd(m, UpdMsg::Downloaded(res));
    });
}

unsafe fn on_update_msg(main: HWND, m: UpdMsg) {
    use std::sync::atomic::Ordering::SeqCst;
    let done = || {
        upd_button(main, UPDATE_TEXT, true);
        UPD_BUSY.store(false, SeqCst);
    };
    match m {
        UpdMsg::Checked { manual, res } => {
            done();
            match res {
                Ok(rel) if rel.is_newer() => {
                    let q = format!(
                        "Đã có bản mới {} (đang dùng v{}).\n\nCập nhật ngay? Chương trình sẽ tải bản mới rồi tự khởi động lại; các file đang mở trong chương trình sẽ phải chọn lại.",
                        rel.tag,
                        update::VERSION
                    );
                    if msg_box(main, &q, MB_YESNO | MB_ICONQUESTION) == IDYES && !UPD_BUSY.swap(true, SeqCst) {
                        start_download(main, rel);
                    }
                }
                Ok(rel) => {
                    if manual {
                        let t = format!("Bạn đang dùng bản mới nhất (v{}; bản trên GitHub: {}).", update::VERSION, rel.tag);
                        msg_box(main, &t, MB_OK | MB_ICONINFORMATION);
                    }
                }
                Err(e) => {
                    if manual {
                        offer_release_page(main, &format!("Không kiểm tra được bản mới:\n{e}"));
                    }
                }
            }
        }
        UpdMsg::Progress(d, t) => upd_button(main, &format!("Đang tải {}%", d * 100 / t.max(1)), false),
        UpdMsg::Downloaded(res) => {
            let installed = res.and_then(|new| {
                update::install(&new).inspect_err(|_| {
                    let _ = std::fs::remove_file(&new);
                })
            });
            match installed {
                Ok(exe) => match update::launch(&exe) {
                    Ok(()) => {
                        DestroyWindow(main);
                    }
                    Err(e) => {
                        done();
                        msg_box(main, &format!("Đã cập nhật nhưng không tự mở lại được ({e}).\nHãy đóng rồi mở lại chương trình."), MB_OK | MB_ICONWARNING);
                    }
                },
                Err(e) => {
                    done();
                    offer_release_page(main, &format!("Cập nhật không thành công:\n{e}"));
                }
            }
        }
    }
}

// ---------- tạo cửa sổ ----------

struct Maker {
    parent: HWND,
    hinst: HINSTANCE,
    all: Vec<HWND>,
}

impl Maker {
    unsafe fn ctl(&mut self, class: &str, text: &str, style: u32, ex: u32, id: u16) -> HWND {
        let h = CreateWindowExW(
            ex,
            w(class).as_ptr(),
            w(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            0,
            0,
            self.parent,
            id as usize as HMENU,
            self.hinst,
            null(),
        );
        self.all.push(h);
        h
    }
    unsafe fn label(&mut self, text: &str) -> HWND {
        self.ctl("STATIC", text, SS_NOPREFIX | SS_CENTERIMAGE | SS_ENDELLIPSIS, 0, 0)
    }
    unsafe fn button(&mut self, text: &str, id: u16) -> HWND {
        self.ctl("BUTTON", text, BS_PUSHBUTTON as u32 | WS_TABSTOP, 0, id)
    }
    unsafe fn edit(&mut self, text: &str, id: u16, number: bool) -> HWND {
        let st = WS_TABSTOP | ES_AUTOHSCROLL as u32 | if number { ES_NUMBER as u32 | ES_CENTER as u32 } else { ES_CENTER as u32 };
        self.ctl("EDIT", text, st, WS_EX_CLIENTEDGE, id)
    }
    unsafe fn spin(&mut self, buddy: HWND, lo: i32, hi: i32, val: i32) -> HWND {
        let h = self.ctl("msctls_updown32", "", UDS_SETBUDDYINT | UDS_ARROWKEYS | UDS_NOTHOUSANDS, 0, 0);
        send(h, UDM_SETBUDDY, buddy as usize, 0);
        send(h, UDM_SETRANGE32, lo as usize, hi as isize);
        send(h, UDM_SETPOS32, 0, val as isize);
        h
    }
    unsafe fn combo(&mut self, id: u16) -> HWND {
        self.ctl("COMBOBOX", "", CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP, 0, id)
    }
    unsafe fn list(&mut self, id: u16, cols: &[(&str, bool)], single: bool) -> HWND {
        let mut st = LVS_REPORT | LVS_SHOWSELALWAYS | WS_TABSTOP | WS_CLIPSIBLINGS;
        if single {
            st |= LVS_SINGLESEL;
        }
        let h = self.ctl("SysListView32", "", st, WS_EX_CLIENTEDGE, id);
        lv_setup(h, cols);
        h
    }
}

pub fn run() -> Result<(), String> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES | ICC_UPDOWN_CLASS | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&icc);

        let hinst = GetModuleHandleW(null());
        let cls = w("KskImportV20");
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        // Icon nhúng từ app.rc (ID 1); thiếu thì dùng icon mặc định của Windows.
        let app_icon = |cx, cy| LoadImageW(hinst, 1 as *const u16, IMAGE_ICON, GetSystemMetrics(cx), GetSystemMetrics(cy), 0);
        wc.hIcon = app_icon(SM_CXICON, SM_CYICON);
        if wc.hIcon.is_null() {
            wc.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        wc.hIconSm = app_icon(SM_CXSMICON, SM_CYSMICON);
        wc.hbrBackground = GetSysColorBrush(COLOR_WINDOW);
        wc.lpszClassName = cls.as_ptr();
        if RegisterClassExW(&wc) == 0 {
            return Err("Không đăng ký được lớp cửa sổ".into());
        }
        let main = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            cls.as_ptr(),
            w(&format!("KSK import V20 - v{}", update::VERSION)).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if main.is_null() {
            return Err("Không tạo được cửa sổ".into());
        }
        DragAcceptFiles(main, 1);

        let mut mk = Maker { parent: main, hinst, all: Vec::new() };
        // tab tạo trước rồi đẩy xuống đáy z-order để không che các ô bên trong
        let tab = mk.ctl("SysTabControl32", "", WS_CLIPSIBLINGS | WS_TABSTOP, 0, ID_TAB);

        let title = mk.label("Chuyển file Excel khám sức khoẻ sang template import V20");
        set_color(title, Some(ACCENT));

        let tpl_path = mk.ctl("STATIC", "", SS_NOPREFIX | SS_CENTERIMAGE | SS_PATHELLIPSIS, 0, 0);
        let tpl_dir = mk.button("Chọn thư mục...", ID_TPL_DIR);
        let tpl_reload = mk.button("Tải lại", ID_TPL_RELOAD);
        let tpl_lines = [mk.label(""), mk.label(""), mk.label(""), mk.label("")];

        let lbl_start = mk.label("Giờ bắt đầu mỗi ngày:");
        let start = mk.edit("07:00", ID_START, false);
        let lbl_lanes = mk.label("Số bàn khám song song:");
        let lanes = mk.edit("1", ID_LANES, true);
        let ud_lanes = mk.spin(lanes, 1, 50, 1);
        let rb_fixed = mk.ctl("BUTTON", "Cố định", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_FIXED);
        let fixed = mk.edit("4", ID_FIXED, true);
        let ud_fixed = mk.spin(fixed, 1, 240, 4);
        let fixed_unit = mk.label("phút/ca");
        let rb_random = mk.ctl("BUTTON", "Ngẫu nhiên từ", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_RANDOM);
        let rmin = mk.edit("3", ID_RMIN, true);
        let ud_rmin = mk.spin(rmin, 1, 240, 3);
        let lbl_to = mk.label("đến");
        let rmax = mk.edit("5", ID_RMAX, true);
        let ud_rmax = mk.spin(rmax, 1, 240, 5);
        let rand_unit = mk.label("phút/ca");
        let reroll = mk.button("Xếp lại", ID_REROLL);
        let note = mk.label("");
        set_check(rb_random, true);

        let lbl_pulse = mk.label("Mạch (lần/phút) ghi:");
        let rb_pulse_range = mk.ctl("BUTTON", "Số-số  (75-85)", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_PULSE_RANGE);
        let rb_pulse_one = mk.ctl("BUTTON", "Một số  (80)", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_PULSE_ONE);
        set_check(rb_pulse_range, validate::pulse_fmt() == PulseFmt::Range);
        set_check(rb_pulse_one, validate::pulse_fmt() == PulseFmt::Single);

        let doctor = mk.combo(ID_DOCTOR);
        let run = mk.button("▶   Chuyển đổi", ID_RUN);

        let add = mk.button("Chọn file...", ID_ADD);
        let remove = mk.button("Bỏ file đã chọn", ID_REMOVE);
        let clear = mk.button("Xoá hết", ID_CLEAR);
        let drop_hint = mk.label("hoặc kéo thả file / thư mục vào cửa sổ này");
        set_color(drop_hint, Some(GRAY));
        let lv_files = mk.list(ID_LV_FILES, &[("File", false), ("Sheet", false), ("Số hồ sơ", true), ("Template", false)], false);
        let tpl_for = mk.label("Template cho file đang chọn:");
        let cb_tpl = mk.combo(ID_CB_TPL);

        let lv_sched = mk.list(
            ID_LV_SCHED,
            &[("File", false), ("Ngày khám", false), ("Số hồ sơ", true), ("Bắt đầu", true), ("Kết thúc", true), ("Ghi chú", false)],
            true,
        );
        let open_out = mk.button("Mở file kết quả", ID_OPEN_OUT);
        let open_rep = mk.button("Mở file báo lỗi", ID_OPEN_REP);
        let open_dir = mk.button("Mở thư mục", ID_OPEN_DIR);
        let res_hint = mk.label("Chọn một dòng của file cần mở (mặc định: file đầu tiên)");
        set_color(res_hint, Some(GRAY));
        let lv_res = mk.list(ID_LV_RES, &[("File", false), ("Mức", false), ("Trường", false), ("Nội dung", false), ("Số dòng", true)], true);

        // trang kiểm tra
        let page_tab = mk.ctl("SysTabControl32", "", TCS_BUTTONS | TCS_FLATBUTTONS | WS_TABSTOP, 0, ID_PAGE);
        for (i, name) in ["Chuyển đổi", "Kiểm tra && sửa file import"].iter().enumerate() {
            let mut t = w(name);
            let mut it: TCITEMW = zeroed();
            it.mask = TCIF_TEXT;
            it.pszText = t.as_mut_ptr();
            send(page_tab, TCM_INSERTITEMW, i, &it as *const _ as isize);
        }
        let chk_add = mk.button("Chọn file...", ID_CHK_ADD);
        let chk_remove = mk.button("Bỏ file đã chọn", ID_CHK_REMOVE);
        let chk_clear = mk.button("Xoá hết", ID_CHK_CLEAR);
        let chk_hint = mk.label("hoặc kéo thả file import (.xlsx) / thư mục vào cửa sổ này");
        set_color(chk_hint, Some(GRAY));
        let lv_chk_files = mk.list(
            ID_LV_CHK_FILES,
            &[("File", false), ("Template", false), ("Số dòng", true), ("Lỗi", true), ("Cảnh báo", true), ("Kết luận", false)],
            true,
        );
        let chk_filter_lbl = mk.label("Xem:");
        let chk_filter = mk.combo(ID_CHK_FILTER);
        for s in ["Tất cả", "Chỉ Lỗi (chặn import)", "Chỉ Cảnh báo"] {
            send(chk_filter, CB_ADDSTRING, 0, w(s).as_ptr() as isize);
        }
        send(chk_filter, CB_SETCURSEL, 0, 0);
        let chk_export = mk.button("Xuất báo lỗi", ID_CHK_EXPORT);
        let chk_open = mk.button("Mở file", ID_CHK_OPEN);
        let chk_dir = mk.button("Mở thư mục", ID_CHK_DIR);
        let chk_status = mk.label("");
        let lv_chk_issues = mk.list(
            ID_LV_CHK_ISSUES,
            &[("Ô", false), ("Mức", false), ("Luật", false), ("Trường", false), ("Giá trị", false), ("Nội dung", false), ("Sửa tự động", false)],
            true,
        );

        let chk_tab = mk.ctl("SysTabControl32", "", WS_CLIPSIBLINGS | WS_TABSTOP, 0, ID_CHK_TAB);
        for (i, name) in ["Lỗi theo ô", "Lịch sau khi xếp", "Kết quả lưu"].iter().enumerate() {
            let mut t = w(name);
            let mut it: TCITEMW = zeroed();
            it.mask = TCIF_TEXT;
            it.pszText = t.as_mut_ptr();
            send(chk_tab, TCM_INSERTITEMW, i, &it as *const _ as isize);
        }
        let lv_chk_sched = mk.list(
            ID_LV_CHK_SCHED,
            &[("Ngày khám", false), ("Số hồ sơ", true), ("Bắt đầu", true), ("Kết thúc", true), ("Ghi chú", false)],
            true,
        );
        let lv_chk_out = mk.list(
            ID_LV_CHK_OUT,
            &[("File đã lưu", false), ("Số dòng", true), ("Lỗi", true), ("Cảnh báo", true), ("Kết luận (kiểm tra lại)", false)],
            true,
        );
        let chk_note = mk.ctl(
            "STATIC",
            "Luôn sửa cho giống template: kiểu ô, khoảng trắng, định dạng, danh mục, mã tỉnh / xã, ID bác sĩ. File gốc giữ nguyên, ghi ra <tên>_sach.xlsx.",
            SS_NOPREFIX,
            0,
            0,
        );
        set_color(chk_note, Some(GRAY));
        let cb_sched = mk.ctl("BUTTON", "Xếp lại giờ khám:", BS_AUTOCHECKBOX as u32 | WS_TABSTOP, 0, ID_CB_SCHED);
        let rb_compact = mk.ctl("BUTTON", "Dồn lịch", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_COMPACT);
        let rb_fill = mk.ctl("BUTTON", "Chỉ lấp", BS_RADIOBUTTON as u32 | WS_TABSTOP, 0, ID_RB_FILL);
        set_check(cb_sched, true);
        set_check(rb_compact, true);
        let cb_lot = mk.ctl("BUTTON", "Chia lô", BS_AUTOCHECKBOX as u32 | WS_TABSTOP, 0, ID_CB_LOT);
        let lot_n = mk.edit(&crate::fix::LOT.to_string(), ID_LOT_N, true);
        let ud_lot = mk.spin(lot_n, 1, 100_000, crate::fix::LOT as i32);
        let lot_unit = mk.label("dòng / lô");
        let cb_split = mk.ctl("BUTTON", "Tách dòng còn lỗi ra file <tên>_loi.xlsx", BS_AUTOCHECKBOX as u32 | WS_TABSTOP, 0, ID_CB_SPLIT);
        set_check(cb_lot, true);
        set_check(cb_split, true);
        let chk_save = mk.button("💾   Lưu file sạch", ID_CHK_SAVE);
        let ver = mk.ctl("STATIC", &format!("v{}", update::VERSION), SS_NOPREFIX | SS_CENTERIMAGE | SS_RIGHT, 0, 0);
        set_color(ver, Some(GRAY));
        let upd = mk.button(UPDATE_TEXT, ID_UPDATE);

        for (i, name) in ["Lịch khám dự kiến", "Kết quả chuyển đổi"].iter().enumerate() {
            let mut t = w(name);
            let mut it: TCITEMW = zeroed();
            it.mask = TCIF_TEXT;
            it.pszText = t.as_mut_ptr();
            send(tab, TCM_INSERTITEMW, i, &it as *const _ as isize);
        }
        // control con mới tạo nằm dưới cùng z-order: đẩy 2 tab xuống đáy SAU khi tạo xong các bảng bên trong
        SetWindowPos(chk_tab, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowPos(tab, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);

        let ui = Ui {
            main,
            title,
            tpl_path,
            tpl_dir,
            tpl_reload,
            tpl_lines,
            add,
            remove,
            clear,
            drop_hint,
            lv_files,
            tpl_for,
            cb_tpl,
            lbl_start,
            start,
            lbl_lanes,
            lanes,
            ud_lanes,
            rb_fixed,
            fixed,
            ud_fixed,
            fixed_unit,
            rb_random,
            rmin,
            ud_rmin,
            lbl_to,
            rmax,
            ud_rmax,
            rand_unit,
            reroll,
            note,
            lbl_pulse,
            rb_pulse_one,
            rb_pulse_range,
            doctor,
            run,
            tab,
            lv_sched,
            lv_res,
            open_out,
            open_rep,
            open_dir,
            res_hint,
            page_tab,
            chk_add,
            chk_remove,
            chk_clear,
            chk_hint,
            lv_chk_files,
            chk_filter_lbl,
            chk_filter,
            chk_export,
            chk_open,
            chk_dir,
            chk_status,
            lv_chk_issues,
            chk_tab,
            lv_chk_sched,
            lv_chk_out,
            chk_note,
            cb_sched,
            rb_compact,
            rb_fill,
            cb_lot,
            lot_n,
            ud_lot,
            lot_unit,
            cb_split,
            chk_save,
            ver,
            upd,
        };
        let dpi = GetDpiForWindow(main).max(96);
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                ui,
                all: mk.all,
                font: null_mut(),
                bold: null_mut(),
                big: null_mut(),
                dpi,
                tab: 0,
                sections: Vec::new(),
                tpl_dir: job::default_template_dir(),
                templates: Vec::new(),
                tpl_errors: Vec::new(),
                files: Vec::new(),
                doctors: Vec::new(),
                seed: fastrand::u64(..),
                page: 0,
                checks: Vec::new(),
                chk_tab: 0,
            })
        });
        // file truyền qua dòng lệnh (hoặc kéo thả lên icon exe) được nạp sẵn
        let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).collect();
        with_state(|st| {
            st.make_fonts();
            st.reload_templates();
            // file đã đúng dạng import V20 -> trang kiểm tra; còn lại -> trang chuyển đổi
            let (imports, sources): (Vec<PathBuf>, Vec<PathBuf>) =
                args.into_iter().partition(|p| p.is_file() && gui_check::is_import_file(p, &st.templates));
            st.add_paths(sources);
            st.add_check_paths(imports);
            st.refresh_files_ui(&[]);
            st.refresh_checks_ui(None);
            if !st.checks.is_empty() && st.files.is_empty() {
                st.page = 1;
                send(st.ui.page_tab, TCM_SETCURSEL, 1, 0);
            }
            st.show_page();
        });

        // kích thước ban đầu: 1120 x 800 DIP, không vượt vùng làm việc của màn hình, đặt giữa
        let mut r = RECT { left: 0, top: 0, right: 1120 * dpi as i32 / 96, bottom: 800 * dpi as i32 / 96 };
        AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, 0, WS_EX_CONTROLPARENT, dpi);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST), &mut mi);
        let wa = mi.rcWork;
        let ww = (r.right - r.left).min(wa.right - wa.left);
        let wh = (r.bottom - r.top).min(wa.bottom - wa.top);
        SetWindowPos(
            main,
            null_mut(),
            wa.left + (wa.right - wa.left - ww) / 2,
            wa.top + (wa.bottom - wa.top - wh) / 2,
            ww,
            wh,
            SWP_NOZORDER,
        );
        with_state(|st| st.layout());
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        // kiểm tra bản mới ở luồng nền; chỉ hỏi khi có bản mới, lỗi mạng thì im lặng
        start_update_check(main, false);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(main, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    }
}
