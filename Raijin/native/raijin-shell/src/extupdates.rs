// Automatic updates for extensions installed from the Chrome Web Store or Edge Add-ons (WPF ExtensionService.StoreUpdates,
// Models/ExtensionUpdates; ADR 0019/0020). Only an extension Raijin installed from a store, with that store recorded, is
// checked: the store receives its ID, installed version and the engine version, nothing else. Checks run in the background
// at most every six hours per extension (16 per batch) while a normal window is open and can be paused. A newer package
// must be a CRX3 whose signatures verify under the same publisher identity, match the store's published SHA-256 (and
// size), keep Manifest V3 and its key, and be newer than the installed copy; it is kept as an immutable archive in a
// journal. Updates that request new access wait for review. Files are replaced only before the engine starts and only when
// no other Raijin window uses the profile: the live folder is renamed to a rollback copy, the new one takes its place and
// the engine re-registers it; a registration that is not confirmed is rolled back at the next start and that version is
// not retried automatically. The bundled Twitch extension (TTV AB) has no key, so its identity is its folder: it is
// updated in place the same way, from a newer copy shipped with Raijin (approved with the build) or from a GosuDRM/TTV-AB
// GitHub release (WPF TwitchUpdatePreview: final release of this repository, the exact Chrome asset with its published
// SHA-256, at most 32 MB packed, 5,000 files and 64 MB unpacked, the same publisher homepage, Manifest V3, newer).
use crate::{app, extensions::{self, Record}, json::{self, Value}, net, store};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const JOURNAL: &str = "pending-updates.v1";
const PREFS: &str = "update-preferences.v1";
pub const TIMER: usize = 7;
const PERIOD_SECS: u64 = 6 * 3600;

#[derive(Clone, Debug, PartialEq)]
pub struct Pending { pub id: String, pub folder: String, pub archive: String, pub digest: String, pub version: String, pub review: bool, pub approved: bool, pub backup: String }
impl Pending { pub fn applying(&self) -> bool { !self.backup.is_empty() } pub fn bundled(&self) -> bool { self.folder.starts_with("builtin-ttv-") } }
const TTV_REPO: &str = "GosuDRM/TTV-AB";
const TTV_HOME: &str = "https://github.com/GosuDRM/TTV-AB";
const GITHUB_HOSTS: [&str; 3] = ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];

// --- Versions and capabilities ----------------------------------------------------------------------------------------
// Chrome's 1-4 dot-separated numbers, each 0-65535 (WPF ExtensionUpdates.ParseVersion).
pub fn version(s: &str) -> Option<[u32; 4]> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.is_empty() || parts.len() > 4 { return None; }
    let mut v = [0u32; 4];
    for (i, p) in parts.iter().enumerate() { if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) { return None; } v[i] = p.parse().ok().filter(|n| *n <= 65535)?; }
    Some(v)
}
fn manifest_version(m: &Value) -> Option<[u32; 4]> { m.get("version").and_then(|v| v.str()).and_then(version) }
// What an extension can reach or do (WPF ExtensionUpdates.Capabilities); an update needing anything new is reviewed.
pub fn capabilities(m: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let strs = |v: Option<&Value>| -> Vec<String> { v.and_then(|l| l.arr()).unwrap_or(&[]).iter().map(|x| x.str().map(String::from).unwrap_or_else(|| json::to_string(x))).collect() };
    for name in ["permissions", "host_permissions", "optional_permissions", "optional_host_permissions"] { for s in strs(m.get(name)) { out.push(format!("{name}:{s}")); } }
    for script in m.get("content_scripts").and_then(|l| l.arr()).unwrap_or(&[]) {
        let sorted = |k: &str| { let mut v = strs(script.get(k)); v.sort(); v.dedup(); v };
        let flag = |k: &str| script.get(k).and_then(|x| x.bool()).unwrap_or(false);
        let world = script.get("world").and_then(|x| x.str()).unwrap_or("ISOLATED");
        let run_at = script.get("run_at").and_then(|x| x.str()).unwrap_or("document_idle");
        for m in strs(script.get("matches")) { out.push(format!("script:{m}")); }
        // Match, world, timing and restrictions belong to one script scope, not separate unions.
        for m in sorted("matches") { out.push(format!("script-scope:{}", json::array(&[m, world.into(), run_at.into(), flag("all_frames").to_string(), flag("match_about_blank").to_string(), flag("match_origin_as_fallback").to_string(), sorted("exclude_matches").join("\u{1f}"), sorted("include_globs").join("\u{1f}"), sorted("exclude_globs").join("\u{1f}")]))); }
        for option in ["world", "all_frames", "match_about_blank", "match_origin_as_fallback"] { if let Some(v) = script.get(option) { out.push(format!("script-{option}:{}", json::to_string(v))); } }
    }
    for name in ["externally_connectable", "devtools_page", "chrome_url_overrides", "oauth2", "incognito", "web_accessible_resources", "content_security_policy", "sandbox", "chrome_settings_overrides"] { if let Some(v) = m.get(name) { out.push(format!("{name}:{}", json::to_string(v))); } }
    out.sort(); out.dedup(); out
}
pub fn needs_review(old: &Value, new: &Value) -> bool { let had = capabilities(old); capabilities(new).iter().any(|c| !had.contains(c)) }
// Manifest V3, the same key, and strictly newer (WPF ExtensionUpdates.ValidateIdentity).
pub fn same_identity_newer(old: &Value, new: &Value) -> Result<(), String> {
    if new.get("manifest_version").and_then(|v| v.num()) != Some(3.0) { return Err("Store updates must use Manifest V3.".into()); }
    if old.get("key").and_then(|k| k.str()) != new.get("key").and_then(|k| k.str()) { return Err("The update changed its extension identity.".into()); }
    match (manifest_version(old), manifest_version(new)) { (Some(a), Some(b)) if b > a => Ok(()), (Some(_), Some(_)) => Err("Updates must be newer than the installed extension.".into()), _ => Err("Invalid extension version.".into()) }
}

