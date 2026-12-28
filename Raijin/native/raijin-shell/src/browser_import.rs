// Browser import (WPF MainWindow.Import, Services/BrowserProfileImport, Models/BrowserDataImport, BookmarkHtmlImport):
// one click copies bookmarks (with folder labels) and recent history from the Chrome, Edge, Brave or Vivaldi profile the person uses, or
// bookmarks from an HTML export. Local, on request, normal windows only. Only the Bookmarks/AccountBookmarks JSON and a
// snapshot of History are read: never credentials, cookies, sessions or encrypted stores, and nothing is uploaded.
// History is copied into a private scratch folder and read with Windows' own SQLite (read-only, query-only, bounded,
// five seconds at most); a copy taken while the source changed is retaken. Up to 2,000 of each; duplicates skipped.
use crate::{json, webview::wide};
use std::ffi::c_void;
use std::path::{Path, PathBuf};

pub const ENTRY_LIMIT: usize = 2000;
pub const BOOKMARK_BYTES: u64 = 8 * 1024 * 1024;
const HISTORY_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub url: String, pub title: String, pub folder: String, pub visited: u64 }
#[derive(Clone, Debug)]
pub struct Preview { pub source: String, pub bookmarks: Vec<Entry>, pub history: Vec<Entry>, pub skipped: usize, pub warning: Option<String> }

// WPF BrowserDataImport.Text: controls and invisible/bidi formatting characters removed, bounded, trimmed.
pub fn text(s: &str, limit: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(limit).collect::<String>().trim().to_string()
}
// A web address, normalised (scheme and host lowercase, a path present) and bounded.
pub fn url(s: &str) -> Option<String> {
    if s.len() > 8192 || s.chars().any(|c| c.is_control() || c.is_whitespace()) { return None; }
    let lower = s.to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") { "https://" } else if lower.starts_with("http://") { "http://" } else { return None };
    let rest = &s[scheme.len()..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].to_ascii_lowercase();
    if host.is_empty() || host.contains('@') || host.contains('\\') { return None; }
    let tail = &rest[end..];
    Some(format!("{scheme}{host}{}{tail}", if tail.starts_with('/') { "" } else { "/" }))
}
// Chromium timestamps: microseconds since 1601 (UTC). Valid from 1970 to one day ahead.
pub fn chromium_date(micros: i64, now: u64) -> Option<u64> {
    let secs = micros.checked_div(1_000_000)?.checked_sub(11_644_473_600)?;
    (secs >= 0 && (secs as u64) <= now + 86_400).then_some(secs as u64)
}

