// Filter-list maintenance worker (ADR 0056), replacing the bundled .NET helper: `RaijinNative.exe --maintenance ...` is a
// short-lived child of the running browser (never resident, no CLR, no 77 MB runtime). It reads the owned public-rule cache,
// refreshes the publisher lists when due (the six-hour success / one-hour attempt cadence), and writes the verified
// `native-rules.snapshot` that the browser loads. All files keep the formats and recovery rules of the WPF shell's
// AtomicJsonFile/NativePublicRuleCache/NativeSupplementStore/NativeUpdateCadence, so existing profiles and tests carry over.
// Exit codes (as before): 0 current, 1 deferred, 2 another worker holds the lease, 3 refused to start, 4 cancelled,
// 5 finished but the core update was deferred or is stale, 6 some supplements are out of date.
use crate::json::{self, Value};
use crate::publisher::{self as p, Fault, Input, R};
use crate::{maintenance, net, protection};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::time::{Duration, Instant};

const RULES_FILE: &str = "public-rules.json";
const SUPPLEMENT_FILE: &str = "supplement-lists.json";
const SUPPLEMENT_INDEX: &str = "supplement-index.json";
const ATTEMPT_FILE: &str = "public-update-attempt.json";
const SNAPSHOT: &str = "native-rules.snapshot";
const CACHE_LIMIT: usize = 24 * 1024 * 1024;
const FIRST_FLOOR: u64 = 202001010000;
const NEVER: i64 = i64::MIN / 2; // DateTimeOffset.MinValue: "never checked"
const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(8 * 60);
pub const WORKER_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[link(name = "kernel32")] unsafe extern "system" {
    fn ReplaceFileW(replaced: *const u16, replacement: *const u16, backup: *const u16, flags: u32, exclude: *mut c_void, reserved: *mut c_void) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn GetProcessTimes(p: *mut c_void, creation: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn QueryFullProcessImageNameW(h: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

// --- Small decoders -----------------------------------------------------------------------------------------------------
use crate::csp::base64 as b64_encode;
// Exact base64 only (padding in place, no whitespace): what System.Text.Json writes and its reader accepts.
pub(crate) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes(); if b.len() % 4 != 0 { return None; }
    let pad = if b.ends_with(b"==") { 2 } else if b.ends_with(b"=") { 1 } else { 0 };
    let val = |c: u8| -> Option<u32> { Some(match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None } as u32) };
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for (i, q) in b.chunks(4).enumerate() {
        let last = i == b.len() / 4 - 1; let n = if last { 4 - pad } else { 4 };
        let mut acc = 0u32; for k in 0..4 { acc = acc << 6 | if k < n { val(q[k])? } else { 0 }; }
        out.push((acc >> 16) as u8); if n > 2 { out.push((acc >> 8) as u8); } if n > 3 { out.push(acc as u8); }
    }
    Some(out)
}
fn iso(unix: i64) -> String { p::iso_text(unix) }
fn now() -> i64 { maintenance::now() as i64 }
// Owned tests only (--test-open-file): why a run ended as it did. Nothing is written in normal use.
fn note(filters: &Path, text: &str) { if net::loopback_tests() { let _ = std::fs::write(filters.join("worker-note.txt"), text); } }
fn bad<T>(m: &str) -> R<T> { p::invalid(m) }

// --- Files (AtomicJsonFile / BoundedFile) ----------------------------------------------------------------------------------
fn reject_link(path: &Path) -> R<()> {
    if let Ok(m) = std::fs::symlink_metadata(path) { if m.file_attributes() & 0x400 != 0 { return bad("Host data files cannot be symbolic links or reparse points."); } } Ok(())
}
fn check_parents(path: &Path) -> R<()> { for a in path.ancestors() { reject_link(a)?; } Ok(()) }
fn wide(p: &Path) -> Vec<u16> { crate::webview::wide(&p.to_string_lossy()) }
fn bak(path: &Path) -> PathBuf { let mut s = path.as_os_str().to_owned(); s.push(".bak"); PathBuf::from(s) }
// The JSON text of a file: a UTF-8 byte-order mark is dropped, UTF-16 is converted (BoundedFile.JsonContent).
pub(crate) fn json_content(bytes: &[u8]) -> Vec<u8> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { return bytes[3..].to_vec(); }
    let units = |le: bool| -> Vec<u16> { bytes[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect() };
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) { return char::decode_utf16(units(bytes[0] == 0xFF)).map(|c| c.unwrap_or('\u{FFFD}')).collect::<String>().into_bytes(); }
    bytes.to_vec()
}
fn read_bounded(path: &Path, limit: usize) -> R<Vec<u8>> { maintenance::read_bounded(path, limit).map_err(|e| if e.contains("bound") || e.contains("Reparse") { Fault::Invalid(e) } else { Fault::Io(e) }) }
fn read_valid(path: &Path, limit: usize, validate: &dyn Fn(&[u8]) -> R<()>) -> R<Vec<u8>> {
    reject_link(path)?; let bytes = read_bounded(path, limit)?; validate(&json_content(&bytes))?; Ok(bytes)
}
// None when neither the file nor its backup exists; a damaged primary is recovered from the backup.
fn atomic_read(path: &Path, limit: usize, validate: &dyn Fn(&[u8]) -> R<()>) -> R<Option<Vec<u8>>> {
    if !path.exists() && !bak(path).exists() { return Ok(None); }
    match read_valid(path, limit, validate) { Ok(b) => Ok(Some(b)), Err(_) => read_valid(&bak(path), limit, validate).map(Some) }
}
// Returns false when identical bytes need no write.
fn atomic_write(path: &Path, bytes: &[u8], limit: usize, validate: &dyn Fn(&[u8]) -> R<()>, protect_existing: bool) -> R<bool> {
    if bytes.len() > limit { return bad("The JSON file exceeds its supported size."); }
    validate(&json_content(bytes))?;
    let path = std::path::absolute(path)?; let folder = path.parent().ok_or_else(|| Fault::Invalid("No folder".into()))?.to_path_buf();
    std::fs::create_dir_all(&folder)?; reject_link(&folder)?; reject_link(&path)?; reject_link(&bak(&path))?;
    let exists = path.exists(); let (mut valid_primary, mut current): (bool, Option<Vec<u8>>) = (false, None);
    if exists && protect_existing {
        match read_valid(&path, limit, validate) { Ok(c) => { valid_primary = true; current = Some(c); } Err(_) => current = Some(read_valid(&bak(&path), limit, validate)?) }
    } else if !exists && protect_existing && bak(&path).exists() { current = Some(read_valid(&bak(&path), limit, validate)?); }
    if valid_primary && current.as_deref() == Some(bytes) { return Ok(false); }
    let temp = folder.join(format!(".raijin-write-{}.tmp", unique()));
    let result = (|| -> R<()> {
        { use std::io::Write; let mut f = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(&temp)?; f.write_all(bytes)?; f.sync_all()?; }
        if exists {
            let backup = if !protect_existing { None } else if valid_primary { Some(bak(&path)) } else { Some(PathBuf::from(format!("{}.unreadable-{}", path.display(), unique()))) };
            let b = backup.as_ref().map(|b| wide(b));
            if unsafe { ReplaceFileW(wide(&path).as_ptr(), wide(&temp).as_ptr(), b.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()), 0, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 { return Err(Fault::Io("The file could not be replaced.".into())); }
        } else if unsafe { MoveFileExW(wide(&temp).as_ptr(), wide(&path).as_ptr(), 0) } == 0 { return Err(Fault::Io("The file could not be created.".into())); } // No overwrite if another writer created it
        Ok(())
    })();
    let _ = std::fs::remove_file(&temp); result.map(|_| true)
}
fn unique() -> String { use std::sync::atomic::{AtomicU64, Ordering}; static N: AtomicU64 = AtomicU64::new(0); format!("{:x}{:x}{:x}", std::process::id(), now(), N.fetch_add(1, Ordering::Relaxed)) }

// --- Public-rule cache (NativePublicRuleCache) -----------------------------------------------------------------------------
#[derive(Debug)] pub struct RuleState { pub easy: u64, pub privacy: u64, pub checked: i64, pub rules: Vec<u8>, clock_corrected: bool }
fn number(v: &Value, key: &str) -> Option<u64> { v.get(key)?.num().filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n < 9e15).map(|n| n as u64) }
pub(crate) fn parse_cache(content: &[u8], at: i64) -> R<RuleState> {
    let bad_cache = || Fault::Invalid("Public cache integrity/version".into());
    let text = std::str::from_utf8(content).map_err(|_| bad_cache())?; let v = json::parse_limited(text, CACHE_LIMIT * 2, 1000).ok_or_else(|| Fault::Invalid("Public cache schema".into()))?;
    let (schema, easy, privacy) = (number(&v, "Schema"), number(&v, "EasyList"), number(&v, "EasyPrivacy"));
    let checked = v.get("CheckedUtc").and_then(|s| s.str()).and_then(crate::appupdate::utc_seconds).ok_or_else(bad_cache)?;
    let rules = v.get("Rules").and_then(|s| s.str()).and_then(b64_decode).ok_or_else(bad_cache)?;
    let sha = v.get("Sha256").and_then(|s| s.str()).ok_or_else(bad_cache)?;
    let (Some(1), Some(easy), Some(privacy)) = (schema, easy, privacy) else { return Err(bad_cache()) };
    if rules.is_empty() || rules.len() > p::MAX_RULE_BYTES || easy < FIRST_FLOOR || privacy < FIRST_FLOOR || !p::sha256_upper(&rules).eq_ignore_ascii_case(sha) { return Err(bad_cache()); }
    Ok(RuleState { easy, privacy, checked: checked.min(at), rules, clock_corrected: checked > at })
}
fn cache_read(filters: &Path, min_easy: u64, min_privacy: u64) -> R<Option<RuleState>> {
    let at = now(); let Some(bytes) = atomic_read(&filters.join(RULES_FILE), CACHE_LIMIT, &|c| parse_cache(c, at).map(|_| ()))? else { return Ok(None) };
    let s = parse_cache(&json_content(&bytes), at)?;
    if s.easy < min_easy || s.privacy < min_privacy { return bad("Public list rollback refused"); } Ok(Some(s))
}
fn checked_rules(
    saved: R<Option<RuleState>>,
    bundled: &impl Fn() -> R<Vec<u8>>,
    canary: &impl Fn(&[u8]) -> R<()>,
) -> R<(Option<RuleState>, Vec<u8>)> {
    if let Ok(Some(state)) = saved {
        match p::upgrade_legacy(&state.rules, bundled).and_then(|rules| { canary(&rules)?; Ok(rules) }) {
            Ok(rules) => return Ok((Some(state), rules)),
            Err(Fault::Cancelled) => return Err(Fault::Cancelled),
            Err(_) => {}
        }
    }
    let rules = bundled()?;
    canary(&rules)?;
    Ok((None, rules))
}
fn cache_commit(filters: &Path, rules: &[u8], easy: u64, privacy: u64, at: i64) -> R<()> {
    // An unreadable or invalid cache is replaced without a backup; a real I/O failure stops the update (as WPF).
    let (prior, preserve) = match cache_read(filters, 0, 0) { Ok(s) => (s, true), Err(Fault::Invalid(_)) => (None, false), Err(e) => return Err(e) };
    if prior.as_ref().is_some_and(|s| easy < s.easy || privacy < s.privacy) { return bad("Public list rollback refused"); }
    std::fs::create_dir_all(filters)?; reject_link(filters)?;
    let json = format!("{{\"Schema\":1,\"EasyList\":{easy},\"EasyPrivacy\":{privacy},\"CheckedUtc\":\"{}\",\"Sha256\":\"{}\",\"Rules\":\"{}\"}}", iso(at), p::sha256_upper(rules), b64_encode(rules));
    let when = now(); atomic_write(&filters.join(RULES_FILE), json.as_bytes(), CACHE_LIMIT, &|c| parse_cache(c, when).map(|_| ()), preserve).map(|_| ())
}

