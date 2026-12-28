// Bookmarks, History and Downloads pages (WPF ShowLibrary and ShowDownloads; raijin://bookmarks, history, downloads): a
// native page in its own tab with a filter box, a list (history and downloads newest first), Open, Remove, and Clear
// history / Clear finished downloads or Export/Import bookmarks (WPF JSON). Removing a download only forgets it; the
// file stays. The list is the standard Windows list view, so keyboard use,
// scrolling and screen readers work as for any list. No WebView, page script or bridge.
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app, bookmarks, webview::{wide, Obj, Rect}};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDlgItem(h: Obj, id: i32) -> Obj;
    fn IsChild(parent: Obj, child: Obj) -> i32;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
    fn SetWindowLongPtrW(h:Obj,index:i32,value:isize)->isize;fn CallWindowProcW(proc:isize,h:Obj,msg:u32,w:usize,l:isize)->isize;
    fn SetPropW(h:Obj,name:*const u16,value:Obj)->i32;fn GetPropW(h:Obj,name:*const u16)->Obj;fn RemovePropW(h:Obj,name:*const u16)->Obj;

}
#[link(name = "shell32")]
unsafe extern "system" { fn SHGetFileInfoW(path: *const u16, attributes: u32, info: *mut FileInfo, size: u32, flags: u32) -> usize; }
#[link(name = "gdi32")]
unsafe extern "system" { #[allow(clashing_extern_declarations)] fn GetTextExtentPoint32W(dc: Obj, t: *const u16, n: i32, s: *mut i32) -> i32; }
#[link(name = "user32")]
unsafe extern "system" { fn DrawIconEx(dc: Obj, x: i32, y: i32, icon: Obj, w: i32, h: i32, step: u32, brush: Obj, flags: u32) -> i32; }
#[repr(C)] struct FileInfo { icon: Obj, index: i32, attributes: u32, name: [u16; 260], kind: [u16; 80] }
// Windows' own icon for a file type (from the extension only; the file is not opened). Kept per extension for the session.
fn file_icon(name: &str) -> Obj {
    use std::collections::HashMap;
    static mut ICONS: Option<HashMap<String, usize>> = None;
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase()).chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect::<String>();
    unsafe {
        let cache = (*(&raw mut ICONS)).get_or_insert_with(HashMap::new);
        if let Some(icon) = cache.get(&ext) { return *icon as Obj; }
        if cache.len() >= 64 { return null_mut(); }
        let mut info: FileInfo = std::mem::zeroed();
        let probe = wide(&format!("file.{ext}"));
        SHGetFileInfoW(probe.as_ptr(), 0x80, &mut info, size_of::<FileInfo>() as u32, 0x110); // FILE_ATTRIBUTE_NORMAL; SHGFI_ICON|SHGFI_USEFILEATTRIBUTES (32 px)
        cache.insert(ext, info.icon as usize);
        info.icon
    }
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Obj, flags: u32) -> Obj;
    fn FileTimeToLocalFileTime(utc: *const u64, local: *mut u64) -> i32;
    fn FileTimeToSystemTime(ft: *const u64, st: *mut [u16; 8]) -> i32;
    fn GetTimeFormatEx(locale: *const u16, flags: u32, st: *const [u16; 8], format: *const u16, out: *mut u16, n: i32) -> i32;
    fn GetDateFormatEx(locale: *const u16, flags: u32, st: *const [u16; 8], format: *const u16, out: *mut u16, n: i32, calendar: *const u16) -> i32;
}

#[repr(C)] struct Column { mask: u32, fmt: i32, cx: i32, text: *const u16, max: i32, sub: i32 }
#[repr(C)] struct Item { mask: u32, item: i32, sub: i32, state: u32, state_mask: u32, text: *const u16, max: i32, image: i32, param: isize, indent: i32, group: i32, columns: u32, col_fmt: *mut i32, group_id: i32 }
#[repr(C)] struct NmHdr { from: Obj, id: usize, code: i32 }
#[repr(C)] struct NmKey { hdr: NmHdr, key: u16, flags: u32 }
#[repr(C)] struct NmActivate { hdr:NmHdr,item:i32,sub:i32,new:u32,old:u32,changed:u32,point:[i32;2],param:isize,key:u32 }
#[repr(C)] struct HitTest { point:[i32;2],flags:u32,item:i32,sub:i32,group:i32 }
#[repr(C)] struct MeasureItem { ctl:u32,id:u32,item:u32,width:u32,height:u32,data:usize }
#[repr(C)] struct DrawItem { ctl:u32,id:u32,item:u32,action:u32,state:u32,window:Obj,dc:Obj,rect:Rect,data:usize }

const SEARCH: i32 = 301; const LIST: i32 = 302; const OPEN: i32 = 303; const REMOVE: i32 = 304; const CLEAR: i32 = 305; const EXPORT: i32 = 306; const IMPORT: i32 = 307; const NOTE: i32 = 308; const TITLE: i32 = 309; const SUB: i32 = 310; const FOLDER: i32 = 311;
const FOLDERS_TITLE: i32 = 313;
const FOLDERS_COMPACT: i32 = 314;
const REVIEW_TITLE: i32 = 315;
const REVIEW_TEXT: i32 = 316;
const KEEP: i32 = 317;
const DELETE: i32 = 318;
// Concept A "Library hub" (owner pick, 2026-12-07): a side menu inside the page, chips for History, rows in rounded cards.
pub(crate) const RAIL: [(i32, &str, &str); 8] = [(330, "History", "\u{E81C}"), (331, "Bookmarks", "\u{E734}"), (332, "Downloads", "\u{E896}"), (333, "Blocked", "\u{E72E}"),
    (334, "Settings", "\u{E713}"), (337, "Extensions", "\u{EA86}"), (335, "Passwords", "\u{E8D7}"), (336, "Privacy", "\u{EA18}")];
const CHIPS: [(i32, &str); 3] = [(340, "All"), (341, "Today"), (342, "Last 7 days")];
const RAIL_WIDTH: f32 = 232.0;

#[derive(Clone, Copy, PartialEq, Debug)] pub enum Kind { Bookmarks, History, Downloads, Blocked }
struct Row { title: String, url: String, detail: String, group: String, progress: Option<f32>, header: bool }
pub struct Page { pub tab: u64, pub kind: Kind, pub window: Obj, shown: Vec<String>, rows: Vec<Row>, folders: Vec<String>, folder: usize, review: Option<u64>, fonts: [Obj; 7], brush: Obj, list_brush: Obj, empty_note: bool, last_filter:String, scale:f32, theme:usize, draws:u32, pending_open:Option<String>, chip:usize, last_sel:usize }
impl Drop for Page { fn drop(&mut self) { unsafe { crate::DestroyWindow(self.window); for o in self.fonts.into_iter().chain([self.brush,self.list_brush]) { if !o.is_null() { crate::DeleteObject(o); } } } } }

pub fn page() -> Option<&'static mut Page> { app().library.as_mut() }
pub fn visible() -> bool { page().is_some_and(|p| crate::tab_index(p.tab) == Some(app().active)) }
pub unsafe fn search_cue() -> String { unsafe { page().map_or(String::new(), |p| crate::ui::cue_banner(GetDlgItem(p.window, SEARCH))) } }
pub fn glyph(tab:u64)->Option<&'static str>{
    app().library.iter().chain(app().library_parked.iter()).find(|p|p.tab==tab).map(|p|page_glyph(p.kind))
}
fn page_glyph(kind:Kind)->&'static str{match kind{Kind::Bookmarks=>"\u{E8A4}",Kind::History=>"\u{E81C}",Kind::Downloads=>"\u{E896}",Kind::Blocked=>"\u{EA18}"}}
fn route(kind:Kind)->&'static str{match kind{Kind::Bookmarks=>"raijin://bookmarks",Kind::History=>"raijin://history",Kind::Downloads=>"raijin://downloads",Kind::Blocked=>"raijin://blocked"}}
fn page_for_window(w:Obj)->Option<&'static mut Page>{
    if app().library.as_ref().is_some_and(|p|p.window==w){app().library.as_mut()}else{app().library_parked.iter_mut().find(|p|p.window==w)}
}
pub unsafe fn activate_tab(tab:u64){unsafe{
    if let Some(i)=app().library_parked.iter().position(|p|p.tab==tab){hide();let next=app().library_parked.remove(i);if let Some(old)=app().library.replace(next){app().library_parked.push(old);}}
    if page().is_some_and(|p|p.tab==tab){if page().is_some_and(|p|p.scale!=app().scale.max(0.5)||p.theme!=crate::theme::current()){chrome();}render();}
}}
pub unsafe fn detach() { let old = app().library.take(); drop(old);app().library_parked.clear(); }
pub unsafe fn detach_tab(tab:u64){if page().is_some_and(|p|p.tab==tab){drop(app().library.take());}else if let Some(i)=app().library_parked.iter().position(|p|p.tab==tab){drop(app().library_parked.remove(i));}}
pub unsafe fn hide() { unsafe { if let Some(p) = page() { if crate::GetForegroundWindow() == app().main && IsChild(p.window, crate::GetFocus()) != 0 { crate::SetFocus(app().edit); } crate::ShowWindow(p.window, 0); } } }

unsafe fn init_controls() {
    unsafe {
        static mut DONE: bool = false;
        if DONE { return; }
        let module = LoadLibraryExW(wide("comctl32.dll").as_ptr(), null_mut(), 0x800); // System32 only
        if module.is_null() { return; }
        let f = crate::GetProcAddress(module, b"InitCommonControlsEx\0".as_ptr());
        if f.is_null() { return; }
        let init: unsafe extern "system" fn(*const [u32; 2]) -> i32 = std::mem::transmute(f);
        init(&[8, 1]); // ICC_LISTVIEW_CLASSES
        DONE = true;
    }
}

