// Address-bar suggestions UI (the WPF shell's MainWindow.Suggestions): typing completes the best match inline and opens a
// list of matching history and popular sites plus a search row. Up/Down move through it (the address shows the
// highlighted entry), Enter or a click opens it, Escape restores what was typed. The list is a non-activating popup.
use crate::win32::{client_to_screen, cursor_pos, screen_to_client};
use crate::{app, preferences, suggestions, webview::wide, Hwnd, Msg, Rect};
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn IsClipboardFormatAvailable(format: u32) -> i32;
}

pub const SEARCH_CUE: &str = "Search the web or type a site";
struct Row { url: String, primary: String, secondary: String, action: &'static str, glyph: &'static str, tab: Option<u64>, copy: Option<String> }
struct Popup { window: Hwnd, rows: Vec<Row>, selected: Option<usize>, typed: String, serial: usize }
static mut POPUP: Popup = Popup { window: null_mut(), rows: Vec::new(), selected: None, typed: String::new(), serial: 0 };
fn popup() -> &'static mut Popup { unsafe { &mut *(&raw mut POPUP) } }
const ROW: f32 = 34.0;

// Typing-cost timing (fault-injection builds only, written with the fixture `state` command): per refresh, lookup (find + completion),
// refresh (to the end of show()), the next paint handler, and refresh start -> that paint's end. Bounded to the last 4,096 refreshes.
#[cfg(feature = "fault-injection")] pub mod timing {
    use std::sync::Mutex; use std::time::Instant;
    static PENDING: Mutex<Option<(Instant, u64, u64, usize, usize)>> = Mutex::new(None);
    static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
    pub fn refreshed(start: Instant, lookup_us: u64, refresh_us: u64, typed: usize, rows: usize) { if let Ok(mut p) = PENDING.lock() { *p = Some((start, lookup_us, refresh_us, typed, rows)); } }
    pub fn painted(paint_start: Instant) {
        let Some((start, lookup, refresh, typed, rows)) = PENDING.lock().ok().and_then(|mut p| p.take()) else { return };
        let now = Instant::now();
        if let Ok(mut l) = LOG.lock() { if l.len() >= 4096 { l.remove(0); } l.push(format!("typed={typed};rows={rows};lookupUs={lookup};refreshUs={refresh};paintUs={};toPaintedUs={}", now.duration_since(paint_start).as_micros(), now.duration_since(start).as_micros())); }
    }
    pub fn dump(history: usize) -> String { let l = LOG.lock().map(|l| l.join("\n")).unwrap_or_default(); format!("history={history}\n{l}\n") }
}

pub fn visible() -> bool { let p = popup(); !p.window.is_null() && unsafe { crate::IsWindowVisible(p.window) } != 0 }
pub unsafe fn hide() {
    unsafe {
        let p = popup();
        let selected = p.selected.take().is_some();
        p.rows.clear();
        if !p.window.is_null() { crate::ShowWindow(p.window, 0); }
        if selected && crate::GetFocus() == app().edit {
            crate::accessibility::popup_event(0x8005, app().edit, 0);
        }
    }
}

pub fn accessible_serial(window: Hwnd) -> Option<usize> {
    let p = popup();
    (!window.is_null() && window == p.window && !p.rows.is_empty() && unsafe { crate::IsWindowVisible(window) != 0 }).then_some(p.serial)
}

fn row_rect(width: i32, index: usize) -> Rect {
    let height = crate::px(ROW);
    let top = crate::px(6.0) + index as i32 * height;
    Rect { left: crate::px(4.0), top, right: width - crate::px(4.0), bottom: top + height }
}

pub fn accessible_controls(window: Hwnd, serial: usize) -> Vec<crate::popups::AccessibleControl> {
    if accessible_serial(window) != Some(serial) { return Vec::new(); }
    let p = popup();
    let mut rect = crate::NONE;
    unsafe { crate::GetClientRect(window, &mut rect); }
    p.rows.iter().enumerate().map(|(i, row)| {
        let selected = p.selected == Some(i);
        crate::popups::AccessibleControl {
            name: format!("{}, {}", row.primary, row.action),
            description: row.secondary.clone(),
            rect: row_rect(rect.right, i),
            role: 0x22, // LISTITEM
            state: 0x300000 | if selected { 6 } else { 0 }, // SELECTABLE | FOCUSABLE, SELECTED | FOCUSED
            action: row.action,
        }
    }).collect()
}

