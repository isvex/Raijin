// Compact toolbar panels with a title, close button and directly accessible control rows.
//  - Raijin Shield: the protection switch for the current site.
//  - Website dark mode: Dark mode, Follow website and Exclude this website switches, and More dark mode settings.
//  - Page zoom: minus, live percentage, plus and reset in one row.
// Keyboard: Tab/Shift+Tab move between rows, Space/Enter toggles or presses, Escape closes; clicking outside closes.
use crate::{app, preferences, ui, webview::{wide, Obj}, Rect};
use std::ptr::{null, null_mut};

#[derive(Clone)] enum Row { Toggle { label: String, desc: String, on: bool, enabled: bool, act: Act }, Button { label: String, act: Act } }
#[derive(Clone, Copy, PartialEq)] enum Act { Bolt, DarkMode, FollowSite, ExcludeSite, MoreDark, Zoom(i32) }
#[derive(Clone, Copy, PartialEq)] pub enum Kind { Shield, Dark, Zoom }
struct State { window: Obj, serial: usize, kind: Kind, anchor: Rect, focus: usize, zoom_tab: Option<u64>, zoom_percent: i32, dark_site: Option<String>, rows: Vec<Row> }
static mut POPUP: Option<State> = None;
static mut SERIAL: usize = 0;
static mut TITLE_FACE: String = String::new(); // Actual GDI face, fixture diagnostics only.
fn st() -> Option<&'static mut State> { unsafe { (*(&raw mut POPUP)).as_mut() } }
pub fn is_open() -> bool { st().is_some() }
const ROW_START: f32 = 56.0;
const ROW_HEIGHT: f32 = 54.0;
const FOOTER_HEIGHT: f32 = 42.0;
fn width(kind: Kind) -> f32 { match kind { Kind::Shield => 318.0, Kind::Dark => 338.0, Kind::Zoom => 206.0 } }

#[link(name = "user32")] unsafe extern "system" {
    fn RegisterClassExW(c: *const crate::WndClassEx) -> u16; fn DestroyWindow(h: Obj) -> i32;
    fn SetFocus(h: Obj) -> Obj; fn GetKeyState(k: i32) -> i16;
}
#[link(name = "gdi32")] unsafe extern "system" { fn GetTextFaceW(dc: Obj, count: i32, name: *mut u16) -> i32; }

fn site() -> Option<String> { let a = app(); a.tabs.get(a.active).filter(|t| !t.internal).and_then(|t| crate::permissions::origin(&t.url)).filter(|o| preferences::valid_origin(o)) }
fn rows(kind: Kind) -> Vec<Row> {
    {
        let a = app(); let v = &a.settings.value;
        match kind {
            Kind::Shield => {
                // Raijin Bolt: one switch for every site and window (owner-approved preview 2026-12-21).
                let on = v.adblock;
                vec![Row::Toggle { label: if on { "Raijin Bolt is on" } else { "Raijin Bolt is off" }.into(), desc: if on { "Turn off to stop ad blocking on all sites" } else { "Turn on to start ad blocking again" }.into(), on, enabled: true, act: Act::Bolt }]
            }
            Kind::Zoom => [("\u{2212}", -1), ("+", 1), ("Reset", 0)].into_iter()
                .map(|(label, step)| Row::Button { label: label.into(), act: Act::Zoom(step) }).collect(),
            Kind::Dark => {
                let mut r = vec![
                    Row::Toggle { label: "Dark mode".into(), desc: "Darken light websites".into(), on: v.darkening(), enabled: true, act: Act::DarkMode },
                    Row::Toggle { label: "Follow website".into(), desc: "Use each website's own appearance".into(), on: v.website_mode == 4, enabled: true, act: Act::FollowSite },
                ];
                if let Some(o) = site() { r.push(Row::Toggle { label: "Exclude this website".into(), desc: format!("{o}{}", if a.preferences.private { " · this private window" } else { "" }), on: v.dark_exceptions.iter().any(|e| *e == o), enabled: true, act: Act::ExcludeSite }); }
                r.push(Row::Button { label: "More dark mode settings".into(), act: Act::MoreDark });
                r
            }
        }
    }
}
fn title(kind: Kind) -> &'static str { match kind { Kind::Shield => "Raijin Bolt", Kind::Dark => "Website dark mode", Kind::Zoom => "Page zoom" } }

