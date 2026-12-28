// Import browser data dialog (WPF CreateBrowserImportPanel): Import from Chrome, Import from Edge, Import a bookmarks
// HTML file. The source is read on a worker thread (history is the usual blocker while the source browser runs: then
// bookmarks are imported and the person is told); results are merged on the UI thread into Raijin's bookmarks and
// history (duplicates skipped, 2,000 each) and saved. Normal windows only.
use crate::{app, browser_import::{self, Preview}, webview::{wide, Obj}};
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::Mutex;

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
    fn MapDialogRect(dialog: Obj, rect: *mut crate::Rect) -> i32;
    fn ShowWindow(h: Obj, cmd: i32) -> i32;
    fn SetWindowPos(h: Obj, after: Obj, x: i32, y: i32, w: i32, ht: i32, flags: u32) -> i32;
}

const HTML: i32 = 903;
// The chosen source browser (owner, 2026-12-08: pick a source from a list, then one Import button).
static mut CHOICE: &str = "";
const SOURCES: [(i32, &str); 4] = [(902, "Edge"), (901, "Chrome"), (907, "Brave"), (908, "Vivaldi")];

static RESULT: Mutex<Option<(Result<Preview, String>, Option<String>)>> = Mutex::new(None);
static mut BUSY: bool = false; static mut DIALOG: Obj = null_mut(); static mut BRUSH: Obj = null_mut();
pub static mut STATUS: String = String::new();
pub fn dialog_open() -> bool { unsafe { !DIALOG.is_null() } }
fn status(s: impl Into<String>) { unsafe { let s = s.into(); if !DIALOG.is_null() { crate::SetWindowTextW(GetDlgItem(DIALOG, 904), wide(&s).as_ptr()); } STATUS = s; } }

// Where Chrome, Edge, Brave and Vivaldi keep profiles; owned fixtures may stand in only in test mode (also before the window exists, for the welcome).
fn root() -> PathBuf {
    if crate::net::loopback_tests() && let Ok(r) = std::env::var("RAIJIN_TEST_IMPORT_ROOT") { return r.into(); }
    std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default()
}
pub fn found() -> Vec<String> { let mut b: Vec<String> = browser_import::discover(&root()).into_iter().map(|(b, _)| b).collect(); b.dedup(); b }

