// Minimal outbound HTTPS for features that fetch public files (translation models), without crates: WinHTTP and CNG
// (SHA-256) loaded from System32 at run time. Requests go only to hosts the caller allows, over HTTPS with the system's
// certificate validation; redirects, cookies, proxies' credentials and automatic logon are off, and every response is
// bounded. Owned test fixtures may use plain HTTP to 127.0.0.1 only when a test explicitly enables it.
use crate::webview::wide;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

type H = *mut c_void;
#[link(name = "kernel32")]
unsafe extern "system" { fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H; fn GetProcAddress(m: H, name: *const u8) -> H; }

pub static LOOPBACK_TESTS: AtomicBool = AtomicBool::new(false);
/// The loopback test hooks (plaintext loopback fetches and every RAIJIN_TEST_* endpoint override) exist only in a build made with the
/// fault-injection feature: in the normal build the flag value is ignored, so no flag on the command line can redirect an update, list,
/// store, import or translation endpoint.
pub fn test_hooks(flag: bool) -> bool { flag && cfg!(feature = "fault-injection") }
/// True only in a fault-injection build that was started with the test flag. Constant false otherwise, so the code and strings behind it are removed from the normal build.
pub fn loopback_tests() -> bool { cfg!(feature = "fault-injection") && LOOPBACK_TESTS.load(Ordering::Relaxed) }

unsafe fn sym(module: &str, name: &[u8]) -> Option<H> {
    unsafe { let m = LoadLibraryExW(wide(module).as_ptr(), std::ptr::null_mut(), 0x800); if m.is_null() { return None; } let f = GetProcAddress(m, name.as_ptr()); (!f.is_null()).then_some(f) }
}
macro_rules! winapi { ($module:expr, $name:literal, fn($($t:ty),*) -> $r:ty) => {{
    let f = sym($module, concat!($name, "\0").as_bytes()).ok_or(concat!($name, " is unavailable."))?;
    std::mem::transmute::<H, unsafe extern "system" fn($($t),*) -> $r>(f)
}}; }

// SHA-256 as lowercase hex (CNG).
pub struct Sha256 { alg: H, hash: H }
impl Sha256 {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let open = winapi!("bcrypt.dll", "BCryptOpenAlgorithmProvider", fn(*mut H, *const u16, *const u16, u32) -> i32);
            let create = winapi!("bcrypt.dll", "BCryptCreateHash", fn(H, *mut H, *mut u8, u32, *const u8, u32, u32) -> i32);
            let mut alg = std::ptr::null_mut(); if open(&mut alg, wide("SHA256").as_ptr(), std::ptr::null(), 0) < 0 { return Err("SHA-256 is unavailable.".into()); }
            let mut hash = std::ptr::null_mut(); if create(alg, &mut hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) < 0 { return Err("SHA-256 is unavailable.".into()); }
            Ok(Self { alg, hash })
        }
    }
    pub fn update(&mut self, data: &[u8]) -> Result<(), String> {
        unsafe { let f = winapi!("bcrypt.dll", "BCryptHashData", fn(H, *const u8, u32, u32) -> i32); for c in data.chunks(1 << 30) { if f(self.hash, c.as_ptr(), c.len() as u32, 0) < 0 { return Err("Hashing failed.".into()); } } Ok(()) }
    }
    pub fn hex(mut self) -> Result<String, String> {
        unsafe {
            let f = winapi!("bcrypt.dll", "BCryptFinishHash", fn(H, *mut u8, u32, u32) -> i32);
            let mut out = [0u8; 32]; if f(self.hash, out.as_mut_ptr(), 32, 0) < 0 { return Err("Hashing failed.".into()); }
            self.close(); Ok(out.iter().map(|b| format!("{b:02x}")).collect())
        }
    }
    fn close(&mut self) {
        unsafe {
            if let (Some(d), Some(c)) = (sym("bcrypt.dll", b"BCryptDestroyHash\0"), sym("bcrypt.dll", b"BCryptCloseAlgorithmProvider\0")) {
                let d: unsafe extern "system" fn(H) -> i32 = std::mem::transmute(d); let c: unsafe extern "system" fn(H, u32) -> i32 = std::mem::transmute(c);
                if !self.hash.is_null() { d(self.hash); } if !self.alg.is_null() { c(self.alg, 0); }
            }
            self.hash = std::ptr::null_mut(); self.alg = std::ptr::null_mut();
        }
    }
}
impl Drop for Sha256 { fn drop(&mut self) { self.close(); } }
// SHA-512 of the concatenated parts (CNG one-shot), for Ed25519 verification.
pub fn sha512(parts: &[&[u8]]) -> Result<[u8; 64], String> {
    unsafe {
        let open = winapi!("bcrypt.dll", "BCryptOpenAlgorithmProvider", fn(*mut H, *const u16, *const u16, u32) -> i32);
        let create = winapi!("bcrypt.dll", "BCryptCreateHash", fn(H, *mut H, *mut u8, u32, *const u8, u32, u32) -> i32);
        let data = winapi!("bcrypt.dll", "BCryptHashData", fn(H, *const u8, u32, u32) -> i32);
        let finish = winapi!("bcrypt.dll", "BCryptFinishHash", fn(H, *mut u8, u32, u32) -> i32);
        let destroy = winapi!("bcrypt.dll", "BCryptDestroyHash", fn(H) -> i32);
        let close = winapi!("bcrypt.dll", "BCryptCloseAlgorithmProvider", fn(H, u32) -> i32);
        let mut alg = std::ptr::null_mut(); if open(&mut alg, wide("SHA512").as_ptr(), std::ptr::null(), 0) < 0 { return Err("SHA-512 is unavailable.".into()); }
        let mut hash = std::ptr::null_mut(); let mut out = [0u8; 64];
        let ok = create(alg, &mut hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) >= 0
            && parts.iter().all(|p| p.chunks(1 << 30).all(|c| data(hash, c.as_ptr(), c.len() as u32, 0) >= 0))
            && finish(hash, out.as_mut_ptr(), 64, 0) >= 0;
        if !hash.is_null() { destroy(hash); } close(alg, 0);
        if ok { Ok(out) } else { Err("Hashing failed.".into()) }
    }
}
pub fn sha256_file(path: &std::path::Path) -> Result<(u64, String), String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|_| "File missing.")?; let mut h = Sha256::new()?; let mut buf = vec![0u8; 1 << 16]; let mut n = 0u64;
    loop { let r = f.read(&mut buf).map_err(|_| "File unreadable.")?; if r == 0 { break; } n += r as u64; h.update(&buf[..r])?; }
    Ok((n, h.hex()?))
}