pub unsafe fn show(bookmarks: bool) { unsafe { open_kind(if bookmarks { Kind::Bookmarks } else { Kind::History }) } }
pub unsafe fn show_downloads() { unsafe { crate::downloads::sync(); open_kind(Kind::Downloads); crate::downloads::seen(); } }
pub unsafe fn show_blocked() { unsafe { open_kind(Kind::Blocked) } }
// New log entries while the page is open (called when a page finishes loading).
pub unsafe fn blocked_changed() { unsafe { refresh_kind(Kind::Blocked); } }
// One native tab per management page; reselecting retains its filter and list scroll position.
unsafe fn open_kind(kind: Kind) {
    unsafe {
        let existing=app().library.iter().chain(app().library_parked.iter()).find(|p|p.kind==kind).map(|p|p.tab);
        if let Some(i)=existing.and_then(crate::tab_index){crate::select(i);return;}
        hide();if let Some(old)=app().library.take(){app().library_parked.push(old);}
        init_controls();
        crate::settings::hide(); crate::permissions::finish(false); crate::navigation::dismiss();
        let a = app();
        crate::fullscreen::end_page_unless(0); if a.active < a.tabs.len() { crate::set_visible(a.active, false); }
        a.next += 1; let tab = a.next;
        let mut t = crate::Tab::new(tab, None); t.internal = true; t.title = name(kind).into();t.url=route(kind).into(); a.tabs.push(t); a.active = a.tabs.len() - 1;
        let instance = crate::GetModuleHandleW(null()); let class = wide("RaijinLibrary");
        let wc = crate::WndClassEx { size: size_of::<crate::WndClassEx>() as u32, style: 0, proc_, cls: 0, wnd: 0, instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        let window = crate::CreateWindowExW(0x10000, class.as_ptr(), wide(name(kind)).as_ptr(), 0x52000000, 0, 0, 1, 1, a.main, null_mut(), instance, null_mut()); // WS_CHILD|VISIBLE|CLIPCHILDREN, CONTROLPARENT
        if window.is_null() { crate::close_tab(a.active); return; }
        app().library = Some(Page { tab, kind, window, shown: Vec::new(), rows:Vec::new(), folders:Vec::new(),folder:0,review:None,fonts: [null_mut(); 7], brush: null_mut(), list_brush: null_mut(), empty_note: false,last_filter:String::new(),scale:0.0,theme:usize::MAX,draws:0,pending_open:None, chip:0, last_sel:0 });
        let child = |class: &str, text: &str, style: u32, ex: u32, id: i32| crate::CreateWindowExW(ex, wide(class).as_ptr(), wide(text).as_ptr(), 0x50000000 | style, 0, 0, 1, 1, window, id as usize as *mut c_void, instance, null_mut());
        child("STATIC", "", 0x80, 0, TITLE); child("STATIC", "", 0x80, 0, SUB);
        let search = child("EDIT", "", 0x10080, 0, SEARCH); // WS_TABSTOP|ES_AUTOHSCROLL|WS_BORDER: ui::style draws a soft rounded outline there
        crate::ui::readable_cue(search);
        child("BUTTON", "Open", 0x10000, 0, OPEN); child("BUTTON", "Show in folder", 0x10000, 0, FOLDER); child("BUTTON", "Remove", 0x10000, 0, REMOVE);
        child("BUTTON", "Clear history\u{2026}", 0x10000, 0, CLEAR); child("BUTTON", "Export\u{2026}", 0x10000, 0, EXPORT); child("BUTTON", "Import bookmarks", 0x10000, 0, IMPORT);
        child("STATIC", "", 0x80, 0, NOTE);
        {
            child("STATIC", "Folders", 0x80, 0, FOLDERS_TITLE);
            crate::ui::style_one(child("COMBOBOX", "Bookmark folders", 0x210003, 0, FOLDERS_COMPACT));
        }
        {
            child("STATIC", "This file may harm your device", 0x80, 0, REVIEW_TITLE);
            child("STATIC", "", 0x80, 0, REVIEW_TEXT);
            crate::ui::style_one(child("BUTTON", "Keep file", 0x10000, 0, KEEP));
            crate::ui::style_one(child("BUTTON", "Delete file", 0x10000, 0, DELETE));
        }
        for (id, label, glyph) in RAIL { let b = child("BUTTON", label, 0x10002, 0, id); crate::ui::style_page_link(b, wide(glyph)[0]); } // manual check box: the current page
        for (id, label) in CHIPS { crate::ui::style_one(child("BUTTON", label, 0x10000, 0, id)); }
        let list = child("SysListView32", "", 0x10000 | 0x1 | 0x4 | 0x8 | 0x400 | 0x4000, 0, LIST); // TABSTOP|REPORT|SINGLESEL|SHOWSELALWAYS|NOCOLUMNHEADER; rounded, no sunken edge (WPF lists have no table header)
        hook_list(list);
        crate::SendMessageW(list, 0x1036, 0x20, 0x20); // LVS_EX_FULLROWSELECT
        for (i, (title, width)) in [("Entry", 900)].iter().enumerate() {
            let t = wide(title); let c = Column { mask: 0x7, fmt: 0, cx: crate::px(*width as f32), text: t.as_ptr(), max: 0, sub: i as i32 };
            crate::SendMessageW(list, 0x1061, i, &c as *const Column as isize); // LVM_INSERTCOLUMNW
        }
        for id in [OPEN,FOLDER,REMOVE,CLEAR,EXPORT,IMPORT]{crate::ui::style_one(GetDlgItem(window,id));} // The parent draws the padded rounded search frame.
        crate::SetWindowTextW(app().edit, wide(route(kind)).as_ptr());
        chrome(); render(); crate::layout(); crate::update_title(); crate::tabs::reveal(app().active);
        crate::SetFocus(GetDlgItem(window, SEARCH));
    }
}
fn name(kind: Kind) -> &'static str { match kind { Kind::Bookmarks => "Bookmarks", Kind::History => "History", Kind::Downloads => "Downloads", Kind::Blocked => "Blocked requests" } }

// Texts, fonts and colours for the current kind and theme.
unsafe fn chrome() {
    unsafe {
        let Some(p) = page() else { return };
        let w = p.window; let private = app().preferences.private;
        let (title, sub) = match p.kind {
            Kind::Bookmarks => ("Bookmarks", if private { "Changes in a private window last until it closes." } else { "" }),
            Kind::History => ("History", if private { "Private browsing history is not recorded." } else { "" }),
            Kind::Blocked => ("Blocked requests", "What Raijin stopped or changed in this window. Select a row to always allow or block that host on its site."),
            Kind::Downloads => ("Downloads", if private { "Download history stays in this private window. Saved files remain on disk." } else { "" }),
        };
        crate::SetWindowTextW(GetDlgItem(w, TITLE), wide(title).as_ptr());
        crate::SendMessageW(GetDlgItem(w, SEARCH), 0x1501, 1, wide(match p.kind{Kind::Bookmarks=>"Search bookmarks",Kind::History=>"Search history",Kind::Downloads=>"Search download history",Kind::Blocked=>"Search blocked requests"}).as_ptr() as isize); // EM_SETCUEBANNER
        for (id, _, _) in RAIL { crate::SendMessageW(GetDlgItem(w, id), 0xF1, usize::from(id == rail_id(p.kind)), 0); } // BM_SETCHECK
        for (id, _) in CHIPS { crate::ShowWindow(GetDlgItem(w, id), i32::from(p.kind == Kind::History)); crate::SendMessageW(GetDlgItem(w, id), 0xF4, usize::from(id == 340 + p.chip as i32), 1); } // BM_SETSTYLE: the active chip is the filled one
        for id in [FOLDERS_TITLE, FOLDERS_COMPACT] { crate::ShowWindow(GetDlgItem(w, id), i32::from(p.kind == Kind::Bookmarks)); }
        if p.kind != Kind::Downloads { for id in [REVIEW_TITLE, REVIEW_TEXT, KEEP, DELETE] { crate::ShowWindow(GetDlgItem(w, id), 0); } }
        crate::SetWindowTextW(GetDlgItem(w, SUB), wide(sub).as_ptr());
        let (bookmarks, downloads) = (p.kind == Kind::Bookmarks, p.kind == Kind::Downloads);
        for (id, show) in [(CLEAR, !bookmarks), (EXPORT, bookmarks), (IMPORT, bookmarks), (FOLDER, downloads || bookmarks)] { crate::ShowWindow(GetDlgItem(w, id), show as i32); }
        crate::SetWindowTextW(GetDlgItem(w, FOLDER), wide(if bookmarks { "Edit\u{2026}" } else { "Show in folder" }).as_ptr()); // Bookmarks: name and folder (the bookmark box)
        let blocked = p.kind == Kind::Blocked;
        crate::SetWindowTextW(GetDlgItem(w, CLEAR), wide(if blocked { "Clear log" } else if downloads { "Clear finished history" } else { "Clear browsing data" }).as_ptr());
        crate::SetWindowTextW(GetDlgItem(w, OPEN), wide(if blocked { "Always allow here" } else if p.kind == Kind::History { "Open page" } else { "Open" }).as_ptr());
        crate::SetWindowTextW(GetDlgItem(w, REMOVE), wide(if blocked { "Always block here" } else if p.kind == Kind::History { "Remove visit" } else { "Remove" }).as_ptr());
        EnableWindow(GetDlgItem(w, CLEAR), (downloads || blocked || !private) as i32);
        crate::SetWindowTextW(GetDlgItem(w,EXPORT),wide("Export bookmarks").as_ptr());
        let list = GetDlgItem(w, LIST);
        for o in p.fonts.into_iter().chain([p.brush,p.list_brush]) { if !o.is_null() { crate::DeleteObject(o); } }
        let s = app().scale.max(0.5);p.scale=s;p.theme=crate::theme::current();
        let font = |size: f32, weight| crate::CreateFontW(-(size * s) as i32, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        p.fonts = [font(32.0, 600), font(13.0, 400),font(13.0,600),font(11.0,400),crate::CreateFontW(-(16.0 * s) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, crate::ui::icon_quality(), 0, wide("Segoe Fluent Icons").as_ptr()),font(15.0,700),font(14.0,400)];
        p.brush = crate::CreateSolidBrush(crate::theme::app_bg()); p.list_brush = crate::CreateSolidBrush(crate::theme::surface());
        for id in [TITLE, SUB, SEARCH, OPEN, FOLDER, REMOVE, CLEAR, EXPORT, IMPORT, NOTE, LIST, FOLDERS_TITLE, FOLDERS_COMPACT, REVIEW_TITLE, REVIEW_TEXT, KEEP, DELETE, 340, 341, 342] {
            let font = match id { TITLE => 0, FOLDERS_TITLE | REVIEW_TITLE => 2, _ => 1 };
            crate::SendMessageW(GetDlgItem(w, id), 0x30, p.fonts[font] as usize, 1);
        }
        for (id, _, _) in RAIL { crate::SendMessageW(GetDlgItem(w, id), 0x30, p.fonts[6] as usize, 1); } // The side menu in the Settings menu's font (it had none, so Windows drew its old bold system font at one size)
        // Windows' modern list visual style (row selection and hover), dark for Midnight.
        crate::settings::set_theme(list, if crate::theme::dark() { "DarkMode_Explorer" } else { "Explorer" });        for m in [0x1001, 0x1026] { crate::SendMessageW(list, m, 0, crate::theme::app_bg() as isize); } // LVM_SETBKCOLOR, LVM_SETTEXTBKCOLOR
        crate::SendMessageW(list, 0x1024, 0, crate::theme::text() as isize); // LVM_SETTEXTCOLOR
        layout(w); crate::InvalidateRect(w, null(), 1); // The kind decides which buttons are placed
    }
}

// Local "yyyy-mm-dd" and the visit time in the user's own clock format ("3:08 PM"), or "Earlier" for history saved before 0.9.42.
fn visit_parts(secs: u64) -> (String, String, [u16; 8]) {
    let Some(utc)=secs.checked_mul(10_000_000).and_then(|value| value.checked_add(116_444_736_000_000_000)) else { return ("Earlier".into(), String::new(), [0; 8]); };
    if secs == 0 { return ("Earlier".into(), String::new(), [0; 8]); }
    unsafe {
        let mut local = 0u64; let mut st = [0u16; 8];
        if FileTimeToLocalFileTime(&utc, &mut local) == 0 || FileTimeToSystemTime(&local, &mut st) == 0 { return (bookmarks::iso(secs), String::new(), [0; 8]); }
        let mut buf = [0u16; 64];
        let n = GetTimeFormatEx(null(), 2, &st, null(), buf.as_mut_ptr(), 64); // TIME_NOSECONDS, user locale
        let time = if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { format!("{:02}:{:02}", st[4], st[5]) };
        (format!("{:04}-{:02}-{:02}", st[0], st[1], st[3]), time, st)
    }
}
// "Today", "Yesterday", or the long date in the user's format.
fn day_label((date, _, st): &(String, String, [u16; 8]), today: &str, yesterday: &str) -> String {
    if date == today { return "Today".into(); }
    if date == yesterday { return "Yesterday".into(); }
    if st[0] == 0 { return date.clone(); }
    let mut buf = [0u16; 96];
    let n = unsafe { GetDateFormatEx(null(), 2, st, null(), buf.as_mut_ptr(), 96, null()) }; // DATE_LONGDATE
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { date.clone() }
}
// The site a row belongs to ("work.example"), shown instead of the full address.
fn host(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    if !matches!(scheme, "http" | "https") { return url.to_string(); }
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}
fn filter_for(window:Obj) -> String {
    let mut buf = [0u16; 512]; let n = unsafe { crate::GetWindowTextW(GetDlgItem(window, SEARCH), buf.as_mut_ptr(), buf.len() as i32) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n]).trim().to_lowercase()
}
fn rows(kind: Kind, query: &str, folder: Option<&str>, reviewed: Option<u64>, chip: usize) -> Vec<(String, Row)> {
    let hit = |value: &str| query.is_empty() || value.to_lowercase().contains(query);
    match kind {
        Kind::Bookmarks => app().bookmarks.entries.iter()
            .filter(|entry| folder.is_none_or(|path| entry.folder == path))
            .filter(|entry| hit(&entry.title) || hit(&entry.url) || hit(&entry.folder))
            .map(|entry| (entry.url.clone(), Row {
                title: entry.title.clone(), url: entry.url.clone(), detail: entry.folder.clone(), group: String::new(), progress: None, header: false,
            })).collect(),
        Kind::History => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let (today, yesterday) = (visit_parts(now).0, visit_parts(now.saturating_sub(86_400)).0);
            let since = match chip { 2 => now.saturating_sub(7 * 86_400), _ => 0 };
            let mut day = (String::new(), String::new()); // the last date and its label: Windows writes a day's name once, not for every visit of that day
            app().history.entries.iter().filter(|entry| entry.2 >= since && (hit(&entry.1) || hit(&entry.0)))
                .map(|(url, title, at)| (url, title, visit_parts(*at))).filter(|(_, _, visit)| chip != 1 || visit.0 == today)
                .map(|(url, title, visit)| {
                    if day.0 != visit.0 { day = (visit.0.clone(), day_label(&visit, &today, &yesterday)); }
                    (url.clone(), Row { title: title.clone(), url: url.clone(), detail: visit.1, group: day.1.clone(), progress: None, header: false })
                })
                .collect()
        }
        Kind::Downloads => crate::downloads::grouped_entries(reviewed).into_iter()
            .filter(|(_, _, name, url, _, _)| hit(name) || hit(url))
            .map(|(group, id, title, url, detail, progress)| (id.to_string(), Row { title, url, detail, group: group.into(), progress, header: false })).collect(),
        Kind::Blocked => crate::reqlog::entries().into_iter()
            .filter(|entry| hit(&entry.url) || hit(&entry.site) || hit(entry.what))
            .map(|entry| (entry.id.to_string(), Row {
                title: format!("{} · {}", entry.what, entry.kind), url: entry.url,
                detail: format!("on {}", entry.site), group: String::new(), progress: None, header: false,
            })).collect(),
    }
}

