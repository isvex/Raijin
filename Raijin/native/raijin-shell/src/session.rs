// "Continue where I left off" (WPF Settings.RestoreSession, on by default): a normal window saves its tabs (address,
// title, pinned, space), its spaces and the selected tab; the next start reopens them, loading only the selected tab until another is
// clicked. Normal windows own separate slots in the same profile. Private windows never save.
// Saved atomically, bounded, strict parse.
use std::{fs::{self, File, OpenOptions}, io::{Read, Write}, os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}, path::{Path, PathBuf}};

// Format 4 adds a checksum over the entire snapshot. Formats 1–3 remain readable.
pub const FILE: &str = "native-session.v1";
const RESTORE_MARKER: &str = "native-session-restoring";
const MAX_WINDOWS: u8 = 64;
pub const PRESERVE_CLOSE: usize = 0x5241_494A;
pub const RESTORE_TIMER: usize = 0x72F1;
const HEADER_V1: &str = "RaijinNativeSession=1";
const HEADER_V2: &str = "RaijinNativeSession=2";
const HEADER_V3: &str = "RaijinNativeSession=3";
const HEADER: &str = "RaijinNativeSession=4";
const CHECKSUM: &str = "sha256\t";
const FOOTER_BYTES: usize = CHECKSUM.len() + 64 + 1;
pub const ZOOM_MIN: u16 = 30; pub const ZOOM_MAX: u16 = 300;
const MAX_TABS: usize = 500;
// 500 URLs at 8 KiB and titles at 512 four-byte characters, plus space names,
// record overhead and the checksum, fit in 5 MiB. Apply the same cap in both directions.
const MAX_BYTES: usize = 5 * 1024 * 1024;
const MAX_URL: usize = 8192;
const MAX_TITLE: usize = 512;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn CreateMutexW(security: *mut std::ffi::c_void, owner: i32, name: *const u16) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
    fn WaitForSingleObject(handle: *mut std::ffi::c_void, timeout: u32) -> u32;
    fn ReleaseMutex(handle: *mut std::ffi::c_void) -> i32;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved { pub url: String, pub title: String, pub pinned: bool, pub space: usize, pub zoom: u16, pub awake: bool } // space: 1-based into Snapshot.spaces, 0 none; zoom in percent
#[derive(Clone, Debug, PartialEq)]
pub struct SavedSpace { pub name: String, pub color: usize, pub collapsed: bool }
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Snapshot { pub spaces: Vec<SavedSpace>, pub tabs: Vec<Saved>, pub active: usize }

// One open tab as the session file would record it, borrowed from the live tab (no copies).
pub struct LiveTab<'a> { pub url: &'a str, pub title: &'a str, pub pinned: bool, pub space: usize, pub zoom: u16, pub awake: bool }
// Whether the live window still matches `prev` in every value the session file is made from (same inputs give the same file).
pub fn unchanged<'a>(prev: &Snapshot, active: usize, spaces: impl ExactSizeIterator<Item = (&'a str, usize, bool)>, tabs: impl Iterator<Item = LiveTab<'a>>) -> bool {
    if prev.active != active || prev.spaces.len() != spaces.len() { return false; }
    if prev.spaces.iter().zip(spaces).any(|(p, (name, color, collapsed))| p.name != name || p.color != color || p.collapsed != collapsed) { return false; }
    let mut saved = prev.tabs.iter();
    for t in tabs {
        let Some(p) = saved.next() else { return false };
        if (p.url != t.url && p.url != address(t.url)) || p.title != t.title || p.pinned != t.pinned || p.space != t.space || p.zoom != t.zoom || p.awake != t.awake { return false; }
    }
    saved.next().is_none()
}
fn clean(s: &str, max: usize) -> String { s.chars().filter(|c| !c.is_control()).take(max).collect() }
// Web pages are restored by address; anything else (new tab page, about:, internal pages) reopens as a new tab.
fn web(url: &str) -> bool { url.starts_with("https://") || url.starts_with("http://") }
pub fn restorable(url: &str) -> bool { web(url) && url.len() <= MAX_URL && !url.chars().any(char::is_control) }

pub(crate) fn checked_body(text: &str) -> Option<&str> {
    if text.len() > MAX_BYTES { return None; }
    if !text.starts_with(HEADER) { return Some(text); }
    let (body, footer) = text.split_at_checked(text.len().checked_sub(FOOTER_BYTES)?)?;
    let digest = footer.strip_prefix(CHECKSUM)?.strip_suffix('\n')?;
    (body.ends_with('\n') && crate::protection::sha256_hex(body.as_bytes()) == digest).then_some(body)
}

