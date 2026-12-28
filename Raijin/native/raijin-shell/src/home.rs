// The new-tab page, drawn natively (ADR 0055; Next Tech concept K "Bento Home", ADR 0086): a search field with a gradient ring
// above rounded tiles: favourites (top-level bookmarks), protection, tabs open and asleep, recent pages, downloads and spaces.
// Private windows show their own violet page instead and never list history. A new tab has no web view until it is wanted, so
// an idle Raijin runs no renderer, GPU or browser process at all; typing, pasting or clicking in the address bar or this field
// creates the web view in the background. Clickable entries are standard owner-drawn buttons (keyboard and screen readers keep
// working; their text is the accessible name); the tiles themselves are painted with the frame.
use crate::{app, theme, ui, webview::{wide, Rect}, Hwnd};
use std::ptr::null_mut;

pub const FIELD_ID: usize = 2;
static mut FIELD: Hwnd = null_mut();
static mut FONTS: ((f32, bool), [Hwnd; 7]) = ((0.0, false), [null_mut(); 7]); // scale; field, heading, icon, label, body, big, emblem
static mut BRUSH: (u32, Hwnd) = (u32::MAX, null_mut());

// Entry buttons: favourites, recent pages, downloads, and the protection tile's settings link.
const FAV: usize = 0x7100; const FAVS: usize = 6;
const RECENT: usize = 0x7110; const RECENTS: usize = 6;
const DOWN: usize = 0x7120; const DOWNS: usize = 4; // As many of each as their tile has room for
const PRIVACY: usize = 0x7130;
#[derive(Clone)] enum Action { Open(String), Downloads(u64), Privacy }
struct Entry { id: usize, window: Hwnd, text: String, detail: String, action: Action, colour: u32, rect: Rect, hot: f32, target: f32, tick: u64 }
// Hover (Next Tech motion): the entry's highlight fades in and out over 120 ms. Frames run only while a highlight is changing;
// with Windows animations off (crate::motion::enabled) it switches at once.
const HOVER_MS: f32 = 120.0;
static mut OLD_PROC: isize = 0;
#[repr(C)] struct TrackMouse { size: u32, flags: u32, window: Hwnd, hover: u32 }
#[link(name = "user32")] unsafe extern "system" {
    fn SetWindowLongPtrW(h: Hwnd, i: i32, v: isize) -> isize; fn CallWindowProcW(prev: isize, h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn TrackMouseEvent(t: *mut TrackMouse) -> i32;
}
unsafe fn animate(e: &mut Entry) {
    unsafe {
        if !crate::motion::enabled() { e.hot = e.target; crate::InvalidateRect(e.window, std::ptr::null(), 0); return; }
        e.tick = crate::motion::now(); crate::motion::count_start(); crate::vsync::run(crate::vsync::HOME, hover_step);
    }
}
unsafe fn hover_step() -> bool {
    unsafe {
        let now = crate::motion::now(); let mut busy = false;
        for e in entries().iter_mut().filter(|e| e.hot != e.target) {
            let step = now.saturating_sub(e.tick) as f32 / HOVER_MS; e.tick = now; crate::motion::count_frame();
            e.hot = if e.target > e.hot { (e.hot + step).min(e.target) } else { (e.hot - step).max(e.target) };
            crate::InvalidateRect(e.window, std::ptr::null(), 0); busy |= e.hot != e.target;
        }
        busy
    }
}
unsafe extern "system" fn entry_proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x0200 => if let Some(e) = entries().iter_mut().find(|e| e.window == h) && e.target < 1.0 { // WM_MOUSEMOVE: the pointer arrived
                e.target = 1.0; let mut t = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32, flags: 2, window: h, hover: 0 }; TrackMouseEvent(&mut t); animate(e);
            },
            0x02A3 => if let Some(e) = entries().iter_mut().find(|e| e.window == h) { e.target = 0.0; animate(e); }, // WM_MOUSELEAVE
            0x0020 => { crate::SetCursor(crate::LoadCursorW(null_mut(), 32649)); return 1; } // WM_SETCURSOR: the hand over an entry
            _ => {}
        }
        CallWindowProcW(OLD_PROC, h, m, w, l)
    }
}
static mut ENTRIES: Vec<Entry> = Vec::new();
fn entries() -> &'static mut Vec<Entry> { unsafe { &mut *(&raw mut ENTRIES) } }

pub fn field() -> Hwnd { unsafe { FIELD } }
// The active tab shows this page: a web tab that has not been asked to go anywhere yet.
pub fn shown() -> bool { let a = app(); a.tabs.get(a.active).is_some_and(|t| t.home && !t.internal) }
pub fn owns(id: usize) -> bool { entries().iter().any(|e| e.id == id) }

