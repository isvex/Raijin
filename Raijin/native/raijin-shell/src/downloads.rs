// Native downloads (ADR 0021): WebView2 keeps the transfer engine, credentials, security verdicts and profile isolation;
// Raijin replaces only the default flyout with its own panel. The operation and its events are attached inside
// DownloadStarting, before the event returns. Progress is event-driven: byte notifications mark a record pending and one
// 250 ms timer (stopped while nothing is pending) refreshes them; state changes and commands refresh at once. Pause,
// resume and cancel use the runtime operation; Resume is offered only when the runtime allows it. Success is never
// inferred from bytes or files, except the ADR's narrow orphan rule. Normal windows keep a bounded history of finished
// downloads; private windows keep none. A closed tab's page stays alive, hidden, while its downloads run.
use crate::win32::{ShellExecuteW, client_to_screen};
use crate::{app, px, webview::{self, call, handler, take_string, wide, Event, Obj}, Hwnd, Rect};
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}, ptr::{null, null_mut}};
#[link(name="gdi32")]
unsafe extern "system" { fn GetTextFaceW(dc:Obj,count:i32,name:*mut u16)->i32; }
static mut HEADING_FACE:String=String::new();

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDC(h: Hwnd) -> Obj; fn ReleaseDC(h: Hwnd, dc: Obj) -> i32;
    fn NotifyWinEvent(event: u32, h: Hwnd, object: i32, child: i32); fn GetKeyState(key: i32) -> i16;
}
#[link(name = "kernel32")]
unsafe extern "system" { fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32; }

const IN_PROGRESS: i32 = 0; const INTERRUPTED: i32 = 1; const COMPLETED: i32 = 2;
const USER_CANCELED: i32 = 26; const USER_PAUSED: i32 = 28; const CONTENT_LENGTH_MISMATCH: i32 = 24; const USER_SHUTDOWN: i32 = 27;
pub const TIMER: usize = 4;
pub const FILE: &str = "native-downloads.v1";
const HEADER: &str = "RaijinNativeDownloads=1";
const MAX_HISTORY: usize = 100;

pub struct Download {
    pub id: u64, op: Obj, tab: u64, pub uri: String, pub path: String, pub total: i64, pub received: i64,
    pub state: i32, pub reason: i32, pub can_resume: bool, pending: bool, tokens: Option<(i64, i64)>, pub retired: bool,
    speed: f64, sample: Option<(std::time::Instant, i64)>, notified: bool, // transfer speed (bytes/s, smoothed), its last sample, and whether completion was already announced
    inherited: i32, // the reason this operation already carried at its first read (-1 before it): a continued download starts with the old
                    // interrupt reason, which is stale for it; only a different reason later means this transfer is stuck
}
impl Download {
    pub fn paused(&self) -> bool { self.state == INTERRUPTED && self.reason == USER_PAUSED }
    // The runtime keeps a transfer in progress while it retries a network failure itself; only while no bytes arrive is it stuck.
    fn stalled(&self) -> bool { self.state == IN_PROGRESS && self.reason != 0 && self.reason != self.inherited }
    pub fn running(&self) -> bool { !self.op.is_null() && !self.retired && (self.state == IN_PROGRESS || self.paused()) }
    fn name(&self) -> String {
        let from = if self.path.is_empty() { self.uri.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("") } else { self.path.rsplit(['\\', '/']).next().unwrap_or("") };
        if from.is_empty() { "Download".into() } else { from.into() }
    }
}
struct Retained { tab: u64, controller: Obj, core: Obj }
struct State { list: Vec<Download>, next: u64, root: Option<PathBuf>, retained: Vec<Retained>, timer: bool, window: Hwnd, focus: Option<usize>, previous: Hwnd, fit: usize, scroll: usize,
    written: Vec<(u64, String)> } // each record's line as the history file last held it (by this window's record id); see merge
// Keyboard focus in the panel: a rounded accent outline (Windows' dotted square broke the rounded style), shown only once the panel is
// used from the keyboard; opening it with the mouse shows no outline (owner, 2026-12-05: Clear looked highlighted after a click).
static mut KEYS: bool = false;
unsafe fn focus_ring(dc: Obj, r: &Rect) { unsafe { if !KEYS { return; } let s = app().scale; crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 8.0 * s, None, Some((crate::theme::accent(), 1.5 * s))); } }
static mut STATE: State = State { list: Vec::new(), next: 0, root: None, retained: Vec::new(), timer: false, window: null_mut(), focus: None, previous: null_mut(), fit: 8, scroll: 0, written: Vec::new() };
fn s() -> &'static mut State { unsafe { &mut *(&raw mut STATE) } }

// History: normal windows only (root None for private windows).
pub fn load(root: Option<&Path>) {
    let st = s(); st.root = root.map(Path::to_path_buf);
    if let Some(text) = root.and_then(|r| read(&r.join(FILE))) { st.list = parse(&text); st.next = st.list.len() as u64; st.written = st.list.iter().filter_map(|d| Some((d.id, line(d)?))).collect(); }
}
fn read(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    use std::os::windows::fs::MetadataExt;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > 1024 * 1024 { return None; }
    let mut bytes = Vec::new(); File::open(path).ok()?.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}
fn clean(v: &str) -> bool { !v.contains(['\t', '\n', '\r']) && v.len() <= 8192 }
pub fn parse(text: &str) -> Vec<Download> {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) { return Vec::new(); } // Unknown or damaged history is ignored, never trusted.
    let mut out = Vec::new();
    for line in lines.take(MAX_HISTORY) {
        let f: Vec<&str> = line.split('\t').collect();
        let [ "d", state, reason, total, received, uri, path ] = f[..] else { return Vec::new() };
        let (Ok(state), Ok(reason), Ok(total), Ok(received)) = (state.parse::<i32>(), reason.parse::<i32>(), total.parse::<i64>(), received.parse::<i64>()) else { return Vec::new() };
        if !(state == INTERRUPTED || state == COMPLETED) || !(0..=29).contains(&reason) || !clean(uri) || !clean(path) { return Vec::new(); }
        // Old history could preserve the saved pause without its live WebView2 operation.
        let reason = if state == INTERRUPTED && reason == USER_PAUSED { USER_SHUTDOWN } else { reason };
        out.push(Download { id: out.len() as u64 + 1, op: null_mut(), tab: 0, uri: uri.into(), path: path.into(), total, received, state, reason, can_resume: false, pending: false, tokens: None, retired: false, speed: 0.0, sample: None, notified: true, inherited: 0 });
    }
    out
}
// Unfinished transfers are recorded as interrupted: history never reconstructs a transfer after restart.
fn line(d: &Download) -> Option<String> {
    if !clean(&d.uri) || !clean(&d.path) { return None; }
    let (state, reason) = if d.state == COMPLETED { (COMPLETED, 0) } else if d.running() { (INTERRUPTED, USER_SHUTDOWN) } else { (INTERRUPTED, d.reason) };
    Some(format!("d\t{state}\t{reason}\t{}\t{}\t{}\t{}", d.total, d.received, d.uri, d.path))
}
#[cfg(test)] pub fn serialize(list: &[Download]) -> String { text_of(&list.iter().filter_map(line).collect::<Vec<_>>()) }
fn text_of(lines: &[String]) -> String {
    let mut text = format!("{HEADER}\n");
    for l in &lines[lines.len().saturating_sub(MAX_HISTORY)..] { text.push_str(l); text.push('\n'); }
    text
}
// The saved records of the file every normal window shares; None when it is missing or damaged (then it says nothing about removals).
fn disk(root: &Path) -> Option<Vec<Download>> {
    let text = read(&root.join(FILE))?; let list = parse(&text);
    (!list.is_empty() || text.trim_end() == HEADER).then_some(list)
}
// A transfer this window can still act on: another window clearing the history never takes it away.
fn live(d: &Download) -> bool { d.running() || !d.op.is_null() && !d.retired && d.state == INTERRUPTED && d.can_resume && d.reason != USER_CANCELED }
// Two windows of one profile never erase each other's records, and what one of them cleared never comes back from the other (as the
// browsing history does). `own`: this window's records (id, line, live); `written`: their lines as the file last held them, including
// those this window removed since. A finished record whose line the file no longer holds was removed by another window; a line this
// window never wrote or read is another window's. Returns the lines to save and the new `written`.
fn merge(disk: Option<&[String]>, written: &[(u64, String)], own: &[(u64, String, bool)], clear: bool) -> (Vec<String>, Vec<(u64, String)>) {
    let gone = |o: &(u64, String, bool)| !o.2 && disk.is_some_and(|d| !d.contains(&o.1)) && written.iter().any(|w| w.0 == o.0 && w.1 == o.1);
    let mut left: Vec<&(u64, String, bool)> = own.iter().filter(|o| !gone(o)).collect();
    let mut out = Vec::new();
    for l in disk.unwrap_or(&[]) {
        if let Some(i) = left.iter().position(|o| o.1 == *l) { left.remove(i); out.push(l.clone()); }
        else if !clear && !written.iter().any(|w| w.1 == *l) { out.push(l.clone()); }
    }
    out.extend(left.into_iter().map(|o| o.1.clone()));
    (out, own.iter().map(|o| (o.0, o.1.clone())).collect())
}
fn own_lines() -> Vec<(u64, String, bool)> { s().list.iter().filter_map(|d| Some((d.id, line(d)?, live(d)))).collect() }
fn lock(root: &Path) -> Option<crate::preferences::Lock> {
    for _ in 0..20 { if let Ok(l) = crate::preferences::Lock::open(&root.join("native-downloads.lock")) { return Some(l); } std::thread::sleep(std::time::Duration::from_millis(10)); }
    None // Another window is stuck saving: write anyway rather than lose this window's records
}
// Takes in what other windows saved or cleared; before the list is shown, never while a record is being refreshed.
pub unsafe fn sync() {
    unsafe {
        let st = s(); let Some(saved) = st.root.as_ref().and_then(|r| disk(r)) else { return };
        let lines: Vec<String> = saved.iter().filter_map(line).collect(); if lines.len() != saved.len() { return; }
        let gone: Vec<u64> = own_lines().iter().filter(|o| !o.2 && !lines.contains(&o.1) && st.written.iter().any(|w| w.0 == o.0 && w.1 == o.1)).map(|o| o.0).collect();
        for d in st.list.iter_mut().filter(|d| gone.contains(&d.id)) { detach(d); if !d.op.is_null() { webview::release(d.op); d.op = null_mut(); } }
        st.list.retain(|d| !gone.contains(&d.id)); st.written.retain(|w| !gone.contains(&w.0));
        let own = own_lines(); let mut at = st.list.iter().position(|d| !d.op.is_null()).unwrap_or(st.list.len()); // before this window's own new transfers
        for (mut d, l) in saved.into_iter().zip(lines) {
            if own.iter().any(|o| o.1 == l) || st.written.iter().any(|w| w.1 == l) { continue; }
            st.next += 1; d.id = st.next; st.written.push((d.id, l)); st.list.insert(at, d); at += 1;
        }
    }
}
pub fn save() { write(false); }
fn write(clear: bool) {
    let st = s(); let Some(root) = st.root.clone() else { return };
    let _lock = lock(&root);
    let saved = disk(&root).map(|d| d.iter().filter_map(line).collect::<Vec<_>>());
    let (lines, written) = merge(saved.as_deref(), &st.written, &own_lines(), clear);
    let path = root.join(FILE); let temp = root.join(format!("native-downloads-{}.tmp", std::process::id()));
    let ok = (|| -> Option<()> {
        let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(&temp).ok()?;
        f.write_all(text_of(&lines).as_bytes()).ok()?; f.sync_all().ok()?; drop(f);
        let w = |p: &Path| p.to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        (unsafe { MoveFileExW(w(&temp).as_ptr(), w(&path).as_ptr(), 1 | 8) } != 0).then_some(())
    })();
    if ok.is_none() { let _ = fs::remove_file(&temp); } else { st.written = written; }
}

