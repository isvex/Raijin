// Local browsing history for address-bar suggestions, normal windows only (private windows never record or write it),
// like the WPF shell's session history: newest first, one entry per address, at most 2,000. Saved atomically; a save
// merges with what another window of the same profile wrote, so two windows never erase each other's pages. Format 2
// (0.9.42) adds the visit time (seconds since 1970, UTC) for the History page; format 1 loads with unknown times.
// Entries removed on the History page stay removed when another window's file is merged.
use std::{collections::HashSet, fs::{self, File, OpenOptions}, io::{Read, Write}, path::{Path, PathBuf}};

pub const FILE: &str = "native-history.v1";
const HEADER_V1: &str = "RaijinNativeHistory=1";
const HEADER: &str = "RaijinNativeHistory=2";
const MAX_ENTRIES: usize = 2000;
const MAX_TITLE: usize = 512;
// The reader must accept every file the writer can produce (see bookmarks.rs). Largest line: address (8192 bytes), visit time
// (u64, 20 digits), title (512 characters of up to 4 UTF-8 bytes) and three separators; a normal file is a few hundred KB.
const MAX_LINE_BYTES: u64 = 8192 + 20 + MAX_TITLE as u64 * 4 + 3;
const MAX_BYTES: u64 = MAX_ENTRIES as u64 * MAX_LINE_BYTES + 64;

#[link(name = "kernel32")]
unsafe extern "system" { fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32; }

// The file as this window last wrote it (size, last write and creation time). While it still is that file there is nothing of another
// window's to merge: every window replaces the whole file, which changes all of this.
type Stamp = (u64, u64, u64);
fn stamp(path: &Path) -> Option<Stamp> { use std::os::windows::fs::MetadataExt; let m = fs::symlink_metadata(path).ok()?; Some((m.len(), m.last_write_time(), m.creation_time())) }
pub type Entry = (String, String, u64); // address, title, visited
// `known`: the addresses the file held when this window last read or wrote it. One of those that the file no longer holds was removed
// by another window (Clear history, or one entry), and this window's older copy must not bring it back.
pub struct History { root: Option<PathBuf>, pub entries: Vec<Entry>, dirty: bool, cleared: bool, removed: Vec<String>, cutoff: u64, known: HashSet<String>, stamp: Option<Stamp> }

fn clean(s: &str, max: usize) -> String { s.chars().filter(|c| !c.is_control()).take(max).collect() }
fn recordable(url: &str) -> bool { (url.starts_with("https://") || url.starts_with("http://")) && url.len() <= 8192 && !url.contains(['\t', '\n', '\r']) }