unsafe fn sync_folders(page: &mut Page) {
    unsafe {
        let folders: Vec<_> = std::iter::once(String::new()).chain(app().bookmarks.folders()).collect();
        if folders == page.folders { return; }
        page.folder = page.folders.get(page.folder)
            .and_then(|selected| folders.iter().position(|path| path == selected)).unwrap_or(0);
        page.folders = folders;
        let control = GetDlgItem(page.window, FOLDERS_COMPACT);
        crate::SendMessageW(control, 0x000B, 0, 0);
        crate::SendMessageW(control, 0x014B, 0, 0);
        for (index, path) in page.folders.iter().enumerate() {
            let label = if index == 0 { "All bookmarks" } else { path };
            crate::SendMessageW(control, 0x0143, 0, wide(label).as_ptr() as isize);
        }
        crate::SendMessageW(control, 0x014E, page.folder, 0);
        crate::SendMessageW(control, 0x000B, 1, 0);
        crate::InvalidateRect(control, null(), 1);
    }
}
pub unsafe fn render(){unsafe{if let Some(w)=page().map(|p|p.window){render_page(w);}}}
// Refresh a model's native view even when parked: cleared history must not remain exposed in its list.
pub unsafe fn history_changed(){unsafe{refresh_kind(Kind::History);crate::home::data_changed();}}
pub unsafe fn bookmarks_changed(){unsafe{refresh_kind(Kind::Bookmarks);crate::home::data_changed();}}
pub unsafe fn data_changed(){unsafe{for kind in [Kind::Bookmarks,Kind::History,Kind::Downloads]{refresh_kind(kind);}crate::home::data_changed();}}
unsafe fn refresh_kind(kind:Kind){unsafe{
    if let Some(w)=app().library.iter().chain(app().library_parked.iter()).find(|p|p.kind==kind).map(|p|p.window){render_page(w);}
}}
unsafe fn render_page(window:Obj) {
    unsafe {
        let Some(p) = page_for_window(window) else { return };
        let list = GetDlgItem(p.window, LIST);if list.is_null(){return;}
        let q=filter_for(window);let top=if q==p.last_filter{crate::SendMessageW(list,0x1027,0,0).max(0)}else{0};p.last_filter=q;
        let selected=crate::SendMessageW(list,0x100C,usize::MAX,2);let keep=(selected>=0).then_some(selected as usize).and_then(|i|p.shown.get(i).cloned()); // Live download updates keep the selection
        crate::SendMessageW(list, 0x000B, 0, 0); // WM_SETREDRAW off
        crate::SendMessageW(list, 0x1009, 0, 0); // LVM_DELETEALLITEMS
        if p.kind == Kind::Bookmarks { sync_folders(p); }
        let folder = (p.folder != 0).then(|| p.folders[p.folder].as_str());
        let review = (p.kind == Kind::Downloads).then(|| crate::downloads::pending_review(p.review)).flatten();
        p.review = review.as_ref().map(|(id, _, _)| *id);
        let rows = rows(p.kind, &p.last_filter, folder, p.review, p.chip);
        p.shown.clear();
        p.rows.clear();
        let mut lines = Vec::new();
        for (key, row) in rows {
            if p.kind != Kind::Blocked && !row.group.is_empty() && lines.last().is_none_or(|(_, last): &(String, Row)| last.group != row.group) {
                lines.push((String::new(), Row { title: row.group.clone(), url: String::new(), detail: String::new(), group: row.group.clone(), progress: None, header: true }));
            }
            lines.push((key, row));
        }
        for (i, (key, row)) in lines.into_iter().enumerate() {
            let Row { title, url, detail, group, .. } = &row;
            let t = wide(&if row.header { group.clone() } else { format!("{}; {}; {}; {}",if title.is_empty(){url}else{title},url,detail,group) });
            let item = Item { mask: 1, item: i as i32, sub: 0, state: 0, state_mask: 0, text: t.as_ptr(), max: 0, image: 0, param: 0, indent: 0, group: 0, columns: 0, col_fmt: null_mut(), group_id: 0 };
            let at = crate::SendMessageW(list, 0x104D, 0, &item as *const Item as isize); // LVM_INSERTITEMW
            let _=at;
            p.shown.push(key);
            p.rows.push(row);
        }
        if !p.rows.is_empty() { select_row_for(p.window,keep.and_then(|k| p.shown.iter().position(|s| *s == k)).unwrap_or(0)); }
        if top>0&&!p.rows.is_empty(){crate::SendMessageW(list,0x1014,0,top*crate::px(row_height(p.kind)) as isize);}
        crate::SendMessageW(list, 0x000B, 1, 0); crate::InvalidateRect(list, null(), 1);
        let empty = if !p.rows.is_empty() { "" } else { match p.kind {
            Kind::Bookmarks => if p.last_filter.is_empty() && p.folder != 0 { "This folder is empty." } else if p.last_filter.is_empty() { "No bookmarks here yet. Use the star in the address bar to add one." } else { "No matching bookmarks." },
            Kind::History => if p.last_filter.is_empty() { "No history yet. Pages you visit appear here." } else { "No matching history." },
            Kind::Downloads if p.review.is_some() && p.last_filter.is_empty() => "",
            Kind::Downloads => if p.last_filter.is_empty() { "No downloads yet." } else { "No matching downloads." },
            Kind::Blocked => if p.last_filter.is_empty() { "Nothing blocked yet in this window." } else { "No matching requests." },
        } };
        if !empty.is_empty() || p.empty_note { crate::SetWindowTextW(GetDlgItem(p.window, NOTE), wide(empty).as_ptr()); p.empty_note = !empty.is_empty(); }
        for id in [OPEN, FOLDER, REMOVE] { EnableWindow(GetDlgItem(p.window, id), (!p.rows.is_empty()) as i32); }
        if p.kind == Kind::Downloads {
            EnableWindow(GetDlgItem(p.window, CLEAR), crate::downloads::any_finished() as i32);
            if let Some((_, name, site)) = review {
                crate::SetWindowTextW(GetDlgItem(p.window, REVIEW_TEXT), wide(&format!("{name} · {site}")).as_ptr());
            }
            for id in [REVIEW_TITLE, REVIEW_TEXT, KEEP, DELETE] {
                crate::ShowWindow(GetDlgItem(p.window, id), p.review.is_some() as i32);
            }
        }
        crate::ShowWindow(GetDlgItem(p.window,LIST),(!p.rows.is_empty()) as i32);
        for id in [OPEN,REMOVE,FOLDER]{crate::ShowWindow(GetDlgItem(p.window,id),(p.kind==Kind::Blocked&&id!=FOLDER&&!p.rows.is_empty()) as i32);} // The other pages act from the row itself
        counts(p.window);
        layout(p.window);
    }
}
fn grouped(n: usize) -> String { let s = n.to_string(); let mut out = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); } out.push(c); } out }
fn short(n: usize) -> String { if n >= 10_000 { format!("{}k", n / 1000) } else if n >= 1000 { format!("{:.1}k", n as f32 / 1000.0) } else { n.to_string() } }
// The menu counts ("History\t1,284": ui.rs draws the part after the tab on the right) and the page subtitle.
unsafe fn counts(window: Obj) {
    unsafe {
        let Some(p) = page_for_window(window) else { return };
        let private = app().preferences.private;
        let n = [app().history.entries.len(), app().bookmarks.entries.len(), crate::downloads::grouped_entries(None).len(), crate::reqlog::entries().len()];
        for (i, (id, _, _)) in RAIL.iter().enumerate() { crate::SetWindowTextW(GetDlgItem(window, *id), wide(&rail_text(i)).as_ptr()); }
        if !private {
            let sub = match p.kind {
                Kind::History => format!("{} {} you visited", grouped(n[0]), if n[0] == 1 { "page" } else { "pages" }),
                Kind::Bookmarks => format!("{} saved {}", grouped(n[1]), if n[1] == 1 { "page" } else { "pages" }),
                Kind::Downloads => format!("{} {} \u{b7} removing one from history keeps the file", grouped(n[2]), if n[2] == 1 { "download" } else { "downloads" }),
                Kind::Blocked => return,
            };
            crate::SetWindowTextW(GetDlgItem(window, SUB), wide(&sub).as_ptr());
        }
    }
}
// A menu entry's label with its count ("History\t1,284"); shared with the Extensions page.
pub(crate) fn rail_text(i: usize) -> String {
    let n = match i { 0 if !app().preferences.private => app().history.entries.len(), 1 => app().bookmarks.entries.len(), 2 => crate::downloads::grouped_entries(None).len(), 3 => crate::reqlog::entries().len(), 5 => crate::extensions::installed_count(), _ => 0 };
    if n > 0 { format!("{}\t{}", RAIL[i].1, short(n)) } else { RAIL[i].1.to_string() }
}
// What a menu entry opens from a page that is not a list page (Extensions).
pub(crate) unsafe fn rail_open(i: usize) {
    unsafe { match i { 0 => show(false), 1 => show(true), 2 => show_downloads(), 3 => show_blocked(), 4 => crate::settings::show(), 5 => crate::extensions::show(), 6 => crate::privacydata::show(true), _ => crate::settings::show_privacy() } }
}
// The menu's divider and section names, `dy` higher when the page has scrolled.
pub(crate) unsafe fn paint_rail(dc: Obj, rail: i32, bottom: i32, dy: i32, font: Obj) {
    unsafe {
        let px = crate::px;
        crate::ui::lines(dc, &[(rail as f32 - 0.5, 0.0), (rail as f32 - 0.5, bottom as f32)], crate::theme::line(), 1.0);
        let old = crate::SelectObject(dc, font); crate::SetBkMode(dc, 1); crate::SetTextColor(dc, crate::theme::muted());
        for (y, label) in [(px(18.0) - dy, "LIBRARY"), (px(18.0)+px(4.0*44.0)+px(40.0) - dy, "BROWSER")] {
            let mut r = Rect { left: px(26.0), top: y, right: rail, bottom: y+px(22.0) }; crate::DrawTextW(dc, wide(label).as_ptr(), -1, &mut r, 0x24);
        }
        crate::SelectObject(dc, old);
    }
}
// The menu switches this tab's page in place (or selects the tab that already shows that page).
unsafe fn switch_to(kind: Kind) {
    unsafe {
        let Some(p) = page() else { return };
        if p.kind == kind { return; }
        if let Some(i) = app().library.iter().chain(app().library_parked.iter()).find(|q| q.kind == kind).map(|q| q.tab).and_then(crate::tab_index) { crate::select(i); return; }
        p.kind = kind; p.chip = 0; p.review = None; p.folder = 0; p.last_filter.clear();
        let (tab, window) = (p.tab, p.window);
        if let Some(i) = crate::tab_index(tab) { let t = &mut app().tabs[i]; t.title = name(kind).into(); t.url = route(kind).into(); }
        crate::SetWindowTextW(GetDlgItem(window, SEARCH), wide("").as_ptr());
        crate::SetWindowTextW(app().edit, wide(route(kind)).as_ptr());
        chrome(); render(); crate::update_title(); crate::InvalidateRect(app().main, null(), 0);
        crate::SetFocus(GetDlgItem(window, SEARCH));
    }
}
unsafe fn note(text: &str) { unsafe { if let Some(p) = page() { p.empty_note = false; crate::SetWindowTextW(GetDlgItem(p.window, NOTE), wide(text).as_ptr()); } } }
unsafe fn select_row(i:usize){unsafe{if let Some(w)=page().map(|p|p.window){select_row_for(w,i);}}}
unsafe fn select_row_for(window:Obj,i: usize) {
    unsafe {
        // A day heading is not a choice: land on the entry next to it.
        let i = page_for_window(window).map_or(i, |p| if p.rows.get(i).is_some_and(|r| r.header) { if i + 1 < p.rows.len() { i + 1 } else { i.saturating_sub(1) } } else { i });
        let item = Item { mask: 0, item: 0, sub: 0, state: 3, state_mask: 3, text: null(), max: 0, image: 0, param: 0, indent: 0, group: 0, columns: 0, col_fmt: null_mut(), group_id: 0 }; // FOCUSED|SELECTED
        crate::SendMessageW(GetDlgItem(window, LIST), 0x102B, i, &item as *const Item as isize); // LVM_SETITEMSTATE
    }
}
// Fixture commands count entries; the list also holds day headings.
pub fn entry_line(entry: usize) -> usize { page().and_then(|p| p.shown.iter().enumerate().filter(|(_, k)| !k.is_empty()).nth(entry).map(|(i, _)| i)).unwrap_or(usize::MAX) }
fn selected() -> Option<usize> {
    let p = page()?;
    let i = unsafe { crate::SendMessageW(GetDlgItem(p.window, LIST), 0x100C, usize::MAX, 2) }; // LVM_GETNEXTITEM(-1, LVNI_SELECTED)
    (i >= 0 && p.shown.get(i as usize).is_some_and(|k| !k.is_empty())).then_some(i as usize)
}

