// Browser extensions in the normal profile (WPF Services/ExtensionService, Models/ExtensionPackage): unpacked Chrome
// extensions are validated (Manifest V2/V3 with a name and version), reviewed (requested permissions and site access
// shown before install), copied into Raijin's own storage (<data>\Extensions; no links, at most 512 MB / 20,000 files,
// Store metadata skipped) and registered with the engine. Raijin keeps an index of what it installed, re-registers it
// if the engine lost it, enables, disables and removes. Private windows have no extensions. Pages an extension declares
// (popup, options) open as tabs. Nothing here downloads; Store installs and updates are separate (ADR 0019/0020).
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app, call, handler, json::{self, Value}, net::Sha256, webview::{self, wide, Event, Guid, Obj}};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

const IID_PROFILE7: Guid = Guid(0x7b4c7906, 0xa1aa, 0x4cb4, [0xb7, 0x23, 0xdb, 0x09, 0xf8, 0x13, 0xd5, 0x41]);
const IID_CORE13: Guid = Guid(0xf75f09a8, 0x667e, 0x4983, [0x88, 0xd6, 0xc8, 0x77, 0x3f, 0x31, 0x5e, 0x84]);
const INDEX: &str = "native-extensions.v1";
const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FILES: usize = 20_000;
pub const TOOLBAR_MESSAGE: u32 = 0x8015;

#[derive(Clone, Debug, PartialEq)]
pub struct Record { pub id: String, pub folder: String, pub enabled: bool, pub name: String, pub source: String, pub failed: String, pub checked: u64 } // source: "chrome"/"edge" for Store installs, else empty; failed: a rolled-back update version; checked: last update check (Unix seconds)
#[derive(Clone, Debug)]
pub struct Live { pub id: String, pub name: String, pub enabled: bool }

pub fn valid_id(id: &str) -> bool { id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b)) }
fn root() -> PathBuf { app().data.join("Extensions") }
fn linked(p: &Path) -> bool { std::fs::symlink_metadata(p).is_ok_and(|m| { use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }) }
// A folder name inside Raijin's extension storage, never a path elsewhere.
pub fn owned(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.len() > 80 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') || name.starts_with('.') { return None; }
    let p = root().join(name); (!linked(&p)).then_some(p)
}
pub fn fresh_folder(prefix: &str) -> Result<PathBuf, String> {
    fresh_folder_in(&root(),prefix)
}
pub fn fresh_folder_in(base: &Path, prefix: &str) -> Result<PathBuf, String> {
    use std::sync::atomic::{AtomicU64,Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if !matches!(prefix,"stage"|"user") { return Err("Invalid extension folder type.".into()); }
    std::fs::create_dir_all(base).map_err(|_| "Extension storage is unavailable.")?;
    if base.ancestors().any(linked) { return Err("Extension storage cannot contain links.".into()); }
    let name=format!("{prefix}-{:016x}{:08x}{:016x}",crate::bookmarks::now(),std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed));
    let path=base.join(name);
    std::fs::create_dir(&path).map_err(|_| "A fresh extension folder could not be reserved.")?;
    Ok(path)
}

// --- Manifest -------------------------------------------------------------------------------------------------------
pub fn read_manifest(folder: &Path) -> Result<Value, String> {
    let path = folder.join("manifest.json");
    if !path.is_file() || linked(&path) { return Err("Choose a folder with manifest.json at its top level.".into()); }
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(u64::MAX) > 2 * 1024 * 1024 { return Err("The extension manifest is too large.".into()); }
    let text = std::fs::read_to_string(&path).map_err(|_| "The extension manifest could not be read.")?;
    json::parse_limited(text.trim_start_matches('\u{feff}'), 2 * 1024 * 1024, 200_000).ok_or_else(|| "This folder does not contain a valid Chrome extension manifest.".into())
}
pub fn validate(m: &Value) -> Result<(), String> {
    let v = m.get("manifest_version").and_then(|v| v.num());
    let s = |k: &str| m.get(k).and_then(|x| x.str()).is_some_and(|x| !x.trim().is_empty());
    if !matches!(v, Some(2.0) | Some(3.0)) || !s("name") || !s("version") { return Err("This folder does not contain a valid Chrome extension manifest.".into()); }
    Ok(())
}
// Standard base64 (padding optional), as used by signed update envelopes.
pub fn base64_strict(s: &str) -> Option<Vec<u8>> { if s.is_empty() || s.len() > 1 << 20 || !s.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c)) { return None; } base64(s) }
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new(); let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' { break; }
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None } as u32;
        acc = acc << 6 | v; bits += 6; if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); acc &= (1 << bits) - 1; }
    }
    Some(out)
}
// Chrome's extension ID for a manifest "key": the SHA-256 of the public key, first 16 bytes as letters a-p.
pub fn id_from_key(m: &Value) -> Result<Option<String>, String> {
    let Some(k) = m.get("key") else { return Ok(None) };
    let bytes = k.str().and_then(base64).filter(|b| !b.is_empty()).ok_or("Invalid extension public key.")?;
    let mut h = Sha256::new()?; h.update(&bytes)?; let hex = h.hex()?;
    Ok(Some(hex[..32].bytes().map(|b| (b'a' + if b.is_ascii_digit() { b - b'0' } else { b - b'a' + 10 }) as char).collect()))
}
// What the add-extension flyout says (owner request 2026-11-28, as Edge/Chrome word it): the name and plain-language lines for
// the permissions and site access that carry a warning; `details` is the full technical review (every declared entry, optional
// ones and compatibility notes), one click away.
#[derive(Clone)] pub struct AddReview { pub name: String, pub lines: Vec<String>, pub details: String }
pub fn add_review(m: &Value) -> AddReview {
    let name: String = m.get("name").and_then(|n| n.str()).unwrap_or("Extension").chars().take(80).collect();
    AddReview { name, lines: permission_lines(m), details: review(m) }
}
// The same review with a localized manifest name ("__MSG_extName__") read from the package's own _locales (default locale,
// then en/en_US), so the question names the extension; bounded, link-refusing and data-only.
pub fn add_review_at(m: &Value, folder: &Path) -> AddReview {
    let mut r = add_review(m);
    if let Some(n) = localized_name(m, folder) { let raw = r.name.clone(); r.details = r.details.replacen(&raw, &n, 1); r.name = n; }
    r
}
fn localized_name(m: &Value, folder: &Path) -> Option<String> {
    let key = m.get("name")?.str()?.strip_prefix("__MSG_")?.strip_suffix("__")?.to_ascii_lowercase();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'@') { return None; }
    let default = m.get("default_locale").and_then(|d| d.str()).filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')).unwrap_or("en");
    for locale in [default, "en", "en_US"] {
        let path = folder.join("_locales").join(locale).join("messages.json");
        if !path.is_file() || linked(&path) || std::fs::metadata(&path).map(|x| x.len()).unwrap_or(u64::MAX) > 1024 * 1024 { continue; }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let Some(v) = json::parse_limited(text.trim_start_matches('\u{feff}'), 1024 * 1024, 100_000) else { continue };
        let Value::Obj(o) = &v else { continue };
        if let Some(s) = o.iter().find(|(k, _)| k.to_ascii_lowercase() == key).and_then(|(_, e)| e.get("message")).and_then(|s| s.str()) {
            let s: String = s.chars().filter(|c| !c.is_control()).take(80).collect(); let s = s.trim();
            if !s.is_empty() { return Some(s.to_string()); }
        }
    }
    None
}
pub fn permission_lines(m: &Value) -> Vec<String> {
    let list = |field: &str| m.get(field).and_then(|l| l.arr()).unwrap_or(&[]).iter().filter_map(|p| p.str().map(str::to_string)).collect::<Vec<String>>();
    let perms = list("permissions");
    let mut hosts: Vec<String> = list("host_permissions");
    hosts.extend(perms.iter().filter(|p| p.contains("://") || *p == "<all_urls>").cloned());
    for script in m.get("content_scripts").and_then(|l| l.arr()).unwrap_or(&[]) { for p in script.get("matches").and_then(|l| l.arr()).unwrap_or(&[]) { if let Some(s) = p.str() { hosts.push(s.to_string()); } } }
    // Any path on every host is every website, as is a whole top-level domain: the site is the pattern's host, whatever follows it.
    let all = |h: &str| h == "<all_urls>" || h == "file:///*" || h.split_once("://").is_some_and(|(_, r)| { let host = r.split(['/', ':']).next().unwrap_or(""); host == "*" || host.strip_prefix("*.").is_some_and(|d| !d.contains('.')) });
    let has = |p: &str| perms.iter().any(|x| x == p);
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: String| if !out.contains(&s) { out.push(s) };
    if hosts.iter().any(|h| all(h)) || has("debugger") || has("pageCapture") || has("proxy") { push("Read and change all your data on all websites".into()); }
    else {
        let mut sites: Vec<String> = hosts.iter().filter_map(|h| h.split("://").nth(1).map(|r| r.split('/').next().unwrap_or("").trim_start_matches("*.").to_string())).filter(|s| !s.is_empty() && s != "*").collect();
        sites.sort(); sites.dedup();
        match sites.len() { 0 => {} 1 => push(format!("Read and change your data on {}", sites[0])), 2 | 3 => push(format!("Read and change your data on {}", sites.join(", "))), n => push(format!("Read and change your data on {n} websites")) }
    }
    for (perm, text) in [("history", "Read and change your browsing history"), ("tabs", "Read your browsing history"), ("webNavigation", "Read your browsing history"), ("topSites", "Read a list of your most frequently visited websites"),
        ("bookmarks", "Read and change your bookmarks"), ("downloads", "Manage your downloads"), ("notifications", "Display notifications"), ("clipboardRead", "Read data you copy and paste"),
        ("clipboardWrite", "Modify data you copy and paste"), ("geolocation", "Detect your physical location"), ("nativeMessaging", "Communicate with cooperating native applications"),
        ("management", "Manage your apps, extensions, and themes"), ("privacy", "Change your privacy-related settings"), ("contentSettings", "Change your settings that control websites' access to features"),
        ("declarativeNetRequest", "Block content on any page"), ("debugger", "Access the page debugger backend"), ("tabCapture", "Capture page content"), ("desktopCapture", "Capture content of your screen"),
        ("system.storage", "Identify and eject storage devices"), ("ttsEngine", "Read all text spoken using synthesized speech")] {
        if has(perm) && !(perm == "tabs" && has("history")) && !(perm == "webNavigation" && has("history")) { push(text.into()); }
    }
    out
}
// The install question (WPF PermissionSummary + CompatibilitySummary, shortened to what this host does).
pub fn review(m: &Value) -> String {
    let name: String = m.get("name").and_then(|n| n.str()).unwrap_or("Extension").chars().take(160).collect();
    format!("Install {name} into Raijin?\n\n{}\n\n{}\n\nOnly install extensions from publishers you trust.", permissions_details(m, "Requested"), compatibility_summary(m))
}

fn permissions_details(m: &Value, label: &str) -> String {
    let mut caps: Vec<String> = Vec::new();
    for field in ["permissions", "host_permissions", "optional_permissions", "optional_host_permissions"] {
        for p in m.get(field).and_then(|l| l.arr()).unwrap_or(&[]) { if let Some(s) = p.str() { caps.push(format!("{}{}", if field.starts_with("optional_") { "Optional: " } else { "" }, s.chars().take(200).collect::<String>())); } }
    }
    for script in m.get("content_scripts").and_then(|l| l.arr()).unwrap_or(&[]) { for p in script.get("matches").and_then(|l| l.arr()).unwrap_or(&[]) { if let Some(s) = p.str() { caps.push(s.chars().take(200).collect()); } } }
    caps.dedup(); let mut seen = Vec::new(); caps.retain(|c| if seen.contains(c) { false } else { seen.push(c.clone()); true });
    let mut text = format!("{label} permissions and website access:\n{}", if caps.is_empty() { "\u{2022} (none declared)".to_string() } else { caps.iter().take(40).map(|c| format!("\u{2022} {c}")).collect::<Vec<_>>().join("\n") });
    if caps.len() > 40 { text.push_str(&format!("\n\n{} more entries are not displayed. Review manifest.json for the full list before installing.", caps.len() - 40)); }
    text
}

fn source_label(record: &Record) -> &'static str {
    match record.source.as_str() {
        "chrome" => "Chrome Web Store",
        "edge" => "Edge Add-ons",
        _ if record.folder.starts_with("builtin-") => "Bundled with Raijin",
        _ => "Unpacked folder",
    }
}