// --- Journal (immutable archives waiting to apply) --------------------------------------------------------------------
fn root() -> PathBuf { app().data.join("Extensions") }
// The same names extensions::owned accepts, checked without touching the disk (links are refused where a name is used).
fn name_ok(name: &str, prefix: &str, suffix: &str) -> bool { name.len() > prefix.len() + suffix.len() && name.len() <= 80 && name.starts_with(prefix) && name.ends_with(suffix) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') }
pub fn parse_journal(text: &str) -> Result<Vec<Pending>, String> {
    let bad = || "Saved extension update information is invalid.".to_string();
    let mut lines = text.lines();
    if lines.next() != Some("RaijinNativeExtensionUpdates=1") || text.len() > 256 * 1024 { return Err(bad()); }
    let mut out: Vec<Pending> = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        let [id, folder, archive, digest, ver, review, approved, backup] = f[..] else { return Err(bad()) };
        let flag = |s: &str| match s { "1" => Some(true), "0" => Some(false), _ => None };
        let (Some(review), Some(approved)) = (flag(review), flag(approved)) else { return Err(bad()) };
        let store = name_ok(folder, "user-", "") && name_ok(archive, "update-", ".crx"); let ttv = name_ok(folder, "builtin-ttv-", "") && name_ok(archive, "update-", ".zip");
        if !extensions::valid_id(id) || out.iter().any(|p| p.id == id) || !(store || ttv) || digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) || version(ver).is_none() || !(backup.is_empty() || name_ok(backup, "rollback-", "")) { return Err(bad()); }
        out.push(Pending { id: id.into(), folder: folder.into(), archive: archive.into(), digest: digest.to_ascii_lowercase(), version: ver.into(), review, approved, backup: backup.into() });
    }
    if out.len() > 64 { return Err(bad()); }
    Ok(out)
}
pub fn serialize_journal(items: &[Pending]) -> String {
    let mut t = String::from("RaijinNativeExtensionUpdates=1\n");
    for p in items { t.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n", p.id, p.folder, p.archive, p.digest, p.version, p.review as u8, p.approved as u8, p.backup)); }
    t
}
// A missing journal is empty; an unreadable one stops every update step (files are kept for inspection).
pub fn load() -> Result<Vec<Pending>, String> {
    let path = root().join(JOURNAL);
    match std::fs::symlink_metadata(&path) { Err(_) => return Ok(Vec::new()), Ok(m) => { use std::os::windows::fs::MetadataExt; if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() > 256 * 1024 { return Err("Saved extension update information is invalid.".into()); } } }
    parse_journal(&std::fs::read_to_string(&path).map_err(|_| "Saved extension update information could not be read.")?)
}
fn save(items: &[Pending]) -> Result<(), String> {
    let (path, tmp) = (root().join(JOURNAL), root().join("pending-updates.tmp"));
    let text = serialize_journal(items); parse_journal(&text)?;
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|_| "Extension update information could not be saved.".into())
}
fn marker(id: &str) -> PathBuf { root().join(format!("reload-required-{id}")) }
pub fn reload_required(id: &str) -> bool { marker(id).is_file() }

// --- Preferences --------------------------------------------------------------------------------------------------------
pub fn auto() -> bool { std::fs::read_to_string(root().join(PREFS)).map_or(true, |t| t != "enabled=false\n") }
pub fn set_auto(on: bool) -> Result<(), String> {
    std::fs::create_dir_all(root()).map_err(|_| "Extension storage is unavailable.")?;
    let tmp = root().join("update-preferences.tmp");
    std::fs::write(&tmp, format!("enabled={on}\n")).and_then(|_| std::fs::rename(&tmp, root().join(PREFS))).map_err(|_| "The update preference could not be saved.".into())
}

