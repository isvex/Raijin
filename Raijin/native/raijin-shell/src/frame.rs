// The window frame as the WPF shell draws it (MainWindow.xaml WindowChrome): no system caption, a title strip with the Raijin
// bolt and name, and its own minimize/maximize/close buttons. The window keeps its resizable frame, so Windows still gives it
// rounded corners, Snap Layouts on the maximize button (HTMAXBUTTON), edge resizing, and dragging/double-click on the strip.
use crate::win32::screen_to_client;
use crate::{app, px, webview::{wide, Obj}, Rect};

#[link(name = "user32")] unsafe extern "system" {
    fn GetWindowLongPtrW(h: Obj, i: i32) -> isize; fn SetWindowLongPtrW(h: Obj, i: i32, v: isize) -> isize; fn IsZoomed(h: Obj) -> i32; fn GetSystemMetricsForDpi(i: i32, dpi: u32) -> i32; fn GetDpiForWindow(h: Obj) -> u32;
}
pub fn maximized() -> bool { unsafe { IsZoomed(app().main) != 0 } }
// Both layouts keep the title strip above the toolbar.
pub fn title_h() -> i32 { px(40.0) }
pub fn caption_buttons(width: i32) -> [Rect; 3] {
    let step = px(32.0);
    let close_left = width - px(46.0);
    let bottom = title_h();
    [
        Rect { left: close_left - 2 * step, top: 0, right: close_left - step, bottom },
        Rect { left: close_left - step, top: 0, right: close_left, bottom },
        Rect { left: close_left, top: 0, right: width, bottom },
    ]
}
// Where the bolt and the name sit; horizontal tabs start after it.
// Normal windows: "Raijin" then a small even gap before the Kumo button (owner-approved preview, 2026-12-10). Private keeps room for its badge.
pub fn brand_w() -> i32 { px(if app().preferences.private { 218.0 } else { 51.0 }) }
pub fn private_badge() -> Rect { Rect { left:px(104.0),top:px(9.0),right:px(212.0),bottom:px(31.0) } }

// WM_NCCALCSIZE: the whole window is client area; a maximized window keeps its content on screen.
pub unsafe fn calc_size(w: usize, l: isize) -> isize {
    unsafe {
        if crate::fullscreen::active(){return 0;}
        if w != 0 && IsZoomed(app().main) != 0 {
            let dpi = GetDpiForWindow(app().main); let f = GetSystemMetricsForDpi(32, dpi) + GetSystemMetricsForDpi(92, dpi); // SM_CXFRAME + SM_CXPADDEDBORDER
            let r = &mut *(l as *mut Rect); r.left += f; r.top += f; r.right -= f; r.bottom -= f;
        }
        0
    }
}
// WM_SETTEXT / WM_SETICON: the default handling repaints the system caption of a window that keeps WS_CAPTION (the Vista/Aero-looking title bar
// that flashed over the custom strip whenever a page title changed). Hidden for the default call only, so nothing is drawn; the title and icon are still set.
pub unsafe fn without_system_caption(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        let style = GetWindowLongPtrW(h, -16);
        if style & 0x1000_0000 == 0 { return crate::DefWindowProcW(h, m, w, l); }
        SetWindowLongPtrW(h, -16, style & !0x1000_0000);
        let r = crate::DefWindowProcW(h, m, w, l);
        SetWindowLongPtrW(h, -16, GetWindowLongPtrW(h, -16) | 0x1000_0000);
        r
    }
}
// WM_NCHITTEST: edges resize, the strip's empty space moves the window, the maximize button offers Snap Layouts.
pub unsafe fn hit_test(l: isize) -> Option<isize> {
    unsafe {
        if crate::fullscreen::active(){return Some(1);}
        let a = app(); let mut p = [(l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32]; screen_to_client(a.main, &mut p);
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut c);
        let (x, y) = (p[0], p[1]); let e = px(6.0);
        if !maximized() {
            let (l, r, t, b) = (x < e, x >= c.right - e, y < e, y >= c.bottom - e);
            let code = match (l, r, t, b) { (true, _, true, _) => 13, (_, true, true, _) => 14, (true, _, _, true) => 16, (_, true, _, true) => 17, (true, ..) => 10, (_, true, ..) => 11, (_, _, true, _) => 12, (.., true) => 15, _ => 0 };
            if code != 0 { return Some(code); }
        }
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let caps = caption_buttons(c.right);
        if inside(&caps[1]) { return Some(9); } // HTMAXBUTTON: Windows shows Snap Layouts
        if inside(&caps[0]) || inside(&caps[2]) { return Some(1); }
        if y < crate::content_top() && crate::is_drag_area(x, y, c.right) { return Some(2); } // HTCAPTION
        None
    }
}
// Caption buttons pressed in the client area (minimize, close) or the maximize button (non-client, for Snap Layouts).
pub unsafe fn click(x: i32, y: i32) -> bool {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        let caps = caption_buttons(c.right); let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if inside(&caps[0]) { crate::PostMessageW(app().main,0x0112,0xF020,0); return true; } // Windows SC_MINIMIZE transition
        if inside(&caps[2]) { crate::PostMessageW(app().main, 0x0010, 0, 0); return true; } // WM_CLOSE
        false
    }
}
pub unsafe fn toggle_maximize() { unsafe { crate::PostMessageW(app().main,0x0112,if maximized(){0xF120}else{0xF030},0); } }