pub unsafe fn close_shield() { if st().is_some_and(|s| s.kind == Kind::Shield) { unsafe { close(); } } }
pub unsafe fn shield(anchor: Rect) { unsafe { show(Kind::Shield, anchor); } }
pub unsafe fn dark(anchor: Rect) { unsafe { show(Kind::Dark, anchor); } }
pub unsafe fn zoom(anchor: Rect) { unsafe { if crate::zoom_label().is_some() { show(Kind::Zoom, anchor); } } }
pub unsafe fn close_zoom() {
    unsafe { if st().is_some_and(|s| s.kind == Kind::Zoom) { close(); } }
}
fn current_zoom_tab() -> Option<u64> {
    crate::web_page().then(|| app().tabs[app().active].id)
}
fn zoom_value() -> i32 {
    (app().tabs[app().active].zoom * 100.0).round() as i32
}
pub unsafe fn refresh_zoom() {
    unsafe {
        if let Some(s) = st().filter(|s| s.kind == Kind::Zoom) {
            if s.zoom_tab != current_zoom_tab() || crate::fullscreen::active() { close(); }
            else if s.zoom_percent != zoom_value() {
                let window = s.window;
                let previous = s.zoom_percent;
                let current = zoom_value();
                s.zoom_percent = current;
                let disabled_changed = [(1, 30), (3, 300)].into_iter()
                    .filter(|&(_, limit)| (previous == limit) != (current == limit));
                crate::InvalidateRect(window, null(), 0);
                crate::accessibility::popup_event(0x800C, window, 2); // NAMECHANGE: live percentage
                for (child, _) in disabled_changed { crate::accessibility::popup_event(0x800A, window, child); }
            }
        }
    }
}
unsafe fn show(kind: Kind, anchor: Rect) {
    unsafe {
        if let Some(s) = st() { let same = s.kind == kind; close(); if same { return; } } // The same button again closes it
        let a = app(); let inst = crate::GetModuleHandleW(null()); let class = wide("RaijinPopup");
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0x20000, proc_: proc_, cls: 0, wnd: 0, instance: inst, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() }; // CS_DROPSHADOW
        RegisterClassExW(&wc);
        let rows = rows(kind);
        let h = crate::CreateWindowExW(0x8, class.as_ptr(), wide(title(kind)).as_ptr(), 0x8000_0000, 0, 0, 1, 1, a.main, null_mut(), inst, null_mut()); // WS_EX_TOPMOST, WS_POPUP
        if h.is_null() { return; }
        let focus = rows.iter().position(focusable).unwrap_or(rows.len());
        let zoom_tab = if kind == Kind::Zoom { current_zoom_tab() } else { None };
        let dark_site = if kind == Kind::Dark { site() } else { None };
        SERIAL = SERIAL.wrapping_add(1);
        let zoom_percent = zoom_tab.map_or(100, |_| zoom_value());
        *(&raw mut POPUP) = Some(State { window: h, serial: SERIAL, kind, anchor, focus, zoom_tab, zoom_percent, dark_site, rows });
        round_corners(h);
        if let Some(state) = st() { place_window(h, anchor, px(width(kind)), height(kind, &state.rows)); }
        crate::motion::fade_in(h); crate::ShowWindow(h, 5); SetFocus(h);
    }
}
pub unsafe fn round_corners(h: Obj) {
    unsafe {
        let dwm = crate::GetProcAddress(crate::LoadLibraryW(wide("dwmapi.dll").as_ptr()), b"DwmSetWindowAttribute\0".as_ptr());
        if dwm.is_null() { return; }
        let set: unsafe extern "system" fn(Obj, u32, *const std::ffi::c_void, u32) -> i32 = std::mem::transmute(dwm);
        let round = 2i32; set(h, 33, &round as *const i32 as *const std::ffi::c_void, 4); // DWMWA_WINDOW_CORNER_PREFERENCE: round
        let dark = crate::theme::dark() as i32; set(h, 20, &dark as *const i32 as *const std::ffi::c_void, 4);
    }
}
fn s() -> f32 { app().scale.max(0.5) }
fn px(v: f32) -> i32 { (v * s()).round() as i32 }
fn height(kind: Kind, rows: &[Row]) -> i32 {
    if kind == Kind::Zoom { return px(104.0); }
    let toggles = rows.iter().filter(|r| matches!(r, Row::Toggle { .. })).count() as f32; let buttons = rows.iter().filter(|r| matches!(r, Row::Button { .. })).count() as f32;
    px(ROW_START + toggles * ROW_HEIGHT + buttons * FOOTER_HEIGHT + 12.0)
}
pub(crate) unsafe fn place_window(window: Obj, anchor: Rect, w: i32, h: i32) {
    unsafe {
        let [mut x, mut y] = crate::menu_style::screen_point([anchor.right - w, anchor.bottom + px(6.0)]);
        if let Some(work) = crate::fullscreen::work_area(app().main) {
            if y + h > work.bottom {
                y -= h + (anchor.bottom - anchor.top) + px(12.0);
            }
            x = x.clamp(work.left, (work.right - w).max(work.left));
            y = y.clamp(work.top, (work.bottom - h).max(work.top));
        }
        crate::SetWindowPos(window, null_mut(), x, y, w, h, 0x14); // NOZORDER|NOACTIVATE
    }
}
pub unsafe fn close() { unsafe { if let Some(s) = (*(&raw mut POPUP)).take() { let focused = crate::GetFocus() == s.window; DestroyWindow(s.window); if focused { SetFocus(app().main); } crate::InvalidateRect(app().main, null(), 0); } } }