pub unsafe fn open(index: Option<usize>) {
    unsafe {
        let Some(key) = index.or_else(selected).and_then(|i| page()?.shown.get(i).filter(|k| !k.is_empty()).cloned()) else { return };
        if page().is_some_and(|p| p.kind == Kind::Blocked) { rule_from_row(&key, false); return; }
        if page().is_some_and(|p| p.kind == Kind::Downloads) { if !crate::downloads::open_id(key.parse().unwrap_or(0), false) { note("This file is not finished, or it was moved or deleted."); } return; }
        crate::new_tab(Some(key));
    }
}
// Bookmarks page > Edit...: the bookmark box for the selected row.
pub unsafe fn edit_bookmark(index: Option<usize>) {
    unsafe {
        let Some(url) = index.or_else(selected).and_then(|i| page()?.shown.get(i).filter(|k| !k.is_empty()).cloned()) else { return };
        crate::bookmark_box::show(&url, false);
    }
}
pub unsafe fn show_folder(index: Option<usize>) {
    unsafe {
        let Some(key) = index.or_else(selected).and_then(|i| page()?.shown.get(i).filter(|k| !k.is_empty()).cloned()) else { return };
        if !crate::downloads::open_id(key.parse().unwrap_or(0), true) { note("This file is not finished, or it was moved or deleted."); }
    }
}
// Live updates from downloads while the Downloads page is shown; it is filled again when its tab is selected.
pub unsafe fn downloads_changed() { unsafe { if visible() && page().is_some_and(|p| p.kind == Kind::Downloads) { render(); } crate::home::data_changed(); } }
pub unsafe fn remove(index: Option<usize>) {
    unsafe {
        let Some(p) = page() else { return };
        let Some(i) = index.or_else(selected) else { return };
        let Some(url) = p.shown.get(i).filter(|k| !k.is_empty()).cloned() else { return };
        let result = match p.kind {
            Kind::Bookmarks => { let r = app().bookmarks.remove(&url); crate::bookmark_bar::changed(); r }
            Kind::History => { app().history.remove(&url); app().history.save() }
            Kind::Downloads => if crate::downloads::remove_id(url.parse().unwrap_or(0)) { Ok(()) } else { Err("A download in progress can't be removed; cancel it first.".to_string()) },
            Kind::Blocked => { rule_from_row(&url, true); return; }
        };
        match result { Ok(()) => { render(); select_row(i.min(page().map_or(0, |p| p.shown.len().saturating_sub(1)))); note(if page().is_some_and(|p| p.kind == Kind::Downloads) { "Removed from history. The file was kept." } else { "Removed." }); crate::InvalidateRect(app().main, null(), 0); } Err(e) => note(&e) }
    }
}
// Raijin's history only (as WPF): bookmarks and cookies stay. `confirmed` skips the question (fixture channel).
pub unsafe fn clear_history(confirmed: bool) {
    unsafe {
        if page().is_some_and(|p| p.kind == Kind::Blocked) { crate::reqlog::clear(); render(); note("Log cleared."); return; }
        if page().is_some_and(|p| p.kind == Kind::Downloads) { crate::downloads::clear(); render(); note("Finished downloads removed from history. Files were kept."); return; }
        if app().preferences.private || page().is_none_or(|p| p.kind == Kind::Bookmarks) { return; }
        if !confirmed && crate::MessageBoxW(app().main, wide("Delete your Raijin browsing history? Bookmarks and cookies will stay.").as_ptr(), wide("Clear history").as_ptr(), 0x34 | 0x100) != 6 { return; } // YESNO|WARNING, IDYES
        app().history.clear();
        crate::pagetools::forget_closed();
        let engine = crate::privacydata::clear(crate::privacydata::HISTORY); // the engine keeps its own visit database
        match app().history.save() { Ok(()) => { render(); note(if engine { "History cleared." } else { "History cleared here, but the web engine's own visit list could not be cleared." }); } Err(e) => note(&e) }
    }
}
pub unsafe fn export(to: Option<std::path::PathBuf>) {
    unsafe {
        let Some(path) = to.or_else(|| crate::pagetools::file_dialog(true, "Raijin-bookmarks.json", ("Raijin bookmarks", "*.json"), "json", "Export bookmarks")) else { return };
        let text = bookmarks::to_json(&app().bookmarks.entries);
        let result = crate::pagetools::write_file(&path, text.as_bytes(), "json", &app().data);
        match result { Ok(()) => note(&format!("Exported {} bookmarks.", app().bookmarks.entries.len())), Err(e) => note(&e) }
    }
}
pub unsafe fn import(from: Option<std::path::PathBuf>) {
    unsafe {
        let Some(path) = from.or_else(|| crate::pagetools::file_dialog(false, "", ("Raijin bookmarks", "*.json"), "json", "Import bookmarks")) else { return };
        let read = std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file() && m.len() <= bookmarks::MAX_BYTES).and_then(|_| std::fs::read(&path).ok()).and_then(|b| String::from_utf8(b).ok());
        let Some(text) = read else { note("Choose a Raijin bookmarks file up to 5 MB."); return };
        match bookmarks::from_json(text.trim_start_matches('\u{FEFF}')).and_then(|items| app().bookmarks.import(items)) {
            Ok(n) => { render(); note(&format!("Imported {n} bookmark{}.", if n == 1 { "" } else { "s" })); crate::bookmark_bar::changed(); }
            Err(e) => note(&e),
        }
    }
}
pub unsafe fn resize() {
    unsafe {
        let Some(p) = page() else { return };
        if !visible() { crate::ShowWindow(p.window, 0); return; }
        if p.scale!=app().scale.max(0.5){chrome();}
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut r);
        let rect=crate::page_rect();crate::MoveWindow(p.window,rect.left+crate::px(23.0),rect.top+crate::px(17.0),(rect.right-rect.left-crate::px(46.0)).max(1),(rect.bottom-rect.top-crate::px(34.0)).max(1),1);
        crate::ShowWindow(p.window, 1);layout(p.window);
    }
}
fn row_height(kind: Kind) -> f32 {
    match kind { Kind::Blocked => 47.0, Kind::Bookmarks | Kind::History => 72.0, Kind::Downloads => 78.0 }
}
// A site rule from a log row: the request's host is always allowed or blocked on the page's site (dynamic.rs). It applies to new requests, so the page needs a reload.
unsafe fn rule_from_row(key: &str, block: bool) {
    unsafe {
        let Some(e) = key.parse().ok().and_then(crate::reqlog::find) else { note("That entry is no longer in the log."); return };
        let rule = crate::dynamic::Rule { site: e.site.clone(), dest: e.host.clone(), kind: "*".into(), block };
        if !crate::dynamic::add(rule.clone()) { note("This site or host can't be used in a rule, or there are too many rules."); return; }
        let kept = app().preferences.private || crate::dynamic::remember(&app().data, &rule);
        if !kept { note("The rule applies now but could not be saved for next time."); return; }
        note(&format!("{} {} on {}. Reload the page to apply.", if block { "Now blocking" } else { "Now allowing" }, e.host, e.site));
    }
}
struct Layout {
    width: i32,
    search: crate::ui::Rect,
    tools: i32,
    review: Option<crate::ui::Rect>,
    list_y: i32,
    folder_y: i32,
}
// Title and subtitle on the left with the page's own buttons on the right (they move under the search box when narrow),
// a search box, the list, and a details card for the selected row: beside the list when wide, under it when tall enough.
// Concept A: an optional side menu, then title and subtitle with the page's buttons on the right, a search box,
// History's chips (or the Bookmarks folder picker) and the list of rounded cards. Positions are relative to the content area.
fn geometry(kind: Kind, width: i32, _height: i32, review: bool, _populated: bool) -> Layout {
    let px = crate::px;
    let search_top = px(84.0);
    let tool_width = px(match kind { Kind::Bookmarks => 252.0, _ => 176.0 });
    let tools_top = width >= tool_width + px(240.0);
    let search_width = if width < px(560.0) { width } else { (width * 66 / 100).clamp(px(360.0), px(760.0)).min(width) };
    let search = crate::ui::Rect { left: 0, top: search_top, right: search_width, bottom: search_top+px(44.0) };
    let tools = if tools_top { px(10.0) } else { search.bottom+px(8.0) };
    let mut list_y = if tools_top { search.bottom+px(14.0) } else { tools+px(48.0) };
    if kind == Kind::History { list_y += px(32.0); } // just under the chips: the first day heading brings its own space
    if kind == Kind::Downloads { list_y -= px(12.0); }
    let review = review.then(|| {
        let top = list_y;
        list_y += px(112.0);
        crate::ui::Rect { left: 0, top, right: width, bottom: list_y-px(10.0) }
    });
    let folder_y = list_y;
    if kind == Kind::Bookmarks { list_y += px(46.0); }
    Layout { width, search, tools, review, list_y, folder_y }
}
fn rail_id(kind: Kind) -> i32 { match kind { Kind::History => 330, Kind::Bookmarks => 331, Kind::Downloads => 332, Kind::Blocked => 333 } }
pub(crate) fn rail_width(page_width: i32) -> i32 { if page_width >= crate::px(820.0) { crate::px(RAIL_WIDTH) } else { 0 } }
fn glyph_for(kind: Kind) -> &'static str { match kind { Kind::Bookmarks => "\u{E734}", Kind::Downloads => "\u{E8A5}", _ => "\u{E774}" } } // star, document, globe
// A rounded icon tile like the page rows in the approved design (2026-12-07).
// Sites get their first letter (as Edge shows for a site without an icon), downloads get Windows' icon for the file type.
// A site's own steady colour, picked from its name (no site icons are fetched or stored).
pub(crate) fn site_color(host: &str) -> u32 {
    const PALETTE: [u32; 10] = [0x5865F2, 0x2E9E5B, 0xE5533D, 0xE07B1F, 0x8E5CF7, 0x1F9ED1, 0xD6457A, 0x2F8F80, 0xB0841B, 0x56688C];
    let h = host.bytes().fold(2_166_136_261u32, |h, b| (h ^ b as u32).wrapping_mul(16_777_619));
    crate::rgb(PALETTE[(h % PALETTE.len() as u32) as usize])
}
// Sites get a coloured tile with their first letter, downloads get Windows' icon for the file type.
unsafe fn icon_tile(dc: Obj, fonts: &[Obj; 7], kind: Kind, row: Option<&Row>, left: i32, top: i32, size: i32, accent: bool) {
    unsafe {
        let r = crate::ui::Rect { left, top, right: left+size, bottom: top+size };
        if kind == Kind::Downloads && let Some(row) = row {
            crate::ui::round_rect(dc, &r, 9.0 * app().scale, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0)));
            let icon = file_icon(&row.title);
            if !icon.is_null() { let s = (size * 2 / 3).max(16); DrawIconEx(dc, left+(size-s)/2, top+(size-s)/2, icon, s, s, 0, null_mut(), 3); return; }
        }
        let site = row.filter(|_| matches!(kind, Kind::History | Kind::Bookmarks)).map(|r| host(&r.url))
            .filter(|h| !h.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '[' | ']'))); // addresses like 127.0.0.1 keep the globe
        let letter = site.as_ref().and_then(|h| h.chars().find(|c| c.is_alphanumeric())).map(|c| c.to_uppercase().to_string());
        match (&site, &letter) {
            (Some(h), Some(_)) => crate::ui::round_rect(dc, &r, 9.0 * app().scale, Some(site_color(h)), None),
            _ => crate::ui::round_rect(dc, &r, 9.0 * app().scale, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0))),
        }
        let old = crate::SelectObject(dc, if letter.is_some() { fonts[5] } else { fonts[4] });
        crate::SetBkMode(dc, 1);
        crate::SetTextColor(dc, if letter.is_some() { 0xFFFFFF } else if accent { crate::theme::accent() } else { crate::theme::text() });
        let mut rr = Rect { left, top, right: left+size, bottom: top+size };
        crate::DrawTextW(dc, wide(letter.as_deref().unwrap_or(glyph_for(kind))).as_ptr(), -1, &mut rr, 0x25);
        crate::SelectObject(dc, old);
    }
}
unsafe fn paint_header(window: Obj, dc: Obj) {
    unsafe {
        let Some(p) = page_for_window(window) else { return; };
        let px = crate::px;
        let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        crate::GetClientRect(window, &mut rect);
        crate::FillRect(dc, &rect, p.brush);
        let rail = rail_width(rect.right);
        let ox = if rail > 0 { rail + px(36.0) } else { 0 };
        if rail > 0 { paint_rail(dc, rail, rect.bottom, 0, crate::ui::cached_font(px(12.0), 600, "Segoe UI")); }
        let g = geometry(p.kind, (rect.right - ox - if rail > 0 { px(36.0) } else { 0 }).max(1), rect.bottom, p.review.is_some(), !p.rows.is_empty());
        let shift = |r: crate::ui::Rect| crate::ui::Rect { left: r.left+ox, right: r.right+ox, ..r };
        let search = shift(g.search);
        crate::ui::round_rect(dc, &search, 12.0 * app().scale, Some(crate::theme::surface()), Some((
            if crate::GetFocus() == GetDlgItem(window, SEARCH) { crate::theme::accent() } else { crate::theme::line() }, 1.0,
        )));
        let old = crate::SelectObject(dc, p.fonts[4]); crate::SetBkMode(dc, 1); crate::SetTextColor(dc, crate::theme::muted());
        let mut gr = Rect { left: search.left+px(14.0), top: search.top, right: search.left+px(36.0), bottom: search.bottom };
        crate::DrawTextW(dc, wide("\u{E721}").as_ptr(), -1, &mut gr, 0x25);
        crate::SelectObject(dc, p.fonts[3]);
        let key = crate::ui::Rect { left: search.right-px(60.0), top: search.top+px(12.0), right: search.right-px(12.0), bottom: search.bottom-px(12.0) };
        crate::ui::round_rect(dc, &key, 5.0 * app().scale, None, Some((crate::theme::line(), 1.0)));
        let mut kr = Rect { left: key.left, top: key.top, right: key.right, bottom: key.bottom };
        crate::DrawTextW(dc, wide("Ctrl F").as_ptr(), -1, &mut kr, 0x25);
        crate::SelectObject(dc, old);
        if let Some(panel) = g.review { crate::ui::page_panel(dc, &shift(panel), crate::theme::surface()); }
    }
}
fn row_bounds(rows: &[Row], index: usize, rect: Rect) -> (bool, i32, i32) {
    let starts_group = !rows[index].group.is_empty() && index.checked_sub(1)
        .is_none_or(|previous| rows[previous].group != rows[index].group);
    let top = rect.top + if starts_group { crate::px(22.0) } else { 0 };
    let mid = top+(rect.bottom-top)/2;
    (starts_group, top, mid)
}