pub fn parse_bookmarks(text_in: &str, source: &str) -> Result<(Vec<Entry>, usize), String> {
    if text_in.len() as u64 > BOOKMARK_BYTES { return Err("Bookmarks exceed the 8 MB import limit.".into()); }
    let v = json::parse_limited(text_in.trim_start_matches('\u{feff}'), BOOKMARK_BYTES as usize, 400_000).ok_or("Choose a browser profile containing its Bookmarks file.")?;
    let roots = v.get("roots").filter(|r| matches!(r, json::Value::Obj(_))).ok_or("Choose a browser profile containing its Bookmarks file.")?;
    let (mut out, mut skipped, mut nodes) = (Vec::new(), 0usize, 0usize);
    fn walk(n: &json::Value, folder: &str, depth: usize, out: &mut Vec<Entry>, skipped: &mut usize, nodes: &mut usize) -> Result<(), String> {
        *nodes += 1; if *nodes > 20_000 { return Err("Bookmark tree exceeds the 20,000-node import limit.".into()); }
        if depth > 20 { return Err("Bookmark folders are nested too deeply.".into()); }
        let field = |k: &str| n.get(k).and_then(|x| x.str()).unwrap_or("").to_string();
        match field("type").as_str() {
            "url" => match url(&field("url")) {
                Some(u) if out.len() < ENTRY_LIMIT && !out.iter().any(|e: &Entry| e.url == u) => { let t = text(&field("name"), 512); out.push(Entry { title: if t.is_empty() { u.clone() } else { t }, url: u, folder: text(folder, 512), visited: 0 }); }
                _ => *skipped += 1,
            },
            // Vivaldi keeps deleted bookmarks in a Trash folder (meta_info Trash = "true"): never import them.
            "folder" if n.get("meta_info").and_then(|m| m.get("Trash")).and_then(|t| t.str()) == Some("true") => {}
            "folder" => match n.get("children").and_then(|c| c.arr()) {
                Some(children) => { let name = text(&field("name"), 128); let path = text(&if name.is_empty() { folder.to_string() } else if folder.is_empty() { name } else { format!("{folder} / {name}") }, 512); for c in children { walk(c, &path, depth + 1, out, skipped, nodes)?; } }
                None => *skipped += 1,
            },
            _ => *skipped += 1,
        }
        Ok(())
    }
    // The source's own bar (Chrome "Bookmarks bar", Edge "Favorites bar") goes straight onto Raijin's bar, its folders as bar folders;
    // the other roots stay in one folder named after the browser (bookmark import report, 2026-12-10).
    for key in ["bookmark_bar", "other", "synced"] {
        let Some(r) = roots.get(key) else { continue };
        match r.get("children").and_then(|c| c.arr()).filter(|_| key == "bookmark_bar") {
            Some(children) => { nodes += 1; for c in children { walk(c, "", 1, &mut out, &mut skipped, &mut nodes)?; } }
            None => walk(r, &text(source, 40), 0, &mut out, &mut skipped, &mut nodes)?,
        }
    }
    Ok((out, skipped))
}

