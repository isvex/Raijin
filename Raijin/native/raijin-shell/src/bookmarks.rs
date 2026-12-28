// Bookmarks, as in the WPF shell: web addresses only, at most 2,000, titles up to 512 characters, an optional folder path
// ("Work / Projects", parts joined by " / "). The star in the address bar and Ctrl+D save the current page and open the
// bookmark box (name and folder), as Edge does. Folders (owner request 2026-11-28, Edge parity) are created, renamed, nested,
// moved into and deleted by the user; an empty folder is kept as a `folder<TAB>path` line, which older versions skip (their
// reader needs four fields) so the file stays readable both ways. Every change re-reads the saved file and writes it back
// atomically, so windows of one profile never erase each other's bookmarks. Private windows show the saved bookmarks but keep
// their own changes in memory. Export/import use the WPF JSON format.
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}};

pub const FILE: &str = "native-bookmarks.v1";
const HEADER: &str = "RaijinNativeBookmarks=1";
pub const LIMIT: usize = 2000;
const MAX_TITLE: usize = 512;
pub const FOLDER_LIMIT: usize = 500;
pub const MAX_DEPTH: usize = 8;
pub const MAX_FOLDER_NAME: usize = 64;
const SEP: &str = " / ";
// The reader must accept every file the writer can produce, or one valid save silently turns into "no bookmarks" and the
// next change overwrites it. Largest line: address (8192 bytes), added (u64, 20 digits), folder and title (512 characters of
// up to 4 UTF-8 bytes each) and four separators; a folder line is "folder", a tab, a path and a newline. A normal file is a few
// hundred KB; this bound is only the ceiling.
const MAX_LINE_BYTES: u64 = 8192 + 20 + 2 * (MAX_TITLE as u64 * 4) + 4;
const MAX_FOLDER_LINE_BYTES: u64 = 6 + 1 + MAX_TITLE as u64 * 4 + 1;
pub const MAX_BYTES: u64 = LIMIT as u64 * MAX_LINE_BYTES + FOLDER_LIMIT as u64 * (2 * MAX_FOLDER_LINE_BYTES + 8) + 64;

#[link(name = "kernel32")]
unsafe extern "system" { fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32; }

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub url: String, pub title: String, pub folder: String, pub added: u64 }