// --- Supplement store (NativeSupplementStore) -------------------------------------------------------------------------------
#[derive(Debug)] pub struct Kept { pub version: u64, pub data: Vec<u8>, checked: Option<i64> }
fn supplement_ok(id: &str) -> bool { p::is_supplement(id) }
pub(crate) fn parse_supplements(content: &[u8]) -> R<HashMap<String, Kept>> {
    let e = || Fault::Invalid("Supplement integrity".into());
    let v = json::parse_limited(std::str::from_utf8(content).map_err(|_| e())?, CACHE_LIMIT * 2, 1000).ok_or_else(|| Fault::Invalid("Supplement schema".into()))?;
    let lists = v.get("Lists").and_then(|l| l.arr()).ok_or_else(|| Fault::Invalid("Supplement schema".into()))?;
    if number(&v, "Schema") != Some(1) || lists.len() > 16 { return bad("Supplement schema"); }
    let mut out = HashMap::new();
    for l in lists {
        let id = l.get("Id").and_then(|s| s.str()).ok_or_else(e)?; let version = number(l, "Version").ok_or_else(e)?;
        let data = l.get("Data").and_then(|s| s.str()).and_then(b64_decode).ok_or_else(e)?; let sha = l.get("Sha256").and_then(|s| s.str()).ok_or_else(e)?;
        if data.len() < 100 || data.len() > 8 * 1024 * 1024 || version < FIRST_FLOOR || !p::sha256_upper(&data).eq_ignore_ascii_case(sha) || !supplement_ok(id) { return Err(e()); }
        let checked = l.get("CheckedUtc").and_then(Value::str).and_then(crate::appupdate::utc_seconds);
        out.insert(id.to_string(), Kept { version, data, checked });
    }
    Ok(out)
}
fn supplements_read(filters: &Path) -> HashMap<String, Kept> {
    match atomic_read(&filters.join(SUPPLEMENT_FILE), CACHE_LIMIT, &|c| parse_supplements(c).map(|_| ())) { Ok(Some(b)) => parse_supplements(&json_content(&b)).unwrap_or_default(), _ => HashMap::new() }
}
pub(crate) fn parse_index(content: &[u8]) -> R<HashMap<String, u64>> {
    let e = || Fault::Invalid("Supplement index".into());
    let v = json::parse_limited(std::str::from_utf8(content).map_err(|_| e())?, 64 * 1024, 1000).ok_or_else(e)?;
    let Value::Obj(items) = v else { return Err(e()) }; if items.len() > 16 { return Err(e()); }
    let mut out = HashMap::new();
    for (k, n) in items { let n = n.num().filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n < 9e15).ok_or_else(e)? as u64; if n < FIRST_FLOOR || !supplement_ok(&k) { return Err(e()); } out.insert(k, n); }
    Ok(out)
}
// Start-up needs only the version floors: the few-hundred-byte index, else the full store.
fn supplement_versions(filters: &Path) -> HashMap<String, u64> {
    if let Ok(Some(b)) = atomic_read(&filters.join(SUPPLEMENT_INDEX), 64 * 1024, &|c| parse_index(c).map(|_| ())) { if let Ok(m) = parse_index(&json_content(&b)) { return m; } }
    supplements_read(filters).into_iter().map(|(k, v)| (k, v.version)).collect()
}
fn supplements_commit(filters: &Path, lists: &[(&str, u64, &[u8], Option<i64>)]) -> R<()> {
    let prior = supplements_read(filters);
    for (id, version, data, _) in lists { if !p::local_version(data) && prior.get(*id).is_some_and(|o| *version < o.version) { return bad("Supplement rollback refused"); } }
    std::fs::create_dir_all(filters)?; reject_link(filters)?;
    let items: Vec<String> = lists.iter().map(|(id, v, d, checked)| {
        let checked = checked.map_or_else(|| "null".to_string(), |stamp| json::quote(&iso(stamp)));
        format!("{{\"Id\":\"{id}\",\"Version\":{v},\"Sha256\":\"{}\",\"Data\":\"{}\",\"CheckedUtc\":{checked}}}", p::sha256_upper(d), b64_encode(d))
    }).collect();
    atomic_write(&filters.join(SUPPLEMENT_FILE), format!("{{\"Schema\":1,\"Lists\":[{}]}}", items.join(",")).as_bytes(), CACHE_LIMIT, &|c| parse_supplements(c).map(|_| ()), !prior.is_empty())?;
    let index: Vec<String> = lists.iter().map(|(id, v, _, _)| format!("\"{id}\":{v}")).collect();
    atomic_write(&filters.join(SUPPLEMENT_INDEX), format!("{{{}}}", index.join(",")).as_bytes(), 64 * 1024, &|c| parse_index(c).map(|_| ()), false).map(|_| ())
}
fn retained_supplement(spec: &'static p::Spec, kept: &Kept, floor: Option<u64>, at: i64) -> R<Input> {
    if p::version(&kept.data, at)? != kept.version { return bad("Stored supplement version changed"); }
    if !p::local_version(&kept.data) && floor.is_some_and(|floor| kept.version < floor) { return bad("Stored supplement version rollback refused"); }
    p::combine_trusted(&[&kept.data], &[spec.id.starts_with("ubo-")], Some(&[spec.minimum]), at)?;
    Ok(Input { spec, data: kept.data.clone(), version: kept.version })
}
fn supplement_outdated(id: &str, checked: Option<i64>, at: i64) -> bool {
    let days = if id == "urlhaus" { 7 } else { 30 };
    checked.is_none_or(|stamp| at.saturating_sub(stamp) >= days * 86400)
}

