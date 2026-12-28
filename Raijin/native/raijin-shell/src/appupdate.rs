// Raijin's own updates, on the authenticated channel WPF Raijin.Update uses (GitHub isvex/Raijin, envelopes signed with the
// owner key pinned here: Ed25519, legacy P-256 also accepted). The native line has its own signed manifest
// (raijin-update.json, product RaijinNative, package Raijin-<v>-win-x64.zip, tag native-v<v>), so WPF and native never
// accept each other's packages. Every manifest field is checked (exact field set, product, channel, architecture,
// repository, tag, package name, updater level, size/digest bounds, a signed validity window) and an older sequence than
// one already accepted is refused (replay). Network: api.github.com and GitHub's download hosts only, no cookies or
// credentials. Checks: from Settings and automatically (a minute after start-up, then every six hours, pausable).
// An available update downloads in the background (bounded, SHA-256 and size checked against the signed manifest) and is
// installed when Raijin restarts or closes: a copy of this program in the data folder waits for every Raijin process of
// this folder to end, re-verifies signature and digest, unpacks into the folder, swaps the files with rollback, and keeps
// the new version only if it passes a start-up self-check. Profiles live outside the program folder and are never touched.
use crate::{app, json::{self, Value}, net};
use std::path::{Path, PathBuf};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const REPOSITORY: &str = "isvex/Raijin";
// Owner-controlled public trust anchor (same as WPF CommunityTrust.PublicSpkiBase64). No private material.
const PUBLIC_SPKI: &str = "MCowBQYDK2VwAyEAVDl+R5Y6aLTjT57E19R5eYMBygM02yIlzeXJmhahJaI=";
const PRODUCT: &str = "RaijinNative";
const MANIFEST_ASSET: &str = "raijin-update.json";
const UPDATER_LEVEL: i64 = 1;
use crate::update_swap::{self, EXE, plain_name};
pub const SELF_CHECK_OK: i32 = 82;
pub const TIMER: usize = 9;
const PERIOD_MS: u32 = 6 * 3600 * 1000;
const STATE: &str = "app-update.v1";

// `label`: the public name people see ("0.9.3.1"), from the release title; display only, never used for ordering or trust.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest { pub version: String, pub tag: String, pub sequence: i64, pub package: String, pub sha256: String, pub size: i64, pub envelope: Vec<u8>, pub label: String, pub min_windows: i64, pub min_engine: i64 }

// --- Versions, dates and the signed manifest ----------------------------------------------------------------------------
// Four numeric parts, each 0-65535, no leading zeros (WPF ReleaseProtocol.Version).
pub fn version(s: &str) -> Option<[u32; 4]> {
    let p: Vec<&str> = s.split('.').collect();
    if p.len() != 4 { return None; }
    let mut v = [0u32; 4];
    for (i, x) in p.iter().enumerate() { if x.is_empty() || x.len() > 5 || (x.len() > 1 && x.starts_with('0')) || !x.bytes().all(|b| b.is_ascii_digit()) { return None; } v[i] = x.parse().ok().filter(|n| *n <= 65535)?; }
    Some(v)
}
// Delivery (wire) identity: what updates compare (owner mapping 2026-11-03: published releases use 0.10.N.0).
pub fn installed() -> String { format!("{}.0", env!("CARGO_PKG_VERSION")) }
// Public label of this build (release-label.txt via build.rs, e.g. 0.9.3); development builds show their own number.
pub fn label() -> String { let l = env!("RAIJIN_DISPLAY_VERSION"); if l.is_empty() { display(&installed()) } else { l.into() } }
// "Raijin 0.9.3.1" (a release title) to "0.9.3.1": one to four numeric parts, nothing else.
pub fn title_label(title: &str) -> Option<String> {
    let v = title.strip_prefix("Raijin ")?;
    let parts: Vec<&str> = v.split('.').collect();
    ((2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()))).then(|| v.to_string())
}
fn named(m: &Manifest) -> String { if m.label.is_empty() { "A new version of Raijin".into() } else { format!("Raijin {}", m.label) } }
fn tag_of(v: &str) -> String { format!("native-v{v}") }
fn package_of(v: &str) -> String { format!("Raijin-{v}-win-x64.zip") }
// "2026-11-02T01:35:28.7438646+00:00" (or Z) to Unix seconds; only UTC offsets are accepted, as WPF.
pub fn utc_seconds(s: &str) -> Option<i64> {
    let (date, rest) = s.split_once('T')?;
    let time = rest.strip_suffix("+00:00").or_else(|| rest.strip_suffix('Z'))?;
    let d: Vec<i64> = date.split('-').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let (hms, frac) = time.split_once('.').unwrap_or((time, "0"));
    if !frac.bytes().all(|b| b.is_ascii_digit()) || frac.len() > 9 { return None; }
    let t: Vec<i64> = hms.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let ([y, m, day], [h, mi, sec]) = (<[i64; 3]>::try_from(d).ok()?, <[i64; 3]>::try_from(t).ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || h > 23 || mi > 59 || sec > 59 || !(1970..=9999).contains(&y) { return None; }
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) }; // days from civil (Howard Hinnant)
    let era = yy.div_euclid(400); let yoe = yy - era * 400; let doy = (153 * mm + 2) / 5 + day - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) * 86400 + h * 3600 + mi * 60 + sec)
}
pub fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
fn b64(s: &str) -> Option<Vec<u8>> { crate::extensions::base64_strict(s) }
fn get<'a>(o: &'a [(String, Value)], k: &str) -> Option<&'a Value> { o.iter().find(|(n, _)| n == k).map(|(_, v)| v) }
// An object with exactly these fields, each once.
fn exact<'a>(v: &'a Value, fields: &[&str]) -> Option<&'a [(String, Value)]> {
    let Value::Obj(o) = v else { return None };
    (o.len() == fields.len() && fields.iter().all(|f| o.iter().filter(|(k, _)| k == f).count() == 1)).then_some(o)
}
// The trusted key: pinned in the program; owned test runs may substitute a fixture key (never in a normal start).
pub fn trust() -> (String, Vec<u8>) {
    if cfg!(feature = "fault-injection") && net::loopback_tests() && let Ok(k) = std::env::var("RAIJIN_TEST_UPDATE_KEY") && let Some(spki) = b64(&k) { return (REPOSITORY.into(), spki); }
    (REPOSITORY.into(), b64(PUBLIC_SPKI).unwrap_or_default())
}
fn signature_ok(spki: &[u8], payload: &[u8], sig: &[u8; 64]) -> Result<bool, String> {
    if let Some(key) = crate::ed25519::key_from_spki(spki) { return crate::ed25519::verify(&key, payload, sig); }
    crate::crx::verify_p256_raw(spki, payload, sig) // Legacy P-256 identities, as WPF ManifestSignature
}
// The signed payload of an envelope {payload, signature}, if the key signed it.
pub fn open_envelope(envelope: &[u8], spki: &[u8]) -> Result<Vec<u8>, String> {
    if envelope.is_empty() || envelope.len() > 128 * 1024 { return Err("The update information is too large.".into()); }
    let e = json::parse_limited(std::str::from_utf8(envelope).map_err(|_| "Invalid update information.")?, 128 * 1024, 64).ok_or("Invalid update information.")?;
    let o = exact(&e, &["payload", "signature"]).ok_or("Invalid signed update envelope.")?;
    let payload = get(o, "payload").and_then(|v| v.str()).and_then(b64).ok_or("Invalid signed update envelope.")?;
    let sig: [u8; 64] = get(o, "signature").and_then(|v| v.str()).and_then(b64).and_then(|s| s.try_into().ok()).ok_or("Invalid update signature.")?;
    if payload.len() > 64 * 1024 { return Err("The update information is too large.".into()); }
    if !signature_ok(spki, &payload, &sig)? { return Err("The update information is not signed by Raijin's release key.".into()); }
    Ok(payload)
}
pub fn verify(envelope: &[u8], repository: &str, spki: &[u8], at: i64) -> Result<Manifest, String> {
    let payload = open_envelope(envelope, spki)?;
    let m = json::parse_limited(std::str::from_utf8(&payload).map_err(|_| "Invalid update information.")?, 64 * 1024, 256).ok_or("Invalid update information.")?;
    let f = exact(&m, &["schema", "product", "channel", "architecture", "version", "minimumUpdater", "repository", "tag", "package", "sha256", "size", "sequence", "issuedUtc", "expiresUtc", "minimumWindowsBuild", "minimumWebView2Major"]).ok_or("The update is for another product, channel or updater.")?;
    let s = |k: &str| get(f, k).and_then(|v| v.str()).unwrap_or("");
    let n = |k: &str| get(f, k).and_then(|v| v.num()).filter(|x| x.fract() == 0.0).map(|x| x as i64);
    let ver = s("version");
    if n("schema") != Some(1) || s("product") != PRODUCT || s("channel") != "stable" || s("architecture") != "win-x64" || s("repository") != repository || version(ver).is_none()
        || s("tag") != tag_of(ver) || s("package") != package_of(ver) || !n("minimumUpdater").is_some_and(|u| (1..=UPDATER_LEVEL).contains(&u)) {
        return Err("The update is for another product, channel or updater.".into());
    }
    let (seq, size) = (n("sequence").unwrap_or(0), n("size").unwrap_or(0));
    let sha = s("sha256");
    if seq <= 0 || size <= 0 || size > 256 << 20 || sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) || n("minimumWindowsBuild").is_none_or(|b| b < 19041) || n("minimumWebView2Major").is_none_or(|b| b < 1) {
        return Err("The update information is out of bounds.".into());
    }
    let (issued, expires) = (utc_seconds(s("issuedUtc")).ok_or("Invalid update dates.")?, utc_seconds(s("expiresUtc")).ok_or("Invalid update dates.")?);
    if issued > at + 300 || expires <= at || expires <= issued || expires - issued > 365 * 86400 { return Err("The update information has expired or is not yet valid.".into()); }
    Ok(Manifest { version: ver.into(), tag: s("tag").into(), sequence: seq, package: s("package").into(), sha256: sha.into(), size, envelope: envelope.to_vec(), label: String::new(), min_windows: n("minimumWindowsBuild").unwrap_or(0), min_engine: n("minimumWebView2Major").unwrap_or(0) })
}