unsafe fn highlight(next: Option<usize>, keyboard: bool) {
    unsafe {
        let p = popup();
        p.selected = next;
        if keyboard {
            let text = match next {
                Some(i) if p.rows[i].glyph != "\u{E721}" && p.rows[i].copy.is_none() => p.rows[i].primary.clone(),
                _ => p.typed.clone(),
            };
            set_edit(&text, None);
        }
        let window = p.window;
        crate::InvalidateRect(window, null(), 0);
        if let Some(i) = next {
            crate::accessibility::popup_event(0x8006, window, i as i32 + 1);
            if keyboard { crate::accessibility::popup_event(0x8005, window, i as i32 + 1); }
        } else if keyboard {
            crate::accessibility::popup_event(0x8005, app().edit, 0);
        }
    }
}

unsafe fn edit_text() -> Vec<u16> {
    unsafe { let mut buf = vec![0u16; 4096]; let n = crate::GetWindowTextW(app().edit, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize; buf.truncate(n); buf }
}
unsafe fn set_edit(text: &str, select_from: Option<usize>) {
    unsafe {
        let units = wide(text);
        crate::SetWindowTextW(app().edit, units.as_ptr());
        let end = units.len() - 1;
        crate::SendMessageW(app().edit, 0xB1, select_from.unwrap_or(end), end as isize); // EM_SETSEL
    }
}

// Keys reaching the address bar before it handles them. Returns true when the suggestion list consumed the key.
pub unsafe fn before_key(msg: &Msg) -> bool {
    unsafe {
        let a = app();
        if msg.hwnd != a.edit || msg.message != 0x0100 || !visible() { return false; }
        let p = popup();
        match msg.wparam {
            0x28 | 0x26 => { // Down / Up: move the highlight; the address shows it, back at the top restores the typed text.
                let n = p.rows.len();
                let next = match (p.selected, msg.wparam == 0x28) { (None, true) => Some(0), (None, false) => Some(n - 1), (Some(i), true) => if i + 1 < n { Some(i + 1) } else { None }, (Some(i), false) => i.checked_sub(1) };
                highlight(next, true);
                true
            }
            0x1B => { let typed = p.typed.clone(); set_edit(&typed, None); hide(); true } // Escape
            0x0D => { if let Some(i) = p.selected { choose(i); true } else { hide(); false } } // Enter
            _ => false,
        }
    }
}

// Paste does not arrive as typing: Ctrl+V is WM_CHAR 0x16, Shift+Insert pastes inside its WM_KEYDOWN, and the edit's own context
// menu (right button, the Menu key, Shift+F10) pastes during that message's dispatch. The text is noted before such a message and,
// if the dispatch changed it, the list is refreshed once afterwards without inline completion (like deleting), which also drops a
// highlighted row so Enter acts on the pasted text.
static mut BEFORE: Option<Vec<u16>> = None;
pub unsafe fn note_before(msg: &Msg) {
    unsafe {
        let a = app();
        if msg.hwnd != a.edit { return; }
        let shift = crate::GetKeyState(0x10) < 0; let ctrl = crate::GetKeyState(0x11) < 0;
        let paste_capable = (msg.message == 0x0102 && msg.wparam == 0x16) // WM_CHAR Ctrl+V
            || (msg.message == 0x0100 && msg.wparam == 0x2D && shift && !ctrl) // Shift+Insert
            || msg.message == 0x0205 // WM_RBUTTONUP: the edit's context menu
            || (matches!(msg.message, 0x0100 | 0x0104) && (msg.wparam == 0x5D || (msg.wparam == 0x79 && shift))); // Menu key, Shift+F10
        *(&raw mut BEFORE) = if paste_capable { Some(edit_text()) } else { None };
    }
}
// After the address bar handled a message: typing refreshes the list and completes inline; deleting refreshes without completing.
pub unsafe fn after_message(msg: &Msg) {
    unsafe {
        let a = app();
        if msg.hwnd == a.edit {
            if let Some(before) = (*(&raw mut BEFORE)).take() { if edit_text() != before { refresh(false); } return; } // a paste (or another menu edit) changed the text
            if msg.message == 0x0102 && msg.wparam >= 0x20 && msg.wparam != 0x7F { refresh(true); return; } // WM_CHAR, printable
            if msg.message == 0x0100 && (msg.wparam == 0x08 || msg.wparam == 0x2E) { refresh(false); return; } // Backspace / Delete
        }
        if visible() && crate::GetFocus() != a.edit { hide(); }
    }
}

unsafe fn refresh(typed_now: bool) {
    unsafe {
        #[cfg(feature = "fault-injection")] let t0 = std::time::Instant::now();
        let a = app();
        let units = edit_text();
        let (mut start, mut end) = (0u32, 0u32);
        crate::SendMessageW(a.edit, 0xB0, &mut start as *mut u32 as usize, &mut end as *mut u32 as isize); // EM_GETSEL
        // With an inline completion selected to the end, what the person typed is the part before it.
        let typed_units = if end as usize == units.len() && start < end { &units[..start as usize] } else { &units[..] };
        let typed = String::from_utf16_lossy(typed_units);
        if typed.trim().is_empty() { hide(); return; }
        // Favorites and the window's other open tabs join history and the popular sites (all already in memory; nothing is sent).
        let mut extra: Vec<(&str, &str, suggestions::Kind)> = a.bookmarks.entries.iter().map(|b| (b.url.as_str(), b.title.as_str(), suggestions::Kind::Bookmark)).collect();
        extra.extend(a.tabs.iter().enumerate().filter(|(i, _)| *i != a.active).map(|(_, t)| (t.url.as_str(), t.title.as_str(), suggestions::Kind::Tab)));
        let found = suggestions::varied(suggestions::find(&typed, &a.history.entries, &extra, 18), 2, 6);
        let site_search = suggestions::site_search(&typed);
        let answer = suggestions::calculate(&typed);
        let can_complete = typed_now && (start as usize == units.len() || end as usize == units.len());
        let done = if site_search.is_none() && answer.is_none() && can_complete { suggestions::completion(&typed, &found) } else { None };
        #[cfg(feature = "fault-injection")] let lookup_us = t0.elapsed().as_micros() as u64;
        if let Some(done) = done { set_edit(&done, Some(typed_units.len())); }
        let p = popup();
        p.typed = typed.clone(); p.selected = None;
        p.serial = p.serial.wrapping_add(1);
        p.rows = found.into_iter().map(|s| {
            // Any row whose address is open in another tab of this window switches to it, whichever source ranked it (history, a favorite).
            let tab = a.tabs.iter().enumerate().find(|(i, t)| *i != a.active && t.url == s.url).map(|(_, t)| t.id);
            let glyph = if tab.is_some() { "\u{E8A7}" } else { match s.kind { suggestions::Kind::History | suggestions::Kind::Tab => "\u{E81C}", suggestions::Kind::Bookmark => "\u{E734}", suggestions::Kind::Popular => "\u{E774}" } };
            let action = if tab.is_some() { "Switch to tab" } else { match s.kind {
                suggestions::Kind::Bookmark => "Bookmark",
                suggestions::Kind::History | suggestions::Kind::Tab => "History",
                suggestions::Kind::Popular => "Open site",
            } };
            Row { url: s.url, primary: s.display, secondary: s.title, action, glyph, tab, copy: None }
        }).collect();
        // Quick answers and site searches lead the list (worked out here; nothing is looked up online).
        if let Some(answer) = answer { p.rows.insert(0, Row { url: String::new(), primary: format!("= {answer}"), secondary: String::new(), action: "Copy answer", glyph: "\u{E8EF}", tab: None, copy: Some(answer) }); }
        if let Some((name, url, words)) = site_search {
            p.rows.insert(0, Row { url, primary: words, secondary: format!("Search {name}"), action: "Site search", glyph: "\u{E721}", tab: None, copy: None });
        } else {
            let engine = a.settings.value.search_engine;
            p.rows.push(Row { url: String::new(), primary: typed.trim().to_string(), secondary: preferences::SEARCH_ENGINES[engine].into(), action: "Search the web", glyph: "\u{E721}", tab: None, copy: None });
        }
        show();
        #[cfg(feature = "fault-injection")] timing::refreshed(t0, lookup_us, t0.elapsed().as_micros() as u64, typed.chars().count(), popup().rows.len());
    }
}

unsafe fn show() {
    unsafe {
        let a = app(); let p = popup();
        if p.window.is_null() {
            let name = wide("RaijinSuggestions");
            let class = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0x20000 /* CS_DROPSHADOW */, proc_: proc_, cls: 0, wnd: 0,
                instance: crate::GetModuleHandleW(null()), icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: name.as_ptr(), small_icon: null_mut() };
            crate::RegisterClassExW(&class);
            // WS_POPUP owned by the browser; WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW so focus stays in the address bar.
            p.window = crate::CreateWindowExW(0x08000080, name.as_ptr(), wide("Address suggestions").as_ptr(), 0x80000000, 0, 0, 1, 1, a.main, null_mut(), class.instance, null_mut()); crate::ui::round_window(p.window); // Rounded, with the Windows 11 border and shadow
            if p.window.is_null() { return; }
        }
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let bar = crate::address_rect(client.right);
        let mut origin = [bar.left, bar.bottom + crate::px(4.0)]; client_to_screen(a.main, &mut origin);
        let height = crate::px(ROW) * p.rows.len() as i32 + crate::px(12.0);
        crate::SetWindowPos(p.window, null_mut(), origin[0], origin[1], bar.right - bar.left, height, 0x0010 | 0x0040); // NOACTIVATE|SHOWWINDOW
        crate::InvalidateRect(p.window, null(), 0);
        crate::accessibility::popup_event(0x8004, p.window, 0); // REORDER: the result set changed
    }
}