fn clean(s: &str, max: usize) -> String { s.chars().filter(|c| !c.is_control()).take(max).collect() }
// A short name for a new favorite (owner request 2026-11-17: the bar shows minimal labels, not the whole page title): drops a leading
// unread count like "(3) ", then keeps the first part before a site separator ("Song - YouTube" -> "Song"), or the site's part when
// the first is only "Home"/"Welcome" ("Home - Example" -> "Example"). The user can rename it from the bar's right-click menu.
pub fn short_title(title: &str) -> String {
    let mut t = title.trim();
    if let Some((n, rest)) = t.strip_prefix('(').and_then(|r| r.split_once(") ")) && !n.is_empty() && n.len() <= 6 && n.chars().all(|c| c.is_ascii_digit() || c == '+') { t = rest.trim(); }
    const SEPARATORS: [&str; 6] = [" - ", " | ", " \u{2014} ", " \u{2013} ", " \u{00B7} ", " :: "];
    let mut parts = vec![t];
    for sep in SEPARATORS { parts = parts.iter().flat_map(|p| p.split(sep)).collect(); }
    let parts: Vec<&str> = parts.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect();
    let generic = |p: &str| matches!(p.to_ascii_lowercase().as_str(), "home" | "homepage" | "home page" | "welcome" | "start" | "start page");
    match parts.as_slice() { [] => t.to_string(), [one] => one.to_string(), [first, .., last] => if generic(first) { last.to_string() } else { first.to_string() } }
}
// The bar's buttons, as keys: a loose bookmark is its address, a folder its top-level name (all its bookmarks move together).
pub fn item_key(e: &Entry) -> String { if e.folder.trim().is_empty() { format!("p:{}", e.url) } else { format!("f:{}", top(&e.folder)) } }
pub fn top(folder: &str) -> &str { folder.split(SEP).next().unwrap_or(folder).trim() }
// Puts the bookmarks in the order of the bar's buttons (drag to rearrange). Stable: a folder keeps its own order, and anything not in
// `order` (added meanwhile by another window) stays, after the rest.
pub fn arrange(list: &mut [Entry], order: &[String]) { list.sort_by_key(|e| { let k = item_key(e); order.iter().position(|o| *o == k).unwrap_or(order.len()) }); }
// The same order for the saved folder list (empty top-level folders are bar buttons too); subfolders follow their top folder.
fn arrange_folders(folders: &mut [String], order: &[String]) { folders.sort_by_key(|f| { let k = format!("f:{}", top(f)); order.iter().position(|o| *o == k).unwrap_or(order.len()) }); }
// A folder path in its one canonical form: parts trimmed, control characters and empty parts dropped, at most MAX_DEPTH parts,
// bounded like a title. "" is the bar itself (no folder).
pub fn normalize(path: &str) -> String {
    let parts: Vec<String> = path.split(SEP).map(|p| clean(p, MAX_TITLE).trim().to_string()).filter(|p| !p.is_empty()).take(MAX_DEPTH).collect();
    let joined = parts.join(SEP); if joined.chars().count() > MAX_TITLE { String::new() } else { joined }
}
// A folder name typed by the user: one part, so a slash cannot split it into a path (shown as the look-alike U+2215).
pub fn folder_name(name: &str) -> String { clean(name, MAX_FOLDER_NAME).replace('/', "\u{2215}").trim().to_string() }
pub fn parent(path: &str) -> &str { path.rfind(SEP).map_or("", |i| &path[..i]) }
pub fn leaf(path: &str) -> &str { path.rfind(SEP).map_or(path, |i| &path[i + SEP.len()..]) }
pub fn join(parent: &str, name: &str) -> String { if parent.is_empty() { name.to_string() } else { format!("{parent}{SEP}{name}") } }
fn within(folder: &str, path: &str) -> bool { folder == path || folder.starts_with(&format!("{path}{SEP}")) }
fn depth(path: &str) -> usize { if path.is_empty() { 0 } else { path.matches(SEP).count() + 1 } }
// Every folder: the saved list first (its order), then folders only bookmarks name, each with all its parents; parents before children.
pub fn all_folders(entries: &[Entry], saved: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new(); let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new(); let mut last = "";
    let mut add = |path: &str, out: &mut Vec<String>| { let mut at = String::new(); for part in path.split(SEP).filter(|p| !p.is_empty()) { at = join(&at, part); if !seen.contains(&at) { seen.insert(at.clone()); out.push(at.clone()); } } };
    for f in saved { add(f, &mut out); }
    for e in entries { if !e.folder.is_empty() && e.folder != last { last = &e.folder; add(&e.folder, &mut out); } }
    // Tree order: each folder directly after its parent, siblings in first-seen order.
    fn walk(all: &[String], under: &str, out: &mut Vec<String>) { for f in all.iter().filter(|f| parent(f) == under) { out.push(f.clone()); walk(all, f, out); } }
    let mut tree = Vec::new(); walk(&out, "", &mut tree); tree.truncate(FOLDER_LIMIT); tree
}
pub fn web(url: &str) -> bool { (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 8192 && !url.contains(['\t', '\n', '\r']) && url.len() > 8 }
pub fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

#[cfg(test)] pub fn parse(text: &str) -> Vec<Entry> { parse_all(text).0 }
// The bar's buttons in order: the saved order for what still exists, then anything new at the end. An empty folder has no
// bookmark to place it, so without this order it could not be moved (reported 2026-12-14).
pub fn bar_order(entries: &[Entry], folders: &[String], order: &[String]) -> Vec<String> {
    let mut natural: Vec<String> = Vec::new(); let mut seen = std::collections::HashSet::new();
    for k in entries.iter().map(item_key).chain(folders.iter().map(|f| format!("f:{}", top(f)))) { if seen.insert(k.clone()) { natural.push(k); } }
    let mut out: Vec<String> = Vec::with_capacity(natural.len());
    for k in order.iter().chain(natural.iter()) { if seen.remove(k) { out.push(k.clone()); } }
    out
}
// The bookmarks, the saved folder list and the bar order. A "bar" line gives a folder button's place; older versions skip it.
pub fn parse_all(text: &str) -> (Vec<Entry>, Vec<String>, Vec<String>) {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) { return (Vec::new(), Vec::new(), Vec::new()); } // Unknown or damaged files are ignored, never trusted.
    let (mut out, mut folders): (Vec<Entry>, Vec<String>) = (Vec::new(), Vec::new());
    let mut places: Vec<(usize, String)> = Vec::new(); let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for line in lines {
        if let Some((at, name)) = line.strip_prefix("bar\t").and_then(|l| l.split_once('\t')) { if places.len() < FOLDER_LIMIT && let Ok(at) = at.parse() { places.push((at, format!("f:{}", normalize(name)))); } continue; }
        if let Some(path) = line.strip_prefix("folder\t") { let p = normalize(path); if !p.is_empty() && !folders.contains(&p) && folders.len() < FOLDER_LIMIT { folders.push(p); } continue; }
        if out.len() >= LIMIT { continue; }
        let mut p = line.splitn(4, '\t');
        let (Some(url), Some(added), Some(folder), Some(title)) = (p.next(), p.next(), p.next(), p.next()) else { continue };
        if web(url) && seen.insert(url) { out.push(Entry { url: url.into(), title: clean(title, MAX_TITLE), folder: normalize(folder), added: added.parse().unwrap_or(0) }); }
    }
    let mut order = bar_order(&out, &all_folders(&out, &folders), &[]);
    places.sort_by_key(|p| p.0);
    for (at, key) in places { if let Some(from) = order.iter().position(|k| *k == key) { order.remove(from); order.insert(at.min(order.len()), key); } }
    (out, folders, order)
}
fn serialize(entries: &[Entry], folders: &[String], order: &[String]) -> String {
    let mut text = format!("{HEADER}\n");
    for e in entries.iter().take(LIMIT) { text.push_str(&format!("{}\t{}\t{}\t{}\n", e.url, e.added, normalize(&e.folder), clean(&e.title, MAX_TITLE))); }
    // Every known folder, so a folder outlives its last bookmark (as in Edge) until it is deleted.
    let every = all_folders(entries, folders);
    for f in &every { text.push_str(&format!("folder\t{f}\n")); }
    for (at, key) in bar_order(&entries[..entries.len().min(LIMIT)], &every, order).iter().enumerate() { if let Some(name) = key.strip_prefix("f:") { text.push_str(&format!("bar\t{at}\t{name}\n")); } }
    text
}
fn read(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    use std::os::windows::fs::MetadataExt;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > MAX_BYTES { return None; }
    let mut bytes = Vec::new(); File::open(path).ok()?.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

// The saved file before a change rewrites it. One that is there but cannot be opened right now stops the change (an empty list would
// replace every bookmark); a damaged one is copied aside first.
fn existing(path: &Path) -> Result<Option<String>, String> {
    const BUSY: &str = "Your saved bookmarks can't be read right now, so nothing was changed. Try again shortly.";
    match fs::symlink_metadata(path) { Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None), Err(_) => return Err(BUSY.into()), Ok(m) if m.len() == 0 => return Ok(None), Ok(_) => {} }
    if let Some(t) = read(path) && t.lines().next() == Some(HEADER) { return Ok(Some(t)); }
    File::open(path).map_err(|_| BUSY)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    fs::copy(path, path.with_file_name(format!("native-bookmarks-damaged-{stamp}.v1"))).map_err(|_| BUSY)?;
    Ok(None)
}

