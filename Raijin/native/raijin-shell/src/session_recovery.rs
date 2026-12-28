// "Reopen previous tabs": the explicit, user-driven way back to a session that was archived after an interrupted restore.
// The archive is never restored automatically (that is what keeps a crashing page from looping). The dialog lists the
// archive's web tabs; the user selects some and they open as new, lazily loaded tabs next to the current ones. The current
// session is not replaced. The archive file is only renamed (never deleted or rewritten), and only after every tab of it
// was opened and the current session was saved with them (see `saved`), so a failure at any point leaves it offered.
use crate::{app, session::{Archive, Saved}, webview::{wide, Obj}};
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
}
const PROMPT: i32 = 500; const LABEL: i32 = 501; pub const LIST_NAME: &str = "Archived tabs"; const LIST: i32 = 502; const ALL: i32 = 503; const OPEN_ID: i32 = 1;
pub const TITLE: &str = "Reopen previous tabs";

// The list box's accessible name, set through the Dynamic Annotation service (oleacc): classic list boxes get no name from a label.
// Both Narrator (UI Automation) and MSAA clients read it. Nothing is drawn or subclassed.
const ACC_SERVICES: crate::webview::Guid = crate::webview::Guid(0xB5F8350B, 0x0548, 0x48B1, [0xA6, 0xEE, 0x88, 0xBD, 0x00, 0xB4, 0xA5, 0xE7]);
const IACC_SERVICES: crate::webview::Guid = crate::webview::Guid(0x6E26E776, 0x04F0, 0x495D, [0x80, 0xE4, 0x33, 0x30, 0x35, 0x2E, 0x31, 0x69]);
const PROPID_ACC_NAME: crate::webview::Guid = crate::webview::Guid(0x608D3DF8, 0x8128, 0x4AA7, [0xA4, 0x28, 0xF5, 0x5E, 0x49, 0x26, 0x72, 0x91]);
#[link(name = "ole32")]
unsafe extern "system" { fn CoCreateInstance(clsid: *const crate::webview::Guid, outer: Obj, context: u32, iid: *const crate::webview::Guid, out: *mut Obj) -> i32; }
pub unsafe fn set_accessible_name(h: Obj, name: Option<&str>) {
    unsafe {
        let mut svc: Obj = null_mut();
        if CoCreateInstance(&ACC_SERVICES, null_mut(), 1, &IACC_SERVICES, &mut svc) < 0 || svc.is_null() { return; }
        match name {
            Some(n) => { crate::call!(svc, 7, fn(Obj, u32, u32, *const crate::webview::Guid, *const u16), h, 0xFFFF_FFFC, 0, &PROPID_ACC_NAME, wide(n).as_ptr()); } // SetHwndPropStr(OBJID_CLIENT, CHILDID_SELF)
            None => { crate::call!(svc, 9, fn(Obj, u32, u32, *const crate::webview::Guid, i32), h, 0xFFFF_FFFC, 0, &PROPID_ACC_NAME, 1); } // ClearHwndProps
        }
        crate::webview::release(svc);
    }
}

struct State { tabs: Vec<Saved>, chosen: Vec<usize>, brush: Obj }
static mut OPEN: Option<State> = None;
// An archive whose tabs are open but whose current session has not been saved yet.
static mut PENDING: Option<String> = None;
pub fn open() -> bool { unsafe { (*(&raw const OPEN)).is_some() } }
fn state() -> Option<&'static mut State> { unsafe { (*(&raw mut OPEN)).as_mut() } }

// One line per tab: "Title  —  address", bounded.
pub fn label(t: &Saved) -> String {
    let title = if t.title.trim().is_empty() { "Untitled" } else { t.title.trim() };
    format!("{title}  \u{2014}  {}", t.url).chars().take(160).collect()
}

pub unsafe fn show() {
    unsafe {
        let a = app();
        if open() || crate::kumo::editing() || a.preferences.private { return; }
        let (archive, unreadable) = a.session.newest_archive();
        let Some(Archive { name, tabs }) = archive else {
            crate::error(if unreadable > 0 { "The tabs saved after the interrupted restore could not be read, so none can be reopened. The files are still in your profile folder." }
                         else { "There are no previous tabs to reopen." });
            return;
        };
        *(&raw mut OPEN) = Some(State { tabs, chosen: Vec::new(), brush: null_mut() });
        let template = template();
        crate::dialogs::present(a.main, &template, proc_, crate::dialogs::Placement::Page);
        let Some(s) = (*(&raw mut OPEN)).take() else { return };
        if !s.brush.is_null() { crate::DeleteObject(s.brush); }
        if !s.chosen.is_empty() { reopen(&name, &s.tabs, &s.chosen); }
    }
}

