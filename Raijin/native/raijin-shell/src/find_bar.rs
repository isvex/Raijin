//! Raijin's find bar (owner, 2026-12-07: "Redesign all 1-4"): Ctrl+F opens a rounded bar under the right end of the address
//! bar with the search box, "3 of 12", previous/next and close, in the theme with Raijin's icons. The search itself is the
//! engine's (ICoreWebView2_28 Find with SuppressDefaultFindDialog), so matches are highlighted on the page as before; only the
//! Edge-style bar is replaced. Enter / Shift+Enter go to the next / previous match, Esc closes and clears the highlights.
use crate::{app, px, wide, Hwnd, Rect, webview::{self, call, handler, Event, Guid, Obj}};
use std::ptr::{null, null_mut};

const IID_CORE28: Guid = Guid(0x62e50381, 0x5bf5, 0x51a8, [0xaa, 0xe0, 0xf2, 0x0a, 0x3a, 0x9c, 0x8a, 0x90]);
const IID_ENV15: Guid = Guid(0x2ac5ebfb, 0xe654, 0x5961, [0xa6, 0x67, 0x79, 0x71, 0x88, 0x5c, 0x7b, 0x27]);
const EDIT: usize = 301;
const POLL: usize = 1; const TYPE: usize = 2;
const W: f32 = 400.0; const H: f32 = 46.0;

#[derive(Clone, Copy, PartialEq)]
enum Hit { Previous, Next, Close }
struct Bar { window: Hwnd, edit: Hwnd, tab: u64, core: Obj, finder: Obj, term: String, index: i32, count: i32, hot: Option<Hit> }
static mut BAR: Option<Bar> = None;
fn bar() -> Option<&'static mut Bar> { unsafe { (*(&raw mut BAR)).as_mut() } }

/// Ctrl+F and the menu's Find on page. Returns the engine's answer for the find start (0 when the bar opened empty).
pub unsafe fn open() -> i32 {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(a.active) else { return -1 };
        if t.core.is_null() { return -1; }
        if let Some(b) = bar() && b.tab != t.id { close(); }
        if let Some(b) = bar() { crate::SetFocus(b.edit); crate::SendMessageW(b.edit, 0xB1, 0, -1); return 0; }
        let Some(core28) = webview::query_interface(t.core, &IID_CORE28) else { return -1 };
        let mut finder = null_mut(); call!(core28, 135, fn(*mut Obj), &mut finder); webview::release(core28); // get_Find
        if finder.is_null() { return -1; }
        webview::add_ref(t.core);
        *(&raw mut BAR) = Some(Bar { window: null_mut(), edit: null_mut(), tab: t.id, core: t.core, finder, term: String::new(), index: 0, count: 0, hot: None });
        if !create() { close(); return -1; }
        0
    }
}
pub unsafe fn close() {
    unsafe {
        let Some(b) = (*(&raw mut BAR)).take() else { return };
        if !b.finder.is_null() { call!(b.finder, 12, fn()); webview::release(b.finder); } // Stop: the highlights go
        webview::release(b.core);
        if !b.window.is_null() { crate::DestroyWindow(b.window); }
        crate::SetFocus(app().main);
    }
}
// A new search for the typed words (the engine starts over and highlights every match).
unsafe fn search() -> i32 {
    unsafe {
        let Some(b) = bar() else { return -1 };
        let mut buf = [0u16; 512]; let n = crate::GetWindowTextW(b.edit, buf.as_mut_ptr(), 512);
        b.term = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        b.index = 0; b.count = 0;
        if b.term.is_empty() { call!(b.finder, 12, fn()); invalidate(); return 0; }
        let Some(env15) = webview::query_interface(app().env, &IID_ENV15) else { return -1 };
        let mut options = null_mut(); let mut hr = call!(env15, 29, fn(*mut Obj), &mut options); webview::release(env15); // CreateFindOptions
        if hr >= 0 && !options.is_null() {
            call!(options, 4, fn(*const u16), wide(&b.term).as_ptr()); // FindTerm
            call!(options, 8, fn(i32), 1); call!(options, 12, fn(i32), 1); // ShouldHighlightAllMatches, SuppressDefaultFindDialog
            let h = handler(Event::FindStarted, 0); hr = call!(b.finder, 9, fn(Obj, *mut webview::Handler), options, h); webview::release(h as Obj); // Start
        }
        webview::release(options);
        crate::SetTimer(b.window, POLL, 120, null_mut());
        invalidate();
        hr
    }
}
unsafe fn step(next: bool) {
    unsafe {
        let Some(b) = bar() else { return };
        if b.term.is_empty() { return; }
        call!(b.finder, if next { 10 } else { 11 }, fn()); // FindNext / FindPrevious
        crate::SetTimer(b.window, POLL, 120, null_mut());
    }
}
unsafe fn poll() {
    unsafe {
        let Some(b) = bar() else { return };
        let (mut i, mut n) = (0i32, 0i32); call!(b.finder, 3, fn(*mut i32), &mut i); call!(b.finder, 4, fn(*mut i32), &mut n);
        if (i, n) != (b.index, b.count) { b.index = i; b.count = n; invalidate(); }
    }
}
fn label(term: &str, index: i32, count: i32) -> String {
    if term.is_empty() { String::new() } else if count <= 0 { "No results".into() } else { format!("{} of {}", index.clamp(1, count), count) }
}