// `version` is new after every change to the entries, folders or order, so what is worked out from them (the bar's buttons) can be kept until then.
pub struct Bookmarks { root: Option<PathBuf>, pub entries: Vec<Entry>, saved_folders: Vec<String>, order: Vec<String>, version: u64 }
fn next_version() -> u64 { static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }
impl Bookmarks {
    // private: show saved bookmarks, never write.
    pub fn load(data: &Path, private: bool) -> Self {
        let (entries, saved_folders, order) = read(&data.join(FILE)).map(|t| parse_all(&t)).unwrap_or_default();
        Self { root: (!private).then(|| data.to_path_buf()), entries, saved_folders, order, version: next_version() }
    }
    pub fn version(&self) -> u64 { self.version }
    pub fn contains(&self, url: &str) -> bool { self.entries.iter().any(|e| e.url == url) }
    pub fn get(&self, url: &str) -> Option<&Entry> { self.entries.iter().find(|e| e.url == url) }
    /// Every folder in tree order (parents before children).
    pub fn folders(&self) -> Vec<String> { all_folders(&self.entries, &self.saved_folders) }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() && self.saved_folders.is_empty() }
    // Applies a change to the latest saved list (or to this window's list when private) and saves it.
    fn change(&mut self, f: impl FnOnce(&mut Vec<Entry>, &mut Vec<String>)) -> Result<(), String> { self.change_order(|list, folders, _| f(list, folders)) }
    // As `change`, for the changes that also move or rename a button on the bar.
    fn change_order(&mut self, f: impl FnOnce(&mut Vec<Entry>, &mut Vec<String>, &mut Vec<String>)) -> Result<(), String> {
        let settle = |list: &mut Vec<Entry>, folders: &mut Vec<String>, order: &mut Vec<String>| { *folders = all_folders(list, folders); *order = bar_order(list, folders, order); arrange_folders(folders, order); };
        let Some(root) = self.root.clone() else { f(&mut self.entries, &mut self.saved_folders, &mut self.order); settle(&mut self.entries, &mut self.saved_folders, &mut self.order); self.version = next_version(); return Ok(()); };
        let _lock = crate::preferences::Lock::open(&root.join("native-bookmarks.lock"))
            .map_err(|_| "Another window is saving bookmarks. Try again shortly.")?;
        let path = root.join(FILE);
        let (mut list, mut folders, mut order) = existing(&path)?.map(|t| parse_all(&t)).unwrap_or_default();
        f(&mut list, &mut folders, &mut order);
        settle(&mut list, &mut folders, &mut order);
        let text = serialize(&list, &folders, &order);
        let temp = root.join(format!("native-bookmarks-{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new().write(true).create(true).truncate(true).open(&temp).map_err(|_| "Bookmarks could not be prepared.")?;
            file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).map_err(|_| "Bookmarks could not be written.")?;
            drop(file);
            let w = |p: &Path| p.to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
            if unsafe { MoveFileExW(w(&temp).as_ptr(), w(&path).as_ptr(), 1 | 8) } == 0 { return Err("Bookmarks could not be replaced."); }
            Ok(())
        })();
        if result.is_err() { let _ = fs::remove_file(&temp); }
        result?;
        crate::bookmark_icons::prune(&root, &list.iter().map(|e| e.url.as_str()).collect::<Vec<_>>()); // a removed site's icon goes with it
        self.saved_folders = folders; self.order = order; self.entries = list; self.version = next_version();
        Ok(())
    }
    /// Creates `name` inside `parent` ("" = on the bar); returns the new folder's path.
    pub fn add_folder(&mut self, parent: &str, name: &str) -> Result<String, String> {
        let name = folder_name(name);
        if name.is_empty() { return Err("Enter a folder name.".into()); }
        let path = join(parent, &name);
        if depth(&path) > MAX_DEPTH { return Err(format!("Folders can be nested up to {MAX_DEPTH} levels.")); }
        if path.chars().count() > MAX_TITLE { return Err("That folder name is too long here.".into()); }
        if self.folders().contains(&path) { return Err("A folder with that name is already there.".into()); }
        if self.folders().len() >= FOLDER_LIMIT { return Err(format!("You have {FOLDER_LIMIT} folders; delete one before adding another.")); }
        let (p, added) = (path.clone(), path.clone());
        self.change(|list, folders| { let mut all = all_folders(list, folders); if !all.contains(&p) && all.len() < FOLDER_LIMIT { all.push(p); } *folders = all; })?;
        if !self.folders().contains(&added) { return Err("The folder could not be added.".into()); }
        Ok(path)
    }
    /// Renames a folder; its bookmarks and subfolders move with it.
    pub fn rename_folder(&mut self, path: &str, name: &str) -> Result<String, String> {
        let name = folder_name(name);
        if name.is_empty() { return Err("Enter a folder name.".into()); }
        let to = join(parent(path), &name);
        if to == path { return Ok(to); }
        if self.folders().contains(&to) { return Err("A folder with that name is already there.".into()); }
        if to.chars().count() > MAX_TITLE { return Err("That folder name is too long here.".into()); }
        let (from, dest) = (path.to_string(), to.clone());
        let moved = |f: &str| if within(f, &from) { format!("{dest}{}", &f[from.len()..]) } else { f.to_string() };
        let (old_key, new_key) = (format!("f:{path}"), format!("f:{to}")); // Only a top-level folder has a button; a renamed one stays in its place.
        self.change_order(|list, folders, order| { let all: Vec<String> = all_folders(list, folders).iter().map(|f| moved(f)).collect(); for e in list.iter_mut() { e.folder = moved(&e.folder); } *folders = all; for k in order.iter_mut() { if *k == old_key { k.clone_from(&new_key); } } })?;
        Ok(to)
    }
    /// Deletes a folder with everything inside it (as Edge does); returns how many bookmarks went with it.
    pub fn delete_folder(&mut self, path: &str) -> Result<usize, String> {
        let p = path.to_string(); if p.is_empty() { return Ok(0); }
        let mut removed = 0;
        self.change(|list, folders| { let before = list.len(); list.retain(|e| !within(&e.folder, &p)); removed = before - list.len(); let all: Vec<String> = all_folders(list, folders).into_iter().filter(|f| !within(f, &p)).collect(); *folders = all; })?;
        Ok(removed)
    }
    /// The bookmark box: a new name and folder for a saved page ("" = the bar). A folder that does not exist (deleted meanwhile in
    /// another window) is created again.
    pub fn set(&mut self, url: &str, title: &str, folder: &str) -> Result<(), String> {
        let (url, title, folder) = (url.to_string(), clean(title.trim(), MAX_TITLE), normalize(folder));
        if self.get(&url).is_none() { return Err("This bookmark was removed.".into()); }
        self.change(|list, folders| { if let Some(e) = list.iter_mut().find(|e| e.url == url) { e.title = title; e.folder = folder.clone(); } let mut all = all_folders(list, folders); if !folder.is_empty() && !all.contains(&folder) { all.push(folder); } *folders = all; })
    }
    /// Opens every bookmark in a folder (and its subfolders): their addresses in order.
    pub fn in_folder(&self, path: &str) -> Vec<String> { self.entries.iter().filter(|e| within(&e.folder, path)).map(|e| e.url.clone()).collect() }
    // Returns whether the page is now bookmarked.
    pub fn toggle(&mut self, url: &str, title: &str) -> Result<bool, String> {
        if !web(url) { return Err("Only web pages can be bookmarked.".into()); }
        let remove = self.contains(url);
        let (key, title) = (url.to_string(), clean(&short_title(title), MAX_TITLE));
        self.change(|list, _| if remove { list.retain(|e| e.url != key) } else if !list.iter().any(|e| e.url == key) && list.len() < LIMIT { list.push(Entry { url: key, title, folder: String::new(), added: now() }) })?;
        if !remove && !self.contains(url) { return Err("You have 2,000 bookmarks; remove one before adding another.".into()); }
        Ok(!remove)
    }
    /// The bar's buttons in their order, as keys.
    pub fn bar(&self) -> Vec<String> { bar_order(&self.entries, &self.folders(), &self.order) }
    /// Shows a new order while a button is dragged; `arrange` saves it.
    pub fn preview(&mut self, order: &[String]) { arrange(&mut self.entries, order); self.order = order.to_vec(); self.version = next_version(); }
    // Saves the bar's new button order (merged with the file, as every change is).
    pub fn arrange(&mut self, order: &[String]) -> Result<(), String> { self.change_order(|list, _, saved| { arrange(list, order); *saved = order.to_vec(); }) }
    // Renames a favorite (tests; the bookmark box uses set).
    #[cfg(test)] pub fn rename(&mut self, url: &str, title: &str) -> Result<(), String> { let (url, title) = (url.to_string(), clean(title.trim(), MAX_TITLE)); self.change(|list, _| for e in list.iter_mut().filter(|e| e.url == url) { e.title = title.clone(); }) }
    pub fn remove(&mut self, url: &str) -> Result<(), String> { let url = url.to_string(); self.change(|list, _| list.retain(|e| e.url != url)) }
    // WPF BookmarkImport.Add: web addresses only, no duplicates, up to the limit; returns how many were added.
    pub fn import(&mut self, items: Vec<Entry>) -> Result<usize, String> {
        let mut added = 0;
        self.change(|list, _| { let mut have: std::collections::HashSet<String> = list.iter().map(|x| x.url.clone()).collect(); for mut e in items {
            if list.len() >= LIMIT { break; }
            if !web(&e.url) || !have.insert(e.url.clone()) { continue; }
            e.title = clean(&e.title, MAX_TITLE); e.folder = normalize(&e.folder); list.push(e); added += 1;
        } })?;
        Ok(added)
    }
}

