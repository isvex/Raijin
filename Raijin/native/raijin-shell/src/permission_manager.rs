// "Manage all site permissions": every saved camera, microphone, location, notification and clipboard block in one place.
// Raijin never saves an Allow (each request is asked for that request only, see permissions.rs), so the saved decisions are the
// blocks; the same list is stored by the preferences store and checked by `Values::blocked`. Nothing is added to the profile
// format: this dialog only edits `Values::blocked` through the same validated, locked, atomic `Store::apply` as the Settings page.
use crate::{app, permissions, preferences::{self, Values}, webview::{wide, Obj}};
use std::ptr::null_mut;

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
    fn GetFocus() -> Obj;
}
pub const TITLE: &str = "Site permissions";
pub const LIST_NAME: &str = "Blocked sites";
const PROMPT: i32 = 600; const LABEL: i32 = 601; const LIST: i32 = 602; const STATUS: i32 = 603; const SITE_LABEL: i32 = 604;
const SITE: i32 = 605; const KIND: i32 = 606; const BLOCK: i32 = 607; const REMOVE: i32 = 608; const REMOVE_ALL: i32 = 609; const DONE: i32 = 1;
/// The permissions that can be blocked per site, in the order the choice box lists them (same set as the Settings page).
pub const KINDS: [i32; 5] = [2, 1, 3, 4, 6];

struct State { brush: Obj, rows: Vec<(String, i32)> }
static mut OPEN: Option<State> = None;
pub fn open() -> bool { unsafe { (*(&raw const OPEN)).is_some() } }
fn state() -> Option<&'static mut State> { unsafe { (*(&raw mut OPEN)).as_mut() } }

/// Saved blocks sorted by site, then by the choice-box order of the kind.
pub fn rows(v: &Values) -> Vec<(String, i32)> {
    let mut r: Vec<(String, i32)> = v.blocked.iter().filter(|(_, k)| permissions::name(*k).is_some()).cloned().collect();
    r.sort_by_key(|(o, k)| (o.clone(), KINDS.iter().position(|x| x == k).unwrap_or(usize::MAX)));
    r
}
/// "https://example.com  —  camera".
pub fn label(origin: &str, kind: i32) -> String { format!("{origin}  \u{2014}  {}", permissions::name(kind).unwrap_or("permission")) }
/// What a person typed into the site box, as the exact secure origin the store accepts (`example.com`, `https://example.com/page`).
pub fn parse_site(text: &str) -> Option<String> {
    let t = text.trim(); if t.is_empty() { return None; }
    let full = if t.contains("://") { t.to_string() } else { format!("https://{t}") };
    permissions::origin(&full).filter(|o| preferences::valid_origin(o))
}
/// "3 blocked: 2 sites" summary line.
pub fn summary(rows: &[(String, i32)]) -> String {
    let mut sites: Vec<&str> = rows.iter().map(|(o, _)| o.as_str()).collect(); sites.dedup();
    if rows.is_empty() { "No saved blocks. Every site asks before using these features.".into() }
    else { format!("{} saved block{} on {} site{}.", rows.len(), if rows.len() == 1 { "" } else { "s" }, sites.len(), if sites.len() == 1 { "" } else { "s" }) }
}