// ---- Window ----
unsafe fn create() -> bool {
    unsafe {
        let Some(b) = bar() else { return false };
        let cls = wide("RaijinFindBar"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        b.window = crate::CreateWindowExW(0x80, cls.as_ptr(), wide("Find on page").as_ptr(), 0x8000_0000 | 0x0200_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        if b.window.is_null() { return false; }
        b.edit = crate::CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x4000_0000 | 0x1000_0000 | 0x0001_0000 | 0x0080, 0, 0, 1, 1, b.window, EDIT as _, instance, null_mut());
        if b.edit.is_null() { return false; }
        crate::SendMessageW(b.edit, 0x30, app().font as usize, 0); crate::SendMessageW(b.edit, 0x1501, 1, wide("Find on page").as_ptr() as isize);
        crate::SendMessageW(b.edit, 0xC5, 256, 0); // EM_LIMITTEXT
        place();
        crate::popups::round_corners(b.window);
        crate::ShowWindow(b.window, 5); crate::SetFocus(b.edit);
        true
    }
}
unsafe fn place() {
    unsafe {
        let Some(b) = bar() else { return };
        let a = app(); let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let address = crate::address_rect(client.right); let page = crate::page_rect();
        let (w, h) = (px(W), px(H));
        let right = if address.right > address.left { address.right } else { page.right - px(8.0) };
        let mut at = crate::win32::Point { x: (right - w).max(page.left + px(8.0)), y: page.top + px(8.0) };
        crate::ClientToScreen(a.main, &mut at);
        crate::SetWindowPos(b.window, null_mut(), at.x, at.y, w, h, 0x0010 | 0x0004);
        let r = layout();
        crate::SetWindowPos(b.edit, null_mut(), r.edit.left, r.edit.top, r.edit.right - r.edit.left, r.edit.bottom - r.edit.top, 0x0010 | 0x0004);
    }
}
struct Layout { edit: Rect, count: Rect, prev: Rect, next: Rect, close: Rect, icon: Rect }
unsafe fn layout() -> Layout {
    {
        let (w, h) = (px(W), px(H)); let mid = h / 2; let chip = px(15.0);
        let at = |x: i32| Rect { left: x - chip, top: mid - chip, right: x + chip, bottom: mid + chip };
        let close = at(w - px(24.0)); let next = at(w - px(62.0)); let prev = at(w - px(96.0));
        let count = Rect { left: prev.left - px(80.0), top: 0, right: prev.left - px(6.0), bottom: h };
        Layout { icon: Rect { left: px(10.0), top: mid - px(13.0), right: px(36.0), bottom: mid + px(13.0) },
            edit: Rect { left: px(44.0), top: mid - px(10.0), right: count.left - px(6.0), bottom: mid + px(10.0) }, count, prev, next, close }
    }
}
/// The window moved or the tab changed: follow the address bar; another tab closes the bar.
pub unsafe fn relayout() {
    unsafe {
        let Some(b) = bar() else { return };
        let a = app();
        if a.tabs.get(a.active).is_none_or(|t| t.id != b.tab || t.core != b.core) || crate::IsIconic(a.main) != 0 { close(); return; }
        place(); invalidate();
    }
}
unsafe fn invalidate() { unsafe { if let Some(b) = bar() { crate::InvalidateRect(b.window, null(), 0); } } }
unsafe fn glyph(dc: Obj, g: &str, r: &Rect, color: u32) {
    unsafe {
        crate::SetTextColor(dc, color);
        if !crate::icons::draw(dc, g, r) {
            let old = crate::SelectObject(dc, crate::ui::cached_font(px(12.0), 400, "Segoe Fluent Icons"));
            let mut t = *r; crate::DrawTextW(dc, wide(g).as_ptr(), -1, &mut t, 0x1 | 0x4 | 0x20 | 0x800);
            crate::SelectObject(dc, old);
        }
    }
}
unsafe fn paint(dc: Obj) {
    unsafe {
        let Some(b) = bar() else { return };
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(b.window, &mut c);
        let (panel, surface, accent, muted) = (crate::theme::panel(), crate::theme::surface(), crate::theme::accent(), crate::theme::muted());
        let br = crate::CreateSolidBrush(crate::theme::app_bg()); crate::FillRect(dc, &c, br); crate::DeleteObject(br);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: 0, top: 0, right: c.right, bottom: c.bottom }, 14.0 * app().scale, Some(panel), Some((blend(panel, accent, 0.35), app().scale)));
        let l = layout();
        crate::SetBkMode(dc, 1);
        glyph(dc, "\u{E721}", &l.icon, accent);
        let old = crate::SelectObject(dc, app().font);
        let text = label(&b.term, b.index, b.count);
        crate::SetTextColor(dc, if b.count <= 0 && !b.term.is_empty() { blend(muted, 0x7A70F0, 0.6) } else { muted });
        let mut t = l.count; crate::DrawTextW(dc, wide(&text).as_ptr(), -1, &mut t, 0x2 | 0x4 | 0x20 | 0x800);
        crate::SelectObject(dc, old);
        for (r, g, hit, on) in [(l.prev, "\u{E70E}", Hit::Previous, b.count > 0), (l.next, "\u{E70D}", Hit::Next, b.count > 0), (l.close, "\u{E8BB}", Hit::Close, true)] {
            if b.hot == Some(hit) && on { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, (r.bottom - r.top) as f32 / 2.0, Some(blend(surface, accent, 0.2)), None); }
            glyph(dc, g, &r, if on { crate::theme::text() } else { blend(panel, muted, 0.5) });
        }
    }
}
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}
unsafe fn hit(x: i32, y: i32) -> Option<Hit> {
    unsafe { let l = layout(); [(l.prev, Hit::Previous), (l.next, Hit::Next), (l.close, Hit::Close)].into_iter().find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(_, h)| h) }
}
/// Keys in the search box (main message loop): Enter / Shift+Enter, F3, Esc.
pub unsafe fn key_message(msg: &crate::win32::Msg) -> bool {
    unsafe {
        let Some(b) = bar() else { return false };
        if msg.hwnd != b.edit && msg.hwnd != b.window { return false; }
        if msg.message != 0x0100 { return false; }
        let shift = crate::GetKeyState(0x10) < 0;
        match msg.wparam { 0x0D | 0x72 => { step(!shift); true } 0x1B => { close(); true } _ => false }
    }
}
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let mut ps: crate::Paint = std::mem::zeroed(); let dc = crate::BeginPaint(h, &mut ps);
                let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c);
                let mem = crate::CreateCompatibleDC(dc); let bmp = crate::CreateCompatibleBitmap(dc, c.right.max(1), c.bottom.max(1)); let old = crate::SelectObject(mem, bmp);
                paint(mem); crate::BitBlt(dc, 0, 0, c.right, c.bottom, mem, 0, 0, 0x00CC0020);
                crate::SelectObject(mem, old); crate::DeleteObject(bmp); crate::DeleteDC(mem); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0111 if (w & 0xFFFF) == EDIT && (w >> 16) == 0x0300 => { crate::SetTimer(h, TYPE, 150, null_mut()); 0 } // EN_CHANGE: search after a short pause
            0x0113 => { match w { TYPE => { crate::KillTimer(h, TYPE); search(); } POLL => poll(), _ => {} } 0 }
            0x0133 => { crate::SetTextColor(w as Obj, crate::theme::input_text()); crate::SetBkColor(w as Obj, crate::theme::panel()); panel_brush() as isize }
            0x0200 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); let hh = hit(x, y); crate::ui::track_leave(h);
                if let Some(b) = bar() && b.hot != hh { b.hot = hh; invalidate(); } 0 }
            0x02A3 => { if let Some(b) = bar() && b.hot.is_some() { b.hot = None; invalidate(); } 0 } // WM_MOUSELEAVE
            0x0201 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                match hit(x, y) { Some(Hit::Close) => close(), Some(Hit::Next) => step(true), Some(Hit::Previous) => step(false), None => { if let Some(b) = bar() { crate::SetFocus(b.edit); } } } 0 }
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}
static mut PANEL_BRUSH: (Obj, u32) = (null_mut(), 0);
unsafe fn panel_brush() -> Obj {
    unsafe {
        let c = crate::theme::panel(); let b = &mut *(&raw mut PANEL_BRUSH);
        if b.0.is_null() || b.1 != c { if !b.0.is_null() { crate::DeleteObject(b.0); } *b = (crate::CreateSolidBrush(c), c); }
        b.0
    }
}

// ---- Test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        match arg {
            "open" => { open(); }
            "close" => close(),
            "next" => step(true), "previous" => step(false),
            _ => if let Some(t) = arg.strip_prefix("type:") && let Some(b) = bar() { crate::SetWindowTextW(b.edit, wide(t).as_ptr()); crate::KillTimer(b.window, TYPE); search(); },
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        match bar() {
            None => "find=false\n".into(),
            Some(_) => { poll(); let b = bar().unwrap(); format!("find=true;term={};index={};count={};label={};focus={}\n", b.term, b.index, b.count, label(&b.term, b.index, b.count), crate::GetFocus() == b.edit) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_labels() {
        assert_eq!(label("", 0, 0), "");
        assert_eq!(label("x", 0, 0), "No results");
        assert_eq!(label("x", 2, 5), "2 of 5");
        assert_eq!(label("x", 0, 5), "1 of 5");
    }
}