// --- Cadence (NativeUpdateCadence): six hours after a success, one hour after an attempt ---------------------------------------
fn recent(at: i64, stamp: i64, delay: i64) -> bool { stamp <= at + 300 && at - stamp < delay }
fn is_due(at: i64, last_success: i64, last_attempt: i64) -> bool { !recent(at, last_success, 6 * 3600) && !recent(at, last_attempt, 3600) }
pub(crate) fn parse_attempt(content: &[u8]) -> R<i64> {
    let e = || Fault::Invalid("Update cadence state".into());
    let v = json::parse_limited(std::str::from_utf8(content).map_err(|_| e())?, 4096, 100).ok_or_else(e)?;
    let t = v.get("AttemptUtc").and_then(|s| s.str()).and_then(crate::appupdate::utc_seconds).ok_or_else(e)?;
    if number(&v, "Schema") != Some(1) || t > now() + 300 { return Err(e()); } Ok(t)
}
fn read_attempt(filters: &Path) -> i64 { match atomic_read(&filters.join(ATTEMPT_FILE), 4096, &|c| parse_attempt(c).map(|_| ())) { Ok(Some(b)) => parse_attempt(&json_content(&b)).unwrap_or(NEVER), _ => NEVER } }
pub fn next_check(filters: &Path, last_success: i64, at: i64) -> i64 {
    let attempt = read_attempt(filters); let mut next = at;
    if last_success <= at + 300 && at - last_success < 6 * 3600 { next = last_success + 6 * 3600; }
    if attempt <= at + 300 && at - attempt < 3600 && attempt + 3600 > next { next = attempt + 3600; }
    // Between full refreshes the worker comes back hourly for the quick-fixes probe (only once a validator for it is stored).
    if validators_read(filters).contains_key("ubo-quickfixes") { next = next.min(last_success.max(attempt).saturating_add(3600).max(at)); }
    next
}
// Hourly between the six-hour refreshes (uBO's own diff cadence is about five hours; its authors answer YouTube's ad-blocker checks in quick-fixes):
// one conditional request for quick-fixes. "Not modified" (a few hundred bytes) ends it; a changed list starts the full refresh now. Without a stored
// validator for the exact kept copy there is no probe and the six-hour cadence alone applies.
fn quick_fixes_changed(filters: &Path, deadline: Instant) -> bool {
    let Some(spec) = p::ALL.iter().find(|s| s.id == "ubo-quickfixes") else { return false };
    let (validators, kept, url) = (validators_read(filters), supplements_read(filters), list_url(spec));
    let Some(v) = usable(&validators, &kept, spec.id, &url) else { return false };
    match download(&url, Some(v), deadline) {
        Ok(Got::Body { bytes, modified, .. }) => p::normalize_supplement(&bytes, modified, now()).is_ok_and(|d| !p::sha256_upper(&d).eq_ignore_ascii_case(&v.sha)),
        _ => false,
    }
}
fn try_begin(filters: &Path, last_success: i64, at: i64, deadline: Instant) -> R<bool> {
    let attempt = read_attempt(filters);
    if !is_due(at, last_success, attempt) {
        if recent(at, last_success, 3600) || recent(at, attempt, 3600) || !validators_read(filters).contains_key("ubo-quickfixes") { return Ok(false); }
        // The probe counts as an attempt, so it runs at most hourly (a full refresh may then start up to an hour after its six-hour mark).
        std::fs::create_dir_all(filters)?; reject_link(filters)?;
        atomic_write(&filters.join(ATTEMPT_FILE), format!("{{\"Schema\":1,\"AttemptUtc\":\"{}\"}}", iso(at)).as_bytes(), 4096, &|c| parse_attempt(c).map(|_| ()), false)?;
        return Ok(quick_fixes_changed(filters, deadline));
    }
    std::fs::create_dir_all(filters)?; reject_link(filters)?;
    atomic_write(&filters.join(ATTEMPT_FILE), format!("{{\"Schema\":1,\"AttemptUtc\":\"{}\"}}", iso(at)).as_bytes(), 4096, &|c| parse_attempt(c).map(|_| ()), false)?; Ok(true)
}