// --- Exclusive profile use ----------------------------------------------------------------------------------------------
// Every normal window holds the lease shared for its lifetime; files are replaced only while this window could take it
// exclusively (no other Raijin window and no engine of ours is running on this profile).
#[link(name = "kernel32")] unsafe extern "system" {
    fn CreateFileW(path: *const u16, access: u32, share: u32, security: *mut std::ffi::c_void, disposition: u32, flags: u32, template: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
}
static mut LEASE: *mut std::ffi::c_void = std::ptr::null_mut();
fn open_lease(share: u32) -> Option<*mut std::ffi::c_void> {
    let path = app().data.join("native-profile.lease");
    let h = unsafe { CreateFileW(crate::webview::wide(&path.to_string_lossy()).as_ptr(), 0x80000000, share, std::ptr::null_mut(), 4, 0x80, std::ptr::null_mut()) };
    (h as isize != -1).then_some(h)
}
// Before the engine starts in a normal window: apply what is ready, then hold the lease shared.
pub unsafe fn before_engine() {
    unsafe {
        if app().preferences.private { return; }
        if let Some(h) = open_lease(0) { crate::app_links::before_engine(); remove_orphans(); let shipped = stage_shipped_ttv(); let message = apply_ready(); CloseHandle(h); if let Some(m) = [shipped, message].into_iter().flatten().reduce(|a, b| format!("{a} {b}")) { extensions::set_status(m); } }
        for _ in 0..50 { if let Some(h) = open_lease(1) { LEASE = h; return; } std::thread::sleep(std::time::Duration::from_millis(100)); }
    }
}
// A copy of an extension that was removed or installed again. The engine may still hold its files, so it is only marked here and deleted at
// the next start (remove_orphans); before, every such copy stayed in the profile for good.
const DISCARDED: &str = "removed-";
pub fn discard_copy(folder: &str) { if folder.starts_with("user-") && extensions::owned(folder).is_some() { let _ = std::fs::write(root().join(format!("{DISCARDED}{folder}")), b""); } }
// Only while no other window uses the profile: downloads the journal does not name (a check interrupted by exit) and
// staging folders left by an interrupted extraction.
fn remove_orphans() {
    let Ok(items) = load() else { return };
    let Ok(entries) = std::fs::read_dir(root()) else { return };
    let records = extensions::load_index();
    for e in entries.flatten() {
        let Some(name) = e.file_name().to_str().map(String::from) else { continue };
        if (name_ok(&name, "update-", ".crx") || name_ok(&name, "update-", ".zip")) && !items.iter().any(|p| p.archive == name) && let Some(p) = extensions::owned(&name) { let _ = std::fs::remove_file(p); }
        if name_ok(&name, "removed-user-", "") && let Some(marker) = extensions::owned(&name) && let Some(copy) = extensions::owned(&name[DISCARDED.len()..]) {
            let used = records.iter().any(|r| name.ends_with(&r.folder)) || items.iter().any(|p| name.ends_with(&p.folder));
            if used || !copy.is_dir() || std::fs::remove_dir_all(&copy).is_ok() { let _ = std::fs::remove_file(marker); }
        }
        if name_ok(&name, "stage-", "") && let Some(p) = extensions::owned(&name) { let _ = std::fs::remove_dir_all(p); }
    }
}
fn version_of(folder: &Path) -> Option<[u32; 4]> { extensions::read_manifest(folder).ok().and_then(|m| manifest_version(&m)) }
// Puts the previous copy back (WPF RestoreBackup). A crash before the first move leaves the old folder in place.
fn restore(p: &Pending) -> Result<(), String> {
    let (folder, backup) = (extensions::owned(&p.folder).ok_or("Invalid update destination.")?, extensions::owned(&p.backup).ok_or("Invalid rollback path.")?);
    let next = version(&p.version).ok_or("Invalid update version.")?;
    if !backup.is_dir() { if folder.is_dir() && version_of(&folder).is_some_and(|v| v < next) { return Ok(()); } return Err("Rollback files are missing; existing files and the journal were kept.".into()); }
    if !version_of(&backup).is_some_and(|v| v < next) { return Err("The rollback copy is not the previous version.".into()); }
    let _ = std::fs::write(marker(&p.id), b"");
    if folder.is_dir() { std::fs::remove_dir_all(&folder).map_err(|_| "The failed update could not be removed.")?; }
    std::fs::rename(&backup, &folder).map_err(|_| "The previous version could not be restored.".into())
}
// Re-verifies one archive and extracts it (Store packages with their signed key pinned). Returns the staged folder and its manifest.
fn verified_stage(p: &Pending) -> Result<(PathBuf, Value), String> {
    let archive = extensions::owned(&p.archive).ok_or("Invalid update archive.")?;
    let bytes = std::fs::read(&archive).map_err(|_| "The downloaded update is missing.")?;
    let mut h = net::Sha256::new()?; h.update(&bytes)?; if h.hex()? != p.digest { return Err("Extension update checksum mismatch.".into()); }
    if p.bundled() { ttv_stage(&bytes, &root()) } else { store::prepare(&bytes, &p.id, &root()) }
}
// A Twitch package within WPF's bounds, extracted to a fresh stage; its manifest must name the publisher's repository.
fn ttv_stage(bytes: &[u8], storage: &Path) -> Result<(PathBuf, Value), String> {
    let (count, total) = crate::zip::totals(bytes)?;
    if bytes.len() > 32 << 20 || count > 5000 || total > 64 << 20 { return Err("The Twitch extension package exceeds its size bounds.".into()); }
    let stage = extensions::fresh_folder_in(storage, "stage")?;
    let result = (|| { crate::zip::extract(bytes, &stage)?; let folder = crate::zip::manifest_folder(&stage)?; let m = extensions::read_manifest(&folder)?; extensions::validate(&m)?;
        if m.get("homepage_url").and_then(|h| h.str()) != Some(TTV_HOME) { return Err("Twitch publisher manifest mismatch.".to_string()); } Ok((folder, m)) })();
    if result.is_err() { let _ = std::fs::remove_dir_all(&stage); }
    result
}
// A newer Twitch extension shipped with this build replaces the installed one (WPF StageBundledTtvUpdate): approved with
// the build, never displacing a newer publisher update, and not retried after a failed activation.
fn stage_shipped_ttv() -> Option<String> {
    let records = extensions::load_index();
    let r = records.iter().find(|r| r.folder.starts_with("builtin-ttv-"))?;
    let mut items = load().ok()?;
    let previous = items.iter().find(|p| p.id == r.id).cloned();
    let shipped = version(extensions::TTV_VERSION)?;
    let failed = root().join(format!("bundled-ttv-{}-failed", extensions::TTV_VERSION));
    // Recovery first: a shipped copy that never activated is not offered again.
    if let Some(p) = &previous && p.applying() { if version(&p.version) == Some(shipped) && p.digest == extensions::TTV_HASH { let _ = std::fs::write(&failed, b""); } return None; }
    let live = extensions::owned(&r.folder)?;
    let old = extensions::read_manifest(&live).ok()?;
    if manifest_version(&old).is_none_or(|v| v >= shipped) { return None; }
    if failed.is_file() { return Some("The bundled Twitch update previously failed activation. The prior version is kept.".into()); }
    if previous.as_ref().is_some_and(|p| version(&p.version) > Some(shipped)) { return None; }
    let result = (|| -> Result<(), String> {
        let bytes = extensions::bundled_archive()?;
        let (folder, next) = ttv_stage(&bytes, &root())?; let stage = stage_root(&folder);
        let checked = same_identity_newer(&old, &next).and_then(|_| if next.get("version").and_then(|v| v.str()) == Some(extensions::TTV_VERSION) { Ok(()) } else { Err("Bundled Twitch version mismatch.".into()) });
        let review = needs_review(&old, &next);
        if let Some(s) = stage { let _ = std::fs::remove_dir_all(s); }
        checked?;
        let archive = format!("update-ttv{:016x}.zip", crate::bookmarks::now() ^ (std::process::id() as u64) << 20);
        std::fs::write(root().join(&archive), &bytes).map_err(|_| "The bundled Twitch update could not be prepared.")?;
        if let Some(p) = &previous { let _ = std::fs::remove_file(root().join(&p.archive)); }
        items.retain(|p| p.id != r.id);
        items.push(Pending { id: r.id.clone(), folder: r.folder.clone(), archive, digest: extensions::TTV_HASH.into(), version: extensions::TTV_VERSION.into(), review, approved: true, backup: String::new() });
        save(&items)
    })();
    result.err().map(|e| format!("The bundled Twitch update was not prepared: {e}"))
}
fn stage_root(folder: &Path) -> Option<PathBuf> { folder.ancestors().find(|a| a.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("stage-"))).map(Path::to_path_buf) }
fn apply_ready() -> Option<String> {
    let mut items = match load() { Ok(i) => i, Err(e) => return Some(e) };
    if items.is_empty() { return None; }
    let mut records = extensions::load_index(); let mut messages = Vec::new(); let mut changed = false;
    for p in items.clone() {
        let Some(r) = records.iter_mut().find(|r| r.id == p.id && r.folder == p.folder && (!r.source.is_empty() || p.bundled())) else { messages.push("An update no longer matches its installed extension; its files were kept.".to_string()); continue };
        if p.applying() {
            // The previous start replaced the files but the engine never confirmed the new version.
            match restore(&p) { Ok(()) => { r.failed = p.version.clone(); changed = true; items.retain(|i| i.id != p.id); let _ = save(&items); let _ = std::fs::remove_file(root().join(&p.archive)); messages.push(format!("The update of {} was rolled back after an incomplete activation.", r.name)); } Err(e) => messages.push(e) }
            continue;
        }
        if !r.enabled || p.review && !p.approved { continue; }
        let mut staged: Option<PathBuf> = None;
        let result = (|| -> Result<(), String> {
            let live = extensions::owned(&p.folder).ok_or("Invalid update destination.")?;
            let (folder, next) = verified_stage(&p)?; staged = stage_root(&folder);
            let old = extensions::read_manifest(&live)?;
            same_identity_newer(&old, &next)?;
            if next.get("version").and_then(|v| v.str()) != Some(p.version.as_str()) { return Err("Update version changed.".into()); }
            if needs_review(&old, &next) && !p.approved { if let Some(i) = items.iter_mut().find(|i| i.id == p.id) { i.review = true; } save(&items)?; return Ok(()); }
            let backup = format!("rollback-{}{:08x}", &p.id[..8], crate::bookmarks::now() as u32 ^ std::process::id());
            if let Some(i) = items.iter_mut().find(|i| i.id == p.id) { i.backup = backup.clone(); } save(&items)?;
            let _ = std::fs::write(marker(&p.id), b"");
            std::fs::rename(&live, root().join(&backup)).map_err(|_| "The installed version could not be set aside.")?;
            if std::fs::rename(&folder, &live).is_err() { let _ = std::fs::rename(root().join(&backup), &live); return Err("The update could not be put in place.".into()); }
            Ok(())
        })();
        if let Some(s) = staged { let _ = std::fs::remove_dir_all(s); }
        if let Err(e) = result {
            if let Some(i) = items.iter().find(|i| i.id == p.id && i.applying()).cloned() { let _ = restore(&i); }
            items.retain(|i| i.id != p.id); let _ = save(&items); let _ = std::fs::remove_file(root().join(&p.archive));
            messages.push(format!("The update of {} was not applied: {e}", r.name));
        }
    }
    if changed { let _ = extensions::save_records(&records); }
    (!messages.is_empty()).then(|| messages.join(" "))
}
// The engine re-registered an updated extension under its identity: commit, then clean up (WPF ConfirmActivated).
pub fn confirm(id: &str) {
    let Ok(mut items) = load() else { return };
    let done = items.iter().find(|p| p.id == id && p.applying()).cloned();
    if done.is_some() { items.retain(|i| i.id != id); if save(&items).is_err() { return; } }
    let _ = std::fs::remove_file(marker(id));
    if let Some(p) = done {
        if let Some(b) = extensions::owned(&p.backup) { let _ = std::fs::remove_dir_all(b); }
        let _ = std::fs::remove_file(root().join(&p.archive));
        let mut records = extensions::load_index(); if let Some(r) = records.iter_mut().find(|r| r.id == id) { if r.failed.is_empty() || version(&p.version) > version(&r.failed) { r.failed.clear(); } } let _ = extensions::save_records(&records);
        extensions::set_status(format!("Updated to version {}.", p.version));
    }
}


