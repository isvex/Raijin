//! Web engine updates (owner, 2026-12-08: approved previews 1, 2a, 2b and 3 of the engine-update notice).
//! The Evergreen WebView2 runtime installs engine security updates by itself, but a running browser keeps the old engine until
//! every engine process ends. Raijin listens for ICoreWebView2Environment NewBrowserVersionAvailable and then offers a restart
//! (a dot on the menu button, a menu row, Settings > About). When Microsoft Edge Update is turned off (some cleanup tools do this)
//! the engine silently falls behind; an offline check of the engine's major version against the date flags that case with a slim
//! dismissible bar and the About card. Nothing is sent anywhere; the check uses only the local engine version and the clock.
use crate::{app, px, wide, Hwnd, Rect, webview::{self, call, handler, Event, Obj}};
use std::ptr::{null, null_mut};

/// A known stable engine release: major 158 shipped around 2026-12-02 (days since 1970-01-01).
const ANCHOR: (u32, i64) = (158, 20_789);
/// Chromium ships a major about every four weeks; 30 days per major keeps the estimate on the late side (yearly breaks).
const DAYS_PER_MAJOR: i64 = 30;
/// Four majors (about four months) behind is out of date; Extended Stable stays within two.
const BEHIND: u32 = 4;
const H: f32 = 40.0;
/// The main menu's restart row (preview 1).
pub const MENU_RESTART: usize = 90;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State { Current, Ready, Stale }
static mut READY: bool = false;
static mut STALE: bool = false;
static mut VERSION: String = String::new();
static mut TOKEN: Option<i64> = None;
static mut DISMISSED: bool = false;

pub fn expected_major(today: i64) -> u32 { ANCHOR.0 + ((today - ANCHOR.1).max(0) / DAYS_PER_MAJOR) as u32 }
pub fn is_stale(version: &str, today: i64) -> bool {
    let Some(major) = version.split('.').next().and_then(|m| m.trim().parse::<u32>().ok()) else { return false };
    major > 0 && major + BEHIND <= expected_major(today)
}
fn today() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64 / 86_400).unwrap_or(0) }
pub fn version() -> String { unsafe { (*(&raw const VERSION)).clone() } }
/// Private windows cannot restart Raijin (their tabs are not kept), so they show only the out-of-date warning.
pub fn state() -> State {
    unsafe {
        if READY && !app().preferences.private { State::Ready } else if STALE { State::Stale } else { State::Current }
    }
}