// Netscape bookmarks HTML as inert text (WPF BookmarkHtmlImport): folders from <H3>, nesting from <DL>, links from <A HREF>.
pub fn parse_html(html: &str) -> Result<(Vec<Entry>, usize), String> {
    if html.len() as u64 > BOOKMARK_BYTES { return Err("The HTML export exceeds its supported size.".into()); }
    let header = &html.as_bytes()[..html.len().min(4096)];
    const MARKER: &[u8] = b"NETSCAPE-BOOKMARK-FILE-1";
    if !header.windows(MARKER.len()).any(|part| part.eq_ignore_ascii_case(MARKER)) { return Err("Choose a bookmarks HTML export generated by a browser.".into()); }
    let upper = html.to_ascii_uppercase(); // Same byte offsets: ASCII-only case change
    let (mut out, mut skipped, mut nodes) = (Vec::new(), 0usize, 0usize);
    let mut folders = vec!["HTML bookmarks".to_string()]; let mut pending: Option<(String, bool)> = None;
    let mut i = 0;
    while let Some(off) = upper[i..].find('<') {
        let at = i + off; let rest = &upper[at..];
        let tag_end = |from: usize| upper[from..].find('>').map(|e| from + e + 1);
        let starts = |name: &str| rest.starts_with(name) && rest[name.len()..].starts_with(|c: char| c == '>' || c.is_ascii_whitespace());
        if starts("<H3") || starts("<DL") || rest.starts_with("</DL") || starts("<A") { nodes += 1; if nodes > 20_000 { return Err("HTML bookmarks exceed the 20,000-node import limit.".into()); } }
        if starts("<H3") {
            let Some(open_end) = tag_end(at) else { break }; let close = upper[open_end..].find("</H3").map(|c| open_end + c).unwrap_or(open_end);
            pending = Some((label(&html[open_end..close], 128), upper[at..open_end].contains("PERSONAL_TOOLBAR_FOLDER=\"TRUE\""))); i = close.max(open_end);
        } else if rest.starts_with("</DL") { if folders.len() > 1 { folders.pop(); } pending = None; i = at + 4; }
        else if starts("<DL") {
            if folders.len() > 21 { return Err("Bookmark folders are nested too deeply.".into()); }
            // The exporting browser's bar folder (marked PERSONAL_TOOLBAR_FOLDER by Chromium browsers and Firefox) lands on Raijin's bar.
            let top = folders.last().unwrap().clone(); folders.push(match pending.take() { Some((_, true)) => String::new(), Some((p, _)) if top.is_empty() => p, Some((p, _)) => text(&format!("{top} / {p}"), 512), None => top }); i = tag_end(at).unwrap_or(at + 3);
        } else if starts("<A") {
            let Some(open_end) = tag_end(at) else { break }; let close = upper[open_end..].find("</A").map(|c| open_end + c).unwrap_or(open_end);
            let attrs = &html[at + 2..open_end - 1];
            match href(attrs).and_then(|h| url(&decode(&h))) {
                Some(u) if out.len() < ENTRY_LIMIT && !out.iter().any(|e: &Entry| e.url == u) => { let t = label(&html[open_end..close], 512); out.push(Entry { title: if t.is_empty() { u.clone() } else { t }, url: u, folder: folders.last().unwrap().clone(), visited: 0 }); }
                _ => skipped += 1,
            }
            i = close.max(open_end);
        } else { i = at + 1; }
    }
    Ok((out, skipped))
}
fn href(attrs: &str) -> Option<String> {
    let up = attrs.to_ascii_uppercase(); let mut from = 0;
    while let Some(p) = up[from..].find("HREF") {
        let at = from + p; let before_ok = at == 0 || up.as_bytes()[at - 1].is_ascii_whitespace();
        let after = attrs[at + 4..].trim_start();
        if before_ok && let Some(v) = after.strip_prefix('=') { let v = v.trim_start(); let q = v.chars().next()?; if q == '"' || q == '\'' { return v[1..].find(q).map(|e| v[1..1 + e].to_string()); } }
        from = at + 4;
    }
    None
}
fn decode(s: &str) -> String {
    let mut out = String::new(); let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]); let r = &rest[p..];
        let Some(end) = r.find(';').filter(|e| *e <= 10) else { out.push('&'); rest = &r[1..]; continue };
        let ent = &r[1..end];
        let c = match ent { "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "#39" | "apos" => Some('\''), "nbsp" => Some('\u{a0}'),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32), _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32), _ => None };
        match c { Some(c) => { out.push(c); rest = &r[end + 1..]; } None => { out.push('&'); rest = &r[1..]; } }
    }
    out.push_str(rest); out
}
fn label(inner: &str, limit: usize) -> String { let mut s = String::new(); let mut tag = false; for c in inner.chars() { match c { '<' => tag = true, '>' => tag = false, c if !tag => s.push(c), _ => {} } } text(&decode(&s), limit) }