// A chosen row: a quick answer is copied (the typed sum stays), an open tab is switched to, anything else opens.
unsafe fn choose(i: usize) {
    unsafe {
        let p = popup(); let Some(row) = p.rows.get(i) else { return };
        if let Some(answer) = row.copy.clone() { let typed = p.typed.clone(); crate::website_popups::copy_text(&answer); hide(); set_edit(&typed, None); return; }
        if let Some(id) = row.tab { switch_to(id); return; }
        let url = row.url.clone(); open(&url);
    }
}
// The address bar's right-click menu (mouse, the Menu key or Shift+F10), in Raijin's menu style: the edit control's own commands
// plus "Paste and go", which replaces the text with the clipboard's and opens it at once (as in Edge and Chrome).
pub unsafe fn context_menu(msg: &Msg) -> bool {
    unsafe {
        let a = app();
        if msg.hwnd != a.edit { return false; }
        let shift = crate::GetKeyState(0x10) < 0;
        let key = matches!(msg.message, 0x0100 | 0x0104) && (msg.wparam == 0x5D || (msg.wparam == 0x79 && shift));
        let key_up = matches!(msg.message, 0x0101 | 0x0105) && (msg.wparam == 0x5D || (msg.wparam == 0x79 && shift));
        if key_up { return true; } // the key's release would open the system menu too
        if msg.message != 0x0205 && !key { return false; } // WM_RBUTTONUP
        if crate::GetFocus() != a.edit { crate::SetFocus(a.edit); }
        hide();
        let (mut start, mut end) = (0u32, 0u32);
        crate::SendMessageW(a.edit, 0xB0, &mut start as *mut u32 as usize, &mut end as *mut u32 as isize); // EM_GETSEL
        let selected = start != end; let text = !edit_text().is_empty();
        let can_paste = IsClipboardFormatAvailable(13) != 0; // CF_UNICODETEXT
        use crate::menu_style::ListItem;
        let items = vec![
            ListItem::new(1, "Undo", crate::SendMessageW(a.edit, 0xC6, 0, 0) != 0, "\u{E7A7}"), ListItem::separator(),
            ListItem::new(2, "Cut", selected, "\u{E8C6}"), ListItem::new(3, "Copy", selected, "\u{E8C8}"),
            ListItem::new(4, "Paste", can_paste, "\u{E77F}"), ListItem::new(5, "Paste and go", can_paste, "\u{E8AD}"),
            ListItem::new(6, "Delete", selected, "\u{E74D}"), ListItem::separator(), ListItem::new(7, "Select all", text, "\u{E8B3}"),
        ];
        let at = if msg.message == 0x0205 { let mut pt = [0, 0]; cursor_pos(&mut pt); pt } else {
            let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
            let bar = crate::address_rect(client.right); let mut pt = [bar.left + crate::px(24.0), bar.bottom]; client_to_screen(a.main, &mut pt); pt };
        match crate::menu_style::show_list(items, at, 220.0) {
            1 => { crate::SendMessageW(a.edit, 0xC7, 0, 0); } // EM_UNDO
            2 => { crate::SendMessageW(a.edit, 0x0300, 0, 0); } // WM_CUT
            3 => { crate::SendMessageW(a.edit, 0x0301, 0, 0); } // WM_COPY
            4 => { crate::SendMessageW(a.edit, 0x0302, 0, 0); } // WM_PASTE
            5 => { crate::SendMessageW(a.edit, 0xB1, 0, -1); crate::SendMessageW(a.edit, 0x0302, 0, 0); if !edit_text().is_empty() { *(&raw mut BEFORE) = None; hide(); crate::submit_address(a.edit); } }
            6 => { crate::SendMessageW(a.edit, 0x0303, 0, 0); } // WM_CLEAR
            7 => { crate::SendMessageW(a.edit, 0xB1, 0, -1); } // EM_SETSEL all
            _ => {}
        }
        true
    }
}
// "Switch to this tab": the address bar goes back to the current page's address and the open tab is selected instead of loading it twice.
unsafe fn switch_to(id: u64) {
    unsafe {
        hide();
        let a = app(); let current = a.tabs.get(a.active).map(|t| t.url.clone()).unwrap_or_default(); set_edit(&current, None);
        if let Some(i) = crate::tab_index(id) { crate::select(i); }
    }
}
unsafe fn open(url: &str) {
    unsafe {
        let p = popup();
        let target = if url.is_empty() { p.typed.clone() } else { url.to_string() };
        hide();
        set_edit(&target, None);
        let a = app(); let i = a.active; crate::navigate(i, &target);
        if let Some(t) = a.tabs.get(a.active) { if !t.controller.is_null() { crate::webview::call!(t.controller, 12, fn(i32), 0); } } // MoveFocus to the page
    }
}

unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x003D => crate::accessibility::get_suggestions_object(h, w, l)
                .unwrap_or_else(|| crate::DefWindowProcW(h, m, w, l)),
            crate::popups::ACCESSIBLE_ACTION | crate::popups::ACCESSIBLE_FOCUS => {
                let a = app();
                if accessible_serial(h) == Some(l as usize) && crate::GetForegroundWindow() == a.main
                    && crate::GetFocus() == a.edit && let Some(i) = w.checked_sub(1).filter(|&i| i < popup().rows.len())
                {
                    if m == crate::popups::ACCESSIBLE_ACTION { choose(i); } else { highlight(Some(i), true); }
                }
                0
            }
            0x0021 => 3, // WM_MOUSEACTIVATE: MA_NOACTIVATE, the address bar keeps focus
            0x0201 => { // WM_LBUTTONDOWN: open the clicked row
                let y = ((l >> 16) & 0xFFFF) as i16 as i32 - crate::px(6.0);
                let i = (y / crate::px(ROW)).max(0) as usize;
                if i < popup().rows.len() { choose(i); }
                0
            }
            0x0200 => { // WM_MOUSEMOVE: highlight follows the pointer
                let mut pt = [0, 0]; cursor_pos(&mut pt); screen_to_client(h, &mut pt);
                let i = ((pt[1] - crate::px(6.0)) / crate::px(ROW)).max(0) as usize;
                if i < popup().rows.len() && popup().selected != Some(i) { highlight(Some(i), false); }
                0
            }
            0x000F => { paint(h); 0 }
            0x0014 => 1,
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}