// Opens the chosen tabs: the first loads now, the others when first selected (as a session restore does).
unsafe fn reopen(archive: &str, tabs: &[Saved], chosen: &[usize]) {
    unsafe {
        let a = app();
        let urls: Vec<&Saved> = chosen.iter().filter_map(|i| tabs.get(*i)).filter(|t| crate::session::restorable(&t.url)).collect();
        let Some(first) = urls.first() else { return };
        crate::new_tab(Some(first.url.clone()));
        let at = a.active;
        { let t = &mut a.tabs[at]; t.title = first.title.clone(); t.zoom = first.zoom as f64 / 100.0; }
        for s in &urls[1..] {
            a.next += 1;
            let mut tab = crate::Tab::new(a.next, Some(s.url.clone()));
            tab.url = s.url.clone(); tab.title = s.title.clone(); tab.zoom = s.zoom as f64 / 100.0;
            tab.deferred = true; tab.loading = false;
            a.tabs.push(tab);
        }
        crate::tabs::reveal(a.active); crate::layout();
        crate::InvalidateRect(a.main, null(), 0);
        // Retire the archive only when it is fully reopened; a partial choice leaves it for the rest.
        if chosen.len() == tabs.len() { *(&raw mut PENDING) = Some(archive.to_owned()); }
    }
}
// Called by the session sweep after a successful, settled save: the opened tabs are now in the current session.
// Whether reopened archived tabs still wait for a session save to confirm them (main.rs never skips that save).
pub fn pending() -> bool { unsafe { (*(&raw const PENDING)).is_some() } }
pub unsafe fn saved() {
    unsafe {
        let Some(name) = (*(&raw mut PENDING)).take() else { return };
        if app().session.mark_reopened(&name).is_err() {
            // The archive stays offered (it can be reopened again, nothing is lost); say so once.
            crate::error("The previous tabs were reopened, but their saved copy could not be marked as done, so it will still be offered.");
        }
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
unsafe fn refresh(dialog: Obj) { unsafe { EnableWindow(GetDlgItem(dialog, OPEN_ID), (!selected(dialog).is_empty()) as i32); } }
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { // WM_INITDIALOG
                crate::ui::style(dialog);
                let list = GetDlgItem(dialog, LIST);
                if let Some(s) = state() { for t in &s.tabs { crate::SendMessageW(list, 0x0180, 0, wide(&label(t)).as_ptr() as isize); } } // LB_ADDSTRING
                crate::SetWindowTextW(list, wide(LIST_NAME).as_ptr()); // UI Automation's window provider names the control from its window text
                set_accessible_name(list, Some(LIST_NAME));
                refresh(dialog); crate::theme::frame(dialog); crate::SetFocus(list);
                crate::SendMessageW(list, 0x019E, 0, 0); // LB_SETCARETINDEX: a visible focus item on the first tab
                0
            }
            0x0002 => { set_accessible_name(GetDlgItem(dialog, LIST), None); 0 } // WM_DESTROY: drop the annotation for this window handle
            0x0136 | 0x0138 | 0x0135 | 0x0133 | 0x0134 => { // dialog, static, edit, list box
                let Some(s) = state() else { return 0 };
                if s.brush.is_null() { s.brush = crate::CreateSolidBrush(crate::theme::panel()); }
                crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel());
                let _ = l; s.brush as isize
            }
            0x0111 => { // WM_COMMAND
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (LIST, 1) | (LIST, 2) => refresh(dialog),   // LBN_SELCHANGE / LBN_DBLCLK
                    (ALL, _) => { crate::SendMessageW(GetDlgItem(dialog, LIST), 0x0185, 1, -1); refresh(dialog); } // LB_SETSEL all
                    (OPEN_ID, _) => {
                        let chosen = selected(dialog);
                        if !chosen.is_empty() { if let Some(s) = state() { s.chosen = chosen; } EndDialog(dialog, 1); }
                    }
                    (2, _) => { EndDialog(dialog, 2); } // Cancel / Escape: nothing changes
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
    v.extend([0, 0, 0, 300, 200, 0, 0]);
    v.extend(wide(TITLE)); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, 0, [10, 8, 280, 24], PROMPT as u16, 0x82, "These tabs were kept after Raijin stopped while reopening your last session. Choose the ones to reopen; they open as new tabs and nothing else changes.");
    // The label sits directly before the list in z-order: that is how Windows (MSAA/UIA) derives a list box's accessible name.
    item(&mut v, 0x50000000, 0, [10, 36, 280, 10], LABEL as u16, 0x82, LIST_NAME);
    item(&mut v, 0x50210000 | 0x0001 | 0x0008 | 0x0100, 0x200, [10, 48, 280, 116], LIST as u16, 0x83, ""); // TABSTOP|VSCROLL|NOTIFY|MULTIPLESEL|NOINTEGRALHEIGHT
    item(&mut v, 0x50010000, 0, [10, 172, 70, 16], ALL as u16, 0x80, "Select all");
    item(&mut v, 0x50010001, 0, [150, 172, 74, 16], OPEN_ID as u16, 0x80, "Open selected"); // default button
    item(&mut v, 0x50010000, 0, [230, 172, 60, 16], 2, 0x80, "Cancel");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn template_declares_every_control_and_labels_are_bounded() {
        let words: Vec<u16> = template().iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 6);
        let t = Saved { url: format!("https://a.test/{}", "x".repeat(400)), title: "  ".into(), pinned: false, space: 0, zoom: 100, awake: false };
        let l = label(&t); assert!(l.starts_with("Untitled  \u{2014}  https://a.test/") && l.chars().count() == 160);
    }
}
