// First-run welcome, the same seven pages as the WPF shell (MainWindow.Welcome.cs, docs/WELCOME-DESIGN-NOTES.md; ADR 0060): features,
// theme, tab layout, website dark mode, search engine, import and done, on a 900x660 rounded window with the brand glows, the
// progress dots and "n of 7", Back / Next / Start browsing. It appears on its own before the browser window (the ad-block
// engine is already compiling on its worker). Pages are painted natively in the theme's colours; every choice is a real
// owner-drawn button, so keyboard (Tab, Enter, Esc) and screen readers behave as for any control. Picking a theme recolours the
// welcome at once. Closing it any way records the current choices, so it is shown once. Only choices the native shell honours
// are offered; the import runs once the browser window is open.
use crate::win32::{DispatchMessageW, GetMessageW, IsDialogMessageW, Msg, Point, TranslateMessage, cursor_pos, screen_to_client};
use crate::{preferences::{SEARCH_ENGINES, Values}, theme, ui, webview::{wide, Obj}};
use std::ptr::{null, null_mut};

#[repr(C)] #[derive(Clone, Copy, Default)] struct Rc { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)] struct WndClass { size: u32, style: u32, proc_: unsafe extern "system" fn(Obj, u32, usize, isize) -> isize, cls_extra: i32, wnd_extra: i32, instance: Obj, icon: Obj, cursor: Obj, background: Obj, menu: *const u16, class: *const u16, icon_small: Obj }
#[repr(C)] struct DrawItem { ctl_type: u32, ctl_id: u32, item_id: u32, action: u32, state: u32, hwnd: Obj, dc: Obj, rc: Rc, data: usize }
#[repr(C)] struct PaintStruct { dc: Obj, erase: i32, rc: Rc, restore: i32, inc: i32, reserved: [u8; 32] }
#[repr(C)] struct Size { cx: i32, cy: i32 }


#[link(name = "user32")] unsafe extern "system" {
    fn RegisterClassExW(c: *const WndClass) -> u16; fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Obj, menu: Obj, inst: Obj, param: *mut std::ffi::c_void) -> Obj;
    fn DefWindowProcW(h: Obj, m: u32, w: usize, l: isize) -> isize; fn DestroyWindow(h: Obj) -> i32; fn ShowWindow(h: Obj, c: i32) -> i32; fn IsWindowVisible(h: Obj) -> i32; fn UpdateWindow(h: Obj) -> i32; fn MoveWindow(h: Obj, x: i32, y: i32, w: i32, hh: i32, repaint: i32) -> i32;
    fn SetTimer(h: Obj, id: usize, ms: u32, f: Obj) -> usize; fn KillTimer(h: Obj, id: usize) -> i32; fn ChildWindowFromPoint(h: Obj, p: Point) -> Obj;
    fn GetDlgCtrlID(h: Obj) -> i32; fn GetDpiForSystem() -> u32; fn PostThreadMessageW(t: u32, m: u32, w: usize, l: isize) -> i32; fn SystemParametersInfoW(a: u32, b: u32, c: *mut std::ffi::c_void, d: u32) -> i32;
    fn BeginPaint(h: Obj, p: *mut PaintStruct) -> Obj; fn EndPaint(h: Obj, p: *const PaintStruct) -> i32; fn InvalidateRect(h: Obj, r: *const Rc, erase: i32) -> i32; fn GetDC(h: Obj) -> Obj; fn ReleaseDC(h: Obj, dc: Obj) -> i32;
    fn SetFocus(h: Obj) -> Obj; fn GetFocus() -> Obj; fn SetForegroundWindow(h: Obj) -> i32; fn SetWindowTextW(h: Obj, t: *const u16) -> i32; fn SendMessageW(h: Obj, m: u32, w: usize, l: isize) -> isize; fn ReleaseCapture() -> i32;
    fn SetWindowRgn(h: Obj, r: Obj, redraw: i32) -> i32; fn LoadCursorW(inst: Obj, name: usize) -> Obj; fn DrawTextW(dc: Obj, t: *const u16, n: i32, r: *mut Rc, f: u32) -> i32; fn FillRect(dc: Obj, r: *const Rc, b: Obj) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" {
    fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, i: u32, u: u32, s: u32, cs: u32, op: u32, cp: u32, q: u32, pf: u32, face: *const u16) -> Obj; fn DeleteObject(o: Obj) -> i32; fn SelectObject(dc: Obj, o: Obj) -> Obj;
    fn SetBkMode(dc: Obj, m: i32) -> i32; fn SetTextColor(dc: Obj, c: u32) -> u32; fn CreateCompatibleDC(dc: Obj) -> Obj; fn CreateCompatibleBitmap(dc: Obj, w: i32, h: i32) -> Obj; fn DeleteDC(dc: Obj) -> i32;
    fn BitBlt(d: Obj, x: i32, y: i32, w: i32, h: i32, s: Obj, sx: i32, sy: i32, rop: u32) -> i32; fn CreateSolidBrush(c: u32) -> Obj; fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Obj;
    fn GetTextExtentPoint32W(dc: Obj, t: *const u16, n: i32, s: *mut Size) -> i32; fn SelectClipRgn(dc: Obj, r: Obj) -> i32;
}
#[link(name = "kernel32")] unsafe extern "system" { fn GetModuleHandleW(n: *const u16) -> Obj; fn GetCurrentThreadId() -> u32; }

const MARK: &[u8] = include_bytes!("../assets/raijin-mark.png");

const STEPS: usize = 7;
const IMPORT_STEP: usize = 5;
const DESCRIPTIONS: [&str; 5] = ["The most widely used search engine.", "Private search with no search history or profiling.", "Independent index; no tracking or profiling.", "Google results, privately, without tracking.", "Web search with image and video results."];
const BROWSERS: [&str; 4] = ["Chrome", "Edge", "Brave", "Vivaldi"];

// Control ids (1 and 2 stay free: IDOK / IDCANCEL from the dialog keys): 12 Start browsing, 13 close, 10 Back, 11 Next / Customize setup, 100.. theme, 110.. tabs, 120.. websites, 130.. search, 140.. import, 150 expander.
const ID_FINISH: usize = 12; const ID_CLOSE: usize = 13; const ID_DEFAULT: usize = 14; const ID_BACK: usize = 10; const ID_NEXT: usize = 11;
const ID_THEME: usize = 100; const ID_TABS: usize = 110; const ID_SITES: usize = 120; const ID_SEARCH: usize = 130; const ID_IMPORT: usize = 140; const ID_MORE: usize = 150;


struct State { window: Obj, scale: f32, step: usize, value: Values, found: Vec<String>, import: Option<String>, hot: usize, more: bool, done: bool, w: i32, h: i32, fonts: Vec<(i32, i32, bool, Obj)>, ctl: Vec<Control>, bg: (Obj, usize, usize, i32, i32), lead: Vec<String>, extra: i32, card_w: [i32; 2], hint: Option<String> }
#[derive(Clone)] struct Control { id: usize, rc: Rc, label: String, hwnd: Obj }
static mut ST: Option<State> = None;
fn st() -> &'static mut State { unsafe { (*(&raw mut ST)).as_mut().expect("welcome state") } }