fn compatibility_summary(manifest: &Value) -> String {
    let mut notes = vec!["These details come from the manifest. Test the extension's actual workflow."];
    match manifest.get("manifest_version").and_then(Value::num) {
        Some(3.0) => notes.push("Manifest V3. Runtime support varies by feature."),
        Some(2.0) => notes.push("Legacy Manifest V2. Current engines may limit or refuse it."),
        _ => {}
    }
    if ["action", "browser_action", "page_action"].iter().any(|key| manifest.get(key).is_some()) {
        notes.push("Toolbar actions can open a declared popup. Active-site grants and badges depend on the engine.");
    }
    let sensitive = ["tabs", "activeTab", "scripting", "webRequest", "declarativeNetRequest",
        "identity", "nativeMessaging", "debugger", "management", "sidePanel"];
    let declared: Vec<_> = sensitive.into_iter().filter(|name| ["permissions", "optional_permissions"].iter().any(|field| {
        manifest.get(field).and_then(Value::arr).is_some_and(|items| items.iter().any(|item| item.str() == Some(*name)))
    })).collect();
    if manifest.get("oauth2").is_some() { notes.push("Raijin provides no Chrome account or token services."); }
    if manifest.get("commands").is_some() { notes.push("Raijin currently leaves extension-specific shortcuts unregistered."); }
    if ["chrome_url_overrides", "theme"].iter().any(|key| manifest.get(key).is_some()) {
        notes.push("Raijin keeps its native pages and themes when extensions declare replacements.");
    }
    notes.push("Extensions run in the normal profile. Automatic updates require an authenticated Store source.");
    let mut text = notes.join("\n\n");
    if !declared.is_empty() {
        text.push_str(&format!("\n\nThese APIs depend on browser integration. Verify their behavior in Raijin.\n{}", declared.join(", ")));
    }
    text
}
// chrome-extension://<id>/<page>, only for a file inside the extension's own folder (WPF ExtensionPackage.PageUrl).
pub fn page_url(folder: &Path, id: &str, page: &str) -> Option<String> {
    if !valid_id(id) || page.is_empty() || page.len() > 8192 || page.chars().any(|c| c.is_control()) { return None; }
    let (path, suffix) = page.find(['?', '#']).map(|i| (&page[..i], &page[i..])).unwrap_or((page, ""));
    if path.contains([':', '\\', '%']) { return None; }
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.ends_with([' ', '.'])) { return None; }
    let mut f = folder.to_path_buf(); for p in &parts { f.push(p); if linked(&f) { return None; } }
    f.is_file().then(|| format!("chrome-extension://{id}/{}{suffix}", parts.join("/")))
}
pub fn declared_page(m: &Value, options: bool) -> Option<String> {
    let nested = |a: &str, b: &str| m.get(a).and_then(|x| x.get(b)).and_then(|x| x.str()).map(String::from);
    if options { m.get("options_page").and_then(|x| x.str()).map(String::from).or_else(|| nested("options_ui", "page")) }
    else { nested("action", "default_popup").or_else(|| nested("browser_action", "default_popup")).or_else(|| nested("page_action", "default_popup")) }
}

// Copies the unpacked extension (no links, bounded, _metadata skipped).
pub fn copy_package(source: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|_| "The extension could not be copied.")?;
    let (mut size, mut count) = (0u64, 0usize); let mut pending = vec![source.to_path_buf()];
    while let Some(dir) = pending.pop() {
        if linked(&dir) { return Err("Extension folders cannot contain symbolic links or junctions.".into()); }
        for e in std::fs::read_dir(&dir).map_err(|_| "The extension could not be read.")?.flatten() {
            let p = e.path(); if linked(&p) { return Err("Extension folders cannot contain symbolic links or junctions.".into()); }
            let rel = p.strip_prefix(source).map_err(|_| "An extension path is outside its folder.")?;
            if rel.components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("_metadata")) { continue; }
            let target = dest.join(rel);
            if p.is_dir() { std::fs::create_dir_all(&target).map_err(|_| "The extension could not be copied.")?; pending.push(p); continue; }
            size += e.metadata().map(|m| m.len()).unwrap_or(u64::MAX); count += 1;
            if count > MAX_FILES || size > MAX_BYTES { return Err("The extension exceeds Raijin's 512 MB or 20,000 file limit.".into()); }
            std::fs::copy(&p, &target).map_err(|_| "The extension could not be copied.")?;
        }
    }
    Ok(())
}

// --- Index (what Raijin installed) ----------------------------------------------------------------------------------
pub fn load_index() -> Vec<Record> {
    let Ok(t) = std::fs::read_to_string(app().data.join(INDEX)) else { return Vec::new() };
    let mut out: Vec<Record> = Vec::new();
    for line in t.lines().skip_while(|l| *l == "RaijinNativeExtensions=1").take(1000) {
        let mut p = line.splitn(7, '\t');
        let (Some(id), Some(folder), Some(en), Some(name)) = (p.next(), p.next(), p.next(), p.next()) else { continue };
        let source = match p.next() { Some("chrome") => "chrome", Some("edge") => "edge", _ => "" };
        let failed = p.next().filter(|v| crate::extupdates::version(v).is_some()).unwrap_or("").to_string(); let checked = p.next().and_then(|c| c.parse::<u64>().ok()).unwrap_or(0);
        if valid_id(id) && owned(folder).is_some() && !out.iter().any(|r| r.id == id) { out.push(Record { id: id.into(), folder: folder.into(), enabled: en == "1", name: name.chars().filter(|c| !c.is_control()).take(160).collect(), source: source.into(), failed, checked }); }
    }
    out
}
pub fn save_records(records: &[Record]) -> Result<(), String> { save_index(records) }
fn save_index(records: &[Record]) -> Result<(), String> {
    let mut t = String::from("RaijinNativeExtensions=1\n");
    for r in records { t.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", r.id, r.folder, r.enabled as u8, r.name.replace(['\t', '\n', '\r'], " "), r.source, r.failed, r.checked)); }
    let (path, tmp) = (app().data.join(INDEX), app().data.join("native-extensions.tmp"));
    std::fs::write(&tmp, t).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|_| "The extension list could not be saved.".into())
}