pub fn parse(text: &str) -> Vec<Entry> {
    let mut lines = text.lines();
    let v2 = match lines.next() { Some(HEADER) => true, Some(HEADER_V1) => false, _ => return Vec::new() }; // Unknown or damaged history is ignored, never trusted.
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new(); // one lookup per line: comparing with every earlier entry grew with the square of the history
    for line in lines {
        let (url, rest) = line.split_once('\t').unwrap_or((line, ""));
        let (visited, title) = if v2 { rest.split_once('\t').map(|(v, t)| (v.parse().unwrap_or(0), t)).unwrap_or((0, rest)) } else { (0, rest) };
        if recordable(url) && seen.insert(url) { entries.push((url.into(), clean(title, MAX_TITLE), visited)); }
        if entries.len() >= MAX_ENTRIES { break; }
    }
    entries
}
fn serialize(entries: &[Entry]) -> String {
    let mut text = format!("{HEADER}\n");
    for (url, title, visited) in entries { text.push_str(&format!("{url}\t{visited}\t{title}\n")); }
    text
}
fn addresses(entries: &[Entry]) -> HashSet<String> { entries.iter().map(|e| e.0.clone()).collect() }
fn read(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    use std::os::windows::fs::MetadataExt;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > MAX_BYTES { return None; }
    let mut bytes = Vec::new(); File::open(path).ok()?.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

impl History {
    // None root: a private window, which keeps no history at all.
    pub fn load(root: Option<&Path>) -> Self {
        let entries = root.and_then(|r| read(&r.join(FILE))).map(|t| parse(&t)).unwrap_or_default();
        let known = addresses(&entries);
        Self { root: root.map(Path::to_path_buf), entries, dirty: false, cleared: false, removed: Vec::new(), cutoff: 0, known, stamp: None }
    }
    pub fn record(&mut self, url: &str, title: &str) {
        if self.root.is_none() || !recordable(url) { return; }
        let title = clean(title, MAX_TITLE);
        self.entries.retain(|(u, _, _)| u != url);
        self.removed.retain(|u| u != url);
        self.known.remove(url); // visited again: it is new, even if another window removed the old visit
        self.entries.insert(0, (url.into(), title, crate::bookmarks::now()));
        self.entries.truncate(MAX_ENTRIES);
        self.dirty = true;
    }
    // A page's title often arrives after it loaded; update the newest entry for that address.
    pub fn title(&mut self, url: &str, title: &str) {
        if let Some(e) = self.entries.iter_mut().find(|(u, _, _)| u == url) { let t = clean(title, MAX_TITLE); if e.1 != t { e.1 = t; self.dirty = true; } }
    }
    // Imported pages (address, title, visit time): new addresses only, newest first, bounded. Returns how many were added.
    pub fn import(&mut self, entries: Vec<Entry>) -> usize {
        if self.root.is_none() { return 0; }
        let mut added = 0; let mut have = addresses(&self.entries);
        for (url, title, visited) in entries {
            if self.entries.len() >= MAX_ENTRIES || !recordable(&url) || !have.insert(url.clone()) { continue; }
            self.removed.retain(|u| *u != url); self.known.remove(&url); self.entries.push((url, clean(&title, MAX_TITLE), visited)); added += 1;
        }
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.2)); self.dirty |= added > 0;
        added
    }
    // Fixed startup cutoff; saves also filter disk merges so expired entries cannot return here.
    pub fn retain_since(&mut self, cutoff: u64) -> Result<(), String> {
        if self.root.is_none() || cutoff == 0 { return Ok(()); }
        self.cutoff = self.cutoff.max(cutoff);
        self.entries.retain(|e| e.2 >= self.cutoff); self.dirty = true; self.save()
    }
    pub fn refresh_if_clean(&mut self) { if !self.dirty { if let Some(r) = &self.root { self.entries = read(&r.join(FILE)).map(|t| parse(&t)).unwrap_or_default(); self.known = addresses(&self.entries); } } }
    pub fn clear(&mut self) { self.entries.clear(); self.removed.clear(); self.cleared = true; self.dirty = true; }
    // One entry from the History page; it stays removed when another window's entries are merged.
    pub fn remove(&mut self, url: &str) { if self.root.is_none() { return; } self.entries.retain(|(u, _, _)| u != url); if !self.removed.iter().any(|u| u == url) { self.removed.push(url.into()); } self.dirty = true; }
    // Writes pending changes: this window's entries first, then other windows' newer additions; a clear wins.
    pub fn save(&mut self) -> Result<(), String> {
        let Some(root) = self.root.clone() else { return Ok(()); };
        if !self.dirty { return Ok(()); }
        let path = root.join(FILE);
        let mut merged = self.entries.clone();
        if !self.cleared && (self.stamp.is_none() || stamp(&path) != self.stamp) {
            // Only a readable history file says what was removed; a missing or damaged one removes nothing.
            let disk = read(&path).filter(|t| matches!(t.lines().next(), Some(HEADER | HEADER_V1))).map(|t| parse(&t));
            if let Some(disk) = &disk { let there = addresses(disk); merged.retain(|e| !self.known.contains(&e.0) || there.contains(&e.0)); }
            let mut have = addresses(&merged);
            for e in disk.unwrap_or_default() {
                if merged.len() >= MAX_ENTRIES { break; }
                if e.2 >= self.cutoff && !have.contains(&e.0) && !self.removed.contains(&e.0) { have.insert(e.0.clone()); merged.push(e); }
            }
        }
        merged.retain(|e| e.2 >= self.cutoff);
        let temp = root.join(format!("native-history-{}.tmp", std::process::id()));
        let result = (|| {
            let mut f = OpenOptions::new().write(true).create(true).truncate(true).open(&temp).map_err(|_| "History could not be prepared.")?;
            f.write_all(serialize(&merged).as_bytes()).and_then(|_| f.sync_all()).map_err(|_| "History could not be written.")?;
            drop(f);
            let w = |p: &Path| p.to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
            if unsafe { MoveFileExW(w(&temp).as_ptr(), w(&path).as_ptr(), 1 | 8) } == 0 { return Err("History could not be replaced."); }
            Ok(())
        })();
        if result.is_err() { let _ = fs::remove_file(&temp); }
        result?;
        self.stamp = stamp(&path); self.known = addresses(&merged); self.entries = merged; self.dirty = false; self.cleared = false; self.removed.clear();
        Ok(())
    }
}