// Shows the welcome and returns the person's choices, plus the browser to import from (if any).
pub unsafe fn show(value: Values, found: Vec<String>) -> (Values, Option<String>) {
    unsafe {
        let mut value = value; value.vertical_tabs = true; // WPF starts with vertical tabs (TabPosition.Side); the person's pick is what is saved
        *(&raw mut ST) = Some(State { window: null_mut(), scale: 1.0, step: 0, value: value.clone(), found, import: None, hot: 0, more: false, done: false, w: 900, h: 660, fonts: Vec::new(), ctl: Vec::new(), bg: (null_mut(), usize::MAX, usize::MAX, 0, 0), lead: Vec::new(), extra: 0, card_w: [0, 0], hint: None });
        let inst = GetModuleHandleW(null());
        let class = wide("RaijinWelcome");
        let wc = WndClass { size: std::mem::size_of::<WndClass>() as u32, style: 0, proc_: proc_, cls_extra: 0, wnd_extra: 0, instance: inst, icon: null_mut(), cursor: LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), class: class.as_ptr(), icon_small: null_mut() };
        RegisterClassExW(&wc);
        // 900x660 DIPs (at least 640x520), centred on the primary work area; WS_POPUP|WS_CLIPCHILDREN, with the taskbar button of a normal window.
        let mut work = Rc::default(); SystemParametersInfoW(0x30, 0, &mut work as *mut Rc as *mut std::ffi::c_void, 0);
        if cfg!(feature = "fault-injection") && let Some(h) = std::env::var("RAIJIN_TEST_WORK_HEIGHT").ok().and_then(|v| v.parse::<i32>().ok()) { work.bottom = work.top + h.clamp(300, 4000); } // a test of small displays
        let dpi = GetDpiForSystem().max(96);
        let scale = dpi as f32 / 96.0;
        // The pages need 600 DIPs of height. A lower work area (a small laptop display at a high scale) shows the same pages a little smaller, so no card runs under the footer buttons.
        let scale = scale * ((work.bottom - work.top) as f32 / scale / 600.0).clamp(0.6, 1.0);
        let (aw, ah) = (((work.right - work.left) as f32 / scale) as i32, ((work.bottom - work.top) as f32 / scale) as i32);
        let (w, h) = (900.min(aw).max(640.min(aw)), 660.min(ah).max(520.min(ah)));
        let s = st(); s.scale = scale; s.w = (w as f32 * scale).round() as i32; s.h = (h as f32 * scale).round() as i32;
        let (x, y) = (work.left + ((work.right - work.left) - s.w) / 2, work.top + ((work.bottom - work.top) - s.h) / 2);
        let window = CreateWindowExW(0x0005_0000, class.as_ptr(), wide("Welcome to Raijin").as_ptr(), 0x8200_0000, x, y, s.w, s.h, null_mut(), null_mut(), inst, null_mut()); // WS_EX_APPWINDOW|CONTROLPARENT; WS_POPUP|WS_CLIPCHILDREN
        s.window = window;
        if !crate::ui::round_window(window) { SetWindowRgn(window, CreateRoundRectRgn(0, 0, s.w + 1, s.h + 1, d(12.0) * 2, d(12.0) * 2), 1); } // Windows 11: smooth compositor corners; Windows 10: region
        create_controls(window, inst);
        layout(); begin_step(0, 0);
        ShowWindow(window, 5); UpdateWindow(window); SetForegroundWindow(window);
        SetTimer(window, 1, 60, null_mut());
        let mut msg: Msg = std::mem::zeroed();
        while !st().done && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 { if IsDialogMessageW(window, &mut msg) == 0 { TranslateMessage(&msg); DispatchMessageW(&msg); } }
        let s = (*(&raw mut ST)).take().unwrap();
        for f in s.fonts { DeleteObject(f.3); } if !s.bg.0.is_null() { DeleteObject(s.bg.0); }
        let import = s.import.filter(|b| s.found.contains(b));
        (s.value, import)
    }
}
// The drawing scale: the Welcome window's, or the caller's while another page (Settings) borrows the theme preview.
static mut DRAW_SCALE: f32 = 0.0;
fn scale() -> f32 { unsafe { if DRAW_SCALE > 0.0 { DRAW_SCALE } else { st().scale } } }
fn d(v: f32) -> i32 { (v * scale()).round() as i32 }
fn df(v: f32) -> f32 { v * scale() }
/// The Welcome theme miniature (tab rail, toolbar, page) for `theme`, drawn into `r` at `scale`. Used by the Settings theme cards.
pub unsafe fn draw_theme_preview(dc: Obj, r: &crate::Rect, theme: usize, scale: f32) {
    unsafe { draw_preview_colors(dc, r, theme::preview(theme), scale); }
}
/// The same miniature from given colours (an added store theme's card).
pub unsafe fn draw_preview_colors(dc: Obj, r: &crate::Rect, colors: [u32; 4], scale: f32) {
    unsafe { DRAW_SCALE = scale.max(0.5); theme_preview(dc, &Rc { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, colors); DRAW_SCALE = 0.0; }
}

// --- Fonts ---------------------------------------------------------------------------------------------------------------------
// (size in DIPs x10, weight, icon font) -> font
unsafe fn font(size: f32, weight: i32, icon: bool) -> Obj {
    unsafe {
        let s = st(); let key = (size * 10.0) as i32;
        if let Some(f) = s.fonts.iter().find(|f| f.0 == key && f.1 == weight && f.2 == icon) { return f.3; }
        let face = if icon { "Segoe Fluent Icons" } else if weight >= 600 { "Segoe UI Variable Text Semibold" } else { "Segoe UI Variable Text" }; // WPF picks the Semibold face; GDI would pick Bold for weight 600
        let f = CreateFontW(-((size * s.scale).round() as i32), 0, 0, 0, if weight >= 600 && !icon { 400 } else { weight }, 0, 0, 0, 1, 0, 0, if icon { 4 } else { 5 }, 0, wide(face).as_ptr());
        s.fonts.push((key, weight, icon, f)); f
    }
}
unsafe fn text_size(dc: Obj, f: Obj, t: &str) -> i32 { unsafe { let old = SelectObject(dc, f); let w = wide(t); let mut z = Size { cx: 0, cy: 0 }; GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32 - 1, &mut z); SelectObject(dc, old); z.cx } }
// Greedy word wrap to a pixel width.
unsafe fn wrap(dc: Obj, f: Obj, t: &str, width: i32) -> Vec<String> {
    unsafe {
        let mut lines: Vec<String> = Vec::new(); let mut cur = String::new();
        for word in t.split(' ') {
            let trial = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if !cur.is_empty() && text_size(dc, f, &trial) > width { lines.push(std::mem::take(&mut cur)); cur = word.to_string(); } else { cur = trial; }
        }
        if !cur.is_empty() { lines.push(cur); } lines
    }
}
// Draws text in `rc` with DT flags (1 centre, 4 vcentre, 0x20 single line, 0x8000 no clip etc.).
unsafe fn put(dc: Obj, f: Obj, color: u32, rc: &Rc, flags: u32, t: &str) { unsafe { let old = SelectObject(dc, f); SetBkMode(dc, 1); SetTextColor(dc, color); let mut r = *rc; DrawTextW(dc, wide(t).as_ptr(), -1, &mut r, flags); SelectObject(dc, old); } }
const C: u32 = 0x1; const VC: u32 = 0x4; const SL: u32 = 0x20; const NOCLIP: u32 = 0x100;
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rc { Rc { left: x, top: y, right: x + w, bottom: y + h } }
fn ur(r: &Rc) -> ui::Rect { ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom } }
fn blend(base: u32, over: u32, alpha: f32) -> u32 { // COLORREF (BGR) blend of `over` on `base`
    let ch = |c: u32, sh: u32| ((c >> sh) & 0xFF) as f32; let m = |sh: u32| (ch(base, sh) * (1.0 - alpha) + ch(over, sh) * alpha).round() as u32;
    m(0) | m(8) << 8 | m(16) << 16
}
fn rgb(hex: u32) -> u32 { ((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF) }
fn argb_over(base: u32, hex_argb: u32) -> u32 { let a = (hex_argb >> 24) as f32 / 255.0; blend(base, rgb(hex_argb & 0xFFFFFF), a) }

// --- Controls -------------------------------------------------------------------------------------------------------------------
unsafe fn create_controls(window: Obj, inst: Obj) {
    unsafe {
        let s = st();
        let mut ids = vec![ID_FINISH, ID_CLOSE, ID_BACK, ID_NEXT, ID_MORE, ID_DEFAULT]; ids.extend(ID_THEME..ID_THEME + theme::NAMES.len()); ids.extend(ID_TABS..ID_TABS + 2); ids.extend(ID_SITES..ID_SITES + 2); ids.extend(ID_SEARCH..ID_SEARCH + 5); ids.extend(ID_IMPORT..ID_IMPORT + BROWSERS.len());
        for id in ids {
            // BS_OWNERDRAW with WS_TABSTOP: real buttons (keyboard, Enter, screen readers), painted here.
            let h = CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("").as_ptr(), 0x4001_000B, 0, 0, 10, 10, window, id as Obj, inst, null_mut()); // WS_CHILD|WS_TABSTOP|BS_OWNERDRAW, shown per page
            s.ctl.push(Control { id, rc: Rc::default(), label: String::new(), hwnd: h });
        }
    }
}
fn ctl(id: usize) -> &'static mut Control { st().ctl.iter_mut().find(|c| c.id == id).expect("control") }
unsafe fn place(id: usize, rc: Rc, label: &str) {
    unsafe {
        let c = ctl(id); c.rc = rc; c.label = label.to_string();
        MoveWindow(c.hwnd, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, 0);
        SetWindowTextW(c.hwnd, wide(label).as_ptr()); ShowWindow(c.hwnd, 5);
    }
}
// Builds the current page: shows exactly its controls and positions them (all measurements are the WPF page's, in DIPs).
unsafe fn layout() {
    unsafe {
        let s = st(); let w = s.w; let cx = w / 2;
        (*(&raw mut LIFTS)).clear();
        for c in s.ctl.iter() { ShowWindow(c.hwnd, 0); }
        // Close (40x34, 10 from top and right) and the footer buttons (38 high, 96 wide at least, 8 apart, 32 from the right, 20 from the bottom).
        place(ID_CLOSE, rect(w - d(50.0), d(10.0), d(40.0), d(34.0)), "Close welcome");
        let by = s.h - d(20.0) - d(38.0); let bw = d(96.0);
        let mut right = w - d(32.0);
        let step = s.step;
        if step == 0 {
            let choice = d(140.0);
            let actions_top = s.h / 2 + d(60.0);
            place(ID_NEXT, rect(cx - choice - d(4.0), actions_top, choice, d(38.0)), "Customize setup");
            place(ID_FINISH, rect(cx + d(4.0), actions_top, choice, d(38.0)), "Start browsing");
        } else if step == STEPS - 1 {
            let fw = d(116.0);
            place(ID_FINISH, rect(right - fw, by, fw, d(38.0)), "Start browsing");
            right -= fw + d(8.0);
        } else {
            place(ID_NEXT, rect(right - bw, by, bw, d(38.0)), "Next");
            right -= bw + d(8.0);
        }
        if step > 0 { place(ID_BACK, rect(right - bw, by, bw, d(38.0)), "Back"); }
        // Lead text wraps at 620 px (WPF MaxWidth); each extra line pushes the cards down by 20 px. Cards of the two-way pages are as wide as their widest caption line (at least 270) plus 28.
        let probe = GetDC(s.window); s.lead.clear(); s.extra = 0;
        if (1..=4).contains(&step) { let lines = wrap(probe, font(15.0, 400, false), page_info(step).2, d(620.0)); s.extra = (lines.len() as i32 - 1) * 20; s.lead = lines; }
        if step == 2 || step == 3 { let caps = if step == 2 { TAB_CAPTIONS } else { SITE_CAPTIONS }; for i in 0..2 { let widest = wrap(probe, font(12.0, 400, false), caps[i], d(280.0)).iter().map(|l| text_size(probe, font(12.0, 400, false), l)).max().unwrap_or(0); s.card_w[i] = widest.max(d(270.0)) + d(28.0); } }
        ReleaseDC(s.window, probe);
        let selected = |on: bool, name: &str| if on { format!("{name}, selected") } else { name.to_string() };
        match step {
            1 => { // Three cards above two centred cards; all five choices fit above the footer without scrolling.
                // Two rows (ten themes: five above five), narrower cards, so every choice stays above the footer.
                let per=(theme::NAMES.len()+1)/2; let (cw, chh, gap) = (d(154.0), d(166.0), d(12.0));
                for (i,name) in theme::NAMES.iter().enumerate(){let row=i/per;let count=(theme::NAMES.len()-row*per).min(per) as i32;let left=cx-(count*cw+(count-1)*gap)/2;
                    place(ID_THEME+i,rect(left+(i%per) as i32*(cw+gap),d(190.0+s.extra as f32/s.scale)+row as i32*(chh+gap),cw,chh),&selected(s.value.theme==i,&format!("{name} theme")));}
            }
            2 => { let (chh, gap) = (d(256.0), d(20.0)); let left = cx - (s.card_w[0] + s.card_w[1] + gap) / 2; let top = d(200.0 + s.extra as f32 / s.scale);
                place(ID_TABS, rect(left, top, s.card_w[0], chh), &selected(s.value.vertical_tabs, "Vertical tabs")); place(ID_TABS + 1, rect(left + s.card_w[0] + gap, top, s.card_w[1], chh), &selected(!s.value.vertical_tabs, "Horizontal tabs")); }
            3 => { let (chh, gap) = (d(256.0), d(20.0)); let left = cx - (s.card_w[0] + s.card_w[1] + gap) / 2; let top = d(200.0 + s.extra as f32 / s.scale); let dark = s.value.darkening();
                place(ID_SITES, rect(left, top, s.card_w[0], chh), &selected(dark, "Dark websites")); place(ID_SITES + 1, rect(left + s.card_w[0] + gap, top, s.card_w[1], chh), &selected(!dark, "Original colors")); }
            4 => { let (rw, rh) = (d(552.0), d(61.0)); for i in 0..5 { place(ID_SEARCH + i, rect(cx - rw / 2, d(190.0 + s.extra as f32 / s.scale) + (i as f32 * 68.75 * s.scale).round() as i32, rw, rh), &selected(s.value.search_engine == i, SEARCH_ENGINES[i])); } }
            IMPORT_STEP => {
                // Only the browsers found on this PC get a button, left to right (one browser found: one button).
                let mut slot = 0; for (i, b) in BROWSERS.iter().enumerate() { if !s.found.iter().any(|f| f == b) { continue; } place(ID_IMPORT + i, rect(d(65.0) + slot * d(190.0), d(150.0), d(178.0), d(37.0)), &selected(s.import.as_deref() == Some(*b), &format!("Import from {b}"))); slot += 1; }
            }
            6 => { // The default-browser offer (only when the installer registered Raijin, like WPF): 214 x 38 under the heading.
                if crate::defaultbrowser::registered() && !crate::defaultbrowser::is_default() { place(ID_DEFAULT, rect(cx - d(107.0), d(226.0), d(214.0), d(38.0)), "Make Raijin my default browser"); }
            }
            _ => {}
        }
        InvalidateRect(s.window, null(), 0);
        // Keyboard and screen-reader users land on the page's first control.
        let first = match step { 0 | 6 => ID_FINISH, 1 => ID_THEME + s.value.theme.min(theme::NAMES.len()-1), 2 => ID_TABS + if s.value.vertical_tabs { 0 } else { 1 }, 3 => ID_SITES + if s.value.darkening() { 0 } else { 1 }, 4 => ID_SEARCH + s.value.search_engine.min(4), _ => ID_NEXT };
        SetFocus(ctl(first).hwnd);
    }
}