unsafe fn paint(h: Hwnd) {
    unsafe {
        #[cfg(feature = "fault-injection")] let tp = std::time::Instant::now();
        let a = app(); let p = popup();
        let mut ps: crate::Paint = std::mem::zeroed();
        let dc = crate::BeginPaint(h, &mut ps);
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut r);
        let surface = crate::CreateSolidBrush(crate::theme::surface()); crate::FillRect(dc, &r, surface); crate::DeleteObject(surface);
        crate::SetBkMode(dc, 1);
        for (i, row) in p.rows.iter().enumerate() {
            let line = row_rect(r.right, i);
            let top = line.top;
            if p.selected == Some(i) { let b = crate::CreateSolidBrush(crate::theme::input()); crate::FillRect(dc, &line, b); crate::DeleteObject(b); }
            let old = crate::SelectObject(dc, a.icons);
            crate::SetTextColor(dc, crate::theme::muted());
            let mut icon = Rect { left: line.left + crate::px(10.0), top, right: line.left + crate::px(34.0), bottom: line.bottom };
            let g = wide(row.glyph); crate::DrawTextW(dc, g.as_ptr(), -1, &mut icon, 0x25);
            crate::SelectObject(dc, a.font); crate::SetTextColor(dc, crate::theme::text());
            let text = if row.secondary.is_empty() { row.primary.clone() } else { format!("{}  —  {}", row.primary, row.secondary) };
            let right = line.right - crate::px(10.0);
            let label_width = crate::px(104.0).min((line.right - line.left) / 2);
            let mut action = Rect { left: right - label_width, top, right, bottom: line.bottom };
            let mut words = Rect { left: line.left + crate::px(40.0), top, right: action.left - crate::px(8.0), bottom: line.bottom };
            let t = wide(&text); crate::DrawTextW(dc, t.as_ptr(), -1, &mut words, 0x8024 | 0x800); // END_ELLIPSIS, no prefix
            crate::SetTextColor(dc, crate::theme::muted());
            let label = wide(row.action);
            crate::DrawTextW(dc, label.as_ptr(), -1, &mut action, 0x8826); // Right-aligned semantic action
            crate::SelectObject(dc, old);
        }
        crate::EndPaint(h, &ps);
        #[cfg(feature = "fault-injection")] timing::painted(tp);
    }
}