// Layout of interactive rows (client coordinates), in order.
fn row_rects(kind: Kind, rows: &[Row]) -> Vec<Rect> {
    if kind == Kind::Zoom {
        return [(16.0, 50.0), (106.0, 140.0), (144.0, 190.0)].into_iter()
            .map(|(left, right)| Rect { left: px(left), top: px(56.0), right: px(right), bottom: px(90.0) }).collect();
    }
    let (left, right) = (px(16.0), px(width(kind) - 16.0));
    let mut y = ROW_START;
    let mut out = Vec::new();
    for row in rows {
        let (top, bottom, step) = match row {
            Row::Toggle { .. } => (y, y + ROW_HEIGHT, ROW_HEIGHT),
            Row::Button { .. } => (y + 5.0, y + 38.0, FOOTER_HEIGHT),
        };
        out.push(Rect { left, top: px(top), right, bottom: px(bottom) });
        y += step;
    }
    out
}
fn close_rect(kind: Kind) -> Rect {
    let edge = width(kind);
    Rect { left: px(edge - 44.0), top: px(10.0), right: px(edge - 12.0), bottom: px(42.0) }
}
fn zoom_value_rect() -> Rect {
    Rect { left: px(50.0), top: px(56.0), right: px(106.0), bottom: px(90.0) }
}
fn zoom_text() -> String { format!("{}%", zoom_value()) }