pub(crate) fn parse(body: &str) -> Option<Snapshot> {
    let mut lines = body.lines();
    let format = match lines.next() { Some(HEADER) => 4, Some(HEADER_V3) => 3, Some(HEADER_V2) => 2, Some(HEADER_V1) => 1, _ => return None };
    let v2 = format >= 2; // Unknown or damaged sessions are ignored, never trusted.
    let active = lines.next()?.strip_prefix("active\t")?.parse::<usize>().ok()?;
    let (mut tabs, mut spaces) = (Vec::new(), Vec::new());
    for line in lines {
        if v2 && let Some(rest) = line.strip_prefix("space\t") {
            let mut parts = rest.splitn(3, '\t');
            let (Some(color), Some(collapsed), Some(name)) = (parts.next(), parts.next(), parts.next()) else { return None };
            let color = color.parse::<usize>().ok().filter(|c| *c < crate::kumo::COLORS.len())?;
            let collapsed = match collapsed { "1" => true, "0" => false, _ => return None };
            spaces.push(SavedSpace { name: crate::kumo::clean_name(name), color, collapsed });
            if spaces.len() > crate::kumo::MAX { return None; }
            continue;
        }
        let mut parts = line.splitn(match format { 3 | 4 => 7, 2 => 5, _ => 4 }, '\t');
        let (Some("tab"), Some(pin)) = (parts.next(), parts.next()) else { return None };
        let space = if v2 { parts.next()?.parse::<usize>().ok()? } else { 0 };
        let zoom = if format >= 3 { parts.next()?.parse::<u16>().ok().filter(|z| (ZOOM_MIN..=ZOOM_MAX).contains(z))? } else { 100 };
        let awake = if format >= 3 { match parts.next()? { "1" => true, "0" => false, _ => return None } } else { false };
        let (Some(url), Some(title)) = (parts.next(), parts.next()) else { return None };
        let pinned = match pin { "1" => true, "0" => false, _ => return None };
        if !url.is_empty() && !restorable(url) { return None; }
        tabs.push(Saved { url: url.into(), title: clean(title, MAX_TITLE), pinned, space: if pinned { 0 } else { space }, zoom, awake });
        if tabs.len() > MAX_TABS { return None; }
    }
    if tabs.iter().any(|t| t.space > spaces.len()) || (format == 4 && active >= tabs.len().max(1)) { return None; }
    // Pinned tabs first, then each space's tabs, then the rest, as the tab strip keeps them.
    let key = |t: &Saved| if t.pinned { 0 } else if t.space > 0 { t.space } else { spaces.len() + 1 };
    let active = active.min(tabs.len().saturating_sub(1));
    let active = tabs.get(active).map_or(0, |selected| {
        let selected = key(selected);
        tabs.iter().enumerate().filter(|(i, tab)| key(tab) < selected || (*i < active && key(tab) == selected)).count()
    });
    tabs.sort_by_key(key);
    Some(Snapshot { spaces, tabs, active })
}
// The address a tab is saved under. One over the file's limit would stop the whole session from being saved, so that tab keeps
// its page without the query, or opens as a new tab when even that is too long.
pub fn address(url: &str) -> String {
    if !web(url) || restorable(url) { return url.into(); }
    url.split(['?', '#']).next().filter(|u| restorable(u)).unwrap_or("").into()
}
fn serialize(s: &Snapshot) -> Result<String, &'static str> {
    if s.tabs.len() > MAX_TABS || s.spaces.len() > crate::kumo::MAX {
        return Err("Too many tabs or Kumos to save the session.");
    }
    let mut text = format!("{HEADER}\nactive\t{}\n", s.active.min(s.tabs.len().saturating_sub(1)));
    let spaces = &s.spaces;
    for p in spaces { text.push_str(&format!("space\t{}\t{}\t{}\n", p.color.min(crate::kumo::COLORS.len() - 1), p.collapsed as u8, crate::kumo::clean_name(&p.name))); }
    for t in &s.tabs {
        let url = if web(&t.url) {
            if !restorable(&t.url) { return Err("A tab address exceeds the saved session limits."); }
            t.url.as_str()
        } else { "" };
        let space = if t.pinned || t.space > spaces.len() { 0 } else { t.space };
        text.push_str(&format!("tab\t{}\t{space}\t{}\t{}\t{url}\t{}\n", t.pinned as u8, t.zoom.clamp(ZOOM_MIN, ZOOM_MAX), t.awake as u8, clean(&t.title, MAX_TITLE)));
    }
    if text.len() + FOOTER_BYTES > MAX_BYTES {
        return Err("The saved session exceeds its size limit.");
    }
    Ok(text)
}
fn read(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    use std::os::windows::fs::MetadataExt;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > MAX_BYTES as u64 { return None; }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 != meta.len() { return None; }
    String::from_utf8(bytes).ok()
}

// Archives of interrupted restores. They are never restored automatically: the user opens chosen tabs from the dialog
// (session_recovery.rs), and a fully reopened archive is only renamed (never deleted) so it stops being offered.
const ARCHIVE_PREFIX: &str = "native-session-recovered-";
const REOPENED_PREFIX: &str = "native-session-reopened-";
const MAX_ARCHIVES: usize = 8;
// native-session-recovered-<nanos>-<pid>.v1 exactly; anything else in the folder is ignored.
fn archive_stamp(name: &str, prefix: &str) -> Option<(u128, u32)> {
    let rest = name.strip_prefix(prefix)?.strip_suffix(".v1")?;
    let (stamp, pid) = rest.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_digit());
    (digits(stamp) && digits(pid)).then_some(())?;
    Some((stamp.parse().ok()?, pid.parse().ok()?))
}
// Newest first, bounded.
pub fn archive_names(root: &Path) -> Vec<String> {
    let mut found: Vec<((u128, u32), String)> = fs::read_dir(root).into_iter().flatten().flatten()
        .filter_map(|e| { let n = e.file_name().into_string().ok()?; Some((archive_stamp(&n, ARCHIVE_PREFIX)?, n)) }).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(MAX_ARCHIVES).map(|f| f.1).collect()
}
pub struct Archive { pub name: String, pub tabs: Vec<Saved> }

#[derive(PartialEq)]
enum Restore { Idle, Pending(u64), Preserve }

fn snapshot_path(root: &Path, slot: u8) -> PathBuf {
    if slot == 0 { root.join(FILE) } else { root.join(format!("native-session-window-{slot}.v1")) }
}