// Heading glyph, heading and lead of the choice pages.
fn page_info(step: usize) -> (char, &'static str, &'static str) {
    match step {
        1 => ('\u{E790}', "Make Raijin yours", "Pick a look. It applies right away, and you can change it any time in Settings."),
        2 => ('\u{E8A9}', "How do you like your tabs?", "Pick a layout. You can switch any time from the toolbar or Settings."),
        3 => ('\u{E708}', "Dark mode for websites?", "Raijin can darken bright websites so they match your dark browser. Change it any time with the moon button."),
        4 => ('\u{E721}', "Choose your search engine", "Used when you search from the address bar. You can change it any time in Settings."),
        _ => ('\u{EA18}', "", ""),
    }
}
const TAB_CAPTIONS: [&str; 2] = ["Tabs line up in a sidebar with full titles, pins and Kumos. Great with many tabs or a wide screen.", "Classic tabs across the top, like Chrome and Edge. More room for the page."];
const SITE_CAPTIONS: [&str; 2] = ["Bright pages turn dark, easy on the eyes at night. Sites with their own dark theme use it.", "Websites look exactly as their designers made them."];

// The window background with the brand glows, blended exactly (a CSS radial-gradient from the glow colour at its alpha to
// transparent) into a bitmap that is kept per theme and page.
unsafe fn background(dc: Obj) -> Obj {
    unsafe {
        let s = st();
        if !s.bg.0.is_null() && s.bg.1 == theme::current() && s.bg.2 == s.step && s.bg.3 == s.w && s.bg.4 == s.h { return s.bg.0; }
        if !s.bg.0.is_null() { DeleteObject(s.bg.0); }
        let (bmp, bits) = theme::frame_bitmap(dc, s.w, s.h);
        if !bits.is_null() {
            let px = std::slice::from_raw_parts_mut(bits, (s.w * s.h) as usize);
            let base = theme::app_bg(); let (br, bgc, bb) = ((base & 0xFF) as f32, ((base >> 8) & 0xFF) as f32, ((base >> 16) & 0xFF) as f32);
            let mut glows = vec![(df(40.0), 0.0, df(320.0), 0.16), (s.w as f32 - df(40.0), s.h as f32, df(280.0), 0.08)];
            if s.step == 0 { glows.push((s.w as f32 / 2.0, (s.h / 2 - d(108.0)) as f32, df(70.0), 0.45 * 0.6)); } else if s.step == STEPS - 1 { glows.push((s.w as f32 / 2.0, df(104.0), df(75.0), 0.30)); }
            let teal = (0x22u32 as f32, 0xB8u32 as f32, 0xF0u32 as f32); // The app icon's blue-cyan glow (was a green teal before the 2026-12-01 icon)
            for y in 0..s.h { for x in 0..s.w {
                let (mut r, mut g, mut b) = (br, bgc, bb);
                for (cx, cy, rad, peak) in &glows {
                    let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy); let dist = (dx * dx + dy * dy).sqrt();
                    if dist < *rad { let a = peak * (1.0 - dist / rad); r += (teal.0 - r) * a; g += (teal.1 - g) * a; b += (teal.2 - b) * a; }
                }
                px[(y * s.w + x) as usize] = ((r.round() as u32) << 16) | ((g.round() as u32) << 8) | b.round() as u32;
            } }
        }
        s.bg = (bmp, theme::current(), s.step, s.w, s.h); bmp
    }
}

