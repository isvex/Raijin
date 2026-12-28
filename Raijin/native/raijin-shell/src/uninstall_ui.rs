// The uninstaller window, matching the former WPF one (Raijin.Updater UninstallUi.cs, since removed): a rounded Midnight window with the
// teal glow and the Raijin mark, "Uninstall Raijin?" with the "Also delete my browsing data" box, a gliding progress bar while
// the files are removed, then a teal ring and check ("Raijin has been removed"). Everything is painted by this window (no
// controls); Tab/Space/Enter/Esc work, and the buttons are announced by name through the window text of each page.
use crate::win32::{DispatchMessageW, GetMessageW, Msg, TranslateMessage};
use crate::{ui, webview::{wide, Obj}};
use std::ptr::{null, null_mut};

#[repr(C)] #[derive(Clone, Copy, Default)] struct Rc { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)] struct WndClass { size: u32, style: u32, proc_: unsafe extern "system" fn(Obj, u32, usize, isize) -> isize, cls_extra: i32, wnd_extra: i32, instance: Obj, icon: Obj, cursor: Obj, background: Obj, menu: *const u16, class: *const u16, small_icon: Obj }
#[repr(C)] struct PaintStruct { dc: Obj, erase: i32, rc: Rc, restore: i32, inc: i32, reserved: [u8; 32] }

#[link(name = "user32")] unsafe extern "system" {
    fn RegisterClassExW(c: *const WndClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Obj, menu: Obj, inst: Obj, param: *mut std::ffi::c_void) -> Obj;
    fn DefWindowProcW(h: Obj, m: u32, w: usize, l: isize) -> isize; fn DestroyWindow(h: Obj) -> i32; fn ShowWindow(h: Obj, c: i32) -> i32;
    fn PostQuitMessage(code: i32); fn PostMessageW(h: Obj, m: u32, w: usize, l: isize) -> i32;
    
    fn BeginPaint(h: Obj, p: *mut PaintStruct) -> Obj; fn EndPaint(h: Obj, p: *const PaintStruct) -> i32; fn InvalidateRect(h: Obj, r: *const Rc, erase: i32) -> i32; fn SetForegroundWindow(h: Obj) -> i32; fn LoadCursorW(inst: Obj, name: usize) -> Obj;
    fn LoadImageW(inst: Obj, name: usize, kind: u32, cx: i32, cy: i32, flags: u32) -> Obj; fn GetSystemMetrics(i: i32) -> i32;
    fn DrawTextW(dc: Obj, t: *const u16, n: i32, r: *mut Rc, f: u32) -> i32; fn FillRect(dc: Obj, r: *const Rc, b: Obj) -> i32;
    fn SetWindowRgn(h: Obj, r: Obj, redraw: i32) -> i32; fn SetWindowPos(h: Obj, after: Obj, x: i32, y: i32, w: i32, hh: i32, f: u32) -> i32;
    fn GetDpiForSystem() -> u32; fn SystemParametersInfoW(a: u32, b: u32, c: *mut std::ffi::c_void, d: u32) -> i32; fn SetCapture(h: Obj) -> Obj; fn ReleaseCapture() -> i32;
    fn SetWindowTextW(h: Obj, t: *const u16) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" {
    fn CreateCompatibleDC(dc: Obj) -> Obj; fn CreateCompatibleBitmap(dc: Obj, w: i32, h: i32) -> Obj; fn SelectObject(dc: Obj, o: Obj) -> Obj; fn DeleteObject(o: Obj) -> i32; fn DeleteDC(dc: Obj) -> i32;
    fn BitBlt(dst: Obj, x: i32, y: i32, w: i32, h: i32, src: Obj, sx: i32, sy: i32, rop: u32) -> i32; fn CreateSolidBrush(c: u32) -> Obj;
    fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, i: u32, u: u32, s: u32, cs: u32, op: u32, cp: u32, q: u32, pf: u32, face: *const u16) -> Obj;
    fn SetBkMode(dc: Obj, m: i32) -> i32; fn SetTextColor(dc: Obj, c: u32) -> u32; fn CreateRoundRectRgn(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> Obj;
}
#[link(name = "kernel32")] unsafe extern "system" { fn GetModuleHandleW(n: *const u16) -> Obj; }