fn marker_path(root: &Path, slot: u8) -> PathBuf {
    if slot == 0 { root.join(RESTORE_MARKER) } else { root.join(format!("native-session-window-{slot}-restoring")) }
}

fn mutex(name: &str) -> Option<(OwnedHandle, bool)> {
    let name = crate::webview::wide(name);
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle.is_null() { return None; }
    let existed = unsafe { GetLastError() } == 183; // ERROR_ALREADY_EXISTS
    Some((unsafe { OwnedHandle::from_raw_handle(handle) }, existed))
}

pub(crate) struct SessionLock(OwnedHandle);
impl SessionLock {
    fn acquire(key: usize, purpose: &str) -> Option<Self> {
        let (handle, _) = mutex(&format!("Local\\Raijin.Session.{key}.{purpose}"))?;
        if matches!(unsafe { WaitForSingleObject(handle.as_raw_handle(), 2000) }, 0 | 0x80) {
            Some(Self(handle))
        } else {
            None
        }
    }
}
impl Drop for SessionLock {
    fn drop(&mut self) { unsafe { ReleaseMutex(self.0.as_raw_handle()); } }
}

fn profile_key(root: &Path) -> usize {
    let path = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    crate::engine_update::profile_key(&path.to_string_lossy())
}

fn lock_policy(key: usize) -> Result<SessionLock, String> {
    SessionLock::acquire(key, "policy").ok_or_else(|| "Another window is saving the session. Try again shortly.".into())
}

pub(crate) fn lock_preferences_change(root: &Path) -> Result<SessionLock, String> {
    lock_policy(profile_key(root))
}

fn claim(key: usize, slot: u8) -> Option<OwnedHandle> {
    let (handle, existed) = mutex(&format!("Local\\Raijin.Session.{key}.{slot}"))?;
    (!existed).then_some(handle)
}

pub struct Session {
    root: Option<PathBuf>,
    normal: bool,
    key: usize,
    slot: u8,
    lease: Option<OwnedHandle>,
    cohort: Option<OwnedHandle>,
    restore_slots: Vec<u8>,
    last: Option<String>,
    restore: Restore,
    preserve_on_close: bool,
    policy: Option<(Option<(std::time::SystemTime, u64)>, bool)>,
}
impl Session {
    #[cfg(test)]
    pub fn open(data: &Path, private: bool) -> Self { Self::open_window(data, private, None, false) }

    pub fn open_window(data: &Path, private: bool, requested: Option<u8>, replacing: bool) -> Self {
        let mut session = Self {
            root: None, normal: !private, key: 0, slot: 0, lease: None, cohort: None, restore_slots: Vec::new(),
            last: None, restore: Restore::Idle, preserve_on_close: false, policy: None,
        };
        if private { return session; }
        let key = profile_key(data);
        let Some(_registry) = SessionLock::acquire(key, "registry") else { return session; };
        let Some((cohort, existing)) = mutex(&format!("Local\\Raijin.Session.{key}.running")) else { return session; };
        let saved = |slot| snapshot_path(data, slot).is_file() || marker_path(data, slot).is_file();
        let selected = match requested {
            Some(slot) if slot < MAX_WINDOWS && (replacing || saved(slot)) => claim(key, slot).map(|lease| (slot, lease)),
            Some(_) => None,
            None if !existing => {
                let slot = (0..MAX_WINDOWS).find(|slot| saved(*slot)).unwrap_or(0);
                claim(key, slot).map(|lease| (slot, lease))
            }
            None => (0..MAX_WINDOWS).filter(|slot| !saved(*slot)).find_map(|slot| claim(key, slot).map(|lease| (slot, lease))),
        };
        let Some((slot, lease)) = selected else { return session; };
        session.root = Some(data.to_path_buf());
        session.key = key;
        session.slot = slot;
        session.lease = Some(lease);
        session.cohort = Some(cohort);
        if !existing && (requested.is_none() || replacing) {
            session.restore_slots.extend((0..MAX_WINDOWS).filter(|other| *other != slot && saved(*other)));
        }
        session
    }