// --- Painting -------------------------------------------------------------------------------------------------------------------
unsafe fn paint_window(dc: Obj) {
    unsafe {
        let s = st(); let (w, h) = (s.w, s.h);
        // Brand glows (640 px at 16% top-left, 560 px at 8% bottom-right, the page halos), exact, behind everything.
        let bgbmp = background(dc); let mem = CreateCompatibleDC(dc); let old = SelectObject(mem, bgbmp); BitBlt(dc, 0, 0, w, h, mem, 0, 0, 0x00CC_0020); SelectObject(mem, old); DeleteDC(mem);
        let cx = w / 2;
        let head = font(32.0, 600, false); let lead = font(15.0, 400, false); let small = font(12.0, 400, false);
        let text = theme::text(); let muted = theme::muted();
        let line = theme::line();
        match s.step {
            0 => {
                let k = if crate::motion::enabled() { crate::motion::lerp(0.7, 1.0, crate::motion::back_out(crate::motion::progress(STEP_T0, crate::motion::now(), 620), 0.35)) } else { 1.0 };
                let middle = s.h / 2;
                ui::png(dc, MARK, cx as f32 - df(42.0) * k, (middle - d(108.0)) as f32 - df(42.0) * k, df(84.0) * k, df(84.0) * k);
                put(dc, head, text, &rect(0, middle - d(55.0), w, d(46.0)), C | VC | SL, "Welcome to Raijin");
                put(dc, lead, muted, &rect(0, middle - d(4.0), w, d(22.0)), C | VC | SL, "Start browsing now, or choose your theme, tabs and search engine.");
                put(dc, lead, muted, &rect(0, middle + d(18.0), w, d(22.0)), C | VC | SL, "You can import bookmarks later in Settings.");
            }
            1 | 2 | 3 | 4 | 5 => {
                let (glyph, title, _) = page_info(s.step);
                if s.step == IMPORT_STEP {
                    let badge = rect(d(65.0), d(54.0), d(46.0), d(46.0)); ui::round_rect(dc, &ur(&badge), df(12.8), Some(blend(theme::app_bg(), theme::accent(), 0.28)), None);
                    put(dc, font(46.0 * 0.47, 400, true), theme::accent(), &badge, C | VC | SL, "\u{E945}");
                    put(dc, font(32.0, 600, false), text, &rect(d(126.0), d(50.0), w - d(166.0), d(44.0)), VC | SL, "Bring your bookmarks and history");
                    put(dc, font(13.5, 400, false), muted, &rect(d(126.0), d(91.0), w - d(166.0), d(22.0)), VC | SL, "One click copies them from Chrome, Edge, Brave or Vivaldi, even while it is open. Everything stays on this PC.");
                    let found: Vec<&str> = BROWSERS.iter().copied().filter(|b| s.found.iter().any(|f| f == b)).collect();
                    // The buttons name the browsers found; a line appears only when there is none.
                    if found.is_empty() { put(dc, font(13.0, 400, false), muted, &rect(d(65.0), d(142.0), w - d(130.0), d(22.0)), VC | SL, "No other browser with data was found on this PC."); }
                    put(dc, font(13.0, 400, false), muted, &rect(d(65.0), if found.is_empty() { d(172.0) } else { d(203.0) }, w - d(130.0), d(22.0)), VC | SL, s.hint.as_deref().unwrap_or(if found.is_empty() { "Select Next to continue." } else { "Optional: choose your browser, or select Next to skip." }));
                } else {
                    let badge = rect(cx - d(22.0), d(40.0), d(44.0), d(44.0)); ui::round_rect(dc, &ur(&badge), df(44.0 / 3.6), Some(blend(theme::app_bg(), theme::accent(), 0x2E as f32 / 255.0)), None);
                    put(dc, font(44.0 * 0.47, 400, true), theme::accent(), &badge, C | VC | SL, &glyph.to_string());
                    put(dc, head, text, &rect(0, d(92.0), w, d(48.0)), C | VC | SL, title);
                    for (n, ln) in s.lead.iter().enumerate() { put(dc, lead, muted, &rect(d(40.0), d(141.0) + n as i32 * d(20.0), w - d(80.0), d(22.0)), C | VC | SL, ln); }
                }
            }
            _ => {
                let (now, motion) = (crate::motion::now(), crate::motion::enabled());
                let sweep = if motion { crate::motion::ease_in_out_cubic(crate::motion::progress(STEP_T0, now, 650)) } else { 1.0 };
                ui::ring_sweep(dc, (cx - d(48.0)) as f32, df(34.0 + 22.0), df(96.0), theme::accent(), df(4.0), sweep);
                let tk = if motion { let p = crate::motion::progress(STEP_T0 + 480, now, 360); crate::motion::lerp(0.0, 1.0, crate::motion::back_out(p, 0.5)) } else { 1.0 };
                if tk > 0.02 { put(dc, font(40.0 * (tk * 10.0).round() / 10.0, 400, true), theme::accent(), &rect(cx - d(48.0), d(34.0 + 22.0), d(96.0), d(96.0)), C | VC | SL, "\u{E73E}"); }
                put(dc, head, text, &rect(0, d(173.0), w, d(52.0)), C | VC | SL, "You're all set");
                let offer = crate::defaultbrowser::registered(); let is_default = offer && crate::defaultbrowser::is_default();
                let shift = if !offer { -48 } else { 0 } + if is_default { 30 } else { 0 }; // WPF: the offer (button 38 + margins) pushes the lines down
                if is_default { put(dc, lead, muted, &rect(0, d(226.0), w, d(28.0)), C | VC | SL, "Raijin is your default browser."); }
                put(dc, lead, muted, &rect(0, d(272.0 + shift as f32), w, d(28.0)), C | VC | SL, "Protection is already on. You're ready to browse.");
                put(dc, font(13.0, 400, false), muted, &rect(0, d(318.0 + shift as f32), w, d(24.0)), C | VC | SL, "Import, themes and protection settings are always in Settings.");
            }
        }
        // Footer: seven progress dots (the current one is a 24 px pill, earlier ones dimmed) and "n of 7".
        if s.step > 0 {
            let mut x = d(40.0); let cy = s.h - d(20.0) - d(19.0);
            for i in 0..STEPS {
                let wdt = dot_width(i, s.step, crate::motion::now());
                let color = if i <= s.step { theme::accent() } else { line }; let color = if i < s.step { blend(theme::app_bg(), color, 0.55) } else { color };
                ui::round_rect(dc, &ur(&rect(x, cy - d(4.0), wdt, d(8.0))), df(4.0), Some(color), None); x += wdt + d(6.0);
            }
            put(dc, small, muted, &rect(x + d(10.0), cy - d(10.0), d(80.0), d(20.0)), VC | SL, &format!("{} of {}", s.step + 1, STEPS));
        }
        // The window's edge.
        ui::round_rect(dc, &ur(&rect(0, 0, w, h)), df(12.0), None, Some((line, 1.0)));
    }
}