// Hover: which caption or toolbar button is under the pointer (repainted on change).
static mut HOT: Option<(u8, usize)> = None; // (0 caption, 1 toolbar, 2 menu), index
pub fn hot() -> Option<(u8, usize)> { unsafe { *(&raw const HOT) } }
pub unsafe fn hover(x: i32, y: i32) {
    unsafe {
        let y = crate::edge_y(y); // the screen's top edge over a maximized window's tabs
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        if y >= crate::px(40.0) { crate::release_tab_width(); } // below the tab strip: closed tabs' room is shared out again
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let now = caption_buttons(c.right).iter().position(inside).map(|i| (0u8, i))
            .or_else(|| crate::toolbar_buttons().iter().position(inside).map(|i| (1u8, i)))
            .or_else(|| inside(&crate::menu_rect(c.right)).then_some((2u8, 0)))
            .or_else(|| if crate::sidebar() { crate::nav_buttons(c.bottom).iter().position(inside).map(|i| (5u8, i)) } else { None })
            .or_else(||if crate::vertical()||app().top_tab_max<=0{None}else{crate::top_scroll_buttons(c.right).iter().position(inside).map(|i|(4u8,i))})
            .or_else(||if crate::vertical(){None}else{inside(&crate::clipped_top(crate::space_button(),c.right)).then_some((10u8,0))}) // 10 the new-space icon
            .or_else(|| crate::search_button_rect(c.right).filter(|g| inside(g)).map(|_| (11u8, 0))) // 11 the address bar's search button
            .or_else(|| crate::tab_under(x, y).map(|(i, close)| (if close { 7u8 } else { 6u8 }, i))) // 6 tab, 7 its close button
            .or_else(|| crate::bookmark_bar::under(x, y).map(|i| (8u8, i))) // 8 a bookmarks bar button
            .or_else(|| crate::head_under(x, y).map(|i| (9u8, i))); // 9 a space header (tab island name)
        if now != hot() {
            HOT = now; crate::InvalidateRect(app().main, std::ptr::null(), 0);
            track(now); crate::strip_tip::update(now);
        }
    }
}
/// The tabs moved under a resting pointer: the highlight goes to what is there now, without waiting for the mouse to move.
pub unsafe fn rehover() {
    unsafe {
        if HOLD { return; }
        let mut p = [0, 0]; crate::win32::cursor_pos(&mut p);
        if WindowFromPoint(p[0] as i64 & 0xFFFF_FFFF | (p[1] as i64) << 32) != app().main { return; }
        screen_to_client(app().main, &mut p); hover(p[0], p[1]);
    }
}
// The maximize button is non-client (HTMAXBUTTON, for Snap Layouts), so its leave notice needs TME_NONCLIENT.
unsafe fn track(now: Option<(u8, usize)>) {
    unsafe {
        #[repr(C)] struct TrackMouse { size: u32, flags: u32, hwnd: Obj, hover: u32 }
        #[link(name = "user32")] unsafe extern "system" { fn TrackMouseEvent(t: *mut TrackMouse) -> i32; }
        let flags = if now == Some((0, 1)) { 0x12 } else { 2 }; // TME_LEAVE (| TME_NONCLIENT)
        let mut t = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32, flags, hwnd: app().main, hover: 0 }; TrackMouseEvent(&mut t);
    }
}
// WM_MOUSELEAVE / WM_NCMOUSELEAVE: moving between the client area and the maximize button leaves one and enters the other, so
// look where the pointer is now instead of always clearing (the maximize button never stayed highlighted before).
// A second leave notice at the same pointer position (nothing moved) means Windows does not count that point as inside the
// tracked area (a drag strip that hit-tests as the caption, or a popup over the pointer): re-tracking there is answered with
// another leave at once, an endless WM_NCHITTEST/WM_MOUSELEAVE storm that took a whole core and starved every timer
// (reproduced 2026-11-28 when a popup opened or closed over a resting pointer, back to 0.10.127). Such a repeat only clears
// the highlight; the next real mouse move tracks again.
static mut LAST_LEAVE: Option<[i32; 2]> = None;
// Test channel only (hover-at): a simulated hover stays put, since the real pointer is elsewhere and would end it at once.
static mut HOLD: bool = false;
pub unsafe fn hover_test(x: i32, y: i32) { unsafe { HOLD = true; hover(x, y); } }
pub unsafe fn leave() {
    unsafe {
        if HOLD { return; }
        let mut p = [0, 0]; crate::win32::cursor_pos(&mut p);
        let repeat = *(&raw const LAST_LEAVE) == Some(p); LAST_LEAVE = Some(p);
        let window = WindowFromPoint(p[0] as i64 & 0xFFFF_FFFF | (p[1] as i64) << 32);
        if window == app().main && !repeat {
            screen_to_client(app().main, &mut p);
            HOT = None; hover(p[0], p[1]); // Re-highlights and re-tracks whatever is under the pointer now
            if hot().is_some() { return; }
        }
        crate::release_tab_width(); // the pointer left the window (or the page took it): tabs spread out again
        if hot().is_some() { HOT = None; crate::InvalidateRect(app().main, std::ptr::null(), 0); }
        crate::strip_tip::update(None);
    }
}
#[link(name = "user32")] unsafe extern "system" { fn WindowFromPoint(p: i64) -> Obj; }