/// The environment is ready: watch for a newer engine and check this one's age.
pub unsafe fn attach(env: Obj) {
    unsafe {
        let h = handler(Event::EngineUpdate, 0); let mut token = 0i64;
        if call!(env, 6, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0 { TOKEN = Some(token); } // add_NewBrowserVersionAvailable
        webview::release(h.cast());
        *(&raw mut VERSION) = crate::store::engine_version();
        STALE = is_stale(&version(), today());
        SetPropW(app().main, wide(PROFILE_PROP).as_ptr(), profile_key(&app().data.to_string_lossy()) as Obj);
        changed();
    }
}
/// Before the environment is released.
pub unsafe fn detach() {
    unsafe {
        if let Some(token) = (*(&raw mut TOKEN)).take() && !app().env.is_null() { call!(app().env, 7, fn(i64), token); } // remove_NewBrowserVersionAvailable
        leave_profile();
    }
}
// A closing window no longer counts as one that keeps the engine running (secure_dns::wait_for_closing_engine).
pub unsafe fn leave_profile() { unsafe { RemovePropW(app().main, wide(PROFILE_PROP).as_ptr()); } }

// Windows of one profile share one engine, so all of them close for an engine restart; windows of other profiles (other data
// folders) keep running. (A Raijin update instead closes every window of the install: its files are replaced.) Each main window
// carries its profile's key as a window property, which other processes can read.
const PROFILE_PROP: &str = "RaijinProfile";
pub fn profile_key(data: &str) -> usize {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a over the folder, case-insensitive (Windows paths)
    for b in data.trim_end_matches(['\\', '/']).to_lowercase().replace('/', "\\").bytes() { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); }
    (h as usize) | 1
}
#[link(name = "user32")] unsafe extern "system" {
    fn SetPropW(h: Hwnd, name: *const u16, data: Obj) -> i32; fn GetPropW(h: Hwnd, name: *const u16) -> Obj; fn RemovePropW(h: Hwnd, name: *const u16) -> Obj;
    fn EnumWindows(f: unsafe extern "system" fn(Hwnd, isize) -> i32, l: isize) -> i32;
    fn GetClassNameW(h: Hwnd, name: *mut u16, n: i32) -> i32; fn GetWindowThreadProcessId(h: Hwnd, pid: *mut u32) -> u32;
}
// The other Raijin windows that run on this profile's engine now.
fn profile_windows() -> Vec<Hwnd> {
    unsafe extern "system" fn each(h: Hwnd, found: isize) -> i32 {
        unsafe {
            let (key, list) = &mut *(found as *mut (isize, Vec<Hwnd>));
            let mut pid = 0u32; GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() { return 1; }
            let mut name = [0u16; 32]; let n = GetClassNameW(h, name.as_mut_ptr(), 32);
            if String::from_utf16_lossy(&name[..n.max(0) as usize]) == "RaijinNativeShell" && GetPropW(h, wide(PROFILE_PROP).as_ptr()) as isize == *key { list.push(h); }
            1
        }
    }
    let mut found = (profile_key(&app().data.to_string_lossy()) as isize, Vec::new());
    unsafe { EnumWindows(each, &raw mut found as isize); }
    found.1
}
pub fn profile_open_elsewhere() -> bool { !profile_windows().is_empty() }
unsafe fn close_profile_windows() { unsafe { for h in profile_windows() { crate::PostMessageW(h, 0x0010, crate::session::PRESERVE_CLOSE, 0); } } }
/// NewBrowserVersionAvailable: a newer engine is installed and starts with the next launch.
pub unsafe fn available() { unsafe { READY = true; changed(); } }
unsafe fn changed() { unsafe { crate::InvalidateRect(app().main, null(), 0); crate::settings::update_status(); crate::internal_pages::redraw_all(); relayout(); } }

/// Restart Raijin on the new engine; tabs and sign-ins come back as for a Raijin update.
pub unsafe fn restart() { unsafe { if app().preferences.private { return; } close_profile_windows(); crate::appupdate::restart_window(); } }
/// "How to fix": what turned updates off and how to turn them back on; Yes opens Microsoft's WebView2 Runtime page.
pub unsafe fn how_to_fix() {
    unsafe {
        let text = format!("Raijin's web engine (Microsoft Edge WebView2 Runtime {}) is missing security fixes. Microsoft Edge Update keeps it current, and it looks turned off on this PC. Some cleanup and debloat tools do this.\n\nTo fix it:\n1. Turn Microsoft Edge Update back on (the Windows services \"Microsoft Edge Update Service\"), or install the latest WebView2 Runtime from Microsoft.\n2. Restart Raijin.\n\nOpen Microsoft's WebView2 Runtime page?", version());
        if crate::MessageBoxW(app().main, wide(&text).as_ptr(), wide("Update the web engine").as_ptr(), 0x34) == 6 { // MB_YESNO|MB_ICONWARNING
            crate::new_tab(Some("https://developer.microsoft.com/microsoft-edge/webview2/".into()));
        }
    }
}
/// The About card's engine row: label, description and button text, and whether the button is the primary (filled) one.
pub fn settings_row() -> (String, &'static str, &'static str, bool) {
    let v = version(); let named = if v.is_empty() { "Browsing engine".to_string() } else { format!("Browsing engine  {v}") };
    match state() {
        State::Ready => (named, "A security update for the web engine has installed. Restart Raijin to start using it; your tabs come back.", "Restart now", true),
        State::Stale => (format!("{named}  (out of date)"), "This engine is missing security fixes. Its updates come through Microsoft Edge Update, which looks turned off on this PC (some cleanup tools do this). Turn it back on, then restart Raijin.", "How to fix", false),
        State::Current => (named, "Raijin runs on the Chromium engine, which Microsoft Edge Update keeps current; Raijin offers a restart when an engine security update is ready. Filter lists and Twitch extension updates arrive separately from Raijin updates. Raijin adds no analytics or remote search suggestions.", "Details\u{2026}", false),
    }
}
pub unsafe fn settings_button() { unsafe { match state() { State::Ready => restart(), State::Stale => how_to_fix(), State::Current => crate::settings::engine_details() } } }
/// Amber for the warning, readable on dark and light themes.
pub fn amber() -> u32 { crate::rgb(if crate::theme::dark() { 0xE8B04A } else { 0x9A6700 }) }
/// The About card's engine tile: the restart arrow, the warning sign or the globe.
pub fn settings_glyph() -> Option<(&'static str, Option<u32>)> {
    match state() { State::Ready => Some(("\u{E777}", None)), State::Stale => Some(("\u{E7BA}", Some(amber()))), State::Current => None }
}
/// The menu button's dot: accent when a restart is waiting, amber when the engine is out of date.
pub unsafe fn draw_dot(dc: Obj, button: &Rect) {
    unsafe {
        let color = match state() { State::Ready => crate::theme::accent(), State::Stale => amber(), State::Current => return };
        let d = px(8.0); let r = crate::ui::Rect { left: button.right - d - px(3.0), top: button.top + px(3.0), right: button.right - px(3.0), bottom: button.top + px(3.0) + d };
        crate::ui::round_rect(dc, &r, d as f32 / 2.0, Some(color), Some((crate::theme::app_bg(), app().scale * 1.5)));
    }
}