// Local folders only: not a network path, no symbolic links on the way.
pub fn check_path(p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    if s.starts_with("\\\\") { return Err("Choose a local profile folder.".into()); }
    for a in p.ancestors() { if std::fs::symlink_metadata(a).is_ok_and(|m| { use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }) { return Err("Choose a folder without symbolic links.".into()); } }
    Ok(())
}
// Chromium-based browsers whose profiles share the Bookmarks JSON and History SQLite formats, under %LOCALAPPDATA%.
pub const BROWSERS: [(&str, &str); 4] = [("Chrome", "Google\\Chrome\\User Data"), ("Edge", "Microsoft\\Edge\\User Data"), ("Brave", "BraveSoftware\\Brave-Browser\\User Data"), ("Vivaldi", "Vivaldi\\User Data")];
pub fn discover(root: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for (browser, rel) in BROWSERS {
        let base = root.join(rel); if check_path(&base).is_err() { continue; }
        let Ok(dir) = std::fs::read_dir(&base) else { continue };
        let mut names: Vec<String> = dir.flatten().take(128).filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| n == "Default" || n.strip_prefix("Profile ").is_some_and(|d| !d.is_empty() && d.len() <= 4 && d.chars().all(|c| c.is_ascii_digit()))).collect();
        names.sort();
        for n in names.into_iter().take(32) {
            let f = base.join(&n); if check_path(&f).is_err() { continue; }
            if ["Bookmarks", "AccountBookmarks", "EncryptedBookmarks2", "EncryptedAccountBookmarks2", "History"].iter().any(|x| f.join(x).is_file()) { out.push((browser.to_string(), f)); }
        }
    }
    out
}
// The profile in use: Local State's last used profile, else Default, else the first readable one.
pub fn preferred(root: &Path, browser: &str) -> Option<PathBuf> {
    let all: Vec<PathBuf> = discover(root).into_iter().filter(|(b, _)| b == browser).map(|(_, f)| f).collect();
    let first = all.first()?;
    let last = first.parent().map(|p| p.join("Local State")).filter(|p| check_path(p).is_ok() && std::fs::metadata(p).is_ok_and(|m| m.len() <= 4 * 1024 * 1024))
        .and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| json::parse_limited(t.trim_start_matches('\u{feff}'), 4 * 1024 * 1024, 500_000))
        .and_then(|v| v.get("profile").and_then(|p| p.get("last_used")).and_then(|l| l.str()).map(String::from));
    let name = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).map(String::from);
    all.iter().find(|p| last.is_some() && name(p) == last).or_else(|| all.iter().find(|p| name(p).as_deref() == Some("Default"))).or(Some(first)).cloned()
}

pub fn read_profile(browser: &str, folder: &Path, history: bool, data: &Path) -> Result<Preview, String> {
    let folder = std::path::absolute(folder).map_err(|_| "Choose a local profile folder.")?; check_path(&folder)?;
    let target = std::path::absolute(data).unwrap_or(data.to_path_buf());
    if folder.starts_with(&target) { return Err("Choose the source browser profile, outside Raijin's data folder.".into()); }
    let mut books: Vec<Entry> = Vec::new(); let mut skipped = 0; let mut warning = None;
    let protected = ["EncryptedBookmarks2", "EncryptedAccountBookmarks2", "EncryptedBookmarks", "EncryptedAccountBookmarks"].iter().any(|n| folder.join(n).is_file());
    let paths: Vec<PathBuf> = ["Bookmarks", "AccountBookmarks"].iter().map(|n| folder.join(n)).filter(|p| p.is_file()).collect();
    if paths.is_empty() && !history { return Err(if protected { "This profile has protected bookmarks. Export bookmarks to HTML in the source browser, then import that file in Raijin. No decryption was attempted." } else { "No readable Bookmarks file was found. Choose another profile or import an HTML bookmarks export." }.into()); }
    for p in &paths {
        check_path(p)?;
        if std::fs::metadata(p).map_err(|_| "Close the source browser, then retry.")?.len() > BOOKMARK_BYTES { return Err("Bookmarks exceed the 8 MB import limit.".into()); }
        let t = std::fs::read_to_string(p).map_err(|_| "Close the source browser, then retry.")?;
        let (e, s) = parse_bookmarks(&t, &format!("{browser}{}", if p.ends_with("AccountBookmarks") { " account" } else { "" }))?; skipped += s;
        for x in e { if books.len() < ENTRY_LIMIT && !books.iter().any(|b| b.url == x.url) { books.push(x); } else { skipped += 1; } }
    }
    if protected && paths.is_empty() { warning = Some("This profile's bookmarks are stored protected, so only its history was imported. Export bookmarks to HTML in the source browser to bring them over. Raijin never decrypts protected stores.".into()); }
    let pages = if history { let (h, s) = read_history(&folder, data)?; skipped += s; h } else { Vec::new() };
    Ok(Preview { source: format!("{browser} \u{b7} {}", folder.file_name().and_then(|n| n.to_str()).map(|n| text(n, 80)).unwrap_or_default()), bookmarks: books, history: pages, skipped, warning })
}
pub fn read_html(file: &Path) -> Result<Preview, String> {
    check_path(file)?;
    if std::fs::metadata(file).map_err(|_| "The file could not be read.")?.len() > BOOKMARK_BYTES { return Err("The HTML export exceeds its supported size.".into()); }
    let bytes = std::fs::read(file).map_err(|_| "The file could not be read.")?;
    let (b, s) = parse_html(&String::from_utf8_lossy(&bytes))?;
    Ok(Preview { source: "Bookmarks HTML".into(), bookmarks: b, history: Vec::new(), skipped: s, warning: None })
}