    pub fn restore_enabled(&mut self) -> Result<bool, String> {
        let Some(root) = &self.root else { return Ok(false); };
        let stamp = match fs::metadata(root.join(crate::preferences::FILE)) {
            Ok(meta) => Some((meta.modified().map_err(|e| e.to_string())?, meta.len())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        if let Some((previous, enabled)) = self.policy && previous == stamp { return Ok(enabled); }
        let enabled = crate::preferences::session_restore_enabled(root)?;
        self.policy = Some((stamp, enabled));
        Ok(enabled)
    }

    pub fn saved_file_unchanged(&self) -> bool {
        let Some(root) = &self.root else { return false; };
        let metadata = fs::metadata(snapshot_path(root, self.slot));
        match &self.last {
            Some(body) => metadata.is_ok_and(|meta| meta.len() == (body.len() + FOOTER_BYTES) as u64),
            None => metadata.is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        }
    }

    pub fn primary(&self) -> bool { self.writable() && self.slot == 0 }
    pub fn writable(&self) -> bool { self.lease.is_some() }
    pub fn persistence_unavailable(&self) -> bool { self.normal && !self.writable() }
    pub fn slot(&self) -> Option<u8> { self.root.as_ref().map(|_| self.slot) }
    pub fn take_restore_slots(&mut self) -> Vec<u8> { std::mem::take(&mut self.restore_slots) }
    pub fn preserve_on_close(&mut self) { self.preserve_on_close = true; }

    // Direct shutdown/update keeps every open window. An individually closed window
    // is retired while another is open, so a later launch doesn't resurrect it.
    pub fn close_window(&mut self, individual: bool) {
        let Some(root) = &self.root else { return; };
        let Some(_registry) = SessionLock::acquire(self.key, "registry") else { return; };
        if individual && !self.preserve_on_close && self.settled()
            && (0..MAX_WINDOWS).any(|slot| slot != self.slot && claim(self.key, slot).is_none()) {
            let _ = fs::remove_file(snapshot_path(root, self.slot));
        }
        self.lease.take();
        self.cohort.take();
    }

    pub fn load(&mut self) -> Option<Snapshot> {
        let text = read(&snapshot_path(self.root.as_ref()?, self.slot))?;
        let body = checked_body(&text)?;
        let parsed = parse(body)?;
        self.last = body.starts_with(HEADER).then(|| body.to_owned());
        Some(parsed)
    }
    // Called by the primary normal window before constructing tabs. Archive the
    // original session first so a fresh window can save without destroying it.
    pub fn recover_interrupted(&mut self) -> Result<Option<String>, std::io::Error> {
        let Some(root) = &self.root else { return Ok(None); };
        let marker = marker_path(root, self.slot);
        match fs::symlink_metadata(&marker) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            result => {
                self.restore = Restore::Preserve;
                result?;
            }
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let name = format!("native-session-recovered-{stamp}-{}.v1", std::process::id());
        let saved = snapshot_path(root, self.slot);
        let recovery = root.join(&name);
        let moved = match fs::symlink_metadata(&saved) {
            Ok(_) => {
                let from = crate::webview::wide(&saved.to_string_lossy());
                let to = crate::webview::wide(&recovery.to_string_lossy());
                // WRITE_THROUGH without REPLACE_EXISTING.
                if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e),
        };
        fs::remove_file(marker)?;
        self.restore = Restore::Idle;
        Ok(moved.then_some(name))
    }
    // Archived-session recovery is available only in windows with a normal session.
    pub fn has_archive(&self) -> bool { self.root.as_deref().is_some_and(|r| !archive_names(r).is_empty()) }
    // The newest archive that reads and validates, with its web tabs; unreadable ones are skipped and counted, never removed.
    pub fn newest_archive(&self) -> (Option<Archive>, usize) {
        let Some(root) = &self.root else { return (None, 0) };
        let mut unreadable = 0;
        for name in archive_names(root) {
            match read(&root.join(&name)).as_deref().and_then(checked_body).and_then(parse) {
                Some(s) => {
                    let tabs: Vec<Saved> = s.tabs.into_iter().filter(|t| restorable(&t.url)).collect();
                    if !tabs.is_empty() { return (Some(Archive { name, tabs }), unreadable); }
                }
                None => unreadable += 1,
            }
        }
        (None, unreadable)
    }
    // After every tab of an archive was opened: rename (no replace, written through) so it is no longer offered. Content is untouched.
    pub fn mark_reopened(&self, name: &str) -> std::io::Result<()> {
        let Some(root) = &self.root else { return Ok(()) };
        let Some((stamp, pid)) = archive_stamp(name, ARCHIVE_PREFIX) else { return Err(std::io::ErrorKind::InvalidInput.into()) };
        let to = root.join(format!("{REOPENED_PREFIX}{stamp}-{pid}.v1"));
        let (from, to) = (crate::webview::wide(&root.join(name).to_string_lossy()), crate::webview::wide(&to.to_string_lossy()));
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } == 0 { return Err(std::io::Error::last_os_error()); }
        Ok(())
    }
    pub fn begin_restore(&mut self, tab: u64) -> std::io::Result<()> {
        let Some(root) = &self.root else { return Ok(()); };
        self.restore = Restore::Preserve;
        OpenOptions::new().write(true).create_new(true).open(marker_path(root, self.slot))?.sync_all()?;
        self.restore = Restore::Pending(tab);
        Ok(())
    }
    pub fn restoring(&self, tab: u64) -> bool { self.restore == Restore::Pending(tab) }
    // True when `save` really wrote (no restore in progress or preserved).
    pub fn settled(&self) -> bool { self.restore == Restore::Idle && self.root.is_some() }
    pub fn finish_restore(&mut self) {
        if let Restore::Pending(_) = self.restore && let Some(root) = &self.root
            && fs::remove_file(marker_path(root, self.slot)).is_ok() {
            self.restore = Restore::Idle;
        }
    }
    // Writes only when the session changed. With the choice off, tabs are not kept: only spaces are, and with none
    // the saved session is deleted.
    pub fn save(&mut self, enabled: bool, snapshot: &Snapshot) -> Result<(), String> {
        self.save_snapshot(enabled, false, snapshot)
    }

    // A user-initiated browser restart restores this window once, including when
    // ordinary session restore is off. Other windows still respect the preference.
    pub fn save_for_restart(&mut self, snapshot: &Snapshot) -> Result<(), String> {
        self.save_snapshot(true, true, snapshot)
    }

    fn save_snapshot(&mut self, enabled: bool, restart: bool, snapshot: &Snapshot) -> Result<(), String> {
        if self.restore != Restore::Idle { return Ok(()); }
        let Some(root) = self.root.clone() else { return Ok(()); };
        let _preferences = lock_policy(self.key)?;
        let enabled = enabled && (restart || crate::preferences::session_restore_enabled(&root)?);
        let path = snapshot_path(&root, self.slot);
        if !enabled && snapshot.spaces.is_empty() {
            self.last = None;
            return remove_snapshot(&path);
        }
        let spaces_only;
        let snapshot = if enabled { snapshot } else { spaces_only = Snapshot { spaces: snapshot.spaces.clone(), tabs: Vec::new(), active: 0 }; &spaces_only };
        let text = serialize(snapshot)?;
        if self.last.as_deref() == Some(text.as_str()) && self.saved_file_unchanged() { return Ok(()); }
        write_snapshot(&root, &path, &text)?;
        self.last = Some(text);
        Ok(())
    }

    pub fn clear_saved_tabs(&mut self) -> Result<(), String> {
        let Some(root) = &self.root else { return Ok(()); };
        let _preferences = lock_policy(self.key)?;
        if crate::preferences::session_restore_enabled(root)? { return Ok(()); }
        for slot in 0..MAX_WINDOWS {
            let path = snapshot_path(root, slot);
            let Some(mut snapshot) = read(&path).as_deref().and_then(checked_body).and_then(parse) else { continue; };
            if snapshot.tabs.is_empty() { continue; }
            if snapshot.spaces.is_empty() { remove_snapshot(&path)?; }
            else {
                snapshot.tabs.clear();
                snapshot.active = 0;
                write_snapshot(root, &path, &serialize(&snapshot)?)?;
            }
        }
        self.last = None;
        Ok(())
    }
}

fn remove_snapshot(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err("Saved tabs could not be removed.".into()),
        _ => Ok(()),
    }
}

