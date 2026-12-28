// Command palette (Ctrl+Shift+P) and Find a tab (Ctrl+Shift+A), as in the WPF shell (MainWindow.Commands): a search box
// over a list; typing filters, Up/Down move through the list, Enter or a double-click runs the selected (or first)
// entry. Only actions the native shell has are listed. A modal dialog of standard controls; the chosen action runs
// after it closes.
use crate::{app, webview::{wide, Obj}};
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn SetWindowLongPtrW(h: Obj, index: i32, value: isize) -> isize;
    fn CallWindowProcW(prev: isize, h: Obj, msg: u32, w: usize, l: isize) -> isize;
}
const SEARCH: i32 = 501; const LIST: i32 = 502;

// (label, menu command id in pagetools::run, or a palette-only action below 0)
pub const COMMANDS: [(&str, i32); 40] = [
    ("Extensions", 26),
    ("Add to Raijin", 27),
    ("Import browser data", 25),
    ("Translate page on this PC", 24),
    ("Reader mode \u{b7} Article text", 22), ("Media controls", 23),
    ("Screenshot \u{b7} Select an area", 14), ("Screenshot \u{b7} Full page", 34), ("Screenshot \u{b7} Visible area", 35), ("New tab", 1), ("New window", 2), ("New private window", 3), ("Reopen closed tab", 4), ("Reopen previous tabs", 28),
    ("Find a tab", -1), ("New Kumo / tab folder", -2), ("Show or hide sidebar", 8), ("Tabs on top", -3), ("Tabs on the side", -4),
    ("Privacy & security", -7), ("Browser theme", -8), ("Website dark mode & schedule", 6), ("Bookmark this page", 17), ("History", 19), ("Bookmarks", 18),
    ("Downloads", 5), ("Settings", 16), ("Find on page", 12), ("Print", 13), ("Zoom in", 9), ("Zoom out", 10), ("Reset zoom", 11), ("Developer tools", 15),
    ("Task manager", 36), ("Sleep other tabs now", 37), ("Close duplicate tabs", 38),
    ("Close tab", -5), ("Close other tabs", -6), ("Clear browsing data", 20), ("Passwords and autofill", 21),
];

// Dynamic space entries (command indices are small; these ids never collide with them).
const SHOW_ALL: i64 = 9_999; const FOCUS_BASE: i64 = 10_000;
pub struct State { tabs: bool, pub shown: Vec<(String, i64)>, pub chosen: Option<i64>, prev: isize, brush: Obj, dialog: Obj }
static mut OPEN: Option<State> = None;
pub fn open() -> bool { unsafe { (*(&raw const OPEN)).is_some() } }
fn state() -> Option<&'static mut State> { unsafe { (*(&raw mut OPEN)).as_mut() } }

// Entries for the text: commands by label, tabs by title or address (WPF matching, case-insensitive).
pub fn matches(tabs: bool, text: &str) -> Vec<(String, i64)> {
    let q = text.trim().to_lowercase();
    if tabs {
        // Tabs of every space are searched; each result names its space, and typing a space's name lists its tabs.
        let space_of = |t: &crate::Tab| crate::kumo::index(t.space).map(|i| app().spaces[i].name.clone());
        app().tabs.iter().filter(|t| t.title.to_lowercase().contains(&q) || t.url.to_lowercase().contains(&q) || space_of(t).is_some_and(|n| n.to_lowercase().contains(&q)))
            .map(|t| (format!("{}{}{}  \u{2014}  {}", if t.title.is_empty() { "New tab" } else { &t.title }, if t.sleeping { " \u{b7} Sleeping" } else { "" }, space_of(t).map_or(String::new(), |n| format!(" \u{b7} {n}")), if t.url.is_empty() || t.internal { "Raijin page" } else { &t.url }), t.id as i64)).collect()
    } else {
        let mut found: Vec<(String, i64)> = COMMANDS.iter().enumerate().filter(|(_, (l, _))| l.to_lowercase().contains(&q)).map(|(i, (l, _))| (l.to_string(), i as i64)).collect();
        // One entry per space (focus it: the others are parked) and one to show them all, found by typing "space" or the space's name.
        let a = app();
        if !a.spaces.is_empty() {
            if "show all kumos".contains(&q) || "kumos".contains(&q) || "show all spaces".contains(&q) || "spaces".contains(&q) { found.push(("Show all Kumos".to_string(), SHOW_ALL)); }
            for (i, s) in a.spaces.iter().enumerate() { let label = format!("Focus Kumo: {}", s.name); if label.to_lowercase().contains(&q) || "space".contains(&q) || "kumo".contains(&q) { found.push((label, FOCUS_BASE + i as i64)); } }
        }
        found
    }
}