pub unsafe fn attach(core: Obj, tab: u64) -> bool {
    unsafe {
        let Some(core4) = webview::query_interface(core, &webview::IID_CORE4) else { return false };
        let mut token = 0i64; let h = handler(Event::DownloadStarting, tab);
        let ok = call!(core4, 75, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0; // add_DownloadStarting
        webview::release(h as Obj); webview::release(core4);
        // Owned fixtures only: the engine's own Save As windows open in the fixture's folder, never the person's Downloads.
        if app().test_open_file && std::env::args().any(|a| a == "--test-engine-download-folder") && let Some(c13) = webview::query_interface(core, &IID_CORE13) {
            let mut profile: Obj = null_mut(); call!(c13, 105, fn(*mut Obj), &mut profile); webview::release(c13);
            if !profile.is_null() { let dir = app().data.join("downloads"); let _ = fs::create_dir_all(&dir); call!(profile, 7, fn(*const u16), wide(&dir.to_string_lossy()).as_ptr()); webview::release(profile); } // put_DefaultDownloadFolderPath
        }
        ok
    }
}

// DownloadStarting: take the operation and attach its events before returning; the panel replaces the default flyout.
// The engine's file-type check at the end of a download (ICoreWebView2_26 SaveFileSecurityCheckStarting). With Raijin's own downloads
// panel the engine's warning ("this type of file can harm your device", Keep/Delete) has nowhere to appear, so a program download sat
// at 100% forever (owner, 2026-12-05: "42 MB out of 42 MB ... doesn't say complete"; reproduced with a page-started .exe). For program
// and script types Raijin now asks the same question itself and answers the engine with the person's choice: Keep lets the download
// finish (SuppressDefaultPolicy), Delete cancels it (CancelSave). Raijin never decides on its own; other types keep the engine's policy.
// The question sits in the download's own row of the panel, as Edge and Chrome do it (owner: no popup): the status reads
// "Can harm your device", the row offers Keep and Delete, and the panel opens by itself. Closing the panel leaves it waiting.
const IID_CORE26: webview::Guid = webview::Guid(0x806268b8, 0xf897, 0x5685, [0x88, 0xe5, 0xc4, 0x5f, 0xca, 0x0b, 0x1a, 0x48]);
pub const CHECK_MESSAGE: u32 = 0x8046;
struct Check { args: Obj, deferral: Obj, path: String, site: String }
static mut CHECKS: Vec<Check> = Vec::new();
fn checks() -> &'static mut Vec<Check> { unsafe { &mut *(&raw mut CHECKS) } }
fn same_file(a: &str, b: &str) -> bool { !a.is_empty() && (a.eq_ignore_ascii_case(b) || a.strip_suffix(".crdownload").is_some_and(|x| x.eq_ignore_ascii_case(b)) || b.strip_suffix(".crdownload").is_some_and(|x| x.eq_ignore_ascii_case(a))) }
// The download's file waiting for Keep or Delete, with the site it came from.
fn held(d: &Download) -> Option<&'static str> { checks().iter().find(|c| same_file(&c.path, &d.path)).map(|c| c.site.as_str()) }
// Program and script types (Windows runs or installs them); the engine's dangerous-type warning applies to these.
pub fn needs_decision(ext: &str) -> bool {
    const RISKY: [&str; 45] = ["exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "msp", "mst", "bat", "cmd", "com", "scr", "pif", "cpl", "msc", "hta",
        "ps1", "psm1", "psd1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "ws", "jar", "reg", "lnk", "inf", "scf", "application", "appref-ms", "gadget",
        "dll", "sys", "ocx", "xll", "xbap", "settingcontent-ms", "appinstaller", "diagcab", "chm", "hlp", "msu"];
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase(); RISKY.contains(&e.as_str())
}
pub unsafe fn attach_security_check(core: Obj, tab: u64) {
    unsafe {
        let Some(c26) = webview::query_interface(core, &IID_CORE26) else { return }; // older runtimes: the engine's own policy as before
        let h = handler(Event::SaveCheck, tab); let mut token = 0i64;
        call!(c26, 131, fn(*mut webview::Handler, *mut i64), h, &mut token); // add_SaveFileSecurityCheckStarting
        webview::release(h as Obj); webview::release(c26);
    }
}
pub unsafe fn security_check(_tab: u64, args: Obj) {
    unsafe {
        if args.is_null() { return; }
        let text = |slot: usize| { let mut v: *mut u16 = null_mut(); if call!(args, slot, fn(*mut *mut u16), &mut v) >= 0 { take_string(v) } else { String::new() } };
        let (origin, ext, path) = (text(5), text(6), text(7)); // DocumentOriginUri, FileExtension, FilePath
        if app().test_open_file { let _ = OpenOptions::new().create(true).append(true).open(app().data.join("native-savecheck.txt")).and_then(|mut f| writeln!(f, "ext={ext};asked={}", needs_decision(&ext))); }
        if !needs_decision(&ext) { return; }
        if let Some(answer) = std::env::args().find_map(|a| a.strip_prefix("--test-download-check=").map(str::to_string)).filter(|_| app().test_open_file) { // owned fixtures: a fixed answer, no dialog
            if answer == "keep" { call!(args, 9, fn(i32), 1); } else { call!(args, 4, fn(i32), 1); } return;
        }
        let mut deferral: Obj = null_mut();
        if call!(args, 10, fn(*mut Obj), &mut deferral) < 0 || deferral.is_null() { return; } // no deferral: the engine's policy decides
        webview::add_ref(args);
        let site = origin.split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).filter(|h| !h.is_empty()).unwrap_or("this site").to_string();
        checks().push(Check { args, deferral, path, site });
        crate::PostMessageW(app().main, CHECK_MESSAGE, 0, 0); // the panel opens from the message loop, never inside the engine's callback
    }
}
fn manager_visible() -> bool {
    crate::library::visible() && crate::library::page().is_some_and(|page| page.kind == crate::library::Kind::Downloads)
}
// Show decisions in the visible manager. Other pages use the existing non-activating flyout.
pub unsafe fn ask_checks() { unsafe {
    if checks().is_empty() { return; }
    if visible() || (manager_visible() && pending_review(None).is_some()) {
        redraw();
    } else {
        show(false);
    }
} }
// Keep or Delete for one download's waiting file: answers the engine, then the row refreshes from the operation's own state.
unsafe fn decide(i: usize, keep: bool) {
    unsafe {
        let Some(path) = s().list.get(i).map(|d| d.path.clone()) else { return };
        let Some(at) = checks().iter().position(|c| same_file(&c.path, &path)) else { return };
        let c = checks().remove(at);
        if keep { call!(c.args, 9, fn(i32), 1); } else { call!(c.args, 4, fn(i32), 1); } // put_SuppressDefaultPolicy / put_CancelSave
        call!(c.deferral, 3, fn()); webview::release(c.deferral); webview::release(c.args); // Complete
        refresh(i);
    }
}
pub unsafe fn starting(tab: u64, args: Obj) {
    unsafe { if let Some(i) = crate::tab_index(tab) { crate::app().tabs[i].http.plain = None; } // A download ends its page load; it is never started again
        if args.is_null() { return; }
        let mut op: Obj = null_mut();
        if call!(args, 3, fn(*mut Obj), &mut op) < 0 || op.is_null() { return; } // get_DownloadOperation (owned reference)
        if call!(args, 9, fn(i32), 1)<0{call!(args,5,fn(i32),1);webview::release(op);crate::download_start::failed();return;} // put_Handled: no default download flyout
        // The person already picked this file in a Save As dialog the engine showed itself (the PDF viewer's Save button): keep that
        // path and do not ask again with Raijin's own prompt (found 2026-11-15: two dialogs in a row; Test-NativeShellPdf).
        if take_engine_save(tab) || chosen_in_engine_dialog(tab, args) { if !accept_start(tab,op){call!(args,5,fn(i32),1);webview::release(op);crate::download_start::failed();} return; }
        if app().test_open_file { // Fixture runs save into the owned data folder, never the person's Downloads folder.
            let mut current: *mut u16 = null_mut(); call!(args, 6, fn(*mut *mut u16), &mut current);
            let name = take_string(current); let name = name.rsplit(['\\', '/']).next().unwrap_or("download").to_string();
            let dir = app().data.join("downloads"); let _ = fs::create_dir_all(&dir);
            if call!(args, 7, fn(*const u16), wide(&dir.join(name).to_string_lossy()).as_ptr())<0{call!(args,5,fn(i32),1);webview::release(op);crate::download_start::failed();return;} // put_ResultFilePath
        }
        if crate::download_start::defer(tab,args,op){return;}
        if !accept_start(tab,op){call!(args,5,fn(i32),1);webview::release(op);crate::download_start::failed();}
    }
}
// A "Save ... as" item from the page menu: the engine shows its own Save As window first, and the download that follows on that
// tab already has the person's chosen path, even inside the default Downloads folder (where chosen_in_engine_dialog cannot tell).
// The mark is taken by the next download on the tab within two minutes; a canceled engine window starts no download, and the mark expires.
static mut ENGINE_SAVE: Option<(u64, std::time::Instant)> = None;
pub unsafe fn engine_save_chosen(tab: u64) { unsafe { *(&raw mut ENGINE_SAVE) = Some((tab, std::time::Instant::now())); } }
unsafe fn take_engine_save(tab: u64) -> bool {
    unsafe { match (*(&raw mut ENGINE_SAVE)).take() { Some((t, at)) if t == tab && at.elapsed() < std::time::Duration::from_secs(120) => true, other => { *(&raw mut ENGINE_SAVE) = other.filter(|(_, at)| at.elapsed() < std::time::Duration::from_secs(120)); false } } }
}
const IID_CORE13: webview::Guid = webview::Guid(0xf75f09a8, 0x667e, 0x4983, [0x88, 0xd6, 0xc8, 0x77, 0x3f, 0x31, 0x5e, 0x84]);
// On its own the engine proposes a file in the profile's default download folder; a proposed path anywhere else was chosen by the
// person in the engine's own Save As dialog (a page cannot pick a folder). Any doubt (no tab, no profile, unreadable path) = not chosen.
unsafe fn chosen_in_engine_dialog(tab: u64, args: Obj) -> bool {
    unsafe {
        let mut current: *mut u16 = null_mut(); if call!(args, 6, fn(*mut *mut u16), &mut current) < 0 { return false; } // get_ResultFilePath
        let current = take_string(current);
        let Some(core) = crate::tab_index(tab).map(|i| app().tabs[i].core).filter(|c| !c.is_null()) else { return false };
        let Some(c13) = webview::query_interface(core, &IID_CORE13) else { return false };
        let mut profile: Obj = null_mut(); call!(c13, 105, fn(*mut Obj), &mut profile); webview::release(c13); // get_Profile
        if profile.is_null() { return false; }
        let mut folder: *mut u16 = null_mut(); let ok = call!(profile, 6, fn(*mut *mut u16), &mut folder) >= 0; webview::release(profile); // get_DefaultDownloadFolderPath
        let folder = take_string(folder);
        ok && outside_default_folder(&current, &folder)
    }
}
pub fn outside_default_folder(path: &str, folder: &str) -> bool {
    let norm = |s: &str| s.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (path, folder) = (norm(path), norm(folder));
    if path.is_empty() || folder.is_empty() || !Path::new(&path).is_absolute() { return false; }
    Path::new(&path).parent().is_some_and(|p| norm(&p.to_string_lossy()) != folder)
}
// Success transfers the owned operation reference; failure leaves it with the caller.
pub unsafe fn accept_start(tab:u64,op:Obj)->bool{unsafe{
    s().next+=1;let id=s().next;let (mut state_token,mut bytes_token)=(0i64,0i64);
    let h=handler(Event::DownloadState,id);let ok=call!(op,7,fn(*mut webview::Handler,*mut i64),h,&mut state_token)>=0;webview::release(h as Obj);if !ok{return false;}
    let h=handler(Event::DownloadBytes,id);let ok=call!(op,3,fn(*mut webview::Handler,*mut i64),h,&mut bytes_token)>=0;webview::release(h as Obj);if !ok{call!(op,8,fn(i64),state_token);return false;}
    ATTENTION=true; // a new download shows the button until it has been seen
    let st=s();st.list.push(Download{id,op,tab,uri:String::new(),path:String::new(),total:0,received:0,state:IN_PROGRESS,reason:0,can_resume:false,pending:false,tokens:Some((state_token,bytes_token)),retired:false,speed:0.0,sample:None,notified:false,inherited:-1});
    refresh(st.list.len()-1);
    if !manager_visible() { show(false); }
    true
}}
unsafe fn read_op(d: &mut Download) {
    unsafe {
        let op = d.op; if op.is_null() || d.retired { return; }
        let mut p: *mut u16 = null_mut();
        if call!(op, 9, fn(*mut *mut u16), &mut p) >= 0 { d.uri = take_string(p); }
        let mut p: *mut u16 = null_mut();
        if call!(op, 15, fn(*mut *mut u16), &mut p) >= 0 { d.path = take_string(p); }
        call!(op, 12, fn(*mut i64), &mut d.total); call!(op, 13, fn(*mut i64), &mut d.received);
        call!(op, 16, fn(*mut i32), &mut d.state); call!(op, 17, fn(*mut i32), &mut d.reason);
        let mut can = 0i32; call!(op, 21, fn(*mut i32), &mut can); d.can_resume = can != 0;
        if d.inherited < 0 { d.inherited = d.reason; }
    }
}
unsafe fn detach(d: &mut Download) {
    unsafe { if let Some((st, by)) = d.tokens.take() { call!(d.op, 8, fn(i64), st); call!(d.op, 4, fn(i64), by); } }
}
unsafe fn refresh(i: usize) {
    unsafe {
        let st = s(); let Some(d) = st.list.get_mut(i) else { return };
        read_op(d); d.pending = false; d.track_speed(std::time::Instant::now());
        if d.state == COMPLETED && !d.notified { d.notified = true; announce_completion(); }
        let finished = d.state == COMPLETED || (d.state == INTERRUPTED && d.reason == USER_CANCELED);
        if finished { detach(d); }
        let stopped = d.state == INTERRUPTED && !d.paused();
        if d.state == COMPLETED { retire_orphans(i); }
        replace_resumed(i);
        if finished || stopped { save(); release_retained(); }
        redraw();
    }
}
// Resume after a network error: the runtime continues the file as a NEW operation (same address, same file, a Range request) and leaves
// the old one in progress with the stale reason (reproduced 2026-12-10, owner report: "it still shows network error but it still downloads").
// The runtime also continues or restarts a broken file by itself (seen with incomplete transfers). A new operation takes the old record's
// place when it writes the same file from the same address while the old one is unfinished (two operations never share one file: the runtime
// names a second download differently), or within a minute of Resume or Retry on the old one once that stopped. One row per download,
// never a failed or frozen copy beside the working one; separate downloads of one address never merge.
static mut RESUMED: Vec<(u64, std::time::Instant)> = Vec::new();
fn resumed() -> &'static mut Vec<(u64, std::time::Instant)> { unsafe { &mut *(&raw mut RESUMED) } }
static mut PARKED: Vec<Download> = Vec::new();
fn parked() -> &'static mut Vec<Download> { unsafe { &mut *(&raw mut PARKED) } }
fn mark_resumed(id: u64) { let r = resumed(); r.retain(|(_, at)| at.elapsed().as_secs() < 60); r.push((id, std::time::Instant::now())); }
// Returns the new index of record `i` after any removal.
unsafe fn replace_resumed(i: usize) -> usize {
    unsafe {
        let st = s(); let (uri, path, id, running) = { let d = &st.list[i]; (d.uri.clone(), d.path.clone(), d.id, d.state != INTERRUPTED) };
        resumed().retain(|(_, at)| at.elapsed().as_secs() < 60);
        if uri.is_empty() || path.is_empty() || !running { return i; }
        let Some(j) = st.list.iter().position(|o| o.id < id && o.uri == uri && {
            let same = o.path.eq_ignore_ascii_case(&path);
            let asked = resumed().iter().any(|(r, _)| *r == o.id); // Resume or Retry pressed on it
            (asked && !o.running()) || (same && o.state != COMPLETED) // or it continues/restarts that unfinished file (one file, one row)
        }) else { return i };
        let id_old = st.list[j].id; resumed().retain(|(r, _)| *r != id_old);
        // Neither canceled, unsubscribed nor released: both operations share the runtime's one download, and removing the old handlers or
        // releasing the old operation stopped the new one's progress events (reproduced). It is parked until Raijin closes; its events find no record.
        let old = st.list.remove(j); parked().push(old); if parked().len() > 16 { let mut p = parked().remove(0); detach(&mut p); webview::release(std::mem::replace(&mut p.op, null_mut())); }
        st.focus = None; save();
        if j < i { i - 1 } else { i }
    }
}
// ADR 0021: a newer operation that really completed retires an older orphan only under the observed WebView2 signature.
unsafe fn retire_orphans(done: usize) {
    unsafe {
        let st = s(); let (tab, uri, path, id) = { let d = &st.list[done]; (d.tab, d.uri.clone(), d.path.clone(), d.id) };
        if uri.is_empty() { return; }
        for j in 0..st.list.len() {
            let o = &mut st.list[j];
            if o.id >= id || o.tab != tab || o.uri != uri || o.path == path || o.op.is_null() || o.retired { continue; }
            read_op(o);
            let gone = !o.path.is_empty() && !Path::new(&o.path).exists() && !Path::new(&format!("{}.crdownload", o.path)).exists();
            if o.state == IN_PROGRESS && !o.can_resume && o.reason == CONTENT_LENGTH_MISMATCH && o.total > 0 && o.total == o.received && gone {
                detach(o); o.retired = true; o.state = INTERRUPTED; // Kept visible as interrupted; the newer record holds the file.
            }
        }
    }
}
pub unsafe fn bytes_changed(id: u64) {
    unsafe {
        if let Some(d) = s().list.iter_mut().find(|d| d.id == id) { d.pending = true; }
        if !s().timer { s().timer = true; crate::SetTimer(app().main, TIMER, 250, null_mut()); }
    }
}
pub unsafe fn state_changed(id: u64) { unsafe { if let Some(i) = s().list.iter().position(|d| d.id == id) { refresh(i); } } }
// The coalescing timer: refreshes pending records and stops when nothing is pending.
pub unsafe fn tick() {
    unsafe {
        let pending: Vec<u64> = s().list.iter().filter(|d| d.pending).map(|d| d.id).collect(); // by id: a refresh can take an older record out of the list
        if pending.is_empty() { crate::KillTimer(app().main, TIMER); s().timer = false; return; }
        for id in pending { state_changed(id); }
    }
}