pub unsafe fn start_browser(browser: &str) {
    unsafe {
        if BUSY { return; }
        if app().preferences.private { status("Import is available only in a normal Raijin window."); return; }
        let Some(folder) = browser_import::preferred(&root(), browser) else { status(format!("{browser} was not found on this PC.")); return };
        let (b, data, main) = (browser.to_string(), app().data.clone(), app().main as usize);
        BUSY = true; buttons(); status("Importing\u{2026}");
        std::thread::spawn(move || {
            let has_history = folder.join("History").is_file();
            let result = match browser_import::read_profile(&b, &folder, has_history, &data) {
                Ok(p) => (Ok(p), None),
                Err(_) if has_history => (browser_import::read_profile(&b, &folder, false, &data), Some(" History was skipped. Close that browser and import again to include it.".to_string())),
                Err(e) => (Err(e), None),
            };
            if let Ok(mut r) = RESULT.lock() { *r = Some(result); }
            crate::PostMessageW(main as crate::Hwnd, 0x800B, 0, 0);
        });
    }
}
pub unsafe fn start_html(file: Option<PathBuf>) {
    unsafe {
        if BUSY { return; }
        if app().preferences.private { status("Import is available only in a normal Raijin window."); return; }
        let Some(file) = file.or_else(|| crate::pagetools::file_dialog(false, "", ("Bookmarks HTML", "*.html;*.htm"), "html", "Choose a bookmarks HTML export")) else { return };
        let main = app().main as usize;
        BUSY = true; buttons(); status("Importing\u{2026}");
        std::thread::spawn(move || { let r = browser_import::read_html(&file); if let Ok(mut g) = RESULT.lock() { *g = Some((r, None)); } crate::PostMessageW(main as crate::Hwnd, 0x800B, 0, 0); });
    }
}
// On the UI thread: merge and save, then report.
pub unsafe fn finished() {
    unsafe {
        BUSY = false; buttons();
        let Some((result, note)) = RESULT.lock().ok().and_then(|mut g| g.take()) else { return };
        let preview = match result { Ok(p) => p, Err(e) => { status(e); return } };
        let note = note.unwrap_or_default();
        let a = app();
        let now = crate::bookmarks::now();
        let books: Vec<crate::bookmarks::Entry> = preview.bookmarks.iter().map(|e| crate::bookmarks::Entry { url: e.url.clone(), title: e.title.clone(), folder: e.folder.clone(), added: now }).collect();
        let added_books = match a.bookmarks.import(books) { Ok(n) => n, Err(e) => { status(format!("Import was not saved: {e} Existing bookmarks and history were kept.")); return } };
        let added_history = a.history.import(preview.history.iter().map(|e| (e.url.clone(), e.title.clone(), e.visited)).collect());
        if let Err(e) = a.history.save() { status(format!("Bookmarks were imported, but history could not be saved: {e}")); return; }
        crate::library::data_changed(); crate::bookmark_bar::changed();
        if added_books + added_history == 0 { status(format!("Nothing new to import. Everything was already in Raijin.{note}")); return; }
        let skipped = if preview.skipped > 0 { format!(" {} duplicate or unsupported {} skipped.", preview.skipped, if preview.skipped == 1 { "entry was" } else { "entries were" }) } else { String::new() };
        status(format!("Imported {added_books} {} and {added_history} history {} from {}.{skipped}{note}{}", if added_books == 1 { "bookmark" } else { "bookmarks" }, if added_history == 1 { "entry" } else { "entries" }, preview.source, preview.warning.map(|w| format!("\n{w}")).unwrap_or_default()));
    }
}
unsafe fn buttons() { unsafe { if !DIALOG.is_null() { for id in [1, 901, 902, HTML, 907, 908] { EnableWindow(GetDlgItem(DIALOG, id), (!BUSY && !app().preferences.private) as i32); } } } }