// --- GitHub -------------------------------------------------------------------------------------------------------------
fn endpoints() -> Option<(String, String)> {
    if net::loopback_tests() { return std::env::var("RAIJIN_TEST_GITHUB_BASE").ok().filter(|b| b.starts_with("http://127.0.0.1:")).map(|b| (format!("{b}/api"), b)); }
    Some(("https://api.github.com".into(), "https://github.com".into()))
}
const DOWNLOAD_HOSTS: [&str; 4] = ["github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com", "github-releases.githubusercontent.com"];
// GET with redirects to GitHub's download hosts only, streamed into `sink`.
fn fetch_into(url: &str, first_hosts: &[&str], max: u64, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let mut url = url.to_string();
    for hop in 0..=5 {
        let hosts: &[&str] = if hop == 0 { first_hosts } else { &DOWNLOAD_HOSTS };
        match net::fetch(&url, hosts, max, None, sink).map_err(|e| if e.contains("403") || e.contains("429") { "GitHub is limiting update checks right now. Try again later.".to_string() } else { e })? {
            net::Fetched::Body(_) => return Ok(()),
            net::Fetched::Redirect(to) => { if !(to.starts_with("https://") || to.starts_with("http://127.0.0.1:")) { return Err("Unexpected update redirect.".into()); } url = to; }
        }
    }
    Err("Too many update redirects.".into())
}
fn fetch(url: &str, first_hosts: &[&str], max: u64) -> Result<Vec<u8>, String> { let mut body = Vec::new(); fetch_into(url, first_hosts, max, &mut |c| { body.extend_from_slice(c); Ok(()) })?; Ok(body) }
// The newest stable native release whose signed manifest and package are exactly where they must be (WPF
// GitHubTransport.ReleaseTag, per release); other releases (the WPF line, drafts, prereleases) are skipped.
// Returns (tag, public label from the release title, or empty).
pub fn newest_release(list: &Value, repository: &str, download: &str) -> Result<Option<(String, String)>, String> {
    let releases = list.arr().ok_or("Unexpected release information from GitHub.")?;
    let mut best: Option<([u32; 4], String, String)> = None;
    for r in releases.iter().take(100) {
        let Some(tag) = r.get("tag_name").and_then(|v| v.str()) else { continue };
        let Some(v) = tag.strip_prefix("native-v").filter(|v| version(v).is_some()) else { continue };
        if r.get("draft").and_then(|v| v.bool()) != Some(false) || r.get("prerelease").and_then(|v| v.bool()) != Some(false) { continue; }
        let Some(assets) = r.get("assets").and_then(|a| a.arr()).filter(|a| a.len() <= 64) else { continue };
        let placed = |name: &str| { let url = format!("{download}/{repository}/releases/download/{tag}/{name}"); let found: Vec<&Value> = assets.iter().filter(|a| a.get("name").and_then(|n| n.str()) == Some(name)).collect(); found.len() == 1 && found[0].get("browser_download_url").and_then(|u| u.str()).is_some_and(|u| u.eq_ignore_ascii_case(&url)) };
        if !placed(MANIFEST_ASSET) || !placed(&package_of(v)) { continue; }
        let key = version(v).unwrap();
        let label = r.get("name").and_then(|n| n.str()).and_then(title_label).unwrap_or_default();
        if best.as_ref().is_none_or(|(b, _, _)| key > *b) { best = Some((key, tag.into(), label)); }
    }
    Ok(best.map(|(_, t, l)| (t, l)))
}
// None: no native release is published.
fn check_now(state_max_sequence: i64) -> Result<Option<Manifest>, String> {
    let (api, download) = endpoints().ok_or("Update checks are not available in this test run.")?;
    let (repository, spki) = trust();
    let list_bytes = fetch(&format!("{api}/repos/{repository}/releases?per_page=30"), &["api.github.com"], 2 << 20)?;
    let list = json::parse_limited(std::str::from_utf8(&list_bytes).map_err(|_| "Unexpected release information from GitHub.")?, 2 << 20, 200_000).ok_or("Unexpected release information from GitHub.")?;
    let Some((tag, label)) = newest_release(&list, &repository, &download)? else { return Ok(None) };
    let envelope = fetch(&format!("{download}/{repository}/releases/download/{tag}/{MANIFEST_ASSET}"), &["github.com"], 128 * 1024)?;
    let mut m = verify(&envelope, &repository, &spki, now())?; m.label = label;
    if m.tag != tag { return Err("The signed update does not match the release.".into()); }
    if m.sequence < state_max_sequence { return Err("The update information is older than one already seen (replay refused).".into()); }
    Ok(Some(m))
}
// Downloads the signed package into <data>/Updates and records its envelope once size and SHA-256 match.
fn download_now(data: &Path, m: &Manifest, progress: &dyn Fn(u64)) -> Result<(), String> {
    let (_, download) = endpoints().ok_or("Updates are not available in this test run.")?;
    let _lease = stage_lease(data)?;
    let updates = data.join("Updates");
    if let Some(ready) = staged(data) && ready.sequence >= m.sequence { return Ok(()); }
    if m.sequence < load_from(data).sequence { return Err("A newer update has already been seen.".into()); }
    if let Ok(files) = std::fs::read_dir(&updates) {
        for file in files.flatten().filter(|f| f.path().extension().is_some_and(|ext| ext == "part")) {
            let _ = std::fs::remove_file(file.path()); // The stage lease excludes all current writers.
        }
    }
    let part = updates.join(format!("{}.{}.part", m.package, std::process::id()));
    let ready_part = updates.join(format!("ready.{}.part", std::process::id()));
    let result = (|| {
        use std::io::Write;
        let mut file = std::fs::File::create(&part).map_err(|_| "The update could not be stored.")?;
        let mut hash = net::Sha256::new()?; let mut done = 0u64;
        fetch_into(&format!("{download}/{REPOSITORY}/releases/download/{}/{}", m.tag, m.package), &["github.com"], m.size as u64, &mut |c| {
            hash.update(c)?; file.write_all(c).map_err(|_| "The update could not be written.")?; done += c.len() as u64; progress(done); Ok(())
        })?;
        file.sync_all().map_err(|_| "The update could not be written.")?; drop(file);
        if done != m.size as u64 || hash.hex()? != m.sha256 { return Err("The downloaded update did not match its signature.".to_string()); }
        std::fs::rename(&part, updates.join(&m.package)).map_err(|_| "The update could not be stored.")?;
        let _ = std::fs::write(updates.join("ready-label.txt"), &m.label); // Display only
        let mut manifest = std::fs::File::create(&ready_part).map_err(|_| "The update could not be stored.")?;
        manifest.write_all(&m.envelope).and_then(|_| manifest.sync_all()).map_err(|_| "The update could not be stored.")?;
        drop(manifest);
        std::fs::rename(&ready_part, updates.join("ready.json")).map_err(|_| "The update could not be stored.".to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&part); let _ = std::fs::remove_file(&ready_part); }
    result
}
// A downloaded update that is still valid and newer than this build (size checked; the digest again at install).
fn staged(data: &Path) -> Option<Manifest> {
    let updates = data.join("Updates");
    let (repository, spki) = trust();
    let mut m = verify(&std::fs::read(updates.join("ready.json")).ok()?, &repository, &spki, now()).ok()?;
    m.label = std::fs::read_to_string(updates.join("ready-label.txt")).ok().and_then(|t| title_label(&format!("Raijin {}", t.trim()))).unwrap_or_default();
    (version(&m.version) > version(&installed()) && std::fs::metadata(updates.join(&m.package)).is_ok_and(|f| f.len() == m.size as u64) && m.sequence >= load_from(data).sequence).then_some(m)
}
fn clear_stage(data: &Path) { let u = data.join("Updates"); if let Ok(d) = std::fs::read_dir(&u) { for e in d.flatten() { let n = e.file_name().to_string_lossy().into_owned(); if n == "ready.json" || n == "ready-label.txt" || n.ends_with(".zip") || n.ends_with(".part") { let _ = std::fs::remove_file(e.path()); } } } }
fn stage_lease(data: &Path) -> Result<std::fs::File, String> {
    let updates = data.join("Updates");
    std::fs::create_dir_all(&updates).map_err(|_| "The update could not be stored.")?;
    exclusive_file(&updates.join("download.lock")).map_err(|_| "Another window is preparing the update. Try again shortly.".into())
}

// --- Processes of this program folder ------------------------------------------------------------------------------------
type H = *mut std::ffi::c_void;
#[repr(C)] struct Entry32 { size: u32, usage: u32, pid: u32, heap: usize, module: u32, threads: u32, parent: u32, base: i32, flags: u32, exe: [u16; 260] }
#[link(name = "kernel32")] unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
    fn Process32FirstW(s: H, e: *mut Entry32) -> i32;
    fn Process32NextW(s: H, e: *mut Entry32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> H; fn TerminateProcess(h: H, code: u32) -> i32;
    fn QueryFullProcessImageNameW(h: H, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn CloseHandle(h: H) -> i32;
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn GetProcAddress(m: H, name: *const u8) -> H;
}
#[link(name = "user32")] unsafe extern "system" {
    fn EnumWindows(f: unsafe extern "system" fn(H, isize) -> i32, l: isize) -> i32;
    fn GetClassNameW(h: H, s: *mut u16, n: i32) -> i32;
    fn GetWindowThreadProcessId(h: H, pid: *mut u32) -> u32;
}
// Other processes (not this one) whose program lives in `dir`, e.g. other Raijin windows or the maintenance runtime.
fn dir_prefix(dir: &Path) -> String { format!("{}\\", dir.to_string_lossy().trim_end_matches('\\').to_lowercase()) }
// Whether the process behind `h` (opened with at least PROCESS_QUERY_LIMITED_INFORMATION) runs a program inside `prefix`.
unsafe fn image_in(h: H, prefix: &str) -> bool { unsafe { let mut buf = [0u16; 1024]; let mut n = 1024u32; QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0 && String::from_utf16_lossy(&buf[..n as usize]).to_lowercase().starts_with(prefix) } }
pub fn processes_in(dir: &Path) -> Vec<u32> {
    let me = std::process::id(); let mut out = Vec::new();
    let prefix = dir_prefix(dir);
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0); if snap as isize == -1 { return out; }
        let mut e: Entry32 = std::mem::zeroed(); e.size = std::mem::size_of::<Entry32>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            if e.pid != me && e.pid != 0 {
                let h = OpenProcess(0x1000, 0, e.pid); // PROCESS_QUERY_LIMITED_INFORMATION
                if !h.is_null() { if image_in(h, &prefix) { out.push(e.pid); } CloseHandle(h); }
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}
// Opens `pid` for `access` only if it still runs a program inside `dir`. Windows reuses process ids, so the path is checked on
// the same handle that will act: a listed Raijin process that ended and whose id now names another program is never touched.
unsafe fn open_in(dir: &Path, pid: u32, access: u32) -> H {
    unsafe { let h = OpenProcess(access | 0x1000, 0, pid); if h.is_null() || image_in(h, &dir_prefix(dir)) { h } else { CloseHandle(h); std::ptr::null_mut() } }
}
pub fn wait_for(pid: u32, ms: u32) { unsafe { let h = OpenProcess(0x0010_0000, 0, pid); if !h.is_null() { WaitForSingleObject(h, ms); CloseHandle(h); } } } // SYNCHRONIZE
pub fn program_dir() -> PathBuf { std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default() }
// Uninstall and manual setup: ends every process whose program lives in `dir` (never this one). Windows are asked to close first so
// tabs are saved; whatever is left after a few seconds is ended, so people are never told to close Raijin and then refused again.
pub fn stop_processes_in(dir: &Path) {
    unsafe extern "system" fn each(h: H, l: isize) -> i32 {
        unsafe {
            let pids = &*(l as *const Vec<u32>); let mut pid = 0u32; GetWindowThreadProcessId(h, &mut pid);
            let mut name = [0u16; 64]; let n = GetClassNameW(h, name.as_mut_ptr(), 64);
            if pids.contains(&pid) && String::from_utf16_lossy(&name[..n.max(0) as usize]) == "RaijinNativeShell" { crate::PostMessageW(h as crate::Hwnd, 0x0010, crate::session::PRESERVE_CLOSE, 0); }
            1
        }
    }
    let pids = processes_in(dir); if pids.is_empty() { return; }
    unsafe { EnumWindows(each, &pids as *const Vec<u32> as isize); }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while !processes_in(dir).is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(200)); }
    for pid in processes_in(dir) { unsafe { let h = open_in(dir, pid, 0x0001 | 0x0010_0000); if !h.is_null() { TerminateProcess(h, 1); WaitForSingleObject(h, 3000); CloseHandle(h); } } } // PROCESS_TERMINATE|SYNCHRONIZE
}
// The uninstaller's "Force close": ends every process of this program folder at once, without asking windows first. A Raijin
// started "as administrator" can't be ended by the (unelevated) uninstaller, so those are handed to Windows' taskkill through
// one administrator prompt; nothing else is elevated. Returns true when no process of the folder is left.
pub fn force_stop_processes_in(dir: &Path) -> bool {
    #[repr(C)] struct ExecInfo { size: u32, mask: u32, hwnd: H, verb: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32, inst: H, idlist: H, class: *const u16, key: H, hotkey: u32, icon: H, process: H }
    #[link(name = "shell32")] unsafe extern "system" { fn ShellExecuteExW(i: *mut ExecInfo) -> i32; }
    let mut denied = Vec::new();
    for pid in processes_in(dir) { unsafe { let h = open_in(dir, pid, 0x0001 | 0x0010_0000); if h.is_null() || TerminateProcess(h, 1) == 0 { denied.push(pid); } else { WaitForSingleObject(h, 3000); } if !h.is_null() { CloseHandle(h); } } }
    let left: Vec<u32> = processes_in(dir).into_iter().filter(|p| denied.contains(p)).collect();
    if !left.is_empty() {
        let tool = std::env::var("SystemRoot").map(|r| PathBuf::from(r).join(r"System32\taskkill.exe")).unwrap_or_else(|_| PathBuf::from("taskkill.exe"));
        let params: String = std::iter::once("/F".to_string()).chain(left.iter().map(|p| format!("/PID {p}"))).collect::<Vec<_>>().join(" ");
        let (verb, file, params) = (crate::webview::wide("runas"), crate::webview::wide(&tool.to_string_lossy()), crate::webview::wide(&params));
        let mut info = ExecInfo { size: std::mem::size_of::<ExecInfo>() as u32, mask: 0x40, hwnd: std::ptr::null_mut(), verb: verb.as_ptr(), file: file.as_ptr(), params: params.as_ptr(), dir: std::ptr::null(), show: 0, inst: std::ptr::null_mut(), idlist: std::ptr::null_mut(), class: std::ptr::null(), key: std::ptr::null_mut(), hotkey: 0, icon: std::ptr::null_mut(), process: std::ptr::null_mut() }; // SEE_MASK_NOCLOSEPROCESS; SW_HIDE
        unsafe { if ShellExecuteExW(&mut info) != 0 && !info.process.is_null() { WaitForSingleObject(info.process, 30_000); CloseHandle(info.process); } }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !processes_in(dir).is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(200)); }
    processes_in(dir).is_empty()
}
// Asks the other Raijin windows of this program folder to close normally (their tabs are saved as usual).
unsafe fn close_other_windows() {
    unsafe extern "system" fn each(h: H, l: isize) -> i32 {
        unsafe {
            let pids = &*(l as *const Vec<u32>); let mut pid = 0u32; GetWindowThreadProcessId(h, &mut pid);
            let mut name = [0u16; 64]; let n = GetClassNameW(h, name.as_mut_ptr(), 64);
            if pids.contains(&pid) && String::from_utf16_lossy(&name[..n.max(0) as usize]) == "RaijinNativeShell" { crate::PostMessageW(h as crate::Hwnd, 0x0010, crate::session::PRESERVE_CLOSE, 0); }
            1
        }
    }
    let pids = processes_in(&program_dir());
    unsafe { EnumWindows(each, &pids as *const Vec<u32> as isize); }
}