// --- Snapshot the browser loads (RAIJIN02) ---------------------------------------------------------------------------------
pub fn snapshot_bytes(rules: &[u8], easy: u64, privacy: u64, checked: i64, next: i64) -> Vec<u8> {
    let mut head = b"RAIJIN02".to_vec();
    head.extend((easy as i64).to_le_bytes()); head.extend((privacy as i64).to_le_bytes());
    head.extend((if checked == NEVER { 0 } else { checked }).to_le_bytes()); head.extend(next.to_le_bytes()); head.extend((rules.len() as i32).to_le_bytes());
    let mut signed = head.clone(); signed.extend_from_slice(rules);
    head.extend(p::sha256_upper(&signed).as_bytes()); head.extend_from_slice(rules); head
}
fn valid_snapshot(path: &Path) -> bool {
    read_bounded(path, p::MAX_RULE_BYTES + 108).ok().is_some_and(|b| b.len() >= 109 && &b[..8] == b"RAIJIN02" && i32::from_le_bytes(b[40..44].try_into().unwrap()) as usize == b.len() - 108 && {
        let mut signed = b[..44].to_vec(); signed.extend_from_slice(&b[108..]); p::sha256_upper(&signed).as_bytes() == &b[44..108].to_ascii_uppercase()[..]
    })
}
fn write_snapshot(filters: &Path, rules: &[u8], easy: u64, privacy: u64, checked: i64, next: i64) -> R<()> {
    let path = filters.join(SNAPSHOT); check_parents(filters)?; reject_link(&path)?; reject_link(&bak(&path))?;
    let bytes = snapshot_bytes(rules, easy, privacy, checked, next); let temp = filters.join(format!(".native-snapshot-{}", unique()));
    let result = (|| -> R<()> {
        { use std::io::Write; let mut f = std::fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(&temp)?; f.write_all(&bytes)?; f.sync_all()?; }
        if path.exists() {
            let b = if valid_snapshot(&path) { Some(wide(&bak(&path))) } else { None };
            if unsafe { ReplaceFileW(wide(&path).as_ptr(), wide(&temp).as_ptr(), b.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()), 0, std::ptr::null_mut(), std::ptr::null_mut()) } == 0 { return Err(Fault::Io("The snapshot could not be replaced.".into())); }
        } else if unsafe { MoveFileExW(wide(&temp).as_ptr(), wide(&path).as_ptr(), 0) } == 0 { return Err(Fault::Io("The snapshot could not be created.".into())); }
        Ok(())
    })();
    let _ = std::fs::remove_file(&temp); result
}

// --- Network ---------------------------------------------------------------------------------------------------------------
// Owned tests only (--test-open-file): a loopback publisher stand-in serves /<list id>. Otherwise always the real address.
fn list_url_for(spec: &p::Spec, owned_test: bool, base: Option<&str>) -> String {
    match base { Some(b) if owned_test && b.starts_with("http://127.0.0.1:") => format!("{b}/{}", spec.id), _ => spec.url.to_string() }
}
fn list_url(spec: &p::Spec) -> String { list_url_for(spec, net::loopback_tests(), if cfg!(feature = "fault-injection") { std::env::var("RAIJIN_TEST_LISTS_BASE").ok() } else { None }.as_deref()) }
// The included file of a list: its published address, or `<stand-in>-include` when the list itself came from the test stand-in.
fn include_address(spec: &p::Spec, address: &str, list: &str) -> String { if list == spec.url { address.to_string() } else { format!("{list}-include") } }
// A response: a body (with its publisher validators), or "not modified" for a conditional request.
enum Got { Body { bytes: Vec<u8>, modified: Option<i64>, etag: Option<String>, modified_text: Option<String> }, NotModified }
fn download(url: &str, conditional: Option<&Validator>, refresh_deadline: Instant) -> R<Got> {
    let limit = if cfg!(feature = "fault-injection") && net::loopback_tests() {
        std::env::var("RAIJIN_TEST_LIST_TIMEOUT_MS").ok().and_then(|value| value.parse::<u64>().ok())
            .filter(|ms| (1..=1000).contains(ms)).map(Duration::from_millis).unwrap_or(LIST_TIMEOUT)
    } else { LIST_TIMEOUT };
    let deadline = (Instant::now() + limit).min(refresh_deadline);
    let host = url.strip_prefix("https://").and_then(|r| r.split('/').next()).unwrap_or("").to_string();
    let (mut body, mut meta) = (Vec::new(), net::Meta::default());
    if let Some(v) = conditional { meta.if_none_match = v.etag.clone(); meta.if_modified_since = v.modified.clone(); }
    let outcome = net::fetch_ex(url, &[host.as_str()], 8 * 1024 * 1024, None, &mut |c| {
        if Instant::now() >= deadline { return Err("Filter download timed out.".into()); }
        body.extend_from_slice(c);
        Ok(())
    }, "Raijin/1.0 (filter-maintenance)", &mut meta);
    if Instant::now() >= deadline { return Err(Fault::Cancelled); }
    match outcome {
        Ok(net::Fetched::Body(_)) => {}
        Ok(net::Fetched::Redirect(_)) => return bad("Unexpected filter address"),
        Err(e) => return Err(Fault::Io(e)),
    }
    if meta.not_modified { return Ok(Got::NotModified); }
    if meta.encoded { return bad("Filter response bound"); }
    Ok(Got::Body { bytes: body, modified: meta.last_modified, etag: meta.etag, modified_text: meta.modified_text })
}