pub unsafe fn create(parent: Hwnd) {
    unsafe {
        let module = crate::GetModuleHandleW(std::ptr::null());
        FIELD = crate::CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x4001_0080, 0, 0, 1, 1, parent, FIELD_ID as *mut _, module, null_mut()); // WS_CHILD|WS_TABSTOP|ES_AUTOHSCROLL, hidden
        crate::SendMessageW(FIELD, 0x1501, 1, wide(crate::addressbar::SEARCH_CUE).as_ptr() as isize); // EM_SETCUEBANNER (Common Controls 6)
        crate::ui::readable_cue(FIELD);
        let add = |id: usize| { let w = crate::CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("").as_ptr(), 0x4401_000B, 0, 0, 1, 1, parent, id as *mut _, module, null_mut()); // WS_CHILD|WS_CLIPSIBLINGS|WS_TABSTOP|BS_OWNERDRAW, hidden
            OLD_PROC = SetWindowLongPtrW(w, -4, entry_proc as *const () as isize); // GWLP_WNDPROC: hover tracking; everything else goes to the button
            entries().push(Entry { id, window: w, text: String::new(), detail: String::new(), action: Action::Downloads(0), colour: 0, rect: Rect { left: 0, top: 0, right: 0, bottom: 0 }, hot: 0.0, target: 0.0, tick: 0 }); };
        for i in 0..FAVS { add(FAV + i); } for i in 0..RECENTS { add(RECENT + i); } for i in 0..DOWNS { add(DOWN + i); } add(PRIVACY);
    }
}
unsafe fn fonts() -> [Hwnd; 7] {
    unsafe {
        let s = app().scale;
        let key = (s, theme::dark()); if FONTS.0 != key {
            for f in FONTS.1 { if !f.is_null() { crate::DeleteObject(f); } }
            let font = |size: f32, weight: i32, face: &str| crate::CreateFontW(-((size * s).round() as i32), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, crate::ui::font_quality(face), 0, wide(face).as_ptr());
            FONTS = (key, [font(16.0, 400, "Segoe UI Variable Text"), font(30.0, 600, "Segoe UI Variable Display"), font(18.0, 400, "Segoe Fluent Icons"),
                font(11.0, 700, "Segoe UI"), font(13.5, 400, "Segoe UI Variable Text"), font(26.0, 700, "Segoe UI Variable Display"), font(36.0, 400, "Segoe Fluent Icons")]);
            crate::SendMessageW(FIELD, 0x30, FONTS.1[0] as usize, 1);
            for e in entries() { crate::SendMessageW(e.window, 0x30, FONTS.1[4] as usize, 0); }
        }
        FONTS.1
    }
}
// The field's background (WM_CTLCOLOREDIT), following the theme.
pub unsafe fn brush() -> Hwnd { unsafe { let c = theme::surface(); if BRUSH.0 != c { if !BRUSH.1.is_null() { crate::DeleteObject(BRUSH.1); } BRUSH = (c, crate::CreateSolidBrush(c)); } BRUSH.1 } }