pub unsafe fn show() {
    unsafe {
        if dialog_open() || crate::palette::open() || crate::kumo::editing() || crate::privacydata::open() || crate::media::open() || crate::translator::dialog_open() { return; }
        let template = template();
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Page);
        DIALOG = null_mut(); if !BRUSH.is_null() { crate::DeleteObject(BRUSH); BRUSH = null_mut(); }
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog);
                DIALOG = dialog; crate::theme::frame(dialog); show_found(dialog);
                if !BUSY { status(if app().preferences.private { "Import is available only in a normal Raijin window.".to_string() } else { match found().as_slice() { [] => "No Chrome, Edge, Brave or Vivaldi profile was found on this PC.".into(), [one] => format!("Found on this PC: {one}."), f => format!("Found on this PC: {}. Choose the browser to import from.", f.join(", ")) } }); }
                else { status((*(&raw const STATUS)).clone()); }
                buttons(); 1
            }
            0x0136 | 0x0138 | 0x0135 => { if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); } crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel()); BRUSH as isize }
            0x0111 => {
                match (w & 0xFFFF) as i32 { 1 => if !{ CHOICE }.is_empty() { start_browser(CHOICE) }, HTML => start_html(None), 2 => { EndDialog(dialog, 2); } id => if let Some(&(_, name)) = SOURCES.iter().find(|s| s.0 == id) { choose(dialog, name); } }
                1
            }
            _ => 0,
        }
    }
}
// Only the browsers found on this PC keep a button. Buttons sit in two equal columns spanning the text width (10..290 DLU),
// then the status, the note and Close follow at fixed gaps and the window is sized to its content, so nothing is left empty.
unsafe fn show_found(dialog: Obj) {
    unsafe {
        let found = found(); let mut slot = 0;
        let place = |id: i32, x: i32, y: i32, w: i32, h: i32| { let mut r = crate::Rect { left: x, top: y, right: x + w, bottom: y + h }; MapDialogRect(dialog, &mut r); SetWindowPos(GetDlgItem(dialog, id), null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, 0x0014); }; // SWP_NOZORDER|SWP_NOACTIVATE
        CHOICE = "";
        for (id, name) in SOURCES {
            if !found.iter().any(|f| f == name) { ShowWindow(GetDlgItem(dialog, id), 0); continue; }
            crate::ui::style_choice_row(GetDlgItem(dialog, id));
            place(id, 10, 56 + slot * 22, 280, 19); slot += 1;
            if { CHOICE }.is_empty() { choose(dialog, name); }
        }
        if { CHOICE }.is_empty() { ShowWindow(GetDlgItem(dialog, 1), 0); }
        let file = 56 + slot * 22 + 4;
        place(HTML, 10, file, 170, 17);
        let status = file + 24;
        place(904, 10, status, 280, 26); place(906, 10, status + 30, 280, 40); place(2, 150, status + 76, 56, 17); place(1, 210, status + 76, 80, 17);
        let mut want = crate::Rect { left: 0, top: 0, right: 0, bottom: status + 76 + 17 + 8 }; MapDialogRect(dialog, &mut want);
        let (mut w, mut c) = (crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }, crate::Rect { left: 0, top: 0, right: 0, bottom: 0 });
        crate::GetWindowRect(dialog, &mut w); crate::GetClientRect(dialog, &mut c);
        SetWindowPos(dialog, null_mut(), 0, 0, w.right - w.left, (w.bottom - w.top) - c.bottom + want.bottom, 0x0016); // SWP_NOMOVE|SWP_NOZORDER|SWP_NOACTIVATE
    }
}
// Select a source row and name it on the Import button.
unsafe fn choose(dialog: Obj, name: &'static str) {
    unsafe {
        CHOICE = name;
        for (id, n) in SOURCES { crate::SendMessageW(GetDlgItem(dialog, id), 0x00F1, (n == name) as usize, 0); } // BM_SETCHECK
        crate::SetWindowTextW(GetDlgItem(dialog, 1), wide(&format!("Import from {name}")).as_ptr());
    }
}
fn template() -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 300, 196, 0, 0]); v.extend(wide("Import browser data")); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, [10, 8, 280, 18], 905, 0x82, "Bring your bookmarks and history over from Chrome, Edge, Brave or Vivaldi in one click. Everything stays on this PC.");
    item(&mut v, 0x50030009, [10, 56, 280, 19], 902, 0x80, "Edge"); // WS_GROUP|WS_TABSTOP|BS_AUTORADIOBUTTON: one choice row each
    item(&mut v, 0x50000009, [10, 78, 280, 19], 901, 0x80, "Chrome");
    item(&mut v, 0x50000009, [10, 100, 280, 19], 907, 0x80, "Brave");
    item(&mut v, 0x50000009, [10, 122, 280, 19], 908, 0x80, "Vivaldi");
    item(&mut v, 0x50030000, [10, 76, 170, 17], HTML as u16, 0x80, "Import a bookmarks HTML file…");
    item(&mut v, 0x50000000, [10, 76, 280, 40], 904, 0x82, "");
    item(&mut v, 0x50000000, [10, 120, 280, 48], 906, 0x82, "Imports bookmarks with their folder labels and recent history (up to 2,000 of each; duplicates are skipped). Passwords, cookies, sign-ins, passkeys, payment details, extensions, settings and open tabs are not transferred, and nothing is uploaded. The source browser can stay open.");
    item(&mut v, 0x50010000, [150, 174, 56, 16], 2, 0x80, "Close");
    item(&mut v, 0x50010001, [210, 174, 80, 16], 1, 0x80, "Import");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    #[test] fn dialog_declares_every_control() { let w: Vec<u16> = super::template().iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect(); assert_eq!(w[4], 10); }
}
