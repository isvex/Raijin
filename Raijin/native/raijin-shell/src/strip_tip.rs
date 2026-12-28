//! Names for the slim vertical tabs strip (owner, 2026-12-09: the strip is the vertical tabs, no panel over the page). While the
//! pointer rests on a tab, a Kumo or a strip button, a small Raijin pill beside the strip says what it is: the page title, the
//! Kumo's name and tab count, or Saved / History / Downloads. Like the link chip it never takes focus or clicks.
use crate::{app, px, wide, Hwnd, Rect};
use std::ptr::{null, null_mut};

#[link(name = "user32")] unsafe extern "system" {
    fn SetWindowRgn(h: Hwnd, r: Hwnd, redraw: i32) -> i32;
    fn SetLayeredWindowAttributes(h: Hwnd, key: u32, alpha: u8, flags: u32) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" { fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Hwnd; }

static mut WINDOW: Hwnd = null_mut();
static mut TEXT: String = String::new();
fn text() -> &'static mut String { unsafe { &mut *(&raw mut TEXT) } }

/// The hovered item changed (frame::hover): show its name beside the strip, or hide.
pub unsafe fn update(hot: Option<(u8, usize)>) {
    unsafe {
        let a = app();
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut c);
        let found = if !crate::slim() || crate::fullscreen::active() { None } else { match hot {
            Some((6 | 7, i)) => a.tabs.get(i).map(|t| {
                let title = if t.title.trim().is_empty() { "New tab".to_string() } else { t.title.clone() };
                (title, crate::strip(c.right, c.bottom).tabs[i])
            }),
            Some((9, i)) => a.spaces.get(i).map(|s| {
                let n = crate::kumo::count(s.id);
                (format!("{} \u{00B7} {} {}", s.name, n, if n == 1 { "tab" } else { "tabs" }), crate::strip(c.right, c.bottom).heads[i])
            }),
            Some((5, k)) => ["Saved", "History", "Downloads"].get(k).map(|l| (l.to_string(), crate::nav_buttons(c.bottom)[k])),
            _ => None,
        } };
        match found {
            Some((t, r)) if r.bottom > r.top => { *text() = t; place(&r); }
            _ => { text().clear(); if !WINDOW.is_null() { crate::ShowWindow(WINDOW, 0); } }
        }
    }
}
unsafe fn place(anchor: &Rect) {
    unsafe {
        if WINDOW.is_null() && !create() { return; }
        let a = app();
        let dc = crate::CreateCompatibleDC(null_mut()); let old = crate::SelectObject(dc, a.font);
        let mut m = Rect { left: 0, top: 0, right: 4000, bottom: 100 }; crate::DrawTextW(dc, wide(text()).as_ptr(), -1, &mut m, 0x400 | 0x20 | 0x800);
        crate::SelectObject(dc, old); crate::DeleteDC(dc);
        let (h, pad) = (px(28.0), px(12.0));
        let w = (m.right + 2 * pad).clamp(px(60.0), px(320.0));
        let mut at = crate::win32::Point { x: px(crate::SLIM_W) + px(6.0), y: (anchor.top + anchor.bottom) / 2 - h / 2 };
        crate::ClientToScreen(a.main, &mut at);
        crate::SetWindowPos(WINDOW, null_mut(), at.x, at.y, w, h, 0x0010 | 0x0004 | 0x0040); // SWP_NOACTIVATE|NOZORDER|SHOWWINDOW
        SetWindowRgn(WINDOW, CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h), 1);
        crate::InvalidateRect(WINDOW, null(), 0);
    }
}
unsafe fn create() -> bool {
    unsafe {
        let cls = wide("RaijinStripTip"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_, cls: 0, wnd: 0,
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
                let b = crate::CreateSolidBrush(crate::theme::panel()); crate::FillRect(dc, &c, b); crate::DeleteObject(b);
                let r = crate::ui::Rect { left: c.left, top: c.top, right: c.right, bottom: c.bottom };
                let surface = crate::theme::surface();
                crate::ui::round_rect(dc, &r, (c.bottom - c.top) as f32 / 2.0, Some(surface), Some((crate::mix_color(surface, crate::theme::accent(), 0.4), app().scale)));
                crate::SetBkMode(dc, 1); crate::SetTextColor(dc, crate::theme::text());
                let old = crate::SelectObject(dc, app().font);
                let pad = px(12.0); let mut t = Rect { left: c.left + pad, top: c.top, right: c.right - pad, bottom: c.bottom };
                crate::DrawTextW(dc, wide(text()).as_ptr(), -1, &mut t, 0x4 | 0x20 | 0x800 | 0x8000); // VCENTER|SINGLELINE|NOPREFIX|END_ELLIPSIS
                crate::SelectObject(dc, old); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0084 => -1, // HTTRANSPARENT
            0x0021 => 3,  // MA_NOACTIVATE
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        let visible = !WINDOW.is_null() && crate::IsWindowVisible(WINDOW) != 0;
        format!("stripTip={};text={}\n", visible, if visible { text().as_str() } else { "" })
    }
}
