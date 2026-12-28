//! Raijin's "This connection isn't private" page (owner, 2026-12-08: preview "both" for 0.9.9.17). Raijin already cancels every
//! navigation whose server certificate fails (security::cancel_certificate; there is never a way to continue), but the tab used to
//! stay silently on the previous page. Now the tab shows this native page instead: the Raijin Shield, what happened in plain words,
//! Go back (the previous page is still loaded underneath and simply shows again) and Details (the reason and the blocked address).
//! Nothing is fetched or run; the web view is hidden while the page shows.
use crate::{app, px, wide, Hwnd, Rect, webview::{call, Obj}};
use std::ptr::{null, null_mut};

struct Blocked { tab: u64, url: String, status: i32 }
static mut BLOCKED: Vec<Blocked> = Vec::new();
static mut WINDOW: Hwnd = null_mut();
static mut DETAILS: bool = false;
static mut HOT: Option<Hit> = None;
#[derive(Clone, Copy, PartialEq)]
enum Hit { Back, Details }
fn blocked_list() -> &'static mut Vec<Blocked> { unsafe { &mut *(&raw mut BLOCKED) } }

/// The engine reported a bad certificate for this tab's navigation (already cancelled by the caller).
pub unsafe fn blocked(tab: u64, args: Obj) {
    unsafe {
        let (mut status, mut uri) = (0i32, null_mut::<u16>());
        if !args.is_null() { call!(args, 3, fn(*mut i32), &mut status); call!(args, 4, fn(*mut *mut u16), &mut uri); } // ErrorStatus, RequestUri
        let url = crate::take_string(uri);
        let list = blocked_list(); list.retain(|b| b.tab != tab);
        list.push(Blocked { tab, url, status });
        *(&raw mut DETAILS) = false;
        refresh(Some(tab));
    }
}
/// A new navigation started in the tab (typed address, link, reload): the page goes and the web view shows again.
pub unsafe fn navigating(tab: u64) { unsafe { if blocks(tab) { blocked_list().retain(|b| b.tab != tab); refresh(None); } } }
pub fn tab_closed(tab: u64) { blocked_list().retain(|b| b.tab != tab); }
pub fn blocks(tab: u64) -> bool { blocked_list().iter().any(|b| b.tab == tab) }
/// The blocked address to show in the address bar while this tab shows the page.
pub fn address(tab: u64) -> Option<String> { blocked_list().iter().find(|b| b.tab == tab).map(|b| b.url.clone()) }
fn current() -> Option<&'static Blocked> { let a = app(); let t = a.tabs.get(a.active)?; blocked_list().iter().find(|b| b.tab == t.id) }