// Layout in the page area, in DIPs: the 56 px search ring, then two rows of tiles on a four-column grid (normal windows), or the
// private page's block. Tiles that do not fit the height are left out.
struct Geometry { ring: Rect, field: Rect, icon: Rect, edit: Rect, tiles: Vec<(Tile, Rect)>, private: Rect }
#[derive(Clone, Copy, PartialEq)] enum Tile { Favourites, Protection, Tabs, Recent, Downloads, Spaces }
fn geometry(page: &Rect) -> Geometry {
    let s = app().scale; let d = |v: f32| (v * s).round() as i32;
    let (w, h) = (page.right - page.left, page.bottom - page.top);
    let cx = page.left + w / 2;
    let width = d(1040.0).min(w - d(96.0)).max(d(200.0));
    let left = cx - width / 2;
    let private = app().preferences.private;
    let block = d(262.0);
    // Cards appear once they have something to show (2026-12-01 review): a fresh profile gets the search field, Protection and Tabs.
    let a = app();
    let row1 = [(Tile::Favourites, 2, favourites_shown()), (Tile::Protection, 1, true), (Tile::Tabs, 1, true)];
    let row2 = [(Tile::Recent, 2, !a.history.entries.is_empty()), (Tile::Downloads, 1, crate::downloads::any()), (Tile::Spaces, 1, !a.spaces.is_empty())];
    let second = !private && row2.iter().any(|t| t.2);
    let content = if second { d(456.0) } else { d(230.0) };
    let top = if private { page.top + ((h - block - d(56.0) - d(36.0)) / 2).max(d(24.0)) } else { page.top + (((h - content) as f32 * 0.42) as i32).max(d(16.0)) }; // a little above the middle, like the private page
    let private_block = Rect { left, top, right: left + width, bottom: top + block };
    let ring_top = if private { private_block.bottom + d(14.0) } else { top };
    let rw = if private { d(640.0).min(width) } else { width };
    let ring = Rect { left: cx - rw / 2, top: ring_top, right: cx - rw / 2 + rw, bottom: ring_top + d(56.0) };
    let field = Rect { left: ring.left + d(2.0), top: ring.top + d(2.0), right: ring.right - d(2.0), bottom: ring.bottom - d(2.0) };
    let icon = Rect { left: field.left + d(22.0), top: field.top, right: field.left + d(40.0), bottom: field.bottom };
    let line = d(24.0);
    let edit = Rect { left: icon.right + d(14.0), top: field.top + (field.bottom - field.top - line) / 2, right: field.right - d(28.0), bottom: field.top + (field.bottom - field.top - line) / 2 + line };
    let mut tiles = Vec::new();
    if !private {
        // A four-column grid when every card shows; with fewer, the cards in a row share its width in the same proportions.
        let gap = d(16.0);
        let mut lay = |row: &[(Tile, i32, bool)], top: i32, height: i32| {
            let units: i32 = row.iter().filter(|t| t.2).map(|t| t.1).sum(); if units == 0 { return; }
            let col = (width - (units - 1) * gap) / units; let mut x = left;
            for &(k, span, on) in row { if !on { continue; } let w = span * col + (span - 1) * gap; tiles.push((k, Rect { left: x, top, right: x + w, bottom: top + height })); x += w + gap; }
        };
        let r1 = ring.bottom + d(24.0); let r2 = r1 + d(150.0) + gap;
        if r1 + d(150.0) <= page.bottom - d(12.0) { lay(&row1, r1, d(150.0)); }
        let h2 = d(210.0).min(page.bottom - d(12.0) - r2); // Shorter windows get a shorter second row, not a missing one
        if second && h2 >= d(110.0) { lay(&row2, r2, h2); }
    }
    Geometry { ring, field, icon, edit, tiles, private: private_block }
}
fn favourites_shown() -> bool { app().bookmarks.entries.iter().any(|b| b.folder.trim().is_empty() && crate::bookmarks::web(&b.url)) }
fn tile(g: &Geometry, t: Tile) -> Option<Rect> { g.tiles.iter().find(|(k, _)| *k == t).map(|(_, r)| *r) }
// Letter tiles keep the earlier six tile colours (a dark letter stays readable on each); Kumo colours changed separately.
const TILES: [u32; 6] = [0x3B8EEA, 0x00B884, 0xF0E442, 0xE69F00, 0xE5622B, 0xE07BB5];
fn letter_colour(key: &str) -> u32 { let h = key.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32); crate::rgb(TILES[(h % TILES.len() as u32) as usize]) }
fn host(url: &str) -> String { url.split("://").nth(1).unwrap_or(url).split(['/', '?', '#']).next().unwrap_or("").trim_start_matches("www.").to_string() }