// --- History snapshot through winsqlite3 (System32) ------------------------------------------------------------------
type Db = *mut c_void;
struct Sqlite { open: unsafe extern "C" fn(*const u8, *mut Db, i32, *const u8) -> i32, close: unsafe extern "C" fn(Db) -> i32, prepare: unsafe extern "C" fn(Db, *const u8, i32, *mut Db, *mut *const u8) -> i32,
    step: unsafe extern "C" fn(Db) -> i32, finalize: unsafe extern "C" fn(Db) -> i32, text: unsafe extern "C" fn(Db, i32) -> *const u8, bytes: unsafe extern "C" fn(Db, i32) -> i32, int64: unsafe extern "C" fn(Db, i32) -> i64,
    limit: unsafe extern "C" fn(Db, i32, i32) -> i32, progress: unsafe extern "C" fn(Db, i32, Option<unsafe extern "C" fn(*mut c_void) -> i32>, *mut c_void), exec: unsafe extern "C" fn(Db, *const u8, *const c_void, *mut c_void, *mut c_void) -> i32 }
fn sqlite() -> Result<Sqlite, String> {
    unsafe {
        #[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(n: *const u16, f: *mut c_void, flags: u32) -> *mut c_void; fn GetProcAddress(m: *mut c_void, n: *const u8) -> *mut c_void; }
        let m = LoadLibraryExW(wide("winsqlite3.dll").as_ptr(), std::ptr::null_mut(), 0x800); if m.is_null() { return Err("Windows' SQLite is unavailable; history was not imported.".into()); }
        let f = |n: &[u8]| { let p = GetProcAddress(m, n.as_ptr()); if p.is_null() { Err("Windows' SQLite is unavailable; history was not imported.".to_string()) } else { Ok(p) } };
        Ok(Sqlite { open: std::mem::transmute(f(b"sqlite3_open_v2\0")?), close: std::mem::transmute(f(b"sqlite3_close\0")?), prepare: std::mem::transmute(f(b"sqlite3_prepare_v2\0")?), step: std::mem::transmute(f(b"sqlite3_step\0")?),
            finalize: std::mem::transmute(f(b"sqlite3_finalize\0")?), text: std::mem::transmute(f(b"sqlite3_column_text\0")?), bytes: std::mem::transmute(f(b"sqlite3_column_bytes\0")?), int64: std::mem::transmute(f(b"sqlite3_column_int64\0")?),
            limit: std::mem::transmute(f(b"sqlite3_limit\0")?), progress: std::mem::transmute(f(b"sqlite3_progress_handler\0")?), exec: std::mem::transmute(f(b"sqlite3_exec\0")?) })
    }
}
static mut DEADLINE: Option<std::time::Instant> = None;
unsafe extern "C" fn over_time(_: *mut c_void) -> i32 { unsafe { (*(&raw const DEADLINE)).is_some_and(|d| std::time::Instant::now() > d) as i32 } }
fn stamp(p: &Path) -> (Option<std::time::SystemTime>, u64) { std::fs::metadata(p).map(|m| (m.modified().ok(), m.len())).unwrap_or((None, u64::MAX)) }
fn pending(journal: &Path) -> bool { std::fs::metadata(journal).is_ok_and(|m| m.len() > 0) }
fn read_history(folder: &Path, data: &Path) -> Result<(Vec<Entry>, usize), String> {
    let (history, wal, journal) = (folder.join("History"), folder.join("History-wal"), folder.join("History-journal"));
    for p in [&history, &wal, &journal] { check_path(p)?; }
    for attempt in 1..=4 {
        match snapshot(&history, &wal, &journal, data) { Ok(r) => return Ok(r), Err(None) if attempt < 4 => std::thread::sleep(std::time::Duration::from_millis(400)), Err(None) => break, Err(Some(e)) => return Err(e) }
    }
    Err("The source browser kept changing its history.".into())
}
// Err(None): the source changed during the copy (retake); Err(Some): a real failure.
fn snapshot(history: &Path, wal: &Path, journal: &Path, data: &Path) -> Result<(Vec<Entry>, usize), Option<String>> {
    use std::io::Read;
    if pending(journal) { return Err(None); }
    let before = (stamp(history), stamp(wal));
    let open_shared = |p: &Path| { use std::os::windows::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).share_mode(7).open(p) }; // Never deny the running browser's writer
    let mut src = open_shared(history).map_err(|_| Some("Close the source browser, then retry.".to_string()))?;
    let wal_src = if wal.is_file() { Some(open_shared(wal).map_err(|_| Some("Close the source browser, then retry.".to_string()))?) } else { None };
    if src.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > HISTORY_BYTES || wal_src.as_ref().is_some_and(|w| w.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > HISTORY_BYTES) { return Err(Some("History exceeds the 64 MB per-file import limit.".into())); }
    let scratch = data.join("ImportScratch").join(format!("{}-{}", std::process::id(), crate::bookmarks::now()));
    check_path(data).map_err(Some)?; if scratch.exists() { return Err(Some("Import workspace is already in use.".into())); }
    std::fs::create_dir_all(&scratch).map_err(|_| Some("The import workspace could not be created.".to_string()))?;
    let copy = scratch.join("History");
    let result = (|| {
        let copy_to = |input: &mut std::fs::File, dest: &Path| -> Result<(), Option<String>> { let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(dest).map_err(|_| Some("The import workspace could not be written.".to_string()))?; let mut buf = vec![0u8; 1 << 16]; loop { let n = input.read(&mut buf).map_err(|_| None)?; if n == 0 { break; } std::io::Write::write_all(&mut out, &buf[..n]).map_err(|_| Some("The import workspace could not be written.".to_string()))?; } Ok(()) };
        copy_to(&mut src, &copy)?;
        if let Some(mut w) = wal_src { copy_to(&mut w, &scratch.join("History-wal"))?; }
        if pending(journal) || (stamp(history), stamp(wal)) != before { return Err(None); }
        query(&copy)
    })();
    for f in ["History", "History-wal", "History-shm"] { let p = scratch.join(f); if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) { let _ = std::fs::remove_file(p); } }
    let _ = std::fs::remove_dir(&scratch);
    result
}
fn query(copy: &Path) -> Result<(Vec<Entry>, usize), Option<String>> {
    let s = sqlite().map_err(Some)?;
    let bad = || Some("The history database is unreadable or unsupported; no history was imported.".to_string());
    unsafe {
        let path = format!("{}\0", copy.to_string_lossy());
        let mut db: Db = std::ptr::null_mut();
        struct Close<'a>(&'a Sqlite, Db, Db); impl Drop for Close<'_> { fn drop(&mut self) { unsafe { if !self.2.is_null() { (self.0.finalize)(self.2); } if !self.1.is_null() { (self.0.close)(self.1); } } } }
        if (s.open)(path.as_ptr(), &mut db, 1 | 0x8000, std::ptr::null()) != 0 { if !db.is_null() { (s.close)(db); } return Err(bad()); } // READONLY|NOMUTEX, only the owned copy
        let mut guard = Close(&s, db, std::ptr::null_mut());
        (s.limit)(db, 0, 1024 * 1024); (s.limit)(db, 1, 4096); (s.limit)(db, 2, 64);
        *(&raw mut DEADLINE) = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
        (s.progress)(db, 1000, Some(over_time), std::ptr::null_mut());
        // A torn copy fails SQLite's own check and is retaken.
        let one = |sql: &str, guard: &mut Close| -> Option<String> { let q = format!("{sql}\0"); let mut st: Db = std::ptr::null_mut(); if (s.prepare)(db, q.as_ptr(), -1, &mut st, std::ptr::null_mut()) != 0 { return None; } guard.2 = st; let r = if (s.step)(st) == 100 { col(&s, st, 0) } else { String::new() }; (s.finalize)(st); guard.2 = std::ptr::null_mut(); Some(r) };
        if one("PRAGMA quick_check(1)", &mut guard).as_deref() != Some("ok") { return Err(None); }
        if (s.exec)(db, b"PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-1024;\0".as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut()) != 0 { return Err(bad()); }
        if one("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='urls'", &mut guard).as_deref() != Some("1") { return Err(Some("This is not a supported browser history database.".into())); }
        let q = b"SELECT substr(url,1,8193),substr(title,1,513),last_visit_time FROM urls WHERE hidden=0 ORDER BY last_visit_time DESC LIMIT 10000\0";
        let mut st: Db = std::ptr::null_mut(); if (s.prepare)(db, q.as_ptr(), -1, &mut st, std::ptr::null_mut()) != 0 { return Err(bad()); } guard.2 = st;
        let now = crate::bookmarks::now(); let (mut out, mut skipped) = (Vec::new(), 0usize); let mut status;
        loop {
            status = (s.step)(st); if status != 100 { break; }
            match (url(&col(&s, st, 0)), chromium_date((s.int64)(st, 2), now)) {
                (Some(u), Some(t)) if out.len() < ENTRY_LIMIT && !out.iter().any(|e: &Entry| e.url == u) => out.push(Entry { url: u, title: text(&col(&s, st, 1), 512), folder: String::new(), visited: t }),
                _ => skipped += 1,
            }
        }
        if status != 101 { return Err(Some("History query failed or exceeded its five-second limit.".into())); }
        Ok((out, skipped))
    }
}
unsafe fn col(s: &Sqlite, st: Db, i: i32) -> String { unsafe { let n = (s.bytes)(st, i); let p = (s.text)(st, i); if n <= 0 || p.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned() } } }