// Where a row's three action buttons sit (Open, Bookmark or Edit or Show in folder, Remove), right to left from the card edge.
fn action_rects(rect: Rect, top: i32, bottom: i32) -> [Rect; 3] {
    let px = crate::px; let size = px(32.0); let mid = top + (bottom - top) / 2;
    let at = |i: i32| { let right = rect.right - px(16.0) - i * (size + px(6.0)); Rect { left: right - size, top: mid - size / 2, right, bottom: mid + size / 2 } };
    [at(2), at(1), at(0)]
}
// The part of a row inside its card: below the group heading, above the card's bottom margin.
fn row_area(rows: &[Row], index: usize, rect: Rect) -> (bool, i32, i32, bool) {
    let px = crate::px;
    let first = index == 0 || rows[index - 1].header;
    let last = rows.get(index + 1).is_none_or(|next| next.header);
    (first, rect.top + if index == 0 { px(2.0) } else { 0 }, rect.bottom - if last { px(2.0) } else { 0 }, last)
}
unsafe fn draw_row(parent: Obj, d: &DrawItem) {
    unsafe {
        if d.id != LIST as u32 { return; }
        let Some(p) = page_for_window(parent) else { return; };
        let index = d.item as usize;
        let Some(row) = p.rows.get(index) else { return; };
        let px = crate::px;
        crate::FillRect(d.dc, &d.rect, p.brush);
        crate::SetBkMode(d.dc, 1);
        let selected = d.state & 1 != 0;
        let text = |font: Obj, color: u32, value: &str, mut rect: Rect, flags: u32| {
            let old = crate::SelectObject(d.dc, font);
            crate::SetTextColor(d.dc, color);
            crate::DrawTextW(d.dc, wide(value).as_ptr(), -1, &mut rect, flags | 0x8800);
            crate::SelectObject(d.dc, old);
        };
        if p.kind == Kind::Blocked {
            let (_, top, mid) = row_bounds(&p.rows,index,d.rect);
            crate::FillRect(d.dc,&Rect{left:d.rect.left,top,right:d.rect.right,bottom:d.rect.bottom},p.list_brush);
            if selected { crate::ui::round_rect(d.dc,&crate::ui::Rect{left:d.rect.left+1,top:top+1,right:d.rect.right-1,bottom:d.rect.bottom-1},9.0*app().scale,Some(crate::theme::selected()),(d.state&0x10!=0).then(||(crate::theme::accent(),1.0))); }
            text(p.fonts[2], crate::theme::text(), &row.title, Rect { left:d.rect.left+px(12.0), top:mid-px(18.0), right:d.rect.right-px(12.0), bottom:mid }, 0x24);
            text(p.fonts[3], crate::theme::muted(), &format!("{} \u{b7} {}", row.detail, row.url), Rect { left:d.rect.left+px(12.0), top:mid, right:d.rect.right-px(12.0), bottom:mid+px(17.0) }, 0x24);
            p.draws += 1; return;
        }
        if row.header {
            let old = crate::SelectObject(d.dc, p.fonts[2]);
            let mut size = [0i32; 2]; GetTextExtentPoint32W(d.dc, wide(&row.title).as_ptr(), row.title.encode_utf16().count() as i32, size.as_mut_ptr());
            crate::SelectObject(d.dc, old);
            let band = Rect { left: d.rect.left + px(2.0), top: d.rect.bottom - px(36.0), right: d.rect.right, bottom: d.rect.bottom - px(8.0) };
            text(p.fonts[2], crate::theme::muted(), &row.title, band, 0x24);
            let y = ((band.top + band.bottom) / 2) as f32 + 0.5;
            crate::ui::lines(d.dc, &[((band.left + size[0] + px(12.0)) as f32, y), ((d.rect.right - px(2.0)) as f32, y)], crate::theme::line(), 1.0);
            p.draws += 1; return;
        }
        let (first, top, bottom, last) = row_area(&p.rows, index, d.rect);
        let card = crate::ui::Rect { left: d.rect.left, top, right: d.rect.right - px(2.0), bottom };
        let saved = crate::SaveDC(d.dc);
        if saved != 0 {
            crate::IntersectClipRect(d.dc, card.left, card.top, card.right, card.bottom);
            let panel = crate::ui::Rect { top: if first { card.top } else { card.top - px(20.0) }, bottom: if last { card.bottom } else { card.bottom + px(20.0) }, ..card };
            crate::ui::round_rect(d.dc, &crate::ui::Rect { left: panel.left, top: panel.top, right: panel.right - 1, bottom: panel.bottom - 1 }, 14.0 * app().scale, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0)));
            if selected {
                let inner = crate::ui::Rect { left: card.left + 1, top: card.top + if first { 1 } else { 0 }, right: card.right - 2, bottom: card.bottom - if last { 2 } else { 0 } };
                crate::ui::round_rect(d.dc, &crate::ui::Rect { top: if first { inner.top } else { inner.top - px(16.0) }, bottom: if last { inner.bottom } else { inner.bottom + px(16.0) }, ..inner }, 13.0 * app().scale, Some(crate::theme::selected()), None);
                if d.state & 0x10 != 0 { crate::ui::lines(d.dc, &[(card.left as f32 + 1.5, (card.top + px(12.0)) as f32), (card.left as f32 + 1.5, (card.bottom - px(12.0)) as f32)], crate::theme::accent(), 3.0 * app().scale); }
            }
            if !first { crate::ui::lines(d.dc, &[((card.left + px(18.0)) as f32, card.top as f32 + 0.5), ((card.right - px(18.0)) as f32, card.top as f32 + 0.5)], crate::theme::line(), 1.0); }
            crate::RestoreDC(d.dc, saved);
        }
        let mid = top + (bottom - top) / 2;
        let tile = px(36.0);
        icon_tile(d.dc, &p.fonts, p.kind, Some(row), card.left+px(18.0), mid-tile/2, tile, selected);
        let x = card.left + px(68.0);
        let actions = action_rects(d.rect, top, bottom);
        let mut right = actions[0].left - px(14.0);
        if !row.detail.is_empty() && p.kind == Kind::History && right - x >= px(240.0) {
            text(p.fonts[1], crate::theme::muted(), &row.detail, Rect { left: right-px(90.0), top, right, bottom }, 0x26);
            right -= px(100.0);
        }
        let title_top = mid - px(if row.progress.is_some() { 25.0 } else { 19.0 });
        let subtitle_top = title_top + px(20.0);
        text(p.fonts[2], crate::theme::text(), if row.title.is_empty() { &row.url } else { &row.title }, Rect { left:x, top:title_top, right, bottom:subtitle_top }, 0x24);
        let info = match p.kind {
            Kind::Downloads => if card.right-card.left >= px(330.0) { format!("{} \u{b7} {}", row.detail, host(&row.url)) } else { row.detail.clone() },
            Kind::Bookmarks if !row.detail.is_empty() => format!("{} \u{b7} {}", host(&row.url), row.detail),
            _ => host(&row.url),
        };
        text(p.fonts[1], crate::theme::muted(), &info, Rect { left:x, top:subtitle_top, right, bottom:subtitle_top+px(18.0) }, 0x24);
        if let Some(progress) = row.progress {
            let track = crate::ui::Rect { left: x, top: subtitle_top+px(20.0), right: right.min(x+px(300.0)), bottom: subtitle_top+px(23.0) };
            crate::ui::round_rect(d.dc, &track, app().scale*2.0, Some(crate::theme::line()), None);
            let fill = ((track.right-track.left) as f32*progress).round() as i32;
            if fill > 0 { crate::ui::round_rect(d.dc, &crate::ui::Rect { right: track.left+fill, ..track }, app().scale*2.0, Some(crate::theme::accent()), None); }
        }
        let starred = p.kind == Kind::History && app().bookmarks.contains(&row.url);
        let glyphs = match p.kind { Kind::Bookmarks => ["\u{E8A7}", "\u{E70F}", "\u{E74D}"], Kind::Downloads => ["\u{E8A7}", "\u{E838}", "\u{E74D}"], _ => ["\u{E8A7}", if starred { "\u{E735}" } else { "\u{E734}" }, "\u{E74D}"] };
        for (r, glyph) in actions.iter().zip(glyphs) {
            if selected { crate::ui::round_rect(d.dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 8.0 * app().scale, Some(crate::theme::app_bg()), Some((crate::theme::line(), 1.0))); }
            let color = if glyph == "\u{E735}" { crate::theme::accent() } else if selected { crate::theme::text() } else { crate::theme::muted() };
            text(p.fonts[4], color, glyph, Rect { ..*r }, 0x25);
        }
        p.draws += 1;
    }
}
unsafe fn layout(window: Obj) {
    unsafe {
        let Some(p) = page_for_window(window) else { return; };
        let mut rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        crate::GetClientRect(window, &mut rect);
        let px = crate::px;
        let rail = rail_width(rect.right);
        let ox = if rail > 0 { rail + px(36.0) } else { 0 };
        let content = (rect.right - ox - if rail > 0 { px(36.0) } else { 0 }).max(1);
        let g = geometry(p.kind, content, rect.bottom, p.review.is_some(), !p.rows.is_empty());
        let place = |id, x: i32, y, width: i32, height: i32| { crate::MoveWindow(GetDlgItem(window,id), x+ox, y, width.max(1), height.max(1), 1); };
        for (i, (id, _, _)) in RAIL.iter().enumerate() {
            let h = GetDlgItem(window, *id);
            crate::ShowWindow(h, i32::from(rail > 0));
            let y = px(44.0) + px(44.0) * i as i32 + if i >= 4 { px(40.0) } else { 0 };
            crate::MoveWindow(h, px(12.0), y, rail - px(24.0), px(40.0), 1);
        }
        let tools_top = g.tools < g.search.top;
        let title_width = if tools_top { g.width - px(if p.kind == Kind::Bookmarks { 260.0 } else { 184.0 }) } else { g.width };
        place(TITLE, 0, px(8.0), title_width, px(46.0));
        place(SUB, 0, px(54.0), g.width, px(24.0)); // below the page buttons, so it may use their width too
        crate::ShowWindow(GetDlgItem(window, SUB), 1);
        place(SEARCH, px(44.0), g.search.top+px(11.0), g.search.right-px(44.0)-px(72.0), px(22.0));
        match p.kind {
            Kind::Bookmarks => {
                let button = px(122.0).min((g.width-px(8.0))/2);
                let x = if tools_top { g.width-2*button-px(8.0) } else { 0 };
                place(IMPORT, x, g.tools, button, px(36.0));
                place(EXPORT, x+button+px(8.0), g.tools, button, px(36.0));
            }
            _ => { let w = px(if p.kind == Kind::Blocked { 109.0 } else { 176.0 }).min(g.width); place(CLEAR, if tools_top { g.width-w } else { 0 }, g.tools, w, px(36.0)); }
        }
        let mut chip_x = 0;
        for (id, label) in CHIPS { let w = px(28.0 + 7.4 * label.len() as f32); place(id, chip_x, g.search.bottom+px(12.0), w, px(32.0)); chip_x += w + px(8.0); }
        if let Some(card) = g.review {
            let inset = px(12.0);
            place(REVIEW_TITLE, inset, card.top+px(8.0), g.width-2*inset, px(19.0));
            place(REVIEW_TEXT, inset, card.top+px(29.0), g.width-2*inset, px(20.0));
            let button = px(86.0).min((g.width-2*inset-px(8.0))/2).max(1);
            let right = g.width-inset;
            place(KEEP, right-2*button-px(8.0), card.top+px(58.0), button, px(33.0));
            place(DELETE, right-button, card.top+px(58.0), button, px(33.0));
        }
        let populated = !p.rows.is_empty();
        let blocked = p.kind == Kind::Blocked;
        let footer = if populated && blocked { px(49.0) } else { px(36.0) };
        let list_height = (rect.bottom-g.list_y-footer).max(px(38.0));
        let list_width = g.width.min(px(1100.0));
        if p.kind == Kind::Bookmarks {
            place(FOLDERS_TITLE, 0, g.folder_y+px(3.0), px(59.0), px(24.0));
            place(FOLDERS_COMPACT, px(64.0), g.folder_y, (list_width-px(64.0)).min(px(332.0)), px(200.0));
        }
        place(LIST, 0, g.list_y, list_width, list_height);
        let list = GetDlgItem(window, LIST);
        let mut client = rect;
        crate::GetClientRect(list, &mut client);
        crate::SendMessageW(list, 0x101E, 0, (client.right-1).max(1) as isize);
        if populated && blocked {
            let below = g.list_y+list_height+px(4.0);
            let mut x = 0;
            for id in [OPEN,REMOVE] { place(id, x, below, px(124.0), px(34.0)); x += px(132.0); }
            place(NOTE, x+px(4.0), below+px(5.0), g.width-x-px(4.0), px(34.0));
        } else if populated {
            place(NOTE, 0, g.list_y+list_height+px(6.0), list_width, px(26.0));
        } else {
            place(NOTE, 0, g.list_y+match p.kind{Kind::History=>px(12.0),Kind::Downloads=>px(9.0),_=>0}, g.width, px(42.0)); // clear of the filter buttons
        }
        crate::InvalidateRect(window, null(), 1);
    }
}
unsafe extern "system" fn proc_(h: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x8052=>{if page().is_some_and(|p|p.window==h){select_row_for(h,w);crate::SendMessageW(GetDlgItem(h,LIST),0x1013,w,0);}0} // LVM_ENSUREVISIBLE
            0x8050=>{let key=page_for_window(h).and_then(|p|p.pending_open.take());if visible()&&page().is_some_and(|p|p.window==h){if let Some(index)=key.and_then(|key|page()?.shown.iter().position(|k|k==&key)){open(Some(index));}}0}
            0x0005 => { layout(h); 0 }
            0x0014 => { paint_header(h,w as Obj);1 }
            0x002C=>{let m=&mut *(l as *mut MeasureItem);if m.id==LIST as u32{m.height=crate::px(page_for_window(h).map_or(47.0,|p|row_height(p.kind))) as u32;return 1;}0},
            0x002B=>{draw_row(h,&*(l as *const DrawItem));1},
            0x0133 | 0x0134 | 0x0135 | 0x0138 => { // The list and inputs use the same surface as the rows.
                let Some(p) = page_for_window(h) else { return 0 };
                let edit = matches!(msg,0x0133|0x0134);
                let review = [REVIEW_TITLE, REVIEW_TEXT, KEEP, DELETE].into_iter().any(|id| GetDlgItem(h,id) == l as Obj);
                let muted = [SUB, NOTE, REVIEW_TEXT].into_iter().any(|id| GetDlgItem(h,id) == l as Obj);
                crate::SetTextColor(w as Obj, if muted { crate::theme::muted() } else { crate::theme::text() });
                crate::SetBkColor(w as Obj,if edit || review{crate::theme::surface()}else{crate::theme::app_bg()});
                (if edit || review { p.list_brush } else { p.brush }) as isize
            }
            0x0111 => { // WM_COMMAND
                if page().is_none_or(|p|p.window!=h){return 0;}
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (FOLDERS_COMPACT, 1) => {
                        let index = crate::SendMessageW(GetDlgItem(h,id), 0x0147, 0, 0);
                        if let Some(p) = page().filter(|p| index >= 0 && (index as usize) < p.folders.len()) {
                            p.folder = index as usize;
                            let list = GetDlgItem(h,LIST);
                            crate::SendMessageW(list, 0x1013, 0, 0); // LVM_ENSUREVISIBLE
                            render();
                        }
                    }
                    (330..=333, 0) => switch_to([Kind::History, Kind::Bookmarks, Kind::Downloads, Kind::Blocked][(id - 330) as usize]),
                    (334, 0) => crate::settings::show(),
                    (335, 0) => crate::privacydata::show(true),
                    (336, 0) => crate::settings::show_privacy(),
                    (337, 0) => crate::extensions::show(),
                    (340..=342, 0) => if let Some(p) = page() { p.chip = (id - 340) as usize; chrome(); render(); },
                    (KEEP | DELETE, 0) => {
                        if let Some(download) = page().and_then(|p| p.review) {
                            crate::downloads::answer_review(download, id == KEEP);
                        }
                    }
                    (SEARCH, 0x0100|0x0200)=>{crate::InvalidateRect(h,null(),1);},
                    (SEARCH, 0x0300) => render(), // EN_CHANGE
                    (OPEN, 0) | (1, 0) => {queue_open(None);}, // Enter on the list arrives as IDOK
                    (FOLDER, 0) => if page().is_some_and(|p| p.kind == Kind::Bookmarks) { edit_bookmark(None) } else { show_folder(None) }, (REMOVE, 0) => remove(None), (CLEAR, 0) => if page().is_some_and(|p| p.kind == Kind::History) { crate::privacydata::show(false) } else { clear_history(false) }, (EXPORT, 0) => export(None), (IMPORT, 0) => import(None),
                    _ => {}
                }
                0
            }
            0x004E => { // WM_NOTIFY from the list: activate opens, Delete removes
                let n = &*(l as *const NmHdr);
                if n.id as i32==LIST&&n.code==-12{ // NM_CUSTOMDRAW: Windows' list theme draws a column line in the empty space below the last row; cover it
                    #[repr(C)] struct CustomDraw{head:NmHdr,stage:u32,dc:Obj}
                    let d=&*(l as *const CustomDraw);
                    if d.stage==1{return 0x10;} // CDDS_PREPAINT: CDRF_NOTIFYPOSTPAINT
                    if d.stage==2&&let Some(p)=page_for_window(h){
                        let mut space=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(n.from,&mut space);
                        let count=crate::SendMessageW(n.from,0x1004,0,0); // LVM_GETITEMCOUNT
                        let mut last=Rect{left:0,top:0,right:0,bottom:0}; // LVIR_BOUNDS
                        if count>0&&crate::SendMessageW(n.from,0x100E,count as usize-1,&mut last as *mut Rect as isize)!=0&&last.bottom<space.bottom{
                            space.top=last.bottom.max(0);space.left=space.right-crate::px(8.0);crate::FillRect(d.dc,&space,p.brush);
                        }
                    }
                    return 0;
                }
                if n.id as i32==LIST&&visible()&&page().is_some_and(|p|p.window==h){match n.code{
                    -2=>{
                        let act=&*(l as *const NmActivate);
                        let mut hit=HitTest{point:act.point,flags:0,item:-1,sub:0,group:0};
                        let index=crate::SendMessageW(n.from,0x1039,0,&mut hit as *mut HitTest as isize);
                        let mut rect=Rect{left:0,top:0,right:0,bottom:0}; // LVIR_BOUNDS
                        if index>=0 && crate::SendMessageW(n.from,0x100E,index as usize,&mut rect as *mut Rect as isize)!=0 {
                            let p=page().unwrap();
                            let index=index as usize;
                            if index < p.rows.len() && !p.rows[index].header {
                                if p.kind == Kind::Blocked { let (_,top,_)=row_bounds(&p.rows,index,rect); if act.point[1]>=top { queue_open(Some(index)); } }
                                else {
                                    let (_,top,bottom,_)=row_area(&p.rows,index,rect);
                                    let [x,y]=act.point;
                                    let hit=action_rects(rect,top,bottom).iter().position(|r| x>=r.left&&x<r.right&&y>=r.top&&y<r.bottom);
                                    match (hit,p.kind) {
                                        (Some(0),_) => { queue_open(Some(index)); }
                                        (Some(1),Kind::Bookmarks) => edit_bookmark(Some(index)),
                                        (Some(1),Kind::Downloads) => show_folder(Some(index)),
                                        (Some(1),_) => { let (url,title)=(p.rows[index].url.clone(),p.rows[index].title.clone()); if let Err(e)=app().bookmarks.toggle(&url,&title){note(&e);} crate::bookmark_bar::changed(); refresh_kind(Kind::Bookmarks); crate::InvalidateRect(n.from,null(),0); }
                                        (Some(2),_) => remove(Some(index)),
                                        _ => {}
                                    }
                                }
                            }
                        }
                    },
                                        -101=>{
                        let change=&*(l as *const NmActivate);
                        if change.new&2!=0&&change.old&2==0&&change.item>=0{let p=page().unwrap();let i=change.item as usize;
                            if p.rows.get(i).is_some_and(|r|r.header){
                                let next=if i<p.last_sel&&i>0{i-1}else if i+1<p.rows.len(){i+1}else{i.saturating_sub(1)};
                                crate::PostMessageW(h,0x8052,next,0);
                            }else{p.last_sel=i;}}
                    },
                    -114=>{queue_open(None);},-155 if (*(l as *const NmKey)).key==0x2E=>remove(None),-155 if (*(l as *const NmKey)).key==0x71&&page().is_some_and(|p|p.kind==Kind::Bookmarks)=>edit_bookmark(None), // F2 edits
                    _=>{}
                }}
                0
            }
            _ => crate::DefWindowProcW(h, msg, w, l),
        }
    }
}
// Tab and shortcut handling while the page is shown.
pub unsafe fn dialog_message(msg: &mut Msg) -> bool {
    unsafe {
        let Some(p) = page() else { return false };
        if !visible() { return false; }
        let m = &*(msg as *const crate::Msg);
        if m.hwnd != p.window && IsChild(p.window, m.hwnd) == 0 { return false; }
        if m.message == 0x100 && m.wparam == 0x46 && crate::GetKeyState(0x11) < 0 && crate::GetKeyState(0x10) >= 0 && !crate::typed_with_altgr(true) { let s = GetDlgItem(p.window, SEARCH); crate::SetFocus(s); crate::SendMessageW(s, 0xB1, 0, -1); return true; }
        if (m.message == 0x100 || m.message == 0x104) && (crate::GetKeyState(0x11) < 0 || m.message == 0x104 || m.wparam == 0x74 || m.wparam == 0x7B) {
            if crate::shortcut(m.wparam as u32, crate::GetKeyState(0x11) < 0, crate::GetKeyState(0x10) < 0, m.message == 0x104) { return true; }
        }
        // Down from the filter box moves into the list.
        if m.message == 0x100 && m.wparam == 0x28 && m.hwnd == GetDlgItem(p.window, SEARCH) { crate::SetFocus(GetDlgItem(p.window, LIST)); return true; }
        IsDialogMessageW(p.window, msg) != 0
    }
}
pub unsafe fn focus_page() { unsafe { if visible() && crate::GetForegroundWindow() == app().main { if let Some(p) = page() { crate::SetFocus(GetDlgItem(p.window, SEARCH)); } } } }
pub unsafe fn set_filter(text: &str) { unsafe { if let Some(p) = page() { crate::SetWindowTextW(GetDlgItem(p.window, SEARCH), wide(text).as_ptr()); render(); } } }
pub unsafe fn retheme() { unsafe { chrome(); render(); } }
pub fn snapshot() -> String {
    let Some(p) = page() else { return "open=false\n".into() };
    let mut out = format!("open=true;kind={};visible={};rows={};selected={:?};note={}\n", format!("{:?}", p.kind).to_lowercase(), visible() && unsafe{crate::IsWindowVisible(p.window)!=0}, p.shown.iter().filter(|k| !k.is_empty()).count(), selected(), {
        let mut b = [0u16; 256]; let n = unsafe { crate::GetWindowTextW(GetDlgItem(p.window, NOTE), b.as_mut_ptr(), 256) }.max(0) as usize; String::from_utf16_lossy(&b[..n]) });
    let mut outer=Rect{left:0,top:0,right:0,bottom:0};let mut search=outer;unsafe{crate::GetClientRect(p.window,&mut outer);crate::GetClientRect(GetDlgItem(p.window,SEARCH),&mut search);}
    out.push_str(&format!("tab={};route={};width={};searchWidth={};searchHeight={};ownerDraw=true;draws={};pages={};top={}\n",p.tab,route(p.kind),outer.right,search.right,search.bottom,p.draws,app().library_parked.len()+1,unsafe{crate::SendMessageW(GetDlgItem(p.window,LIST),0x1027,0,0)}));
    for u in p.shown.iter().filter(|k| !k.is_empty()).take(50) { out.push_str(&format!("row={u}\n")); }
    out
}