// Shows the field and the entry buttons over the page when this page is active, hides them otherwise; entries follow the data.
pub unsafe fn place(page: Rect) {
    unsafe {
        if FIELD.is_null() { return; }
        let hide_all = || { for e in entries() { if crate::IsWindowVisible(e.window) != 0 { crate::ShowWindow(e.window, 0); } } };
        if !shown() { if crate::IsWindowVisible(FIELD) != 0 { crate::ShowWindow(FIELD, 0); } hide_all(); return; }
        let _ = fonts(); let g = geometry(&page); let e = g.edit;
        crate::MoveWindow(FIELD, e.left, e.top, e.right - e.left, e.bottom - e.top, 1);
        crate::ShowWindow(FIELD, 5);
        let s = app().scale; let d = |v: f32| (v * s).round() as i32;
        let a = app();
        // What each button shows now: (id, text, detail, action, rect).
        let mut want: Vec<(usize, String, String, Action, u32, Rect)> = Vec::new();
        if let Some(r) = tile(&g, Tile::Favourites) {
            let w = d(76.0); let fit = ((r.right - r.left - d(18.0)) / w).clamp(1, FAVS as i32) as usize;
            let favs: Vec<_> = a.bookmarks.entries.iter().filter(|b| b.folder.trim().is_empty() && crate::bookmarks::web(&b.url)).take(fit).collect(); // Each badge sits in a 76 DIP cell; the first badge lines up with the tile heading (18 DIP in)
            for (i, b) in favs.iter().enumerate() {
                let x = r.left + d(18.0) - (w - d(44.0)) / 2 + i as i32 * w;
                want.push((FAV + i, crate::bookmarks::short_title(&if b.title.trim().is_empty() { host(&b.url) } else { b.title.clone() }), host(&b.url), Action::Open(b.url.clone()), letter_colour(&b.url), Rect { left: x, top: r.top + d(42.0), right: x + w, bottom: r.bottom - d(12.0) }));
            }
        }
        if let Some(r) = tile(&g, Tile::Protection) {
            want.push((PRIVACY, "Privacy settings".into(), String::new(), Action::Privacy, 0, Rect { left: r.left + d(12.0), top: r.bottom - d(42.0), right: r.right - d(12.0), bottom: r.bottom - d(10.0) }));
        }
        if let Some(r) = tile(&g, Tile::Recent) {
            let fit = ((r.bottom - d(10.0) - r.top - d(42.0)) / d(32.0)).clamp(0, RECENTS as i32) as usize;
            for (i, (url, label)) in crate::pagetools::recent_history().into_iter().take(fit).enumerate() {
                let y = r.top + d(42.0) + i as i32 * d(32.0);
                want.push((RECENT + i, label, host(&url), Action::Open(url.clone()), letter_colour(&url), Rect { left: r.left + d(10.0), top: y, right: r.right - d(10.0), bottom: y + d(30.0) }));
            }
        }
        if let Some(r) = tile(&g, Tile::Downloads) {
            let fit = ((r.bottom - d(8.0) - r.top - d(42.0)) / d(48.0)).clamp(0, DOWNS as i32) as usize;
            for (i, (id, name, _, status)) in crate::downloads::entries().into_iter().take(fit).enumerate() {
                let y = r.top + d(42.0) + i as i32 * d(48.0);
                want.push((DOWN + i, name, status, Action::Downloads(id), 0, Rect { left: r.left + d(10.0), top: y, right: r.right - d(10.0), bottom: y + d(46.0) })); // room for a progress line under the status
            }
        }
        for e in entries() {
            match want.iter().find(|w| w.0 == e.id) {
                Some((_, text, detail, action, colour, r)) => {
                    if e.text != *text { crate::SetWindowTextW(e.window, wide(text).as_ptr()); }
                    let changed = e.text != *text || e.detail != *detail || e.colour != *colour;
                    e.text = text.clone(); e.detail = detail.clone(); e.action = action.clone(); e.colour = *colour;
                    let moved = (e.rect.left, e.rect.top, e.rect.right, e.rect.bottom) != (r.left, r.top, r.right, r.bottom);
                    if moved {
                        // Repaint the row at its new width when another card appears. Copying its old pixels can leave text
                        // in the position formerly occupied by a different row.
                        crate::SetWindowPos(e.window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, 0x0114); // NOCOPYBITS|NOACTIVATE|NOZORDER
                        e.rect = *r;
                    }
                    if crate::IsWindowVisible(e.window) == 0 { crate::ShowWindow(e.window, 5); } else if changed && !moved { crate::InvalidateRect(e.window, std::ptr::null(), 0); }
                }
                None => if crate::IsWindowVisible(e.window) != 0 { crate::ShowWindow(e.window, 0); e.hot = 0.0; e.target = 0.0; },
            }
        }
    }
}
// A button was pressed: open its page in this tab, show the downloads panel, or open privacy settings.
pub unsafe fn command(id: usize) {
    unsafe {
        let Some(action) = entries().iter().find(|e| e.id == id).map(|e| e.action.clone()) else { return };
        match action { Action::Open(url) => crate::navigate(app().active, &url), Action::Downloads(_) => crate::downloads::show(true), Action::Privacy => crate::settings::show_privacy() }
    }
}

unsafe fn put(dc: Hwnd, text: &str, r: Rect, font: Hwnd, colour: u32, flags: u32) { unsafe { crate::SelectObject(dc, font); crate::SetTextColor(dc, colour); let mut r = r; let t = wide(text); crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, flags); } }
const LEFT: u32 = 0x8824; // DT_LEFT|DT_VCENTER|DT_SINGLELINE|DT_END_ELLIPSIS|DT_NOPREFIX
const CENTER: u32 = 0x8825;
const GLYPH: u32 = 0x0925; // Icons: centred without clipping or an ellipsis (at 125 % the search icon was wider than its box and became half an icon and dots)