// --- Installing (runs in a copy of this program, after every Raijin process of the folder has ended) ----------------------
// `--update-self-check`: the files a new version needs are present and its WebView2 loader loads. Exit code 82 = healthy.
pub fn self_check() -> i32 {
    let dir = program_dir();
    if !["WebView2Loader.dll", "raijin_adblock.dll", "native-binaries.json", "Assets"].iter().all(|f| dir.join(f).exists()) { return 3; }
    unsafe {
        let m = LoadLibraryExW(crate::webview::wide(&dir.join("WebView2Loader.dll").to_string_lossy()).as_ptr(), std::ptr::null_mut(), 0x8);
        if m.is_null() || GetProcAddress(m, b"CreateCoreWebView2EnvironmentWithOptions\0".as_ptr()).is_null() { return 4; }
    }
    SELF_CHECK_OK
}
fn run_self_check(app_dir: &Path) -> bool {
    let Ok(mut c) = std::process::Command::new(app_dir.join(EXE)).arg("--update-self-check").spawn() else { return false };
    for _ in 0..300 { if let Ok(Some(s)) = c.try_wait() { return s.code() == Some(SELF_CHECK_OK); } std::thread::sleep(std::time::Duration::from_millis(100)); }
    let _ = c.kill(); let _ = c.wait(); false // Our own self-check child only
}
// The package bytes are exactly what the signed manifest names (size and SHA-256).
pub fn check_package(m: &Manifest, zip: &[u8]) -> Result<(), String> {
    let digest = { let mut h = net::Sha256::new()?; h.update(zip)?; h.hex()? };
    if zip.len() as i64 != m.size || digest != m.sha256 { return Err("The downloaded update did not match its signature.".into()); }
    Ok(())
}
pub fn record_sequence(data: &Path, sequence: i64) { let mut s = load_from(data); s.sequence = s.sequence.max(sequence); save_to(data, s); }
// Unpacks a verified package into `app_dir` (new or existing): strict ZIP into a work folder, same-volume swap of the entries
// it replaces (and those the previous install listed), the new program's self-check, full undo on any failure. Shared by
// updates and the installer. Err((message, retry later)).
pub fn apply_package(app_dir: &Path, zip: Vec<u8>) -> Result<(), (String, bool)> {
    let fail = |m: &str, retry: bool| (m.to_string(), retry);
    let damaged = |_| fail("The update package is damaged.", false);
    let entries = crate::zip::entries(&zip).map_err(damaged)?;
    let top: Vec<String> = { let mut t: Vec<String> = entries.iter().filter_map(|e| e.name.split('/').next().map(str::to_string)).collect(); t.sort_unstable_by_key(|n| n.to_lowercase()); t.dedup_by(|a, b| a.eq_ignore_ascii_case(b)); t };
    if !entries.iter().any(|e| !e.dir && e.name == EXE) || !top.iter().all(|n| plain_name(n)) { return Err(fail("The update package is damaged.", false)); }
    update_swap::apply(app_dir, &zip, &top, run_self_check)
}
// Err((message, retry later)).
fn install(app_dir: &Path, data: &Path) -> Result<String, (String, bool)> {
    let fail = |m: &str, retry: bool| (m.to_string(), retry);
    if data.starts_with(app_dir) { return Err(fail("This copy of Raijin keeps its data inside its program folder, so it can't be updated in place.", false)); }
    update_swap::startup(app_dir).map_err(|_| fail("An interrupted update could not be recovered.", true))?;
    if !app_dir.join(EXE).is_file() { return Err(fail("Raijin is missing from its program folder.", true)); }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !processes_in(app_dir).is_empty() { if std::time::Instant::now() > deadline { return Err(fail("Raijin was still open in another window.", true)); } std::thread::sleep(std::time::Duration::from_millis(250)); }
    let lock = data.join("Updates").join("apply.lock");
    let _lock = exclusive_file(&lock).map_err(|_| fail("Another update is being installed.", true))?;
    let result = (|| {
        let (repository, spki) = trust();
        let updates = data.join("Updates");
        let m = verify(&std::fs::read(updates.join("ready.json")).map_err(|_| fail("No update is ready.", false))?, &repository, &spki, now()).map_err(|e| fail(&e, false))?;
        if version(&m.version) <= version(&installed()) || m.sequence < load_from(data).sequence { return Err(fail("The downloaded update is not newer than this version.", false)); }
        let zip = std::fs::read(updates.join(&m.package)).map_err(|_| fail("The downloaded update is missing.", false))?;
        check_package(&m, &zip).map_err(|e| fail(&e, false))?;
        apply_package(app_dir, zip)?;
        record_sequence(data, m.sequence);
        Ok(m.version)
    })();
    result
}
fn exclusive_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(path)
}
// `--apply-update --app-dir <dir> --data-dir <dir> [--wait-pid <pid>] [--test-open-file] [--relaunch <args…>]`
pub fn apply_main(args: &[String]) -> i32 {
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    // Only the arguments before --relaunch belong to this step (the relaunch repeats --data-dir for the browser it starts).
    let own = &args[..args.iter().position(|a| a == "--relaunch").unwrap_or(args.len())];
    let (Some(app_dir), Ok(Some(data))) = (arg("--app-dir").map(PathBuf::from), crate::cli::data_dir(own)) else { return crate::cli::INVALID_DATA_DIR };
    let relaunch = args.iter().position(|a| a == "--relaunch").map(|i| args[i + 1..].to_vec());
    net::LOOPBACK_TESTS.store(net::test_hooks(args[..args.iter().position(|a| a == "--relaunch").unwrap_or(args.len())].iter().any(|a| a == "--test-open-file")), Ordering::Relaxed);
    if let Some(pid) = arg("--wait-pid").and_then(|p| p.parse().ok()) { wait_for(pid, 60_000); }
    let result = match stage_lease(&data) {
        Ok(_lease) => {
            let result = install(&app_dir, &data);
            if !matches!(result, Err((_, true))) { clear_stage(&data); }
            result
        }
        Err(e) => Err((e, true)),
    };
    let line = match &result { Ok(v) => format!("installed={v}"), Err((e, _)) => format!("failed={e}") };
    let _ = std::fs::write(data.join("Updates").join("last-result.txt"), line);
    if let Some(extra) = relaunch { let _ = std::process::Command::new(app_dir.join(EXE)).args(extra).spawn(); }
    if result.is_ok() { 0 } else { 1 }
}
// `--background-update [--data-dir <dir>] [--test-open-file]`, started by the per-user scheduled tasks (ADR 0057) while Raijin is
// closed: check, download and, when no Raijin process of this folder runs, install silently, so the next start is already
// current. While Raijin is open it does its own checks, so this exits at once. No window, no resident process.
// Exit codes: 0 done or nothing to do, 1 a check or download failed (tried again at the next start), 3 not an updatable copy.
pub fn background_main(args: &[String]) -> i32 {
    net::LOOPBACK_TESTS.store(net::test_hooks(args.iter().any(|a| a == "--test-open-file")), Ordering::Relaxed);
    let dir = program_dir();
    let data = match crate::cli::data_dir(args) { Ok(Some(folder)) => folder, Ok(None) => PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Raijin Native"), Err(_) => return crate::cli::INVALID_DATA_DIR };
    if data.starts_with(&dir) || !data.is_dir() { return 3; }
    if !matches!(update_swap::startup(&dir), Ok(false)) || !dir.join(EXE).is_file() { return 3; }
    if !processes_in(&dir).is_empty() { return 0; }
    let mut s = load_from(&data);
    if s.auto_off { return 0; }
    let lock = data.join("Updates").join("background.lock"); let _ = std::fs::create_dir_all(data.join("Updates"));
    if std::fs::metadata(&lock).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 1200)) { let _ = std::fs::remove_file(&lock); } // A crashed run
    let Ok(_hold) = std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) else { return 0 };
    let result = (|| -> Result<(), String> {
        if staged(&data).is_none() && now() - s.checked >= 3600 {
            let found = check_now(s.sequence)?; s.checked = now();
            if let Some(m) = found { s.sequence = s.sequence.max(m.sequence); if version(&m.version) > version(&installed()) { save_to(&data, s); download_now(&data, &m, &|_| {})?; } }
            save_to(&data, s);
        }
        Ok(())
    })();
    let mut code = if result.is_ok() { 0 } else { 1 };
    if staged(&data).is_some() && processes_in(&dir).is_empty() {
        // The program's own files are replaced, so a copy of it does that, exactly as when Raijin closes (it waits for this process to end).
        let updater = data.join("Updates").join("raijin-updater.exe");
        let mut c = std::process::Command::new(&updater);
        c.arg("--apply-update").arg("--app-dir").arg(&dir).arg("--data-dir").arg(&data).arg("--wait-pid").arg(std::process::id().to_string());
        if args.iter().any(|a| a == "--test-open-file") { c.arg("--test-open-file"); }
        let started = std::env::current_exe().ok().and_then(|e| std::fs::copy(e, &updater).ok()).is_some() && c.spawn().is_ok();
        if !started { code = 1; }
    }
    drop(_hold); let _ = std::fs::remove_file(&lock);
    code
}