// Retain Windows metadata/selection while providing a reliable deferred row action.
const LIST_PROC:&[u16]=&[82,97,105,106,105,110,76,105,115,116,80,114,111,99,0];
unsafe fn hook_list(h:Obj){unsafe{let old=SetWindowLongPtrW(h,-4,list_proc as *const () as usize as isize);if old!=0&&SetPropW(h,LIST_PROC.as_ptr(),old as Obj)==0{SetWindowLongPtrW(h,-4,old);}}}
unsafe extern "system" fn list_proc(h:Obj,msg:u32,w:usize,l:isize)->isize{unsafe{
    let old=GetPropW(h,LIST_PROC.as_ptr()) as isize;
    if msg==0x003D&&l as i32==-4{if let Some(tab)=app().library.iter().chain(app().library_parked.iter()).find(|p|GetDlgItem(p.window,LIST)==h).map(|p|p.tab){if let Some(result)=crate::accessibility::list_object(h,tab,w){return result;}}}
    if msg==0x0082{RemovePropW(h,LIST_PROC.as_ptr());if old!=0{SetWindowLongPtrW(h,-4,old);}}
    if old!=0{CallWindowProcW(old,h,msg,w,l)}else{crate::DefWindowProcW(h,msg,w,l)}
}}
unsafe fn queue_open(index:Option<usize>)->bool{unsafe{
    let Some(index)=index.or_else(selected)else{return false;};let Some((list,tab))=page().map(|p|(GetDlgItem(p.window,LIST),p.tab))else{return false;};accessible_open(list,tab,index)
}}
pub unsafe fn accessible_open(list:Obj,tab:u64,index:usize)->bool{unsafe{
    if !visible(){return false;}let Some(p)=page().filter(|p|p.tab==tab&&GetDlgItem(p.window,LIST)==list)else{return false;};let Some(key)=p.shown.get(index).filter(|k|!k.is_empty()).cloned()else{return false;};
    if let Some(pending)=&p.pending_open{return pending==&key;}p.pending_open=Some(key);
    if crate::PostMessageW(p.window,0x8050,0,0)==0{p.pending_open=None;return false;}true
}}