pub unsafe fn show(tabs: bool) {
    unsafe {
        if open() || crate::kumo::editing() { return; }
        *(&raw mut OPEN) = Some(State { tabs, shown: Vec::new(), chosen: None, prev: 0, brush: null_mut(), dialog: null_mut() });
        let template = template(tabs);
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Address);
        let Some(s) = (*(&raw mut OPEN)).take() else { return };
        if !s.brush.is_null() { crate::DeleteObject(s.brush); }
        if let Some(choice) = s.chosen { run(tabs, choice); }
    }
}
pub unsafe fn run(tabs: bool, choice: i64) {
    unsafe {
        if tabs { if let Some(i) = crate::tab_index(choice as u64) { crate::select(i); } return; }
        if choice == SHOW_ALL { crate::kumo::show_all(); crate::InvalidateRect(app().main, null(), 0); return; }
        if choice >= FOCUS_BASE { crate::kumo::focus((choice - FOCUS_BASE) as usize); crate::InvalidateRect(app().main, null(), 0); return; }
        let Some((_, cmd)) = COMMANDS.get(choice as usize) else { return };
        let a = app();
        match *cmd {
            -1 => show(true),
            -2 => { let id = a.tabs.get(a.active).map(|t| t.id); crate::kumo::edit(None, id); }
            -3 => crate::set_layout(|v| v.vertical_tabs = false), -4 => crate::set_layout(|v| { v.vertical_tabs = true; v.sidebar_visible = true; }),
            -5 => { let i = a.active; crate::close_tab(i); }
            -7 => crate::settings::show_privacy(),
            -8 => { crate::settings::show(); crate::internal_pages::jump_to_card(207); }
            -6 => if let Some(id) = a.tabs.get(a.active).map(|t| t.id) { crate::tabs::close_others(id); },
            c => crate::pagetools::run(c as usize),
        }
        crate::InvalidateRect(app().main, null(), 0);
    }
}

unsafe fn fill(dialog: Obj) {
    unsafe {
        let Some(s) = state() else { return };
        let mut buf = [0u16; 256]; let n = crate::GetWindowTextW(GetDlgItem(dialog, SEARCH), buf.as_mut_ptr(), 256).max(0) as usize;
        s.shown = matches(s.tabs, &String::from_utf16_lossy(&buf[..n]));
        let list = GetDlgItem(dialog, LIST);
        crate::SendMessageW(list, 0x0184, 0, 0); // LB_RESETCONTENT
        for (label, _) in &s.shown { crate::SendMessageW(list, 0x0180, 0, wide(label).as_ptr() as isize); } // LB_ADDSTRING
        if s.shown.is_empty() { crate::SendMessageW(list, 0x0180, 0, wide(if s.tabs { "No matching tabs." } else { "No matching commands." }).as_ptr() as isize); }
        else { crate::SendMessageW(list, 0x0186, 0, 0); } // LB_SETCURSEL 0
    }
}
unsafe fn choose(dialog: Obj) {
    unsafe {
        let Some(s) = state() else { return };
        let i = crate::SendMessageW(GetDlgItem(dialog, LIST), 0x0188, 0, 0); // LB_GETCURSEL
        let pick = s.shown.get(if i < 0 { 0 } else { i as usize }).or(s.shown.first()).map(|e| e.1);
        if pick.is_some() { s.chosen = pick; EndDialog(dialog, 1); }
    }
}
// Up/Down/Page keys typed in the search box move the list selection.
unsafe extern "system" fn search_proc(h: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        let prev = state().map_or(0, |s| s.prev);
        if msg == 0x0100 && matches!(w, 0x26 | 0x28 | 0x21 | 0x22) {
            let list = GetDlgItem(state().map_or(null_mut(), |s| s.dialog), LIST);
            let count = crate::SendMessageW(list, 0x018B, 0, 0); // LB_GETCOUNT
            let cur = crate::SendMessageW(list, 0x0188, 0, 0);
            let step = match w { 0x26 => -1, 0x28 => 1, 0x21 => -8, _ => 8 };
            if count > 0 { crate::SendMessageW(list, 0x0186, (cur + step).clamp(0, count - 1) as usize, 0); }
            return 0;
        }
        CallWindowProcW(prev, h, msg, w, l)
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog);
                let search = GetDlgItem(dialog, SEARCH);
                if let Some(s) = state() { s.dialog = dialog; s.prev = SetWindowLongPtrW(search, -4, search_proc as unsafe extern "system" fn(Obj, u32, usize, isize) -> isize as usize as isize); } // GWLP_WNDPROC
                fill(dialog); crate::theme::frame(dialog); crate::SetFocus(search);
                0
            }
            0x0136 | 0x0138 | 0x0135 | 0x0133 | 0x0134 => { // dialog, static, edit, list box
                let Some(s) = state() else { return 0 };
                if s.brush.is_null() { s.brush = crate::CreateSolidBrush(crate::theme::panel()); }
                crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel());
                let _ = l; s.brush as isize
            }
            0x0111 => {
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (SEARCH, 0x0300) => fill(dialog),          // EN_CHANGE
                    (LIST, 2) | (1, _) => choose(dialog),       // LBN_DBLCLK, Enter
                    (2, _) => { EndDialog(dialog, 2); }         // Escape
                    _ => {}
                }
                1
            }
            _ => 0,
        }
    }
}
fn template(tabs: bool) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, ex: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, ex); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 300, 236, 0, 0]);
    v.extend(wide(if tabs { "Find a tab" } else { "Commands" })); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, 0, [10, 8, 280, 10], 500, 0x82, if tabs { "Search titles and addresses, including sleeping tabs." } else { "Search browser actions." });
    item(&mut v, 0x50010080, 0x200, [10, 22, 280, 14], SEARCH as u16, 0x81, "");
    item(&mut v, 0x50210001 | 0x0100, 0x200, [10, 42, 280, 186], LIST as u16, 0x83, ""); // TABSTOP|VSCROLL|LBS_NOTIFY|NOINTEGRALHEIGHT
    item(&mut v, 0x40000001, 0, [0, 0, 1, 1], 1, 0x80, "Run"); // hidden default button: Enter
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    #[test] fn template_declares_every_control_and_commands_are_unique() {
        let words: Vec<u16> = super::template(false).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 4);
        let mut labels: Vec<&str> = super::COMMANDS.iter().map(|c| c.0).collect(); labels.sort(); labels.dedup(); assert_eq!(labels.len(), super::COMMANDS.len());
    }
}