pub unsafe fn pause(i: usize) { unsafe { if let Some(d) = s().list.get(i).filter(|d| d.running() && !d.paused()) { call!(d.op, 19, fn()); refresh(i); } } }
pub unsafe fn resume(i: usize) { unsafe { if let Some(d) = s().list.get(i).filter(|d| !d.op.is_null() && !d.retired && d.can_resume) { mark_resumed(d.id); call!(d.op, 20, fn()); refresh(i); } } }
// Also ends an interrupted transfer that could still be resumed (its row offers Cancel): it cannot be continued afterwards.
pub unsafe fn cancel(i: usize) {
    unsafe {
        let Some(id) = s().list.get(i).filter(|d| live(d)).map(|d| d.id) else { return };
        call!(s().list[i].op, 18, fn()); refresh(i);
        if let Some(d) = s().list.iter_mut().find(|d| d.id == id && d.state == INTERRUPTED && !d.paused() && d.reason != USER_CANCELED) { detach(d); d.reason = USER_CANCELED; d.can_resume = false; save(); redraw(); }
    }
}
unsafe fn open(i: usize, folder: bool) {
    unsafe {
        let Some(d) = s().list.get(i).filter(|d| d.state == COMPLETED && Path::new(&d.path).is_file()) else { return };
        if folder { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("explorer.exe").as_ptr(), wide(&format!("/select,\"{}\"", d.path)).as_ptr(), null(), 1); }
        else { ShellExecuteW(app().main, wide("open").as_ptr(), wide(&d.path).as_ptr(), null(), null(), 1); }
    }
}
// Removes finished records from the list and the saved history; running transfers stay.
pub unsafe fn clear() {
    unsafe {
        let st = s();
        for d in st.list.iter_mut().filter(|d| !d.running()) { detach(d); if !d.op.is_null() { webview::release(d.op); d.op = null_mut(); } }
        st.list.retain(|d| d.running());
        write(true); redraw(); // other windows' saved records too: one history
    }
}
// The full Downloads page: every record newest first as (id, name, source address, status).
/// How far a running transfer of known size has got (0..1), and whether it is paused; None when finished or of unknown size.
pub fn fraction(id: u64) -> Option<(f32, bool)> {
    s().list.iter().find(|d| d.id == id).and_then(|d| transfer_progress(d).map(|progress| (progress, d.paused())))
}
fn transfer_progress(d: &Download) -> Option<f32> {
    (d.running() && d.total > 0).then(|| (d.received.min(d.total) as f64 / d.total as f64) as f32)
}
pub fn entries() -> Vec<(u64, String, String, String)> { s().list.iter().rev().map(|d| (d.id, d.name(), d.uri.clone(), status(d))).collect() }
pub fn grouped_entries(reviewed: Option<u64>) -> Vec<(&'static str, u64, String, String, String, Option<f32>)> {
    let mut rows: Vec<_> = s().list.iter().rev().filter(|d| Some(d.id) != reviewed).map(|d| {
        let group = if held(d).is_some() { 0 } else if d.running() { 1 } else if d.state == COMPLETED { 2 } else { 3 };
        (group, d)
    }).collect();
    rows.sort_by_key(|(group, _)| *group);
    rows.into_iter().map(|(group, d)| {
        let detail = if group == 0 { "Waiting for your choice".into() } else { status(d) };
        (["Needs attention", "In progress", "Completed", "Interrupted"][group], d.id, d.name(), d.uri.clone(), detail, if group == 1 { transfer_progress(d) } else { None })
    }).collect()
}
pub fn pending_review(current: Option<u64>) -> Option<(u64, String, &'static str)> {
    // Keep the visible decision tied to its original file. When it is resolved, advance to the oldest held transfer.
    let st = s();
    let review = |d: &Download| held(d).map(|site| (d.id, d.name(), site));
    current.and_then(|id| st.list.iter().find(|d| d.id == id).and_then(review))
        .or_else(|| st.list.iter().find_map(review))
}
pub unsafe fn answer_review(id: u64, keep: bool) {
    unsafe {
        if let Some(i) = s().list.iter().position(|d| d.id == id) { decide(i, keep); }
    }
}
// Opens a finished download (or shows it in its folder); false when the file is gone or not finished.
pub unsafe fn open_id(id: u64, folder: bool) -> bool { unsafe { match s().list.iter().position(|d| d.id == id && d.state == COMPLETED && Path::new(&d.path).is_file()) { Some(i) => { open(i, folder); true } None => false } } }
// Removes one finished record from the history; the file stays. Running and resumable transfers are kept.
pub unsafe fn remove_id(id: u64) -> bool {
    unsafe {
        let st = s(); let Some(i) = st.list.iter().position(|d| d.id == id && !live(d)) else { return false };
        let d = &mut st.list[i]; detach(d); if !d.op.is_null() { webview::release(d.op); d.op = null_mut(); }
        st.list.remove(i); save(); redraw(); true
    }
}
// WPF DownloadsButton: the horizontal-layout toolbar button shows only once the list has a record.
pub fn any() -> bool { !s().list.is_empty() }
pub fn active() -> bool { s().list.iter().any(Download::running) }
pub fn running_count() -> usize { s().list.iter().filter(|d| d.running()).count() }
pub fn any_finished() -> bool { s().list.iter().any(|d| !d.running()) }
pub fn active_for(tab: u64) -> bool { crate::download_start::active_for(tab)||s().list.iter().any(|d| d.tab == tab && d.running()) }