// Parsed request target: https://host[:port]/path (or http://127.0.0.1:port/path for owned tests).
#[derive(Debug, PartialEq)]
pub struct Target { pub secure: bool, pub host: String, pub port: u16, pub path: String }
pub fn target(url: &str, allowed: &[&str]) -> Result<Target, String> {
    let refuse = || format!("Refusing to fetch {}.", url.chars().take(120).collect::<String>());
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") { (true, r) } else if let Some(r) = url.strip_prefix("http://127.0.0.1:") { (false, r) } else { return Err(refuse()) };
    if !secure && !loopback_tests() { return Err(refuse()); }
    let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{p}"))).unwrap_or((rest, "/".into()));
    if url.len() > 2048 || path.contains("..") || path.chars().any(|c| c.is_control() || c == ' ' || c == '\\' || c == '#') { return Err(refuse()); }
    if !secure { return Ok(Target { secure, host: "127.0.0.1".into(), port: authority.parse().map_err(|_| refuse())?, path }); }
    let host = authority.to_ascii_lowercase();
    if !allowed.contains(&host.as_str()) { return Err(refuse()); } // Exact host, default port only.
    Ok(Target { secure, host, port: 443, path })
}

// GET into `sink`, at most `max` bytes; `expected` (if known) must equal Content-Length when given and the bytes read.
pub fn get(url: &str, allowed: &[&str], max: u64, expected: Option<u64>, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<u64, String> {
    match fetch(url, allowed, max, expected, sink)? { Fetched::Body(n) => Ok(n), Fetched::Redirect(_) => Err("The server answered with a redirect.".into()) }
}
pub enum Fetched { Body(u64), Redirect(String) }
fn content_encoded(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.eq_ignore_ascii_case("identity")
}
fn body_length_matches(expected: Option<u64>, declared: Option<u64>, encoded: bool, received: u64) -> bool {
    expected.is_none_or(|length| length == received)
        && (encoded || declared.is_none_or(|length| length == received))
}
// What a response said besides its body: the publisher's Last-Modified (unix seconds) and whether it was content-encoded.
// Opt-in conditional GET: a caller that sets `if_none_match`/`if_modified_since` (checked by `validator_ok`) accepts a 304,
// reported as `not_modified` with no body read; every other caller still gets a 304 as an error. `etag`/`modified_text` echo
// a 200 response's validators (well-formed values only) so the caller can bind them to the exact content it stores.
#[derive(Default)] pub struct Meta { pub last_modified: Option<i64>, pub encoded: bool, pub if_none_match: Option<String>, pub if_modified_since: Option<String>, pub not_modified: bool, pub etag: Option<String>, pub modified_text: Option<String> }
// A validator safe to send back as a request header: visible ASCII and spaces only (no CR/LF header injection), bounded,
// and an entity tag keeps its quoted form (`"x"` or `W/"x"`).
pub fn validator_ok(value: &str, etag: bool) -> bool {
    let printable = !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| (0x20..0x7f).contains(&b));
    let quoted = |v: &str| v.len() >= 2 && v.starts_with('"') && v.ends_with('"') && !v[1..v.len() - 1].contains('"');
    printable && (!etag || quoted(value.strip_prefix("W/").unwrap_or(value)))
}
// One request; a 301/302/303/307/308 is returned (never followed) so the caller can check the next address itself.
pub fn fetch(url: &str, allowed: &[&str], max: u64, expected: Option<u64>, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<Fetched, String> { fetch_ex(url, allowed, max, expected, sink, "Raijin/1", &mut Meta::default()) }
pub fn fetch_ex(url: &str, allowed: &[&str], max: u64, expected: Option<u64>, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>, agent: &str, meta: &mut Meta) -> Result<Fetched, String> {
    let t = target(url, allowed)?;
    unsafe {
        let open = winapi!("winhttp.dll", "WinHttpOpen", fn(*const u16, u32, *const u16, *const u16, u32) -> H);
        let connect = winapi!("winhttp.dll", "WinHttpConnect", fn(H, *const u16, u16, u32) -> H);
        let request = winapi!("winhttp.dll", "WinHttpOpenRequest", fn(H, *const u16, *const u16, *const u16, *const u16, *const *const u16, u32) -> H);
        let option = winapi!("winhttp.dll", "WinHttpSetOption", fn(H, u32, *const c_void, u32) -> i32);
        let timeouts = winapi!("winhttp.dll", "WinHttpSetTimeouts", fn(H, i32, i32, i32, i32) -> i32);
        let send = winapi!("winhttp.dll", "WinHttpSendRequest", fn(H, *const u16, u32, *const c_void, u32, u32, usize) -> i32);
        let receive = winapi!("winhttp.dll", "WinHttpReceiveResponse", fn(H, *mut c_void) -> i32);
        let query = winapi!("winhttp.dll", "WinHttpQueryHeaders", fn(H, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32);
        let read = winapi!("winhttp.dll", "WinHttpReadData", fn(H, *mut u8, u32, *mut u32) -> i32);
        let close = winapi!("winhttp.dll", "WinHttpCloseHandle", fn(H) -> i32);
        struct Handles(Vec<H>, unsafe extern "system" fn(H) -> i32);
        impl Drop for Handles { fn drop(&mut self) { unsafe { for h in self.0.iter().rev() { if !h.is_null() { (self.1)(*h); } } } } }
        let mut hs = Handles(Vec::new(), close);
        let session = open(wide(agent).as_ptr(), 4, std::ptr::null(), std::ptr::null(), 0); // WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        if session.is_null() { return Err("The network is unavailable.".into()); } hs.0.push(session);
        timeouts(session, 15_000, 15_000, 30_000, 60_000);
        let conn = connect(session, wide(&t.host).as_ptr(), t.port, 0); if conn.is_null() { return Err("Could not connect.".into()); } hs.0.push(conn);
        let req = request(conn, wide("GET").as_ptr(), wide(&t.path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), if t.secure { 0x0080_0000 } else { 0 }); // WINHTTP_FLAG_SECURE
        if req.is_null() { return Err("Could not start the request.".into()); } hs.0.push(req);
        let never = 0u32; option(req, 88, &never as *const u32 as *const c_void, 4); // WINHTTP_OPTION_REDIRECT_POLICY: never
        let flags = 0x1u32 | 0x2; option(req, 63, &flags as *const u32 as *const c_void, 4); // WINHTTP_OPTION_DISABLE_FEATURE: cookies, redirects
        let logon = 2u32; option(req, 77, &logon as *const u32 as *const c_void, 4); // WINHTTP_OPTION_AUTOLOGON_POLICY: high (never)
        let mut conditional = String::new();
        if let Some(v) = meta.if_none_match.as_deref() { if !validator_ok(v, true) { return Err("Refusing an unusable validator.".into()); } conditional.push_str(&format!("If-None-Match: {v}\r\n")); }
        if let Some(v) = meta.if_modified_since.as_deref() { if !validator_ok(v, false) { return Err("Refusing an unusable validator.".into()); } conditional.push_str(&format!("If-Modified-Since: {v}\r\n")); }
        let headers = wide(&conditional); // kept alive across the send
        let (hp, hl) = if conditional.is_empty() { (std::ptr::null(), 0) } else { (headers.as_ptr(), u32::MAX) }; // -1: null-terminated
        if send(req, hp, hl, std::ptr::null(), 0, 0, 0) == 0 || receive(req, std::ptr::null_mut()) == 0 { return Err("The download could not start.".into()); }
        let mut status = 0u32; let mut len = 4u32;
        query(req, 19 | 0x2000_0000, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut()); // STATUS_CODE|FLAG_NUMBER
        if status == 304 && !conditional.is_empty() { meta.not_modified = true; return Ok(Fetched::Body(0)); } // no body is read
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut buf = vec![0u16; 4096]; let mut blen = (buf.len() * 2) as u32;
            if query(req, 33, std::ptr::null(), buf.as_mut_ptr() as *mut c_void, &mut blen, std::ptr::null_mut()) == 0 { return Err("The server answered with an unusable redirect.".into()); } // WINHTTP_QUERY_LOCATION
            return Ok(Fetched::Redirect(String::from_utf16_lossy(&buf[..(blen / 2) as usize])));
        }
        if status != 200 { return Err(format!("The server answered {status}.")); }
        // WINHTTP_QUERY_LAST_MODIFIED | FLAG_SYSTEMTIME: {year, month, weekday, day, hour, minute, second, ms}
        let mut when = [0u16; 8]; let mut wlen = 16u32;
        if query(req, 11 | 0x4000_0000, std::ptr::null(), when.as_mut_ptr() as *mut c_void, &mut wlen, std::ptr::null_mut()) != 0 && (1..=9999).contains(&when[0]) && (1..=12).contains(&when[1]) && when[3] >= 1 { meta.last_modified = Some(crate::publisher::seconds(when[0] as i64, when[1] as i64, when[3] as i64, when[4] as i64, when[5] as i64, when[6] as i64)); }
        let text = |id: u32| -> Option<String> { let mut b = [0u16; 160]; let mut n = (b.len() * 2) as u32; (query(req, id, std::ptr::null(), b.as_mut_ptr() as *mut c_void, &mut n, std::ptr::null_mut()) != 0).then(|| String::from_utf16_lossy(&b[..(n / 2) as usize])) };
        meta.etag = text(54).filter(|v| validator_ok(v, true)); // WINHTTP_QUERY_ETAG
        meta.modified_text = text(11).filter(|v| validator_ok(v, false)); // WINHTTP_QUERY_LAST_MODIFIED as sent
        meta.encoded = text(29).as_deref().is_some_and(content_encoded); // WINHTTP_QUERY_CONTENT_ENCODING
        let declared = text(5).map(|value| value.trim().parse::<u64>()).transpose().map_err(|_| "Invalid Content-Length.")?;
        if declared.is_some_and(|length| length > max || expected.is_some_and(|e| e != length)) {
            return Err("The file size differs from the published record.".into());
        }
        let mut total = 0u64; let mut buf = vec![0u8; 1 << 16];
        loop {
            let mut got = 0u32;
            if read(req, buf.as_mut_ptr(), buf.len() as u32, &mut got) == 0 { return Err("The download was interrupted.".into()); }
            if got == 0 { break; }
            total += got as u64; if total > max || expected.is_some_and(|e| total > e) { return Err("The download is larger than expected.".into()); }
            sink(&buf[..got as usize])?;
        }
        if !body_length_matches(expected, declared, meta.encoded, total) { return Err("The download is incomplete.".into()); }
        Ok(Fetched::Body(total))
    }
}
// Downloads to `path` through a .part file, keeping it only when size and SHA-256 match.
pub fn fetch_verified(url: &str, allowed: &[&str], path: &std::path::Path, size: u64, sha256: &str, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let part = path.with_extension("part");
    let result = (|| {
        let mut file = std::fs::File::create(&part).map_err(|_| "The file could not be stored.")?;
        let mut hash = Sha256::new()?; let mut done = 0u64;
        get(url, allowed, size, Some(size), &mut |chunk| { hash.update(chunk)?; file.write_all(chunk).map_err(|_| "The file could not be written.")?; done += chunk.len() as u64; progress(done); Ok(()) })?;
        file.sync_all().map_err(|_| "The file could not be written.")?; drop(file);
        if hash.hex()? != sha256 { return Err("The file did not match its published fingerprint.".to_string()); }
        std::fs::rename(&part, path).map_err(|_| "The file could not be stored.".to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&part); }
    result
}

// One DNS-over-HTTPS server (secure_dns.rs's chosen provider), used by CNAME uncloaking so its lookups go where the browser's go.
// The session and connection are kept, so lookups reuse one TLS connection. HTTP/2 is enabled (Quad9 requires it); redirects,
// cookies and automatic logon are off and the answer is bounded to one DNS message.
pub struct DnsServer { connect: usize, path: String }
pub const MAX_DNS_MESSAGE: usize = 65_535;
/// `https://host[:port]/path`, with any RFC 6570 `{...}` part dropped: (host, port, path and query).
pub fn dns_endpoint(template: &str) -> Option<(String, u16, String)> {
    let rest = template.split('{').next()?.strip_prefix("https://")?;
    let (authority, path) = rest.split_once('/').map(|(a, p)| (a, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let (host, port) = match authority.rsplit_once(':') { Some((h, p)) if !p.contains(']') => (h, p.parse().ok()?), _ => (authority, 443) };
    (!host.is_empty() && !host.contains('@')).then(|| (host.to_string(), port, path))
}
impl DnsServer {
    pub fn new(template: &str) -> Option<Self> { Self::open(template).ok().flatten() }
    fn open(template: &str) -> Result<Option<Self>, String> {
        let Some((host, port, path)) = dns_endpoint(template) else { return Ok(None) };
        unsafe {
            let open = winapi!("winhttp.dll", "WinHttpOpen", fn(*const u16, u32, *const u16, *const u16, u32) -> H);
            let connect = winapi!("winhttp.dll", "WinHttpConnect", fn(H, *const u16, u16, u32) -> H);
            let option = winapi!("winhttp.dll", "WinHttpSetOption", fn(H, u32, *const c_void, u32) -> i32);
            let timeouts = winapi!("winhttp.dll", "WinHttpSetTimeouts", fn(H, i32, i32, i32, i32) -> i32);
            let session = open(wide("Raijin/1").as_ptr(), 4, std::ptr::null(), std::ptr::null(), 0);
            if session.is_null() { return Ok(None); }
            timeouts(session, 5_000, 5_000, 5_000, 5_000);
            let http2 = 1u32; option(session, 133, &http2 as *const u32 as *const c_void, 4); // WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL
            let conn = connect(session, wide(&host).as_ptr(), port, 0); // both live as long as the process
            Ok((!conn.is_null()).then(|| Self { connect: conn as usize, path }))
        }
    }
    /// The answer to one wire-format query, sent as an RFC 8484 GET.
    pub fn query(&self, query: &[u8]) -> Option<Vec<u8>> { self.send(query).ok() }
    fn send(&self, query: &[u8]) -> Result<Vec<u8>, String> {
        let target = format!("{}{}dns={}", self.path, if self.path.contains('?') { '&' } else { '?' }, base64url(query));
        unsafe {
            let request = winapi!("winhttp.dll", "WinHttpOpenRequest", fn(H, *const u16, *const u16, *const u16, *const u16, *const *const u16, u32) -> H);
            let option = winapi!("winhttp.dll", "WinHttpSetOption", fn(H, u32, *const c_void, u32) -> i32);
            let send = winapi!("winhttp.dll", "WinHttpSendRequest", fn(H, *const u16, u32, *const c_void, u32, u32, usize) -> i32);
            let receive = winapi!("winhttp.dll", "WinHttpReceiveResponse", fn(H, *mut c_void) -> i32);
            let status_of = winapi!("winhttp.dll", "WinHttpQueryHeaders", fn(H, u32, *const u16, *mut c_void, *mut u32, *mut u32) -> i32);
            let read = winapi!("winhttp.dll", "WinHttpReadData", fn(H, *mut u8, u32, *mut u32) -> i32);
            let close = winapi!("winhttp.dll", "WinHttpCloseHandle", fn(H) -> i32);
            struct Request(H, unsafe extern "system" fn(H) -> i32);
            impl Drop for Request { fn drop(&mut self) { unsafe { (self.1)(self.0); } } }
            let h = request(self.connect as H, wide("GET").as_ptr(), wide(&target).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0x0080_0000);
            if h.is_null() { return Err("request".into()); }
            let h = Request(h, close);
            for (id, value) in [(88u32, 0u32), (63, 0x1 | 0x2), (77, 2)] { option(h.0, id, &value as *const u32 as *const c_void, 4); }
            let accept = wide("Accept: application/dns-message\r\n");
            if send(h.0, accept.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) == 0 || receive(h.0, std::ptr::null_mut()) == 0 { return Err("send".into()); }
            let mut status = 0u32; let mut len = 4u32;
            status_of(h.0, 19 | 0x2000_0000, std::ptr::null(), &mut status as *mut u32 as *mut c_void, &mut len, std::ptr::null_mut());
            if status != 200 { return Err(format!("status {status}")); }
            let mut body = Vec::new(); let mut buf = [0u8; 2048];
            loop {
                let mut got = 0u32;
                if read(h.0, buf.as_mut_ptr(), buf.len() as u32, &mut got) == 0 { return Err("read".into()); }
                if got == 0 { return Ok(body); }
                if body.len() + got as usize > MAX_DNS_MESSAGE { return Err("size".into()); }
                body.extend_from_slice(&buf[..got as usize]);
            }
        }
    }
}
pub fn base64url(data: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() { out.push(SET[(n >> (18 - 6 * i)) as usize & 63] as char); }
    }
    out
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn dns_templates_and_encoding() {
        assert_eq!(dns_endpoint("https://dns.quad9.net/dns-query"), Some(("dns.quad9.net".into(), 443, "/dns-query".into())));
        assert_eq!(dns_endpoint("https://doh.example:8443/q{?dns}"), Some(("doh.example".into(), 8443, "/q".into())));
        assert_eq!(dns_endpoint("https://[2620:fe::fe]/dns-query"), Some(("[2620:fe::fe]".into(), 443, "/dns-query".into())));
        assert_eq!(dns_endpoint("http://a.example/q"), None);
        assert_eq!((base64url(b""), base64url(b"f"), base64url(b"fo"), base64url(b"foo"), base64url(&[0xfb, 0xff])), ("".into(), "Zg".into(), "Zm8".into(), "Zm9v".into(), "-_8".into()));
    }
    #[test] fn uncompressed_response_must_match_the_declared_length() {
        assert!(body_length_matches(None, Some(10), false, 10));
        assert!(!body_length_matches(None, Some(10), false, 9));
        assert!(body_length_matches(None, Some(10), true, 9));
        assert!(!body_length_matches(Some(10), None, true, 9));
        assert!(!content_encoded("  IdEnTiTy\t"));
        assert!(content_encoded("gzip"));
    }
    #[test] fn sha256_matches_known_vectors() {
        let h = |s: &[u8]| { let mut x = Sha256::new().unwrap(); x.update(s).unwrap(); x.hex().unwrap() };
        assert_eq!(h(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(h(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    #[test] fn only_allowed_https_hosts_are_fetched() {
        let allow = ["files.example.org"];
        assert_eq!(target("https://files.example.org/a/b.bin", &allow).unwrap(), Target { secure: true, host: "files.example.org".into(), port: 443, path: "/a/b.bin".into() });
        for bad in ["http://files.example.org/x", "https://evil.example.org/x", "https://files.example.org:444/x", "https://files.example.org/../x", "https://files.example.org/a b", "ftp://files.example.org/", "https://files.example.org@evil.org/x", "http://127.0.0.1:8080/x"] {
            assert!(target(bad, &allow).is_err(), "{bad}");
        }
        if cfg!(feature = "fault-injection") {
            LOOPBACK_TESTS.store(true, Ordering::Relaxed);
            assert_eq!(target("http://127.0.0.1:8080/x", &allow).unwrap().port, 8080);
            LOOPBACK_TESTS.store(false, Ordering::Relaxed);
        } else { LOOPBACK_TESTS.store(true, Ordering::Relaxed); assert!(target("http://127.0.0.1:8080/x", &allow).is_err()); LOOPBACK_TESTS.store(false, Ordering::Relaxed); } // the normal build never allows plaintext, whatever the flag
    }
}
