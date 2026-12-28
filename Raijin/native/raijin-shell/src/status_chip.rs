//! The link address chip (owner, 2026-12-07: "Redesign all 1-4"): where a link goes, shown while it is hovered, as a small Raijin
//! pill at the bottom left of the page (bottom right when the pointer is there). It replaces the engine's grey status bubble
//! (IsStatusBarEnabled = false) and uses the engine's own text (ICoreWebView2_12 StatusBarTextChanged). The chip never takes
//! focus or clicks (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT), so the page under it works as before.
use crate::{app, px, wide, Hwnd, Rect, webview::{self, call, handler, take_string, Event, Guid, Obj}};
use std::ptr::{null, null_mut};

const IID_CORE12: Guid = Guid(0x35D69927, 0xBCFA, 0x4566, [0x93, 0x49, 0x6B, 0x3E, 0x0D, 0x15, 0x4C, 0xAC]);
#[link(name = "user32")] unsafe extern "system" {
    fn SetWindowRgn(h: Obj, r: Obj, redraw: i32) -> i32;
    fn SetLayeredWindowAttributes(h: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" { fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Obj; }

static mut WINDOW: Hwnd = null_mut();
static mut TEXT: String = String::new();
static mut TAB: u64 = 0;
fn text() -> &'static mut String { unsafe { &mut *(&raw mut TEXT) } }

pub unsafe fn configure(core: Obj, tab: u64) -> bool {
    unsafe {
        let Some(core12) = webview::query_interface(core, &IID_CORE12) else { return false };
        let mut settings: Obj = null_mut(); let mut ok = false;
        if call!(core, 3, fn(*mut Obj), &mut settings) >= 0 && !settings.is_null() {
            let h = handler(Event::StatusText, tab); let mut token = 0i64;
            ok = call!(core12, 102, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0; // add_StatusBarTextChanged
            webview::release(h as Obj);
            if ok { ok = call!(settings, 10, fn(i32), 0) >= 0; } // put_IsStatusBarEnabled: Raijin's chip instead
            webview::release(settings);
        }
        webview::release(core12);
        ok
    }
}
/// The engine's status text changed for a tab (a link hovered or left).
pub unsafe fn changed(tab: u64, core: Obj) {
    unsafe {
        let a = app();
        if a.tabs.get(a.active).is_none_or(|t| t.id != tab) { return; }
        let Some(core12) = webview::query_interface(core, &IID_CORE12) else { return };
        let mut value = null_mut(); call!(core12, 104, fn(*mut *mut u16), &mut value); webview::release(core12); // get_StatusBarText
        let value: String = take_string(value).chars().filter(|c| !c.is_control()).take(2048).collect();
        *(&raw mut TAB) = tab;
        *text() = value;
        place();
    }
}
/// Tabs switch, the window moves or resizes: the chip belongs to the tab it was shown for.
pub unsafe fn relayout() {
    unsafe {
        if WINDOW.is_null() || crate::IsWindowVisible(WINDOW) == 0 { return; }
        let a = app();
        if a.tabs.get(a.active).is_none_or(|t| t.id != *(&raw const TAB)) || crate::IsIconic(a.main) != 0 { text().clear(); }
        place();
    }
}
unsafe fn place() {
    unsafe {
        if text().is_empty() { if !WINDOW.is_null() { crate::ShowWindow(WINDOW, 0); } return; }
        if WINDOW.is_null() && !create() { return; }
        let a = app(); let page = crate::page_rect();
        let dc = crate::CreateCompatibleDC(null_mut()); let old = crate::SelectObject(dc, a.font);
        let mut m = Rect { left: 0, top: 0, right: 4000, bottom: 100 }; crate::DrawTextW(dc, wide(text()).as_ptr(), -1, &mut m, 0x400 | 0x20 | 0x800);
        crate::SelectObject(dc, old); crate::DeleteDC(dc);
        let (h, pad) = (px(26.0), px(12.0));
        let w = (m.right + 2 * pad).min(((page.right - page.left) * 3 / 5).max(px(120.0))).max(px(60.0));
        let gap = px(8.0);
        let mut at = crate::win32::Point { x: page.left + gap, y: page.bottom - gap - h };
        crate::ClientToScreen(a.main, &mut at);
        // Out of the pointer's way: when it is over the chip's corner, use the other one.
        let mut cursor = [0i32; 2]; crate::win32::cursor_pos(&mut cursor);
        if cursor[0] >= at.x - gap && cursor[0] <= at.x + w + gap && cursor[1] >= at.y - gap && cursor[1] <= at.y + h + gap {
            let mut right = crate::win32::Point { x: page.right - gap - w, y: 0 }; crate::ClientToScreen(a.main, &mut right); at.x = right.x;
        }
        crate::SetWindowPos(WINDOW, null_mut(), at.x, at.y, w, h, 0x0010 | 0x0004 | 0x0040); // SWP_NOACTIVATE|NOZORDER|SHOWWINDOW
        SetWindowRgn(WINDOW, CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h), 1);
        crate::InvalidateRect(WINDOW, null(), 0);
    }
}
unsafe fn create() -> bool {
    unsafe {
        let cls = wide("RaijinLinkChip"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        // WS_POPUP owned by the browser; tool window, never activated, clicks pass through (layered + transparent).
        WINDOW = crate::CreateWindowExW(0x80 | 0x0800_0000 | 0x20 | 0x8_0000, cls.as_ptr(), wide("").as_ptr(), 0x8000_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        if WINDOW.is_null() { return false; }
        SetLayeredWindowAttributes(WINDOW, 0, 255, 2); // LWA_ALPHA, opaque
        true
    }
}
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let mut ps: crate::Paint = std::mem::zeroed(); let dc = crate::BeginPaint(h, &mut ps);
                let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c);
                let (surface, accent) = (crate::theme::surface(), crate::theme::accent());
                let b = crate::CreateSolidBrush(crate::theme::panel()); crate::FillRect(dc, &c, b); crate::DeleteObject(b);
                let r = crate::ui::Rect { left: c.left, top: c.top, right: c.right, bottom: c.bottom };
                crate::ui::round_rect(dc, &r, (c.bottom - c.top) as f32 / 2.0, Some(surface), Some((blend(surface, accent, 0.4), app().scale)));
                crate::SetBkMode(dc, 1); crate::SetTextColor(dc, crate::theme::text());
                let old = crate::SelectObject(dc, app().font);
                let pad = px(12.0); let mut t = Rect { left: c.left + pad, top: c.top, right: c.right - pad, bottom: c.bottom };
                crate::DrawTextW(dc, wide(text()).as_ptr(), -1, &mut t, 0x4 | 0x20 | 0x800 | 0x4000); // VCENTER|SINGLELINE|NOPREFIX|PATH_ELLIPSIS
                crate::SelectObject(dc, old); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0084 => -1, // HTTRANSPARENT
            0x0021 => 3,  // MA_NOACTIVATE
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}
pub fn snapshot() -> String {
    unsafe {
        let visible = !WINDOW.is_null() && crate::IsWindowVisible(WINDOW) != 0;
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; if visible { crate::GetWindowRect(WINDOW, &mut r); }
        format!("chip={};text={};rect={},{},{},{}\n", visible, if visible { text().as_str() } else { "" }, r.left, r.top, r.right, r.bottom)
    }
}