#[cfg(test)] mod tests {
    #[test]
    fn bookmark_html_header_probe_can_end_inside_utf8() {
        let header = "<!DOCTYPE NETSCAPE-Bookmark-file-1>";
        let html = format!("{header}{}é<DL><DT><A HREF=\"https://example.test/\">Saved</A></DL>", " ".repeat(4095 - header.len()));
        assert!(!html.is_char_boundary(4096));
        let (entries, skipped) = super::parse_html(&html).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(entries[0].url, "https://example.test/");
    }
    use super::*;
    #[test] fn brave_and_vivaldi_profiles_are_found_and_vivaldi_trash_is_skipped() {
        let root = std::env::temp_dir().join(format!("raijin-import-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root);
        for (b, rel) in BROWSERS { let f = root.join(rel).join("Default"); std::fs::create_dir_all(&f).unwrap(); std::fs::write(f.join("Bookmarks"), "{}").unwrap(); let _ = b; }
        let found: Vec<String> = discover(&root).into_iter().map(|(b, _)| b).collect();
        assert_eq!(found, ["Chrome", "Edge", "Brave", "Vivaldi"]);
        assert!(preferred(&root, "Vivaldi").is_some_and(|p| p.ends_with("Vivaldi\\User Data\\Default")) && preferred(&root, "Brave").is_some());
        let _ = std::fs::remove_dir_all(&root);
        let j = r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bookmarks","children":[{"type":"url","name":"Kept","url":"https://keep.test/"},{"type":"folder","name":"Trash","meta_info":{"Trash":"true"},"children":[{"type":"url","name":"Deleted","url":"https://gone.test/"}]}]}}}"#;
        let (e, _) = parse_bookmarks(j, "Vivaldi").unwrap();
        assert_eq!(e.iter().map(|x| x.url.as_str()).collect::<Vec<_>>(), ["https://keep.test/"]);
    }
    #[test] fn bookmarks_json_html_and_values_are_bounded_like_wpf() {
        let j = r#"{"roots":{"bookmark_bar":{"type":"folder","name":"Bar","children":[{"type":"url","name":"A​","url":"HTTPS://A.Test"},{"type":"url","url":"javascript:x"},{"type":"folder","name":"Sub","children":[{"type":"url","name":"","url":"https://b.test/p?q=1"}]}]},"other":{"type":"folder","children":[{"type":"url","name":"dup","url":"https://a.test/"}]}}}"#;
        let (e, s) = parse_bookmarks(j, "Chrome").unwrap();
        assert_eq!(e.iter().map(|x| (x.url.as_str(), x.title.as_str(), x.folder.as_str())).collect::<Vec<_>>(), [("https://a.test/", "A", ""), ("https://b.test/p?q=1", "https://b.test/p?q=1", "Sub")]);
        assert_eq!(s, 2); assert!(parse_bookmarks("{}", "x").is_err());
        let deep = format!(r#"{{"roots":{{"bookmark_bar":{}{}}}}}"#, r#"{"type":"folder","children":["#.repeat(30), "]}".repeat(30)); assert!(parse_bookmarks(&deep, "x").is_err());
        let html = "<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p><DT><H3>Work &amp; Play</H3><DL><p><DT><A HREF=\"https://w.test/a?x=1&amp;y=2\" ICON=\"data:...\">W <b>site</b></A><DT><A HREF='ftp://no'>x</A></DL><DT><A href=\"https://top.test\">Top</A></DL>";
        let (h, hs) = parse_html(html).unwrap();
        assert_eq!(h.iter().map(|x| (x.url.as_str(), x.title.as_str(), x.folder.as_str())).collect::<Vec<_>>(), [("https://w.test/a?x=1&y=2", "W site", "HTML bookmarks / Work & Play"), ("https://top.test/", "Top", "HTML bookmarks")]);
        assert_eq!(hs, 1); assert!(parse_html("<html>no</html>").is_err());
        let bar = "<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><p><DT><H3 ADD_DATE=\"1\" PERSONAL_TOOLBAR_FOLDER=\"true\">Favorites bar</H3><DL><p><DT><A HREF=\"https://bar.test/\">B</A><DT><H3>Pin</H3><DL><p><DT><A HREF=\"https://pin.test/\">P</A></DL><p></DL><p><DT><H3>Other</H3><DL><p><DT><A HREF=\"https://o.test/\">O</A></DL></DL>";
        let (b, _) = parse_html(bar).unwrap();
        assert_eq!(b.iter().map(|x| (x.url.as_str(), x.folder.as_str())).collect::<Vec<_>>(), [("https://bar.test/", ""), ("https://pin.test/", "Pin"), ("https://o.test/", "HTML bookmarks / Other")]);
        assert_eq!(url("https://User@x.test/"), None); assert_eq!(url("http://X.Test?q"), Some("http://x.test/?q".into())); assert_eq!(text(" a\u{202e}b\n ", 10), "ab");
        assert_eq!(chromium_date(13_300_000_000_000_000, 2_000_000_000), Some(1_655_526_400)); assert_eq!(chromium_date(0, 2_000_000_000), None);
    }
}