pub struct AccessibleControl {
    pub name: String,
    pub description: String,
    pub rect: Rect,
    pub role: i32,
    pub state: i32,
    pub action: &'static str,
}
pub fn serial(window: Obj) -> Option<usize> {
    st().filter(|s| s.window == window).map(|s| s.serial)
}
fn child_id(s: &State, row: usize) -> i32 {
    (row + if s.kind == Kind::Zoom && row > 0 { 2 } else { 1 }) as i32
}
pub fn accessible_controls(window: Obj, serial: usize) -> Vec<AccessibleControl> {
    let Some(s) = st().filter(|s| s.window == window && s.serial == serial) else { return Vec::new(); };
    let focused = unsafe { crate::GetFocus() == window };
    let state = |i: usize, enabled: bool| {
        if !enabled { return 1; } // UNAVAILABLE
        0x100000 | if focused && i == s.focus { 4 } else { 0 } // FOCUSABLE | FOCUSED
    };
    let mut controls: Vec<_> = s.rows.iter().zip(row_rects(s.kind, &s.rows)).enumerate().map(|(i, (row, rect))| {
        let state = state(i, focusable(row));
        match row {
            Row::Toggle { label, desc, on, .. } => AccessibleControl { name: label.clone(), description: desc.clone(), rect,
                role: 0x2C, state: state | if *on { 0x10 } else { 0 }, action: if state == 1 { "" } else { "Toggle" } },
            Row::Button { label, act } => AccessibleControl {
                name: match act { Act::Zoom(-1) => "Zoom out".into(), Act::Zoom(1) => "Zoom in".into(),
                    Act::Zoom(0) => "Reset page zoom to 100%".into(), _ => label.clone() },
                description: String::new(), rect, role: 0x2B, state, action: if state == 1 { "" } else { "Press" },
            },
        }
    }).collect();
    if s.kind == Kind::Zoom {
        controls.insert(1, AccessibleControl { name: zoom_text(), description: String::new(), rect: zoom_value_rect(),
            role: 0x29, state: 0, action: "" }); // STATICTEXT
    }
    controls.push(AccessibleControl { name: "Close".into(), description: String::new(), rect: close_rect(s.kind),
        role: 0x2B, state: state(s.rows.len(), true), action: "Press" });
    controls
}
pub fn accessible_name(window: Obj, id: usize) -> Option<&'static str> {
    st().filter(|s| s.window == window && s.serial == id).map(|s| title(s.kind))
}
unsafe fn focus_event(window: Obj) {
    if let Some(child) = st().filter(|s| s.window == window).map(|s| child_id(s, s.focus)) {
        unsafe { crate::accessibility::popup_event(0x8005, window, child); }
    }
}
pub const ACCESSIBLE_ACTION: u32 = 0x8002;
pub const ACCESSIBLE_FOCUS: u32 = 0x8003;
unsafe fn accessible_input(window: Obj, message: u32, child: i32, serial: usize) {
    unsafe {
        let Some(s) = st().filter(|s| s.window == window && s.serial == serial) else { return; };
        let Some(i) = (0..=s.rows.len()).find(|i| child_id(s, *i) == child) else { return; };
        if s.rows.get(i).is_some_and(|row| !focusable(row)) { return; }
        if message == ACCESSIBLE_ACTION { act(i); }
        else {
            s.focus = i;
            if crate::GetFocus() != window { SetFocus(window); } else { focus_event(window); }
            crate::InvalidateRect(window, null(), 0);
        }
    }
}
unsafe fn act(i: usize) {
    unsafe {
        let Some(state) = st() else { return };
        if i == state.rows.len() { close(); return; } // Close participates in the Tab cycle.
        let Some(row) = state.rows.get(i).cloned() else { return };
        if !focusable(&row) { return; }
        let kind = state.kind;
        if kind == Kind::Dark && state.dark_site != site() { close(); return; }
        let a = app();
        match row {
            Row::Button { act: Act::Zoom(step), .. } => {
                if state.zoom_tab != current_zoom_tab() { close(); return; }
                if step == 0 { close(); }
                crate::pagetools::zoom(step);
                return;
            }
            Row::Toggle { act: Act::Bolt, .. } => { crate::toggle_bolt(); }
            Row::Toggle { act: Act::DarkMode, .. } => { crate::toggle_website_dark(); }
            Row::Toggle { act: Act::FollowSite, on, .. } => { let mut v = a.settings.value.clone(); v.website_mode = if on { 2 } else { 4 }; if let Err(e) = a.settings.apply(v) { crate::error(&e); } crate::dark::refresh_all(); crate::settings::saved_elsewhere(); }
            Row::Toggle { act: Act::ExcludeSite, on, .. } => { if let Some(o) = site() { let mut v = a.settings.value.clone(); if v.set_dark_exception(&o, !on).is_ok() { if let Err(e) = a.settings.apply(v) { crate::error(&e); } crate::dark::refresh_all(); crate::settings::saved_elsewhere(); } } }
            Row::Button { act: Act::MoreDark, .. } => { close(); crate::settings::show(); crate::internal_pages::jump_to_card(207); return; }
            _ => {}
        }
        crate::InvalidateRect(a.main, null(), 0);
        refresh_rows(kind);
    }
}
// Raijin Bolt switched in another window while this window's popup is open.
pub unsafe fn refresh_shield() { unsafe { if st().is_some_and(|s| s.kind == Kind::Shield) { refresh_rows(Kind::Shield); } } }
unsafe fn refresh_rows(kind: Kind) {
    unsafe {
        if let Some(st) = st() {
            let updated = rows(kind);
            let changed: Vec<_> = st.rows.iter().zip(&updated).enumerate().filter_map(|(i, (before, after))| {
                match (before, after) {
                    (Row::Toggle { on: old, enabled: was_enabled, .. }, Row::Toggle { on, enabled, .. })
                        if old != on || was_enabled != enabled => Some(child_id(st, i)),
                    _ => None,
                }
            }).collect();
            st.rows = updated;
            let window = st.window;
            crate::InvalidateRect(window, null(), 0);
            for child in changed { crate::accessibility::popup_event(0x800A, window, child); }
        }
    }
}
fn focusable(row: &Row) -> bool {
    match row {
        Row::Toggle { enabled, .. } => *enabled,
        Row::Button { act: Act::Zoom(-1), .. } => zoom_value() > 30,
        Row::Button { act: Act::Zoom(1), .. } => zoom_value() < 300,
        Row::Button { .. } => true,
    }
}
unsafe fn clicking_toggle_anchor(next: Obj) -> bool {
    unsafe {
        let Some(state) = st().filter(|state| matches!(state.kind, Kind::Shield | Kind::Zoom | Kind::Dark)) else { return false; };
        let main = app().main;
        if next != main || GetKeyState(1) >= 0 { return false; }
        let mut cursor = [0, 0];
        if crate::win32::cursor_pos(&mut cursor) == 0 || crate::win32::screen_to_client(main, &mut cursor) == 0 { return false; }
        let inside = |r: Rect| cursor[0] >= r.left && cursor[0] < r.right && cursor[1] >= r.top && cursor[1] < r.bottom;
        inside(state.anchor)
    }
}
unsafe extern "system" fn proc_(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x003D => crate::accessibility::get_popup_object(h, w, l).unwrap_or_else(|| crate::DefWindowProcW(h, m, w, l)),
            0x0007 => { focus_event(h); 0 }
            0x0002 => {
                if serial(h).is_some() { *(&raw mut POPUP) = None; }
                crate::DefWindowProcW(h, m, w, l)
            }
            ACCESSIBLE_ACTION | ACCESSIBLE_FOCUS => { accessible_input(h, m, w as i32, l as usize); 0 }
            0x000F => { paint(h); 0 }
            0x0014 => 1,
            0x0006 if w & 0xFFFF == 0 => {
                if !clicking_toggle_anchor(l as Obj) { crate::PostMessageW(h, 0x8001, 0, 0); }
                0
            }
            0x8001 => { if st().is_some_and(|s| s.window == h) { close(); } 0 }
            0x0201 => { // WM_LBUTTONDOWN
                let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                if let Some(st) = st() {
                    let close_button = close_rect(st.kind);
                    if x >= close_button.left && x < close_button.right && y >= close_button.top && y < close_button.bottom { close(); return 0; }
                    if let Some(i) = row_rects(st.kind, &st.rows).iter().position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom) {
                        if focusable(&st.rows[i]) { st.focus = i; focus_event(h); act(i); }
                    }
                }
                0
            }
            0x0100 => { // WM_KEYDOWN
                let Some(st) = st() else { return 0 };
                match w {
                    0x1B => close(),
                    0x09 => { let n = st.rows.len() + 1; let back = GetKeyState(0x10) < 0; for k in 1..=n { let i = if back { (st.focus + n * 2 - k) % n } else { (st.focus + k) % n }; if i == st.rows.len() || focusable(&st.rows[i]) { st.focus = i; break; } } crate::InvalidateRect(h, null(), 0); focus_event(h); }
                    0x20 | 0x0D => { let f = st.focus; act(f); }
                    _ => {}
                }
                0
            }
            0x0087 => 0x4 | 0x1, // WM_GETDLGCODE: all keys
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}
unsafe fn paint(h: Obj) {
    unsafe {
        let Some(st) = st() else { return };
        let mut ps: crate::Paint = std::mem::zeroed(); let screen = crate::BeginPaint(h, &mut ps);
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c);
        let dc = crate::CreateCompatibleDC(screen); let bmp = crate::CreateCompatibleBitmap(screen, c.right, c.bottom); let old_bmp = crate::SelectObject(dc, bmp);
        let bg = crate::CreateSolidBrush(crate::theme::surface()); crate::FillRect(dc, &c, bg); crate::DeleteObject(bg); crate::SetBkMode(dc, 1);
        ui::round_rect(dc, &ui::Rect { left: 0, top: 0, right: c.right, bottom: c.bottom }, 12.0 * s(), None, Some((crate::theme::line(), 1.0)));
        let font = |size: f32, weight: i32, face: &str| crate::CreateFontW(-px(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr());
        // GDI does not understand WPF's comma-separated fallback family or guarantee the variable-face alias.
        // Segoe UI is WPF's fallback and is present in the clean Windows Sandbox too.
        let (t_font, b_font, s_font) = (font(16.0, 600, "Segoe UI"), font(13.0, 600, "Segoe UI"), font(12.0, 400, "Segoe UI"));
        let text = |f: Obj, color: u32, mut r: Rect, s: &str, flags: u32| { let old = crate::SelectObject(dc, f); crate::SetTextColor(dc, color); let w = wide(s); crate::DrawTextW(dc, w.as_ptr(), -1, &mut r, flags); crate::SelectObject(dc, old); };
        let title = title(st.kind);
        let edge = width(st.kind);
        if app().test_open_file { let old = crate::SelectObject(dc, t_font); let mut name = [0u16; 128]; let n = GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr()); *(&raw mut TITLE_FACE) = String::from_utf16_lossy(&name[..(n.max(1) as usize - 1).min(name.len())]); crate::SelectObject(dc, old); }
        text(t_font, crate::theme::text(), Rect { left: px(16.0), top: px(10.0), right: px(edge - 52.0), bottom: px(42.0) }, title, 0x24 | 0x8000);
        // Close button (WPF: small rounded square with ×)
        let cb = close_rect(st.kind);
        let outline = ui::Rect { left: cb.left, top: cb.top, right: cb.right, bottom: cb.bottom };
        ui::round_rect(dc, &outline, 7.0 * s(), None, Some((if st.focus == st.rows.len() { crate::theme::accent() } else { crate::theme::line() }, 1.0)));
        let x_font = font(9.0, 400, "Segoe Fluent Icons"); text(x_font, crate::theme::text(), Rect { left: cb.left, top: cb.top, right: cb.right, bottom: cb.bottom }, "\u{E8BB}", 0x25); crate::DeleteObject(x_font);
        if st.kind == Kind::Zoom {
            text(b_font, crate::theme::text(), zoom_value_rect(), &zoom_text(), 0x25);
        }
        let rr = row_rects(st.kind, &st.rows);
        let mut first_toggle = true;
        for (i, (r, row)) in rr.iter().zip(st.rows.iter()).enumerate() {
            let focused = i == st.focus && crate::GetFocus() == h;
            match row {
                Row::Toggle { label, desc, on, enabled, .. } => {
                    if !first_toggle { let line = crate::CreateSolidBrush(crate::theme::line()); crate::FillRect(dc, &Rect { left: r.left, top: r.top, right: r.right, bottom: r.top + 1 }, line); crate::DeleteObject(line); }
                    first_toggle = false;
                    let fg = if *enabled { crate::theme::text() } else { crate::theme::muted() };
                    text(b_font, fg, Rect { left: r.left, top: r.top + px(5.0), right: r.right - px(56.0), bottom: r.top + px(25.0) }, label, 0x24 | 0x8000);
                    text(s_font, crate::theme::muted(), Rect { left: r.left, top: r.top + px(25.0), right: r.right - px(56.0), bottom: r.bottom - px(4.0) }, desc, 0x24 | 0x8000);
                    let (tx, ty) = (r.right - px(40.0), (r.top + r.bottom) / 2 - px(11.0));
                    ui::toggle(dc, tx, ty, s(), *on, *enabled);
                    if focused { ui::round_rect(dc, &ui::Rect { left: tx - px(3.0), top: ty - px(3.0), right: tx + px(43.0), bottom: ty + px(25.0) }, 14.0 * s(), None, Some((crate::theme::accent(), 1.0))); }
                }
                Row::Button { label, .. } => {
                    let b = ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
                    ui::round_rect(dc, &b, 8.0 * s(), Some(crate::theme::surface()), Some((if focused { crate::theme::accent() } else { crate::theme::line() }, 1.0)));
                    let button_font = font(13.0, 400, "Segoe UI");
                    text(button_font, if focusable(row) { crate::theme::text() } else { crate::theme::muted() }, Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, label, 0x25);
                    crate::DeleteObject(button_font);
                }
            }
        }
        for f in [t_font, b_font, s_font] { crate::DeleteObject(f); }
        crate::BitBlt(screen, 0, 0, c.right, c.bottom, dc, 0, 0, 0x00CC0020);
        crate::SelectObject(dc, old_bmp); crate::DeleteObject(bmp); crate::DeleteDC(dc);
        crate::EndPaint(h, &ps);
    }
}
// Fixture state (test-only command channel writes it with the other state files).
pub fn snapshot() -> String {
    match st() {
        None => "open=false\n".into(),
        Some(s) => {
            let mut out = format!("open=true;kind={};focus={};closeFocus={}\n", match s.kind { Kind::Shield => "shield", Kind::Dark => "dark", Kind::Zoom => "zoom" }, s.focus, s.focus == s.rows.len());
            if app().test_open_file { let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { crate::GetClientRect(s.window, &mut r); out.push_str(&format!("width={};height={};scale={};titleFace={}\n", r.right, r.bottom, app().scale, &*(&raw const TITLE_FACE))); } }
            if s.kind == Kind::Zoom { out.push_str(&format!("zoom={}\n", zoom_value())); }
            for r in &s.rows { match r { Row::Toggle { label, on, enabled, .. } => out.push_str(&format!("toggle={label};on={on};enabled={enabled}\n")), Row::Button { label, .. } => out.push_str(&format!("button={label}\n")) } }
            if app().test_open_file {
                for (index, r) in row_rects(s.kind, &s.rows).iter().enumerate() {
                    out.push_str(&format!("row={index};rect={},{},{},{}\n", r.left, r.top, r.right, r.bottom));
                }
            }
            out
        }
    }
}
pub unsafe fn press(i: usize) { unsafe { if let Some(s) = st() { s.focus = i.min(s.rows.len()); } act(i); } }
