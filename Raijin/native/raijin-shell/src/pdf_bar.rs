//! Raijin's PDF bar (owner, 2026-12-08: preview "both" for 0.9.9.17). The engine's PDF viewer keeps rendering, text selection,
//! links, forms and keyboard shortcuts, but its Edge toolbar is hidden (ICoreWebView2Settings7 HiddenPdfToolbarItems, every item).
//! A rounded Raijin dock floats at the bottom center of a PDF tab instead: the PDF badge and document title, zoom out / level /
//! zoom in, fit (100 %), Find (Raijin's find bar), Print (Raijin's print panel) and Save (the engine's own Save As, which keeps the
//! original file). A tab is a PDF when its top document says `application/pdf` (one tiny script after each completed navigation).
use crate::{app, px, wide, Hwnd, Rect, webview::{self, call, handler, Event, Guid, Obj}};
use std::ptr::{null, null_mut};

const IID_SETTINGS7: Guid = Guid(0x488dc902, 0x35ef, 0x42d2, [0xbc, 0x7d, 0x94, 0xb6, 0x5c, 0x4b, 0xc4, 0x9c]);
const IID_CORE25: Guid = Guid(0xb5a86092, 0xdf50, 0x5b4f, [0xa1, 0x7b, 0x6c, 0x8f, 0x8b, 0x40, 0xb7, 0x71]);
const ALL_ITEMS: i32 = 0x1FFF; // COREWEBVIEW2_PDF_TOOLBAR_ITEMS: save ... more settings
const PROBE: &str = "document.contentType";
const H: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit { ZoomOut, Level, ZoomIn, Fit, Find, Print, Save }
const BUTTONS: [(Hit, &str, &str); 7] = [
    (Hit::ZoomOut, "\u{E921}", "Zoom out"), (Hit::Level, "", "Reset zoom"), (Hit::ZoomIn, "\u{E710}", "Zoom in"), (Hit::Fit, "\u{E740}", "Fit to width"),
    (Hit::Find, "\u{E721}", "Find in document"), (Hit::Print, "\u{E749}", "Print"), (Hit::Save, "\u{E74E}", "Save a copy")];

struct Bar { window: Hwnd, tab: u64, hot: Option<Hit> }
static mut BAR: Option<Bar> = None;
static mut PDF_TABS: Vec<u64> = Vec::new();
static mut LAST_SAVE: i32 = -1;
fn bar() -> Option<&'static mut Bar> { unsafe { (*(&raw mut BAR)).as_mut() } }
fn pdf_tabs() -> &'static mut Vec<u64> { unsafe { &mut *(&raw mut PDF_TABS) } }

/// Every tab: hide the engine's PDF toolbar (Raijin's dock replaces it). False when the runtime lacks the setting.
pub unsafe fn configure(core: Obj) -> bool {
    unsafe {
        let mut settings: Obj = null_mut();
        if call!(core, 3, fn(*mut Obj), &mut settings) < 0 || settings.is_null() { return false; }
        let mut ok = false;
        if let Some(s7) = webview::query_interface(settings, &IID_SETTINGS7) { ok = call!(s7, 34, fn(i32), ALL_ITEMS) >= 0; webview::release(s7); } // put_HiddenPdfToolbarItems
        webview::release(settings);
        ok
    }
}

/// A navigation finished: ask the document whether it is a PDF.
pub unsafe fn probe(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return };
        if t.core.is_null() { return; }
        let h = handler(Event::PdfProbe, t.id);
        call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide(PROBE).as_ptr(), h); // ExecuteScript
        webview::release(h as Obj);
    }
}
pub unsafe fn probed(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let text = if hr < 0 || result.is_null() { String::new() } else {
            let p = result as *const u16; let mut n = 0; while n < 64 && *p.add(n) != 0 { n += 1; }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        };
        let list = pdf_tabs(); let was = list.contains(&tab); list.retain(|t| *t != tab);
        if is_pdf(&text) { list.push(tab); }
        relayout();
        if was || is_pdf(&text) { crate::InvalidateRect(app().main, null(), 0); } // the tab's icon
    }
}
fn is_pdf(answer: &str) -> bool { answer.trim_matches('"').eq_ignore_ascii_case("application/pdf") }
/// The tab shows a PDF: the tab strip draws Raijin's document icon instead of the engine's PDF favicon.
pub fn is_pdf_tab(tab: u64) -> bool { pdf_tabs().contains(&tab) }
pub fn tab_closed(tab: u64) { pdf_tabs().retain(|t| *t != tab); }