unsafe fn go_back() {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(a.active) else { return };
        let id = t.id; blocked_list().retain(|b| b.tab != id);
        refresh(Some(id));
        crate::SetFocus(a.main);
    }
}
// Show or hide the web view and this page for the active tab.
/// `shown` names the tab whose block just started or ended by the person's own action; only then is the address bar rewritten.
unsafe fn refresh(shown: Option<u64>) {
    unsafe {
        let a = app();
        if a.active < a.tabs.len() {
            let t = &a.tabs[a.active];
            crate::set_visible(a.active, !blocks(t.id));
            if shown == Some(t.id) { let url = address(t.id).unwrap_or_else(|| t.url.clone()); crate::SetWindowTextW(a.edit, crate::webview::wide(&url).as_ptr()); // Only runs when the block starts or ends, just after Enter or Go back, so it replaces the bar's text even while the bar has focus
            }
        }
        relayout(); crate::pdf_bar::relayout();
        crate::InvalidateRect(a.main, null(), 0);
    }
}
/// Layout or tab switch: cover the page area while the active tab is blocked.
pub unsafe fn relayout() {
    unsafe {
        let w = *(&raw const WINDOW);
        if current().is_none() { if !w.is_null() { crate::ShowWindow(w, 0); } return; }
        if w.is_null() && !create() { return; }
        let w = *(&raw const WINDOW); let p = crate::page_cover();
        crate::SetWindowPos(w, null_mut(), p.left, p.top, (p.right - p.left).max(1), (p.bottom - p.top).max(1), 0x0040 | 0x0010); // SHOWWINDOW | NOACTIVATE, top of z-order
        crate::InvalidateRect(w, null(), 0);
    }
}
unsafe fn create() -> bool {
    unsafe {
        let cls = wide("RaijinCertificatePage"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        let w = crate::CreateWindowExW(0, cls.as_ptr(), wide("This connection isn't private").as_ptr(), 0x4000_0000 | 0x0400_0000 | 0x0200_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        *(&raw mut WINDOW) = w;
        !w.is_null()
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    rest.split(['/', '?', '#']).next().unwrap_or("").rsplit('@').next().unwrap_or("").to_string()
}
fn reason(status: i32) -> &'static str {
    match status { // COREWEBVIEW2_WEB_ERROR_STATUS
        1 => "The certificate was issued for a different site.",
        2 => "The certificate has expired, or your PC's date is wrong.",
        3 => "The site asked for a certificate that has errors.",
        4 => "The certificate was revoked by whoever issued it.",
        5 => "The certificate isn't valid or isn't signed by anyone Raijin trusts.",
        _ => "The certificate couldn't be verified.",
    }
}
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}
struct Layout { icon: Rect, heading: Rect, body: Rect, reason: Rect, back: Rect, details: Rect, more: Rect }
fn layout(w: i32, h: i32, details: bool) -> Layout {
    let col = px(560.0).min(w - px(48.0)); let left = (w - col) / 2;
    let total = px(96.0 + 24.0 + 36.0 + 12.0 + 66.0 + 8.0 + 24.0 + 28.0 + 40.0) + if details { px(76.0) } else { 0 };
    let mut y = ((h - total) / 2).max(px(24.0));
    let icon = Rect { left: w / 2 - px(48.0), top: y, right: w / 2 + px(48.0), bottom: y + px(96.0) }; y += px(96.0 + 24.0);
    let heading = Rect { left, top: y, right: left + col, bottom: y + px(36.0) }; y += px(36.0 + 12.0);
    let body = Rect { left, top: y, right: left + col, bottom: y + px(66.0) }; y += px(66.0 + 8.0);
    let reason = Rect { left, top: y, right: left + col, bottom: y + px(24.0) }; y += px(24.0 + 28.0);
    let (bw, gap) = (px(124.0), px(12.0));
    let back = Rect { left: w / 2 - bw - gap / 2, top: y, right: w / 2 - gap / 2, bottom: y + px(40.0) };
    let details_r = Rect { left: w / 2 + gap / 2, top: y, right: w / 2 + gap / 2 + bw, bottom: y + px(40.0) }; y += px(40.0 + 20.0);
    let more = Rect { left, top: y, right: left + col, bottom: y + px(56.0) };
    Layout { icon, heading, body, reason, back, details: details_r, more }
}
unsafe fn text(dc: Obj, s: &str, r: Rect, font: Obj, color: u32, flags: u32) {
    unsafe { let old = crate::SelectObject(dc, font); crate::SetTextColor(dc, color); let mut t = r; crate::DrawTextW(dc, wide(s).as_ptr(), -1, &mut t, flags); crate::SelectObject(dc, old); }
}
unsafe fn paint(dc: Obj, c: Rect) {
    unsafe {
        let Some(b) = current() else { return };
        let (bg, panel, accent, muted, fg) = (crate::theme::app_bg(), crate::theme::panel(), crate::theme::accent(), crate::theme::muted(), crate::theme::text());
        let warn = 0x0024A5F5; // amber (COLORREF), the storm-warning colour of the Raijin error page's bolt
        let s = app().scale; let details = *(&raw const DETAILS);
        let br = crate::CreateSolidBrush(bg); crate::FillRect(dc, &c, br); crate::DeleteObject(br);
        let l = layout(c.right, c.bottom, details);
        crate::SetBkMode(dc, 1);
        // Glow disc behind the shield, then the Raijin Shield in amber.
        let g = Rect { left: l.icon.left - px(18.0), top: l.icon.top - px(18.0), right: l.icon.right + px(18.0), bottom: l.icon.bottom + px(18.0) };
        crate::ui::round_rect(dc, &crate::ui::Rect { left: g.left, top: g.top, right: g.right, bottom: g.bottom }, (g.right - g.left) as f32 / 2.0, Some(blend(bg, warn, 0.10)), None);
        crate::SetTextColor(dc, warn);
        if !crate::icons::draw_large(dc, "\u{EA18}", &l.icon, warn, 40) { text(dc, "\u{EA18}", l.icon, crate::ui::cached_font(px(64.0), 400, "Segoe Fluent Icons"), warn, 0x1 | 0x4 | 0x20); }
        let host = host_of(&b.url);
        text(dc, "This connection isn\u{2019}t private", l.heading, crate::ui::cached_font(px(26.0), 700, "Segoe UI"), fg, 0x1 | 0x4 | 0x20 | 0x800);
        let body = format!("{} sent a security certificate Raijin can\u{2019}t trust, so Raijin stopped before anything was sent. Someone could be trying to read or change what you send to this site.", if host.is_empty() { "This site".to_string() } else { host });
        text(dc, &body, l.body, crate::ui::cached_font(px(15.0), 400, "Segoe UI"), muted, 0x1 | 0x10 | 0x800);
        text(dc, reason(b.status), l.reason, crate::ui::cached_font(px(14.0), 600, "Segoe UI"), blend(muted, warn, 0.55), 0x1 | 0x4 | 0x20 | 0x800);
        let hot = *(&raw const HOT);
        let (back_fill, back_text) = (if hot == Some(Hit::Back) { blend(accent, 0xFFFFFF, 0.15) } else { accent }, bg);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: l.back.left, top: l.back.top, right: l.back.right, bottom: l.back.bottom }, (l.back.bottom - l.back.top) as f32 / 2.0, Some(back_fill), None);
        text(dc, "Go back", l.back, crate::ui::cached_font(px(15.0), 600, "Segoe UI"), back_text, 0x1 | 0x4 | 0x20);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: l.details.left, top: l.details.top, right: l.details.right, bottom: l.details.bottom }, (l.details.bottom - l.details.top) as f32 / 2.0,
            Some(if hot == Some(Hit::Details) { blend(bg, accent, 0.15) } else { bg }), Some((accent, s)));
        text(dc, if details { "Hide details" } else { "Details" }, l.details, crate::ui::cached_font(px(15.0), 600, "Segoe UI"), accent, 0x1 | 0x4 | 0x20);
        if details {
            crate::ui::round_rect(dc, &crate::ui::Rect { left: l.more.left, top: l.more.top, right: l.more.right, bottom: l.more.bottom }, 12.0 * s, Some(panel), Some((blend(panel, muted, 0.3), s)));
            let inner = Rect { left: l.more.left + px(14.0), top: l.more.top + px(8.0), right: l.more.right - px(14.0), bottom: l.more.bottom - px(8.0) };
            let msg = format!("Blocked address: {}\nRaijin never lets a page continue with an untrusted certificate.", b.url);
            text(dc, &msg, inner, crate::ui::cached_font(px(13.0), 400, "Segoe UI"), muted, 0x10 | 0x800 | 0x4000);
        }
    }
}
unsafe fn hit(w: Hwnd, x: i32, y: i32) -> Option<Hit> {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(w, &mut c);
        let l = layout(c.right, c.bottom, *(&raw const DETAILS));
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if inside(&l.back) { Some(Hit::Back) } else if inside(&l.details) { Some(Hit::Details) } else { None }
    }
}
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => {
                let mut ps: crate::Paint = std::mem::zeroed(); let dc = crate::BeginPaint(h, &mut ps);
                let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c);
                let mem = crate::CreateCompatibleDC(dc); let bmp = crate::CreateCompatibleBitmap(dc, c.right.max(1), c.bottom.max(1)); let old = crate::SelectObject(mem, bmp);
                paint(mem, c); crate::BitBlt(dc, 0, 0, c.right, c.bottom, mem, 0, 0, 0x00CC0020);
                crate::SelectObject(mem, old); crate::DeleteObject(bmp); crate::DeleteDC(mem); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0200 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); let hh = hit(h, x, y); crate::ui::track_leave(h);
                if *(&raw const HOT) != hh { *(&raw mut HOT) = hh; crate::InvalidateRect(h, null(), 0); } 0 }
            0x02A3 => { if (*(&raw const HOT)).is_some() { *(&raw mut HOT) = None; crate::InvalidateRect(h, null(), 0); } 0 } // WM_MOUSELEAVE
            0x0201 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                match hit(h, x, y) { Some(Hit::Back) => go_back(), Some(Hit::Details) => { *(&raw mut DETAILS) = !*(&raw const DETAILS); crate::InvalidateRect(h, null(), 0); } None => {} } 0 }
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}

// ---- Test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        match arg {
            "back" => go_back(),
            "details" => { *(&raw mut DETAILS) = !*(&raw const DETAILS); let w = *(&raw const WINDOW); if !w.is_null() { crate::InvalidateRect(w, null(), 0); } }
            _ => {}
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        let w = *(&raw const WINDOW);
        let shown = !w.is_null() && crate::IsWindowVisible(w) != 0;
        match current() {
            Some(b) => format!("blocked=true;shown={shown};host={};status={};details={}\n", host_of(&b.url), b.status, *(&raw const DETAILS)),
            None => format!("blocked=false;shown={shown}\n"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosts_and_reasons() {
        assert_eq!(host_of("https://expired.badssl.com/"), "expired.badssl.com");
        assert_eq!(host_of("https://user@site.test:8443/a?b"), "site.test:8443");
        assert!(reason(2).contains("expired"));
        assert!(reason(99).contains("couldn"));
    }
}