unsafe fn text_of(h: Obj) -> String {
    unsafe {
        let n = crate::GetWindowTextLengthW(h).clamp(0, 4096) as usize;
        let mut b = vec![0u16; n + 1]; let got = crate::GetWindowTextW(h, b.as_mut_ptr(), (n + 1) as i32).max(0) as usize;
        String::from_utf16_lossy(&b[..got])
    }
}
unsafe fn fill(dialog: Obj, note: Option<&str>) {
    unsafe {
        let list = GetDlgItem(dialog, LIST);
        crate::SendMessageW(list, 0x0184, 0, 0); // LB_RESETCONTENT
        let r = rows(&app().settings.value);
        for (o, k) in &r { crate::SendMessageW(list, 0x0180, 0, wide(&label(o, *k)).as_ptr() as isize); } // LB_ADDSTRING
        let line = match note { Some(n) => format!("{n}  {}", summary(&r)), None => summary(&r) };
        crate::SetWindowTextW(GetDlgItem(dialog, STATUS), wide(&line).as_ptr());
        if let Some(s) = state() { s.rows = r; }
        refresh(dialog);
    }
}
unsafe fn selected(dialog: Obj) -> Vec<usize> {
    unsafe {
        let list = GetDlgItem(dialog, LIST);
        let n = crate::SendMessageW(list, 0x0190, 0, 0); // LB_GETSELCOUNT
        if n <= 0 { return Vec::new(); }
        let mut items = vec![0i32; n as usize];
        let got = crate::SendMessageW(list, 0x0191, n as usize, items.as_mut_ptr() as isize); // LB_GETSELITEMS
        items.into_iter().take(got.max(0) as usize).map(|i| i as usize).collect()
    }
}
unsafe fn refresh(dialog: Obj) {
    unsafe {
        let any = state().is_some_and(|s| !s.rows.is_empty());
        EnableWindow(GetDlgItem(dialog, REMOVE), (!selected(dialog).is_empty()) as i32);
        EnableWindow(GetDlgItem(dialog, REMOVE_ALL), any as i32);
    }
}
// Applies a change to a copy and stores it atomically; the list is then re-read from what was really saved.
unsafe fn commit(dialog: Obj, change: impl FnOnce(&mut Values) -> Result<(), String>, done: &str) {
    unsafe {
        let mut v = app().settings.value.clone();
        let result = change(&mut v).and_then(|_| app().settings.apply(v));
        match result { Ok(()) => { crate::settings::saved_elsewhere(); fill(dialog, Some(done)) } Err(e) => fill(dialog, Some(&e)) }
    }
}
unsafe fn add(dialog: Obj) -> bool {
    unsafe {
        let typed = text_of(GetDlgItem(dialog, SITE));
        if typed.trim().is_empty() { return false; }
        let Some(origin) = parse_site(&typed) else {
            fill(dialog, Some("Enter a secure website address, for example example.com."));
            return true;
        };
        let at = crate::SendMessageW(GetDlgItem(dialog, KIND), 0x0147, 0, 0); // CB_GETCURSEL
        let kind = KINDS.get(at.max(0) as usize).copied().unwrap_or(2);
        commit(dialog, |v| v.set_blocked(&origin, kind, true), &format!("Blocked {}.", label(&origin, kind)));
        crate::SetWindowTextW(GetDlgItem(dialog, SITE), wide("").as_ptr());
        true
    }
}
unsafe fn remove_selected(dialog: Obj) {
    unsafe {
        let chosen = selected(dialog);
        let targets: Vec<(String, i32)> = state().map(|s| chosen.iter().filter_map(|i| s.rows.get(*i).cloned()).collect()).unwrap_or_default();
        if targets.is_empty() { return; }
        let n = targets.len();
        commit(dialog, |v| { for (o, k) in &targets { v.set_blocked(o, *k, false)?; } Ok(()) }, &format!("Removed {n}. Those sites will ask again."));
    }
}
unsafe fn remove_all(dialog: Obj) {
    unsafe {
        let n = state().map_or(0, |s| s.rows.len()); if n == 0 { return; }
        let ask = format!("Remove all {n} saved permission block{}? Those sites will ask again the next time they need these features.", if n == 1 { "" } else { "s" });
        if crate::dialogs::message_box(dialog, wide(&ask).as_ptr(), wide("Raijin").as_ptr(), 0x24) != 6 { return; } // MB_YESNO | MB_ICONQUESTION; IDYES
        let all: Vec<(String, i32)> = state().map(|s| s.rows.clone()).unwrap_or_default();
        commit(dialog, |v| { for (o, k) in &all { v.set_blocked(o, *k, false)?; } Ok(()) }, "Removed every saved block.");
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { // WM_INITDIALOG
                crate::ui::style(dialog);
                let list = GetDlgItem(dialog, LIST);
                crate::SetWindowTextW(list, wide(LIST_NAME).as_ptr());
                crate::session_recovery::set_accessible_name(list, Some(LIST_NAME));
                let kinds = GetDlgItem(dialog, KIND);
                for k in KINDS { crate::SendMessageW(kinds, 0x0143, 0, wide(permissions::name(k).unwrap_or("permission")).as_ptr() as isize); } // CB_ADDSTRING
                crate::SendMessageW(kinds, 0x014E, 0, 0); // CB_SETCURSEL: camera
                crate::SendMessageW(GetDlgItem(dialog, SITE), 0x1501, 1, wide("example.com").as_ptr() as isize); // EM_SETCUEBANNER
                fill(dialog, None); crate::theme::frame(dialog); crate::SetFocus(list);
                0
            }
            0x0002 => { crate::session_recovery::set_accessible_name(GetDlgItem(dialog, LIST), None); 0 } // WM_DESTROY
            0x0136 | 0x0138 | 0x0135 | 0x0133 | 0x0134 | 0x0132 => { // dialog, static, button, edit, list box, combo
                let Some(s) = state() else { return 0 };
                if s.brush.is_null() { s.brush = crate::CreateSolidBrush(crate::theme::panel()); }
                crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel());
                let _ = l; s.brush as isize
            }
            0x0111 => { // WM_COMMAND
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (LIST, 1) | (LIST, 2) => refresh(dialog), // LBN_SELCHANGE / LBN_DBLCLK
                    (BLOCK, _) => { if !add(dialog) { crate::SetFocus(GetDlgItem(dialog, SITE)); } }
                    (REMOVE, _) => remove_selected(dialog),
                    (REMOVE_ALL, _) => remove_all(dialog),
                    (DONE, _) => { // Enter in the site box adds it; anywhere else it closes
                        if GetFocus() == GetDlgItem(dialog, SITE) && add(dialog) { return 1; }
                        EndDialog(dialog, 1);
                    }
                    (2, _) => { EndDialog(dialog, 1); } // Escape / close box: every change is already saved
                    _ => {}
                }
                1
            }
            _ => 0,
        }
    }
}
fn template() -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, ex: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, ex); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0); // POPUP|CAPTION|SYSMENU|MODALFRAME|CENTER|SETFONT
    v.extend([0, 0, 0, 320, 214, 0, 0]);
    v.extend(wide(TITLE)); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, 0, [10, 8, 300, 24], PROMPT as u16, 0x82, "Sites you blocked from using your camera, microphone, location, notifications or clipboard. Every other site asks each time, and an Allow is never saved.");
    // The label sits directly before the list in z-order: that is how Windows (MSAA/UIA) derives a list box's accessible name.
    item(&mut v, 0x50000000, 0, [10, 36, 300, 10], LABEL as u16, 0x82, LIST_NAME);
    item(&mut v, 0x50210000 | 0x0001 | 0x0008 | 0x0100, 0x200, [10, 48, 300, 90], LIST as u16, 0x83, ""); // TABSTOP|VSCROLL|NOTIFY|MULTIPLESEL|NOINTEGRALHEIGHT
    item(&mut v, 0x50000000, 0, [10, 142, 300, 10], STATUS as u16, 0x82, "");
    item(&mut v, 0x50000000, 0, [10, 160, 52, 10], SITE_LABEL as u16, 0x82, "Block site:");
    item(&mut v, 0x50810080, 0, [62, 157, 118, 13], SITE as u16, 0x81, ""); // TABSTOP|BORDER|AUTOHSCROLL edit
    item(&mut v, 0x50210003, 0, [184, 157, 76, 80], KIND as u16, 0x85, ""); // CBS_DROPDOWNLIST|VSCROLL combo
    item(&mut v, 0x50010000, 0, [264, 156, 46, 14], BLOCK as u16, 0x80, "Block");
    item(&mut v, 0x50010000, 0, [10, 184, 80, 16], REMOVE as u16, 0x80, "Remove selected");
    item(&mut v, 0x50010000, 0, [94, 184, 60, 16], REMOVE_ALL as u16, 0x80, "Remove all");
    item(&mut v, 0x50010001, 0, [250, 184, 60, 16], DONE as u16, 0x80, "Done"); // default button
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}
/// Opens the manager over the main window (modal). Private windows can use it too: their changes stay in memory, as in Settings.
pub unsafe fn show() {
    unsafe {
        let a = app();
        if open() || crate::kumo::editing() || crate::session_recovery::open() { return; }
        crate::permissions::finish(false); // An open permission question is dismissed first, exactly as Settings does
        *(&raw mut OPEN) = Some(State { brush: null_mut(), rows: Vec::new() });
        let template = template();
        crate::dialogs::present(a.main, &template, proc_, crate::dialogs::Placement::Page);
        if let Some(s) = (*(&raw mut OPEN)).take() { if !s.brush.is_null() { crate::DeleteObject(s.brush); } }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn sites_are_normalised_to_exact_secure_origins() {
        assert_eq!(parse_site("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(parse_site("  HTTPS://Example.COM/some/path?x=1 ").as_deref(), Some("https://example.com"));
        assert_eq!(parse_site("https://example.com:8443/").as_deref(), Some("https://example.com:8443"));
        for bad in ["", "   ", "http://example.com", "javascript:alert(1)", "https://user@example.com", "https://exa mple.com", "https://bad..test", "ftp://example.com"] { assert!(parse_site(bad).is_none(), "{bad}"); }
    }
    #[test] fn rows_group_by_site_and_follow_the_choice_order() {
        let mut v = Values::default();
        for (o, k) in [("https://b.test", 4), ("https://a.test", 3), ("https://a.test", 2), ("https://b.test", 1)] { v.set_blocked(o, k, true).unwrap(); }
        assert_eq!(rows(&v), vec![("https://a.test".into(), 2), ("https://a.test".into(), 3), ("https://b.test".into(), 1), ("https://b.test".into(), 4)]);
        assert_eq!(label("https://a.test", 2), "https://a.test  \u{2014}  camera");
        assert_eq!(summary(&rows(&v)), "4 saved blocks on 2 sites.");
        assert!(summary(&[]).starts_with("No saved blocks."));
        assert_eq!(summary(&[("https://a.test".into(), 2)]), "1 saved block on 1 site.");
    }
    #[test] fn every_choice_has_a_name_and_the_template_declares_all_controls() {
        for k in KINDS { assert!(permissions::name(k).is_some()); }
        let words: Vec<u16> = template().iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 11);
    }
}