// A closed tab's page stays alive (hidden) while its downloads run, then closes.
/// The web view a download came from: a tab's, a website window's, or one kept after it closed.
pub fn source_controller(id: u64) -> Option<Obj> {
    crate::tab_index(id).map(|i| app().tabs[i].controller).or_else(|| crate::owned_popup::controller(id))
        .or_else(|| s().retained.iter().find(|r| r.tab == id).map(|r| r.controller)).filter(|c| !c.is_null())
}
pub unsafe fn retain(tab: u64, controller: Obj, core: Obj) { unsafe { call!(controller, 4, fn(i32), 0); s().retained.push(Retained { tab, controller, core }); } }
pub(crate) unsafe fn release_retained() {
    unsafe {
        let st = s(); let mut keep = Vec::new();
        for r in std::mem::take(&mut st.retained) {
            if active_for(r.tab) { keep.push(r); } else { call!(r.controller, 24, fn()); webview::release(r.core); webview::release(r.controller); }
        }
        st.retained = keep;
    }
}
pub fn owned_counts() -> (usize, usize) {
    let state = s();
    (state.retained.len(), state.list.iter().filter(|d| !d.op.is_null()).count())
}
pub unsafe fn shutdown() {
    unsafe {
        crate::download_start::shutdown();
        save();
        for download in s().list.iter_mut().chain(parked().iter_mut()) {
            detach(download);
            webview::release(std::mem::replace(&mut download.op, null_mut()));
        }
        for r in std::mem::take(&mut s().retained) { webview::close_controller(r.controller, r.core); }
    }
}