pub unsafe fn paint(dc: Hwnd, page: Rect) {
    unsafe {
        let s = app().scale; let d = |v: f32| (v * s).round() as i32; let g = geometry(&page); let [_, heading, icons, label, body, big, emblem] = fonts();
        // The fill follows the frame's rounded corners, and the frame line goes over its hard edge; the glows below still reach the toolbar.
        let framed = !crate::fullscreen::active(); let saved = crate::SaveDC(dc); if framed { ui::clip_round(dc, &page, 12.0 * s); }
        let bg = crate::CreateSolidBrush(theme::app_bg()); crate::FillRect(dc, &page, bg); crate::DeleteObject(bg); crate::RestoreDC(dc, saved);
        if framed { ui::round_rect(dc, &ui::Rect { left: page.left - 1, top: page.top - 1, right: page.right + 1, bottom: page.bottom + 1 }, 12.0 * s, None, Some((theme::line(), 1.0))); }
        crate::SetBkMode(dc, 1);
        let a = app();
        if a.preferences.private {
            // Private Storm (concept V): a violet emblem, what the window keeps, and three plain facts.
            let p = g.private; let cx = (p.left + p.right) / 2;
            ui::glow(dc, cx as f32, (p.top + d(52.0)) as f32, 80.0 * s, theme::accent(), 0.22);
            ui::round_rect(dc, &ui::Rect { left: cx - d(44.0), top: p.top + d(8.0), right: cx + d(44.0), bottom: p.top + d(96.0) }, 28.0 * s, Some(theme::selected()), Some((theme::accent(), 1.0)));
            put(dc, "\u{E72E}", Rect { left: cx - d(44.0), top: p.top + d(8.0), right: cx + d(44.0), bottom: p.top + d(96.0) }, emblem, theme::accent(), GLYPH);
            put(dc, "Private window", Rect { left: p.left, top: p.top + d(114.0), right: p.right, bottom: p.top + d(160.0) }, heading, theme::text(), CENTER);
            put(dc, "Raijin doesn't keep this window's history, cookies or site data after you close it.", Rect { left: p.left, top: p.top + d(164.0), right: p.right, bottom: p.top + d(192.0) }, body, theme::muted(), CENTER);
            let chips = ["Strict tracking protection", "Separate from normal windows", "No history saved"];
            crate::SelectObject(dc, body);
            let widths: Vec<i32> = chips.iter().map(|c| { let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; let t = wide(c); crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x0C20); r.right + d(30.0) }).collect(); // DT_CALCRECT
            let total: i32 = widths.iter().sum::<i32>() + d(10.0) * (chips.len() as i32 - 1);
            let mut x = cx - total / 2; let y = p.top + d(214.0);
            for (c, w) in chips.iter().zip(widths) {
                ui::round_rect(dc, &ui::Rect { left: x, top: y, right: x + w, bottom: y + d(34.0) }, 17.0 * s, Some(theme::highlight()), Some((crate::mix_color(theme::highlight(), theme::accent(), 0.5), 1.0)));
                put(dc, c, Rect { left: x, top: y, right: x + w, bottom: y + d(34.0) }, body, theme::text(), CENTER); x += w + d(10.0);
            }
        }
        // Raijin's lightning glow in every theme's own accent: soft brand glows in two corners (as on the welcome screen) and an
        // oval glow behind the search field. Painted once with the page (no animation, nothing running afterwards).
        if !a.preferences.private {
            // Light pages: a deep accent at low strength turns grey on white, so they glow in the accent's own hue at full brightness.
            let vivid = |c: u32| { let m = (c & 255).max(c >> 8 & 255).max(c >> 16 & 255).max(1); let f = |v: u32| (v * 255 / m).min(255); f(c & 255) | f(c >> 8 & 255) << 8 | f(c >> 16 & 255) << 16 };
            let (glow, peak) = if theme::dark() { (theme::accent(), 1.0) } else { (vivid(theme::accent()), 1.2) };
            ui::glow_exact(dc, page.left as f32 + d(40.0) as f32, page.top as f32, d(320.0) as f32, glow, 0.10 * peak);
            ui::glow_exact(dc, page.right as f32 - d(40.0) as f32, page.bottom as f32, d(280.0) as f32, glow, 0.06 * peak);
            let (fx, fy, fw, fh) = ((g.ring.left + g.ring.right) as f32 / 2.0, (g.ring.top + g.ring.bottom) as f32 / 2.0, (g.ring.right - g.ring.left) as f32, (g.ring.bottom - g.ring.top) as f32);
            ui::glow_oval(dc, fx, fy, fw * 0.62, fh * 2.4, glow, 0.20 * peak);
        }
        // The search field: a quiet gradient ring (cyan to violet in Charge; each other theme runs its accent into its fill).
        let argb = |c: u32, a: u32| a << 24 | (c & 255) << 16 | (c >> 8 & 255) << 8 | (c >> 16 & 255); // COLORREF to 0xAARRGGBB
        let (from, to) = (theme::accent(), if theme::current() == 0 && !a.preferences.private { crate::rgb(0xA78BFA) } else { theme::fill() });
        ui::round_rect_gradient(dc, &ui::Rect { left: g.ring.left, top: g.ring.top, right: g.ring.right, bottom: g.ring.bottom }, 28.0 * s, argb(from, 0x66), argb(to, 0x66));
        ui::round_rect(dc, &ui::Rect { left: g.field.left, top: g.field.top, right: g.field.right, bottom: g.field.bottom }, 26.0 * s, Some(theme::surface()), None);
        put(dc, "\u{E721}", g.icon, icons, theme::accent(), GLYPH);
        // Tiles.
        for (k, r) in &g.tiles {
            ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 20.0 * s, Some(theme::surface()), Some((theme::line(), 1.0)));
            let head = Rect { left: r.left + d(18.0), top: r.top + d(12.0), right: r.right - d(18.0), bottom: r.top + d(34.0) };
            let title = match k { Tile::Favourites => "BOOKMARKS", Tile::Protection => "PROTECTION", Tile::Tabs => "TABS", Tile::Recent => "CONTINUE WHERE YOU LEFT OFF", Tile::Downloads => "DOWNLOADS", Tile::Spaces => "KUMOS" };
            put(dc, title, head, label, theme::muted(), LEFT);
            let note = |text: &str| put(dc, text, Rect { left: r.left + d(18.0), top: r.top + d(40.0), right: r.right - d(18.0), bottom: r.top + d(66.0) }, body, theme::muted(), LEFT);
            match k {
                Tile::Favourites => if !a.bookmarks.entries.iter().any(|b| b.folder.trim().is_empty() && crate::bookmarks::web(&b.url)) { note("Star a page to keep it here."); },
                Tile::Protection => {
                    put(dc, "\u{E83D}", Rect { left: r.left + d(18.0), top: r.top + d(40.0), right: r.left + d(46.0), bottom: r.top + d(76.0) }, icons, theme::accent(), GLYPH);
                    put(dc, if a.preferences.strict { "Strict" } else { "Balanced" }, Rect { left: r.left + d(50.0), top: r.top + d(38.0), right: r.right - d(12.0), bottom: r.top + d(78.0) }, big, theme::text(), LEFT);
                    put(dc, if a.preferences.strict || r.right - r.left < d(230.0) { "Ads and trackers blocked" } else { "Ads and known trackers blocked" }, Rect { left: r.left + d(18.0), top: r.top + d(80.0), right: r.right - d(12.0), bottom: r.top + d(102.0) }, body, theme::muted(), LEFT);
                }
                Tile::Tabs => {
                    let open = a.tabs.len(); let asleep = a.tabs.iter().filter(|t| t.sleeping).count();
                    put(dc, &open.to_string(), Rect { left: r.left + d(18.0), top: r.top + d(38.0), right: r.right - d(12.0), bottom: r.top + d(80.0) }, big, theme::text(), LEFT);
                    put(dc, &format!("open \u{00B7} {asleep} asleep"), Rect { left: r.left + d(18.0), top: r.top + d(80.0), right: r.right - d(12.0), bottom: r.top + d(102.0) }, body, theme::muted(), LEFT);
                }
                Tile::Recent => if a.preferences.private || a.history.entries.is_empty() { note("Pages you visit appear here."); }, // no copies just to test for nothing
                Tile::Downloads => if !crate::downloads::any() { note("No downloads yet."); },
                Tile::Spaces => {
                    if a.spaces.is_empty() { note("Group tabs into a Kumo with the Kumo button."); }
                    let fit = ((r.bottom - d(10.0) - r.top - d(42.0)) / d(30.0)).max(1) as usize;
                    let shown = if a.spaces.len() > fit { fit - 1 } else { a.spaces.len() };
                    if a.spaces.len() > shown { put(dc, &format!("+{} more", a.spaces.len() - shown), Rect { left: r.left + d(18.0), top: r.top + d(42.0) + shown as i32 * d(30.0), right: r.right - d(18.0), bottom: r.top + d(72.0) + shown as i32 * d(30.0) }, body, theme::muted(), LEFT); }
                    for (i, sp) in a.spaces.iter().take(shown).enumerate() {
                        let y = r.top + d(42.0) + i as i32 * d(30.0);
                        let c = crate::kumo::shown(sp.color);
                        ui::ellipse(dc, (r.left + d(18.0)) as f32, (y + d(10.0)) as f32, 10.0 * s, 10.0 * s, c);
                        put(dc, &sp.name, Rect { left: r.left + d(36.0), top: y, right: r.right - d(44.0), bottom: y + d(30.0) }, body, theme::text(), LEFT);
                        put(dc, &crate::kumo::count(sp.id).to_string(), Rect { left: r.right - d(44.0), top: y, right: r.right - d(18.0), bottom: y + d(30.0) }, body, theme::muted(), 0x8826);
                    }
                }
            }
        }
    }
}
// WM_DRAWITEM for an entry button: a letter badge or file glyph, its text and a muted detail; focus and press show a rounded highlight.
#[repr(C)] struct DrawItem { kind: u32, id: u32, item: u32, action: u32, state: u32, window: Hwnd, dc: Hwnd, rect: Rect, data: usize }
pub unsafe fn draw_item(l: isize) {
    unsafe {
        let di = &*(l as *const DrawItem);
        let Some(e) = entries().iter().find(|e| e.id == di.id as usize) else { return };
        let [_, _, icons, _, body, _, _] = fonts(); let s = app().scale; let d = |v: f32| (v * s).round() as i32;
        let r = di.rect; let dc = di.dc;
        let saved = crate::SaveDC(dc);
        if saved == 0 { return; }
        crate::IntersectClipRect(dc, r.left, r.top, r.right, r.bottom);
        let bg = crate::CreateSolidBrush(theme::surface()); crate::FillRect(dc, &r, bg); crate::DeleteObject(bg);
        crate::SetBkMode(dc, 1);
        let pressed = di.state & 0x1 != 0; let keyboard = di.state & 0x10 != 0 && di.state & 0x200 == 0; // ODS_SELECTED; ODS_FOCUS without ODS_NOFOCUSRECT
        let k = if pressed { 1.0 } else { e.hot };
        if k > 0.01 || keyboard { ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 12.0 * s, Some(crate::mix_color(theme::surface(), if pressed { theme::pressed() } else { theme::hover() }, k)), if keyboard { Some((theme::accent(), 1.0)) } else { None }); }
        match e.id {
            id if (FAV..FAV + FAVS).contains(&id) => {
                let cx = (r.left + r.right) / 2; let side = d(44.0);
                ui::round_rect(dc, &ui::Rect { left: cx - side / 2, top: r.top + d(6.0), right: cx + side / 2, bottom: r.top + d(6.0) + side }, 15.0 * s, Some(e.colour), None);
                let first: String = e.text.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "\u{2022}".into());
                put(dc, &first, Rect { left: cx - side / 2, top: r.top + d(6.0), right: cx + side / 2, bottom: r.top + d(6.0) + side }, body, crate::rgb(0x0D1118), CENTER);
                put(dc, &e.text, Rect { left: r.left + d(2.0), top: r.top + d(54.0), right: r.right - d(2.0), bottom: r.top + d(76.0) }, body, theme::text(), CENTER);
            }
            id if (RECENT..RECENT + RECENTS).contains(&id) => {
                ui::ellipse(dc, (r.left + d(8.0)) as f32, ((r.top + r.bottom) / 2 - d(5.0)) as f32, 10.0 * s, 10.0 * s, e.colour);
                let left = r.left + d(26.0);
                let right = r.right - d(10.0);
                let width = right - left;
                let mut title_right = right;
                if width >= d(140.0) {
                    let detail_left = right - (width * 2 / 5).min(d(160.0));
                    put(dc, &e.detail, Rect { left: detail_left, top: r.top, right, bottom: r.bottom }, body, theme::muted(), 0x8826);
                    title_right = detail_left - d(8.0);
                }
                put(dc, &e.text, Rect { left, top: r.top, right: title_right, bottom: r.bottom }, body, theme::text(), LEFT);
            }
            id if (DOWN..DOWN + DOWNS).contains(&id) => {
                put(dc, "\u{E8A5}", Rect { left: r.left + d(8.0), top: r.top, right: r.left + d(26.0), bottom: r.bottom }, icons, theme::muted(), 0x0924); // left edge on the tile's content line
                put(dc, &e.text, Rect { left: r.left + d(32.0), top: r.top + d(3.0), right: r.right - d(6.0), bottom: r.top + d(23.0) }, body, theme::text(), LEFT);
                if let Action::Downloads(id) = e.action && let Some((f, paused)) = crate::downloads::fraction(id) { // A running transfer: a thin progress line under its name
                    let bar = Rect { left: r.left + d(32.0), top: r.bottom - d(4.0), right: r.right - d(8.0), bottom: r.bottom - d(1.0) };
                    ui::round_rect(dc, &ui::Rect { left: bar.left, top: bar.top, right: bar.right, bottom: bar.bottom }, 1.5 * s, Some(theme::hover()), None);
                    let fill = bar.left + ((bar.right - bar.left) as f32 * f.clamp(0.0, 1.0)) as i32;
                    if fill > bar.left + d(3.0) { ui::round_rect(dc, &ui::Rect { left: bar.left, top: bar.top, right: fill, bottom: bar.bottom }, 1.5 * s, Some(if paused { theme::muted() } else { theme::accent() }), None); }
                }
                put(dc, &e.detail, Rect { left: r.left + d(32.0), top: r.top + d(21.0), right: r.right - d(6.0), bottom: r.top + d(40.0) }, body, theme::muted(), LEFT);
            }
            _ => {
                put(dc, &e.text, Rect { left: r.left + d(6.0), top: r.top, right: r.right - d(26.0), bottom: r.bottom }, body, theme::accent(), LEFT);
                put(dc, "\u{E76C}", Rect { left: r.right - d(26.0), top: r.top, right: r.right - d(6.0), bottom: r.bottom }, icons, theme::accent(), CENTER);
            }
        }
        crate::RestoreDC(dc, saved);
    }
}
/// The data behind the tiles changed (history, bookmarks, downloads): while this page shows, its entries and tiles follow at once.
// Only the entries that changed repaint (a running download updates about four times a second); the page itself repaints only
// when a tile's painted content changes (its "nothing here yet" note, the tab counts or the spaces list).
static mut PAINTED: u64 = 0;
fn painted_key() -> u64 {
    let a = app(); let mut h: u64 = 1469598103934665603; let mut mix = |v: u64| { h = (h ^ v).wrapping_mul(1099511628211); };
    mix(favourites_shown() as u64); mix((a.preferences.private || a.history.entries.is_empty()) as u64); mix(crate::downloads::any() as u64);
    mix(a.tabs.len() as u64); mix(a.tabs.iter().filter(|t| t.sleeping).count() as u64); mix(a.preferences.strict as u64);
    for s in &a.spaces { mix(s.id); mix(s.color as u64); mix(crate::kumo::count(s.id) as u64); for b in s.name.bytes() { mix(b as u64); } }
    h
}
pub unsafe fn data_changed() { unsafe { if FIELD.is_null() || !shown() { return; } place(crate::page_rect()); let k = painted_key(); if k != PAINTED { PAINTED = k; crate::InvalidateRect(app().main, &crate::page_rect(), 0); } } }
/// The theme changed: owner-drawn entries and the field repaint in the new colours (the frame clips its children).
pub unsafe fn retheme() { unsafe { for e in entries() { crate::InvalidateRect(e.window, std::ptr::null(), 1); } if !FIELD.is_null() { crate::InvalidateRect(FIELD, std::ptr::null(), 1); } } }
/// The search field or one of the entries has keyboard focus on a shown new-tab page.
pub fn keyboard_owner(h: Hwnd) -> bool { unsafe { shown() && (h == FIELD || entries().iter().any(|e| e.window == h && crate::IsWindowVisible(h) != 0)) } }
/// Tab moves through the search field and the visible entries in reading order (Shift+Tab backwards), wrapping round.
pub unsafe fn tab_focus(from: Hwnd, back: bool) {
    unsafe {
        let mut ring: Vec<(i32, i32, Hwnd)> = entries().iter().filter(|e| crate::IsWindowVisible(e.window) != 0).map(|e| (e.rect.top, e.rect.left, e.window)).collect();
        ring.sort_by_key(|(t, l, _)| (*t / 8, *l)); // rows first (a few pixels' tolerance), then left to right
        let mut order: Vec<Hwnd> = vec![FIELD]; order.extend(ring.into_iter().map(|(_, _, h)| h));
        let i = order.iter().position(|h| *h == from).unwrap_or(0);
        let next = if back { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() };
        crate::SetFocus(order[next]);
        crate::SendMessageW(order[next], 0x0128, 0x0003_0002, 0); // WM_UPDATEUISTATE: UIS_CLEAR focus cues, so the keyboard focus ring shows
    }
}
pub unsafe fn clear() { unsafe { if !FIELD.is_null() { crate::SetWindowTextW(FIELD, wide("").as_ptr()); } } }