// The previews are drawn as plain rectangles inside a rounded clip (WPF: Border CornerRadius 10 with ClipToBounds).
unsafe fn clip_begin(dc: Obj, r: &Rc, radius: f32) -> Obj { unsafe { let rgn = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, (radius * 2.0 * scale()).round() as i32, (radius * 2.0 * scale()).round() as i32); SelectClipRgn(dc, rgn); rgn } }
unsafe fn clip_end(dc: Obj, rgn: Obj) { unsafe { SelectClipRgn(dc, null_mut()); DeleteObject(rgn); } }
fn plain(dc: Obj, r: &Rc, fill: u32) { unsafe { ui::round_rect(dc, &ur(r), 0.0, Some(fill), None); } }
fn pill(dc: Obj, r: &Rc, radius: f32, fill: u32) { unsafe { ui::round_rect(dc, &ur(r), df(radius), Some(fill), None); } }

// Preview miniature of a theme card (WPF CreateWelcomeThemePage): tab rail on the left, toolbar with an address pill, then page content.
unsafe fn theme_preview(dc: Obj, r: &Rc, colors: [u32; 4]) {
    unsafe {
        let [page, strip, accent, lines] = colors; let (page, strip, accent) = (rgb(page), rgb(strip), rgb(accent)); let lines_c = argb_over(page, lines); let rail_lines = argb_over(strip, lines);
        let rgn = clip_begin(dc, r, 0.0);
        plain(dc, r, page);
        plain(dc, &rect(r.left, r.top, d(44.0), r.bottom - r.top), strip);
        plain(dc, &rect(r.left + d(44.0), r.top, r.right - r.left - d(44.0), d(24.0)), strip);
        pill(dc, &rect(r.left + d(44.0) + d(8.0), r.top + d(7.0), r.right - r.left - d(44.0) - d(18.0), d(10.0)), 5.0, page);
        pill(dc, &rect(r.left + d(8.0), r.top + d(28.0), d(28.0), d(7.0)), 3.5, accent);
        for i in 0..3 { pill(dc, &rect(r.left + d(8.0), r.top + d(42.0) + i * d(13.0), d(28.0), d(6.0)), 3.0, rail_lines); }
        let cx = r.left + d(44.0);
        pill(dc, &rect(cx + d(12.0), r.top + d(38.0), d(58.0), d(9.0)), 4.5, accent);
        for (i, wd) in [120.0, 96.0, 108.0].iter().enumerate() { pill(dc, &rect(cx + d(12.0), r.top + d(56.0) + i as i32 * d(15.0), d(*wd).min(r.right - cx - d(24.0)), d(6.0)), 3.0, lines_c); }
        clip_end(dc, rgn);
    }
}

unsafe fn tabs_preview(dc: Obj, r: &Rc, side: bool) {
    unsafe {
        let panel = theme::panel(); let surface = theme::surface(); let input = theme::input(); let line = theme::line(); let muted = theme::muted(); let accent = theme::accent(); let text = theme::text(); let highlight = theme::highlight();
        let rgn = clip_begin(dc, r, 0.0); plain(dc, r, panel); let (x, y) = (r.left, r.top);
        let content = |px: i32, py: i32| { pill(dc, &rect(px + d(12.0), py + d(12.0), d(70.0), d(9.0)), 4.5, accent); for (i, wd) in [150.0, 120.0, 135.0, 90.0].iter().enumerate() { pill(dc, &rect(px + d(12.0), py + d(30.0) + i as i32 * d(15.0), d(*wd), d(6.0)), 3.0, line); } };
        if side {
            pill(dc, &rect(x + d(7.0), y + d(6.0), d(64.0), d(12.0)), 4.0, highlight);
            for i in 0..5 { let ry = y + d(26.0) + i * d(13.0); pill(dc, &rect(x + d(9.0), ry, d(8.0), d(8.0)), 2.0, if i == 0 { accent } else { muted }); pill(dc, &rect(x + d(22.0), ry + d(1.0), d(if i == 0 { 42.0 } else { 30.0 + i as f32 * 3.0 }), d(6.0)), 3.0, if i == 0 { text } else { line }); }
            pill(dc, &rect(x + d(82.0), y + d(7.0), r.right - x - d(92.0), d(12.0)), 6.0, input);
            let page = rect(x + d(78.0), y + d(26.0), r.right - x - d(86.0), r.bottom - y - d(34.0)); pill(dc, &page, 6.0, surface); content(page.left, page.top);
        } else {
            for i in 0..4 { let tx = x + d(8.0) + i * d(55.0); pill(dc, &rect(tx, y + d(8.0), d(52.0), d(18.0)), 5.0, if i == 0 { surface } else { panel }); pill(dc, &rect(tx + d(5.0), y + d(14.0), d(7.0), d(7.0)), 2.0, if i == 0 { accent } else { muted }); pill(dc, &rect(tx + d(16.0), y + d(15.0), d(26.0), d(5.0)), 2.5, if i == 0 { text } else { line }); }
            pill(dc, &rect(x + d(10.0), y + d(31.0), r.right - x - d(20.0), d(12.0)), 6.0, input);
            let page = rect(x + d(8.0), y + d(54.0), r.right - x - d(16.0), r.bottom - y - d(62.0)); pill(dc, &page, 6.0, surface); content(page.left, page.top);
        }
        clip_end(dc, rgn);
    }
}