fn write_snapshot(root: &Path, path: &Path, text: &str) -> Result<(), String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let temp = root.join(format!("native-session-{}-{stamp}.tmp", std::process::id()));
    let mut f = OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|_| "Tabs could not be saved.")?;
    let footer = format!("{CHECKSUM}{}\n", crate::protection::sha256_hex(text.as_bytes()));
    let result = (|| {
        let written = f.write_all(text.as_bytes()).and_then(|_| f.write_all(footer.as_bytes())).and_then(|_| f.sync_all());
        drop(f);
        written.map_err(|_| "Tabs could not be written.")?;
        let w = |p: &Path| p.to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        if unsafe { MoveFileExW(w(&temp).as_ptr(), w(&path).as_ptr(), 1 | 8) } == 0 { return Err("Saved tabs could not be replaced."); }
        Ok(())
    })();
    if result.is_err() { let _ = fs::remove_file(&temp); }
    result.map_err(str::to_owned)
}

#[cfg(test)] mod tests {
    #[test] fn unchanged_detects_every_saved_value() {
        use super::*;
        let tab = |u: &str| Saved { url: u.into(), title: "T".into(), pinned: false, space: 0, zoom: 100, awake: false };
        let prev = Snapshot { spaces: vec![SavedSpace { name: "Work".into(), color: 2, collapsed: false }], tabs: vec![tab("https://a.test/"), tab("https://b.test/")], active: 1 };
        fn live(p: &Snapshot) -> Vec<LiveTab<'_>> { p.tabs.iter().map(|t| LiveTab { url: &t.url, title: &t.title, pinned: t.pinned, space: t.space, zoom: t.zoom, awake: t.awake }).collect() }
        fn spaces(p: &Snapshot) -> Vec<(&str, usize, bool)> { p.spaces.iter().map(|s| (s.name.as_str(), s.color, s.collapsed)).collect() }
        assert!(unchanged(&prev, 1, spaces(&prev).into_iter(), live(&prev).into_iter()));
        let mut changes: Vec<Snapshot> = Vec::new();
        for f in 0..6 { let mut c = prev.clone(); let t = &mut c.tabs[1]; match f { 0 => t.url.push('x'), 1 => t.title.push('x'), 2 => t.pinned = true, 3 => t.space = 1, 4 => t.zoom = 110, _ => t.awake = true } changes.push(c); }
        { let mut c = prev.clone(); c.tabs.pop(); changes.push(c); }
        { let mut c = prev.clone(); c.tabs.push(tab("https://c.test/")); changes.push(c); }
        { let mut c = prev.clone(); c.tabs.swap(0, 1); changes.push(c); }
        { let mut c = prev.clone(); c.spaces[0].name.push('x'); changes.push(c); }
        { let mut c = prev.clone(); c.spaces[0].color = 3; changes.push(c); }
        { let mut c = prev.clone(); c.spaces[0].collapsed = true; changes.push(c); }
        { let mut c = prev.clone(); c.spaces.clear(); changes.push(c); }
        for (n, c) in changes.iter().enumerate() { assert!(!unchanged(&prev, 1, spaces(c).into_iter(), live(c).into_iter()), "change {n} was not detected"); }
        assert!(!unchanged(&prev, 0, spaces(&prev).into_iter(), live(&prev).into_iter()), "a new active tab was not detected");
    }
    // Cost of converting the 37,188-character document-start policy (measured size) to UTF-16, as each registration did before the per-engine cache.
    #[test] #[ignore] fn bench_policy_conversion() {
        let body: String = (0..37_100).map(|i| (b'a' + (i % 26) as u8) as char).collect(); let tail = "/*links*/".repeat(10);
        let n = 2000; let t = std::time::Instant::now();
        for _ in 0..n { let w: Vec<u16> = format!("{}{}", std::hint::black_box(&body), tail).encode_utf16().chain(Some(0)).collect(); std::hint::black_box(w); }
        println!("policy conversion: {:?} per registration (format + UTF-16, 37k chars)", t.elapsed() / n);
    }
    // Cost of the 10 s sweep's session work with 60 tabs: building and serializing the text vs comparing with the last save.
    #[test] #[ignore] fn bench_session_build_vs_compare() {
        use super::*;
        let tabs: Vec<Saved> = (0..60).map(|i| Saved { url: format!("https://example{i}.test/some/longer/path/{i}?query=value&x={i}"), title: format!("A representative page title number {i} - Example site"), pinned: i < 3, space: i % 3, zoom: 100, awake: false }).collect();
        let prev = Snapshot { spaces: vec![SavedSpace { name: "Work".into(), color: 1, collapsed: false }, SavedSpace { name: "Read".into(), color: 2, collapsed: true }], tabs, active: 5 };
        let n = 2000; let t = std::time::Instant::now();
        for _ in 0..n { let copy = Snapshot { spaces: prev.spaces.clone(), tabs: prev.tabs.clone(), active: prev.active }; let text = serialize(&copy).unwrap(); std::hint::black_box(text); }
        let build = t.elapsed() / n;
        let t = std::time::Instant::now();
        let live = std::hint::black_box(prev.clone()); // separate copies, as the live tabs are
        for _ in 0..n { let l = std::hint::black_box(&live); let r = unchanged(std::hint::black_box(&prev), 5, l.spaces.iter().map(|s| (s.name.as_str(), s.color, s.collapsed)), l.tabs.iter().map(|t| LiveTab { url: &t.url, title: &t.title, pinned: t.pinned, space: t.space, zoom: t.zoom, awake: t.awake })); assert!(std::hint::black_box(r)); }
        let cmp = t.elapsed().as_nanos() as f64 / n as f64;
        println!("session 60 tabs: build+serialize {build:?} per sweep, compare {cmp:.0} ns per sweep");
    }
    use super::*;
    fn root() -> PathBuf {
        let r = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-session-unit-{}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), { static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) }));
        fs::create_dir_all(&r).unwrap(); r
    }
    fn tab(url: &str, title: &str, pinned: bool) -> Saved { Saved { url: url.into(), title: title.into(), pinned, space: 0, zoom: 100, awake: false } }
    fn snap(tabs: Vec<Saved>, active: usize) -> Snapshot { Snapshot { spaces: Vec::new(), tabs, active } }
    #[test] fn round_trips_bounded_and_rejects_damage() {
        let tabs = vec![tab("https://pin.test/", "Pin", true), tab("", "New tab", false), tab("https://a.test/x?y=1", "A\tB\n", false)];
        let text = serialize(&snap(tabs.clone(), 2)).unwrap();
        let back = parse(&text).unwrap();
        assert_eq!(back.active, 2); assert_eq!(back.tabs[0], tabs[0]); assert_eq!(back.tabs[2].title, "AB");
        assert_eq!(parse(&serialize(&snap(vec![tab("file:///c:/secret", "x", false)], 0)).unwrap()).unwrap().tabs[0].url, "");
        for bad in [text.replace(HEADER, "RaijinNativeSession=5"), text.replace("active\t2", "active\tx"), text.replace("active\t2", "active\t3"), text.replace("tab\t1\t", "tab\t7\t"), format!("{text}tab\t0\t0\t100\t0\tjavascript:alert(1)\t\n"), format!("{text}junk\n"), format!("{text}tab\t0\t1\t100\t0\thttps://a.test/\t\n"), format!("{text}tab\t0\t0\t301\t0\thttps://a.test/\t\n"), format!("{text}tab\t0\t0\t100\t2\thttps://a.test/\t\n"), format!("{text}space\t9\t0\tX\n"), format!("{text}space\t1\t2\tX\n")] { assert!(parse(&bad).is_none(), "{bad}"); }
        let many = vec![tabs[0].clone(); MAX_TABS + 1];
        assert!(serialize(&snap(many, 0)).is_err());
        // Zoom and keep-awake round trip; format 2 loads at 100% and asleep-allowed.
        let z = parse(&serialize(&snap(vec![Saved { zoom: 150, awake: true, ..tab("https://z.test/", "", false) }], 0)).unwrap()).unwrap().tabs[0].clone(); assert!(z.zoom == 150 && z.awake);
        let v2 = parse("RaijinNativeSession=2\nactive\t0\nspace\t0\t0\tW\ntab\t0\t1\thttps://a.test/\tA\n").unwrap(); assert!(v2.tabs[0].zoom == 100 && !v2.tabs[0].awake && v2.tabs[0].space == 1);
        // Format 1 still loads; pinned tabs are moved first even if a file lists them later.
        assert!(parse("RaijinNativeSession=1\nactive\t0\ntab\t0\thttps://a.test/\t\ntab\t1\thttps://p.test/\t\n").unwrap().tabs[0].pinned);
    }
    #[test] fn an_oversized_address_is_shortened_instead_of_losing_the_session() {
        let long = format!("https://a.test/p?q={}", "x".repeat(9000));
        assert_eq!(address(&long), "https://a.test/p"); assert_eq!(address(&format!("https://a.test/{}", "x".repeat(9000))), "");
        for same in ["https://a.test/p?q=1#z", "", "about:blank"] { assert_eq!(address(same), same); }
        assert!(serialize(&snap(vec![tab(&address(&long), "", false)], 0)).is_ok());
        let saved = snap(vec![tab(&address(&long), "", false)], 0); let live = || std::iter::once(LiveTab { url: &long, title: "", pinned: false, space: 0, zoom: 100, awake: false });
        assert!(unchanged(&saved, 0, std::iter::empty::<(&str, usize, bool)>().collect::<Vec<_>>().into_iter(), live()), "its saved form is not a change");
    }
    #[test] fn archives_are_listed_newest_first_validated_and_only_renamed_when_reopened() {
        let r = root();
        let mut session = Session::open(&r, false); assert!(!session.has_archive());
        let snapshot = snap(vec![tab("https://a.test/", "A", false), tab("", "New tab", false), tab("https://b.test/", "B", false)], 0);
        session.save(true, &snapshot).unwrap();
        let good = fs::read_to_string(r.join(FILE)).unwrap();
        fs::write(r.join("native-session-recovered-100-7.v1"), &good).unwrap();      // older, valid
        fs::write(r.join("native-session-recovered-200-7.v1"), "not a session").unwrap(); // newer, malformed
        fs::write(r.join("native-session-recovered-x-7.v1"), &good).unwrap();        // not an archive name
        fs::write(r.join("native-session-recovered-300-7.v1.bak"), &good).unwrap();  // not an archive name
        assert_eq!(archive_names(&r), ["native-session-recovered-200-7.v1", "native-session-recovered-100-7.v1"]);
        let (found, unreadable) = session.newest_archive();
        let found = found.unwrap(); assert_eq!(unreadable, 1); assert_eq!(found.name, "native-session-recovered-100-7.v1");
        assert_eq!(found.tabs.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(), ["https://a.test/", "https://b.test/"]); // the blank tab is not offered
        // Reopening renames without touching content or any other file; a name that is not an archive is refused.
        assert!(session.mark_reopened("../native-session.v1").is_err() && session.mark_reopened("native-session.v1").is_err());
        session.mark_reopened(&found.name).unwrap();
        assert!(!r.join(&found.name).exists() && fs::read_to_string(r.join("native-session-reopened-100-7.v1")).unwrap() == good);
        assert_eq!(archive_names(&r), ["native-session-recovered-200-7.v1"]); assert_eq!(session.newest_archive().0.is_none(), true);
        assert!(fs::read_to_string(r.join("native-session-recovered-200-7.v1")).unwrap() == "not a session"); // malformed archive kept
        // A private window never offers or touches archives.
        assert!(!Session::open(&r, true).has_archive());
    }
    #[test] fn spaces_round_trip_and_group_their_tabs() {
        let mut s = snap(vec![tab("https://loose.test/", "", false), Saved { space: 2, ..tab("https://b.test/", "", false) }, Saved { space: 1, ..tab("https://a.test/", "", false) }, Saved { space: 1, ..tab("https://p.test/", "", true) }], 0);
        s.spaces = vec![SavedSpace { name: "Work".into(), color: 1, collapsed: true }, SavedSpace { name: "\tPlay\n".into(), color: 5, collapsed: false }];
        let back = parse(&serialize(&s).unwrap()).unwrap();
        assert_eq!(back.spaces[1].name, "Play"); assert!(back.spaces[0].collapsed);
        let order: Vec<(&str, usize)> = back.tabs.iter().map(|t| (t.url.as_str(), t.space)).collect();
        assert_eq!(order, [("https://p.test/", 0), ("https://a.test/", 1), ("https://b.test/", 2), ("https://loose.test/", 0)]); // a pinned tab leaves its space
        assert_eq!(back.active, 3);
        let many = Snapshot { spaces: (0..150).map(|i| SavedSpace { name: format!("S{i}"), color: 0, collapsed: false }).collect(), ..Default::default() };
        assert!(serialize(&many).is_err());
    }
    #[test] fn saves_independent_windows_and_keeps_spaces_when_off() {
        let r = root();
        let mut first = Session::open(&r, false); assert!(first.primary());
        let mut second = Session::open(&r, false); assert!(!second.primary());
        let mut private = Session::open(&r, true); assert!(!private.primary());
        let tabs = snap(vec![tab("https://a.test/", "A", false)], 0);
        first.save(true, &tabs).unwrap(); assert!(r.join(FILE).exists());
        let other = snap(vec![tab("https://b.test/", "B", false)], 0);
        second.save(true, &other).unwrap();
        assert!(!r.join("native-preferences.lock").exists());
        private.save(true, &Snapshot::default()).unwrap();
        assert_eq!(first.load().unwrap().tabs, tabs.tabs);
        assert_eq!(second.load().unwrap(), other);
        assert!(!private.writable());
        assert!(!r.join("native-session-window-2.v1").exists());
        first.save(false, &tabs).unwrap(); assert!(!r.join(FILE).exists());
        let mut spaced = tabs.clone(); spaced.spaces.push(SavedSpace { name: "Work".into(), color: 0, collapsed: false });
        first.save(false, &spaced).unwrap(); let kept = first.load().unwrap();
        assert!(kept.tabs.is_empty()); assert_eq!(kept.spaces, spaced.spaces);
        fs::write(r.join(FILE), "not a session").unwrap(); assert!(first.load().is_none());
    }

    #[test]
    fn restart_restores_each_slot_once_and_individual_close_retires_only_that_slot() {
        let r = root();
        let mut first = Session::open(&r, false);
        let mut second = Session::open(&r, false);
        let one = snap(vec![tab("https://one.test/", "", false)], 0);
        let two = snap(vec![tab("https://two.test/", "", false)], 0);
        first.save(true, &one).unwrap();
        second.save(true, &two).unwrap();
        first.close_window(false);
        second.close_window(false);

        let mut reopened = Session::open(&r, false);
        assert_eq!(reopened.take_restore_slots(), [1]);
        assert_eq!(reopened.load(), Some(one));
        let mut child = Session::open_window(&r, false, Some(1), false);
        assert_eq!(child.load(), Some(two.clone()));
        assert!(!Session::open_window(&r, false, Some(1), false).writable());
        assert!(child.take_restore_slots().is_empty());

        reopened.close_window(true);
        child.close_window(true);
        let mut remaining = Session::open(&r, false);
        assert!(remaining.take_restore_slots().is_empty());
        assert_eq!(remaining.load(), Some(two));
    }

    #[test]
    fn update_relaunch_reclaims_the_initiating_slot_without_duplicating_open_windows() {
        let r = root();
        let mut initiator = Session::open(&r, false);
        let mut peer = Session::open(&r, false);
        let updating = snap(vec![tab("https://updating.test/", "", false)], 0);
        let remaining = snap(vec![tab("https://remaining.test/", "", false)], 0);
        let slot = initiator.slot().unwrap();
        initiator.save_for_restart(&updating).unwrap();
        peer.save(true, &remaining).unwrap();

        // When the update has to wait for another window, the replacement gets the
        // initiating slot and does not launch any peers beside the one already open.
        initiator.close_window(false);
        let mut warm = Session::open_window(&r, false, Some(slot), true);
        assert_eq!(warm.slot(), Some(slot));
        assert_eq!(warm.load(), Some(updating.clone()));
        assert!(warm.take_restore_slots().is_empty());

        // After a successful restart the same initiating slot opens first, then
        // any other saved windows are restored independently.
        warm.close_window(false);
        peer.close_window(false);
        let mut cold = Session::open_window(&r, false, Some(slot), true);
        assert_eq!(cold.load(), Some(updating));
        assert_eq!(cold.take_restore_slots(), [1]);
    }

    #[test]
    fn switching_restore_off_clears_all_windows_and_blocks_stale_writers() {
        let r = root();
        let mut first = Session::open(&r, false);
        let mut second = Session::open(&r, false);
        let mut snapshot = snap(vec![Saved { space: 1, ..tab("https://history.test/", "", false) }], 0);
        snapshot.spaces.push(SavedSpace { name: "Keep the header".into(), color: 1, collapsed: false });
        first.save(true, &snapshot).unwrap();
        second.save(true, &snapshot).unwrap();

        let mut settings = crate::preferences::Store::load(&r, &[]).unwrap();
        let mut value = settings.value.clone();
        value.restore_session = false;
        settings.apply(value).unwrap();
        first.clear_saved_tabs().unwrap();
        second.save(true, &snapshot).unwrap();
        for window in [&mut first, &mut second] {
            let saved = window.load().unwrap();
            assert!(saved.tabs.is_empty());
            assert_eq!(saved.spaces, snapshot.spaces);
        }
        first.save_for_restart(&snapshot).unwrap();
        assert_eq!(first.load().unwrap(), snapshot);
        assert!(second.load().unwrap().tabs.is_empty());
    }

    #[test]
    fn maximum_snapshot_and_legacy_large_snapshot_round_trip() {
        let root = root();
        let mut session = Session::open(&root, false);
        let url = format!("https://a.test/{}", "x".repeat(MAX_URL - "https://a.test/".len()));
        let title = "🌀".repeat(MAX_TITLE);
        let snapshot = Snapshot {
            spaces: vec![SavedSpace { name: "🌀".repeat(crate::kumo::MAX_NAME), color: 5, collapsed: true }; crate::kumo::MAX],
            tabs: vec![tab(&url, &title, false); MAX_TABS],
            active: MAX_TABS - 1,
        };
        let body = serialize(&snapshot).unwrap();
        fs::write(root.join(FILE), body.replacen(HEADER, HEADER_V3, 1)).unwrap();
        assert_eq!(session.load().unwrap(), snapshot);
        session.save(true, &snapshot).unwrap();
        assert!((4 * 1024 * 1024..=MAX_BYTES as u64).contains(&fs::metadata(root.join(FILE)).unwrap().len()));
        assert_eq!(session.load().unwrap(), snapshot);
        assert!(serialize(&snap(vec![tab(&(url + "x"), "", false)], 0)).is_err());
    }

    #[test]
    fn corrupt_or_partial_snapshot_is_rejected_and_failed_replace_preserves_previous_save() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = root();
        let mut session = Session::open(&root, false);
        let first = snap(vec![tab("https://a.test/", "Before", false)], 0);
        let second = snap(vec![tab("https://b.test/", "After", false)], 0);
        let path = root.join(FILE);
        session.save(true, &first).unwrap();
        let good = fs::read_to_string(&path).unwrap();
        let lock = OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        assert!(session.save(true, &second).is_err());
        drop(lock);
        assert_eq!(fs::read_to_string(&path).unwrap(), good);
        assert_eq!(session.load().unwrap(), first);
        session.save(true, &second).unwrap();
        assert_eq!(session.load().unwrap(), second);

        for bad in [good.replace("Before", "Edited"), good[..good.len() - FOOTER_BYTES].to_owned(), format!("{good}junk")] {
            fs::write(&path, bad).unwrap();
            assert!(session.load().is_none());
        }
        fs::write(&path, vec![b'x'; MAX_BYTES + 1]).unwrap();
        assert!(session.load().is_none());
    }
}