// --- State, worker and UI -----------------------------------------------------------------------------------------------
#[derive(Clone, Debug, PartialEq)]
pub enum Status { Idle, Checking, Latest, Available(Manifest), Downloading(Manifest), Ready(Manifest), Failed(String) }
pub static mut STATUS: Status = Status::Idle;
pub fn status() -> Status { unsafe { (*(&raw const STATUS)).clone() } }
static RESULT: Mutex<Option<Result<Option<Manifest>, String>>> = Mutex::new(None);
static DOWNLOADED: Mutex<Option<Result<(), String>>> = Mutex::new(None);
static DONE: AtomicU64 = AtomicU64::new(0);
static mut WANTED: bool = false; // The person asked for this update (Check for updates), so it downloads even with automatic updates off
static mut RESTART: bool = false;
static mut WINDOWS_ENDING: bool = false;
pub fn windows_ending() { unsafe { WINDOWS_ENDING = true; } }
static mut LAST: Option<String> = None; // The previous install's outcome, shown once
#[derive(Clone, Copy, Default)] struct Saved { auto_off: bool, checked: i64, sequence: i64 }
fn load_from(data: &Path) -> Saved {
    let mut s = Saved::default();
    if let Ok(t) = std::fs::read_to_string(data.join(STATE)) { for line in t.lines().take(8) { match line.split_once('=') { Some(("auto", v)) => s.auto_off = v == "false", Some(("checked", v)) => s.checked = v.parse().unwrap_or(0), Some(("sequence", v)) => s.sequence = v.parse().unwrap_or(0), _ => {} } } }
    s
}
fn save_to(data: &Path, s: Saved) { let tmp = data.join("app-update.tmp"); if std::fs::write(&tmp, format!("auto={}\nchecked={}\nsequence={}\n", !s.auto_off, s.checked, s.sequence)).is_ok() { let _ = std::fs::rename(&tmp, data.join(STATE)); } }
fn load() -> Saved { load_from(&app().data) }
fn save(s: Saved) { if !app().preferences.private { save_to(&app().data, s); } }
pub fn auto() -> bool { !load().auto_off }
pub fn set_auto(on: bool) { let mut s = load(); s.auto_off = !on; save(s); }
pub fn last_checked() -> i64 { load().checked }
unsafe fn refresh() { unsafe { crate::settings::update_status(); crate::InvalidateRect(app().main, std::ptr::null(), 0); } }
// Why this PC cannot take the update yet, from the signed minimums. A value that cannot be read does not block it.
fn unmet(m: &Manifest, windows_build: i64, engine: &str) -> Option<String> {
    if windows_build > 0 && windows_build < m.min_windows { return Some(format!("The newest Raijin needs Windows build {} or later.", m.min_windows)); }
    let major = engine.split('.').next().and_then(|v| v.parse::<i64>().ok());
    if major.is_some_and(|v| v < m.min_engine) { return Some(format!("The newest Raijin needs web engine {} or later. Restart your PC to let Windows update it.", m.min_engine)); }
    None
}
#[link(name = "ntdll")] unsafe extern "system" { fn RtlGetNtVersionNumbers(major: *mut u32, minor: *mut u32, build: *mut u32); }
fn windows_build() -> i64 { let (mut a, mut b, mut c) = (0, 0, 0); unsafe { RtlGetNtVersionNumbers(&mut a, &mut b, &mut c) }; i64::from(c & 0xFFFF) }
pub unsafe fn check() {
    unsafe {
        if matches!(status(), Status::Checking | Status::Downloading(_)) { return; }
        STATUS = Status::Checking; refresh();
        let (seq, main) = (load().sequence, app().main as usize);
        std::thread::spawn(move || { let r = check_now(seq); if let Ok(mut g) = RESULT.lock() { *g = Some(r); } crate::PostMessageW(main as crate::Hwnd, 0x8011, 0, 0); });
    }
}
pub unsafe fn checked() {
    unsafe {
        let Some(r) = RESULT.lock().ok().and_then(|mut g| g.take()) else { return };
        let mut s = load(); s.checked = now();
        STATUS = match r {
            Ok(Some(m)) if version(&m.version) > version(&installed()) && unmet(&m, windows_build(), &crate::store::engine_version()).is_some() => Status::Failed(unmet(&m, windows_build(), &crate::store::engine_version()).unwrap_or_default()),
            Ok(Some(m)) if version(&m.version) > version(&installed()) => { s.sequence = s.sequence.max(m.sequence); match staged(&app().data) { Some(r) if r.version == m.version => Status::Ready(r), _ => Status::Available(m) } }
            Ok(m) => { if let Some(m) = m { s.sequence = s.sequence.max(m.sequence); } Status::Latest }
            Err(e) => Status::Failed(e),
        };
        save(s);
        if let Status::Available(m) = status() && (WANTED || auto()) { download(m); return; }
        refresh();
    }
}
// Background download (normal windows only); progress repaints Settings at most once per percent.
unsafe fn download(m: Manifest) {
    unsafe {
        if app().preferences.private { refresh(); return; }
        DONE.store(0, Ordering::Relaxed);
        STATUS = Status::Downloading(m.clone()); refresh();
        let (data, main) = (app().data.clone(), app().main as usize);
        std::thread::spawn(move || {
            let step = (m.size as u64 / 100).max(1); let last = AtomicU64::new(0);
            let r = download_now(&data, &m, &|done| { DONE.store(done, Ordering::Relaxed); if done / step != last.swap(done / step, Ordering::Relaxed) { crate::PostMessageW(main as crate::Hwnd, 0x8012, 0, 0); } });
            if let Ok(mut g) = DOWNLOADED.lock() { *g = Some(r); } crate::PostMessageW(main as crate::Hwnd, 0x8012, 1, 0);
        });
    }
}
// 0x8012: progress (w=0) or the download finished (w=1).
pub unsafe fn downloaded(w: usize) {
    unsafe {
        if w == 1 && let Some(r) = DOWNLOADED.lock().ok().and_then(|mut g| g.take()) {
            STATUS = match (r, status()) {
                (Ok(()), Status::Downloading(m)) => Status::Ready(staged(&app().data).unwrap_or(m)),
                (Err(e), _) => staged(&app().data).map_or(Status::Failed(e), Status::Ready),
                (_, s) => s,
            };
        }
        refresh();
    }
}
// The Settings button: check (and get the update), or restart into a ready one.
pub unsafe fn press() {
    unsafe {
        match status() {
            Status::Checking | Status::Downloading(_) => {}
            Status::Ready(_) => restart(),
            Status::Available(m) => { WANTED = true; download(m); }
            _ => { WANTED = true; check(); }
        }
    }
}
// Closes every Raijin window of this folder normally; the last one to end hands over to the installer, which reopens Raijin.
pub unsafe fn restart() { unsafe { if app().preferences.private { return; } RESTART = true; close_other_windows(); crate::PostMessageW(app().main, 0x0010, 0, 0); } }
/// An engine restart: this window only (the caller closed the other windows that share its engine).
pub unsafe fn restart_window() { unsafe { if app().preferences.private { return; } RESTART = true; crate::PostMessageW(app().main, 0x0010, 0, 0); } }
pub fn restarting() -> bool { unsafe { RESTART } }
// WM_DESTROY of a normal window: install a ready update when this is the last Raijin process of the folder (or on Restart).
pub unsafe fn on_exit(relaunch: Vec<String>) {
    unsafe {
        let a = app();
        if WINDOWS_ENDING || a.preferences.private || (!RESTART && !processes_in(&program_dir()).is_empty()) { return; }
        if staged(&a.data).is_none() {
            // No Raijin update waiting (an engine update restart): a copy of Raijin waits for this process and the engine, then starts it again.
            if RESTART && let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).args(crate::engine_update::relaunch_args(a.browser_pid, relaunch)).spawn(); }
            return;
        }
        let updater = a.data.join("Updates").join("raijin-updater.exe");
        let Ok(exe) = std::env::current_exe() else { return };
        if std::fs::copy(&exe, &updater).is_err() { return; }
        let mut c = std::process::Command::new(&updater);
        c.arg("--apply-update").arg("--app-dir").arg(program_dir()).arg("--data-dir").arg(&a.data).arg("--wait-pid").arg(std::process::id().to_string());
        if a.test_open_file { c.arg("--test-open-file"); }
        if RESTART { c.arg("--relaunch").args(relaunch); }
        let _ = c.spawn();
    }
}
pub fn display(v: &str) -> String { let p: Vec<&str> = v.split('.').collect(); if p.len() == 4 && p[3] == "0" { p[..3].join(".") } else { v.into() } }
fn download_percent(size: i64) -> u32 {
    (DONE.load(Ordering::Relaxed).saturating_mul(100) / (size as u64).max(1)).min(100) as u32
}
pub fn download_progress() -> Option<u32> {
    match unsafe { &*(&raw const STATUS) } {
        Status::Downloading(manifest) => Some(download_percent(manifest.size)),
        _ => None,
    }
}
// One line for Settings > About.
pub fn describe() -> String {
    match status() {
        Status::Idle => {
            if let Some(l) = unsafe { (*(&raw const LAST)).clone() } { return match l.split_once('=') { Some(("installed", v)) => format!("Raijin was updated to {}.", if v == installed() { label() } else { display(v) }), Some((_, e)) => format!("The last update couldn't be installed: {e}"), None => String::new() }; }
            // About Raijin's row title already names the version: the line under it says only what is new (2026-12-05 consistency pass).
            let c = last_checked(); if c > 0 { format!("Last checked {}", ago(now() - c)) } else { "Not checked yet".into() }
        }
        Status::Checking => "Checking for updates\u{2026}".into(),
        Status::Latest => "You're up to date.".into(),
        Status::Available(m) if app().preferences.private => format!("{} is available. Open a normal window to update.", named(&m)),
        Status::Available(m) => format!("{} is available. You have {}.", named(&m), label()),
        Status::Downloading(m) => format!("Downloading {}\u{2026} {}%. You can keep browsing.", named(&m), download_percent(m.size)),
        Status::Ready(m) => format!("{} is ready. It installs when you restart or close Raijin.", named(&m)),
        Status::Failed(e) => format!("Couldn't update: {e}"),
    }
}
pub fn button() -> (&'static str, bool) {
    match status() { Status::Checking => ("Checking\u{2026}", false), Status::Downloading(_) => ("Downloading\u{2026}", false), Status::Ready(_) => ("Restart to update", true), Status::Available(_) => ("Update now", !app().preferences.private), Status::Failed(_) => ("Try again", true), _ => ("Check for updates", true) }
}
fn ago(s: i64) -> String { if s < 120 { "just now".into() } else if s < 7200 { format!("{} minutes ago", s / 60) } else if s < 172_800 { format!("{} hours ago", s / 3600) } else { format!("{} days ago", s / 86400) } }
// Start-up: the previous install's outcome, a still-valid downloaded update, leftovers; then automatic checks (a minute
// after start-up, then every six hours, while turned on; never in owned tests without a stand-in).
pub unsafe fn schedule() {
    unsafe {
        let a = app(); if a.preferences.private { return; }
        let updates = a.data.join("Updates");
        if let Ok(t) = std::fs::read_to_string(updates.join("last-result.txt")) { LAST = Some(t.trim().chars().take(300).collect()); let _ = std::fs::remove_file(updates.join("last-result.txt")); }
        let _ = std::fs::remove_file(updates.join("raijin-updater.exe")); // Fails harmlessly while an installer copy still runs
        if let Some(m) = staged(&a.data) { STATUS = Status::Ready(m); }
        if !a.test_open_file { std::thread::spawn(|| { crate::setup::refresh_registration(); crate::setup::ensure_update_task(); }); }
        if endpoints().is_some() { crate::SetTimer(a.main, TIMER, if a.test_open_file { PERIOD_MS } else { 60_000 }, std::ptr::null_mut()); }
    }
}
pub unsafe fn tick() { unsafe { crate::SetTimer(app().main, TIMER, PERIOD_MS, std::ptr::null_mut()); if auto() { check(); } } }
pub fn snapshot() -> String {
    let (state, latest) = match status() { Status::Idle => ("idle", String::new()), Status::Checking => ("checking", String::new()), Status::Latest => ("latest", String::new()), Status::Available(m) => ("available", m.version), Status::Downloading(m) => ("downloading", m.version), Status::Ready(m) => ("ready", m.version), Status::Failed(_) => ("failed", String::new()) };
    format!("state={state};installed={};label={};latest={latest};auto={};checked={};last={}\ntext={}\n", installed(), label(), auto(), last_checked(), unsafe { (*(&raw const LAST)).clone() }.unwrap_or_default().replace(['\n', ';'], " "), describe())
}