// --- Conditional refresh (ADR 0079): one source, its validators bound to the exact stored copy they describe ------------------
// `ubo-filters` (GitHub Pages: strong ETag + Last-Modified, 304 verified; the largest separately stored supplement) and `ubo-quickfixes` (same host;
// the list uBO's authors answer YouTube's ad-blocker checks in, probed hourly between full refreshes, see `quick_fixes_changed`). A
// validator names the request address and the SHA-256 and version of the normalized copy in the supplement store; it is used
// only while that exact copy is present, and a 304 is accepted only after that copy passes the same checks as a download.
const VALIDATORS: &str = "supplement-validators.json";
const VALIDATOR_LIMIT: usize = 4096;
const CONDITIONAL: &[&str] = &["ubo-filters", "ubo-quickfixes"];
#[derive(Clone, Debug, PartialEq)] pub(crate) struct Validator { url: String, etag: Option<String>, modified: Option<String>, sha: String, version: u64 }
pub(crate) fn parse_validators(content: &[u8]) -> R<HashMap<String, Validator>> {
    let e = || Fault::Invalid("Validator store".into());
    let v = json::parse_limited(std::str::from_utf8(content).map_err(|_| e())?, VALIDATOR_LIMIT, 100).ok_or_else(e)?;
    let lists = v.get("Lists").and_then(|l| l.arr()).ok_or_else(e)?;
    if number(&v, "Schema") != Some(1) || lists.len() > CONDITIONAL.len() { return Err(e()); }
    let mut out = HashMap::new();
    for l in lists {
        let id = l.get("Id").and_then(|s| s.str()).ok_or_else(e)?; let version = number(l, "Version").ok_or_else(e)?;
        let url = l.get("Url").and_then(|s| s.str()).ok_or_else(e)?.to_string(); let sha = l.get("Sha256").and_then(|s| s.str()).ok_or_else(e)?.to_ascii_uppercase();
        let text = |k: &str, etag: bool| -> R<Option<String>> { match l.get(k) { None | Some(Value::Null) => Ok(None), Some(s) => s.str().filter(|s| net::validator_ok(s, etag)).map(|s| Some(s.to_string())).ok_or_else(e) } };
        let (etag, modified) = (text("ETag", true)?, text("LastModified", false)?);
        if !CONDITIONAL.contains(&id) || out.contains_key(id) || url.len() > 512 || p::spec(id).is_none() || version < FIRST_FLOOR || sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) || (etag.is_none() && modified.is_none()) { return Err(e()); }
        out.insert(id.to_string(), Validator { url, etag, modified, sha, version });
    }
    Ok(out)
}
fn validators_read(filters: &Path) -> HashMap<String, Validator> {
    match atomic_read(&filters.join(VALIDATORS), VALIDATOR_LIMIT, &|c| parse_validators(c).map(|_| ())) { Ok(Some(b)) => parse_validators(&json_content(&b)).unwrap_or_default(), _ => HashMap::new() }
}
fn validators_commit(filters: &Path, list: &[(&str, &Validator)]) -> R<()> {
    let q = |s: &Option<String>| s.as_ref().map_or("null".to_string(), |v| json::quote(v));
    let items: Vec<String> = list.iter().map(|(id, v)| format!("{{\"Id\":\"{id}\",\"Url\":{},\"ETag\":{},\"LastModified\":{},\"Sha256\":\"{}\",\"Version\":{}}}", json::quote(&v.url), q(&v.etag), q(&v.modified), v.sha, v.version)).collect();
    // No backup: a lost or stale validator only costs one unconditional download.
    atomic_write(&filters.join(VALIDATORS), format!("{{\"Schema\":1,\"Lists\":[{}]}}", items.join(",")).as_bytes(), VALIDATOR_LIMIT, &|c| parse_validators(c).map(|_| ()), false).map(|_| ())
}
// The validator to send, only for the conditional source, the same address, and the exact stored copy it was recorded for.
fn usable<'a>(validators: &'a HashMap<String, Validator>, kept: &HashMap<String, Kept>, id: &str, url: &str) -> Option<&'a Validator> {
    let v = validators.get(id).filter(|_| CONDITIONAL.contains(&id))?; let k = kept.get(id)?;
    (v.url == url && v.version == k.version && p::sha256_upper(&k.data).eq_ignore_ascii_case(&v.sha)).then_some(v)
}