// --- Engine operations (asynchronous; completions arrive on the UI thread) ------------------------------------------
pub static mut STATUS: String = String::new();
pub static mut LIVE: Vec<Live> = Vec::new();
static mut PENDING_ADD: Option<(String, Option<String>)> = None; // folder, declared id
static mut RESTORED: bool = false;
fn status(s: impl Into<String>) { unsafe { STATUS = s.into(); } refresh_dialog(); }
pub fn set_status(s: impl Into<String>) { status(s); }
static mut PENDING_SOURCE: String = String::new();
pub fn can_add() -> bool { unsafe { (*(&raw const PENDING_ADD)).is_none() && (*(&raw const RESTORE)).is_empty() } }
// A verified Store package (already reviewed): copied into Raijin's storage and registered under its signed identity.
pub unsafe fn install_prepared(folder: &Path, id: &str, provider: &str) {
    unsafe {
        if app().preferences.private || !valid_id(id) || !matches!(provider, "chrome" | "edge") || !can_add() { status("Store registration is unavailable in the current context."); return; }
        if is_bundled(id) { status("This package conflicts with a bundled extension."); return; }
        let dest = match fresh_folder("user") { Ok(p)=>p,Err(e)=>{status(e);return;} };
        if let Err(e) = copy_package(folder, &dest) { let _ = std::fs::remove_dir_all(&dest); status(e); return; }
        PENDING_SOURCE = provider.into(); status("Adding the extension\u{2026}");
        if (*(&raw const PENDING_ADD)).is_some() { (*(&raw mut RESTORE)).push((dest, Some(id.into()))); } else { register(&dest, Some(id.into())); }
    }
}
fn live() -> &'static mut Vec<Live> { unsafe { &mut *(&raw mut LIVE) } }
pub fn live_at(i: usize) -> Option<Live> { live().get(i).cloned() }
pub(crate) unsafe fn profile7() -> Option<Obj> {
    unsafe {
        if app().preferences.private { return None; }
        let core = app().tabs.iter().map(|t| t.core).find(|c| !c.is_null())?;
        let c13 = webview::query_interface(core, &IID_CORE13)?; let mut profile: Obj = null_mut(); call!(c13, 105, fn(*mut Obj), &mut profile); webview::release(c13);
        let p7 = webview::query_interface(profile, &IID_PROFILE7); webview::release(profile); p7
    }
}
pub unsafe fn list() { unsafe { let Some(p) = profile7() else { return }; let h = handler(Event::ExtList, 0); call!(p, 23, fn(*mut webview::Handler), h); webview::release(h as Obj); webview::release(p); } }
pub unsafe fn listed(hr: i32, list: Obj) {
    unsafe {
        if hr < 0 || list.is_null() { status("Extensions could not be listed."); return; }
        let mut n = 0u32; call!(list, 3, fn(*mut u32), &mut n);
        let mut out = Vec::new();
        for i in 0..n.min(500) {
            let mut e: Obj = null_mut(); if call!(list, 4, fn(u32, *mut Obj), i, &mut e) < 0 || e.is_null() { continue; }
            let (mut id, mut name): (*mut u16, *mut u16) = (null_mut(), null_mut()); let mut en = 0i32;
            call!(e, 3, fn(*mut *mut u16), &mut id); call!(e, 4, fn(*mut *mut u16), &mut name); call!(e, 6, fn(*mut i32), &mut en);
            let id = webview::take_string(id);
            out.push(Live { id, name: webview::take_string(name).chars().take(160).collect(), enabled: en != 0 });
            webview::release(e);
        }
        // Only what Raijin installed (and bundles): the engine's own platform components (PDF viewer and the like) are not listed, as WPF.
        let mine = load_index(); out.retain(|l| is_bundled(&l.id) || mine.iter().any(|r| r.id == l.id));
        *live() = out;
        // Once per window: register the bundled extension and re-register extensions Raijin installed that the engine lost.
        if !RESTORED {
            RESTORED = true;
            let index = load_index(); let mut queue: Vec<(PathBuf, Option<String>)> = Vec::new();
            // An updated (or rolled-back) copy is registered again so the engine loads the new files.
            for r in &index { if (!live().iter().any(|l| l.id == r.id) || r.enabled && crate::extupdates::reload_required(&r.id)) && let Some(f) = owned(&r.folder) && f.join("manifest.json").is_file() { queue.push((f, Some(r.id.clone()))); } }
            if !index.iter().any(|r| r.folder.starts_with("builtin-ttv-")) { match bundled_folder() { Ok(f) => queue.push((f, None)), Err(e) => status(e) } }
            *(&raw mut RESTORING_IDS) = queue.iter().filter_map(|(_, id)| id.clone()).collect();
            (*(&raw mut RESTORE)).extend(queue); restore_next(); // After anything requested while the engine started
        }
        refresh_dialog();
    }
}
unsafe fn register(folder: &Path, expected: Option<String>) {
    unsafe {
        let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        // A normal window whose engine is still starting: the add waits for the startup listing, which runs the queue.
        if profile7().is_none() && !app().preferences.private && !RESTORED { (*(&raw mut RESTORE)).insert(0, (folder.to_path_buf(), expected)); status("Adding the extension\u{2026}"); return; }
        let Some(p) = profile7() else { refused_now(&name, "Extensions are available only in a normal Raijin window."); return };
        *(&raw mut PENDING_ADD) = Some((name.clone(), expected));
        let h = handler(Event::ExtAdded, 0);
        let hr = call!(p, 22, fn(*const u16, *mut webview::Handler), wide(&folder.to_string_lossy()).as_ptr(), h);
        webview::release(h as Obj); webview::release(p);
        if hr < 0 { *(&raw mut PENDING_ADD) = None; refused_now(&name, "The extension could not be added."); }
    }
}
// The engine refused a registration at once (no completion will follow): drop the copy nothing uses, forget its Store
// provenance and continue with the next queued registration.
unsafe fn refused_now(folder: &str, message: &str) {
    unsafe {
        if !load_index().iter().any(|r| r.folder == folder) && folder.starts_with("user-") && let Some(f) = owned(folder) { let _ = std::fs::remove_dir_all(f); }
        (*(&raw mut PENDING_SOURCE)).clear(); status(message); restore_next();
    }
}
// --- Install review (owner, 2026-12-06: no separate windows where a flyout does): the same Edge-style flyout as Add extension,
// under the right end of the address bar, with a heading, the text in a scrollable read-only box, and Cancel as the default and
// focused button, so Enter or Escape never installs; only the action button (click or its Alt key) proceeds.
static mut REVIEW: Option<bool> = None; // accepted
pub fn review_open() -> bool { unsafe { (*(&raw const REVIEW)).is_some() } }
pub unsafe fn confirm_install(title: &str, heading: &str, text: &str, action: &str, icon: &str) -> bool {
    unsafe {
        if review_open() || (*(&raw const ADD)).is_some() { return false; }
        *(&raw mut REVIEW) = Some(false);
        let rows = crate::dialogs::flyout_rows(text, ADD_WIDTH).clamp(2, 10);
        let template = crate::dialogs::flyout_template(title, heading, text, rows, icon, true, &[], &[(962, action), (2, "Cancel")], 2, ADD_WIDTH);
        DialogBoxIndirectParamW(crate::GetModuleHandleW(null()), template.as_ptr(), app().main, review_proc, 0);
        (*(&raw mut REVIEW)).take().unwrap_or(false)
    }
}
unsafe extern "system" fn review_proc(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::dialogs::flyout_init(dialog, true); crate::SetFocus(GetDlgItem(dialog, 2)); 0 } // Focus set: Cancel
            m if crate::dialogs::is_color_message(m) => crate::dialogs::flyout_paint(w, l),
            0x0111 => match w & 0xFFFF {
                962 => { *(&raw mut REVIEW) = Some(true); EndDialog(dialog, 1); 1 }
                1 | 2 | 103 => { EndDialog(dialog, 2); 1 } // Enter (default Cancel), Escape and the close button decline
                _ => 0,
            },
            _ => 0,
        }
    }
}
// --- Add extension (owner request 2026-11-28): an Edge-style flyout under the right end of the address bar instead of a window.
// "Add “Name” to Raijin?", "It can:" and the plain-language lines; Details swaps in the full technical review. Cancel stays the
// default and focused button, so Enter or Escape never installs; only Add extension (click or Alt+A) proceeds.
static mut ADD: Option<(AddReview, String, bool, bool)> = None; // review, source note, details shown, accepted
pub unsafe fn confirm_add(review: &AddReview, note: &str) -> bool {
    unsafe {
        if review_open() || (*(&raw const ADD)).is_some() { return false; }
        *(&raw mut ADD) = Some((review.clone(), note.to_string(), false, false));
        let body = add_body(review, note);
        let rows = crate::dialogs::flyout_rows(&body, ADD_WIDTH).clamp(3, 10);
        let template = crate::dialogs::flyout_template("Add extension", &format!("Add \u{201C}{}\u{201D} to Raijin?", review.name), &body, rows, "\u{EA86}", true, &[(963, "Details")], &[(962, "&Add extension"), (2, "Cancel")], 2, ADD_WIDTH); // puzzle piece beside the heading
        DialogBoxIndirectParamW(crate::GetModuleHandleW(null()), template.as_ptr(), app().main, add_proc, 0);
        (*(&raw mut ADD)).take().is_some_and(|a| a.3)
    }
}
const ADD_WIDTH: u16 = 230;
fn add_body(r: &AddReview, note: &str) -> String {
    let mut s = if r.lines.is_empty() { "It doesn't need any special permissions.".to_string() } else { format!("It can:\n{}", r.lines.iter().map(|l| format!("\u{2022} {l}")).collect::<Vec<_>>().join("\n")) };
    if !note.is_empty() { s.push_str(&format!("\n\n{note}")); }
    s
}
unsafe extern "system" fn add_proc(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::dialogs::flyout_init(dialog, true); crate::SetFocus(GetDlgItem(dialog, 2)); 0 } // Focus set: Cancel
            m if crate::dialogs::is_color_message(m) => crate::dialogs::flyout_paint(w, l),
            0x0111 => match w & 0xFFFF {
                962 => { if let Some(a) = (*(&raw mut ADD)).as_mut() { a.3 = true; } EndDialog(dialog, 1); 1 }
                963 => { // Details <-> summary
                    if let Some(a) = (*(&raw mut ADD)).as_mut() {
                        a.2 = !a.2;
                        let text = if a.2 { a.0.details.clone() } else { add_body(&a.0, &a.1) };
                        crate::SetWindowTextW(GetDlgItem(dialog, crate::dialogs::FLYOUT_BODY), wide(&text.replace("\r\n", "\n").replace('\n', "\r\n")).as_ptr());
                        crate::SetWindowTextW(GetDlgItem(dialog, 963), wide(if a.2 { "Summary" } else { "Details" }).as_ptr());
                        crate::dialogs::flyout_scroll(dialog);
                    }
                    1
                }
                1 | 2 | 103 => { EndDialog(dialog, 2); 1 } // Enter (default Cancel), Escape and the close button decline
                _ => 0,
            },
            _ => 0,
        }
    }
}
// Installs an unpacked folder (`reviewed`: the person agreed to the permission review, or the fixture channel).
pub unsafe fn install(source: &Path, reviewed: bool) {
    unsafe {
        if app().preferences.private { status("Extensions are available only in a normal Raijin window."); return; }
        let result = (|| -> Result<(PathBuf, Option<String>), String> {
            let src = std::path::absolute(source).map_err(|_| "Choose an unpacked extension folder.")?;
            if !src.is_dir() { return Err("Choose an unpacked extension folder.".into()); }
            if src.ancestors().any(linked) { return Err("Extension folders cannot contain symbolic links or junctions.".into()); }
            let m = read_manifest(&src)?; validate(&m)?;
            let declared = id_from_key(&m)?;
            if declared.as_deref().is_some_and(is_bundled) { return Err("This package conflicts with a bundled extension.".into()); }
            let data = std::path::absolute(&app().data).unwrap_or(app().data.clone());
            if data.starts_with(&src) || src.starts_with(&data) { return Err("Choose the extension's own folder, outside Raijin's data folder.".into()); }
            if !reviewed && !confirm_add(&add_review_at(&m, &src), "Only add extensions from publishers you trust.") { return Err("Nothing was installed.".into()); }
            std::fs::create_dir_all(root()).map_err(|_| "Raijin's extension storage could not be created.")?;
            if linked(&root()) { return Err("Raijin's extension storage cannot be a link.".into()); }
            let dest = fresh_folder("user")?;
            if let Err(e) = copy_package(&src, &dest).and_then(|_| validate(&read_manifest(&dest)?)) { let _ = std::fs::remove_dir_all(&dest); return Err(e); }
            Ok((dest, declared))
        })();
        match result {
            Ok((dest, declared)) => { status("Adding the extension\u{2026}"); if (*(&raw const PENDING_ADD)).is_some() { (*(&raw mut RESTORE)).push((dest, declared)); } else { register(&dest, declared); } } // Another add is in progress: this one runs next
            Err(e) => status(e),
        }
    }
}
pub unsafe fn added(hr: i32, ext: Obj) {
    unsafe {
        let Some((folder, expected)) = (*(&raw mut PENDING_ADD)).take() else { return };
        if hr < 0 || ext.is_null() {
            (*(&raw mut PENDING_SOURCE)).clear();
            if !load_index().iter().any(|r| r.folder == folder) && let Some(f) = owned(&folder) { let _ = std::fs::remove_dir_all(f); } // Only a copy nothing uses
            status(if load_index().iter().any(|r| r.folder == folder && crate::extupdates::reload_required(&r.id)) { "The engine did not accept the updated extension. The previous version is restored the next time Raijin starts." } else { "The engine refused this extension; it may require unsupported Chrome APIs." }); restore_next(); list(); return;
        }
        let (mut id, mut name): (*mut u16, *mut u16) = (null_mut(), null_mut()); let mut en = 0i32;
        call!(ext, 3, fn(*mut *mut u16), &mut id); call!(ext, 4, fn(*mut *mut u16), &mut name); call!(ext, 6, fn(*mut i32), &mut en);
        let (id, name) = (webview::take_string(id), webview::take_string(name));
        if !valid_id(&id) || is_bundled(&id) && !folder.starts_with("builtin-") || expected.as_ref().is_some_and(|e| *e != id) {
            (*(&raw mut PENDING_SOURCE)).clear();
            let h = handler(Event::ExtRemoved, 0); call!(ext, 5, fn(*mut webview::Handler), h); webview::release(h as Obj);
            status("The engine returned an invalid or conflicting extension identity; it was not saved."); restore_next(); list(); return;
        }
        // A re-registered extension keeps the on/off choice and store saved for it; a new one is turned on.
        let mut records = load_index(); let previous = records.iter().find(|r| r.id == id).cloned(); let desired = previous.as_ref().is_none_or(|r| r.enabled); records.retain(|r| r.id != id);
        if let Some(r) = previous.as_ref().filter(|r| r.folder != folder) { crate::extupdates::discard_copy(&r.folder); } // installed again: the older copy has no use
        let (failed, checked) = previous.as_ref().map(|r| (r.failed.clone(), r.checked)).unwrap_or_default();
        let source = if (&*(&raw const PENDING_SOURCE)).is_empty() { previous.filter(|r| r.folder == folder).map(|r| r.source).unwrap_or_default() } else { std::mem::take(&mut *(&raw mut PENDING_SOURCE)) };
        records.push(Record { id: id.clone(), folder, enabled: desired, name: name.chars().take(160).collect(), source, failed, checked });
        if let Err(e) = save_index(&records) { status(e); }
        if (en != 0) != desired { let h = handler(Event::ExtEnabled, desired as u64); call!(ext, 7, fn(i32, *mut webview::Handler), desired as i32, h); webview::release(h as Obj); }
        if !records.iter().any(|r| r.id == id && r.folder.starts_with("builtin-")) && expected.as_ref().is_none_or(|_| !(*(&raw const RESTORING_IDS)).contains(&id)) { status(format!("Added {name}. Reload open pages for it to take effect.")); }
        if crate::extupdates::reload_required(&id) { crate::extupdates::confirm(&id); }
        restore_next(); list();
    }
}
unsafe fn with_extension(id: &str, f: impl FnOnce(Obj) + 'static) {
    unsafe {
        // The engine's extension objects come from a fresh list; look up by ID.
        let Some(p) = profile7() else { return };
        // One listing answers one request, in order: two quick changes (two switches in a row) are both made.
        (*(&raw mut OP)).push((id.to_string(), Box::new(move |e| f(e))));
        let h = handler(Event::ExtFind, 0); if call!(p, 23, fn(*mut webview::Handler), h) < 0 { (*(&raw mut OP)).pop(); } webview::release(h as Obj); webview::release(p);
    }
}
static mut OP: Vec<(String, Box<dyn FnOnce(Obj)>)> = Vec::new();
pub unsafe fn found(hr: i32, items: Obj) {
    unsafe {
        let waiting = &mut *(&raw mut OP); if waiting.is_empty() { return; } let (id, f) = waiting.remove(0);
        if hr < 0 || items.is_null() { return; }
        let mut n = 0u32; call!(items, 3, fn(*mut u32), &mut n);
        for i in 0..n.min(500) {
            let mut e: Obj = null_mut(); if call!(items, 4, fn(u32, *mut Obj), i, &mut e) < 0 || e.is_null() { continue; }
            let mut s: *mut u16 = null_mut(); call!(e, 3, fn(*mut *mut u16), &mut s);
            if webview::take_string(s) == id { f(e); webview::release(e); return; }
            webview::release(e);
        }
        status("This extension is no longer installed."); list();
    }
}
// What the saved list should record once the engine confirms: (request, extension, Some(true) = turned on, None = removed).
// Requests start at 2, so the other users of these completion events (which pass 0 or 1) never match.
static mut CONFIRM: Vec<(u64, String, Option<bool>)> = Vec::new();
static mut REQUEST: u64 = 1;
unsafe fn awaiting(id: String, change: Option<bool>) -> u64 {
    unsafe {
        REQUEST += 1;
        let list = &mut *(&raw mut CONFIRM);
        if list.len() >= 32 { list.remove(0); }
        list.push((REQUEST, id, change));
        REQUEST
    }
}
unsafe fn confirmed(request: u64, hr: i32) {
    unsafe {
        let list = &mut *(&raw mut CONFIRM);
        let Some(at) = list.iter().position(|c| c.0 == request) else { return };
        let (_, id, change) = list.remove(at);
        if hr < 0 { return; }
        let mut records = load_index();
        match change { Some(on) => { if let Some(r) = records.iter_mut().find(|r| r.id == id) { r.enabled = on; } } None => { if let Some(r) = records.iter().find(|r| r.id == id) { crate::extupdates::discard_copy(&r.folder); } records.retain(|r| r.id != id) } }
        let _ = save_index(&records);
    }
}
pub unsafe fn set_enabled(id: &str, on: bool) {
    unsafe {
        // Turning off is saved at once, so it still holds after a restart if the engine fails now; turning on waits for the engine.
        if !on { let mut records = load_index(); if let Some(r) = records.iter_mut().find(|r| r.id == id) { r.enabled = false; let _ = save_index(&records); } }
        let key = id.to_string();
        with_extension(id, move |e| { let h = handler(Event::ExtEnabled, awaiting(key, Some(on))); call!(e, 7, fn(i32, *mut webview::Handler), on as i32, h); webview::release(h as Obj); });
    }
}
pub unsafe fn enabled_done(request: u64, hr: i32) { unsafe { confirmed(request, hr); if hr < 0 { status("The engine could not change this extension."); } else { status("Saved. Reload open pages for the change to take effect."); } list(); } }
pub unsafe fn remove(id: &str) {
    unsafe {
        if is_bundled(id) { status("Bundled extensions can be paused with their toggle."); return; }
        let key = id.to_string();
        // The record is dropped only when the engine confirms: a failed removal stays listed and managed.
        // The engine may still hold files open; the inactive copy is kept rather than risking a partial removal (WPF).
        with_extension(id, move |e| { let h = handler(Event::ExtRemoved, awaiting(key, None)); call!(e, 5, fn(*mut webview::Handler), h); webview::release(h as Obj); });
    }
}
pub unsafe fn removed(request: u64, hr: i32) { unsafe { confirmed(request, hr); status(if hr < 0 { "The extension could not be removed." } else { "Removed." }); list(); } }
fn managed_manifest(record: &Record) -> Option<(PathBuf, Value)> {
    let folder = owned(&record.folder)?;
    let manifest = read_manifest(&folder).ok()?;
    Some((folder, manifest))
}