#[cfg(test)] mod tests {
    #[test] fn an_unheld_update_lock_file_is_reusable() {
        let path = std::env::temp_dir().join(format!("raijin-apply-{}-{}.lock", std::process::id(), super::now()));
        std::fs::write(&path, b"leftover").unwrap();
        let lease = super::exclusive_file(&path).unwrap();
        assert!(super::exclusive_file(&path).is_err());
        drop(lease);
        assert!(super::exclusive_file(&path).is_ok());
        std::fs::remove_file(path).unwrap();
    }
    // Force close (uninstall): a windowless process running from the folder (like the hidden background updater) is ended.
    #[test] fn force_close_ends_a_process_of_the_folder() {
        let dir = std::env::temp_dir().join(format!("raijin-force-close-{}", std::process::id())); std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("ping.exe"); std::fs::copy(std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\ping.exe"), &exe).unwrap();
        let mut child = std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        for _ in 0..50 { if !super::processes_in(&dir).is_empty() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
        assert_eq!(super::processes_in(&dir), vec![child.id()]);
        assert!(super::force_stop_processes_in(&dir));
        assert!(child.try_wait().unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
    // A process id is acted on only while it still runs a program of the folder (ids are reused): one from elsewhere is refused.
    #[test] fn termination_handles_are_only_opened_for_programs_of_the_folder() {
        let system = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
        let mut c = std::process::Command::new(system.join("PING.EXE")).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let other = std::env::temp_dir().join(format!("raijin-not-here-{}", std::process::id()));
        unsafe {
            assert!(super::open_in(&other, c.id(), 0x0001).is_null(), "a process of another folder must not be opened for termination");
            let h = super::open_in(&system, c.id(), 0x0001); assert!(!h.is_null()); super::CloseHandle(h);
        }
        let _ = c.kill(); let _ = c.wait();
        assert!(c.try_wait().unwrap().is_some());
    }
    use super::*;
    #[test] fn a_running_program_of_a_folder_is_found() {
        let dir = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
        let mut c = std::process::Command::new(dir.join("PING.EXE")).args(["-n", "4", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let found = processes_in(&dir).contains(&c.id());
        let _ = c.kill();
        assert!(found, "a process started from the folder must be listed");
    }
    #[test] #[ignore = "requires fixture-key vectors from Raijin.ReleaseSigner.Tests"]
    fn native_release_signer_interoperability() {
        let path=std::env::var("RAIJIN_NATIVE_SIGNER_VECTORS").expect("Set generated fixture vector path");
        let data=std::fs::read_to_string(path).unwrap();
        let root=json::parse(&data).unwrap();
        let spki=b64(root.get("spki").unwrap().str().unwrap()).unwrap();
        let at=root.get("at").unwrap().num().unwrap() as i64;
        let cases=root.get("cases").unwrap().arr().unwrap();
        assert_eq!(cases.len(),6);
        for case in cases {
            let envelope=case.get("envelope").unwrap().str().unwrap();
            let expected=case.get("valid").unwrap().bool().unwrap();
            assert_eq!(verify(envelope.as_bytes(),REPOSITORY,&spki,at).is_ok(),expected,"{:?}",case.get("name"));
        }
    }
    const REAL: &str = include_str!("../tests/fixtures/update/wpf-update-0.9.20.0.json");
    #[test] fn the_pinned_key_verifies_a_real_release_and_native_refuses_wpf_packages() {
        let spki = b64(PUBLIC_SPKI).unwrap();
        let payload = open_envelope(REAL.as_bytes(), &spki).unwrap(); // Real published 0.9.20 envelope, real Ed25519 signature
        let text = std::str::from_utf8(&payload).unwrap(); assert!(text.contains("\"product\"") && !text.contains("\"RaijinNative\"")); // The old WPF product
        let at = utc_seconds("2026-11-03T00:00:00Z").unwrap();
        assert_eq!(verify(REAL.as_bytes(), REPOSITORY, &spki, at).unwrap_err(), "The update is for another product, channel or updater."); // WPF lane
        let at_payload = REAL.find("\"payload\"").unwrap() + 30; let mut tampered = REAL.as_bytes().to_vec(); tampered[at_payload] = if tampered[at_payload] == b'A' { b'B' } else { b'A' }; assert!(open_envelope(&tampered, &spki).is_err()); // One payload character changed
        let mut other = spki.clone(); other[20] ^= 1; assert!(open_envelope(REAL.as_bytes(), &other).is_err()); // another key
    }
    // Opt-in, real network: cargo test -- --ignored live_github_check (the production path end to end).
    #[test] #[ignore] fn live_github_check() { match check_now(0).unwrap() { Some(m) => println!("newest signed native release: {} (sequence {})", m.version, m.sequence), None => println!("no native release is published") } }
    #[test] fn versions_dates_and_release_lists_are_strict() {
        assert!(version("0.9.20.0") < version("0.9.67.0") && version("0.9.3.0") < version("0.9.20.0"));
        for bad in ["0.9.20", "0.9.020.0", "1.2.3.65536", "a.b.c.d", "0.9.20.0.1"] { assert!(version(bad).is_none(), "{bad}"); }
        assert_eq!(utc_seconds("1970-01-01T00:00:00Z"), Some(0)); assert_eq!(utc_seconds("2026-11-02T01:35:28.7438646+00:00"), Some(1_793_583_328));
        assert!(utc_seconds("2026-11-02T01:35:28+01:00").is_none());
        let rel = |tag: &str, draft: bool, pre: bool, assets: &[&str]| format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{pre},"published_at":"x","assets":[{}]}}"#, assets.iter().map(|a| format!(r#"{{"name":"{a}","browser_download_url":"https://github.com/isvex/Raijin/releases/download/{tag}/{a}"}}"#)).collect::<Vec<_>>().join(","));
        let ok = |v: &str| rel(&format!("native-v{v}"), false, false, &["raijin-update.json", &format!("Raijin-{v}-win-x64.zip")]);
        let list = |items: Vec<String>| json::parse(&format!("[{}]", items.join(","))).unwrap();
        let pick = |items: Vec<String>| newest_release(&list(items), REPOSITORY, "https://github.com").unwrap();
        assert_eq!(pick(vec![rel("v0.9.20.0", false, false, &["legacy-update.json", "Legacy-0.9.20.0-win-x64.zip"])]), None); // The WPF line is not native
        let tag = |p: Option<(String, String)>| p.map(|(t, _)| t);
        assert_eq!(tag(pick(vec![ok("0.10.0.0"), ok("0.10.2.0"), ok("0.10.1.0")])).as_deref(), Some("native-v0.10.2.0"));
        assert_eq!(tag(pick(vec![ok("0.10.0.0"), rel("native-v0.10.5.0", false, true, &["raijin-update.json", "Raijin-0.10.5.0-win-x64.zip"]), rel("native-v0.10.6.0", true, false, &["raijin-update.json", "Raijin-0.10.6.0-win-x64.zip"])])).as_deref(), Some("native-v0.10.0.0"));
        // The public label comes only from a strictly formed release title; anything else falls back to no label.
        let titled = |title: &str| format!(r#"{{"tag_name":"native-v0.10.1.0","name":"{title}","draft":false,"prerelease":false,"published_at":"x","assets":[{{"name":"raijin-update.json","browser_download_url":"https://github.com/isvex/Raijin/releases/download/native-v0.10.1.0/raijin-update.json"}},{{"name":"Raijin-0.10.1.0-win-x64.zip","browser_download_url":"https://github.com/isvex/Raijin/releases/download/native-v0.10.1.0/Raijin-0.10.1.0-win-x64.zip"}}]}}"#);
        assert_eq!(pick(vec![titled("Raijin 0.9.3.1")]), Some(("native-v0.10.1.0".into(), "0.9.3.1".into())));
        for bad in ["Raijin 0.9.3.1 (fix)", "Raijin <b>9</b>", "Raijin 1", "Other 0.9.3", ""] { assert_eq!(pick(vec![titled(bad)]).unwrap().1, "", "{bad}"); }
        assert!(version("0.9.71.0") < version("0.10.0.0") && version("0.9.20.0") < version("0.10.0.0")); // The approved epoch orders above both lanes
        assert_eq!(pick(vec![rel("native-v0.10.1.0", false, false, &["raijin-update.json"]), rel("native-v0.10.2.0", false, false, &["raijin-update.json", "raijin-update.json", "Raijin-0.10.2.0-win-x64.zip"])]), None); // missing or duplicated assets
        assert_eq!(display("0.9.67.0"), "0.9.67");
        assert!(plain_name("Assets") && !plain_name("..") && !plain_name(".raijin-update-old") && !plain_name("a\\b"));
    }
}

#[cfg(test)]
mod minimum_tests {
    use super::*;
    #[test]
    fn an_update_this_pc_cannot_run_is_not_offered() {
        let m = Manifest { version: "0.10.1.0".into(), tag: String::new(), sequence: 1, package: String::new(), sha256: String::new(), size: 1, envelope: Vec::new(), label: String::new(), min_windows: 19045, min_engine: 155 };
        assert!(unmet(&m, 19045, "155.0.1.2").is_none() && unmet(&m, 26200, "158.0.0.0").is_none());
        assert!(unmet(&m, 19044, "158.0.0.0").is_some_and(|w| w.contains("19045")));
        assert!(unmet(&m, 26200, "154.0.4258.31").is_some_and(|w| w.contains("155")));
        assert!(unmet(&m, 0, "").is_none(), "unreadable values do not block");
        assert!(windows_build() >= 19041);
    }
}