// --- The worker ------------------------------------------------------------------------------------------------------------
struct Parent(*mut c_void);
fn verify_parent(pid: u32, start: u64) -> Option<Parent> {
    unsafe {
        let h = OpenProcess(0x1000 | 0x0010_0000, 0, pid); if h.is_null() { return None; } // QUERY_LIMITED_INFORMATION | SYNCHRONIZE
        let (mut creation, mut exit, mut kernel, mut user) = (0u64, 0u64, 0u64, 0u64);
        let mut buf = [0u16; 1024]; let mut n = 1024u32;
        let ok = WaitForSingleObject(h, 0) == 0x102 && GetProcessTimes(h, &mut creation, &mut exit, &mut kernel, &mut user) != 0 && creation == start
            && QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0 && {
                let theirs = std::fs::canonicalize(String::from_utf16_lossy(&buf[..n as usize])).ok(); let ours = std::env::current_exe().ok().and_then(|e| std::fs::canonicalize(e).ok());
                matches!((theirs, ours), (Some(a), Some(b)) if a.as_os_str().eq_ignore_ascii_case(b.as_os_str()))
            };
        if ok { Some(Parent(h)) } else { CloseHandle(h); None }
    }
}
// A cancelled or timed-out worker simply ends: every file it writes is replaced atomically, so there is nothing to undo.
fn watchdog(parent: Option<usize>) {
    let started = Instant::now();
    std::thread::spawn(move || loop {
        if parent.is_some_and(|h| unsafe { WaitForSingleObject(h as *mut c_void, 0) } != 0x102) { std::process::exit(4); }
        if started.elapsed() >= WORKER_TIMEOUT { eprintln!("Filter maintenance deferred; refresh timed out."); std::process::exit(5); }
        std::thread::sleep(Duration::from_millis(250));
    });
}
pub fn worker_main(args: &[String]) -> i32 {
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let Some(data) = arg("--normal-data-dir") else { return 3 };
    net::LOOPBACK_TESTS.store(net::test_hooks(args.iter().any(|a| a == "--test-open-file")), std::sync::atomic::Ordering::Relaxed);
    let export_only = args.iter().any(|a| a == "--export-only");
    let parent = if export_only { None } else {
        let (Some(pid), Some(start)) = (arg("--parent").and_then(|v| v.parse::<u32>().ok()), arg("--parent-start").and_then(|v| v.parse::<u64>().ok())) else { return 3 };
        match verify_parent(pid, start) { Some(p) => Some(p), None => return 3 }
    };
    watchdog(parent.as_ref().map(|p| p.0 as usize));
    match run(Path::new(&data), export_only) {
        Ok(code) => code,
        Err(Fault::Cancelled) => 4,
        Err(e) => { eprintln!("Filter maintenance deferred; existing protection retained."); let _ = e; 1 }
    }
}
fn run(data_arg: &Path, export_only: bool) -> R<i32> {
    let data = std::path::absolute(data_arg)?;
    check_parents(&data)?; std::fs::create_dir_all(&data)?; check_parents(&data)?;
    let filters = data.join("NativeFilters"); std::fs::create_dir_all(&filters)?; check_parents(&filters)?;
    let lease_path = filters.join("native-maintenance.lock"); reject_link(&lease_path)?;
    let Ok(_lease) = std::fs::OpenOptions::new().read(true).write(true).create(true).share_mode(0).open(&lease_path) else { return Ok(2) };
    let dir = std::env::current_exe()?.parent().map(Path::to_path_buf).ok_or_else(|| Fault::Invalid("Program folder".into()))?;
    let assets = dir.join("Assets");
    let provenance = String::from_utf8(read_bounded(&assets.join("UnifiedRules.provenance.json"), 1024 * 1024)?).map_err(|_| Fault::Invalid("Provenance".into()))?;
    let (easy, privacy) = maintenance::floors(&provenance);
    let compiled_sha = json::parse(&provenance).and_then(|v| v.get("compiledSha256").and_then(|s| s.str().map(String::from))).ok_or_else(|| Fault::Invalid("Rule pin missing".into()))?;
    let bundled = || -> R<Vec<u8>> {
        let rules = read_bounded(&assets.join("UnifiedRules.txt"), p::MAX_RULE_BYTES)?;
        if !p::sha256_upper(&rules).eq_ignore_ascii_case(&compiled_sha) { return bad("Bundled rule integrity"); } Ok(rules)
    };
    // The same rules are compiled once per run: an hourly check that changes nothing used to compile them again before exporting them.
    let passed = std::cell::RefCell::new(String::new());
    let canary = |rules: &[u8]| -> R<()> {
        let hash = protection::sha256_hex(rules); if *passed.borrow() == hash { return Ok(()); }
        protection::canary(&dir, rules).map_err(Fault::Invalid)?; *passed.borrow_mut() = hash; Ok(())
    };
    let (mut deferred, mut stale, mut status) = (false, false, "Raijin Native Adblock");
    // --- Initialization (NativeProtection.InitializeAsync): a valid cache wins; anything wrong with it falls back to the bundled seed.
    let (easy_floor, privacy_floor) = (easy.max(202610140052), privacy.max(202610140052));
    let (state, active) = checked_rules(cache_read(&filters, easy_floor, privacy_floor), &bundled, &canary)?;
    if let Some(saved) = &state && saved.clock_corrected {
        cache_commit(&filters, &saved.rules, saved.easy, saved.privacy, saved.checked)?;
    }
    let (easy_floor, privacy_floor, last_check) = state.map_or((easy_floor, privacy_floor, NEVER), |s| (s.easy, s.privacy, s.checked));
    let versions = supplement_versions(&filters);
    let (active_hash, active_network) = (p::sha256_upper(&active), p::count_network_rules(&active));
    // --- Update check (NativeProtection.CheckUpdatesAsync)
    if !export_only {
        let deadline = Instant::now() + REFRESH_TIMEOUT;
        let outcome = (|| -> R<()> {
            if !try_begin(&filters, last_check, now(), deadline)? { return Ok(()); }
            let kept = supplements_read(&filters); let mut inputs: Vec<Input> = Vec::new();
            let mut checked = HashMap::new();
            let validators = validators_read(&filters); let mut fresh: HashMap<&str, Validator> = HashMap::new();
            for spec in p::ALL.iter() {
                if Instant::now() >= deadline { return Err(Fault::Cancelled); }
                let fetched = (|| -> R<Input> {
                    // The same integrity, size, coverage, version and rollback checks for a download and for a reused copy.
                    let accept = |bytes: Vec<u8>, modified: Option<i64>| -> R<Input> {
                        let bytes = if spec.id == "urlhaus" { p::strict_hosts(&bytes) } else { bytes }; let at = now();
                        let data = if spec.required { p::normalize(&bytes, modified, at)? } else { p::normalize_supplement(&bytes, modified, at)? };
                        let version = p::version(&data, at)?;
                        if !spec.required {
                            p::combine(&[data.as_slice()], Some(&[spec.minimum]), at)?;
                            if !p::local_version(&data) && versions.get(spec.id).is_some_and(|floor| version < *floor) { return bad("Supplement version rollback refused"); }
                        }
                        Ok(Input { spec, data, version })
                    };
                    let url = list_url(spec); let conditional = usable(&validators, &kept, spec.id, &url);
                    let got = match download(&url, conditional, deadline)? {
                        Got::NotModified => {
                            let reused = conditional.and_then(|v| kept.get(spec.id).map(|k| (v, k))).ok_or_else(|| Fault::Invalid("Unexpected 304".into())).and_then(|(v, k)| {
                                let input = retained_supplement(spec, k, versions.get(spec.id).copied(), now())?;
                                if input.version != v.version || !p::sha256_upper(&input.data).eq_ignore_ascii_case(&v.sha) { return bad("Reused copy changed"); } Ok(input)
                            });
                            match reused { Ok(i) => return Ok(i), Err(_) => download(&url, None, deadline)? } // the stored copy is unusable: one unconditional retry
                        }
                        body => body,
                    };
                    let Got::Body { bytes, modified, etag, modified_text } = got else { return bad("Unexpected 304") };
                    let bytes = match p::include_url(spec.id) {
                        Some(address) => {
                            let Got::Body { bytes: included, .. } = download(&include_address(spec, address, &url), None, deadline)? else { return bad("Unexpected 304") };
                            p::append_include(bytes, &included)?
                        }
                        None => bytes,
                    };
                    let input = accept(bytes, modified)?;
                    if CONDITIONAL.contains(&spec.id) && (etag.is_some() || modified_text.is_some()) { fresh.insert(spec.id, Validator { url, etag, modified: modified_text, sha: p::sha256_upper(&input.data), version: input.version }); }
                    Ok(input)
                })();
                match fetched {
                    Ok(i) => {
                        if !spec.required { checked.insert(spec.id, Some(now())); }
                        inputs.push(i);
                    }
                    Err(Fault::Cancelled) if Instant::now() >= deadline => return Err(Fault::Cancelled),
                    Err(e) if spec.required => return Err(e),
                    Err(e) => {
                        if e == Fault::Cancelled { deferred = true; }
                        if let Some(last) = kept.get(spec.id) {
                            match retained_supplement(spec, last, versions.get(spec.id).copied(), now()) {
                                Ok(input) => {
                                    stale |= supplement_outdated(spec.id, last.checked, now());
                                    checked.insert(spec.id, last.checked);
                                    inputs.push(input);
                                }
                                Err(_) => stale = true,
                            }
                        }
                    }
                }
            }
            let mut minimums: HashMap<String, u64> = versions.clone(); minimums.insert(p::EASYLIST.id.into(), easy_floor); minimums.insert(p::EASYPRIVACY.id.into(), privacy_floor);
            let update = p::prepare_set(&inputs, &minimums, Some(&active_hash), active_network, now())?;
            if Instant::now() >= deadline { return Err(Fault::Cancelled); }
            let at = now();
            if update.changed { canary(&update.rules)?; }
            cache_commit(&filters, &update.rules, update.easy, update.privacy, at)?;
            let supplements: Vec<_> = inputs.iter().filter(|i| !i.spec.required)
                .map(|i| (i.spec.id, i.version, i.data.as_slice(), checked[&i.spec.id])).collect();
            supplements_commit(&filters, &supplements)?;
            // Only after the copies are committed: each validator is bound to the copy now stored (a fresh one from this run, else the
            // previous one if it still describes the stored bytes). A failed write is harmless: the next run downloads once in full.
            let bound: Vec<(&str, &Validator)> = supplements.iter().filter_map(|(id, version, data, _)| {
                let sha = p::sha256_upper(data); fresh.get(id).or_else(|| validators.get(*id)).filter(|v| v.version == *version && v.sha.eq_ignore_ascii_case(&sha)).map(|v| (*id, v))
            }).collect();
            if !bound.is_empty() || filters.join(VALIDATORS).exists() { let _ = validators_commit(&filters, &bound); }
            status = if update.changed { "Raijin Native Adblock · lists updated" } else { "Raijin Native Adblock · lists current" };
            Ok(())
        })();
        if let Err(e) = outcome { note(&filters, &format!("update deferred: {}", e.message())); deferred = true; status = "Raijin Native Adblock · update deferred; existing rules retained"; }
    }
    // Export uses the same validation and bundled fallback as startup.
    // The configured publisher floors still gate export. A verified cache that
    // cannot be upgraded or compiled falls back to the verified bundled seed.
    let (state, rules) = checked_rules(Ok(cache_read(&filters, easy, privacy)?), &bundled, &canary)?;
    let checked = state.as_ref().map_or(NEVER, |s| s.checked);
    let next = next_check(&filters, checked, now());
    write_snapshot(&filters, &rules, state.as_ref().map_or(easy, |s| s.easy), state.as_ref().map_or(privacy, |s| s.privacy), checked, next)?;
    stale |= supplements_read(&filters).iter().any(|(id, list)| supplement_outdated(id, list.checked, now()));
    if stale { status = "Raijin Native Adblock · some lists out of date"; }
    else if deferred { status = "Raijin Native Adblock · update deferred"; }
    println!("{status}");
    Ok(if stale { 6 } else if checked == NEVER || now() - checked >= 6 * 3600 || deferred { 5 } else { 0 })
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn export_falls_back_when_a_cached_rule_set_fails_its_canary() {
        let saved = RuleState { easy: EASY, privacy: EASY, checked: 1, rules: rules("cached"), clock_corrected: false };
        let (state, actual) = checked_rules(Ok(Some(saved)), &|| Ok(rules("bundled")), &|data| {
            if data == rules("cached") { bad("canary") } else { Ok(()) }
        }).unwrap();
        assert!(state.is_none());
        assert_eq!(actual, rules("bundled"));
    }
    #[test] fn sparse_copies_and_outdated_supplements_are_detected_independently() {
        let at = now();
        let kept = Kept { version: EASY, data: format!("[Adblock Plus 2.0]\n! Version: {EASY}\n{}", "||s.example^\n".repeat(20)).into_bytes(), checked: Some(at) };
        assert!(retained_supplement(p::spec("ubo-filters").unwrap(), &kept, None, at).is_err());
        assert!(supplement_outdated("urlhaus", Some(at - 8 * 86400), at));
        assert!(!supplement_outdated("peter-lowe", Some(at - 8 * 86400), at));
        assert!(supplement_outdated("peter-lowe", None, at));
    }
    fn temp(name: &str) -> PathBuf {
        let d = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-filtermaint-{name}-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(&d).unwrap(); d
    }
    fn rules(tag: &str) -> Vec<u8> { format!("{}\n||{tag}.test^\n", p::MARKER).into_bytes() }
    const EASY: u64 = 202611020000;
    #[test] fn base64_round_trips_and_rejects_damage() {
        for n in 0..70usize { let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect(); let text = b64_encode(&data); assert_eq!(b64_decode(&text).unwrap(), data, "{n}"); }
        assert_eq!(b64_encode(b"Man"), "TWFu"); assert_eq!(b64_encode(b"Ma"), "TWE="); assert!(b64_decode("TWE").is_none() && b64_decode("TW!u").is_none() && b64_decode("T WFu").is_none());
    }
    #[test] fn a_damaged_file_is_recovered_from_its_backup_and_never_replaced_by_garbage() {
        let d = temp("atomic"); let path = d.join("file.json"); let ok = |b: &[u8]| -> R<()> { if b.starts_with(b"{") { Ok(()) } else { p::invalid("bad") } };
        assert!(atomic_read(&path, 1024, &ok).unwrap().is_none());
        assert!(atomic_write(&path, b"{\"a\":1}", 1024, &ok, true).unwrap()); assert!(!atomic_write(&path, b"{\"a\":1}", 1024, &ok, true).unwrap(), "identical bytes are not rewritten");
        assert!(atomic_write(&path, b"{\"a\":2}", 1024, &ok, true).unwrap()); assert_eq!(std::fs::read(bak(&path)).unwrap(), b"{\"a\":1}");
        std::fs::write(&path, b"garbage").unwrap(); assert_eq!(atomic_read(&path, 1024, &ok).unwrap().unwrap(), b"{\"a\":1}");
        assert!(atomic_write(&path, b"nope", 1024, &ok, true).is_err() && atomic_write(&path, &[b'{'; 2000], 1024, &ok, true).is_err());
        assert!(atomic_write(&path, b"{\"a\":3}", 1024, &ok, true).unwrap()); assert_eq!(std::fs::read(&path).unwrap(), b"{\"a\":3}"); // the unreadable primary was set aside, the good backup kept
        assert!(std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".unreadable-")));
        std::fs::write(&path, [0xEF, 0xBB, 0xBF, b'{', b'}']).unwrap(); assert!(read_valid(&path, 1024, &ok).is_ok(), "a UTF-8 byte-order mark is accepted");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test] fn the_rule_cache_round_trips_and_refuses_rollback_and_tampering() {
        let d = temp("cache"); let at = now();
        cache_commit(&d, &rules("one"), EASY, EASY, at).unwrap();
        let s = cache_read(&d, EASY, EASY).unwrap().unwrap(); assert_eq!((s.easy, s.privacy, s.checked), (EASY, EASY, at)); assert_eq!(s.rules, rules("one"));
        assert_eq!(cache_read(&d, EASY + 1, 0).unwrap_err().message(), "Public list rollback refused");
        assert_eq!(cache_commit(&d, &rules("two"), EASY - 1, EASY, at).unwrap_err().message(), "Public list rollback refused");
        cache_commit(&d, &rules("two"), EASY + 5, EASY, at + 1).unwrap(); assert!(bak(&d.join(RULES_FILE)).exists()); assert_eq!(cache_read(&d, 0, 0).unwrap().unwrap().rules, rules("two"));
        let json = std::fs::read_to_string(d.join(RULES_FILE)).unwrap(); std::fs::write(d.join(RULES_FILE), json.replace(&b64_encode(&rules("two")), &b64_encode(&rules("evil")))).unwrap();
        assert_eq!(cache_read(&d, 0, 0).unwrap().unwrap().rules, rules("one"), "a cache whose hash no longer matches is replaced by its good backup");
        let future = format!("{{\"Schema\":1,\"EasyList\":{EASY},\"EasyPrivacy\":{EASY},\"CheckedUtc\":\"{}\",\"Sha256\":\"{}\",\"Rules\":\"{}\"}}", p::iso_text(at + 9999), p::sha256_upper(&rules("x")), b64_encode(&rules("x")));
        assert_eq!(parse_cache(future.as_bytes(), at).unwrap().checked, at, "treat a check from the future as current");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test] fn supplements_keep_their_last_good_copy_and_refuse_older_versions() {
        let d = temp("supp"); let data = format!("[Adblock Plus 2.0]\n! Version: 202611020000\n{}", "||s.example^\n".repeat(20)).into_bytes();
        assert!(supplement_versions(&d).is_empty());
        supplements_commit(&d, &[("ubo-filters", EASY, &data, Some(now())), ("peter-lowe", EASY + 3, &data, None)]).unwrap();
        let v = supplement_versions(&d); assert_eq!((v["ubo-filters"], v["peter-lowe"]), (EASY, EASY + 3)); assert_eq!(supplements_read(&d)["ubo-filters"].data, data);
        assert_eq!(supplements_commit(&d, &[("ubo-filters", EASY - 1, &data, None)]).unwrap_err().message(), "Supplement rollback refused");
        assert!(parse_supplements(b"{\"Schema\":1,\"Lists\":[{\"Id\":\"easylist\",\"Version\":202611020000,\"Sha256\":\"00\",\"Data\":\"AAAA\"}]}").is_err(), "core lists are not supplements");
        std::fs::write(d.join(SUPPLEMENT_INDEX), b"[1]").unwrap(); assert_eq!(supplement_versions(&d).len(), 2, "a damaged index falls back to the store");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test] fn validators_are_bound_to_one_source_its_address_and_the_exact_stored_copy() {
        let d = temp("validators"); let data = format!("[Adblock Plus 2.0]\n! Version: 202611020000\n{}", "||v.example^\n".repeat(20)).into_bytes();
        let url = "https://ublockorigin.github.io/uAssets/filters/filters.min.txt";
        let v = Validator { url: url.into(), etag: Some("\"6affb287-1dfcdb\"".into()), modified: Some("Fri, 20 Nov 2026 02:37:59 GMT".into()), sha: p::sha256_upper(&data), version: EASY };
        validators_commit(&d, &[("ubo-filters", &v)]).unwrap(); let read = validators_read(&d); assert_eq!(read["ubo-filters"], v);
        assert!(std::fs::metadata(d.join(VALIDATORS)).unwrap().len() < 512 && !bak(&d.join(VALIDATORS)).exists(), "small, no backup");
        let kept = |bytes: &[u8], version| HashMap::from([("ubo-filters".to_string(), Kept { version, data: bytes.to_vec(), checked: None })]);
        assert!(usable(&read, &kept(&data, EASY), "ubo-filters", url).is_some());
        assert!(usable(&read, &kept(&data, EASY), "ubo-filters", "http://127.0.0.1:1/ubo-filters").is_none(), "another address");
        assert!(usable(&read, &kept(b"other copy", EASY), "ubo-filters", url).is_none(), "another stored copy");
        assert!(usable(&read, &kept(&data, EASY + 1), "ubo-filters", url).is_none(), "another version");
        assert!(usable(&read, &HashMap::new(), "ubo-filters", url).is_none(), "no stored copy");
        let entry = |id: &str, etag: &str| format!("{{\"Schema\":1,\"Lists\":[{{\"Id\":\"{id}\",\"Url\":\"{url}\",\"ETag\":{},\"LastModified\":null,\"Sha256\":\"{}\",\"Version\":{EASY}}}]}}", json::quote(etag), v.sha);
        assert!(parse_validators(entry("ubo-filters", "\"a\"").as_bytes()).is_ok());
        for (id, etag) in [("easylist", "\"a\""), ("peter-lowe", "\"a\""), ("ubo-filters", "\"a\"\r\nCookie: x"), ("ubo-filters", "unquoted"), ("ubo-filters", "\"a\"b\"")] { assert!(parse_validators(entry(id, etag).as_bytes()).is_err(), "{id} {etag:?}"); }
        assert!(parse_validators(format!("{{\"Schema\":1,\"Lists\":[{0},{0}]}}", &entry("ubo-filters", "\"a\"")[21..entry("ubo-filters", "\"a\"").len() - 2]).as_bytes()).is_err(), "bounded to the conditional sources");
        assert!(net::validator_ok("W/\"x\"", true) && !net::validator_ok("\"x\"\n", true) && !net::validator_ok(&"a".repeat(129), false));
        std::fs::write(d.join(VALIDATORS), b"{damaged").unwrap(); assert!(validators_read(&d).is_empty(), "a damaged store only disables the conditional request");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test] fn updates_run_at_most_every_six_hours_after_success_and_hourly_after_an_attempt() {
        let t = 1_793_700_000;
        assert!(is_due(t, NEVER, NEVER) && !is_due(t, t - 5 * 3600, NEVER) && is_due(t, t - 7 * 3600, NEVER) && !is_due(t, t - 7 * 3600, t - 1800) && is_due(t, t - 7 * 3600, t - 3700));
        assert!(is_due(t, t + 3600, NEVER), "a success time in the future is not trusted");
        let d = temp("cadence"); assert!(try_begin(&d, NEVER, t, Instant::now() + Duration::from_secs(5)).unwrap()); assert!(!try_begin(&d, NEVER, t + 60, Instant::now() + Duration::from_secs(5)).unwrap(), "the attempt is recorded"); assert!(try_begin(&d, NEVER, t + 3700, Instant::now() + Duration::from_secs(5)).unwrap());
        // Between full refreshes, with no stored quick-fixes validator: no probe, nothing written, and the six-hour cadence alone.
        let q = temp("cadence-probe"); assert!(!try_begin(&q, t - 2 * 3600, t, Instant::now() + Duration::from_secs(5)).unwrap()); assert!(!q.join(ATTEMPT_FILE).exists());
        assert_eq!(next_check(&q, t - 2 * 3600, t), t + 4 * 3600); let _ = std::fs::remove_dir_all(&q);
        assert_eq!(next_check(&d, t - 3600, t), t + 5 * 3600 - 0 + 0 * 1 + 0, "six hours after the last success"); let _ = std::fs::remove_dir_all(&d);
    }
    #[test] fn the_publisher_stand_in_is_honoured_only_in_owned_tests() {
        let spec = &p::ALL[0]; let local = Some("http://127.0.0.1:1");
        assert_eq!(list_url_for(spec, false, local), spec.url, "a normal run always uses the real publisher address");
        assert_eq!(list_url_for(spec, true, local), "http://127.0.0.1:1/easylist");
        assert_eq!(list_url_for(spec, true, Some("https://evil.example")), spec.url, "only a loopback address is accepted even in tests");
        assert_eq!(list_url_for(spec, true, None), spec.url);
    }    #[test] fn every_publisher_address_is_https_on_an_allowed_host_and_the_catalogue_is_closed() {
        for s in p::ALL.iter() { assert!(s.url.starts_with("https://") && !s.url.contains('@') && !s.url.contains('#'), "{}", s.id); let host = s.url["https://".len()..].split('/').next().unwrap(); assert!(["easylist.to", "ublockorigin.github.io", "pgl.yoyo.org", "secure.fanboy.co.nz", "malware-filter.gitlab.io"].contains(&host), "{host}"); }
        for s in p::ALL.iter() {
            let Some(address) = p::include_url(s.id) else { continue };
            assert!(address.starts_with("https://") && address.split('/').nth(2) == s.url.split('/').nth(2), "an include stays on its list's host");
            assert_eq!(include_address(s, address, s.url), address); assert_eq!(include_address(s, address, "http://127.0.0.1:1/x"), "http://127.0.0.1:1/x-include");
        }
        assert_eq!(p::append_include(b"a".to_vec(), b"! b").unwrap(), b"a\n! b"); assert!(p::append_include(b"a".to_vec(), b"<html>").is_err());
        assert_eq!(p::ALL.iter().filter(|s| s.required).count(), 2); assert!(p::spec("evil").is_none() && !p::is_supplement("easylist") && p::is_supplement("peter-lowe"));
    }    #[test] fn the_snapshot_is_what_the_browser_reads_and_validates() {
        let r = rules("snap"); let now_s = now(); let bytes = snapshot_bytes(&r, EASY, EASY + 1, now_s - 60, now_s + 3600);
        let s = maintenance::Snapshot::parse(bytes.clone(), (EASY, EASY), now_s as u64).expect("the browser accepts it"); assert_eq!((s.easy, s.privacy, s.rules.clone()), (EASY, EASY + 1, r.clone()));
        let future = snapshot_bytes(&r, EASY, EASY + 1, now_s + 90_000, now_s + 93_600);
        let s = maintenance::Snapshot::parse(future.clone(), (EASY, EASY), now_s as u64).unwrap();
        assert_eq!((s.checked, s.next), (now_s as u64, now_s as u64 + 3600));
        let d = temp("snapshot"); write_snapshot(&d, &r, EASY, EASY, now_s - 60, now_s + 3600).unwrap(); write_snapshot(&d, &rules("snap2"), EASY, EASY, now_s, now_s + 3600).unwrap();
        assert!(valid_snapshot(&d.join(SNAPSHOT)) && valid_snapshot(&bak(&d.join(SNAPSHOT))), "the previous valid snapshot is kept as the backup");
        assert_eq!(snapshot_bytes(&r, EASY, EASY, NEVER, 0)[24..32], [0u8; 8], "never checked is stored as 0");
        let _ = std::fs::remove_dir_all(&d);
    }
}