#[cfg(test)] mod tests {
    use super::*;
    // Opt-in: what a full history costs the window's thread (load, and the save after one visit, split into the merge and the disk write).
    #[test] #[ignore] fn full_history_cost() {
        let r = root(); let entries: Vec<Entry> = (0..MAX_ENTRIES).map(|i| (format!("https://www.site{:03}.example/articles/2026/12/{:05}/a-fairly-normal-page-address", i % 300, i), format!("Some article title number {i}"), 1_700_000_000 + i as u64)).collect();
        fs::write(r.join(FILE), serialize(&entries)).unwrap(); let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
        let mut h = History::load(Some(&r)); let (mut load, mut save, mut disk) = (vec![], vec![], vec![]);
        for i in 0..15 { let t = std::time::Instant::now(); std::hint::black_box(History::load(Some(&r))); load.push(ms(t)); h.record(&format!("https://new{i}.example/"), "x"); let t = std::time::Instant::now(); h.save().unwrap(); save.push(ms(t));
            let t = std::time::Instant::now(); let mut f = File::create(r.join("probe")).unwrap(); f.write_all(serialize(&h.entries).as_bytes()).unwrap(); f.sync_all().unwrap(); disk.push(ms(t)); }
        for v in [&mut load, &mut save, &mut disk] { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); }
        eprintln!("HISTORY 2000 entries: load {:.2} ms, save {:.2} ms (max {:.2}), of which disk about {:.2} ms", load[7], save[7], save[14], disk[7]); fs::remove_dir_all(r).unwrap();
    }
    #[test] fn a_worst_case_file_stays_within_the_reader_limit_and_round_trips(){
        let r=root();
        let wide="\u{1F600}".repeat(MAX_TITLE); // 4 UTF-8 bytes per character
        let entries:Vec<Entry>=(0..MAX_ENTRIES).map(|i|{let head=format!("https://x.test/{i:05}/");(format!("{head}{}","a".repeat(8192-head.len())),wide.clone(),u64::MAX)}).collect();
        let text=serialize(&entries);
        assert!(text.len() as u64<=MAX_BYTES,"writer {} exceeds reader {}",text.len(),MAX_BYTES);
        let path=r.join(FILE);fs::write(&path,&text).unwrap();
        let back=parse(&read(&path).expect("the reader must accept the writer's largest output"));
        assert_eq!(back.len(),MAX_ENTRIES);assert_eq!(back[MAX_ENTRIES-1],entries[MAX_ENTRIES-1]);
        let mut h=History::load(Some(&r));assert_eq!(h.entries.len(),MAX_ENTRIES);
        h.record("https://fresh.test/","Fresh");h.save().unwrap(); // a save of the full store must read back as a full store
        assert_eq!(History::load(Some(&r)).entries.len(),MAX_ENTRIES);
        let mut over=text.into_bytes();over.resize(MAX_BYTES as usize+1,b'\n');fs::write(&path,over).unwrap();
        assert!(read(&path).is_none(),"a file beyond the bound is still refused");
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn retention_filters_unknown_and_expired_visits_and_disk_merges(){
        let r=root();let text="RaijinNativeHistory=2\nhttps://old.test\t99\tOld\nhttps://new.test\t101\tNew\nhttps://unknown.test\t0\tUnknown\n";fs::write(r.join(FILE),text).unwrap();
        let mut h=History::load(Some(&r));h.retain_since(100).unwrap();assert_eq!(h.entries.len(),1);assert_eq!(h.entries[0].0,"https://new.test");
        fs::write(r.join(FILE),text).unwrap();h.record("https://fresh.test","Fresh");h.save().unwrap();let reloaded=History::load(Some(&r));assert_eq!(reloaded.entries.len(),2);assert!(reloaded.entries.iter().all(|e|e.2>=100));
        let mut private=History::load(None);private.retain_since(u64::MAX).unwrap();assert!(private.entries.is_empty());
        fs::remove_dir_all(r).unwrap();
    }
    fn root() -> PathBuf {
        let r = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-history-unit-{}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), { static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }));
        fs::create_dir_all(&r).unwrap(); r
    }
    #[test] fn records_newest_first_bounded_deduplicated_and_private_never_writes() {
        let r = root();
        let mut h = History::load(Some(&r));
        h.record("https://a.test/", "A"); h.record("https://b.test/", "B"); h.record("https://a.test/", "A again");
        assert_eq!(h.entries.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["https://a.test/", "https://b.test/"]);
        h.record("file:///c:/secret", "x"); h.record("https://tab.test/\tinjected", "x"); assert_eq!(h.entries.len(), 2);
        h.title("https://b.test/", "B\ttitle\n"); assert_eq!(h.entries[1].1, "Btitle");
        h.save().unwrap();
        assert_eq!(History::load(Some(&r)).entries, h.entries);
        for n in 0..2100 { h.record(&format!("https://s{n}.test/"), ""); } assert_eq!(h.entries.len(), 2000);
        let mut private = History::load(None); private.record("https://p.test/", "P"); private.save().unwrap(); assert!(private.entries.is_empty());
        fs::write(r.join(FILE), "not history").unwrap(); assert!(History::load(Some(&r)).entries.is_empty());
    }
    #[test] fn a_window_never_brings_back_what_another_window_removed() {
        let r = root();
        let mut one = History::load(Some(&r)); one.record("https://a.test/", "A"); one.record("https://b.test/", "B"); one.save().unwrap();
        let mut two = History::load(Some(&r));
        let urls = || History::load(Some(&r)).entries.into_iter().map(|e| e.0).collect::<Vec<_>>();
        one.remove("https://a.test/"); one.save().unwrap(); // one entry removed on the History page
        two.record("https://c.test/", "C"); two.save().unwrap();
        assert_eq!(urls(), ["https://c.test/", "https://b.test/"]);
        one.clear(); one.save().unwrap(); // Clear history
        two.record("https://d.test/", "D"); two.save().unwrap();
        assert_eq!(urls(), ["https://d.test/"]);
        one.clear(); one.save().unwrap(); two.record("https://d.test/", "D"); two.save().unwrap(); // visited again afterwards: recorded
        assert_eq!(urls(), ["https://d.test/"]);
        fs::remove_file(r.join(FILE)).unwrap(); two.record("https://e.test/", "E"); two.save().unwrap(); // a lost file removes nothing
        assert_eq!(urls(), ["https://e.test/", "https://d.test/"]);
        fs::remove_dir_all(r).unwrap();
    }
    #[test] fn two_windows_merge_and_clear_wins() {
        let r = root();
        let mut one = History::load(Some(&r)); let mut two = History::load(Some(&r));
        one.record("https://one.test/", "1"); one.save().unwrap();
        two.record("https://two.test/", "2"); two.save().unwrap();
        let both = History::load(Some(&r)).entries;
        assert_eq!(both.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["https://two.test/", "https://one.test/"]);
        one.remove("https://one.test/"); one.save().unwrap(); // A removal survives merging the other window's file.
        assert_eq!(History::load(Some(&r)).entries.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), ["https://two.test/"]);
        assert!(History::load(Some(&r)).entries[0].2 > 1_700_000_000);
        fs::write(r.join(FILE), "RaijinNativeHistory=1\nhttps://old.test/\tOld\n").unwrap(); assert_eq!(History::load(Some(&r)).entries[0], ("https://old.test/".into(), "Old".into(), 0));
        two.clear(); two.save().unwrap(); assert!(History::load(Some(&r)).entries.is_empty());
    }
}