const MARK: &[u8] = include_bytes!("../assets/raijin-mark.png");
// COLORREF values (0x00BBGGRR) of the WPF uninstaller's palette.
const BG: u32 = 0x002A_221E; const SURFACE: u32 = 0x003B_302B; const LINE: u32 = 0x0050_413A; const INK: u32 = 0x00F0_E9E5; const MUTED: u32 = 0x00BC_ACA3;
const FILL: u32 = 0x00D4_6F3B; const FILL_HOVER: u32 = 0x00E0_7D4A; const HOVER: u32 = 0x0044_3731; const TEAL: u32 = 0x00B4_D63C;
const DONE_MSG: u32 = 0x8001;
static mut T0: u64 = 0; static mut DONE_MS: u64 = 0; // Animation clocks (ms): the window opening, the done page

#[derive(Clone, Copy, PartialEq)] enum Page { Confirm, Working, Done, Failed }
struct State { install: Option<bool>, done_at: u32, window: Obj, scale: f32, page: Page, delete_data: bool, hot: u8, pressed: u8, focus: u8, tick: u32, ring: f32, code: i32, answer: Option<bool>, fonts: Vec<(f32, i32, Obj)>, back: (i32, bool, Obj) }
static mut ST: Option<State> = None;
fn st() -> &'static mut State { unsafe { (*(&raw mut ST)).as_mut().expect("uninstall window") } }
fn d(v: f32) -> i32 { (v * st().scale).round() as i32 }
unsafe fn font(size: f32, weight: i32) -> Obj {
    unsafe {
        let s = st(); if let Some(f) = s.fonts.iter().find(|f| f.0 == size && f.1 == weight) { return f.2; }
        let f = CreateFontW(-d(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()); s.fonts.push((size, weight, f)); f
    }
}
unsafe fn text(dc: Obj, rc: &mut Rc, size: f32, weight: i32, color: u32, flags: u32, t: &str) { unsafe { let old = SelectObject(dc, font(size, weight)); SetBkMode(dc, 1); SetTextColor(dc, color); DrawTextW(dc, wide(t).as_ptr(), -1, rc, flags); SelectObject(dc, old); } }
fn rect(x: f32, y: f32, w: f32, h: f32) -> Rc { Rc { left: d(x), top: d(y), right: d(x + w), bottom: d(y + h) } }
fn ur(r: &Rc) -> ui::Rect { ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom } }
const W: f32 = 520.0;
// What went wrong, set by the worker (setup) before it reports a failure; shown on the failed page.
pub static DETAIL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn height(p: Page) -> f32 { match p { Page::Confirm => 396.0, Page::Working => 316.0, _ => 372.0 } }
// (id, label, primary) of the buttons shown on a page, right to left.
fn buttons(p: Page) -> Vec<(u8, &'static str, bool)> { if p == Page::Done && st().install.is_some() { return vec![]; } match p { Page::Confirm => vec![(1, "Uninstall", true), (2, "Cancel", false)], Page::Working => vec![], Page::Failed if st().install.is_none() && st().code == 6 => vec![(4, "Force close", true), (2, "Close", false)], _ => vec![(2, "Close", true)] } }
fn button_rect(p: Page, id: u8) -> Rc {
    let list = buttons(p); let mut right = W - 32.0; let y = height(p) - 24.0 - 38.0;
    for (bid, label, _) in &list { let w = (112.0f32).max(label.len() as f32 * 8.5 + 36.0); if *bid == id { return rect(right - w, y, w, 38.0); } right -= w + 10.0; }
    Rc::default()
}
fn inside(r: &Rc, x: i32, y: i32) -> bool { x >= r.left && x < r.right && y >= r.top && y < r.bottom }
fn checkbox_rect() -> Rc { rect(40.0, 244.0, 440.0, 28.0) }

fn show_page_title(p: Page) -> &'static str { match p { Page::Confirm => "Uninstall Raijin", Page::Working => "Removing Raijin", Page::Done => "Raijin has been removed", Page::Failed => "Raijin couldn't be removed" } }

unsafe fn paint(h: Obj) {
    unsafe {
        let _t = crate::vsync::timed("paint-setup"); let mut ps: PaintStruct = std::mem::zeroed(); let screen = BeginPaint(h, &mut ps);
        let s = st(); let (w, hh) = (d(W), d(height(s.page)));
        let dc = CreateCompatibleDC(screen); let bmp = CreateCompatibleBitmap(screen, w, hh); let old = SelectObject(dc, bmp);
        // The soft glows take far longer to draw than a frame lasts: drawn once per page, then copied.
        let key = (hh, s.page == Page::Done); if s.back.2.is_null() || (s.back.0, s.back.1) != key {
        if !s.back.2.is_null() { DeleteObject(s.back.2); } s.back = (key.0, key.1, CreateCompatibleBitmap(screen, w, hh)); let dc = CreateCompatibleDC(screen); let kept = SelectObject(dc, s.back.2);
        let brush = CreateSolidBrush(BG); let all = Rc { left: 0, top: 0, right: w, bottom: hh }; FillRect(dc, &all, brush); DeleteObject(brush);
        ui::glow_exact(dc, d(40.0) as f32, 0.0, d(300.0) as f32, TEAL, 0.16); ui::glow_exact(dc, (w - d(40.0)) as f32, hh as f32, d(260.0) as f32, TEAL, 0.08);
        let cx = w / 2;
        ui::glow_exact(dc, cx as f32, d(80.0) as f32, d(65.0) as f32, TEAL, if s.page == Page::Done { 0.30 } else { 0.27 });
        SelectObject(dc, kept); DeleteDC(dc); }
        let cx = w / 2;
        let from = CreateCompatibleDC(screen); let kept = SelectObject(from, s.back.2); BitBlt(dc, 0, 0, w, hh, from, 0, 0, 0x00CC_0020); SelectObject(from, kept); DeleteDC(from);
        let all = Rc { left: 0, top: 0, right: w, bottom: hh };
        if s.page == Page::Done {
            let sweep = s.ring.min(1.0);
            if sweep >= 1.0 { ui::ring(dc, (cx - d(42.0)) as f32, d(38.0) as f32, d(84.0) as f32, TEAL, d(4.0) as f32); }
            else if sweep > 0.0 { // The ring draws itself as a growing arc of dots
                let n = (sweep * 48.0) as i32; for i in 0..n { let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 48.0 * std::f32::consts::TAU; ui::ellipse(dc, cx as f32 + a.cos() * d(40.0) as f32 - d(2.0) as f32, d(80.0) as f32 + a.sin() * d(40.0) as f32 - d(2.0) as f32, d(4.0) as f32, d(4.0) as f32, TEAL); }
            }
            if sweep >= 0.8 { let mut r = rect(W / 2.0 - 40.0, 54.0, 80.0, 56.0); let old = SelectObject(dc, match s.fonts.iter().find(|f| f.0 == -1.0) { Some(f) => f.2, None => { let f = CreateFontW(-d(36.0), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe MDL2 Assets").as_ptr()); s.fonts.push((-1.0, 0, f)); f } }); SetBkMode(dc, 1); SetTextColor(dc, TEAL); DrawTextW(dc, wide("\u{E73E}").as_ptr(), -1, &mut r, 0x25); SelectObject(dc, old); }
        } else { ui::png(dc, MARK, (cx - d(38.0)) as f32, d(42.0) as f32, d(76.0) as f32, d(76.0) as f32); }
        let detail = DETAIL.lock().map(|d| d.clone()).unwrap_or_default();
        let (title, body) = if let Some(updating) = s.install { match s.page {
            Page::Working => (if updating { "Updating Raijin…" } else { "Installing Raijin…" }, "This takes a few seconds. Raijin opens when it's done."),
            Page::Done => ("Raijin is ready", "Opening Raijin…"),
            _ => ("Raijin couldn't be installed", if detail.is_empty() { "Nothing was changed. Run the setup again." } else { detail.as_str() }),
        } } else { match s.page {
            Page::Confirm => ("Uninstall Raijin?", "Raijin will be removed from this PC. Your bookmarks, history and settings are kept unless you choose to delete them."),
            Page::Working => ("Removing Raijin…", "This takes a few seconds."),
            Page::Done => ("Raijin has been removed", if crate::setup::DATA_LEFT.load(std::sync::atomic::Ordering::Relaxed) { crate::setup::DATA_LEFT_TEXT } else if s.delete_data { "Your browsing data was deleted too." } else { "Your bookmarks, history and settings were kept, so they're there if you reinstall." }),
            Page::Failed => ("Raijin couldn't be removed", match s.code { 6 => "Raijin is still running and couldn't be closed. Choose Force close to end it now and finish removing it. Tabs that weren't saved may be lost.", 7 => "This copy of Raijin is not installed for this Windows user.", _ => "Something stopped the removal. Nothing of yours was deleted. Try again from Windows Settings > Apps." }),
        } };
        let mut r = rect(40.0, 130.0, W - 80.0, 40.0); text(dc, &mut r, 24.0, 600, INK, 0x1 | 0x4 | 0x20, title); // DT_CENTER|DT_VCENTER|DT_SINGLELINE
        let mut r = rect(48.0, 176.0, W - 96.0, 64.0); text(dc, &mut r, 14.0, 400, MUTED, 0x1 | 0x10, body); // DT_CENTER|DT_WORDBREAK
        if s.page == Page::Confirm {
            let c = checkbox_rect(); let box_ = Rc { left: c.left + d(52.0), top: c.top + d(4.0), right: c.left + d(72.0), bottom: c.top + d(24.0) };
            if s.delete_data { ui::round_rect(dc, &ur(&box_), d(4.0) as f32, Some(FILL), None); let mut m = box_; text(dc, &mut m, 13.0, 700, 0xFFFFFF, 0x25, "\u{2713}"); }
            else { ui::round_rect(dc, &ur(&box_), d(4.0) as f32, Some(SURFACE), Some((MUTED, 1.2))); }
            if s.focus == 3 { ui::round_rect(dc, &ur(&Rc { left: box_.left - d(3.0), top: box_.top - d(3.0), right: box_.right + d(3.0), bottom: box_.bottom + d(3.0) }), d(6.0) as f32, None, Some((0x00F8_B48A, 2.0))); }
            let mut l = Rc { left: box_.right + d(10.0), top: c.top, right: c.right, bottom: c.bottom }; text(dc, &mut l, 14.0, 400, INK, 0x4 | 0x20, "Also delete my browsing data");
            let mut n = rect(122.0, 276.0, W - 162.0, 36.0); /* under its label */ text(dc, &mut n, 12.0, 400, MUTED, 0x10, "Bookmarks, history, saved passwords, cookies, extensions and settings stored by Raijin. This can't be undone.");
        }
        if s.page == Page::Working { // A track with a teal segment gliding across it
            let track = rect(W / 2.0 - 140.0, 244.0, 280.0, 6.0); ui::round_rect(dc, &ur(&track), d(3.0) as f32, Some(SURFACE), None);
            let phase = (crate::motion::now().saturating_sub(T0) % 1320) as f32 / 1320.0; /* time-based: smooth at any frame rate */ let seg = 90.0; let x = -seg + phase * (280.0 + seg);
            let (a, b) = (x.max(0.0), (x + seg).min(280.0)); if b > a { ui::round_rect(dc, &ur(&rect(W / 2.0 - 140.0 + a, 244.0, b - a, 6.0)), d(3.0) as f32, Some(TEAL), None); }
        }
        for (id, label, primary) in buttons(s.page) {
            let b = button_rect(s.page, id); let hot = s.hot == id; let (fill, fg) = if primary { (if hot { FILL_HOVER } else { FILL }, 0xFFFFFF) } else { (if hot { HOVER } else { SURFACE }, INK) };
            let stroke = if s.focus == id { Some((0x00F8_B48A, 2.0)) } else { None };
            ui::round_rect(dc, &ur(&b), d(8.0) as f32, Some(fill), stroke); let mut t = b; text(dc, &mut t, 14.0, 600, fg, 0x25, label);
        }
        ui::round_rect(dc, &ur(&all), d(12.0) as f32, None, Some((LINE, 1.0)));
        BitBlt(screen, 0, 0, w, hh, dc, 0, 0, 0x00CC_0020); SelectObject(dc, old); DeleteObject(bmp); DeleteDC(dc); EndPaint(h, &ps);
    }
}
unsafe fn apply_size(h: Obj) {
    unsafe {
        let s = st(); let (w, hh) = (d(W), d(height(s.page)));
        SetWindowPos(h, null_mut(), 0, 0, w, hh, 0x16); // SWP_NOMOVE|NOZORDER|NOACTIVATE
        if !crate::ui::round_window(h) { SetWindowRgn(h, CreateRoundRectRgn(0, 0, w + 1, hh + 1, d(24.0), d(24.0)), 1); }
        if s.install.is_none() { SetWindowTextW(h, wide(show_page_title(s.page)).as_ptr()); } InvalidateRect(h, null(), 0);
    }
}
unsafe fn activate(h: Obj, id: u8) {
    unsafe {
        let s = st();
        match (s.page, id) {
            (Page::Confirm, 1) => { s.answer = Some(s.delete_data); s.page = Page::Working; s.focus = 0; s.hot = 0; apply_size(h); crate::vsync::run(crate::vsync::SETUP, frame); PostMessageW(h, 0x8002, 0, 0); }
            (Page::Failed, 4) => { s.page = Page::Working; s.focus = 0; s.hot = 0; apply_size(h); crate::vsync::run(crate::vsync::SETUP, frame); PostMessageW(h, 0x8002, 1, 0); } // Force close, then remove again
            (Page::Confirm, 2) | (Page::Failed, 2) | (Page::Done, 2) => { DestroyWindow(h); }
            _ => {}
        }
    }
}
unsafe fn hit(x: i32, y: i32) -> u8 { let s = st(); for (id, _, _) in buttons(s.page) { if inside(&button_rect(s.page, id), x, y) { return id; } } if s.page == Page::Confirm && inside(&checkbox_rect(), x, y) { return 3; } 0 }
// One frame of the progress bar, the ring that draws itself, or the ready page's wait.
unsafe fn frame() -> bool {
    unsafe {
        let Some(s) = (*(&raw mut ST)).as_mut() else { return false }; let now = crate::motion::now(); s.tick = (now.saturating_sub(T0) / 30) as u32; /* 30 ms units, as the layout was designed */
        match s.page {
            Page::Working => { let r = rect(W / 2.0 - 142.0, 242.0, 284.0, 10.0); InvalidateRect(s.window, &r, 0); true }
            Page::Done if s.ring < 1.0 => { s.ring = if crate::motion::enabled() { (now.saturating_sub(DONE_MS) as f32 * 0.0015).min(1.0) } else { 1.0 }; let r = rect(W / 2.0 - 48.0, 32.0, 96.0, 96.0); InvalidateRect(s.window, &r, 0); true }
            Page::Done if s.install.is_some() => { if s.tick > s.done_at + 40 { DestroyWindow(s.window); return false; } true } // The ready page stays for about a second
            _ => false,
        }
    }
}
unsafe extern "system" fn proc_(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => { paint(h); 0 } // WM_PAINT
            0x0014 => 1,              // WM_ERASEBKGND
            0x0200 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); let n = hit(x, y); ui::track_leave(h); if n != st().hot { st().hot = n; InvalidateRect(h, null(), 0); } 0 } // WM_MOUSEMOVE
            0x02A3 => { if st().hot != 0 { st().hot = 0; InvalidateRect(h, null(), 0); } 0 } // WM_MOUSELEAVE
            0x0201 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); st().pressed = hit(x, y); SetCapture(h); // WM_LBUTTONDOWN: drag the window from empty space
                if st().pressed == 0 { ReleaseCapture(); #[link(name = "user32")] unsafe extern "system" { fn SendMessageW(h: Obj, m: u32, w: usize, l: isize) -> isize; } SendMessageW(h, 0x00A1, 2, 0); } 0 } // WM_NCLBUTTONDOWN, HTCAPTION
            0x0202 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); ReleaseCapture(); let n = hit(x, y); let p = st().pressed; st().pressed = 0;
                if n != 0 && n == p { if n == 3 { let s = st(); s.delete_data = !s.delete_data; s.focus = 3; InvalidateRect(h, null(), 0); } else { activate(h, n); } } 0 } // WM_LBUTTONUP
            0x0100 => { // WM_KEYDOWN: Tab cycles, Space/Enter act, Esc cancels
                let s = st();
                match w {
                    0x1B if s.page != Page::Working => { DestroyWindow(h); }
                    0x09 if s.page == Page::Failed && buttons(s.page).len() == 2 => { s.focus = if s.focus == 4 { 2 } else { 4 }; InvalidateRect(h, null(), 0); }
                    0x09 if s.page == Page::Confirm => { s.focus = match s.focus { 0 => 3, 3 => 2, 2 => 1, _ => 3 }; InvalidateRect(h, null(), 0); }
                    0x20 if s.focus == 3 => { s.delete_data = !s.delete_data; InvalidateRect(h, null(), 0); }
                    0x0D | 0x20 => { let id = if s.focus == 0 || s.focus == 3 { buttons(s.page).first().map_or(0, |b| b.0) } else { s.focus }; if id != 0 { activate(h, id); } }
                    _ => {}
                }
                0 }
            DONE_MSG => { let s = st(); s.code = w as i32; if s.install.is_some() && s.code == 0 && !LINGER { DestroyWindow(h); return 0; } s.page = if s.code == 0 { Page::Done } else { Page::Failed }; s.ring = 0.0; s.focus = 2; s.done_at = s.tick; DONE_MS = crate::motion::now(); apply_size(h); 0 }
            0x0010 => { if st().page == Page::Working { 0 } else { DestroyWindow(h); 0 } } // WM_CLOSE: not while files are being removed
            0x0002 => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
// Shows the uninstaller. `work(delete_data)` runs on a worker thread once the person confirms and returns the exit code (0 = removed).
// Returns None when cancelled, else the code.
// `work(delete_data, force)` may run a second time, with force, when the person chooses Force close on the failed page.
pub unsafe fn run(work: impl Fn(bool, bool) -> i32 + Send + Sync + 'static) -> Option<i32> { unsafe { run_mode(None, std::sync::Arc::new(work)) } }
// Install / update: the same window opens straight on its progress page (no questions), reports the result and closes itself.
// `linger`: keep the "ready" page for about a second (setup by hand); the update bridge closes it at once so Raijin opens immediately.
pub unsafe fn run_install(updating: bool, linger: bool, work: impl FnOnce() -> i32 + Send + 'static) -> i32 { unsafe { LINGER = linger; let once = std::sync::Mutex::new(Some(work)); run_mode(Some(updating), std::sync::Arc::new(move |_, _| once.lock().ok().and_then(|mut w| w.take()).map_or(1, |w| w()))).unwrap_or(1) } }
static mut LINGER: bool = true;
unsafe fn run_mode(install: Option<bool>, work: std::sync::Arc<dyn Fn(bool, bool) -> i32 + Send + Sync>) -> Option<i32> {
    unsafe {
        let dpi = GetDpiForSystem().max(96); let scale = dpi as f32 / 96.0;
        let scale = if cfg!(feature = "fault-injection") { std::env::var("RAIJIN_TEST_SETUP_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).map_or(scale, |v| v.clamp(1.0, 4.0)) } else { scale }; // a test of other display scales
        T0 = crate::motion::now(); *(&raw mut ST) = Some(State { install: None, done_at: 0, window: null_mut(), scale, page: Page::Confirm, delete_data: false, hot: 0, pressed: 0, focus: 0, tick: 0, ring: 0.0, code: 0, answer: None, fonts: Vec::new(), back: (0, false, null_mut()) });
        let inst = GetModuleHandleW(null()); let class = wide("RaijinUninstall");
        let wc = WndClass { size: std::mem::size_of::<WndClass>() as u32, style: 0, proc_, cls_extra: 0, wnd_extra: 0, instance: inst, icon: LoadImageW(inst, 1, 1, GetSystemMetrics(11), GetSystemMetrics(12), 0), cursor: LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), class: class.as_ptr(), small_icon: LoadImageW(inst, 1, 1, GetSystemMetrics(49), GetSystemMetrics(50), 0) };
        RegisterClassExW(&wc);
        let mut work_area = Rc::default(); SystemParametersInfoW(0x30, 0, &mut work_area as *mut Rc as *mut std::ffi::c_void, 0);
        let (w, hh) = (d(W), d(height(if install.is_some() { Page::Working } else { Page::Confirm })));
        let (x, y) = (work_area.left + ((work_area.right - work_area.left) - w) / 2, work_area.top + ((work_area.bottom - work_area.top) - hh) / 2);
        let window = CreateWindowExW(0x0004_0000, class.as_ptr(), wide(if install.is_some() { "Raijin setup" } else { show_page_title(Page::Confirm) }).as_ptr(), 0x8000_0000, x, y, w, hh, null_mut(), null_mut(), inst, null_mut()); // WS_EX_APPWINDOW; WS_POPUP
        st().window = window; st().install = install; if !crate::ui::round_window(window) { SetWindowRgn(window, CreateRoundRectRgn(0, 0, w + 1, hh + 1, d(24.0), d(24.0)), 1); }
        if install.is_some() { st().page = Page::Working; st().answer = Some(false); apply_size(window); crate::vsync::run(crate::vsync::SETUP, frame); PostMessageW(window, 0x8002, 0, 0); }
        ShowWindow(window, 5); SetForegroundWindow(window);
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == 0x8002 && msg.hwnd == window { // The person confirmed: remove on a worker thread, tell the window when done
                let (delete, force) = (st().delete_data, msg.wparam != 0); let target = window as usize; let f = work.clone();
                std::thread::spawn(move || { let code = f(delete, force); PostMessageW(target as Obj, DONE_MSG, code as usize, 0); });
                continue;
            }
            TranslateMessage(&msg); DispatchMessageW(&msg);
        }
        let s = (*(&raw mut ST)).take().unwrap();
        for f in s.fonts { DeleteObject(f.2); } if !s.back.2.is_null() { DeleteObject(s.back.2); }
        if s.answer.is_some() { Some(s.code) } else { None }
    }
}