// The title strip's own drawing: bolt and name, and the caption buttons.
pub unsafe fn paint(dc: Obj, width: i32) {
    unsafe {
        let a = app();
        let row = title_h();
        let size = px(22.0); let (bx, by) = (px(20.0), (row - size) / 2);
        // WPF 0.9.29.2 shows the plain name at x 21 in both normal layouts; the mark stays elsewhere.
        let plain = !a.preferences.private;
        if !plain { // Private windows show a lock where the mark was (owner, 2026-12-05), from Windows' own icon font
            let lock = crate::ui::cached_font(px(18.0), 400, "Segoe Fluent Icons");
            let old = crate::SelectObject(dc, lock); crate::SetBkMode(dc, 1); crate::SetTextColor(dc, crate::theme::accent());
            let mut r = Rect { left: px(21.0), top: by, right: px(21.0) + size, bottom: by + size }; let g = wide("\u{E72E}"); crate::DrawTextW(dc, g.as_ptr(), -1, &mut r, 0x25);
            crate::SelectObject(dc, old);
        }
        let name_font = crate::ui::cached_font(px(16.0), 600, "Segoe UI Variable Display");
        let old = crate::SelectObject(dc, name_font); crate::SetTextColor(dc, crate::theme::strip_text());
        let mut t = Rect { left: if plain { px(21.0) } else { bx + size + px(9.0) }, top: 0, right: brand_w() + px(40.0), bottom: row - px(2.0) }; let n = wide("Raijin"); crate::DrawTextW(dc, n.as_ptr(), -1, &mut t, 0x24);
        if a.preferences.private { // WPF PrivateBadge
            crate::SelectObject(dc, crate::ui::cached_font(px(9.0), 600, "Segoe UI"));
            let badge = private_badge();
            crate::ui::round_rect(dc, &crate::ui::Rect { left: badge.left, top: badge.top, right: badge.right, bottom: badge.bottom }, (badge.bottom - badge.top) as f32 / 2.0, Some(crate::theme::selected()), Some((crate::theme::accent(), 1.0))); // the private pill, in the black palette
            crate::SetTextColor(dc, crate::theme::accent()); let w = wide("PRIVATE WINDOW"); let mut b = Rect { ..badge }; crate::DrawTextW(dc, w.as_ptr(), -1, &mut b, 0x25);
            crate::SelectObject(dc, name_font);
        }
        crate::SelectObject(dc, old);
        let caps = caption_buttons(width);
        let glyph_font = crate::ui::cached_font(px(10.0), 400, "Segoe Fluent Icons");
        let old = crate::SelectObject(dc, glyph_font);
        for (i, r) in caps.iter().enumerate() {
            let hot = hot() == Some((0, i));
            // Minimize/maximize: a clearly visible tint of the text colour (the plain hover colour was too faint on the title strip
            // to notice, owner 2026-11-15); close keeps the Windows red.
            // Raijin's window buttons (owner, 2026-12-07, "Kumo badges"): each glyph on a round badge; hover strengthens the badge,
            // close turns it Windows red with a white cross. The hit areas and snap behaviour stay the system's.
            let g = [ "\u{E921}", if maximized() { "\u{E923}" } else { "\u{E922}" }, "\u{E8BB}" ][i];
            let red = crate::rgb(0xC42B1C);
            crate::SetTextColor(dc, if hot && i == 2 { 0xFFFFFF } else { crate::theme::strip_text() });
            let (badge, alpha) = if i == 2 { (red, if hot { 255 } else { 72 }) } else { (crate::theme::strip_text(), if hot { 72 } else { 31 }) };
            // Space the badges evenly while keeping Close clickable through the window edge.
            let mut icon_bounds = *r;
            if i == 2 { icon_bounds.right = r.left + (caps[1].right - caps[1].left); }
            if !crate::icons::draw_styled(dc, g, &icon_bounds, badge, alpha) {
                if hot { let b = crate::CreateSolidBrush(if i == 2 { red } else { crate::mix_color(crate::theme::strip(), crate::theme::strip_text(), 0.16) }); crate::FillRect(dc, r, b); crate::DeleteObject(b); }
                let g = wide(g); crate::DrawTextW(dc, g.as_ptr(), -1, &mut icon_bounds, 0x25);
            }
        }
        crate::SelectObject(dc, old);
    }
}
// Content children (pages, internal pages) get the card's rounded corners.
pub unsafe fn round_children() {
    unsafe {
        #[link(name = "user32")] unsafe extern "system" { fn EnumChildWindows(p: Obj, f: unsafe extern "system" fn(Obj, isize) -> i32, l: isize) -> i32; fn GetParent(h: Obj) -> Obj; fn GetWindowRect(h: Obj, r: *mut Rect) -> i32; fn SetWindowRgn(h: Obj, r: Obj, redraw: i32) -> i32; }
        #[link(name = "gdi32")] unsafe extern "system" { fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Obj; }
        unsafe extern "system" fn each(h: Obj, _: isize) -> i32 {
            unsafe {
                if GetParent(h) != app().main || h == app().edit { return 1; }
                let mut client = crate::NONE;
                crate::GetClientRect(app().main, &mut client);
                let pages = [crate::page_rect_from_client(client), crate::web_view_rect(client)];
                let mut r = crate::NONE;
                GetWindowRect(h, &mut r);
                let (w, ht) = (r.right - r.left, r.bottom - r.top);
                if pages.iter().any(|page| w == page.right - page.left && ht == page.bottom - page.top) { let d = if crate::fullscreen::active(){0}else{px(24.0)};SetWindowRgn(h,if d==0{std::ptr::null_mut()}else{CreateRoundRectRgn(0, 0, w + 1, ht + 1, d, d)},1); }
                1
            }
        }
        EnumChildWindows(app().main, each, 0);
    }
}