// WPF export format: a JSON array of {"Title","Url","VisitedAt","Folder"?}.
pub fn to_json(entries: &[Entry]) -> String {
    let esc = |s: &str| { let mut o = String::new(); for c in s.chars() { match c { '"' => o.push_str("\\\""), '\\' => o.push_str("\\\\"), c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)), c => o.push(c) } } o };
    let mut out = String::from("[\n");
    for (i, e) in entries.iter().enumerate() {
        out.push_str(&format!("  {{\"Title\": \"{}\", \"Url\": \"{}\", \"VisitedAt\": \"{}\"", esc(&e.title), esc(&e.url), iso(e.added)));
        if !e.folder.is_empty() { out.push_str(&format!(", \"Folder\": \"{}\"", esc(&e.folder))); }
        out.push_str(if i + 1 < entries.len() { "},\n" } else { "}\n" });
    }
    out.push(']'); out
}
// UTC "YYYY-MM-DDTHH:MM:SSZ" (days-from-civil inverse).
pub fn iso(secs: u64) -> String {
    let (days, rem) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1; let m = if mp < 10 { mp + 3 } else { mp - 9 }; let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}
// A strict, bounded reader for that format: an array of flat objects; string fields are kept, others are skipped.
pub fn from_json(text: &str) -> Result<Vec<Entry>, String> {
    use crate::json::Value;
    let bad = || "This is not a Raijin bookmarks file.".to_string();
    let v = crate::json::parse_limited(text, MAX_BYTES as usize, 1_000_000).ok_or_else(bad)?; let list = v.arr().filter(|l| l.len() <= 100_000).ok_or_else(bad)?;
    list.iter().map(|item| {
        let Value::Obj(fields) = item else { return Err(bad()) };
        if fields.iter().any(|(_, v)| matches!(v, Value::Arr(_) | Value::Obj(_))) { return Err(bad()); }
        let field = |key: &str| item.get(key).and_then(Value::str).unwrap_or("").to_string();
        Ok(Entry { url: field("Url"), title: field("Title"), folder: field("Folder"), added: now() })
    }).collect()
}