pub fn reason_text(reason: i32) -> &'static str {
    match reason {
        1 => "File error", 2 => "Access to the folder was denied", 3 => "Not enough disk space", 4 => "File name is too long",
        5 => "File is too large", 6 => "Blocked: the file may be harmful", 7 => "Temporary file error", 8 => "Blocked by policy",
        9 => "Security check failed", 10 => "File is incomplete", 11 => "File does not match", 12 => "Network error",
        13 => "Network timed out", 14 => "Network disconnected", 15 => "Server is unavailable", 16 => "Invalid request",
        17 => "Server error", 18 => "Server cannot resume", 19 => "Server sent bad content", 20 => "Not authorized",
        21 => "Certificate problem", 22 => "Forbidden by the server", 23 => "Unexpected server response",
        24 => "Incomplete transfer", 25 => "Blocked cross-origin redirect", 26 => "Canceled", 27 => "Stopped when Raijin closed",
        28 => "Paused", 29 => "Download process crashed", _ => "Interrupted",
    }
}
pub fn size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1073741824.0 { format!("{:.1} GB", b / 1073741824.0) } else if b >= 1048576.0 { format!("{:.1} MB", b / 1048576.0) } else if b >= 1024.0 { format!("{:.0} KB", b / 1024.0) } else { format!("{} B", bytes.max(0)) }
}
// ---- Speed and time left ----
// Exponential smoothing of the transfer speed from sampled byte counts.
pub fn smooth_speed(previous: f64, bytes: i64, seconds: f64) -> f64 {
    let instant = bytes.max(0) as f64 / seconds.max(0.001);
    if previous <= 0.0 { instant } else { previous * 0.7 + instant * 0.3 }
}
pub fn speed_text(bytes_per_second: f64) -> String { format!("{}/s", size(bytes_per_second.max(0.0) as i64)) }
pub fn eta_text(seconds: f64) -> String {
    let s = seconds.max(0.0).ceil() as u64;
    if s < 60 { format!("{s} s left") } else if s < 3600 { let (m, r) = (s / 60, s % 60); if m < 10 && r > 0 { format!("{m} min {r} s left") } else { format!("{m} min left") } }
    else { let (h, m) = (s / 3600, (s % 3600) / 60); if m > 0 { format!("{h} h {m} min left") } else { format!("{h} h left") } }
}
impl Download {
    // Called with every refresh of a running transfer: a sample at least half a second after the last updates the speed; a stalled or paused one resets it.
    fn track_speed(&mut self, now: std::time::Instant) {
        if self.state != IN_PROGRESS || self.stalled() { self.speed = 0.0; self.sample = None; return; }
        match self.sample {
            None => self.sample = Some((now, self.received)),
            Some((at, bytes)) => { let dt = now.duration_since(at).as_secs_f64(); if dt >= 0.5 { self.speed = smooth_speed(self.speed, self.received - bytes, dt); self.sample = Some((now, self.received)); } }
        }
    }
    fn eta(&self) -> Option<f64> { (self.speed > 1.0 && self.total > self.received).then(|| (self.total - self.received) as f64 / self.speed) }
}
fn status(d: &Download) -> String {
    let of = if d.total > 0 { format!("{} of {}", size(d.received), size(d.total)) } else { size(d.received) };
    if held(d).is_some() { return "May harm your device".into(); }
    match d.state {
        _ if d.retired => "Interrupted: a newer copy completed".into(),
        COMPLETED => if Path::new(&d.path).is_file() || d.op.is_null() { format!("Done · {}", size(d.received.max(d.total))) } else { "Done · file moved or deleted".into() },
        IN_PROGRESS if d.stalled() => format!("{} · {of}", reason_text(d.reason)), // Runtime reports a stalled transfer (ADR 0021 orphan); shown, not resolved
        IN_PROGRESS => match d.eta() { Some(eta) => format!("{of} · {} · {}", speed_text(d.speed), eta_text(eta)), None => format!("Downloading · {of}") },
        _ if d.paused() => format!("Paused · {of}"),
        _ => format!("{} · {of}", reason_text(d.reason)),
    }
}