// --- Checks (worker thread, then the UI thread) -------------------------------------------------------------------------
struct Job { id: String, provider: String, folder: PathBuf, current: String, failed: String } // provider "ttv": the bundled Twitch extension
struct Outcome { staged: Vec<Pending>, checked: Vec<String>, messages: Vec<String> }
static RESULT: Mutex<Option<Outcome>> = Mutex::new(None);
static mut CHECKING: bool = false;
pub fn checking() -> bool { unsafe { CHECKING } }
fn due(checked: u64, now: u64, force: bool) -> bool { force || checked == 0 || checked > now || now - checked >= PERIOD_SECS }
// Starts a batch (`force`: Check now, ignoring the six-hour spacing and the pause). Normal windows only.
pub unsafe fn check(force: bool) {
    unsafe {
        if app().preferences.private || CHECKING || !force && !auto() { return; }
        let pending = match load() { Ok(p) => p, Err(e) => { extensions::set_status(e); return; } };
        let now = crate::bookmarks::now();
        let mut records = extensions::load_index(); records.sort_by_key(|r| r.checked);
        let mut jobs = Vec::new();
        for r in records.iter().filter(|r| (!r.source.is_empty() && r.folder.starts_with("user-") || r.folder.starts_with("builtin-ttv-")) && r.enabled && due(r.checked, now, force) && !pending.iter().any(|p| p.id == r.id)).take(16) {
            let Some(folder) = extensions::owned(&r.folder) else { continue };
            let Ok(m) = extensions::read_manifest(&folder) else { continue };
            let ttv = r.folder.starts_with("builtin-ttv-");
            if !ttv && extensions::id_from_key(&m).ok().flatten().as_deref() != Some(r.id.as_str()) || m.get("manifest_version").and_then(|v| v.num()) != Some(3.0) { continue; }
            let Some(current) = m.get("version").and_then(|v| v.str()).filter(|v| version(v).is_some()) else { continue };
            jobs.push(Job { id: r.id.clone(), provider: if ttv { "ttv".into() } else { r.source.clone() }, folder, current: current.into(), failed: r.failed.clone() });
        }
        let engine = store::engine_version();
        if jobs.is_empty() || engine.is_empty() { if force { extensions::set_status("Extension checks complete. No newer eligible updates found."); } return; }
        CHECKING = true; extensions::set_status("Checking for extension updates\u{2026}");
        let (storage, main) = (root(), app().main as usize);
        std::thread::spawn(move || {
            let mut out = Outcome { staged: Vec::new(), checked: Vec::new(), messages: Vec::new() };
            for j in jobs {
                if store::stopped() { break; }
                out.checked.push(j.id.clone());
                let mut stage: Option<PathBuf> = None;
                let result = if j.provider == "ttv" { ttv_check(&j, &storage, &mut stage) } else { (|| -> Result<Option<Pending>, String> {
                    let Some((codebase, digest, size, next)) = store::check_update(&j.id, &j.provider, &engine, &j.current)? else { return Ok(None) };
                    if !j.failed.is_empty() && version(&next) == version(&j.failed) { return Ok(None); } // Rolled back once: newer versions only
                    let bytes = store::download_update(&codebase, &j.provider, &digest, size)?;
                    let (folder, m) = store::prepare(&bytes, &j.id, &storage)?; stage = stage_root(&folder);
                    let old = extensions::read_manifest(&j.folder)?;
                    same_identity_newer(&old, &m)?;
                    if version(m.get("version").and_then(|v| v.str()).unwrap_or("")) != version(&next) { return Err("Store metadata and signed version differ.".into()); }
                    let mut h = net::Sha256::new()?; h.update(&bytes)?; let digest = h.hex()?;
                    let archive = format!("update-{}{:016x}.crx", &j.id[..8], crate::bookmarks::now() ^ (std::process::id() as u64) << 20);
                    std::fs::write(storage.join(&archive), &bytes).map_err(|_| "The update could not be saved.")?;
                    Ok(Some(Pending { id: j.id.clone(), folder: j.folder.file_name().and_then(|n| n.to_str()).unwrap_or("").into(), archive, digest, version: m.get("version").and_then(|v| v.str()).unwrap_or("").into(), review: needs_review(&old, &m), approved: false, backup: String::new() }))
                })() };
                if let Some(s) = stage { let _ = std::fs::remove_dir_all(s); }
                match result { Ok(Some(p)) => out.staged.push(p), Ok(None) => {}, Err(e) => out.messages.push(e) }
            }
            if store::stopped() { for p in &out.staged { let _ = std::fs::remove_file(storage.join(&p.archive)); } return; }
            if let Ok(mut g) = RESULT.lock() { *g = Some(out); }
            crate::PostMessageW(main as crate::Hwnd, 0x8010, 0, 0);
        });
    }
}
// GitHub's API and download bases (a loopback stand-in only for owned tests).
// Owned test runs never reach the real service: without a stand-in the check is skipped.
fn github() -> Option<(String, String)> {
    if net::loopback_tests() { return std::env::var("RAIJIN_TEST_GITHUB_BASE").ok().filter(|b| b.starts_with("http://127.0.0.1:")).map(|b| (format!("{b}/api"), b)); }
    Some(("https://api.github.com".into(), "https://github.com".into()))
}
// The latest final release of the publisher's repository, as WPF TwitchUpdatePreview.Inspect: (version, asset URL, size, SHA-256).
pub fn inspect_release(meta: &Value, installed: &str, api: &str, download: &str) -> Result<Option<(String, String, u64, String)>, String> {
    let bad = |m: &str| Err(m.to_string());
    if meta.get("draft").and_then(|v| v.bool()) != Some(false) || meta.get("prerelease").and_then(|v| v.bool()) != Some(false) { return bad("Preview releases are not used."); }
    let id = meta.get("id").and_then(|v| v.num()).filter(|n| *n >= 1.0 && n.fract() == 0.0).ok_or("Unexpected release metadata.")? as u64;
    let tag = meta.get("tag_name").and_then(|v| v.str()).unwrap_or("");
    if meta.get("url").and_then(|v| v.str()) != Some(format!("{api}/repos/{TTV_REPO}/releases/{id}").as_str()) || !tag.starts_with('v') { return bad("Wrong repository or release identity."); }
    let next = &tag[1..];
    let (Some(n), Some(i)) = (version(next), version(installed)) else { return bad("Invalid release version.") };
    if n <= i { return Ok(None); }
    let name = format!("ttv-ab-{next}-chrome.zip");
    let assets: Vec<&Value> = meta.get("assets").and_then(|a| a.arr()).unwrap_or(&[]).iter().filter(|a| a.get("name").and_then(|n| n.str()) == Some(name.as_str())).collect();
    let [a] = assets[..] else { return bad("The release has no unique Chrome package.") };
    let url = format!("{download}/{TTV_REPO}/releases/download/{tag}/{name}");
    let size = a.get("size").and_then(|s| s.num()).filter(|s| *s >= 1.0 && *s <= (32 << 20) as f64 && s.fract() == 0.0).ok_or("Unexpected package size.")? as u64;
    let digest = a.get("digest").and_then(|d| d.str()).and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("The release has no SHA-256 digest.")?;
    if a.get("browser_download_url").and_then(|u| u.str()) != Some(url.as_str()) { return bad("Unexpected publisher download address."); }
    Ok(Some((next.into(), url, size, digest.to_ascii_lowercase())))
}
fn ttv_check(j: &Job, storage: &Path, stage: &mut Option<PathBuf>) -> Result<Option<Pending>, String> {
    let Some((api, download)) = github() else { return Ok(None) };
    let mut body = Vec::new();
    net::get(&format!("{api}/repos/{TTV_REPO}/releases/latest"), &["api.github.com"], 1 << 20, None, &mut |c| { body.extend_from_slice(c); Ok(()) })?;
    let meta = json::parse_limited(std::str::from_utf8(&body).map_err(|_| "Unexpected release metadata.")?, 1 << 20, 100_000).ok_or("Unexpected release metadata.")?;
    let Some((next, mut url, size, digest)) = inspect_release(&meta, &j.current, &api, &download)? else { return Ok(None) };
    if !j.failed.is_empty() && version(&next) == version(&j.failed) { return Ok(None); }
    let mut bytes = Vec::new();
    for hop in 0..=5 {
        bytes.clear();
        match net::fetch(&url, &GITHUB_HOSTS, size, Some(size), &mut |c| { bytes.extend_from_slice(c); Ok(()) })? {
            net::Fetched::Body(_) => break,
            net::Fetched::Redirect(to) => { if hop == 5 || !(to.starts_with("https://") || to.starts_with("http://127.0.0.1:")) { return Err("Unexpected publisher download redirect.".into()); } url = to; }
        }
    }
    let mut h = net::Sha256::new()?; h.update(&bytes)?; if h.hex()? != digest { return Err("The Twitch package does not match its published fingerprint.".into()); }
    let (folder, m) = ttv_stage(&bytes, storage)?; *stage = stage_root(&folder);
    let old = extensions::read_manifest(&j.folder)?;
    same_identity_newer(&old, &m)?;
    if m.get("version").and_then(|v| v.str()) != Some(next.as_str()) { return Err("Release and manifest versions differ.".into()); }
    let archive = format!("update-ttv{:016x}.zip", crate::bookmarks::now() ^ (std::process::id() as u64) << 20);
    std::fs::write(storage.join(&archive), &bytes).map_err(|_| "The update could not be saved.")?;
    Ok(Some(Pending { id: j.id.clone(), folder: j.folder.file_name().and_then(|n| n.to_str()).unwrap_or("").into(), archive, digest, version: next, review: needs_review(&old, &m), approved: false, backup: String::new() }))
}
// A batch finished: record what is ready (only for the same installed copy) and when each extension was checked.
pub unsafe fn checked() {
    unsafe {
        CHECKING = false;
        let Some(out) = RESULT.lock().ok().and_then(|mut g| g.take()) else { return };
        let mut records = extensions::load_index(); let now = crate::bookmarks::now();
        for id in &out.checked { if let Some(r) = records.iter_mut().find(|r| &r.id == id) { r.checked = now; } }
        let _ = extensions::save_records(&records);
        let mut items = load().unwrap_or_default(); let mut added = 0;
        for p in out.staged {
            if records.iter().any(|r| r.id == p.id && r.folder == p.folder) && !items.iter().any(|i| i.id == p.id) && items.len() < 64 { items.push(p); added += 1; }
            else { let _ = std::fs::remove_file(root().join(&p.archive)); }
        }
        if added > 0 && let Err(e) = save(&items) { extensions::set_status(e); return; }
        let names = |ids: Vec<&str>| ids.iter().filter_map(|id| records.iter().find(|r| r.id == *id).map(|r| r.name.clone())).collect::<Vec<_>>().join(", ");
        extensions::set_status(if !out.messages.is_empty() { format!("Some checks failed; installed extensions are unchanged. {}", out.messages.join(" \u{b7} ")) }
            else if items.iter().any(|p| p.review && !p.approved) { format!("An update requests additional access ({}). Select it and choose Review update.", names(items.iter().filter(|p| p.review && !p.approved).map(|p| p.id.as_str()).collect())) }
            else if !items.is_empty() { "Updates downloaded. Close all Raijin windows and reopen to apply them.".into() }
            else { "Extension checks complete. No newer eligible updates found.".into() });
    }
}
// The review for an update that asks for more (only its new access is listed); approving lets the next start apply it.
pub unsafe fn review(id: &str) {
    unsafe {
        let Ok(mut items) = load() else { return };
        let Some(p) = items.iter().find(|p| p.id == id && p.review && !p.approved).cloned() else { extensions::set_status("No update for this extension is waiting for review."); return };
        let result = verified_stage(&p);
        let text = match &result {
            Ok((_, next)) => {
                let old = extensions::owned(&p.folder).and_then(|f| extensions::read_manifest(&f).ok());
                let had = old.as_ref().map(capabilities).unwrap_or_default();
                let new: Vec<String> = capabilities(next).into_iter().filter(|c| !had.contains(c)).take(40).map(|c| format!("\u{2022} {}", c.chars().take(200).collect::<String>())).collect();
                format!("Update to version {} requests additional access:\n{}\n\nVerified publisher package from {}. The installed version keeps working until you approve; approved updates apply the next time Raijin starts.", p.version, new.join("\n"), store::provider_name(&extensions::load_index().into_iter().find(|r| r.id == id).map(|r| r.source).unwrap_or_default()))
            }
            Err(e) => format!("The downloaded update could not be verified: {e}"),
        };
        if let Ok((f, _)) = &result && let Some(s) = stage_root(f) { let _ = std::fs::remove_dir_all(s); }
        if result.is_ok() && (REVIEWED || extensions::confirm_install("Review extension update", &format!("Approve the update for \u{201C}{}\u{201D}?", extensions::load_index().into_iter().find(|r| r.id == id).map(|r| r.name).unwrap_or_else(|| "this extension".into())), &text, "&Approve", "\u{EA86}")) {
            if let Some(i) = items.iter_mut().find(|i| i.id == id) { i.approved = true; }
            match save(&items) { Ok(()) => extensions::set_status("Update approved. Close all Raijin windows and reopen to apply it."), Err(e) => extensions::set_status(e) }
        } else if result.is_err() { extensions::set_status(text); } else { extensions::set_status("The update was not approved; the installed version is unchanged."); }
    }
}
pub static mut REVIEWED: bool = false; // Fixture channel: approve without the dialog
// Forgets a downloaded update that is not being applied; automatic checks can download it again.
pub fn discard(id: &str) {
    let Ok(mut items) = load() else { return };
    let Some(p) = items.iter().find(|p| p.id == id).cloned() else { extensions::set_status("No downloaded update for this extension."); return };
    if p.applying() { extensions::set_status("Reopen Raijin to finish this update first."); return; }
    items.retain(|i| i.id != id); if let Err(e) = save(&items) { extensions::set_status(e); return; }
    let _ = std::fs::remove_file(root().join(&p.archive));
    let mut records = extensions::load_index(); if let Some(r) = records.iter_mut().find(|r| r.id == id) { r.checked = 0; } let _ = extensions::save_records(&records);
    extensions::set_status("Downloaded update discarded. Automatic checks can download it again.");
}
// What the Extensions page shows for one extension (WPF ImportedUpdateStatus).
pub fn describe(r: &Record) -> String {
    let ttv = r.folder.starts_with("builtin-ttv-");
    if !ttv && (r.source.is_empty() || r.folder.starts_with("builtin-")) { return "No automatic update source.".into(); }
    if let Some(p) = load().ok().and_then(|i| i.into_iter().find(|p| p.id == r.id)) { return if p.review && !p.approved { format!("Update {} needs review", p.version) } else { format!("Update {} applies after reopening", p.version) }; }
    if !r.failed.is_empty() { return format!("Update {} was rolled back; it will not retry automatically", r.failed); }
    if !r.enabled { return "Automatic updates wait until this extension is turned on".into(); }
    if !auto() { "Automatic updates paused".into() } else if ttv { format!("Automatic publisher updates ({TTV_REPO})") } else { format!("Automatic {} updates", store::provider_name(&r.source)) }
}
// Startup (once per normal window) and every six hours afterwards.
pub unsafe fn schedule() { unsafe { if !app().preferences.private { crate::SetTimer(app().main, TIMER, if app().test_open_file { 3_600_000 } else { 120_000 }, std::ptr::null_mut()); } } }
pub unsafe fn tick() { unsafe { crate::SetTimer(app().main, TIMER, PERIOD_SECS as u32 * 1000, std::ptr::null_mut()); check(false); } }
pub fn snapshot() -> String {
    let mut s = format!("auto={};checking={}\n", auto(), checking());
    match load() { Ok(items) => for p in items { s.push_str(&format!("pending={};version={};review={};approved={};applying={};reload={}\n", p.id, p.version, p.review, p.approved, p.applying(), reload_required(&p.id))); }, Err(e) => s.push_str(&format!("journal-error={e}\n")) }
    for r in extensions::load_index() { s.push_str(&format!("record={};failed={};checked={};update={}\n", r.id, r.failed, r.checked, describe(&r))); }
    s
}