// ---- The out-of-date bar (preview 3): under the toolbar, dismissible, once per launch ----
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit { Fix, Close }
static mut BAR: Hwnd = null_mut();
static mut HOT: Option<Hit> = None;
unsafe fn wanted() -> bool {
    unsafe {
        let a = app();
        state() == State::Stale && !DISMISSED && crate::IsIconic(a.main) == 0 && !crate::fullscreen::active() && a.tabs.get(a.active).is_some_and(|t| !t.internal) // Raijin's own pages: the About card carries the warning
    }
}
pub unsafe fn relayout() {
    unsafe {
        match (wanted(), BAR.is_null()) {
            (false, false) => { crate::DestroyWindow(BAR); BAR = null_mut(); HOT = None; }
            (true, true) => { if !create() { BAR = null_mut(); } }
            (true, false) => { place(); crate::InvalidateRect(BAR, null(), 0); }
            (false, true) => {}
        }
    }
}
unsafe fn create() -> bool {
    unsafe {
        let cls = wide("RaijinEngineBar"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        BAR = crate::CreateWindowExW(0x80 | 0x0800_0000, cls.as_ptr(), wide("Web engine out of date").as_ptr(), 0x8000_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        if BAR.is_null() { return false; }
        place();
        crate::popups::round_corners(BAR);
        crate::ShowWindow(BAR, 4); // SW_SHOWNOACTIVATE: the page keeps keyboard focus
        true
    }
}
unsafe fn place() {
    unsafe {
        let page = crate::page_rect(); let m = px(12.0);
        let mut at = crate::win32::Point { x: page.left + m, y: page.top + px(8.0) };
        crate::ClientToScreen(app().main, &mut at);
        crate::SetWindowPos(BAR, null_mut(), at.x, at.y, (page.right - page.left - 2 * m).max(px(300.0)), px(H), 0x0010 | 0x0004);
    }
}
fn buttons(w: i32) -> [(Hit, Rect); 2] {
    let mid = px(H) / 2; let close = px(14.0);
    let x = Rect { left: w - px(12.0) - close * 2, top: mid - close, right: w - px(12.0), bottom: mid + close };
    let fix = Rect { left: x.left - px(10.0) - px(92.0), top: mid - px(14.0), right: x.left - px(10.0), bottom: mid + px(14.0) };
    [(Hit::Fix, fix), (Hit::Close, x)]
}
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}
unsafe fn paint(dc: Obj, c: &Rect) {
    unsafe {
        let s = app().scale; let (panel, text, muted, amber) = (crate::theme::panel(), crate::theme::text(), crate::theme::muted(), amber());
        let br = crate::CreateSolidBrush(crate::theme::app_bg()); crate::FillRect(dc, c, br); crate::DeleteObject(br);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: 0, top: 0, right: c.right, bottom: c.bottom }, 10.0 * s, Some(blend(panel, amber, 0.16)), Some((blend(panel, amber, 0.6), s)));
        crate::SetBkMode(dc, 1);
        let old = crate::SelectObject(dc, crate::ui::cached_font(px(13.0), 400, "Segoe Fluent Icons"));
        crate::SetTextColor(dc, amber); let mut r = Rect { left: px(14.0), top: 0, right: px(36.0), bottom: c.bottom }; crate::DrawTextW(dc, wide("\u{E7BA}").as_ptr(), -1, &mut r, 0x1 | 0x4 | 0x20);
        let [(_, fix), (_, close)] = buttons(c.right);
        crate::SelectObject(dc, crate::ui::cached_font(px(13.0), 600, "Segoe UI"));
        let lead = wide("Raijin's web engine is out of date and missing security fixes.");
        let mut size = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::DrawTextW(dc, lead.as_ptr(), -1, &mut size, 0x400 | 0x20 | 0x800);
        crate::SetTextColor(dc, text); let mut r = Rect { left: px(44.0), top: 0, right: fix.left - px(12.0), bottom: c.bottom }; crate::DrawTextW(dc, lead.as_ptr(), -1, &mut r, 0x4 | 0x20 | 0x800 | 0x8000);
        crate::SelectObject(dc, crate::ui::cached_font(px(12.5), 400, "Segoe UI"));
        let left = px(44.0) + size.right + px(18.0);
        if left < fix.left - px(80.0) { crate::SetTextColor(dc, muted); let mut r = Rect { left, top: 0, right: fix.left - px(12.0), bottom: c.bottom }; crate::DrawTextW(dc, wide("Edge Update may be turned off on this PC.").as_ptr(), -1, &mut r, 0x4 | 0x20 | 0x800 | 0x8000); }
        let hot = HOT;
        let fill = if hot == Some(Hit::Fix) { blend(amber, crate::rgb(0xFFFFFF), 0.18) } else { amber };
        crate::ui::round_rect(dc, &crate::ui::Rect { left: fix.left, top: fix.top, right: fix.right, bottom: fix.bottom }, (fix.bottom - fix.top) as f32 / 2.0, Some(fill), None);
        crate::SelectObject(dc, crate::ui::cached_font(px(12.5), 600, "Segoe UI"));
        crate::SetTextColor(dc, crate::rgb(if crate::theme::dark() { 0x2A1E05 } else { 0xFFFFFF })); let mut r = fix; crate::DrawTextW(dc, wide("How to fix").as_ptr(), -1, &mut r, 0x1 | 0x4 | 0x20 | 0x800);
        if hot == Some(Hit::Close) { crate::ui::round_rect(dc, &crate::ui::Rect { left: close.left, top: close.top, right: close.right, bottom: close.bottom }, (close.bottom - close.top) as f32 / 2.0, Some(blend(panel, amber, 0.3)), None); }
        crate::SelectObject(dc, crate::ui::cached_font(px(10.0), 400, "Segoe Fluent Icons"));
        crate::SetTextColor(dc, muted); let mut r = close; crate::DrawTextW(dc, wide("\u{E711}").as_ptr(), -1, &mut r, 0x1 | 0x4 | 0x20);
        crate::SelectObject(dc, old);
    }
}
unsafe fn hit(x: i32, y: i32) -> Option<Hit> {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(BAR, &mut c);
        buttons(c.right).into_iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(h, _)| h)
    }
}
unsafe fn act(h: Hit) {
    unsafe {
        DISMISSED = true; relayout();
        if h == Hit::Fix { crate::settings::show(); crate::internal_pages::set_page(ABOUT_PAGE); }
    }
}
const ABOUT_PAGE: usize = 6;
#[repr(C)] struct TrackMouse { size: u32, flags: u32, window: Hwnd, hover: u32 }
#[link(name = "user32")] unsafe extern "system" { fn TrackMouseEvent(t: *mut TrackMouse) -> i32; }
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let mut ps: crate::Paint = std::mem::zeroed(); let dc = crate::BeginPaint(h, &mut ps);
                let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c);
                let mem = crate::CreateCompatibleDC(dc); let bmp = crate::CreateCompatibleBitmap(dc, c.right.max(1), c.bottom.max(1)); let old = crate::SelectObject(mem, bmp);
                paint(mem, &c); crate::BitBlt(dc, 0, 0, c.right, c.bottom, mem, 0, 0, 0x00CC0020);
                crate::SelectObject(mem, old); crate::DeleteObject(bmp); crate::DeleteDC(mem); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0021 => 3, // WM_MOUSEACTIVATE: MA_NOACTIVATE
            0x0200 => { let hh = hit((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                if HOT != hh { HOT = hh; crate::InvalidateRect(h, null(), 0); }
                let mut t = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32, flags: 2, window: h, hover: 0 }; TrackMouseEvent(&mut t); 0 }
            0x02A3 => { if (*(&raw const HOT)).is_some() { HOT = None; crate::InvalidateRect(h, null(), 0); } 0 }
            0x0201 => { if let Some(hh) = hit((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32) { act(hh); } 0 }
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}

// ---- Relaunch helper: `--relaunch-after <pid> <engine pid> <args…>` waits for the closing Raijin and its engine, then starts Raijin ----
pub fn relaunch_args(engine_pid: u32, args: Vec<String>) -> Vec<String> {
    let mut v = vec!["--relaunch-after".to_string(), std::process::id().to_string(), engine_pid.to_string()]; v.extend(args); v
}
pub fn relaunch_main(args: &[String]) -> i32 {
    let (Some(pid), Some(engine)) = (args.first().and_then(|p| p.parse::<u32>().ok()), args.get(1).and_then(|p| p.parse::<u32>().ok())) else { return 2 };
    crate::appupdate::wait_for(pid, 60_000);
    if engine != 0 { crate::appupdate::wait_for(engine, 30_000); }
    let Ok(exe) = std::env::current_exe() else { return 1 };
    if std::process::Command::new(exe).args(&args[2..]).spawn().is_ok() { 0 } else { 1 }
}

// ---- Owned test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        match arg {
            "ready" => available(),
            "dismiss" => act(Hit::Close),
            "fix-bar" => act(Hit::Fix),
            "restart" => restart(),
            _ => if let Some(v) = arg.strip_prefix("version:") { *(&raw mut VERSION) = v.into(); STALE = is_stale(v, today()); DISMISSED = false; changed(); },
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        let shown = !BAR.is_null() && crate::IsWindowVisible(BAR) != 0;
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; if shown { crate::GetWindowRect(BAR, &mut r); }
        format!("state={:?};version={};watching={};bar={};rect={},{},{},{};expected={}\n", state(), version(), (*(&raw const TOKEN)).is_some(), shown, r.left, r.top, r.right, r.bottom, expected_major(today()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staleness() {
        let anchor = ANCHOR.1;
        assert_eq!(expected_major(anchor), 158);
        assert_eq!(expected_major(anchor - 400), 158); // a clock set back never raises a warning
        assert_eq!(expected_major(anchor + 90), 161);
        assert!(!is_stale("158.0.4370.61", anchor));
        assert!(!is_stale("155.0.1.2", anchor)); // three behind: Extended Stable and slow rollouts
        assert!(is_stale("154.0.1.2", anchor));
        assert!(is_stale("139.0.3405.86", anchor));
        assert!(!is_stale("158.0.4370.61", anchor + 89));
        assert!(is_stale("158.0.4370.61", anchor + 120));
        assert!(!is_stale("", anchor)); assert!(!is_stale("beta", anchor)); assert!(!is_stale("0.0.0.0", anchor));
    }
    #[test]
    fn profile_keys() {
        let a = profile_key(r"C:\Users\x\AppData\Local\Raijin Native");
        assert_eq!(a, profile_key(r"c:/users/X/AppData/Local/Raijin Native/"));
        assert_ne!(a, profile_key(r"C:\Users\x\AppData\Local\Raijin Native\Profiles\Work"));
        assert_ne!(a, 0);
    }
    #[test]
    fn relaunch_arguments() {
        let v = relaunch_args(42, vec!["--data-dir".into(), "x".into()]);
        assert_eq!(v[0], "--relaunch-after"); assert_eq!(v[2], "42"); assert_eq!(&v[3..], ["--data-dir", "x"]);
        assert_eq!(relaunch_main(&["nope".into()]), 2);
    }
}