// ---- Panel: an owned popup under the downloads button, newest first. ----
const W: f32 = 368.0; const HEAD: f32 = 44.0; const ROW: f32 = 54.0; const FOOT: f32 = 36.0; const SHOWN: usize = 8;
const FULL: usize = usize::MAX - 2; // "Open Downloads" in the focus order
// A failed or interrupted transfer can be started again from its address (a fresh download, never a resume). Not offered for security verdicts (harmful file,
// policy, cross-origin redirect), invalid requests, a transfer the user canceled or paused, or addresses that are not plain http(s).
fn retryable(d: &Download) -> bool {
    (d.state == INTERRUPTED && !d.paused() || d.stalled()) && !matches!(d.reason, 6 | 8 | 16 | 25 | 26) && (d.uri.starts_with("https://") || d.uri.starts_with("http://"))
}
fn actions(d: &Download) -> Vec<(&'static str, u8)> { // (label, command): 1 pause 2 resume 3 cancel 4 open 5 folder 6 retry 7 keep 8 delete
    if held(d).is_some() { return vec![("Keep file", 7), ("Delete file", 8)]; }
    if d.retired { return vec![]; }
    match d.state {
        COMPLETED if Path::new(&d.path).is_file() => vec![("Open", 4), ("Show in folder", 5)],
        IN_PROGRESS if !d.op.is_null() && retryable(d) => vec![("Retry", 6), ("Cancel", 3)], // stalled by the runtime: pausing is pointless, starting again is not
        IN_PROGRESS if !d.op.is_null() => vec![("Pause", 1), ("Cancel", 3)],
        INTERRUPTED if live(d) => vec![("Resume", 2), ("Cancel", 3)],
        INTERRUPTED if retryable(d) => vec![("Retry", 6)],
        _ => vec![],
    }
}
// Keyboard order: Clear, then each shown row's actions. (list index or usize::MAX for Clear, command, label)
fn focusables() -> Vec<(usize, u8, &'static str)> {
    let mut out = Vec::new();
    if s().list.iter().any(|d| !d.running()) { out.push((usize::MAX, 0, "Clear")); }
    for i in rows() { for (label, cmd) in actions(&s().list[i]) { out.push((i, cmd, label)); } }
    out.push((FULL, 0, "Open Downloads"));
    out.push((usize::MAX-1,0,"Close"));
    out
}
fn focused() -> Option<(usize, u8, &'static str)> { let f = focusables(); s().focus.and_then(|i| f.get(i.min(f.len().saturating_sub(1))).copied()) }
// The panel's accessible name follows the focused action, so screen readers announce it.
unsafe fn describe() {
    unsafe {
        let w = s().window; if w.is_null() { return; }
        let text = match focused() {
            Some((usize::MAX, _, _)) => "Downloads: Clear finished downloads".to_string(),
            Some((i, _, _)) if i==usize::MAX-1 => "Downloads: Close".into(),
            Some((FULL, _, _)) => "Downloads: Open Downloads".into(),
            Some((i, _, label)) => { let d = &s().list[i]; format!("Downloads: {label} {}, {}", d.name(), status(d)) }
            None => if s().list.is_empty() { "Downloads: no downloads yet".into() } else { "Downloads".into() },
        };
        crate::SetWindowTextW(w, wide(&text).as_ptr());
        NotifyWinEvent(0x800C, w, 0, 0); // EVENT_OBJECT_NAMECHANGE
    }
}
unsafe fn key(vk: usize) -> bool {
    unsafe {
        if matches!(vk, 0x09 | 0x25..=0x28) { KEYS = true; } // keyboard navigation: the focus outline shows from now on
        let n = focusables().len(); let back = GetKeyState(0x10) < 0;
        match vk {
            0x28 | 0x27 => { if n > 0 { s().focus = Some(s().focus.map_or(0, |i| (i + 1) % n)); } }                 // Down, Right
            0x26 | 0x25 => { if n > 0 { s().focus = Some(s().focus.map_or(n - 1, |i| (i + n - 1) % n)); } }         // Up, Left
            0x09 => { if n > 0 { s().focus = Some(s().focus.map_or(0, |i| if back { (i + n - 1) % n } else { (i + 1) % n })); } } // Tab
            0x0D | 0x20 => { match focused() { Some((usize::MAX, _, _)) => clear(), Some((i, _, _)) if i==usize::MAX-1 => {close();return true;}, Some((FULL, _, _)) => { full_history(); return true; } Some((i, cmd, _)) => command(i, cmd), None => () } } // Enter, Space
            0x22 | 0x21 => { scroll(if vk == 0x22 { 1 } else { -1 } * fit() as i32); return true; } // Page Down, Page Up
            0x1B => { close(); return true; }                                                                    // Escape
            _ => return false,
        }
        let n = focusables().len(); if let Some(i) = s().focus { s().focus = if n == 0 { None } else { Some(i.min(n - 1)) }; }
        describe(); crate::InvalidateRect(s().window, null(), 0);
        true
    }
}
// Escape: close and give focus back to where it was.
unsafe fn close() { unsafe { let back = s().previous; hide(); if !back.is_null() && crate::IsWindowVisible(back) != 0 { crate::SetFocus(back); } else { crate::SetFocus(app().edit); } } }
// Rows shown (newest first) with their list index; action rectangles are right-aligned on the status line.
// The newest SHOWN records; as many as fit the window are drawn, the rest are reached by scrolling or the full page.
fn total() -> usize { s().list.len().min(SHOWN) }
fn fit() -> usize { s().fit.clamp(1, SHOWN) }
fn rows() -> Vec<usize> { let skip = s().scroll.min(total().saturating_sub(fit())); (0..s().list.len()).rev().take(total()).skip(skip).take(fit()).collect() }
unsafe fn scroll(by: i32) { unsafe { let max = total().saturating_sub(fit()) as i32; let next = (s().scroll.min(max as usize) as i32 + by).clamp(0, max) as usize; if next != s().scroll { s().scroll = next; s().focus = s().focus.map(|_| 0); describe(); crate::InvalidateRect(s().window, null(), 0); } } }
// The footer link: the full Downloads page in its own tab (WPF "Open Downloads").
pub unsafe fn full_history() { unsafe { hide(); crate::library::show_downloads(); } }
unsafe fn action_rects(dc: Obj, top: i32, width: i32, d: &Download) -> Vec<(Rect, u8, &'static str)> {
    unsafe {
        let mut x = width - px(12.0); let mut out = Vec::new();
        for (label, cmd) in actions(d).into_iter().rev() {
            let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; let t = wide(label); crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x420); // DT_CALCRECT|DT_SINGLELINE
            let w = r.right - r.left + px(12.0);
            out.push((Rect { left: x - w, top: top + px(25.0), right: x, bottom: top + px(44.0) }, cmd, label)); x -= w + px(4.0);
        }
        out
    }
}
// The toolbar button (owner, 2026-12-10): shown while something downloads, while the panel is open, and after a download started until
// the user has looked (closed the panel or opened the Downloads page) with nothing still downloading. Finished downloads from an
// earlier session count as seen. The full list stays in the Downloads page (Ctrl+J, main menu).
static mut ATTENTION: bool = false;
pub const SEEN_MSG: u32 = 0x8019;
pub fn button_shown() -> bool { let seen_all = unsafe { !ATTENTION }; !seen_all || visible() || s().list.iter().any(|d| d.running()) }
// The user has looked at the downloads: once nothing is downloading the button may go.
pub unsafe fn seen() { unsafe { if ATTENTION && !s().list.iter().any(|d| d.running()) { ATTENTION = false; crate::layout(); } } }
pub fn visible() -> bool { let w = s().window; !w.is_null() && unsafe { crate::IsWindowVisible(w) } != 0 }
pub unsafe fn hide() { unsafe { if visible() { crate::ShowWindow(s().window, 0); } } }
pub unsafe fn toggle() { unsafe { if visible() { hide(); } else { sync(); show(true); } } }
pub unsafe fn show(activate: bool) {
    unsafe {
        let a = app(); let st = s();
        if st.window.is_null() {
            let name = wide("RaijinDownloads");
            let class = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0x20000, proc_: proc_, cls: 0, wnd: 0,
                instance: crate::GetModuleHandleW(null()), icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: name.as_ptr(), small_icon: null_mut() };
            crate::RegisterClassExW(&class);
            st.window = crate::CreateWindowExW(0x80, name.as_ptr(), wide("Downloads").as_ptr(), 0x80000000, 0, 0, 1, 1, a.main, null_mut(), class.instance, null_mut()); // WS_POPUP, tool window; Windows rounds it
            crate::ui::round_window(st.window);
            if st.window.is_null() { return; }
            crate::popups::round_corners(st.window);
        }
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let b = crate::menu_rect(client.right); // The panel opens under the toolbar's right end (the button lives in the menu and the sidebar strip)
        let width = px(W).min(client.right - px(16.0));
        let mut origin = [(b.right - width).max(px(8.0)), b.bottom + px(6.0)]; client_to_screen(a.main, &mut origin);
        let room = client.bottom - b.bottom - px(6.0) - px(12.0) - px(HEAD) - px(FOOT) - px(8.0); // Stay inside the window (WPF: up to 460 DIP, then scroll)
        st.fit = ((room / px(ROW)).max(1) as usize).min(SHOWN); if activate { st.scroll = 0; }
        let height = px(HEAD) + px(ROW) * rows().len().max(1) as i32 + px(FOOT) + px(8.0);
        if activate && !visible() { crate::motion::fade_in(st.window); }
        crate::SetWindowPos(st.window, null_mut(), origin[0], origin[1], width, height, 0x0040 | if activate { 0 } else { 0x0010 });
        crate::InvalidateRect(st.window, null(), 0);
        if activate { if crate::GetFocus() != st.window { st.previous = crate::GetFocus(); } st.focus = (!focusables().is_empty()).then_some(0); KEYS = GetKeyState(0x11) < 0; crate::SetFocus(st.window); describe(); } // the outline only for Ctrl+J or later keys
    }
}
unsafe fn redraw() {
    unsafe {
        if visible() { show(false); }
        crate::InvalidateRect(app().main, null(), 0); // The toolbar button shows once there is a record.
        static mut BUTTON: bool = false;
        let shown = any(); if shown != BUTTON { BUTTON = shown; crate::refresh_address_layout(); }
        crate::library::downloads_changed();
        update_taskbar();
    }
}
// Flashes the browser's taskbar button when a download finishes while another window is in front.
unsafe fn announce_completion() {
    unsafe {
        let a = app(); if a.preferences.private || crate::GetForegroundWindow() == a.main { return; }
        #[repr(C)] struct Flash { size: u32, window: Hwnd, flags: u32, count: u32, timeout: u32 }
        #[link(name = "user32")] unsafe extern "system" { fn FlashWindowEx(info: *const Flash) -> i32; }
        let info = Flash { size: size_of::<Flash>() as u32, window: a.main, flags: 2 | 12, count: 3, timeout: 0 }; // FLASHW_TRAY | FLASHW_TIMERNOFG
        FlashWindowEx(&info);
    }
}
// The overall progress of the running downloads on the taskbar button.
unsafe fn update_taskbar() {
    unsafe {
        let (state, permille) = match progress() { None => (crate::taskbar::State::None, 0), Some((_, true)) => (crate::taskbar::State::Paused, overall_permille()), Some((f, false)) if f < 0.0 => (crate::taskbar::State::Indeterminate, 0), Some((_, false)) => (crate::taskbar::State::Normal, overall_permille()) };
        crate::taskbar::set(app().main, state, permille);
    }
}
fn overall_permille() -> u64 { match progress() { Some((f, _)) if f >= 0.0 => (f * 1000.0).round() as u64, _ => 0 } }
// Overall progress of the running transfers: (fraction 0..1, all of them paused), or a negative fraction when no running transfer reports a size.
pub fn progress() -> Option<(f32, bool)> {
    let running: Vec<&Download> = s().list.iter().filter(|d| d.running() && !d.stalled()).collect(); // a stuck copy (Network error, Retry) is not progress
    if running.is_empty() { return None; }
    let sized: Vec<&&Download> = running.iter().filter(|d| d.total > 0).collect();
    let all_paused = running.iter().all(|d| d.paused());
    if sized.is_empty() { return Some((-1.0, all_paused)); }
    let (done, total) = sized.iter().fold((0i64, 0i64), |(a, b), d| (a + d.received.min(d.total), b + d.total));
    Some(((done as f64 / total as f64) as f32, all_paused))
}
pub unsafe fn retry(i: usize) { unsafe { let uri = s().list[i].uri.clone(); if retryable(&s().list[i]) { if s().list[i].stalled() && !s().list[i].op.is_null() { cancel(i); } mark_resumed(s().list[i].id); crate::new_tab(Some(uri)); } } } // a stuck copy is canceled first: never two of the same file
unsafe fn command(i: usize, cmd: u8) { unsafe { match cmd { 1 => pause(i), 2 => resume(i), 3 => cancel(i), 4 => open(i, false), 5 => open(i, true), 6 => retry(i), 7 => decide(i, true), 8 => decide(i, false), _ => () } } }
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x0006 if w & 0xFFFF == 0 => { crate::ShowWindow(h, 0); 0 } // WM_ACTIVATE inactive: the panel closes like a menu
            0x0018 if w == 0 => { crate::PostMessageW(crate::app().main, SEEN_MSG, 0, 0); crate::DefWindowProcW(h, m, w, l) } // WM_SHOWWINDOW hide, by any path: seen once closed
            0x0100 if key(w) => 0, // Keyboard: arrows/Tab move, Enter/Space act, Page Up/Down scroll, Escape closes
            0x020A => { scroll(if ((w >> 16) as u16 as i16) < 0 { 1 } else { -1 }); 0 } // WM_MOUSEWHEEL: one row per notch
            0x0201 => {
                let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut r);
                let dc = GetDC(h); let old = crate::SelectObject(dc, app().font);
                if x>=r.right-px(48.0) && y<px(HEAD) { crate::SelectObject(dc,old);ReleaseDC(h,dc);close();return 0; }
                let clear_link = Rect { left: r.right - px(116.0), top: 0, right: r.right-px(48.0), bottom: px(HEAD) };
                let mut hit = None;
                if x >= clear_link.left && x<clear_link.right && y < clear_link.bottom { hit = Some((usize::MAX, 0)); }
                if y >= r.bottom - px(FOOT) - px(4.0) { hit = Some((FULL, 0)); }
                for (n, i) in rows().into_iter().enumerate() {
                    let top = px(HEAD) + n as i32 * px(ROW);
                    for (a, cmd, _) in action_rects(dc, top, r.right, &s().list[i]) { if x >= a.left && x < a.right && y >= a.top && y < a.bottom { hit = Some((i, cmd)); } }
                }
                crate::SelectObject(dc, old); ReleaseDC(h, dc);
                match hit { Some((usize::MAX, _)) => clear(), Some((FULL, _)) => full_history(), Some((i, cmd)) => command(i, cmd), None => () }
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
        let a = app();
        let mut ps: crate::Paint = std::mem::zeroed(); let screen = crate::BeginPaint(h, &mut ps);
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut r);
        // Drawn off-screen, then copied in one step: progress refreshes (every 250 ms while downloading) never show the cleared panel.
        let dc = crate::CreateCompatibleDC(screen); let bitmap = crate::CreateCompatibleBitmap(screen, r.right.max(1), r.bottom.max(1)); let old_bitmap = crate::SelectObject(dc, bitmap);
        let bg = crate::CreateSolidBrush(crate::theme::surface()); crate::FillRect(dc, &r, bg); crate::DeleteObject(bg);
        crate::ui::round_rect(dc,&crate::ui::Rect{left:0,top:0,right:r.right,bottom:r.bottom},12.0*a.scale,None,Some((crate::theme::line(),1.0)));
        crate::SetBkMode(dc, 1); let old = crate::SelectObject(dc, a.font);
        crate::SetTextColor(dc, crate::theme::text());
        // Segoe UI is the WPF popup's explicit fallback.
        let heading=crate::CreateFontW(-px(15.0),0,0,0,600,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());crate::SelectObject(dc,heading);
        if a.test_open_file{let mut name=[0u16;128];let n=GetTextFaceW(dc,name.len()as i32,name.as_mut_ptr());*(&raw mut HEADING_FACE)=String::from_utf16_lossy(&name[..(n.max(1)as usize-1).min(name.len())]);}
        let mut head = Rect { left: px(18.0), top: 0, right: r.right - px(116.0), bottom: px(HEAD) }; let t = wide("Recent downloads"); crate::DrawTextW(dc, t.as_ptr(), -1, &mut head, 0x24);
        crate::SelectObject(dc,a.font);crate::DeleteObject(heading);
        let close_rect=Rect{left:r.right-px(42.0),top:px(7.0),right:r.right-px(10.0),bottom:px(HEAD-7.0)};
        let mut cr=close_rect;crate::DrawTextW(dc,wide("\u{00d7}").as_ptr(),-1,&mut cr,0x25);
        if crate::GetFocus()==h && focused().is_some_and(|f|f.0==usize::MAX-1){focus_ring(dc,&close_rect);}
        if s().list.iter().any(|d| !d.running()) { crate::SetTextColor(dc, crate::theme::accent()); let mut c = Rect { left: r.right - px(116.0), top: 0, right: r.right - px(56.0), bottom: px(HEAD) }; let t = wide("Clear"); crate::DrawTextW(dc, t.as_ptr(), -1, &mut c, 0x26);
            if crate::GetFocus() == h && focused().is_some_and(|f| f.0 == usize::MAX) { let ring = Rect { left: r.right - px(116.0), top: px(6.0), right: r.right - px(56.0), bottom: px(HEAD - 6.0) }; focus_ring(dc, &ring); } }
        if s().list.is_empty() { crate::SetTextColor(dc, crate::theme::muted()); let mut e = Rect { left: px(20.0), top: px(HEAD), right: r.right, bottom: px(HEAD + ROW) }; let t = wide("No downloads yet"); crate::DrawTextW(dc, t.as_ptr(), -1, &mut e, 0x24); }
        for (n, i) in rows().into_iter().enumerate() {
            let d = &s().list[i]; let top = px(HEAD) + n as i32 * px(ROW);
            crate::ui::round_rect(dc,&crate::ui::Rect{left:px(8.0),top:top+px(1.0),right:r.right-px(8.0),bottom:top+px(ROW-3.0)},8.0*a.scale,Some(crate::theme::panel()),Some((crate::theme::line(),1.0)));
            crate::SetTextColor(dc, crate::theme::text());
            let mut name = Rect { left: px(18.0), top: top + px(4.0), right: r.right - px(18.0), bottom: top + px(24.0) };
            let title = if let Some(site) = held(d) { format!("{} · {site}", d.name()) } else { d.name() };
            let t = wide(&title); crate::DrawTextW(dc, t.as_ptr(), -1, &mut name, 0x8824);
            let acts = action_rects(dc, top, r.right, d);
            let left_of_actions = acts.iter().map(|a| a.0.left).min().unwrap_or(r.right - px(18.0));
            let review = held(d).is_some();
            let warning = if crate::theme::dark() { 0xFFCF91 } else { 0x855111 };
            crate::SetTextColor(dc, if review { crate::rgb(warning) } else if d.state == INTERRUPTED && !d.paused() { crate::rgb(0xD93025) } else { crate::theme::muted() });
            let mut st = Rect { left: px(18.0), top: top + px(25.0), right: left_of_actions - px(8.0), bottom: top + px(44.0) }; let t = wide(&status(d)); crate::DrawTextW(dc, t.as_ptr(), -1, &mut st, 0x8824);
            if d.running() && d.total > 0 { // Progress bar
                let full = r.right - px(36.0); let done = (full as i64 * d.received.min(d.total) / d.total) as i32;
                let track = crate::CreateSolidBrush(crate::theme::line()); crate::FillRect(dc, &Rect { left: px(18.0), top: top + px(46.0), right: px(18.0) + full, bottom: top + px(48.0) }, track); crate::DeleteObject(track);
                let fill = crate::CreateSolidBrush(crate::theme::accent()); crate::FillRect(dc, &Rect { left: px(18.0), top: top + px(46.0), right: px(18.0) + done, bottom: top + px(48.0) }, fill); crate::DeleteObject(fill);
            }
            crate::SetTextColor(dc, crate::theme::accent());
            for (mut a, cmd, label) in acts {
                if review {
                    let pill = crate::ui::Rect { left:a.left+1, top:a.top, right:a.right-1, bottom:a.bottom };
                    let fill = if cmd == 8 { crate::theme::selected() } else { crate::theme::surface() };
                    let border = if cmd == 8 { crate::rgb(warning) } else { crate::theme::line() };
                    crate::ui::round_rect(dc, &pill, 7.0*app().scale, Some(fill), Some((border,1.0)));
                    crate::SetTextColor(dc, crate::theme::text());
                }
                let t = wide(label); crate::DrawTextW(dc, t.as_ptr(), -1, &mut a, 0x25);
                if crate::GetFocus() == h && focused().is_some_and(|f| f.0 == i && f.1 == cmd) { focus_ring(dc, &a); }
            }
        }
        // More rows than fit: a thin scroll position marker on the right edge of the rows.
        if total() > fit() {
            let (top, span) = (px(HEAD), px(ROW) * fit() as i32); let skip = s().scroll.min(total() - fit());
            let thumb = Rect { left: r.right - px(5.0), top: top + span * skip as i32 / total() as i32, right: r.right - px(2.0), bottom: top + span * (skip + fit()) as i32 / total() as i32 };
            crate::ui::round_rect(dc, &crate::ui::Rect { left: thumb.left, top: thumb.top, right: thumb.right, bottom: thumb.bottom }, 1.5 * a.scale, Some(crate::theme::muted()), None);
        }
        // Footer: the full page (WPF "Open Downloads ↗").
        let foot = Rect { left: px(8.0), top: r.bottom - px(FOOT) - px(4.0), right: r.right - px(8.0), bottom: r.bottom - px(4.0) };
        let line = crate::CreateSolidBrush(crate::theme::line()); crate::FillRect(dc, &Rect { left: foot.left, top: foot.top, right: foot.right, bottom: foot.top + 1 }, line); crate::DeleteObject(line);
        crate::SetTextColor(dc, crate::theme::accent()); let mut f = Rect { left: px(18.0), ..foot }; crate::DrawTextW(dc, wide("Open Downloads  \u{2197}").as_ptr(), -1, &mut f, 0x24);
        if crate::GetFocus() == h && focused().is_some_and(|x| x.0 == FULL) { let ring = Rect { left: px(12.0), top: foot.top + px(4.0), right: r.right - px(12.0), bottom: foot.bottom - px(3.0) }; focus_ring(dc, &ring); }
        crate::SelectObject(dc, old);
        crate::BitBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, 0x00CC0020); // SRCCOPY
        crate::SelectObject(dc, old_bitmap); crate::DeleteObject(bitmap); crate::DeleteDC(dc); crate::EndPaint(h, &ps);
    }
}