#[cfg(test)] mod tests {
    use super::*;
    fn m(text: &str) -> Value { json::parse(text).unwrap() }
    #[test] fn versions_are_chrome_numbers_and_compare_numerically() {
        assert_eq!(version("1.2"), Some([1, 2, 0, 0])); assert!(version("1.10") > version("1.9")); assert!(version("2") > version("1.65535.65535.65535"));
        for bad in ["", "1.", ".1", "1.2.3.4.5", "1.-2", "65536", "1.a", "01234567"] { assert!(version(bad).is_none(), "{bad}"); }
    }
    #[test] fn identity_newer_and_review_follow_the_wpf_rules() {
        let old = m(r#"{"manifest_version":3,"name":"X","version":"1.0","key":"K","permissions":["storage"],"content_scripts":[{"matches":["https://a.test/*"],"js":["c.js"]}]}"#);
        let same = m(r#"{"manifest_version":3,"name":"X","version":"1.1","key":"K","permissions":["storage"],"content_scripts":[{"matches":["https://a.test/*"],"js":["d.js"]}]}"#);
        assert!(same_identity_newer(&old, &same).is_ok() && !needs_review(&old, &same));
        assert!(needs_review(&old, &m(r#"{"manifest_version":3,"name":"X","version":"1.1","key":"K","permissions":["storage","tabs"]}"#)));
        assert!(needs_review(&old, &m(r#"{"manifest_version":3,"name":"X","version":"1.1","key":"K","permissions":["storage"],"content_scripts":[{"matches":["https://a.test/*"],"js":["c.js"],"world":"MAIN"}]}"#)));
        assert!(needs_review(&old, &m(r#"{"manifest_version":3,"name":"X","version":"1.1","key":"K","permissions":["storage"],"externally_connectable":{"matches":["https://b.test/*"]}}"#)));
        assert!(!needs_review(&old, &m(r#"{"manifest_version":3,"name":"X","version":"1.1","key":"K"}"#))); // Fewer is fine
        assert!(same_identity_newer(&old, &m(r#"{"manifest_version":3,"version":"1.1","key":"L"}"#)).is_err());
        assert!(same_identity_newer(&old, &m(r#"{"manifest_version":3,"version":"1.0","key":"K"}"#)).is_err());
        assert!(same_identity_newer(&old, &m(r#"{"manifest_version":2,"version":"1.1","key":"K"}"#)).is_err());
    }
    #[test] fn journal_round_trips_and_rejects_unsafe_or_inconsistent_entries() {
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let p = Pending { id: id.into(), folder: "user-1".into(), archive: "update-1.crx".into(), digest: "ab".repeat(32), version: "1.2.3".into(), review: true, approved: false, backup: String::new() };
        let text = serialize_journal(&[p.clone()]); assert_eq!(parse_journal(&text).unwrap(), vec![p.clone()]);
        let mut applying = p.clone(); applying.backup = "rollback-1".into(); assert!(parse_journal(&serialize_journal(&[applying])).unwrap()[0].applying());
        for bad in [text.replace("user-1", "builtin-ttv-1"), text.replace("user-1", "..\\x"), text.replace("update-1.crx", "update-1.zip"), text.replace(&"ab".repeat(32), "zz"), text.replace("1.2.3", "1..3"), text.replace("\t1\t0\t", "\tyes\t0\t"), format!("{text}{}", text.lines().nth(1).unwrap()), text.replace("=1", "=2"), text.replacen("\t\n", "\trollback-x\textra\n", 1)] { assert!(parse_journal(&bad).is_err(), "{bad}"); }
        let mut bad = p.clone(); bad.backup = "user-2".into(); assert!(parse_journal(&serialize_journal(&[bad])).is_err());
        let mut ttv = p.clone(); ttv.folder = "builtin-ttv-26.0.0".into(); ttv.archive = "update-ttv1.zip".into(); assert!(parse_journal(&serialize_journal(&[ttv.clone()])).unwrap()[0].bundled());
        ttv.archive = "update-ttv1.crx".into(); assert!(parse_journal(&serialize_journal(&[ttv])).is_err()); // Store archives are CRX, Twitch archives ZIP
        let mut zip = p; zip.archive = "update-1.zip".into(); assert!(parse_journal(&serialize_journal(&[zip])).is_err());
    }
    #[test] fn checks_are_spaced_six_hours_in_seconds() {
        let now = 1_800_000_000; assert!(due(0, now, false) && !due(now - 3600, now, false) && due(now - PERIOD_SECS, now, false) && due(now + 60, now, false) && due(now, now, true));
    }
    #[test] fn twitch_releases_follow_the_wpf_preview_rules() {
        let (api, dl) = ("https://api.github.com", "https://github.com");
        let ok = format!(r#"{{"id":7,"url":"https://api.github.com/repos/GosuDRM/TTV-AB/releases/7","tag_name":"v26.1.0","draft":false,"prerelease":false,"assets":[{{"name":"ttv-ab-26.1.0-chrome.zip","size":1000,"digest":"sha256:{}","browser_download_url":"https://github.com/GosuDRM/TTV-AB/releases/download/v26.1.0/ttv-ab-26.1.0-chrome.zip"}},{{"name":"ttv-ab-26.1.0-firefox.zip","size":5}}]}}"#, "AB".repeat(32));
        let r = inspect_release(&m(&ok), "26.0.0", api, dl).unwrap().unwrap(); assert!(r.0 == "26.1.0" && r.2 == 1000 && r.3 == "ab".repeat(32) && r.1.ends_with("/v26.1.0/ttv-ab-26.1.0-chrome.zip"));
        assert_eq!(inspect_release(&m(&ok), "26.1.0", api, dl).unwrap(), None);
        for bad in [ok.replace("\"prerelease\":false", "\"prerelease\":true"), ok.replace("releases/7\"", "releases/8\""), ok.replace("GosuDRM/TTV-AB/releases/7", "evil/TTV-AB/releases/7"), ok.replace("\"v26.1.0\"", "\"26.1.0\""), ok.replace("\"size\":1000", "\"size\":33554433"), ok.replace("sha256:", "sha1:"), ok.replace("https://github.com/GosuDRM", "https://evil.test/GosuDRM"), ok.replace("firefox", "chrome")] { assert!(inspect_release(&m(&bad), "26.0.0", api, dl).is_err(), "{bad}"); }
    }
}