#[cfg(test)] mod tests {
    use super::*;
    // Parallel tests can read the same clock tick (100 ns on Windows): the counter keeps each test's folder its own.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    fn root() -> PathBuf {
        let r = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-bookmarks-unit-{}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        fs::create_dir_all(&r).unwrap(); r
    }
    #[test] fn a_worst_case_file_stays_within_the_reader_limit_and_round_trips() {
        let r = root();
        let wide = "\u{1F600}".repeat(MAX_TITLE); // 4 UTF-8 bytes per character
        let entries: Vec<Entry> = (0..LIMIT).map(|i| { let head = format!("https://x.test/{i:05}/"); Entry { url: format!("{head}{}", "a".repeat(8192 - head.len())), title: wide.clone(), folder: wide.clone(), added: u64::MAX } }).collect();
        // Plus the most folder lines the writer can add, each path as long as a path can be (512 characters of 4 bytes).
        let folders: Vec<String> = (0..FOLDER_LIMIT).map(|i| format!("{i:03}{}", "\u{1F600}".repeat(MAX_TITLE - 3))).collect();
        let text = serialize(&entries, &folders, &[]);
        assert_eq!(text.matches("\nfolder\t").count(), FOLDER_LIMIT);
        assert!(text.len() as u64 <= MAX_BYTES, "writer {} exceeds reader {}", text.len(), MAX_BYTES);
        let path = r.join(FILE); fs::write(&path, &text).unwrap();
        let back = parse(&read(&path).expect("the reader must accept the writer's largest output"));
        assert_eq!(back.len(), LIMIT); assert_eq!(back[LIMIT - 1], entries[LIMIT - 1]);
        let mut over = text.into_bytes(); over.resize(MAX_BYTES as usize + 1, b'\n'); fs::write(&path, over).unwrap();
        assert!(read(&path).is_none(), "a file beyond the bound is still refused");
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn bar_order_moves_bookmarks_and_whole_folders_and_is_saved() {
        let e = |u: &str, f: &str| Entry { url: format!("https://{u}.test/"), title: u.into(), folder: f.into(), added: 0 };
        let mut list = vec![e("a", ""), e("b", "Work"), e("c", ""), e("d", "Work / Sub"), e("x", "")];
        arrange(&mut list, &["p:https://c.test/".into(), "f:Work".into(), "p:https://a.test/".into()]);
        let urls: Vec<&str> = list.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(urls, ["c", "b", "d", "a", "x"]); // folder kept together and in its own order; unknown "x" last
        let r = root(); let mut b = Bookmarks::load(&r, false);
        for u in ["a", "b", "c"] { b.toggle(&format!("https://{u}.test/"), u).unwrap(); }
        b.arrange(&["p:https://c.test/".into(), "p:https://a.test/".into(), "p:https://b.test/".into()]).unwrap();
        let saved: Vec<String> = Bookmarks::load(&r, false).entries.iter().map(|e| e.title.clone()).collect();
        assert_eq!(saved, ["c", "a", "b"]);
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn new_favorites_get_short_names_and_can_be_renamed() {
        assert_eq!(short_title("(3) Never Gonna Give You Up - YouTube"), "Never Gonna Give You Up");
        assert_eq!(short_title("YouTube"), "YouTube");
        assert_eq!(short_title("Home - Example News"), "Example News");
        assert_eq!(short_title("Inbox | Proton Mail"), "Inbox");
        assert_eq!(short_title("Weather \u{2014} Forecast \u{2014} Example"), "Weather");
        assert_eq!(short_title("  "), "");
        assert_eq!(short_title("(beta) Tool"), "(beta) Tool");
        let r = root(); let mut b = Bookmarks::load(&r, false);
        assert!(b.toggle("https://y.test/watch", "(1) Song - YouTube").unwrap()); assert_eq!(b.entries[0].title, "Song");
        b.rename("https://y.test/watch", "  My song\t ").unwrap(); assert_eq!(Bookmarks::load(&r, false).entries[0].title, "My song");
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn toggle_merges_windows_and_private_never_writes() {
        let r = root();
        let (mut one, mut two) = (Bookmarks::load(&r, false), Bookmarks::load(&r, false));
        assert!(one.toggle("https://a.test/", "A\tx").unwrap()); assert!(two.toggle("https://b.test/", "B").unwrap());
        let saved = Bookmarks::load(&r, false).entries; assert_eq!(saved.len(), 2); assert_eq!(saved[0].title, "Ax");
        assert!(!two.toggle("https://a.test/", "").unwrap()); assert_eq!(Bookmarks::load(&r, false).entries.len(), 1);
        assert!(one.toggle("file:///c:/x", "x").is_err());
        let mut private = Bookmarks::load(&r, true); assert!(private.contains("https://b.test/"));
        private.toggle("https://p.test/", "P").unwrap(); assert!(private.contains("https://p.test/")); assert!(!Bookmarks::load(&r, false).contains("https://p.test/"));
        // A file held by another program stops the change instead of replacing every bookmark with the new one.
        use std::os::windows::fs::OpenOptionsExt;
        let held = OpenOptions::new().read(true).write(true).share_mode(0).open(r.join(FILE)).unwrap();
        assert!(two.toggle("https://c.test/", "C").is_err()); drop(held);
        assert!(Bookmarks::load(&r, false).contains("https://b.test/"));
        fs::write(r.join(FILE), "junk").unwrap(); assert!(Bookmarks::load(&r, false).entries.is_empty());
        two.toggle("https://c.test/", "C").unwrap(); // a damaged file is kept aside
        let aside: Vec<_> = fs::read_dir(&r).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("native-bookmarks-damaged-")).collect();
        assert!(aside.len() == 1 && fs::read(aside[0].path()).unwrap() == b"junk");
    }
    #[test] fn bookmark_write_lease_rejects_another_writer_until_released() {
        let r = root();
        let mut first = Bookmarks::load(&r, false);
        let mut second = Bookmarks::load(&r, false);
        let lock = crate::preferences::Lock::open(&r.join("native-bookmarks.lock")).unwrap();
        assert!(first.toggle("https://a.test/", "A").is_err());
        assert!(!r.join(FILE).exists());
        drop(lock);
        first.toggle("https://a.test/", "A").unwrap();
        second.toggle("https://b.test/", "B").unwrap();
        assert_eq!(Bookmarks::load(&r, false).entries.len(), 2);
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn wpf_json_round_trips_and_import_is_bounded() {
        let e = vec![Entry { url: "https://a.test/?q=\"x\"".into(), title: "A \\ \"quoted\"".into(), folder: "Bar".into(), added: 1_700_000_000 }];
        let back = from_json(&to_json(&e)).unwrap(); assert_eq!((back[0].url.as_str(), back[0].title.as_str(), back[0].folder.as_str()), (e[0].url.as_str(), e[0].title.as_str(), "Bar"));
        assert_eq!(iso(1_700_000_000), "2023-11-14T22:13:20Z"); assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        let wpf = r#"[{"Title":"W","Url":"https://w.test/","VisitedAt":"2026-01-01T10:00:00+01:00"},{"Title":"J","Url":"javascript:alert(1)","VisitedAt":"x"},{"Title":"N","Url":"https://n.test/","Extra":12.5,"Ok":true,"Z":null}]"#;
        let items = from_json(wpf).unwrap(); assert_eq!(items.len(), 3);
        for junk in ["{}", "[{\"Url\":[1]}]", "[{\"Url\":\"x\"", "[1]"] { assert!(from_json(junk).is_err(), "{junk}"); }
        assert_eq!(from_json(r#"[{"Title":"Caf\u00e9 \ud83c\udf00","Url":"https://e.test/"}]"#).unwrap()[0].title, "Caf\u{e9} \u{1F300}", "an exported emoji comes back whole");
        let r = root(); let mut b = Bookmarks::load(&r, false);
        assert_eq!(b.import(items.clone()).unwrap(), 2); assert_eq!(b.import(items).unwrap(), 0);
        let many = (0..2500).map(|i| Entry { url: format!("https://s{i}.test/"), title: String::new(), folder: String::new(), added: 0 }).collect();
        b.import(many).unwrap(); assert_eq!(Bookmarks::load(&r, false).entries.len(), LIMIT);
    }
    #[test] fn folders_are_created_nested_moved_renamed_and_deleted_like_edge() {
        let r = root(); let mut b = Bookmarks::load(&r, false);
        for u in ["a", "b", "c"] { b.toggle(&format!("https://{u}.test/"), u).unwrap(); }
        let work = b.add_folder("", " Work ").unwrap(); assert_eq!(work, "Work");
        let sub = b.add_folder(&work, "Pro/jects").unwrap(); assert_eq!(sub, "Work / Pro\u{2215}jects"); // a slash never splits a name
        assert!(b.add_folder("", "Work").is_err(), "duplicate"); assert!(b.add_folder("", "  ").is_err(), "empty");
        // An empty folder survives a reload and another window's change.
        let mut other = Bookmarks::load(&r, false); assert_eq!(other.folders(), ["Work", "Work / Pro\u{2215}jects"]);
        other.toggle("https://d.test/", "d").unwrap(); assert_eq!(Bookmarks::load(&r, false).folders().len(), 2);
        b.set("https://a.test/", "Alpha", &sub).unwrap(); b.set("https://b.test/", "b", &work).unwrap();
        let saved = Bookmarks::load(&r, false);
        assert_eq!((saved.get("https://a.test/").unwrap().title.as_str(), saved.get("https://a.test/").unwrap().folder.as_str()), ("Alpha", "Work / Pro\u{2215}jects"));
        assert_eq!(saved.in_folder("Work"), ["https://a.test/", "https://b.test/"]);
        // Moving the last bookmark out keeps the folder (Edge keeps empty folders).
        b.set("https://a.test/", "Alpha", "").unwrap(); assert!(Bookmarks::load(&r, false).folders().contains(&sub));
        b.set("https://a.test/", "Alpha", &sub).unwrap();
        // Rename moves its bookmarks and subfolders.
        let renamed = b.rename_folder("Work", "Job").unwrap(); assert_eq!(renamed, "Job");
        let saved = Bookmarks::load(&r, false); assert_eq!(saved.folders(), ["Job", "Job / Pro\u{2215}jects"]);
        assert_eq!(saved.get("https://a.test/").unwrap().folder, "Job / Pro\u{2215}jects"); assert_eq!(saved.get("https://b.test/").unwrap().folder, "Job");
        b.add_folder("", "Home").unwrap(); assert!(b.rename_folder("Job", "Home").is_err(), "rename onto an existing folder");
        // Delete removes the folder, its subfolders and the bookmarks inside; others stay.
        assert_eq!(b.delete_folder("Job").unwrap(), 2);
        let saved = Bookmarks::load(&r, false); assert_eq!(saved.folders(), ["Home"]);
        let left: Vec<&str> = saved.entries.iter().map(|e| e.url.as_str()).collect(); assert_eq!(left, ["https://c.test/", "https://d.test/"]);
        // Depth and count are bounded.
        let mut at = String::new(); for i in 0..MAX_DEPTH { at = b.add_folder(&at, &format!("L{i}")).unwrap(); }
        assert!(b.add_folder(&at, "deeper").is_err());
        // A file with folder lines stays readable by the previous reader, which needs four fields per line and so skips them.
        let text = fs::read_to_string(r.join(FILE)).unwrap();
        let old: Vec<&str> = text.lines().skip(1).filter(|l| l.splitn(4, '\t').count() == 4).collect();
        assert_eq!(old.len(), 2); assert!(text.lines().any(|l| l == "folder\tHome"));
        // Private windows change only their own copy.
        let mut private = Bookmarks::load(&r, true); private.add_folder("", "Secret").unwrap(); assert!(private.folders().contains(&"Secret".to_string()));
        assert!(!Bookmarks::load(&r, false).folders().contains(&"Secret".to_string()));
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn a_new_empty_folder_can_be_moved_and_stays_where_it_was_put() {
        let r = root(); let mut b = Bookmarks::load(&r, false);
        let (a, c) = ("https://a.test/", "https://c.test/");
        b.toggle(a, "a").unwrap(); b.toggle(c, "c").unwrap(); b.add_folder("", "New").unwrap();
        let keys = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let (pa, pc) = (format!("p:{a}"), format!("p:{c}"));
        assert_eq!(b.bar(), keys(&[&pa, &pc, "f:New"]));
        let moved = keys(&[&pa, "f:New", &pc]);
        b.preview(&moved); assert_eq!(b.bar(), moved, "the drag shows it moving");
        b.arrange(&moved).unwrap(); assert_eq!(Bookmarks::load(&r, false).bar(), moved, "and the place is saved");
        b.rename_folder("New", "Renamed").unwrap(); assert_eq!(Bookmarks::load(&r, false).bar(), keys(&[&pa, "f:Renamed", &pc]));
        b.toggle("https://z.test/", "z").unwrap(); assert_eq!(b.bar(), keys(&[&pa, "f:Renamed", &pc, "p:https://z.test/"]), "a new favorite goes to the end");
        // A file written before this change (folder lines last) reads as before.
        let old = format!("{HEADER}\n{a}\t0\t\ta\nfolder\tEmpty\n");
        fs::write(r.join(FILE), old).unwrap(); assert_eq!(Bookmarks::load(&r, false).bar(), keys(&[&pa, "f:Empty"]));
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn bar_order_includes_empty_folders_and_imports_keep_paths() {
        let r = root(); let mut b = Bookmarks::load(&r, false);
        b.toggle("https://a.test/", "a").unwrap(); b.add_folder("", "Empty").unwrap();
        b.arrange(&["f:Empty".into(), "p:https://a.test/".into()]).unwrap();
        assert_eq!(Bookmarks::load(&r, false).folders(), ["Empty"]);
        let n = b.import(vec![Entry { url: "https://i.test/".into(), title: "i".into(), folder: " Edge  /  Bar / Sub ".into(), added: 0 }]).unwrap(); assert_eq!(n, 1);
        let saved = Bookmarks::load(&r, false); assert_eq!(saved.get("https://i.test/").unwrap().folder, "Edge / Bar / Sub");
        assert_eq!(saved.folders(), ["Empty", "Edge", "Edge / Bar", "Edge / Bar / Sub"]);
        fs::remove_dir_all(r).unwrap();
    }
}
// Opt-in: what working out the bar costs with a full list, and that the version moves with every change.
#[cfg(test)] mod bar_cost {
    use super::*;
    #[test] #[ignore] fn bar_cost() {
        let entries: Vec<Entry> = (0..LIMIT).map(|i| Entry { url: format!("https://book{i:04}.example/path/{i}"), title: format!("Title {i}"), folder: if i < 30 { String::new() } else { format!("Folder {:02} / Sub {}", i % 40, i % 5) }, added: 0 }).collect();
        let b = Bookmarks { root: None, entries, saved_folders: Vec::new(), order: Vec::new(), version: 1 };
        let t = std::time::Instant::now(); for _ in 0..200 { std::hint::black_box(b.bar()); } eprintln!("BAR 2000 bookmarks: {:.2} ms each time", t.elapsed().as_secs_f64() * 1e3 / 200.0);
        let t = std::time::Instant::now(); for _ in 0..200 { std::hint::black_box(b.folders()); } eprintln!("BAR folder list: {:.2} ms", t.elapsed().as_secs_f64() * 1e3 / 200.0);
    }
    #[test] fn every_change_moves_the_version() {
        let mut b = Bookmarks { root: None, entries: Vec::new(), saved_folders: Vec::new(), order: Vec::new(), version: 0 }; let mut last = b.version();
        let mut moved = |b: &Bookmarks, what: &str| { assert_ne!(b.version(), last, "{what}"); last = b.version(); };
        b.toggle("https://a.test/", "A").unwrap(); moved(&b, "add"); b.add_folder("", "F").unwrap(); moved(&b, "folder"); b.set("https://a.test/", "B", "F").unwrap(); moved(&b, "edit");
        b.rename_folder("F", "G").unwrap(); moved(&b, "rename"); b.preview(&["f:G".into()]); moved(&b, "drag"); b.arrange(&["f:G".into()]).unwrap(); moved(&b, "drop"); b.delete_folder("G").unwrap(); moved(&b, "delete");
    }
}