fn wanted() -> Option<u64> {
    unsafe {
        let a = app(); let t = a.tabs.get(a.active)?;
        (pdf_tabs().contains(&t.id) && !crate::cert_page::blocks(t.id) && !t.core.is_null() && !t.loading && !t.internal && !t.home && crate::IsIconic(a.main) == 0).then_some(t.id)
    }
}
/// Layout, tab switch, navigation or window move: show the dock on a PDF tab, hide it elsewhere.
pub unsafe fn relayout() {
    unsafe {
        match (wanted(), bar()) {
            (None, Some(_)) => close(),
            (Some(tab), Some(b)) => { b.tab = tab; place(); invalidate(); }
            (Some(tab), None) => { *(&raw mut BAR) = Some(Bar { window: null_mut(), tab, hot: None }); if !create() { close(); } }
            (None, None) => {}
        }
    }
}
unsafe fn close() {
    unsafe { if let Some(b) = (*(&raw mut BAR)).take() && !b.window.is_null() { crate::DestroyWindow(b.window); } }
}

unsafe fn act(hit: Hit) {
    unsafe {
        match hit {
            Hit::ZoomOut => crate::pagetools::zoom(-1),
            Hit::ZoomIn => crate::pagetools::zoom(1),
            Hit::Level | Hit::Fit => crate::pagetools::zoom(0),
            Hit::Find => crate::pagetools::find(),
            Hit::Print => crate::pagetools::print(),
            Hit::Save => save(),
        }
        invalidate();
    }
}
unsafe fn save() {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(a.active) else { return };
        let Some(core25) = webview::query_interface(t.core, &IID_CORE25) else { *(&raw mut LAST_SAVE) = -2; return };
        let h = handler(Event::PdfSaved, t.id);
        let hr = call!(core25, 130, fn(*mut webview::Handler), h); // ShowSaveAsUI: the engine's Save As keeps the original PDF
        webview::release(h as Obj); webview::release(core25);
        if hr < 0 { *(&raw mut LAST_SAVE) = hr; }
    }
}
pub unsafe fn saved(_tab: u64, hr: i32, result: i32) { unsafe { *(&raw mut LAST_SAVE) = if hr < 0 { hr } else { result }; } }

