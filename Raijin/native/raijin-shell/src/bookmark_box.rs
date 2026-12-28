// The bookmark box (owner request 2026-11-28, Edge parity): the star and Ctrl+D save the page at once and then show its name and
// folder; Done saves the changes, Remove deletes the bookmark, New folder... creates a folder inside the chosen one and selects it.
// Escape keeps the bookmark as saved, as Edge's flyout does. Clicking the star of a saved page opens the same box to edit it. Also
// used by Edit... on the bookmarks bar and the Bookmarks page. A standard modal dialog of themed controls; nothing runs while closed.
use crate::{app, webview::{wide, Obj}};

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
}
const NAME: i32 = 401; const FOLDER: i32 = 403; const NEW: i32 = 404; const REMOVE: i32 = 405;
pub const MESSAGE: u32 = 0x8040; // Posted by the test channel: the real box, opened outside the command loop
struct State { url: String, title: String, folder: String, folders: Vec<String> }
static mut STATE: Option<State> = None;
pub fn open() -> bool { unsafe { (*(&raw const STATE)).is_some() } }
// Combo rows: the bar first, then every folder indented by its depth (as Edge's folder picker).
fn label(path: &str) -> String { if path.is_empty() { "Bookmarks bar".into() } else { format!("{}{}", "   ".repeat(path.matches(" / ").count()), crate::bookmarks::leaf(path)) } }

/// Shows the box for a saved page; `added` when the star has just saved it.
pub unsafe fn show(url: &str, added: bool) {
    unsafe {
        if open() { return; }
        let Some(e) = app().bookmarks.get(url).cloned() else { return };
        *(&raw mut STATE) = Some(State { url: e.url, title: e.title, folder: e.folder, folders: app().bookmarks.folders() });
        let template = template(added);
        let result = crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Toolbar);
        let Some(s) = (*(&raw mut STATE)).take() else { return };
        let outcome = match result {
            1 => app().bookmarks.set(&s.url, &s.title, &s.folder),
            3 => app().bookmarks.remove(&s.url),
            _ => Ok(()), // Escape or the close box: the bookmark stays as saved
        };
        if let Err(e) = outcome { crate::error(&e); }
        crate::library::bookmarks_changed(); crate::bookmark_bar::changed();
    }
}
unsafe fn fill(dialog: Obj) {
    unsafe {
        let Some(s) = (*(&raw const STATE)).as_ref() else { return };
        let combo = GetDlgItem(dialog, FOLDER);
        crate::SendMessageW(combo, 0x14B, 0, 0); // CB_RESETCONTENT
        for path in std::iter::once("").chain(s.folders.iter().map(String::as_str)) { crate::SendMessageW(combo, 0x143, 0, wide(&label(path)).as_ptr() as isize); } // CB_ADDSTRING
        let at = if s.folder.is_empty() { 0 } else { s.folders.iter().position(|f| *f == s.folder).map_or(0, |i| i + 1) };
        crate::SendMessageW(combo, 0x14E, at, 0); // CB_SETCURSEL
    }
}
unsafe fn chosen(dialog: Obj) -> String {
    unsafe {
        let n = crate::SendMessageW(GetDlgItem(dialog, FOLDER), 0x147, 0, 0); // CB_GETCURSEL
        (*(&raw const STATE)).as_ref().and_then(|s| if n <= 0 { Some(String::new()) } else { s.folders.get(n as usize - 1).cloned() }).unwrap_or_default()
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { // WM_INITDIALOG
                crate::dialogs::dress(dialog);
                let field = GetDlgItem(dialog, NAME);
                crate::SendMessageW(field, 0xC5, 512, 0); // EM_LIMITTEXT
                if let Some(s) = (*(&raw const STATE)).as_ref() { crate::SetWindowTextW(field, wide(&s.title).as_ptr()); }
                fill(dialog);
                crate::SetFocus(field); crate::SendMessageW(field, 0xB1, 0, -1);
                0
            }
            m if crate::dialogs::is_color_message(m) => crate::dialogs::paint(w),
            0x0111 => match (w & 0xFFFF) as i32 {
                1 => { // Done
                    let mut buf = [0u16; 513];
                    let n = crate::GetWindowTextW(GetDlgItem(dialog, NAME), buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                    let folder = chosen(dialog);
                    if let Some(s) = (*(&raw mut STATE)).as_mut() { s.title = String::from_utf16_lossy(&buf[..n]); s.folder = folder; }
                    EndDialog(dialog, 1); 1
                }
                REMOVE => { EndDialog(dialog, 3); 1 }
                NEW => {
                    let parent = chosen(dialog);
                    let prompt: String = if parent.is_empty() { "Folder name (on the bookmarks bar)".into() } else { format!("Folder name (inside {})", crate::bookmarks::leaf(&parent)) };
                    let Some(name) = crate::dialogs::ask_text(dialog, "New folder", &prompt, "", crate::bookmarks::MAX_FOLDER_NAME) else { return 1 };
                    match app().bookmarks.add_folder(&parent, &name) {
                        Ok(path) => if let Some(s) = (*(&raw mut STATE)).as_mut() { s.folders = app().bookmarks.folders(); s.folder = path; fill(dialog); },
                        Err(e) => { crate::MessageBoxW(dialog, wide(&e).as_ptr(), wide("New folder").as_ptr(), 0x30); }
                    }
                    crate::bookmark_bar::changed(); 1
                }
                2 => { EndDialog(dialog, 2); 1 } // Escape: keep as saved
                _ => 0,
            },
            _ => 0,
        }
    }
}
fn template(added: bool) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1;
        if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, if class == 0x81 { 0x200 } else { 0 }); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 240, 108, 0, 0]);
    v.extend(wide(if added { "Bookmark added" } else { "Edit bookmark" })); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, [12, 10, 216, 10], 400, 0x82, "Name");
    item(&mut v, 0x50010080, [12, 22, 216, 14], NAME as u16, 0x81, ""); // WS_TABSTOP|ES_AUTOHSCROLL, client edge
    item(&mut v, 0x50000000, [12, 44, 216, 10], 402, 0x82, "Folder");
    item(&mut v, 0x50210003, [12, 56, 148, 160], FOLDER as u16, 0x85, ""); // CBS_DROPDOWNLIST|WS_VSCROLL|WS_TABSTOP
    item(&mut v, 0x50010000, [166, 55, 62, 16], NEW as u16, 0x80, "New folder\u{2026}");
    item(&mut v, 0x50010000, [12, 84, 58, 16], REMOVE as u16, 0x80, "Remove");
    item(&mut v, 0x50010001, [172, 84, 56, 16], 1, 0x80, "Done"); // BS_DEFPUSHBUTTON; Escape keeps the bookmark as saved
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    #[test] fn box_declares_every_control_and_labels_folders_by_depth() {
        let words: Vec<u16> = super::template(true).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 7); // two labels, name, folder list, New folder, Remove, Done
        assert_eq!(super::label(""), "Bookmarks bar"); assert_eq!(super::label("Work"), "Work"); assert_eq!(super::label("Work / Sub"), "   Sub");
    }
}