fn resolved_page(folder: &Path, manifest: &Value, id: &str, options: bool) -> Option<String> {
    page_url(folder, id, &declared_page(manifest, options)?)
}

pub unsafe fn open_page(id: &str, options: bool) {
    unsafe {
        if app().preferences.private { return; }
        let Some(r) = load_index().into_iter().find(|r| r.id == id) else { status("Only extensions Raijin installed have pages here."); return };
        match managed_manifest(&r).and_then(|(folder, manifest)| resolved_page(&folder, &manifest, id, options)) {
            Some(url) => crate::new_tab(Some(url)),
            None => status(if options { "This extension has no options page." } else { "This extension has no popup page." }),
        }
    }
}

struct ToolbarEntry { id: String, label: String, page: Option<String> }

// What the extension's toolbar entry opens: its popup, else its side panel (Chrome's side_panel.default_path, for extensions
// with the sidePanel permission and no popup, such as ChatGPT), else its options page in a tab.
#[derive(Clone, Copy, PartialEq)] enum Opens { Popup, Panel, Tab }
fn side_panel_page(folder: &Path, manifest: &Value, id: &str) -> Option<String> {
    let allowed = manifest.get("permissions").and_then(|p| p.arr()).is_some_and(|p| p.iter().any(|x| x.str() == Some("sidePanel")));
    let page = manifest.get("side_panel").and_then(|x| x.get("default_path")).and_then(|x| x.str())?;
    if allowed { page_url(folder, id, page) } else { None }
}
fn toolbar_page(record: &Record) -> Option<(String, Opens)> {
    let (folder, manifest) = managed_manifest(record)?;
    resolved_page(&folder, &manifest, &record.id, false).map(|page| (page, Opens::Popup))
        .or_else(|| side_panel_page(&folder, &manifest, &record.id).map(|page| (page, Opens::Panel)))
        .or_else(|| resolved_page(&folder, &manifest, &record.id, true).map(|page| (page, Opens::Tab)))
}

unsafe fn show_compatibility() {
    unsafe {
        if app().preferences.private { return; }
        let Some(extension) = selected() else { return; };
        let Some(record) = load_index().into_iter().find(|r| r.id == extension.id) else { return; };
        let Some((folder, manifest)) = managed_manifest(&record) else {
            crate::MessageBoxW(app().main, wide("The installed manifest is unavailable.").as_ptr(), wide("Compatibility details").as_ptr(), 0x40);
            return;
        };
        let entry = if !record.enabled || !extension.enabled {
            "Enable this extension to use its controls."
        } else if resolved_page(&folder, &manifest, &record.id, false).is_some() {
            "Toolbar popup available."
        } else if resolved_page(&folder, &manifest, &record.id, true).is_some() {
            "Settings page available from the Extensions menu."
        } else {
            "This extension declares no usable popup or settings page."
        };
        let text = format!("{}\nSource: {}\n\n{entry}\n\n{}\n\n{}", record.name, source_label(&record), permissions_details(&manifest,"Declared"), compatibility_summary(&manifest)).replace('\n', "\r\n");
        crate::MessageBoxW(app().main, wide(&text).as_ptr(), wide("Compatibility details").as_ptr(), 0x40);
    }
}
fn toolbar_entries() -> Vec<ToolbarEntry> {
    if app().preferences.private { return Vec::new(); }
    let records = load_index();
    let mut entries: Vec<_> = live().iter().filter(|extension| extension.enabled).filter_map(|extension| {
        let record = records.iter().find(|r| r.id == extension.id && r.enabled)?;
        let label = extension.name.chars().filter(|c| !c.is_control()).take(64).collect::<String>();
        Some(ToolbarEntry { id: extension.id.clone(), label, page: toolbar_page(record).map(|(page, _)| page) })
    }).collect();
    entries.sort_by_cached_key(|entry| entry.label.to_lowercase());
    entries
}

pub unsafe fn toolbar_activate(id: &str) {
    unsafe {
        if app().preferences.private || !live().iter().any(|extension| extension.id == id && extension.enabled) { return; }
        // The menu pumps messages. Recheck ownership, enabled state and the current page on selection.
        if let Some(record) = load_index().into_iter().find(|r| r.id == id && r.enabled)
            && let Some((page, opens)) = toolbar_page(&record) {
            match opens {
                Opens::Popup => crate::owned_popup::show_toolbar(&page, crate::toolbar_buttons()[6]),
                Opens::Panel => crate::owned_popup::toggle_panel(&page, &record.name),
                Opens::Tab => crate::new_tab(Some(page)),
            }
        }
    }
}

pub unsafe fn toolbar(anchor: crate::Rect) {
    use crate::menu_style::ListItem;
    unsafe {
        if app().preferences.private || app().tabs.iter().all(|tab| tab.core.is_null()) { show(); return; }
        let entries = toolbar_entries();
        // Each extension with the puzzle mark, then a line and Manage extensions (gear).
        let mut items: Vec<_> = entries.iter().enumerate().map(|(index, entry)| ListItem::new(index + 2, entry.label.clone(), entry.page.is_some(), "\u{EA86}")).collect();
        if !items.is_empty() { items.push(ListItem::separator()); }
        items.push(ListItem::new(1, "Manage extensions", true, "\u{E713}"));
        let at = crate::menu_style::screen_point([anchor.right - crate::px(260.0), anchor.bottom + crate::px(4.0)]);
        match crate::menu_style::show_list(items, at, 240.0) {
            0 => {}
            1 => show(),
            command => if let Some(entry) = entries.get(command - 2) { toolbar_activate(&entry.id); },
        }
    }
}

pub fn toolbar_snapshot() -> String {
    toolbar_entries().into_iter().map(|entry| format!("{};{}\n", entry.id, entry.page.unwrap_or_default())).collect()
}
// Extensions Raijin bundles itself: the Twitch ad blocker (TTV AB, GosuDRM/TTV-AB), pinned to the archive the WPF shell
// ships. It is verified against that SHA-256 before extraction, can be turned off but not removed, and no other package
// may take its identity.
pub const TTV_VERSION: &str = "26.0.0";
pub const TTV_HASH: &str = "976d26d2646f1b7baff4b8acf76ce5b940fabd9790c712c371434357266d2b60";
pub fn is_bundled(id: &str) -> bool { load_index().iter().any(|r| r.id == id && r.folder.starts_with("builtin-")) }
// The archive shipped beside Raijin, only if it is exactly the pinned one.
pub fn bundled_archive() -> Result<Vec<u8>, String> {
    let archive = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("Assets").join("TTV-AB.zip"))).ok_or("The bundled Twitch extension is missing.")?;
    let bytes = std::fs::read(&archive).map_err(|_| "The bundled Twitch extension is missing. Repair Raijin.")?;
    let mut h = Sha256::new()?; h.update(&bytes)?;
    if h.hex()? != TTV_HASH { return Err("The bundled Twitch extension failed its integrity check. Reinstall Raijin from its original package.".into()); }
    Ok(bytes)
}
fn bundled_folder() -> Result<PathBuf, String> {
    let name = format!("builtin-ttv-{TTV_VERSION}"); let target = owned(&name).ok_or("Invalid extension folder.")?;
    if target.join("manifest.json").is_file() { validate(&read_manifest(&target)?)?; return Ok(target); } // Never modified while the engine may use it
    let bytes = bundled_archive()?;
    std::fs::create_dir_all(root()).map_err(|_| "Raijin's extension storage could not be created.")?;
    let stage = owned(&format!("stage-{:016x}", crate::bookmarks::now() ^ std::process::id() as u64)).ok_or("Invalid extension folder.")?;
    let result = (|| { crate::zip::extract(&bytes, &stage)?; let top = crate::zip::manifest_folder(&stage)?; validate(&read_manifest(&top)?)?; std::fs::rename(&top, &target).map_err(|_| "The bundled Twitch extension could not be prepared.".to_string()) })();
    let _ = std::fs::remove_dir_all(&stage);
    result.map(|_| target)
}
static mut RESTORE: Vec<(PathBuf, Option<String>)> = Vec::new();
static mut RESTORING_IDS: Vec<String> = Vec::new(); // Re-registered at startup: no "Added" message
// One registration at a time: the engine's completion is matched to the single pending folder, so the queue waits for it.
unsafe fn restore_next() { unsafe { if (*(&raw const PENDING_ADD)).is_some() { return; } if let Some((f, id)) = (*(&raw mut RESTORE)).pop() { register(&f, id); } } }
static mut STARTED: bool = false;
// Once the first page exists: list the engine's extensions and re-register any Raijin installed that it lost.
pub unsafe fn startup() { unsafe { if !STARTED && !app().preferences.private { STARTED = true; list(); } } }