// ---- Window ----
fn width_of(title_w: i32) -> i32 { px(54.0) + title_w + px(14.0) + px(6.0 * 34.0 + 56.0 + 16.0) + px(12.0) }
unsafe fn title() -> String { let a = app(); a.tabs.get(a.active).map(|t| if t.title.trim().is_empty() { "Document".to_string() } else { t.title.clone() }).unwrap_or_default() }
unsafe fn create() -> bool {
    unsafe {
        let Some(b) = bar() else { return false };
        let cls = wide("RaijinPdfBar"); let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        b.window = crate::CreateWindowExW(0x80 | 0x0800_0000, cls.as_ptr(), wide("PDF tools").as_ptr(), 0x8000_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        if b.window.is_null() { return false; }
        place();
        crate::popups::round_corners(b.window);
        crate::ShowWindow(b.window, 4); // SW_SHOWNOACTIVATE: the page keeps keyboard focus
        true
    }
}
struct Layout { badge: Rect, title: Rect, buttons: Vec<(Hit, Rect)>, divider: i32 }
unsafe fn layout(w: i32) -> Layout {
    {
        let h = px(H); let mid = h / 2; let chip = px(15.0);
        // Right to left: Save, Print, Find | Fit, Zoom in, level, Zoom out; the level is wider than a round button.
        let mut right = w - px(12.0);
        let mut buttons = Vec::new();
        for (hit, _, _) in BUTTONS.iter().rev() {
            let width = if *hit == Hit::Level { px(52.0) } else { chip * 2 };
            buttons.push((*hit, Rect { left: right - width, top: mid - chip, right, bottom: mid + chip }));
            right -= width + px(4.0) + if *hit == Hit::Find { px(16.0) } else { 0 };
        }
        buttons.reverse();
        let find_left = buttons.iter().find(|(h, _)| *h == Hit::Find).map(|(_, r)| r.left).unwrap_or(w);
        let first = buttons.first().map(|(_, r)| r.left).unwrap_or(w);
        let badge = Rect { left: px(12.0), top: mid - px(10.0), right: px(46.0), bottom: mid + px(10.0) };
        Layout { badge, title: Rect { left: px(54.0), top: 0, right: first - px(14.0), bottom: h }, buttons, divider: find_left - px(10.0) }
    }
}
unsafe fn place() {
    unsafe {
        let Some(b) = bar() else { return };
        let a = app(); let page = crate::page_rect();
        let dc = crate::CreateCompatibleDC(null_mut()); let old = crate::SelectObject(dc, app().font);
        let t = wide(&title()); let mut r = Rect { left: 0, top: 0, right: px(260.0), bottom: px(20.0) };
        crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x400 | 0x20 | 0x8000); crate::SelectObject(dc, old); crate::DeleteDC(dc);
        let title_w = (r.right - r.left).clamp(px(60.0), px(260.0));
        let w = width_of(title_w).min(page.right - page.left - px(24.0)).max(px(300.0)); let h = px(H);
        let mut at = crate::win32::Point { x: page.left + (page.right - page.left - w) / 2, y: page.bottom - h - px(18.0) };
        crate::ClientToScreen(a.main, &mut at);
        crate::SetWindowPos(b.window, null_mut(), at.x, at.y, w, h, 0x0010 | 0x0004);
    }
}
unsafe fn invalidate() { unsafe { if let Some(b) = bar() { crate::InvalidateRect(b.window, null(), 0); } } }
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}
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
fn zoom_label(z: f64) -> String { format!("{}%", (z * 100.0).round() as i32) }
unsafe fn paint(dc: Obj) {
    unsafe {
        let Some(_) = bar() else { return };
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(bar().unwrap().window, &mut c);
        let (panel, surface, accent, muted, text) = (crate::theme::panel(), crate::theme::surface(), crate::theme::accent(), crate::theme::muted(), crate::theme::text());
        let s = app().scale;
        let br = crate::CreateSolidBrush(crate::theme::app_bg()); crate::FillRect(dc, &c, br); crate::DeleteObject(br);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: 0, top: 0, right: c.right, bottom: c.bottom }, (c.bottom as f32) / 2.0, Some(panel), Some((blend(panel, accent, 0.35), s)));
        let l = layout(c.right);
        crate::SetBkMode(dc, 1);
        // PDF badge
        crate::ui::round_rect(dc, &crate::ui::Rect { left: l.badge.left, top: l.badge.top, right: l.badge.right, bottom: l.badge.bottom }, 8.0 * s, Some(blend(panel, accent, 0.22)), Some((blend(panel, accent, 0.6), s)));
        let old = crate::SelectObject(dc, crate::ui::cached_font(px(10.5), 700, "Segoe UI"));
        crate::SetTextColor(dc, accent); let mut r = l.badge; crate::DrawTextW(dc, wide("PDF").as_ptr(), -1, &mut r, 0x1 | 0x4 | 0x20 | 0x800);
        crate::SelectObject(dc, app().font);
        crate::SetTextColor(dc, text); let mut r = l.title; crate::DrawTextW(dc, wide(&title()).as_ptr(), -1, &mut r, 0x4 | 0x20 | 0x800 | 0x8000);
        // divider between zoom and tools
        let line = Rect { left: l.divider, top: px(12.0), right: l.divider + s.round().max(1.0) as i32, bottom: c.bottom - px(12.0) };
        let lb = crate::CreateSolidBrush(blend(panel, muted, 0.35)); crate::FillRect(dc, &line, lb); crate::DeleteObject(lb);
        let z = crate::pagetools::zoom_of(app().active);
        let hot = bar().and_then(|b| b.hot);
        for (hit, r) in &l.buttons {
            if hot == Some(*hit) { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, (r.bottom - r.top) as f32 / 2.0, Some(blend(surface, accent, 0.2)), None); }
            if *hit == Hit::Level {
                crate::SetTextColor(dc, muted); let mut t = *r; crate::DrawTextW(dc, wide(&zoom_label(z)).as_ptr(), -1, &mut t, 0x1 | 0x4 | 0x20 | 0x800);
            } else if let Some((_, g, _)) = BUTTONS.iter().find(|(h, _, _)| h == hit) { glyph(dc, g, r, text); }
        }
        crate::SelectObject(dc, old);
    }
}
unsafe fn hit(x: i32, y: i32) -> Option<Hit> {
    unsafe {
        let b = bar()?; let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(b.window, &mut c);
        layout(c.right).buttons.into_iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(h, _)| h)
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
            0x0021 => 3, // WM_MOUSEACTIVATE: MA_NOACTIVATE, the page keeps focus
            0x0200 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); let hh = hit(x, y); crate::ui::track_leave(h);
                if let Some(b) = bar() && b.hot != hh { b.hot = hh; invalidate(); } 0 }
            0x02A3 => { if let Some(b) = bar() && b.hot.is_some() { b.hot = None; invalidate(); } 0 }
            0x0201 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); if let Some(hh) = hit(x, y) { act(hh); } 0 }
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}

// ---- Test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        let hit = match arg { "zoom-in" => Hit::ZoomIn, "zoom-out" => Hit::ZoomOut, "fit" => Hit::Fit, "find" => Hit::Find, "print" => Hit::Print, "save" => Hit::Save, _ => return };
        act(hit);
    }
}
pub fn snapshot() -> String {
    unsafe {
        let a = app(); let active = a.tabs.get(a.active).map(|t| t.id).unwrap_or(0);
        let shown = bar().is_some_and(|b| !b.window.is_null() && crate::IsWindowVisible(b.window) != 0);
        format!("pdf={};shown={};zoom={};title={};save={}\n", pdf_tabs().contains(&active), shown, zoom_label(crate::pagetools::zoom_of(a.active)), title(), *(&raw const LAST_SAVE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pdf_answers() {
        assert!(is_pdf("\"application/pdf\""));
        assert!(is_pdf("application/PDF"));
        assert!(!is_pdf("\"text/html\""));
        assert!(!is_pdf(""));
        assert_eq!(zoom_label(1.0), "100%");
        assert_eq!(zoom_label(1.25), "125%");
    }
}