// Fixture state for the owned test harness.
pub fn snapshot() -> String {
    let (tb_state, tb_permille) = crate::taskbar::last();
    // Ownership (fixture state only): retained closed-tab controllers (and their tabs), operations still held by records, and running ones.
    let (retained, held) = owned_counts(); let tabs: Vec<String> = s().retained.iter().map(|r| r.tab.to_string()).collect();
    let mut out = format!("panel={};focus={};headingFace={};fit={};shown={};footer=Open Downloads;taskbar={tb_state:?};taskbarPermille={tb_permille};retained={retained};retainedTabs={};heldOps={held};runningOps={};button={}\n", visible(), focused().map_or("none", |f| f.2),unsafe{&*(&raw const HEADING_FACE)}, fit(), rows().len(), tabs.join(","), s().list.iter().filter(|d| d.running()).count(), button_shown());
    for (i, d) in s().list.iter().enumerate() {
        let offered = actions(d).iter().map(|a| a.0).collect::<Vec<_>>().join("+");
        out.push_str(&format!("d={i};speed={};state={};reason={};paused={};running={};canResume={};retired={};received={};total={};history={};actions={offered};path={};uri={};status={}\n", d.speed as i64, d.state, d.reason, d.paused(), d.running(), d.can_resume, d.retired, d.received, d.total, d.op.is_null(), d.path, d.uri, status(d)));
    }
    out
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn only_a_path_outside_the_default_folder_counts_as_already_chosen() {
        let d = r"C:\Users\Owner\Downloads";
        for (path, chosen) in [(r"C:\Users\Owner\Downloads\doc.pdf", false), (r"c:/users/owner/downloads/doc (1).pdf", false), (r"C:\Users\Owner\Downloads\\doc.pdf", false),
            (r"D:\Papers\doc.pdf", true), (r"C:\Users\Owner\Downloads\Sub\doc.pdf", true), (r"C:\Users\Owner\Documents\doc.pdf", true),
            ("", false), ("doc.pdf", false), (r"relative\doc.pdf", false)] {
            assert_eq!(outside_default_folder(path, d), chosen, "{path}");
        }
        assert!(!outside_default_folder(r"D:\x\doc.pdf", ""), "no known default folder: ask as before");
        assert!(!outside_default_folder(r"C:\Users\Owner\Downloads\doc.pdf", r"C:\Users\Owner\Downloads\"), "trailing separator");
    }
    fn rec(state: i32, reason: i32, op: bool) -> Download { Download { id: 1, op: if op { 1 as Obj } else { null_mut() }, tab: 1, uri: "https://a.test/f.zip".into(), path: "C:\\d\\f.zip".into(), total: 10, received: 4, state, reason, can_resume: false, pending: false, tokens: None, retired: false, speed: 0.0, sample: None, notified: true, inherited: 0 } }
    #[test] fn a_waiting_file_is_matched_with_or_without_the_engine_s_temporary_ending() {
        assert!(same_file(r"C:\D\a.exe", r"c:\d\A.EXE") && same_file(r"C:\D\a.exe.crdownload", r"C:\D\a.exe") && same_file(r"C:\D\a.exe", r"C:\D\a.exe.crdownload"));
        assert!(!same_file("", "") && !same_file(r"C:\D\a.exe", r"C:\D\b.exe"));
    }
    #[test] fn program_and_script_types_are_asked_about_and_documents_are_not() {
        for e in [".exe", "EXE", "msi", ".bat", ".ps1", ".js", ".lnk", ".msix"] { assert!(needs_decision(e), "{e}"); }
        for e in ["", ".zip", ".pdf", ".png", ".txt", ".html", ".exe.txt", "docx", "mp4"] { assert!(!needs_decision(e), "{e}"); }
    }
    #[test] fn history_round_trips_records_unfinished_as_interrupted_and_rejects_damage() {
        let list = vec![rec(COMPLETED, 0, false), rec(INTERRUPTED, USER_CANCELED, false), rec(IN_PROGRESS, 0, true), rec(INTERRUPTED, USER_PAUSED, true)];
        let text = serialize(&list); let back = parse(&text);
        assert_eq!(back.iter().map(|d| (d.state, d.reason)).collect::<Vec<_>>(), [(COMPLETED, 0), (INTERRUPTED, USER_CANCELED), (INTERRUPTED, USER_SHUTDOWN), (INTERRUPTED, USER_SHUTDOWN)]);
        assert!(back.iter().all(|d| d.op.is_null() && !d.running()));
        for bad in [text.replace("RaijinNativeDownloads=1", "RaijinNativeDownloads=2"), format!("{text}d\t0\t0\t1\t1\thttps://x\tC:\\x\n"), format!("{text}d\t2\t99\t1\t1\thttps://x\tC:\\x\n"), format!("{text}d\t2\t0\tx\t1\thttps://x\tC:\\x\n"), format!("{text}junk\n")] { assert!(parse(&bad).is_empty()); }
        let many: Vec<Download> = (0..150).map(|_| rec(COMPLETED, 0, false)).collect(); assert_eq!(parse(&serialize(&many)).len(), 100);
    }
    #[test] fn an_interrupted_transfer_that_can_resume_offers_cancel_until_it_is_canceled() {
        let mut d = rec(INTERRUPTED, 14, true); d.can_resume = true;
        assert!(live(&d) && !d.running()); assert_eq!(actions(&d), [("Resume", 2), ("Cancel", 3)]);
        d.reason = USER_CANCELED; assert!(!live(&d)); assert!(actions(&d).is_empty());
    }
    #[test] fn windows_keep_each_other_s_records_and_a_clear_stays_cleared() {
        let l = |s: &str| s.to_string(); let w = |v: &[(u64, &str)]| v.iter().map(|x| (x.0, l(x.1))).collect::<Vec<_>>();
        let o = |v: &[(u64, &str, bool)]| v.iter().map(|x| (x.0, l(x.1), x.2)).collect::<Vec<_>>(); let d = |v: &[&str]| v.iter().map(|x| l(x)).collect::<Vec<_>>();
        // Both started from "a"; the other window added "b"; this one finished "c".
        let (out, now) = merge(Some(&d(&["a", "b"])), &w(&[(1, "a")]), &o(&[(1, "a", false), (2, "c", false)]), false);
        assert_eq!(out, d(&["a", "b", "c"])); assert_eq!(now, w(&[(1, "a"), (2, "c")]));
        // The other window cleared: "a" and "c" stay gone at this and the next save, the new "e" is kept, and so is a running transfer.
        let (out, now) = merge(Some(&[]), &now, &o(&[(1, "a", false), (2, "c", false), (3, "r", true), (4, "e", false)]), false);
        assert_eq!(out, d(&["r", "e"]));
        assert_eq!(merge(Some(&out), &now, &o(&[(1, "a", false), (2, "c", false), (3, "R", false), (4, "e", false)]), false).0, d(&["e", "R"]));
        // Removed here: not brought back as another window's. Cleared here: the other window's records go too.
        assert_eq!(merge(Some(&d(&["a", "b"])), &w(&[(1, "a")]), &[], false).0, d(&["b"]));
        assert!(merge(Some(&d(&["a", "b"])), &w(&[(1, "a")]), &[], true).0.is_empty());
        // A missing or damaged file removes nothing; two equal rows stay two.
        assert_eq!(merge(None, &w(&[(1, "a")]), &o(&[(1, "a", false)]), false).0, d(&["a"]));
        assert_eq!(merge(Some(&d(&["a", "a"])), &w(&[(1, "a"), (2, "a")]), &o(&[(1, "a", false), (2, "a", false)]), false).0, d(&["a", "a"]));
    }
    #[test] fn a_legacy_paused_history_row_offers_retry_instead_of_resume() {
        let history = format!("{HEADER}\nd\t{INTERRUPTED}\t{USER_PAUSED}\t10\t4\thttps://a.test/f.zip\tC:\\d\\f.zip\n");
        let entries = parse(&history);
        let item = &entries[0];
        assert!(!item.paused() && !item.can_resume);
        assert_eq!(item.reason, USER_SHUTDOWN);
        assert_eq!(actions(item), [("Retry", 6)]);
        assert!(!status(item).starts_with("Paused"));
    }
    #[test] fn speed_is_smoothed_and_time_left_reads_naturally() {
        assert_eq!(smooth_speed(0.0, 1_000_000, 1.0), 1_000_000.0);
        assert!((smooth_speed(1_000_000.0, 2_000_000, 1.0) - 1_300_000.0).abs() < 1.0, "70% old, 30% new");
        assert_eq!(smooth_speed(0.0, -5, 0.0), 0.0);
        assert_eq!(speed_text(2_621_440.0), "2.5 MB/s"); assert_eq!(speed_text(512.0), "512 B/s");
        for (secs, text) in [(0.2, "1 s left"), (8.0, "8 s left"), (59.0, "59 s left"), (65.0, "1 min 5 s left"), (600.0, "10 min left"), (1500.0, "25 min left"), (3600.0, "1 h left"), (5400.0, "1 h 30 min left")] { assert_eq!(eta_text(secs), text); }
        let mut d = rec(IN_PROGRESS, 0, true); d.total = 100 * 1048576; d.received = 20 * 1048576;
        let t0 = std::time::Instant::now();
        d.track_speed(t0); assert_eq!(d.speed, 0.0, "the first sample only starts the clock");
        d.received = 22 * 1048576; d.track_speed(t0 + std::time::Duration::from_millis(100)); assert_eq!(d.speed, 0.0, "samples closer than half a second are ignored");
        d.received = 22 * 1048576; d.track_speed(t0 + std::time::Duration::from_secs(1)); assert!((d.speed - 2.0 * 1048576.0).abs() < 1.0);
        assert!(status(&d).contains("MB/s") && status(&d).contains("left") && status(&d).starts_with("22.0 MB of 100.0 MB"), "{}", status(&d));
        d.reason = 12; d.track_speed(t0 + std::time::Duration::from_secs(2)); assert_eq!(d.speed, 0.0, "a stalled transfer resets the speed");
        assert!(status(&d).contains("Network error"));
        assert_eq!(actions(&d)[0], ("Retry", 6));
        d.inherited = 12; d.received = 30 * 1048576; // a continued operation that started with the old reason: stale for it
        assert!(!status(&d).contains("Network error") && actions(&d) == [("Pause", 1), ("Cancel", 3)], "{}", status(&d));
        let mut quiet = rec(IN_PROGRESS, 0, true); quiet.total = 0; quiet.speed = 1e6; assert!(status(&quiet).starts_with("Downloading"), "no size, no time left");
    }
    #[test] fn readable_sizes_and_reasons() {
        assert_eq!(size(512), "512 B"); assert_eq!(size(2048), "2 KB"); assert_eq!(size(5 * 1048576), "5.0 MB");
        assert_eq!(reason_text(14), "Network disconnected"); assert_eq!(reason_text(6), "Blocked: the file may be harmful");
        assert!(rec(INTERRUPTED, USER_PAUSED, true).paused() && rec(INTERRUPTED, USER_PAUSED, true).running() && !rec(INTERRUPTED, USER_CANCELED, true).running());
    }
}