// --- Extensions dialog ----------------------------------------------------------------------------------------------
#[link(name = "user32")]
unsafe extern "system" {
    fn DialogBoxIndirectParamW(instance: Obj, template: *const u32, owner: Obj, proc_: unsafe extern "system" fn(Obj, u32, usize, isize) -> isize, param: isize) -> isize;
    fn CreateDialogIndirectParamW(instance: Obj, template: *const u32, owner: Obj, proc_: unsafe extern "system" fn(Obj, u32, usize, isize) -> isize, param: isize) -> Obj;
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
}
static mut DIALOG: Obj = null_mut(); static mut BRUSH: Obj = null_mut();
static mut PANEL_BRUSH: Obj = null_mut();
const PAGE_SEARCH: i32 = 976;
// Library hub design (owner, 2026-12-07): the shared side menu, a count under the title, the page's buttons top right,
// a search box with a Ctrl F hint, the built-in protection card and the installed extensions as one rounded card of rows.
const SUBTITLE: i32 = 977; const RAIL_BASE: i32 = 1001;
static mut GEOMETRY: (i32, i32, crate::ui::Rect, crate::ui::Rect, bool) = (0, 0, crate::ui::Rect { left: 0, top: 0, right: 0, bottom: 0 }, crate::ui::Rect { left: 0, top: 0, right: 0, bottom: 0 }, false); // rail, content x, search, card, search shown
pub fn installed_count() -> usize { if app().preferences.private { 0 } else { live().len() } }
const EXTENSION_ROW_HEIGHT: f32 = 64.0;
const EXTENSION_SWITCH_WIDTH: f32 = 78.0;
struct ExtensionRow {
    extension: Live,
    source: &'static str,
}
static mut PAGE_ROWS: Vec<ExtensionRow> = Vec::new();
pub fn page_open() -> bool { unsafe { !DIALOG.is_null() } }
unsafe fn update_page_text(id: i32, text: &str) -> bool {
    unsafe {
        let item = GetDlgItem(DIALOG, id);
        let length = crate::GetWindowTextLengthW(item).max(0) as usize;
        let new = wide(text);
        if length + 1 == new.len() {
            let mut old = vec![0; new.len()];
            crate::GetWindowTextW(item, old.as_mut_ptr(), old.len() as i32);
            if old == new { return false; }
        }
        crate::SetWindowTextW(item, new.as_ptr());
        true
    }
}
fn refresh_dialog() {
    unsafe {
        if DIALOG.is_null() { return; }
        let list = GetDlgItem(DIALOG, 951); let keep = crate::SendMessageW(list, 0x0188, 0, 0);let top=crate::SendMessageW(list,0x018E,0,0);
        let records = if app().preferences.private { Vec::new() } else { load_index() };
        let by_id: std::collections::HashMap<_, _> = records.iter().map(|record| (record.id.as_str(), record)).collect();
        let sources = &mut *(&raw mut PAGE_ROWS);
        let previous_count = sources.len();
        let selected_id = sources.get(keep as usize).map(|row| row.extension.id.clone());
        let mut buffer = [0u16; 256];
        let search = GetDlgItem(DIALOG, PAGE_SEARCH);
        let length = crate::GetWindowTextW(search, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        let query = String::from_utf16_lossy(&buffer[..length]).trim().to_lowercase();
        sources.clear();
        crate::SendMessageW(list,0x000B,0,0);
        crate::SendMessageW(list, 0x0184, 0, 0);
        if !app().preferences.private {
            for extension in live().iter() {
                let source = by_id.get(extension.id.as_str()).map_or("Source unavailable", |r| source_label(r));
                if !query.is_empty() && !(extension.name.to_lowercase().contains(&query) || source.to_lowercase().contains(&query)) {
                    continue;
                }
                sources.push(ExtensionRow { extension: extension.clone(), source });
                let state = if extension.enabled { "On" } else { "Off" };
                crate::SendMessageW(list, 0x0180, 0, wide(&format!("{} · {state} · {source}", extension.name)).as_ptr() as isize);
            }
        }
        if !sources.is_empty() {
            let index = selected_id.and_then(|id| sources.iter().position(|row| row.extension.id == id)).unwrap_or(0);
            crate::SendMessageW(list, 0x0186, index, 0);
        }
        let empty = sources.is_empty();
        let count_changed = previous_count != sources.len();
        crate::SendMessageW(list,0x0197,top.max(0) as usize,0);crate::SendMessageW(list,0x000B,1,0);crate::InvalidateRect(list,null(),1);
        let n = live().len();
        update_page_text(SUBTITLE, &if app().preferences.private { String::new() } else { format!("{n} {} installed", if n == 1 { "extension" } else { "extensions" }) });
        for i in 0..crate::library::RAIL.len() { update_page_text(RAIL_BASE + i as i32, &crate::library::rail_text(i)); }
        update_page_text(975, if !empty { "Installed extensions" } else if query.is_empty() { "No extensions installed" } else { "No matching extensions" });
        update_selected_controls(&records, count_changed);
    }
}
unsafe fn update_selected_controls(records: &[Record], count_changed: bool) {
    unsafe {
        let text=if !app().preferences.private&&app().tabs.iter().all(|t|t.core.is_null()){"Open a website to manage installed extensions."}else{(&*(&raw const STATUS)).as_str()};
        let status_changed = update_page_text(952, text);
        let sel = selected(); let private = app().preferences.private;let ready=app().tabs.iter().any(|t|!t.core.is_null());PAGE_ENGINE_READY=ready;
        let record = sel.as_ref().and_then(|l| records.iter().find(|record| record.id == l.id));
        let pending = record.and_then(|r| crate::extupdates::load().ok().and_then(|i| i.into_iter().find(|p| p.id == r.id)));
        for (id, on) in [(953, !private&&ready), (954, sel.is_some()&&ready), (955, sel.is_some()&&ready), (956, sel.is_some()&&ready), (957, sel.is_some()&&ready), (972, !private && record.is_some() && ready), (959, !private), (960, !private && ready && !crate::extupdates::checking()), (963, ready&&pending.as_ref().is_some_and(|p| p.review && !p.approved)), (964, ready&&pending.as_ref().is_some_and(|p| !p.applying()))] { EnableWindow(GetDlgItem(DIALOG, id), on as i32); }
        if !private {crate::SendMessageW(GetDlgItem(DIALOG, 959), 0x00F1, crate::extupdates::auto() as usize, 0);} // BM_SETCHECK
        let detail_changed = update_page_text(965, &record.map_or(String::new(), |r| format!("Updates: {}", crate::extupdates::describe(r))));
        let toggle = GetDlgItem(DIALOG, 954);
        let checked = sel.is_some_and(|l| l.enabled) as usize;
        if crate::SendMessageW(toggle, 0x00F0, 0, 0) != checked as isize { crate::SendMessageW(toggle, 0x00F1, checked, 0); }
        if PAGE_SCALE>0.0 && (count_changed || status_changed || detail_changed) {layout_page();}
    }
}
fn selected() -> Option<Live> {
    unsafe {
        if DIALOG.is_null() { return None; }
        let i = crate::SendMessageW(GetDlgItem(DIALOG, 951), 0x0188, 0, 0);
        (&*(&raw const PAGE_ROWS)).get(i as usize).map(|row| row.extension.clone())
    }
}
unsafe fn toggle_selected() {
    unsafe {
        if visible() && PAGE_ENGINE_READY && !app().preferences.private
            && let Some(extension) = selected()
        {
            set_enabled(&extension.id, !extension.enabled);
        }
    }
}
#[link(name = "comctl32")]
unsafe extern "system" {
    fn SetWindowSubclass(window: Obj, proc_: unsafe extern "system" fn(Obj, u32, usize, isize, usize, usize) -> isize, id: usize, data: usize) -> i32;
    fn RemoveWindowSubclass(window: Obj, proc_: unsafe extern "system" fn(Obj, u32, usize, isize, usize, usize) -> isize, id: usize) -> i32;
    fn DefSubclassProc(window: Obj, msg: u32, w: usize, l: isize) -> isize;
}
unsafe fn switch_row_at(window: Obj, point: isize) -> Option<usize> {
    unsafe {
        let hit = crate::SendMessageW(window, 0x01A9, 0, point) as usize; // LB_ITEMFROMPOINT
        if hit >> 16 != 0 { return None; }
        let index = hit & 0xffff;
        let mut row = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 };
        if crate::SendMessageW(window, 0x0198, index, &mut row as *mut _ as isize) == -1 {
            return None;
        }
        let x = point as i16 as i32;
        let y = (point >> 16) as i16 as i32;
        (x >= row.right-crate::px(EXTENSION_SWITCH_WIDTH) && x < row.right
            && y >= row.top+crate::px(6.0) && y < row.bottom-crate::px(6.0)).then_some(index)
    }
}
unsafe extern "system" fn extension_list(window: Obj, msg: u32, w: usize, l: isize, id: usize, pressed: usize) -> isize {
    unsafe {
        match msg {
            0x0082 => { RemoveWindowSubclass(window, extension_list, id); }
            0x0201 | 0x0203 => {
                let row = switch_row_at(window, l).map_or(0, |index| index + 1);
                SetWindowSubclass(window, extension_list, id, row);
            }
            0x0202 if pressed != 0 => {
                SetWindowSubclass(window, extension_list, id, 0);
                let activate = switch_row_at(window, l) == Some(pressed - 1)
                    && crate::SendMessageW(window, 0x0188, 0, 0) == (pressed - 1) as isize;
                let result = DefSubclassProc(window, msg, w, l);
                if activate { toggle_selected(); }
                return result;
            }
            0x0215 if pressed != 0 => { SetWindowSubclass(window, extension_list, id, 0); }
            _ => {}
        }
        DefSubclassProc(window, msg, w, l)
    }
}
unsafe fn pick_folder() -> Option<PathBuf> {
    unsafe {
        use crate::file_picker::{Kind, Request};
        crate::file_picker::choose(Request {
            kind:Kind::Folder, title:"Choose an unpacked extension folder (with manifest.json)",
            name:"", filters:&[], extension:"", initial:None,
        }).ok().flatten()
    }
}
// A management page owns native controls; install permission review remains modal.
static mut PAGE_TAB:u64=0;
static mut PAGE_FONTS:[Obj;4]=[null_mut();4];
static mut PAGE_SCALE:f32=0.0;static mut PAGE_ENGINE_READY:bool=false;
static mut PAGE_OFFSET:i32=0;static mut PAGE_CONTENT:i32=0;
#[repr(C)]struct PageScroll{size:u32,mask:u32,min:i32,max:i32,page:u32,pos:i32,track:i32}
#[link(name="user32")]unsafe extern "system"{fn SetScrollInfo(h:Obj,bar:i32,info:*const PageScroll,repaint:i32)->i32;fn GetScrollInfo(h:Obj,bar:i32,info:*mut PageScroll)->i32;fn GetWindowRect(h:Obj,r:*mut crate::webview::Rect)->i32;fn RedrawWindow(h:Obj,r:*const crate::Rect,rgn:Obj,flags:u32)->i32;fn ScrollWindowEx(h:Obj,dx:i32,dy:i32,r:*const crate::Rect,clip:*const crate::Rect,rgn:Obj,out:*mut crate::Rect,flags:u32)->i32;}
pub unsafe fn page_snapshot()->String{unsafe{{let (tab,offset,content)=(PAGE_TAB,PAGE_OFFSET,PAGE_CONTENT);format!("open={};visible={};tab={tab};offset={offset};content={content}\n",page_open(),visible())}}}
unsafe fn glide_to(offset:i32){unsafe{let _t=crate::vsync::timed("scroll-ext");if crate::motion::gliding(crate::motion::SCROLL_EXTENSIONS){crate::ui::keep_pictures(true);}put_page(offset);}}
unsafe fn scroll_page(offset:i32){unsafe{crate::motion::glide_stop(crate::motion::SCROLL_EXTENSIONS);put_page(offset);}}
// Everything on this page moves with it, so Windows moves the finished pixels and controls together and only the strip that comes into view is
// drawn; laying the whole page out again at each step took 147 ms at 200 %.
unsafe fn put_page(offset:i32){unsafe{
    let mut r=crate::Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(DIALOG,&mut r);let to=offset.clamp(0,(PAGE_CONTENT-r.bottom).max(0));let by=PAGE_OFFSET-to;if by==0{return;}PAGE_OFFSET=to;
    let info=PageScroll{size:std::mem::size_of::<PageScroll>() as u32,mask:4,min:0,max:0,page:0,pos:to,track:0};SetScrollInfo(DIALOG,1,&info,1);
    ScrollWindowEx(DIALOG,0,by,null(),null(),null_mut(),null_mut(),7);RedrawWindow(DIALOG,null(),null_mut(),0x0180); // SW_SCROLLCHILDREN|SW_INVALIDATE|SW_ERASE; RDW_UPDATENOW|RDW_ALLCHILDREN
}}
unsafe fn ensure_page_focus(){unsafe{
    let focus=crate::GetFocus();if crate::internal_pages::IsChild(DIALOG,focus)==0{return;}let mut bounds=crate::webview::Rect{left:0,top:0,right:0,bottom:0};GetWindowRect(DIALOG,&mut bounds);let mut r=bounds;GetWindowRect(focus,&mut r);
    if r.top<bounds.top{scroll_page(PAGE_OFFSET+r.top-bounds.top);}else if r.bottom>bounds.bottom{scroll_page(PAGE_OFFSET+r.bottom-bounds.bottom);}
}}
pub fn glyph(tab:u64)->Option<&'static str>{unsafe{(page_open()&&PAGE_TAB==tab).then_some("\u{EA86}")}}
pub fn visible()->bool{unsafe{page_open()&&crate::tab_index(PAGE_TAB)==Some(app().active)}}
pub unsafe fn hide(){unsafe{if page_open(){if crate::GetForegroundWindow()==app().main&&crate::internal_pages::IsChild(DIALOG,crate::GetFocus())!=0{crate::SetFocus(app().edit);}crate::ShowWindow(DIALOG,0);}}}
pub unsafe fn close(){unsafe{if let Some(i)=crate::tab_index(PAGE_TAB).filter(|_|page_open()){crate::close_tab(i);}}}
pub unsafe fn detach_tab(tab:u64){unsafe{if PAGE_TAB==tab{detach();}}}
pub unsafe fn detach(){unsafe{
    let window=std::mem::replace(&mut *(&raw mut DIALOG),null_mut());PAGE_TAB=0;
    if !window.is_null(){crate::DestroyWindow(window);}
    *(&raw mut PAGE_ROWS) = Vec::new();
    for f in std::mem::replace(&mut *(&raw mut PAGE_FONTS),[null_mut();4]){if !f.is_null(){crate::DeleteObject(f);}}
    if !BRUSH.is_null(){crate::DeleteObject(BRUSH);BRUSH=null_mut();}PAGE_SCALE=0.0;PAGE_OFFSET=0;PAGE_CONTENT=0;PAGE_ENGINE_READY=false;
    if !PANEL_BRUSH.is_null(){crate::DeleteObject(PANEL_BRUSH);PANEL_BRUSH=null_mut();}
}}
pub unsafe fn focus_page(){unsafe{if visible()&&crate::GetForegroundWindow()==app().main{crate::SetFocus(if app().preferences.private{DIALOG}else{GetDlgItem(DIALOG,PAGE_SEARCH)});}}}
pub unsafe fn dialog_message(msg:&mut Msg)->bool{unsafe{
    if !visible(){return false;}let m=&*(msg as *const crate::Msg);
    if m.hwnd!=DIALOG&&crate::internal_pages::IsChild(DIALOG,m.hwnd)==0{return false;}
    if m.message==0x100&&m.wparam==0x46&&crate::GetKeyState(0x11)<0&&crate::GetKeyState(0x10)>=0&&!crate::typed_with_altgr(true)&&!app().preferences.private{let s=GetDlgItem(DIALOG,PAGE_SEARCH);crate::SetFocus(s);crate::SendMessageW(s,0xB1,0,-1);return true;} // Ctrl+F: search extensions
    if (m.message==0x100||m.message==0x104)&&(crate::GetKeyState(0x11)<0||m.message==0x104||m.wparam==0x74||m.wparam==0x7B){if crate::shortcut(m.wparam as u32,crate::GetKeyState(0x11)<0,crate::GetKeyState(0x10)<0,m.message==0x104){return true;}}
    if m.message == 0x100 && m.wparam == 0x20 && m.hwnd == GetDlgItem(DIALOG, 951) && crate::GetKeyState(0x11) >= 0 {
        if m.lparam & (1 << 30) == 0 { toggle_selected(); }
        return true;
    }
    if m.message == 0x100 && m.wparam == 0x28 && m.hwnd == GetDlgItem(DIALOG, PAGE_SEARCH)
        && !(&*(&raw const PAGE_ROWS)).is_empty()
    {
        crate::SetFocus(GetDlgItem(DIALOG, 951));
        return true;
    }
    let focused=crate::GetFocus();let handled=IsDialogMessageW(DIALOG,msg)!=0;if handled&&crate::GetFocus()!=focused{ensure_page_focus();}handled
}}
pub unsafe fn show(){unsafe{
    if let Some(i)=crate::tab_index(PAGE_TAB).filter(|_|page_open()){crate::select(i);refresh_dialog();return;}
    if review_open()||crate::palette::open()||crate::kumo::editing()||crate::privacydata::open()||crate::media::open()||crate::translator::dialog_open()||crate::importer::dialog_open(){return;}
    if !app().preferences.private&&app().tabs.iter().all(|t|t.core.is_null()){if let Some(i)=app().tabs.iter().position(|t|t.home&&!t.internal){crate::wake(i);}}
    crate::settings::hide();crate::library::hide();crate::reader::hide();crate::permissions::finish(false);crate::navigation::dismiss();
    crate::fullscreen::end_page_unless(0);if app().active<app().tabs.len(){crate::set_visible(app().active,false);}
    app().next+=1;PAGE_TAB=app().next;let mut tab=crate::Tab::new(PAGE_TAB,None);tab.internal=true;tab.title="Extensions".into();tab.url="raijin://extensions".into();app().tabs.push(tab);app().active=app().tabs.len()-1;
    let template=template();let window=CreateDialogIndirectParamW(crate::GetModuleHandleW(null()),template.as_ptr(),app().main,proc_,0);
    if window.is_null(){let i=app().active;detach();crate::close_tab(i);return;}DIALOG=window;
    retheme();refresh_dialog();crate::layout();crate::SetWindowTextW(app().edit,wide("raijin://extensions").as_ptr());crate::update_title();crate::tabs::reveal(app().active);focus_page();
}}
pub unsafe fn retheme(){unsafe{
    if !page_open(){return;}if !BRUSH.is_null(){crate::DeleteObject(BRUSH);}BRUSH=crate::CreateSolidBrush(crate::theme::app_bg());
    if !PANEL_BRUSH.is_null(){crate::DeleteObject(PANEL_BRUSH);}
    PANEL_BRUSH=crate::CreateSolidBrush(crate::theme::surface());
    let scale=app().scale.max(0.5);let old=PAGE_FONTS;
    let font=|size:f32,weight|crate::CreateFontW(-(size*scale) as i32,0,0,0,weight,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());
    PAGE_FONTS=[font(32.0,600),font(13.0,400),font(15.0,600),font(14.0,400)];PAGE_SCALE=scale;
    for id in [951,952,953,954,955,956,957,958,959,960,963,964,965,967,968,969,970,971,972,973,974,975,PAGE_SEARCH,SUBTITLE,2] {
        let font = match id { 967 => 0, 973 | 975 => 2, _ => 1 };
        crate::SendMessageW(GetDlgItem(DIALOG,id),0x30,PAGE_FONTS[font] as usize,1);
    }
    for i in 0..crate::library::RAIL.len() { crate::SendMessageW(GetDlgItem(DIALOG, RAIL_BASE + i as i32), 0x30, PAGE_FONTS[3] as usize, 1); } // the shared side menu, as on the Library pages
    for f in old{if !f.is_null(){crate::DeleteObject(f);}}
    crate::settings::set_theme(DIALOG,if crate::theme::dark(){"DarkMode_Explorer"}else{"Explorer"});
    crate::settings::set_theme(GetDlgItem(DIALOG,951),if crate::theme::dark(){"DarkMode_Explorer"}else{"Explorer"});
    crate::SendMessageW(GetDlgItem(DIALOG,951),0x1A0,0,crate::px(EXTENSION_ROW_HEIGHT) as isize); // LB_SETITEMHEIGHT
    crate::InvalidateRect(DIALOG,null(),1);
}}
pub unsafe fn resize(){unsafe{
    if !page_open(){return;}if !visible(){hide();return;}if PAGE_SCALE!=app().scale.max(0.5){retheme();}if PAGE_ENGINE_READY!=app().tabs.iter().any(|t|!t.core.is_null()){refresh_dialog();}
    let r=crate::page_rect();crate::MoveWindow(DIALOG,r.left+crate::px(23.0),r.top+crate::px(17.0),(r.right-r.left-crate::px(46.0)).max(1),(r.bottom-r.top-crate::px(34.0)).max(1),1);layout_page();crate::ShowWindow(DIALOG,1);
}}
unsafe fn layout_page() {
    unsafe {
        if !page_open() { return; }
        let mut rect = crate::Rect { left:0, top:0, right:0, bottom:0 };
        crate::GetClientRect(DIALOG, &mut rect);
        let px = crate::px;
        let rail = crate::library::rail_width(rect.right);
        let ox = if rail > 0 { rail + px(36.0) } else { 0 };
        let width = (rect.right - ox - if rail > 0 { px(36.0) } else { 0 }).max(1);
        let place = |id, x: i32, y: i32, w: i32, height: i32| {
            crate::MoveWindow(GetDlgItem(DIALOG,id), x+ox, y-PAGE_OFFSET, w.max(1), height.max(1), 1);
        };
        for i in 0..crate::library::RAIL.len() {
            let h = GetDlgItem(DIALOG, RAIL_BASE + i as i32);
            crate::ShowWindow(h, i32::from(rail > 0));
            crate::MoveWindow(h, px(12.0), px(44.0) + px(44.0) * i as i32 + if i >= 4 { px(40.0) } else { 0 } - PAGE_OFFSET, (rail - px(24.0)).max(1), px(40.0), 1);
        }
        let private = app().preferences.private;
        let tools: [(i32, f32); 3] = [(970,148.0),(971,143.0),(953,170.0)];
        let tools_width = tools.iter().map(|t| px(t.1)).sum::<i32>() + px(16.0);
        let tools_top = !private && width >= tools_width + px(260.0);
        place(967, 0, px(8.0), if tools_top { width - tools_width - px(8.0) } else { width }, px(46.0));
        place(SUBTITLE, 0, px(54.0), width, px(24.0));
        let search_width = if width < px(560.0) { width } else { (width * 66 / 100).clamp(px(360.0), px(760.0)).min(width) };
        let search = crate::ui::Rect { left: 0, top: px(84.0), right: search_width, bottom: px(128.0) };
        place(PAGE_SEARCH, px(44.0), search.top + px(11.0), search_width - px(44.0) - px(72.0), px(22.0));
        if tools_top { let mut x = width; for &(id, dip) in tools.iter().rev() { x -= px(dip); place(id, x, px(10.0), px(dip), px(36.0)); x -= px(8.0); } }
        let top = if private { px(84.0) } else { search.bottom + px(16.0) };
        let card = crate::ui::Rect { left: 0, top, right: width, bottom: top + px(80.0) };
        GEOMETRY = (rail, ox, crate::ui::Rect { left: search.left, top: search.top, right: search.right, bottom: search.bottom }, crate::ui::Rect { left: card.left, top: card.top, right: card.right, bottom: card.bottom }, !private);
        let details_width = px(146.0);
        let detail_x = (width-details_width-px(18.0)).max(px(10.0));
        place(973, px(66.0), card.top+px(16.0), (detail_x-px(74.0)).max(1), px(20.0));
        place(974, px(66.0), card.top+px(40.0), (detail_x-px(74.0)).max(1), px(24.0));
        place(969, detail_x, card.top+px(22.0), details_width.min(width-detail_x), px(36.0));

        let note = if private {
            "Native ad blocking and website darkening work in private windows. Installed extensions and their updates remain in the normal profile."
        } else {
            "Install only from publishers you trust. Compatibility varies by extension. Reload websites after changing an extension."
        };
        let dc = crate::CreateCompatibleDC(null_mut());
        let old = crate::SelectObject(dc,PAGE_FONTS[1]);
        let text_height = |text: &[u16]| {
            let mut r = crate::Rect { left:0, top:0, right:width, bottom:0 };
            crate::DrawTextW(dc, text.as_ptr(), -1, &mut r, 0xC10);
            r.bottom.max(px(16.0))
        };
        let nh = text_height(&wide(note))+px(5.0);
        place(958, 0, card.bottom+px(10.0), width, nh);
        let mut y = card.bottom+px(17.0)+nh;
        let installed = [953,954,955,956,957,959,960,963,964,970,971,972,975,PAGE_SEARCH,2];
        for id in installed { crate::ShowWindow(GetDlgItem(DIALOG,id), i32::from(!private)); }
        let place_text = |id, y| {
            let item = GetDlgItem(DIALOG, id);
            let length = crate::GetWindowTextLengthW(item).max(0) as usize;
            if private || length == 0 {
                crate::ShowWindow(item, 0);
                return y;
            }
            let mut text = vec![0; length + 1];
            crate::GetWindowTextW(item, text.as_mut_ptr(), text.len() as i32);
            let height = text_height(&text);
            place(id, 0, y, width, height);
            crate::ShowWindow(item, 5);
            y + height + px(8.0)
        };
        if !private {
            let buttons = |items: &[(i32,f32)], start| {
                let mut x = 0;
                let mut y = start;
                for &(id, dip) in items {
                    let w = px(dip).min(width);
                    if x+w > width { x = 0; y += px(44.0); }
                    place(id, x, y, w, px(36.0));
                    x += w+px(8.0);
                }
                y+px(44.0)
            };
            if !tools_top { y = buttons(&tools, y); }
            place(975, 0, y, width, px(23.0));
            y += px(31.0);
            let count = (&*(&raw const PAGE_ROWS)).len();
            crate::ShowWindow(GetDlgItem(DIALOG, 951), i32::from(count > 0));
            if count > 0 {
                let list_h = px(EXTENSION_ROW_HEIGHT)*count.min(6) as i32;
                place(951, 0, y, width, list_h);
                place(954, 0, y, 1, 1); // The row's own switch shows the state; this checkbox stays for keys and screen readers
                y += list_h+px(10.0);
                y = buttons(&[(972,186.0),(956,110.0),(957,118.0),(955,90.0)], y);
            }
            for id in [954,955,956,957,972] {
                crate::ShowWindow(GetDlgItem(DIALOG,id), i32::from(count > 0));
            }
            crate::ShowWindow(GetDlgItem(DIALOG,2), 0); // the page's Close: pages close like any tab (Esc still works)
            y = place_text(965, y);
            y = place_text(952, y);
            place(959,0,y,width,px(30.0));
            y += px(34.0);
            y = buttons(&[(960,137.0),(963,132.0),(964,129.0)],y);
        }
        if private { for id in [951, 952, 965] { crate::ShowWindow(GetDlgItem(DIALOG, id), 0); } }
        crate::SelectObject(dc, old);
        crate::DeleteDC(dc);
        PAGE_CONTENT = y+px(8.0);
        let old = PAGE_OFFSET;
        PAGE_OFFSET = PAGE_OFFSET.clamp(0,(PAGE_CONTENT-rect.bottom).max(0));
        let info = PageScroll { size:std::mem::size_of::<PageScroll>() as u32, mask:7, min:0, max:PAGE_CONTENT-1, page:rect.bottom.max(1) as u32, pos:PAGE_OFFSET, track:0 };
        SetScrollInfo(DIALOG,1,&info,1);
        if old != PAGE_OFFSET { layout_page(); }
    }
}
#[repr(C)]struct PageDraw{ctl:u32,id:u32,item:u32,action:u32,state:u32,window:Obj,dc:Obj,rect:crate::webview::Rect,data:usize}
unsafe fn draw_extension(d:&PageDraw){unsafe{
    if d.id!=951||d.item==u32::MAX{return;}
    let Some(row)=(&*(&raw const PAGE_ROWS)).get(d.item as usize)else{return;};
    let e = &row.extension;
    let px=crate::px;crate::FillRect(d.dc,&d.rect,BRUSH);
    let count=(&*(&raw const PAGE_ROWS)).len();let (first,last)=(d.item==0,d.item as usize+1>=count);
    let card=crate::ui::Rect{left:d.rect.left,top:d.rect.top,right:d.rect.right-px(2.0),bottom:d.rect.bottom};
    // One rounded card for all rows: each row paints its slice of it.
    let saved=crate::SaveDC(d.dc);
    if saved!=0{
        crate::IntersectClipRect(d.dc,card.left,card.top,card.right,card.bottom);
        let panel=crate::ui::Rect{top:if first{card.top}else{card.top-px(20.0)},bottom:if last{card.bottom-1}else{card.bottom+px(20.0)},right:card.right-1,..card};
        crate::ui::round_rect(d.dc,&panel,14.0*app().scale,Some(crate::theme::surface()),Some((crate::theme::line(),1.0)));
        if d.state&1!=0{
            let inner=crate::ui::Rect{left:card.left+1,top:if first{card.top+1}else{card.top-px(16.0)},right:card.right-2,bottom:if last{card.bottom-2}else{card.bottom+px(16.0)}};
            crate::ui::round_rect(d.dc,&inner,13.0*app().scale,Some(crate::theme::selected()),None);
            if d.state&0x10!=0{crate::ui::lines(d.dc,&[(card.left as f32+1.5,(card.top+px(12.0)) as f32),(card.left as f32+1.5,(card.bottom-px(12.0)) as f32)],crate::theme::accent(),3.0*app().scale);}
        }
        if !first{crate::ui::lines(d.dc,&[((card.left+px(18.0)) as f32,card.top as f32+0.5),((card.right-px(18.0)) as f32,card.top as f32+0.5)],crate::theme::line(),1.0);}
        crate::RestoreDC(d.dc,saved);
    }
    crate::SetBkMode(d.dc,1);
    // A steady coloured letter tile from the extension's name (no icon files are read for the list).
    let size=px(36.0);let tile=crate::ui::Rect{left:card.left+px(16.0),top:(card.top+card.bottom-size)/2,right:card.left+px(16.0)+size,bottom:(card.top+card.bottom-size)/2+size};
    crate::ui::round_rect(d.dc,&tile,9.0*app().scale,Some(crate::library::site_color(&e.name)),None);
    let letter=e.name.chars().find(|c|c.is_alphanumeric()).map_or("?".to_string(),|c|c.to_uppercase().to_string());
    let old_tile=crate::SelectObject(d.dc,crate::ui::cached_font(px(15.0),700,"Segoe UI"));crate::SetTextColor(d.dc,0xFFFFFF);
    let mut tr=crate::Rect{left:tile.left,top:tile.top,right:tile.right,bottom:tile.bottom};crate::DrawTextW(d.dc,wide(&letter).as_ptr(),-1,&mut tr,0x25);crate::SelectObject(d.dc,old_tile);
    let mut text=crate::Rect{left:card.left+px(66.0),top:(card.top+card.bottom)/2-px(20.0),right:card.right-px(EXTENSION_SWITCH_WIDTH+8.0),bottom:card.bottom};
    let old=crate::SelectObject(d.dc,PAGE_FONTS[2]);
    crate::SetTextColor(d.dc,crate::theme::text());
    crate::DrawTextW(d.dc,wide(&e.name).as_ptr(),-1,&mut text,0x8820);
    crate::SelectObject(d.dc,PAGE_FONTS[1]);
    text.top+=px(21.0);
    crate::SetTextColor(d.dc,crate::theme::muted());
    crate::DrawTextW(d.dc,wide(row.source).as_ptr(),-1,&mut text,0x8820);
    let switch_left = card.right-px(EXTENSION_SWITCH_WIDTH-2.0);
    crate::ui::toggle(d.dc, switch_left, (card.top+card.bottom-px(22.0))/2, app().scale, e.enabled, PAGE_ENGINE_READY);
    let mut state = crate::Rect{left:switch_left+px(46.0),top:card.top,right:card.right,bottom:card.bottom};
    crate::SetTextColor(d.dc, if PAGE_ENGINE_READY { crate::theme::text() } else { crate::theme::muted() });
    crate::DrawTextW(d.dc, wide(if e.enabled { "On" } else { "Off" }).as_ptr(), -1, &mut state, 0x24);
    crate::SelectObject(d.dc,old);
}}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { DIALOG = dialog;crate::ui::bare_edit(GetDlgItem(dialog, PAGE_SEARCH));crate::ui::style(dialog);
                for (i, (_, label, glyph)) in crate::library::RAIL.iter().enumerate() {
                    let b = crate::CreateWindowExW(0, wide("BUTTON").as_ptr(), wide(label).as_ptr(), 0x5001_0002, 0, 0, 1, 1, dialog, (RAIL_BASE + i as i32) as usize as Obj, crate::GetModuleHandleW(null()), null_mut());
                    if !b.is_null() { crate::ui::style_page_link(b, wide(glyph)[0]); crate::SendMessageW(b, 0xF1, usize::from(*label == "Extensions"), 0); }
                } crate::ui::style_switch_with_state(GetDlgItem(dialog, 954));
                let search = GetDlgItem(dialog, PAGE_SEARCH);
                crate::ui::readable_cue(search);
                crate::SendMessageW(search, 0x1501, 1, wide("Search extensions").as_ptr() as isize);
                SetWindowSubclass(GetDlgItem(dialog, 951), extension_list, 1, 0);
                if app().preferences.private { status("Extensions are available only in a normal Raijin window."); } else { status(""); list(); } refresh_dialog(); 1 }
            0x0010=>{close();1}
            0x0005=>{layout_page();1}
            0x020A=>{let d=((w>>16)&0xffff) as i16 as i32;let mut r=crate::Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(DIALOG,&mut r);crate::motion::glide(crate::motion::SCROLL_EXTENSIONS,PAGE_OFFSET,-d*crate::px(48.0)/120,PAGE_CONTENT-r.bottom,d%120==0,glide_to);1}
            0x0115=>{let mut i=PageScroll{size:std::mem::size_of::<PageScroll>() as u32,mask:0x10,min:0,max:0,page:0,pos:0,track:0};GetScrollInfo(dialog,1,&mut i);let next=match w&0xffff{0=>PAGE_OFFSET-crate::px(40.0),1=>PAGE_OFFSET+crate::px(40.0),2=>PAGE_OFFSET-crate::px(300.0),3=>PAGE_OFFSET+crate::px(300.0),4|5=>i.track,6=>0,7=>PAGE_CONTENT,_=>PAGE_OFFSET};scroll_page(next);1}
            0x002C=>{let m=_l as *mut u32;if !m.is_null()&&*m.add(1)==951{*m.add(4)=crate::px(EXTENSION_ROW_HEIGHT) as u32;return 1;}0}
            0x002B=>{draw_extension(&*(_l as *const PageDraw));1}
            0x0014=>{
                if BRUSH.is_null(){BRUSH=crate::CreateSolidBrush(crate::theme::app_bg());}
                let mut r=crate::Rect{left:0,top:0,right:0,bottom:0};
                crate::GetClientRect(dialog,&mut r);crate::FillRect(w as Obj,&r,BRUSH);
                let dc=w as Obj;let px=crate::px;let scale=app().scale;
                let (rail,ox,search,card,searching)=&*(&raw const GEOMETRY);let (rail,ox,searching)=(*rail,*ox,*searching);
                if rail>0{crate::library::paint_rail(dc,rail,r.bottom,PAGE_OFFSET,crate::ui::cached_font(px(12.0),600,"Segoe UI"));}
                let at=|x:&crate::ui::Rect|crate::ui::Rect{left:x.left+ox,right:x.right+ox,top:x.top-PAGE_OFFSET,bottom:x.bottom-PAGE_OFFSET};
                crate::SetBkMode(dc,1);
                if searching{ // The search box: frame, glyph and the shortcut hint around the borderless edit
                    let s=at(search);let focused=crate::GetFocus()==GetDlgItem(dialog,PAGE_SEARCH);
                    crate::ui::round_rect(dc,&s,12.0*scale,Some(crate::theme::surface()),Some((if focused{crate::theme::accent()}else{crate::theme::line()},1.0)));
                    crate::SetTextColor(dc,crate::theme::muted());
                    let old=crate::SelectObject(dc,crate::ui::cached_font(px(16.0),400,"Segoe Fluent Icons"));
                    let mut g=crate::Rect{left:s.left+px(14.0),top:s.top,right:s.left+px(36.0),bottom:s.bottom};crate::DrawTextW(dc,wide("\u{E721}").as_ptr(),-1,&mut g,0x25);
                    crate::SelectObject(dc,crate::ui::cached_font(px(12.0),400,"Segoe UI"));
                    let key=crate::ui::Rect{left:s.right-px(60.0),top:s.top+px(12.0),right:s.right-px(12.0),bottom:s.bottom-px(12.0)};
                    crate::ui::round_rect(dc,&key,5.0*scale,None,Some((crate::theme::line(),1.0)));
                    let mut k=crate::Rect{left:key.left,top:key.top,right:key.right,bottom:key.bottom};crate::DrawTextW(dc,wide("Ctrl F").as_ptr(),-1,&mut k,0x25);
                    crate::SelectObject(dc,old);
                }
                let c=at(card); // Raijin no Tate: a card with the shield tile
                crate::ui::round_rect(dc,&c,14.0*scale,Some(crate::theme::surface()),Some((crate::theme::line(),1.0)));
                let size=px(36.0);let tile=crate::ui::Rect{left:c.left+px(16.0),top:(c.top+c.bottom-size)/2,right:c.left+px(16.0)+size,bottom:(c.top+c.bottom-size)/2+size};
                crate::ui::round_rect(dc,&tile,9.0*scale,Some(crate::internal_pages::tint()),None);
                let old=crate::SelectObject(dc,crate::ui::cached_font(px(17.0),400,"Segoe Fluent Icons"));crate::SetTextColor(dc,crate::theme::accent());
                let mut g=crate::Rect{left:tile.left,top:tile.top,right:tile.right,bottom:tile.bottom};crate::DrawTextW(dc,wide("\u{EA18}").as_ptr(),-1,&mut g,0x25);crate::SelectObject(dc,old);
                1
            }
            0x0133 | 0x0136 | 0x0138 | 0x0135 | 0x0134 => {
                if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::app_bg()); }
                let on_card=[969,973,974,PAGE_SEARCH].into_iter().any(|id|GetDlgItem(dialog,id)==_l as Obj);
                let muted=[958,965,974,SUBTITLE].into_iter().any(|id|GetDlgItem(dialog,id)==_l as Obj);
                crate::SetTextColor(w as Obj,if muted {crate::theme::muted()} else {crate::theme::text()});
                crate::SetBkColor(w as Obj,if on_card {crate::theme::surface()}else{crate::theme::app_bg()});
                if on_card && !PANEL_BRUSH.is_null() {PANEL_BRUSH as isize}else{BRUSH as isize}
            }
            0x0111 if w>>16==0&&(RAIL_BASE..RAIL_BASE+crate::library::RAIL.len() as i32).contains(&((w&0xffff) as i32)) => { // the shared side menu
                let i=((w&0xffff) as i32-RAIL_BASE) as usize;crate::SendMessageW(GetDlgItem(dialog,(w&0xffff) as i32),0xF1,usize::from(i==5),0);
                if i!=5{crate::library::rail_open(i);}1
            }
            0x0111 if (w&0xffff) as i32==PAGE_SEARCH&&matches!(w>>16,0x100|0x200) => {crate::InvalidateRect(dialog,null(),0);0} // the search frame follows focus
            0x0111 => {
                if !visible(){return 1;}
                if app().preferences.private&&!matches!(w&0xffff,2|969){return 1;}
                if !PAGE_ENGINE_READY&&!matches!((w&0xffff) as i32,2|959|969|PAGE_SEARCH){return 1;}
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (951, 1) => update_selected_controls(&load_index(), false),
                    (PAGE_SEARCH, 0x0300) => refresh_dialog(),
                    (953, 0) => if let Some(f) = pick_folder() { install(&f, false); },
                    (954, 0) => toggle_selected(),
                    (955, 0) => if let Some(l) = selected() && crate::MessageBoxW(dialog, wide(&format!("Remove {}?", l.name)).as_ptr(), wide("Remove extension").as_ptr(), 0x24 | 0x100) == 6 { remove(&l.id); },
                    (956, 0) => if let Some(l) = selected() { open_page(&l.id, false); },
                    (957, 0) => if let Some(l) = selected() { open_page(&l.id, true); },
                    (972, 0) => show_compatibility(),
                    (959, 0) => { let on = crate::SendMessageW(GetDlgItem(dialog, 959), 0x00F0, 0, 0) == 1; match crate::extupdates::set_auto(on) { Ok(()) => status(if on { "Automatic Store update checks are on." } else { "Automatic Store update checks are paused." }), Err(e) => status(e) } }
                    (960, 0) => crate::extupdates::check(true),
                    (963, 0) => if let Some(l) = selected() { crate::extupdates::review(&l.id); refresh_dialog(); },
                    (964, 0) => if let Some(l) = selected() { crate::extupdates::discard(&l.id); refresh_dialog(); },
                    (969,0)=>crate::settings::show_privacy(),
                    (970,0)=>crate::new_tab(Some("https://chromewebstore.google.com/".into())),
                    (971,0)=>crate::new_tab(Some("https://microsoftedge.microsoft.com/addons/".into())),
                    (2, _) => close(),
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
    const B: u32 = 0x50010000;
    let mut v = Vec::new();
    long(&mut v, 0x40200440); long(&mut v, 0x10000); // Not WS_VISIBLE: shown once themed and arranged (a visible template flashed unthemed, stacked controls)
    v.extend([0, 0, 0, 320, 268, 0, 0]); v.extend(wide("Extensions")); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v,0x50000080,0,[0,0,10,10],967,0x82,"Extensions");
    item(&mut v,0x50000080,0,[0,0,10,10],973,0x82,"Raijin Bolt");
    item(&mut v,0x50000080,0,[0,0,10,10],974,0x82,"Ad and tracker blocking");
    item(&mut v,0x50000080,0,[0,0,10,10],975,0x82,"Installed extensions");
    item(&mut v,0x50000080,0,[0,0,10,10],SUBTITLE as u16,0x82,"");
    item(&mut v,B,0,[0,0,10,10],969,0x80,"Protection settings");
    item(&mut v,B,0,[0,0,10,10],970,0x80,"Chrome Web Store \u{2197}");item(&mut v,B,0,[0,0,10,10],971,0x80,"Edge Add-ons \u{2197}");
    item(&mut v, 0x50000000, 0, [10, 8, 300, 18], 958, 0x82, if app().preferences.private {
        "Native ad blocking and website darkening work in private windows. Installed extensions and their updates remain in the normal profile."
    } else {
        "Install only from publishers you trust. Compatibility varies by extension. Reload websites after changing an extension."
    });
    item(&mut v, 0x50010080, 0, [0,0,10,10], PAGE_SEARCH as u16, 0x81, ""); // borderless: the page paints its search frame
    item(&mut v, 0x50210151, 0, [10, 30, 300, 100], 951, 0x83, "");
    item(&mut v, 0x50000000, 0, [10, 134, 300, 26], 952, 0x82, "");
    item(&mut v, B, 0, [10, 164, 96, 16], 953, 0x80, "Add unpacked folder\u{2026}");
    // BS_CHECKBOX: the engine's confirmed state sets the check mark; activation only requests a change.
    item(&mut v, B | 2, 0, [110, 164, 50, 16], 954, 0x80, "Enable selected extension");
    item(&mut v, B, 0, [164, 164, 50, 16], 955, 0x80, "Remove");
    item(&mut v, B, 0, [10, 186, 70, 16], 956, 0x80, "Open popup");
    item(&mut v, B, 0, [84, 186, 70, 16], 957, 0x80, "Open options");
    item(&mut v, B, 0, [0, 0, 10, 10], 972, 0x80, "Permissions and details");
    item(&mut v, 0x50000000, 0, [10, 208, 300, 14], 965, 0x82, "");
    item(&mut v, 0x50010003, 0, [10, 226, 140, 14], 959, 0x80, "Update Store extensions automatically"); // BS_AUTOCHECKBOX
    item(&mut v, B, 0, [154, 225, 80, 16], 960, 0x80, "Check for updates");
    item(&mut v, B, 0, [10, 246, 70, 16], 963, 0x80, "Review update\u{2026}");
    item(&mut v, B, 0, [84, 246, 70, 16], 964, 0x80, "Discard update");
    item(&mut v, B, 0, [250, 246, 60, 16], 2, 0x80, "Close");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn add_flyout_words_permissions_as_edge_does() {
        let m = |s: &str| crate::json::parse_limited(s, 65536, 16).unwrap();
        let all = permission_lines(&m(r#"{"manifest_version":3,"name":"A","version":"1","permissions":["storage","tabs","notifications","clipboardWrite"],"host_permissions":["<all_urls>"]}"#));
        assert_eq!(all, ["Read and change all your data on all websites", "Read your browsing history", "Display notifications", "Modify data you copy and paste"]);
        let some = permission_lines(&m(r#"{"manifest_version":3,"name":"B","version":"1","permissions":["history","tabs"],"content_scripts":[{"matches":["https://*.example.com/*","https://b.test/x"],"js":["c.js"]}]}"#));
        assert_eq!(some, ["Read and change your data on b.test, example.com", "Read and change your browsing history"]);
        // Every website with a path, a port or only a top-level domain is still every website.
        for pattern in ["https://*/video*", "*://*/*.pdf", "http://*:80/*", "*://*.com/*"] {
            let lines = permission_lines(&m(&format!(r#"{{"manifest_version":3,"name":"D","version":"1","content_scripts":[{{"matches":["{pattern}"],"js":["c.js"]}}]}}"#)));
            assert_eq!(lines, ["Read and change all your data on all websites"], "{pattern}");
        }
        assert!(permission_lines(&m(r#"{"manifest_version":3,"name":"C","version":"1","permissions":["storage","alarms","activeTab"]}"#)).is_empty());
        let r = add_review(&m(r#"{"manifest_version":3,"name":"Dark Reader","version":"1","permissions":["storage"]}"#));
        assert_eq!(r.name, "Dark Reader"); assert!(add_body(&r, "").contains("doesn't need any special permissions")); assert!(r.details.contains("\u{2022} storage"));
        // The flyout declares heading, body, Details, Add extension and Cancel; Cancel is the default push button.
        let words: Vec<u16> = crate::dialogs::flyout_template("Add extension", "Add \u{201C}X\u{201D} to Raijin?", "It can:", 3, "\u{EA86}", true, &[(963, "Details")], &[(962, "&Add extension"), (2, "Cancel")], 2, ADD_WIDTH).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 7); // icon, heading, body, Details, Add extension, Cancel, close
    }
    #[test] fn localized_names_come_from_the_package_locales() {
        let m = |s: &str| crate::json::parse_limited(s, 65536, 16).unwrap();
        let dir = std::env::temp_dir().join(format!("raijin-l10n-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("_locales").join("en")).unwrap();
        std::fs::write(dir.join("_locales").join("en").join("messages.json"), r#"{"extName":{"message":"uBlock Origin Lite"}}"#).unwrap();
        let r = add_review_at(&m(r#"{"manifest_version":3,"name":"__MSG_extName__","default_locale":"en","version":"1"}"#), &dir);
        assert_eq!(r.name, "uBlock Origin Lite"); assert!(r.details.contains("Install uBlock Origin Lite into Raijin?"));
        assert_eq!(add_review_at(&m(r#"{"manifest_version":3,"name":"__MSG_missing__","version":"1"}"#), &dir).name, "__MSG_missing__");
        assert_eq!(add_review_at(&m(r#"{"manifest_version":3,"name":"Plain","version":"1"}"#), &dir).name, "Plain");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test] fn install_review_is_a_flyout_with_cancel_as_default() {
        let words: Vec<u16> = crate::dialogs::flyout_template("Add theme to Raijin", "Add \u{201C}X\u{201D} to Raijin?", "Theme", 2, "\u{E790}", true, &[], &[(962, "&Add theme"), (2, "Cancel")], 2, ADD_WIDTH).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 6); // icon, heading, body, Add theme, Cancel, close mark
    }
    #[test] fn manifests_ids_and_pages_follow_chrome_and_wpf_rules() {
        let m = json::parse(r#"{"manifest_version":3,"name":"X","version":"1.0","key":"MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAj6P0ZcZ2Wd0ZeT5JmM3T1oP9y7sQf0b5lO2Yq4mK1v9jvFz2+3e2Yx6aJxQ5G5c0VfVQ9c2nX3m+Yq6x0a1c2H8w8V0p7Kq8uYy3w0H6YtW8s5JkQyF7l6m1r2zP0w4c6nB8e9T1a2b3c4d5e6f7g8h9i0j1k2l3m4n5o6p7q8r9s0t1u2v3w4x5y6z7A8B9C0D1E2F3G4H5I6J7K8L9M0N1O2P3Q4R5S6T7U8V9W0X1Y2Z3a4b5c6d7e8f9g0h1i2j3k4l5m6n7o8p9q0r1s2t3u4v5w6x7y8z9A0B1C2D3E4F5G6wIDAQAB","permissions":["storage"],"host_permissions":["https://*/*"],"options_ui":{"page":"opt.html"}}"#).unwrap();
        assert!(validate(&m).is_ok()); assert!(validate(&json::parse(r#"{"manifest_version":4,"name":"x","version":"1"}"#).unwrap()).is_err());
        let id = id_from_key(&m).unwrap().unwrap(); assert!(valid_id(&id));
        assert!(id_from_key(&json::parse(r#"{"key":"***"}"#).unwrap()).is_err());
        let r = review(&m); assert!(r.contains("\u{2022} storage") && r.contains("https://*/*") && r.contains("Manifest V3"));
        assert_eq!(declared_page(&m, true).as_deref(), Some("opt.html")); assert_eq!(declared_page(&m, false), None);
        let dir = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-ext-unit-{}", std::process::id())); std::fs::create_dir_all(dir.join("sub")).unwrap(); std::fs::write(dir.join("opt.html"), "x").unwrap();
        assert_eq!(page_url(&dir, &id, "opt.html?x=1").unwrap(), format!("chrome-extension://{id}/opt.html?x=1"));
        for bad in ["../opt.html", "sub/../opt.html", "C:/x", "opt.html%2e", "missing.html", "sub"] { assert!(page_url(&dir, &id, bad).is_none(), "{bad}"); }
        assert!(page_url(&dir, "notanid", "opt.html").is_none());
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(base64("TWFu").unwrap(), b"Man"); assert_eq!(base64("TWE=").unwrap(), b"Ma");
    }
}