unsafe fn article_preview(dc: Obj, r: &Rc, dark: bool) {
    unsafe {
        let (page, text, muted, accent, image) = if dark { (0x131A26, 0xE4E8F0, 0x34405A, 0x33E1FF, 0x173650) } else { (0xFFFFFF, 0x202124, 0xDADCE0, 0x0A7490, 0xC9E6EF) };
        let (page, text, muted, accent, image) = (rgb(page), rgb(text), rgb(muted), rgb(accent), rgb(image));
        let rgn = clip_begin(dc, r, 0.0); plain(dc, r, page); let (x, y) = (r.left, r.top);
        pill(dc, &rect(x + d(16.0), y + d(14.0), d(34.0), d(8.0)), 4.0, accent);
        for i in 0..3 { pill(dc, &rect(r.right - d(16.0) - (3 - i) * d(26.0) + d(6.0), y + d(15.0), d(20.0), d(5.0)), 2.5, muted); }
        pill(dc, &rect(x + d(16.0), y + d(34.0), d(170.0), d(11.0)), 5.5, text);
        pill(dc, &rect(x + d(16.0), y + d(57.0), d(74.0), d(58.0)), 6.0, image);
        for (i, wd) in [140.0, 128.0, 136.0, 96.0, 118.0].iter().enumerate() { pill(dc, &rect(x + d(102.0), y + d(57.0) + i as i32 * d(12.0), d(*wd), d(6.0)), 3.0, muted); }
        clip_end(dc, rgn);
    }
}
// An owner-drawn button of the current page.
unsafe fn paint_control(item: &DrawItem) {
    unsafe {
        let s = st(); let id = item.ctl_id as usize; let r = item.rc; let dc = item.dc;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        // Draw into a bitmap of the button's size, starting from the window background behind it.
        let mem = CreateCompatibleDC(dc); let bmp = CreateCompatibleBitmap(dc, w, h); let old = SelectObject(mem, bmp);
        let bg = CreateSolidBrush(theme::app_bg()); FillRect(mem, &rect(0, 0, w, h), bg); DeleteObject(bg);
        let local = rect(0, 0, w, h);
        let hot = s.hot == id; let focused = item.state & 0x10 != 0 && item.state & 0x200 == 0; let pressed = item.state & 0x1 != 0; // ODS_FOCUS (unless Windows hides focus cues until the keyboard is used) / ODS_SELECTED
        let c = s.ctl.iter().find(|c| c.id == id).cloned();
        let text = theme::text(); let muted = theme::muted(); let surface = theme::surface(); let line = theme::line(); let accent = theme::accent();
        let selected = c.as_ref().is_some_and(|c| c.label.ends_with(", selected"));
        let card_border = |sel: bool, inner: &Rc| { ui::round_rect(mem, &ur(inner), df(12.0), Some(if hot && !sel { theme::hover() } else { surface }), Some((if sel || focused { accent } else { line }, if sel { 2.0 } else if focused { 2.0 } else { 1.0 }))); };
        match id {
            ID_CLOSE => { if hot { ui::round_rect(mem, &ur(&local), df(6.0), Some(theme::hover()), None); } put(mem, font(11.0, 400, true), text, &local, C | VC | SL, "\u{E8BB}"); if focused { ui::round_rect(mem, &ur(&local), df(6.0), None, Some((accent, 2.0))); } }
            ID_NEXT | ID_FINISH | ID_BACK | ID_DEFAULT | ID_IMPORT | 141 | 142 | 143 => {
                let primary = id != ID_BACK && !(s.step == 0 && id == ID_NEXT); let label = c.as_ref().map(|c| c.label.trim_end_matches(", selected").to_string()).unwrap_or_default();
                let fill = if !primary { if pressed { theme::pressed() } else if hot { theme::hover() } else { surface } } else if pressed { theme::accent_pressed() } else if hot { theme::accent_hover() } else { theme::fill() };
                ui::round_rect(mem, &ur(&local), df(8.0), Some(fill), if focused || (primary && selected && id >= ID_IMPORT) { Some((accent, 2.0)) } else if primary { None } else { Some((line, 1.0)) });
                put(mem, font(13.0, 600, false), if primary { 0xFFFFFF } else { text }, &local, C | VC | SL, &label);
            }
            ID_MORE => {
                ui::round_rect(mem, &ur(&local), df(8.0), Some(if hot { theme::hover() } else { surface }), Some((if focused { accent } else { line }, if focused { 2.0 } else { 1.0 })));
                put(mem, font(13.0, 400, false), text, &rect(d(12.0), 0, w - d(60.0), h), VC | SL, "Other options and limits");
                put(mem, font(12.0, 400, true), text, &rect(w - d(44.0), 0, d(24.0), h), C | VC | SL, if s.more { "\u{E70E}" } else { "\u{E70D}" });
            }
            id if (ID_THEME..ID_THEME+theme::NAMES.len()).contains(&id) => {
                let i = id - ID_THEME; let (name,caption,colors)=(theme::NAMES[i],theme::DESCRIPTIONS[i],theme::preview(i)); let sel = s.value.theme == i;
                card_border(sel, &local);
                let pv = rect(d(12.0), d(10.0), w-d(24.0), d(80.0)); theme_preview(mem, &pv, colors);
                put(mem, font(14.0, 600, false), text, &rect(d(14.0), d(98.0), w-d(28.0), d(23.0)), SL, name);
                for(n,line) in wrap(mem,font(11.0,400,false),caption,w-d(28.0)).iter().take(2).enumerate(){put(mem,font(11.0,400,false),muted,&rect(d(14.0),d(124.0+n as f32*15.0),w-d(28.0),d(16.0)),SL,line);}
                if sel { let ck = scaled(&rect(w-d(42.0),d(16.0),d(24.0),d(24.0)), pop_scale(id, crate::motion::now())); ui::round_rect(mem,&ur(&ck),df(12.0),Some(theme::fill()),None);put(mem,font(12.0,400,true),0xFFFFFF,&ck,C|VC|SL,"\u{E73E}"); }
            }
            110 | 111 | 120 | 121 => {
                let (sel, name, caption) = match id { 110 => (s.value.vertical_tabs, "Vertical tabs", "Tabs line up in a sidebar with full titles, pins and Kumos. Great with many tabs or a wide screen."), 111 => (!s.value.vertical_tabs, "Horizontal tabs", "Classic tabs across the top, like Chrome and Edge. More room for the page."), 120 => (s.value.darkening(), "Dark websites", "Bright pages turn dark, easy on the eyes at night. Sites with their own dark theme use it."), _ => (!s.value.darkening(), "Original colors", "Websites look exactly as their designers made them.") };
                card_border(sel, &local);
                let pv = rect(d(14.0), d(14.0), d(270.0), d(160.0));
                if id < 120 { tabs_preview(mem, &pv, id == 110); } else { article_preview(mem, &pv, id == 120); }
                put(mem, font(15.0, 600, false), text, &rect(d(14.0), d(14.0 + 160.0 + 12.0), w - d(28.0), d(24.0)), SL | NOCLIP, name);
                for (n, ln) in wrap(mem, font(12.0, 400, false), caption, d(280.0)).iter().enumerate() { put(mem, font(12.0, 400, false), muted, &rect(d(14.0), d(14.0 + 160.0 + 8.0 + 26.0) + (n as f32 * 16.0 * s.scale).round() as i32, d(280.0), d(17.0)), SL | NOCLIP, ln); }
                if sel { let ck = scaled(&rect(d(14.0) + d(270.0) - d(30.0), d(14.0 + 6.0), d(24.0), d(24.0)), pop_scale(id, crate::motion::now())); ui::round_rect(mem, &ur(&ck), df(12.0), Some(theme::fill()), None); put(mem, font(12.0, 400, true), 0xFFFFFF, &ck, C | VC | SL, "\u{E73E}"); }
            }
            130..=134 => {
                let i = id - ID_SEARCH; let sel = s.value.search_engine == i; card_border(sel, &local);
                put(mem, font(15.0, 600, false), text, &rect(d(17.0), d(12.0), w - d(60.0), d(22.0)), SL | NOCLIP, SEARCH_ENGINES[i]);
                put(mem, font(12.5, 400, false), muted, &rect(d(17.0), d(33.0), w - d(60.0), d(20.0)), SL | NOCLIP, DESCRIPTIONS[i]);
                if sel { put(mem, font(16.0, 400, true), accent, &rect(w - d(44.0), d(1.0), d(34.0), h), C | VC | SL, "\u{E73E}"); }
            }
            _ => {}
        }
        BitBlt(dc, r.left, r.top, w, h, mem, 0, 0, 0x00CC_0020); SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem);
    }
}

// --- Window procedure ------------------------------------------------------------------------------------------------------------
// Closes the window and wakes the message loop: a click sent from another process is handled inside GetMessage, which would otherwise keep waiting. No PostQuitMessage: a stray WM_QUIT would end the next modal loop.
unsafe fn record_and_close() { unsafe { let s = st(); s.done = true; DestroyWindow(s.window); PostThreadMessageW(GetCurrentThreadId(), 0x0400, 0, 0); } }
unsafe fn pick(id: usize) {
    unsafe {
        let s = st(); let was = selected_now(id);
        match id {
            ID_CLOSE | ID_FINISH => record_and_close(),
            ID_NEXT => { let from = s.step; s.step = (s.step + 1).min(STEPS - 1); layout(); if s.step != from { begin_step(1, from); } }
            ID_BACK => { let from = s.step; s.step = s.step.saturating_sub(1); layout(); if s.step != from { begin_step(-1, from); } }
            id if (ID_THEME..ID_THEME+theme::NAMES.len()).contains(&id) => { s.value.theme = id - ID_THEME; theme::set(s.value.theme); layout(); }
            110 | 111 => { s.value.vertical_tabs = id == 110; layout(); }
            120 | 121 => { let dark = id == 120; if dark != s.value.darkening() { s.value.website_mode = if dark { 2 } else { 1 }; } layout(); } // An unchanged choice keeps Follow Windows, as WPF
            130..=134 => { s.value.search_engine = id - ID_SEARCH; layout(); }
            140..=143 => { let b = BROWSERS[id - ID_IMPORT]; if s.found.iter().any(|f| f == b) { s.hint = None; s.import = if s.import.as_deref() == Some(b) { None } else { Some(b.to_string()) }; } else { s.hint = Some(format!("{b} was not found on this PC.")); } layout(); }
            150 => { s.more = !s.more; InvalidateRect(s.window, null(), 0); }
            ID_DEFAULT => crate::defaultbrowser::request(),
            _ => {}
        }
        if !was && selected_now(id) && crate::motion::enabled() { POP = (id, crate::motion::now()); crate::vsync::run(crate::vsync::WELCOME, tick); }
    }
}
// Hover tracking for the owner-drawn buttons.
unsafe fn hover(h: Obj) {
    unsafe {
        let mut p = [0, 0]; cursor_pos(&mut p); screen_to_client(h, &mut p);
        let child = ChildWindowFromPoint(h, Point { x: p[0], y: p[1] }); let id = if child.is_null() || child == h { 0 } else { GetDlgCtrlID(child) as usize };
        let s = st(); if id != s.hot { let old = s.hot; s.hot = id; set_lift(old, 0.0); set_lift(id, -3.0); for i in [old, id] { if i != 0 { if let Some(c) = s.ctl.iter().find(|c| c.id == i) { InvalidateRect(c.hwnd, null(), 0); } } } }
    }
}
unsafe extern "system" fn proc_(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if (*(&raw const ST)).is_none() { return DefWindowProcW(h, m, w, l); }
        match m {
            0x000F => { // WM_PAINT
                let _t = crate::vsync::timed("paint-welcome"); let mut ps: PaintStruct = std::mem::zeroed(); let dc = BeginPaint(h, &mut ps); let s = st();
                let mem = CreateCompatibleDC(dc); let bmp = CreateCompatibleBitmap(dc, s.w, s.h); let old = SelectObject(mem, bmp);
                paint_window(mem); paint_anim(mem); BitBlt(dc, 0, 0, s.w, s.h, mem, 0, 0, 0x00CC_0020); SelectObject(mem, old); DeleteObject(bmp); DeleteDC(mem);
                EndPaint(h, &ps); 0
            }
            0x0014 => 1, // WM_ERASEBKGND
            0x002B => { paint_control(&*(l as *const DrawItem)); 1 } // WM_DRAWITEM
            // WM_CTLCOLORBTN: the owner-drawn buttons paint every pixel themselves, so their background is never pre-filled with the system's
            // near-white button colour (that fill showed as a white flash on every Next, Back or card press, on dark themes most of all).
            0x0135 => GetStockObject(5) as isize, // NULL_BRUSH
            0x0111 => { // WM_COMMAND: a button was clicked; Enter (IDOK) clicks the focused one, Esc (IDCANCEL) closes
                let id = w & 0xFFFF;
                if w >> 16 == 0 { match id { 1 => { let f = GetFocus(); if !f.is_null() { SendMessageW(f, 0x00F5, 0, 0); } } 2 => record_and_close(), _ => pick(id) } }
                0
            }
            0x0020 => { hover(h); DefWindowProcW(h, m, w, l) } // WM_SETCURSOR, also from the buttons: the pointer moved
            0x0113 => { hover(h); 0 } // WM_TIMER: notices the pointer leaving the window
            0x0201 => { ReleaseCapture(); SendMessageW(h, 0x00A1, 2, 0); 0 } // WM_LBUTTONDOWN: the background drags the window (HTCAPTION)
            0x0010 => { record_and_close(); 0 } // WM_CLOSE
            0x0002 => { KillTimer(h, 1); st().done = true; 0 } // WM_DESTROY
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}

// --- Motion (WPF Welcome animations, reduced-motion aware through motion::enabled) -------------------------------------------------
// WPF: a page slides 28 px and fades in over 240 ms when the step changes, its elements fade in staggered by 60 ms (300 ms each), the
// progress dots widen over 220 ms, hovered cards lift 3 px in 140 ms, a chosen card's check pops (0.2 to 1, 320 ms, back-ease), the first
// page's mark pops (0.7 to 1, 620 ms), the last page's ring draws in 650 ms and its tick pops after 480 ms. The page is drawn as one picture
// here, so the stagger runs over horizontal bands and the 14 px rise of single elements is not applied (it would shear lines of text).
#[link(name = "gdi32")] unsafe extern "system" { fn ExcludeClipRect(dc: Obj, l: i32, t: i32, r: i32, b: i32) -> i32; fn SaveDC(dc: Obj) -> i32; fn RestoreDC(dc: Obj, n: i32) -> i32; fn GetStockObject(i: i32) -> Obj; }
#[link(name = "msimg32")] unsafe extern "system" { fn AlphaBlend(d: Obj, x: i32, y: i32, w: i32, h: i32, s: Obj, sx: i32, sy: i32, sw: i32, sh: i32, f: u32) -> i32; }
const BANDS: i32 = 5;
struct Anim { t0: u64, dir: i32, snap: Obj, hidden: Vec<Obj> }
struct Lift { id: usize, cur: f32, from: f32, to: f32, t0: u64 }
static mut ANIM: Option<Anim> = None;
static mut DOTS: (u64, usize) = (0, 0);   // when the step changed, and the step it changed from
static mut STEP_T0: u64 = 0;              // first page mark pop and last page ring/tick start
static mut POP: (usize, u64) = (0, 0);    // the card whose check just appeared, and when
static mut LIFTS: Vec<Lift> = Vec::new();
fn anim_total() -> u64 { 300 + 60 * (BANDS as u64 - 1) }
fn is_page_control(id: usize) -> bool { !matches!(id, ID_CLOSE | ID_BACK | ID_NEXT | ID_FINISH) }
fn region(s: &State) -> Rc { rect(0, 0, s.w, s.h - d(66.0)) }
// The live-animated hero (first page mark, last page ring and tick) stays outside the snapshot bands so it animates at the same time.
fn hero_rect(s: &State) -> Option<Rc> { let cx = s.w / 2; match s.step { 0 => Some(rect(cx - d(60.0), s.h / 2 - d(165.0), d(120.0), d(114.0))), x if x == STEPS - 1 => Some(rect(cx - d(52.0), d(52.0), d(104.0), d(104.0))), _ => None } }
// Called after layout() built a new page (dir +1 forward, -1 back, 0 first page): snapshot it, hide its controls and run the entrance.
unsafe fn begin_step(dir: i32, from: usize) {
    unsafe {
        let s = st(); let now = crate::motion::now();
        DOTS = (now, from); STEP_T0 = now; POP = (0, 0); (*(&raw mut LIFTS)).clear();
        // layout() already showed exactly this page's controls; an unfinished entrance's hidden list belongs to the page before, so it is dropped, not re-shown.
        if let Some(old) = (*(&raw mut ANIM)).take() { DeleteObject(old.snap); }
        if !crate::motion::enabled() { return; }
        let dc = GetDC(s.window); let mem = CreateCompatibleDC(dc); let bmp = CreateCompatibleBitmap(dc, s.w, s.h); let old = SelectObject(mem, bmp);
        paint_window(mem);
        let mut hidden = Vec::new();
        // Only controls this page shows: earlier pages' controls keep their label and rect, and showing them at the end stacked old cards over the page.
        for c in s.ctl.clone() { if !is_page_control(c.id) || c.rc.right <= c.rc.left || c.label.is_empty() || IsWindowVisible(c.hwnd) == 0 { continue; }
            let item = DrawItem { ctl_type: 4, ctl_id: c.id as u32, item_id: 0, action: 1, state: 0, hwnd: c.hwnd, dc: mem, rc: c.rc, data: 0 }; paint_control(&item); ShowWindow(c.hwnd, 0); hidden.push(c.hwnd); }
        SelectObject(mem, old); DeleteDC(mem); ReleaseDC(s.window, dc);
        *(&raw mut ANIM) = Some(Anim { t0: now, dir, snap: bmp, hidden });
        crate::vsync::run(crate::vsync::WELCOME, tick); crate::motion::count_start();
    }
}
fn dot_width(i: usize, step: usize, now: u64) -> i32 {
    let (t0, from) = unsafe { DOTS }; let (a, b) = (if i == from { 24.0 } else { 8.0 }, if i == step { 24.0 } else { 8.0 });
    if !crate::motion::enabled() { return d(b); }
    d(crate::motion::lerp(a, b, crate::motion::ease_out_cubic(crate::motion::progress(t0, now, 220))))
}
// Scale of the check on the card that was just chosen (WPF: 0.2 to 1 over 320 ms, BackEase 0.5).
fn pop_scale(id: usize, now: u64) -> f32 {
    let (pid, t0) = unsafe { POP }; if pid != id || !crate::motion::enabled() { return 1.0; }
    let p = crate::motion::progress(t0, now, 320); if p >= 1.0 { return 1.0; }
    crate::motion::lerp(0.2, 1.0, crate::motion::back_out(p, 0.5))
}
fn scaled(r: &Rc, k: f32) -> Rc { let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2); let (hw, hh) = (((r.right - r.left) as f32 * k / 2.0) as i32, ((r.bottom - r.top) as f32 * k / 2.0) as i32); Rc { left: cx - hw, top: cy - hh, right: cx + hw, bottom: cy + hh } }
fn selected_now(id: usize) -> bool { let s = st(); match id { 100..=109 => s.value.theme == id - ID_THEME, 110 => s.value.vertical_tabs, 111 => !s.value.vertical_tabs, 120 => s.value.darkening(), 121 => !s.value.darkening(), 130..=134 => s.value.search_engine == id - ID_SEARCH, _ => false } }
// A control became hot or cold: cards (theme and the two-way pages) lift 3 px over 140 ms, linear like WPF.
unsafe fn set_lift(id: usize, to: f32) {
    unsafe {
        let card = (ID_THEME..ID_THEME + theme::NAMES.len()).contains(&id) || matches!(id, 110 | 111 | 120 | 121);
        if id == 0 || !card || !crate::motion::enabled() { return; }
        let lifts = &mut *(&raw mut LIFTS); let now = crate::motion::now();
        match lifts.iter_mut().find(|l| l.id == id) { Some(l) => { l.from = l.cur; l.to = to; l.t0 = now; } None => lifts.push(Lift { id, cur: 0.0, from: 0.0, to, t0: now }) }
        crate::vsync::run(crate::vsync::WELCOME, tick);
    }
}
// One animation frame: advance everything that moves, repaint, and stop the timer when nothing does.
unsafe fn tick() -> bool {
    unsafe {
        if (*(&raw const ST)).is_none() { return false; } // closed meanwhile
        let s = st(); let now = crate::motion::now(); let mut busy = false;
        if let Some(a) = (*(&raw const ANIM)).as_ref() {
            if now.saturating_sub(a.t0) >= anim_total() { let a = (*(&raw mut ANIM)).take().unwrap(); DeleteObject(a.snap); for h in a.hidden { ShowWindow(h, 5); } } else { busy = true; }
        }
        if (*(&raw const ANIM)).is_none() {
            let lifts = &mut *(&raw mut LIFTS);
            for l in lifts.iter_mut() { l.cur = crate::motion::lerp(l.from, l.to, crate::motion::progress(l.t0, now, 140)); if (l.cur - l.to).abs() > 0.01 { busy = true; }
                if let Some(c) = s.ctl.iter().find(|c| c.id == l.id) { MoveWindow(c.hwnd, c.rc.left, c.rc.top + (l.cur * s.scale).round() as i32, c.rc.right - c.rc.left, c.rc.bottom - c.rc.top, 1); } }
            lifts.retain(|l| l.to != 0.0 || (l.cur - l.to).abs() > 0.01);
        }
        if now.saturating_sub(DOTS.0) < 220 { busy = true; }
        if POP.0 != 0 { if now.saturating_sub(POP.1) < 340 { busy = true; if let Some(c) = s.ctl.iter().find(|c| c.id == POP.0) { InvalidateRect(c.hwnd, null(), 0); } } else { POP = (0, 0); } }
        if (s.step == 0 || s.step == STEPS - 1) && now.saturating_sub(STEP_T0) < 1000 { busy = true; }
        crate::motion::count_frame(); InvalidateRect(s.window, null(), 0);
        busy
    }
}
// Over the page just painted: hide the static page and draw its snapshot band by band, sliding and fading in.
unsafe fn paint_anim(dc: Obj) {
    unsafe {
        let Some(a) = (*(&raw const ANIM)).as_ref() else { return }; let s = st(); let r = region(s); let now = crate::motion::now();
        let saved = SaveDC(dc); if let Some(h) = hero_rect(s) { ExcludeClipRect(dc, h.left, h.top, h.right, h.bottom); }
        let bgbmp = background(dc); let mem = CreateCompatibleDC(dc); let old = SelectObject(mem, bgbmp); BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, mem, r.left, r.top, 0x00CC_0020); SelectObject(mem, old);
        let src = SelectObject(mem, a.snap); let bh = (r.bottom - r.top + BANDS - 1) / BANDS; let local = now.saturating_sub(a.t0);
        let page = crate::motion::ease_out_cubic(crate::motion::progress(0, local, 240));
        let dx = if a.dir != 0 { (28.0 * s.scale * a.dir as f32 * (1.0 - page)).round() as i32 } else { 0 };
        for b in 0..BANDS {
            let y = r.top + b * bh; let h = bh.min(r.bottom - y); if h <= 0 { break; }
            let element = crate::motion::ease_out_cubic(crate::motion::progress(b as u64 * 60, local, 300));
            let alpha = (element * if a.dir != 0 { page } else { 1.0 } * 255.0) as u32;
            AlphaBlend(dc, r.left + dx, y, r.right - r.left, h, mem, r.left, y, r.right - r.left, h, alpha << 16);
        }
        SelectObject(mem, src); DeleteDC(mem); RestoreDC(dc, saved);
    }
}

#[cfg(test)] mod tests {
    #[test] fn pages_and_choices_match_the_wpf_welcome() {
        assert_eq!(super::STEPS, 7); assert_eq!(crate::theme::NAMES.len(),crate::theme::DESCRIPTIONS.len());
        assert_eq!(super::DESCRIPTIONS.len(), crate::preferences::SEARCH_ENGINES.len());
        assert_eq!(super::blend(0x000000, 0xFFFFFF, 0.5), 0x808080);
    }
}
