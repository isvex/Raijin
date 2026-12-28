// Native ad blocking: the same raijin_adblock.dll engine and verified rule snapshot the WPF shell ships, with the same request
// typing (NativeRequestClassification) and the same answers (an empty 403 for pages and frames, otherwise a 307 to data:,
// which Chromium turns into a network error). Both files are checked against their pinned SHA-256 before use.
use std::cell::Cell;
use std::ffi::c_void;
use std::path::Path;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

type Create = unsafe extern "C" fn(*const u8, usize) -> *mut c_void;
type Check = unsafe extern "C" fn(*const c_void, *const u8, usize, *const u8, usize, *const u8, usize, *const u8, usize) -> i32;
type Abi = unsafe extern "C" fn() -> u32;
type Query = unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut std::ffi::c_char;
type Strict = unsafe extern "C" fn(*const c_void, *const u8, usize) -> i32;
type UrlSkip = unsafe extern "C" fn(*const c_void, *const u8, usize, i32) -> *mut std::ffi::c_char;
type Redirect = unsafe extern "C" fn(*const c_void, *const u8, usize, *const u8, usize, *const u8, usize, *const u8, usize) -> *mut std::ffi::c_char;
type Decide = unsafe extern "C" fn(*const c_void, *const u8, usize, *const u8, usize, *const u8, usize, *const u8, usize, *mut *mut std::ffi::c_char) -> i32;
type CreateCached = unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> *mut c_void;
type BlobOf = unsafe extern "C" fn(*const c_void, *mut usize) -> *mut u8;
type BlobFree = unsafe extern "C" fn(*mut u8, usize);
type BlobAlloc = unsafe extern "C" fn(usize) -> *mut u8;
type CreateOwned = unsafe extern "C" fn(*const u8, usize, *mut u8, usize) -> *mut c_void;
type FreeString = unsafe extern "C" fn(*mut std::ffi::c_char);
type Free = unsafe extern "C" fn(*mut c_void);
struct Library(*mut c_void);
impl Drop for Library { fn drop(&mut self) { unsafe { if !self.0.is_null() { FreeLibrary(self.0); } } } }

pub struct Engine { handle: *mut c_void, check: Check, cosmetic: Query, generic: Query, procedural: Option<Query>, strict: Option<Strict>, redirect: Option<Redirect>, urlskip: Option<UrlSkip>, rewrite: Option<Query>, rewrite_request: Option<Redirect>, decide: Option<Decide>, csp: Option<Query>, free_string: FreeString, free: Free, _library: Library,
    // The marked uBO exceptions (publisher::marked_exception): sites whose subdomains are never uncloaked, and a small engine of the requests that get no stand-in (null when none).
    cname_exempt: Vec<String>, standin_exempt: *mut c_void,
    // `$strict1p` and `$strict3p` rules (publisher::marked_strict), each a small engine (null when none): [same host, other host].
    host_scoped: [*mut c_void; 2],
    pub csp_patterns: Vec<String>, pub scriptlets: String, pub scriptlet_table: crate::documents::Table, pub rules_hash: String, pub ws_key: Option<String>,
    // The publisher versions and check times, in place: a check that brought the same rules only moves these (see `maintenance::State::tick`).
    pub easy: Cell<u64>, pub privacy: Cell<u64>, pub checked_at: Cell<u64>, pub next_check: Cell<u64>,
    // The document-start script every tab registers, converted to UTF-16 once for this engine (main.rs policy_script). It belongs to the
    // engine: a filter update installs a new engine, so an old revision's text is dropped with the engine that made it.
    pub registration: std::cell::OnceCell<Vec<u16>> }
impl Drop for Engine { fn drop(&mut self) { unsafe { (self.free)(self.handle); for e in [self.standin_exempt, self.host_scoped[0], self.host_scoped[1]] { if !e.is_null() { (self.free)(e); } } } } }

impl Engine {
    // `write_cache`: a normal host may store the compiled-engine cache in the profile; a private host only reads one (it writes nothing, like the rest of the public-filter state).
    pub fn load(dir: &Path, data: &Path, minimum: Option<(u64,u64)>, write_cache: bool) -> Result<Engine, String> {
        Self::load_impl(dir,data,minimum,true,write_cache)
    }
    fn load_impl(dir: &Path, data: &Path, minimum: Option<(u64,u64)>, use_cache: bool, write_cache: bool) -> Result<Engine, String> {
        let dll = dir.join("raijin_adblock.dll");
        let pins = std::fs::read_to_string(dir.join("native-binaries.json")).map_err(|e| e.to_string())?;
        let dll_pin = json_string(&pins, "raijin_adblock.dll").ok_or("engine pin missing")?;
        verify(&dll, &dll_pin)?;
        let assets = dir.join("Assets");
        let provenance = std::fs::read_to_string(assets.join("UnifiedRules.provenance.json")).map_err(|e| e.to_string())?;
        let rules_path = assets.join("UnifiedRules.txt");
        let seed_pin = json_string(&provenance, "compiledSha256").ok_or("rule pin missing")?;
        let seed_floors = crate::maintenance::floors(&provenance);
        let floors = minimum.unwrap_or(seed_floors);
        let cached = if use_cache { crate::maintenance::snapshot(data, (floors.0.max(seed_floors.0),floors.1.max(seed_floors.1)),minimum.is_none()) } else { None };
        if minimum.is_some() && cached.is_none() { return Err("Invalid cached candidate".into()); }
        let from_cache=cached.is_some();
        let (rules,rules_hash,easy,privacy,checked_at,next_check) = match cached {
            Some(c) => { let hash = sha256_hex(&c.rules); (c.rules,hash,c.easy,c.privacy,c.checked,c.next) }
            // The packaged seed is read and verified only when it is actually used (no valid snapshot): a snapshot carries its own integrity check, and a failed canary reloads without it.
            None => { let bytes = std::fs::read(&rules_path).map_err(|e| e.to_string())?; let hash = verify_bytes(&bytes, &rules_path, &seed_pin)?; (bytes,hash,seed_floors.0,seed_floors.1,0,0) }
        };
        if rules.is_empty() || rules.len() > 16*1024*1024 { return Err("Rule size bound".into()); }
        let table = {
            let text = std::str::from_utf8(&rules).map_err(|e| e.to_string())?;
            let key = format!("{rules_hash}:{:016x}", crate::documents::parser_stamp()); let path = data.join("NativeFilters").join("scriptlet-table.txt");
            match if use_cache { table_cache_read(&path, &key) } else { None } {
                Some(t) => t,
                None => { let t = crate::documents::Table::build(text); if use_cache && write_cache { table_cache_write(&path, &key, &t.to_cache()); } t }
            }
        };
        let scriptlets = crate::documents::loader(&table);
        let cache = use_cache.then(|| (data.join("NativeFilters").join("engine-cache.bin"), dll_pin.clone()));
        let mut engine = instantiate(&dll, &rules, rules_hash, cache.as_ref().map(|(p, k)| (p.as_path(), k.as_str())), write_cache, scriptlets, table, easy, privacy, checked_at, next_check)?;
        if write_cache { engine.ws_key = crate::ws_shield::prepare(data, &rules, &engine.rules_hash); } // Normal windows only (private never writes caches)
        // Cached snapshots must meet WPF's network canary as well as their hash.
        if from_cache {
            if !engine.blocks(CANARY_BLOCKED, CANARY_PAGE, "script", "GET") || engine.blocks(CANARY_ORDINARY, CANARY_PAGE, "script", "GET") {
                if minimum.is_none(){return Self::load_impl(dir,data,None,false,false);}
                return Err("Cached native canary failed".into());
            }
        }
        Ok(engine)
    }

    pub fn blocks(&self, url: &str, source: &str, kind: &str, method: &str) -> bool {
        let (url, source) = (matched(url), matched(source)); if !(url.starts_with("http://") || url.starts_with("https://")) || meta_own_logging(url, source) { return false; }
        unsafe { (self.check)(self.handle, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len()) == 1 }
    }

    // The Content-Security-Policy `$csp` rules add to the document at this address (directives joined by commas), if any applies. Documents only; the page is the document itself.
    pub fn csp_for(&self, url: &str) -> Option<String> {
        let f = self.csp?;
        let url = matched(url); if !(url.starts_with("http://") || url.starts_with("https://")) { return None; }
        unsafe {
            let p = f(self.handle, url.as_ptr(), url.len());
            if p.is_null() { return None; }
            let policy = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); (self.free_string)(p);
            (policy.len() <= 4096 && policy.bytes().all(|b| (32..=126).contains(&b))).then_some(policy)
        }
    }

    // Where a top-level link goes once a `$urlskip` rule removes its tracking hop (an http(s) URL), if one applies. `blocked`: the filters would block this request.
    pub fn url_skip(&self, url: &str, blocked: bool) -> Option<String> {
        let f = self.urlskip?;
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 8192 { return None; }
        unsafe {
            let p = f(self.handle, url.as_ptr(), url.len(), blocked as i32);
            if p.is_null() { return None; }
            let dest = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); (self.free_string)(p);
            (dest.len() <= 8192 && !dest.chars().any(char::is_control)).then_some(dest)
        }
    }

    // The URL a top-level navigation becomes once `$removeparam` rules strip their query parameters or a `$uritransform` rule rewrites its path, if any applies (an older engine has none).
    pub fn rewrite_url(&self, url: &str) -> Option<String> {
        let f = self.rewrite?;
        if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 8192 { return None; }
        unsafe {
            let p = f(self.handle, url.as_ptr(), url.len());
            if p.is_null() { return None; }
            let dest = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); (self.free_string)(p);
            (dest.len() <= 8192 && !dest.chars().any(char::is_control)).then_some(dest)
        }
    }

    // Blocking check and `$removeparam` rewrite in one engine pass: (blocked, cleaned address if a rewrite applies). None when the engine library predates the export (callers then use the two separate checks).
    pub fn decide(&self, url: &str, source: &str, kind: &str, method: &str) -> Option<(bool, Option<String>)> {
        let f = self.decide?;
        let (full, url, source) = (url, matched(url), matched(source)); if !(url.starts_with("http://") || url.starts_with("https://")) || meta_own_logging(url, source) { return Some((false, None)); }
        unsafe {
            let mut out: *mut std::ffi::c_char = std::ptr::null_mut();
            let bits = f(self.handle, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len(), &mut out);
            let clean = if out.is_null() { None } else { let t = std::ffi::CStr::from_ptr(out).to_string_lossy().into_owned(); (self.free_string)(out); (t.len() <= 8192 && !t.chars().any(char::is_control)).then_some(t) };
            Some((bits == 1 || bits == 3, clean.filter(|_| url.len() == full.len()))) // an address matched in part is never rewritten
        }
    }
    // The address an image or subframe request becomes once `$removeparam` rules strip their parameters (the shell answers the request with a redirect to it), if any applies.
    pub fn rewrite_for_request(&self, url: &str, source: &str, kind: &str, method: &str) -> Option<String> {
        let f = self.rewrite_request?;
        if !method.eq_ignore_ascii_case("GET") || !matches!(kind, "image" | "subdocument" | "xmlhttprequest" | "script" | "media" | "stylesheet" | "font" | "other") || url.len() > 8192 { return None; }
        unsafe {
            let p = f(self.handle, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len());
            if p.is_null() { return None; }
            let dest = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); (self.free_string)(p);
            (dest.len() <= 8192 && !dest.chars().any(char::is_control) && !dest.contains(['\r', '\n'])).then_some(dest)
        }
    }

    // The stand-in (MIME type, body) a `$redirect=<resource>` rule gives a request the rules block (a blank script, a 1x1 image, a silent clip...).
    pub fn redirect(&self, url: &str, source: &str, kind: &str, method: &str) -> Option<(String, Vec<u8>)> {
        let f = self.redirect?;
        let (url, source) = (matched(url), matched(source)); if !(url.starts_with("http://") || url.starts_with("https://")) { return None; }
        unsafe {
            let p = f(self.handle, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len());
            if p.is_null() { return None; }
            let data = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); (self.free_string)(p);
            let stand_in = parse_data_url(&data)?;
            // A `@@...$redirect-rule` exception: the request stays blocked, without the stand-in (rare, so checked only once a stand-in was chosen).
            if !self.standin_exempt.is_null() && (self.check)(self.standin_exempt, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len()) == 1 { return None; }
            Some(stand_in)
        }
    }

    // A `$strict1p` rule matches a request to the very host of the page or frame making it, a `$strict3p` rule one to any other host (one small-engine check).
    pub fn host_scoped_blocks(&self, url: &str, source: &str, kind: &str, method: &str) -> bool {
        if self.host_scoped.iter().all(|e| e.is_null()) || !(url.starts_with("http://") || url.starts_with("https://")) { return false; }
        let (url, source) = (matched(url), matched(source));
        let same = crate::cname::host_of(url).is_some_and(|h| crate::cname::host_of(source).as_deref() == Some(h.as_str()));
        let e = self.host_scoped[if same { 0 } else { 1 }];
        !e.is_null() && unsafe { (self.check)(e, url.as_ptr(), url.len(), source.as_ptr(), source.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len()) == 1 }
    }
    // A `@@||site^$cname` exception covers this host: its canonical name is not looked up (uBO keeps these for sites that uncloaking breaks).
    pub fn cname_exempt(&self, host: &str) -> bool { cname_exempt(&self.cname_exempt, host, crate::cname::site) }

    // uBOL strictblock equivalent: a top-level navigation to a host on the strict (`$document`/`$all`) set. Navigations only, never subresources.
    pub fn strict_blocks(&self, url: &str) -> bool {
        let url = matched(url); if !(url.starts_with("http://") || url.starts_with("https://")) { return false; }
        self.strict.is_some_and(|f| unsafe { f(self.handle, url.as_ptr(), url.len()) == 1 })
    }

    pub fn cosmetics(&self, url: &str, generics: bool) -> String { let (selectors, generic, procedural) = self.cosmetic_rules(url, generics); crate::documents::cosmetics(matched(url), &selectors, &generic, &procedural) }
    // The same script with a mark of the rules in it, or None when they are the rules `last` marks: a page that only changed its own address
    // keeps what it already runs. Rules that look at the path themselves (`:matches-path`) are always sent again.
    pub fn cosmetics_unless(&self, url: &str, last: Option<u64>) -> Option<(String, u64)> {
        let (selectors, generic, procedural) = self.cosmetic_rules(url, true);
        let mark = [&selectors, &generic, &procedural].iter().fold(0u64, |h, part| h.rotate_left(17) ^ fnv64(part.as_bytes()));
        if last == Some(mark) && !procedural.contains("matches-path") { return None; }
        Some((crate::documents::cosmetics(matched(url), &selectors, &generic, &procedural), mark))
    }
    fn cosmetic_rules(&self, url: &str, generics: bool) -> (String, String, String) {
        let url = matched(url);
        let query = |f: Query| unsafe {
            let p = f(self.handle, url.as_ptr(), url.len());
            if p.is_null() { return "[]".to_string(); }
            let value = match std::ffi::CStr::from_ptr(p).to_str() { Ok(v) => v.to_string(), Err(_) => std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() }; // half a megabyte per page: the plain check is far faster than the lossy walk
            (self.free_string)(p); value
        };
        // the native runner's rules from the engine, then the shell's rich procedural rules for this host (task objects for the bundled engine)
        let native = self.procedural.map_or("[]".to_string(), |f| query(f));
        let host = url.split_once("://").map(|(_, r)| r.split(['/', ':', '?', '#']).next().unwrap_or("").to_ascii_lowercase()).unwrap_or_default();
        let rich = if host.is_empty() { Vec::new() } else { self.scriptlet_table.procedural_for(&host) };
        let procedural = if rich.is_empty() { native } else if native.len() <= 2 { format!("[{}]", rich.join(",")) } else { format!("{},{}]", &native[..native.len() - 1], rich.join(",")) };
        // Measurement seam (fault-injection builds): RAIJIN_BISECT=nogenerics sends no generic-hide index, to measure what the index costs per document.
        #[cfg(feature = "fault-injection")] let generics = generics && std::env::var("RAIJIN_BISECT").map_or(true, |b| b != "nogenerics");
        (query(self.cosmetic), if generics { query(self.generic) } else { "[]".into() }, procedural)
    }
}

// The engine reads at most this much of an address. A longer one (an ad request may carry tens of kilobytes) is matched by its beginning,
// where the host and path are: before, it was not checked at all and passed.
const MAX_MATCHED: usize = 8192;
fn matched(url: &str) -> &str { if url.len() <= MAX_MATCHED { url } else { let mut n = MAX_MATCHED; while !url.is_char_boundary(n) { n -= 1; } &url[..n] } }
#[cfg(test)] #[test] fn a_long_address_is_matched_by_its_beginning() {
    assert_eq!(matched("https://a.test/x"), "https://a.test/x"); assert_eq!(matched(&format!("https://a.test/{}", "a".repeat(9000))).len(), MAX_MATCHED);
    let wide = format!("https://a.test/{}", "\u{144}".repeat(9000)); let cut = matched(&wide); assert!(cut.len() >= MAX_MATCHED - 1 && wide.starts_with(cut));
}

const CANARY_BLOCKED: &str = "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js";
const CANARY_ORDINARY: &str = "https://example.com/ordinary.js";
const CANARY_PAGE: &str = "https://example.com/";
// The engine cache file: magic, key (the pinned engine hash then the rules hash, 128 hex characters), blob length, FNV-1a checksum of the blob, blob. The key ties the blob to exactly one engine
// build and one rule set, the length and checksum catch a truncated or damaged file (the engine itself also refuses a blob it cannot read), and the file is replaced atomically. Like the
// rules snapshot it holds only public filter data and lives in the profile's NativeFilters folder.
const CACHE_MAGIC: &[u8; 8] = b"RJENGC01"; const CACHE_HEADER: usize = 8 + 128 + 8 + 8; const CACHE_MAX: usize = 64 * 1024 * 1024;
// A damage check, not a security hash (the key and the rules' own integrity checks carry that): 8 bytes per step, about a fifth of the time of a byte-wise hash over the 8 MB file.
fn fnv64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; let mut words = b.chunks_exact(8);
    for w in &mut words { h = (h ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x0100_0000_01b3).rotate_left(29); }
    for x in words.remainder() { h = (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3); }
    h ^ (b.len() as u64)
}
fn cache_read(path: &Path, key: &str) -> Option<Vec<u8>> {
    if key.len() != 128 || std::fs::metadata(path).ok()?.len() as usize > CACHE_MAX + CACHE_HEADER { return None; }
    let mut bytes = std::fs::read(path).ok()?;
    if bytes.len() <= CACHE_HEADER || &bytes[..8] != CACHE_MAGIC || &bytes[8..136] != key.as_bytes() { return None; }
    let len = u64::from_le_bytes(bytes[136..144].try_into().ok()?) as usize; let sum = u64::from_le_bytes(bytes[144..152].try_into().ok()?);
    if len != bytes.len() - CACHE_HEADER || fnv64(&bytes[CACHE_HEADER..]) != sum { return None; }
    bytes.drain(..CACHE_HEADER); Some(bytes)
}
// The same checks as `cache_read`, but the blob is read straight into a buffer the engine library allocated, so the engine can keep it and
// load in place (adblock-rust `deserialize_from_owner`; no second copy). The buffer is freed here unless it is returned.
unsafe fn cache_read_into(path: &Path, key: &str, alloc: BlobAlloc, free: BlobFree) -> Option<(*mut u8, usize)> {
    use std::io::Read;
    if key.len() != 128 { return None; }
    let mut file = std::fs::File::open(path).ok()?; let size = file.metadata().ok()?.len() as usize;
    if size <= CACHE_HEADER || size > CACHE_MAX + CACHE_HEADER { return None; }
    let mut head = [0u8; CACHE_HEADER]; file.read_exact(&mut head).ok()?;
    if &head[..8] != CACHE_MAGIC || &head[8..136] != key.as_bytes() { return None; }
    let len = u64::from_le_bytes(head[136..144].try_into().ok()?) as usize; let sum = u64::from_le_bytes(head[144..152].try_into().ok()?);
    if len != size - CACHE_HEADER { return None; }
    let p = unsafe { alloc(len) }; if p.is_null() { return None; }
    let blob = unsafe { std::slice::from_raw_parts_mut(p, len) };
    // the whole blob, nothing after it (a file that grew since `metadata` is refused), and the checksum over exactly what was read
    let ok = file.read_exact(blob).is_ok() && file.read(&mut [0u8; 1]).ok() == Some(0) && fnv64(blob) == sum;
    if ok { Some((p, len)) } else { unsafe { free(p, len) }; None }
}
fn cache_write(path: &Path, key: &str, blob: &[u8]) {
    if key.len() != 128 || blob.is_empty() || blob.len() > CACHE_MAX { return; }
    let mut out = Vec::with_capacity(CACHE_HEADER + blob.len());
    out.extend_from_slice(CACHE_MAGIC); out.extend_from_slice(key.as_bytes()); out.extend_from_slice(&(blob.len() as u64).to_le_bytes()); out.extend_from_slice(&fnv64(blob).to_le_bytes()); out.extend_from_slice(blob);
    let Some(dir) = path.parent() else { return }; let _ = std::fs::create_dir_all(dir);
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, &out).is_ok() { if std::fs::rename(&tmp, path).is_err() { let _ = std::fs::remove_file(&tmp); } } else { let _ = std::fs::remove_file(&tmp); }
}
// The parsed scriptlet table cache: `RJTBL001 <key>`, the table text, `# <checksum>`; the key is the rules hash plus the parser stamp. Same rules as the engine cache: keyed, checksummed, written
// atomically and only by a normal host; any mismatch simply rebuilds the table from the rules.
fn table_cache_read(path: &Path, key: &str) -> Option<crate::documents::Table> {
    if std::fs::metadata(path).ok()?.len() > 32 * 1024 * 1024 { return None; }
    let text = std::fs::read_to_string(path).ok()?;
    let (head, rest) = text.split_once('\n')?; if head != format!("RJTBL001 {key}") { return None; }
    let (body, sum) = rest.rsplit_once("# ")?; if format!("{:016x}\n", fnv64(body.as_bytes())) != sum { return None; }
    crate::documents::Table::from_cache(body)
}
fn table_cache_write(path: &Path, key: &str, body: &str) {
    if body.len() > 32 * 1024 * 1024 { return; }
    let out = format!("RJTBL001 {key}\n{body}# {:016x}\n", fnv64(body.as_bytes()));
    let Some(dir) = path.parent() else { return }; let _ = std::fs::create_dir_all(dir);
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    if std::fs::write(&tmp, out).is_ok() { if std::fs::rename(&tmp, path).is_err() { let _ = std::fs::remove_file(&tmp); } } else { let _ = std::fs::remove_file(&tmp); }
}
// Opens the (already verified) engine library and compiles `rules` into a new engine.
fn instantiate(dll: &Path, rules: &[u8], rules_hash: String, cache: Option<(&Path, &str)>, write_cache: bool, scriptlets: String, scriptlet_table: crate::documents::Table, easy: u64, privacy: u64, checked_at: u64, next_check: u64) -> Result<Engine, String> {
        unsafe {
            let module = LoadLibraryW(crate::webview::wide(&dll.to_string_lossy()).as_ptr());
            if module.is_null() { return Err("engine did not load".into()); }
            let library = Library(module);
            let abi = GetProcAddress(module, b"raijin_adblock_abi\0".as_ptr());
            let create = GetProcAddress(module, b"raijin_adblock_create\0".as_ptr());
            let check = GetProcAddress(module, b"raijin_adblock_check\0".as_ptr());
            let urlskip = GetProcAddress(module, b"raijin_adblock_urlskip\0".as_ptr()); // optional, like strict
            let redirect = GetProcAddress(module, b"raijin_adblock_redirect\0".as_ptr()); // optional, like strict
            let strict = GetProcAddress(module, b"raijin_adblock_strict\0".as_ptr()); // optional: an older pinned engine simply has no strict navigation set
            let cosmetic = GetProcAddress(module, b"raijin_adblock_cosmetic\0".as_ptr());
            let generic = GetProcAddress(module, b"raijin_adblock_generic_index\0".as_ptr());
            let procedural = GetProcAddress(module, b"raijin_adblock_procedural\0".as_ptr());
            let free_string = GetProcAddress(module, b"raijin_adblock_string_free\0".as_ptr());
            let free = GetProcAddress(module, b"raijin_adblock_free\0".as_ptr());
            let cap = GetProcAddress(module, b"raijin_adblock_relational_cap\0".as_ptr());
            let site = GetProcAddress(module, b"raijin_adblock_site\0".as_ptr()); // the site resolver for Shield rules and CNAME checks (cname::site)
            if [abi, create, check, cosmetic, generic, free_string, cap, free, site].iter().any(|p| p.is_null()) { return Err("engine exports missing".into()); }
            if std::mem::transmute::<_, Abi>(abi)() != 1 { return Err("engine ABI mismatch".into()); }
            if std::mem::transmute::<_, Abi>(cap)() != 32 { return Err("cosmetic capability mismatch".into()); }
            // The resolver outlives any one engine: the first bind keeps the library loaded for the life of the process.
            if crate::cname::bind_site(std::mem::transmute::<_, crate::cname::SiteFn>(site)) { LoadLibraryW(crate::webview::wide(&dll.to_string_lossy()).as_ptr()); }
            // The engine cache: a serialized core engine keyed by the pinned engine build and the exact rules (see `cache_read`); any problem simply compiles the rules as before.
            let create_cached = GetProcAddress(module, b"raijin_adblock_create_cached\0".as_ptr());
            let blob_of = GetProcAddress(module, b"raijin_adblock_blob\0".as_ptr());
            let blob_free = GetProcAddress(module, b"raijin_adblock_blob_free\0".as_ptr());
            let key = cache.map(|(_, pin)| format!("{}{}", pin.trim().to_ascii_lowercase(), rules_hash.to_ascii_lowercase()));
            let blob_alloc = GetProcAddress(module, b"raijin_adblock_blob_alloc\0".as_ptr());
            let create_owned = GetProcAddress(module, b"raijin_adblock_create_owned\0".as_ptr());
            // Preferred: the in-place load (the engine takes the buffer the cache was read into). Else the copying load of an older engine build.
            let (mut handle, mut from_cache) = (std::ptr::null_mut(), false);
            if let ((Some((path, _)), Some(k)), false) = ((&cache, &key), create_owned.is_null() || blob_alloc.is_null() || blob_free.is_null()) {
                if let Some((p, len)) = cache_read_into(path, k, std::mem::transmute::<_, BlobAlloc>(blob_alloc), std::mem::transmute::<_, BlobFree>(blob_free)) {
                    from_cache = true; handle = std::mem::transmute::<_, CreateOwned>(create_owned)(rules.as_ptr(), rules.len(), p, len); // the buffer is the engine's now, in every case
                }
            } else if let (Some((path, _)), Some(k)) = (&cache, &key) {
                if !create_cached.is_null() { if let Some(b) = cache_read(path, k) { from_cache = true; handle = std::mem::transmute::<_, CreateCached>(create_cached)(rules.as_ptr(), rules.len(), b.as_ptr(), b.len()); } }
            }
            if handle.is_null() { handle = std::mem::transmute::<_, Create>(create)(rules.as_ptr(), rules.len()); }
            if handle.is_null() { return Err("rules did not compile".into()); }
            if !from_cache && write_cache && !blob_of.is_null() && !blob_free.is_null() {
                if let (Some((path, _)), Some(k)) = (&cache, &key) {
                    let mut len = 0usize; let p = std::mem::transmute::<_, BlobOf>(blob_of)(handle, &mut len);
                    if !p.is_null() { cache_write(path, k, std::slice::from_raw_parts(p, len)); std::mem::transmute::<_, BlobFree>(blob_free)(p, len); }
                }
            }
            let marked = marked_lines(rules);
            let small = |text: &str| if text.is_empty() { std::ptr::null_mut() } else { std::mem::transmute::<_, Create>(create)(text.as_ptr(), text.len()) };
            let (standin_exempt, host_scoped) = (small(&marked.standin), [small(&marked.strict1p), small(&marked.strict3p)]);
            let engine=Engine { cname_exempt: marked.cname, standin_exempt, host_scoped, handle, check: std::mem::transmute::<_, Check>(check), cosmetic: std::mem::transmute::<_, Query>(cosmetic), generic: std::mem::transmute::<_, Query>(generic), strict: if strict.is_null() { None } else { Some(std::mem::transmute::<_, Strict>(strict)) }, redirect: if redirect.is_null() { None } else { Some(std::mem::transmute::<_, Redirect>(redirect)) }, urlskip: if urlskip.is_null() { None } else { Some(std::mem::transmute::<_, UrlSkip>(urlskip)) }, rewrite: { let f = GetProcAddress(module, b"raijin_adblock_rewrite\0".as_ptr()); if f.is_null() { None } else { Some(std::mem::transmute::<_, Query>(f)) } }, rewrite_request: { let f = GetProcAddress(module, b"raijin_adblock_rewrite_request\0".as_ptr()); if f.is_null() { None } else { Some(std::mem::transmute::<_, Redirect>(f)) } }, decide: { let f = GetProcAddress(module, b"raijin_adblock_decide\0".as_ptr()); if f.is_null() { None } else { Some(std::mem::transmute::<_, Decide>(f)) } }, csp: { let f = GetProcAddress(module, b"raijin_adblock_csp\0".as_ptr()); if f.is_null() { None } else { Some(std::mem::transmute::<_, Query>(f)) } }, procedural: if procedural.is_null() { None } else { Some(std::mem::transmute::<_, Query>(procedural)) }, free_string: std::mem::transmute::<_, FreeString>(free_string), free: std::mem::transmute::<_, Free>(free), _library: library,
                csp_patterns: csp_patterns(rules), scriptlets, scriptlet_table, rules_hash, ws_key: None, easy: Cell::new(easy), privacy: Cell::new(privacy), checked_at: Cell::new(checked_at), next_check: Cell::new(next_check), registration: std::cell::OnceCell::new() };
            Ok(engine)
        }
}
// WPF's NativeRuleUpdate.Compile for the filter-maintenance worker: the pinned engine must compile `rules`, block the known ad
// script and leave an ordinary one alone.
pub fn canary(dir: &Path, rules: &[u8]) -> Result<(), String> {
    if rules.is_empty() || rules.len() > 16*1024*1024 { return Err("Rule size bound".into()); }
    std::str::from_utf8(rules).map_err(|_| "Rule bytes are not valid UTF-8.".to_string())?;
    let dll = dir.join("raijin_adblock.dll");
    let pins = std::fs::read_to_string(dir.join("native-binaries.json")).map_err(|e| e.to_string())?;
    verify(&dll, &json_string(&pins, "raijin_adblock.dll").ok_or("engine pin missing")?)?;
    let engine = instantiate(&dll, rules, sha256_hex(rules), None, false, String::new(), crate::documents::Table::build(""), 0, 0, 0, 0)?;
    if engine.blocks(CANARY_BLOCKED, CANARY_PAGE, "script", "GET") && !engine.blocks(CANARY_ORDINARY, CANARY_PAGE, "script", "GET") { Ok(()) } else { Err("Native canary failed".into()) }
}

// WebView2 resource context → engine request type, exactly as NativeRequestClassification.Type.
// Meta's own sign-in risk signals (owner decision 2026-11-17, as Brave Shields does): on facebook.com and instagram.com pages, their own
// first-party activity logging (`/ajax/bz`, `/ajax/qm/`, blocked by EasyPrivacy) is allowed; without it first sign-ins met CAPTCHAs.
// Only those two paths, only https, only to the same Meta site as the page; Meta requests from other sites stay blocked.
pub fn meta_own_logging(url: &str, source: &str) -> bool {
    fn split(u: &str) -> Option<(&'static str, &str)> {
        let rest = u.strip_prefix("https://")?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = rest[..end].to_ascii_lowercase();
        let site = ["facebook.com", "instagram.com"].into_iter().find(|s| host == *s || host.strip_suffix(s).is_some_and(|p| p.ends_with('.')))?;
        Some((site, &rest[end..]))
    }
    let (Some((site, path)), Some((page, _))) = (split(url), split(source)) else { return false };
    let bz = path.strip_prefix("/ajax/bz").is_some_and(|r| r.is_empty() || r.starts_with('?'));
    site == page && (bz || path.starts_with("/ajax/qm/"))
}

pub fn request_type(context: i32, main: bool) -> &'static str {
    match context {
        1 => if main { "document" } else { "subdocument" },
        2 => "stylesheet", 3 => "image", 4 => "media", 5 => "font", 6 => "script",
        7 | 8 | 10 => "xmlhttprequest", 11 => "websocket", 14 => "ping", _ => "other",
    }
}

pub(crate) fn json_string(json: &str, key: &str) -> Option<String> {
    let at = json.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = &json[at..];
    let start = rest.find('"')? + 1;
    let end = rest[start..].find('"')? + start;
    Some(rest[start..end].to_string())
}

fn verify(path: &Path, expected: &str) -> Result<(), String> {
    verify_bytes(&std::fs::read(path).map_err(|e| e.to_string())?, path, expected).map(|_| ())
}
// The pinned hash check on bytes already read; returns the hash so the caller does not hash the same bytes again.
fn verify_bytes(data: &[u8], path: &Path, expected: &str) -> Result<String, String> {
    let hash = sha256_hex(data);
    if hash.eq_ignore_ascii_case(expected.trim()) { Ok(hash) } else { Err(format!("{} failed its integrity check", path.display())) }
}

// SHA-256 (FIPS 180-4), dependency-free. The 5 MB engine and 4 MB rules are hashed at every start, so full blocks are compressed straight from the caller's buffer (only the final one or two
// padded blocks are copied) and, on a CPU with the SHA extensions (checked at run time), by the hardware instructions: measured on the 5 MB engine about 20 ms portable against about 2 ms.
// (The Windows CNG call was measured too and was no faster than the portable code.) A test pins both paths to the same bytes.
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2];
fn sha256_compress_portable(h: &mut [u32; 8], blocks: &[u8]) {
    for chunk in blocks.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 { w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]); }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = *h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for i in 0..8 { h[i] = h[i].wrapping_add(v[i]); }
    }
}
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
unsafe fn sha256_compress_ni(h: &mut [u32; 8], blocks: &[u8]) {
    use std::arch::x86_64::*;
    unsafe {
        let mask = _mm_set_epi64x(0x0c0d_0e0f_0809_0a0b_u64 as i64, 0x0405_0607_0001_0203_u64 as i64);
        let dcba = _mm_loadu_si128(h.as_ptr() as *const __m128i);
        let hgfe = _mm_loadu_si128(h.as_ptr().add(4) as *const __m128i);
        let cdab = _mm_shuffle_epi32(dcba, 0xB1);
        let efgh = _mm_shuffle_epi32(hgfe, 0x1B);
        let mut abef = _mm_alignr_epi8(cdab, efgh, 8);
        let mut cdgh = _mm_blend_epi16(efgh, cdab, 0xF0);
        for block in blocks.chunks_exact(64) {
            let (abef_save, cdgh_save) = (abef, cdgh);
            let p = block.as_ptr() as *const __m128i;
            let mut w = [_mm_shuffle_epi8(_mm_loadu_si128(p), mask), _mm_shuffle_epi8(_mm_loadu_si128(p.add(1)), mask), _mm_shuffle_epi8(_mm_loadu_si128(p.add(2)), mask), _mm_shuffle_epi8(_mm_loadu_si128(p.add(3)), mask)];
            for i in 0..16 {
                if i >= 4 {
                    // the next four message words from the previous sixteen
                    let (v0, v1, v2, v3) = (w[i % 4], w[(i + 1) % 4], w[(i + 2) % 4], w[(i + 3) % 4]);
                    let t = _mm_add_epi32(_mm_sha256msg1_epu32(v0, v1), _mm_alignr_epi8(v3, v2, 4));
                    w[i % 4] = _mm_sha256msg2_epu32(t, v3);
                }
                let wk = _mm_add_epi32(w[i % 4], _mm_loadu_si128(SHA256_K.as_ptr().add(4 * i) as *const __m128i));
                cdgh = _mm_sha256rnds2_epu32(cdgh, abef, wk);
                abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32(wk, 0x0E));
            }
            abef = _mm_add_epi32(abef, abef_save); cdgh = _mm_add_epi32(cdgh, cdgh_save);
        }
        let feba = _mm_shuffle_epi32(abef, 0x1B);
        let dchg = _mm_shuffle_epi32(cdgh, 0xB1);
        _mm_storeu_si128(h.as_mut_ptr() as *mut __m128i, _mm_blend_epi16(feba, dchg, 0xF0));
        _mm_storeu_si128(h.as_mut_ptr().add(4) as *mut __m128i, _mm_alignr_epi8(dchg, feba, 8));
    }
}
fn sha256_with(data: &[u8], hardware: bool) -> String { sha256_joined(&[], data, hardware) }
// The hash of `head` followed by `data` without joining them in memory (the rules snapshot signs its 44-byte header with 7 MB of rules).
pub fn sha256_hex_joined(head: &[u8], data: &[u8]) -> String { sha256_joined(head, data, true) }
fn sha256_joined(head: &[u8], data: &[u8], hardware: bool) -> String {
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let total = head.len() + data.len();
    // the head and as much of the data as fills its last block
    let taken = ((64 - head.len() % 64) % 64).min(data.len());
    let mut first = Vec::new(); if !head.is_empty() { first.reserve_exact(head.len() + taken); first.extend_from_slice(head); first.extend_from_slice(&data[..taken]); }
    let data = &data[if head.is_empty() { 0 } else { taken }..];
    let (first, data) = if first.len() % 64 == 0 { (first, data) } else { return sha256_joined(&[], &first, hardware) }; // all of it fits below one block boundary
    let full = data.len() / 64 * 64;
    // only the last one or two blocks (the remainder, 0x80, zeros, the bit length) are built in a small buffer
    let mut tail = Vec::with_capacity(128); tail.extend_from_slice(&data[full..]); tail.push(0x80);
    while tail.len() % 64 != 56 { tail.push(0); }
    tail.extend_from_slice(&(total as u64).wrapping_mul(8).to_be_bytes());
    #[cfg(target_arch = "x86_64")]
    if hardware && is_x86_feature_detected!("sha") && is_x86_feature_detected!("sse4.1") && is_x86_feature_detected!("ssse3") {
        unsafe { sha256_compress_ni(&mut h, &first); sha256_compress_ni(&mut h, &data[..full]); sha256_compress_ni(&mut h, &tail); }
        return h.iter().map(|x| format!("{x:08x}")).collect();
    }
    let _ = hardware;
    sha256_compress_portable(&mut h, &first); sha256_compress_portable(&mut h, &data[..full]); sha256_compress_portable(&mut h, &tail);
    h.iter().map(|x| format!("{x:08x}")).collect()
}
pub fn sha256_hex(data: &[u8]) -> String { sha256_with(data, true) }

// The page a strict-blocked top-level navigation shows (served locally with a 403; no script, inert CSS only, light and dark).
const MALWARE_PAGE: &str = "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><meta name=color-scheme content=\"light dark\"><title>This site is unsafe</title>\
<style>:root{--bg:#f6f6f7;--fg:#1b1b1f;--mut:#5f6268;--card:#fff;--line:#d9dadf;--acc:#c42b1c}@media(prefers-color-scheme:dark){:root{--bg:#1c1c1f;--fg:#ececf0;--mut:#a3a5ad;--card:#26262b;--line:#3a3a41;--acc:#ff6b5e}}\
html,body{height:100%;margin:0}body{display:flex;align-items:center;justify-content:center;background:var(--bg);color:var(--fg);font:15px/1.5 'Segoe UI Variable Text','Segoe UI',sans-serif}\
main{max-width:520px;margin:24px;padding:28px 32px;background:var(--card);border:1px solid var(--line);border-radius:12px}\
.ic{display:block;margin:0 0 10px;color:var(--acc)}h1{margin:0 0 6px;font-size:22px;color:var(--acc)}.host{margin:0 0 16px;font:600 15px 'Cascadia Mono',Consolas,monospace;word-break:break-all}p{margin:0 0 12px}.mut{color:var(--mut);font-size:13px;margin:0}</style>\
<main><svg class=ic viewBox=\"0 0 24 24\" width=34 height=34 aria-hidden=true><path fill=none stroke=currentColor stroke-width=1.8 stroke-linejoin=round d=\"M12 3 4.5 6v5.5c0 4.6 3.1 8.2 7.5 9.5 4.4-1.3 7.5-4.9 7.5-9.5V6z\"/><path fill=none stroke=currentColor stroke-width=1.8 stroke-linecap=round d=\"M12 8.5v4.3M12 16h.01\"/></svg><h1>This site is unsafe</h1><p class=host>{HOST}</p>\
<p>This site is known to contain malware. Raijin blocked it before anything loaded, so nothing was sent to it.</p>\
<p class=mut>If you are sure it is safe, pause Shield for this site from the Shield button, then reload.</p></main>";
pub fn malware_page(origin: &str) -> String {
    let host = origin.split_once("://").map_or(origin, |(_, h)| h);
    let mut safe = String::with_capacity(host.len());
    for c in host.chars() { match c { '&' => safe.push_str("&amp;"), '<' => safe.push_str("&lt;"), '>' => safe.push_str("&gt;"), '"' => safe.push_str("&quot;"), '\'' => safe.push_str("&#39;"), c if c.is_control() => {}, c => safe.push(c) } }
    MALWARE_PAGE.replace("{HOST}", &safe)
}
#[cfg(test)] mod meta_logging_tests {
    use super::meta_own_logging as allowed;
    #[test] fn only_metas_own_logging_on_its_own_pages() {
        let fb = "https://www.facebook.com/login/"; let ig = "https://www.instagram.com/accounts/login/";
        assert!(allowed("https://www.facebook.com/ajax/bz", fb));
        assert!(allowed("https://www.facebook.com/ajax/bz?__a=1", fb));
        assert!(allowed("https://www.facebook.com/ajax/qm/?x=1", fb));
        assert!(allowed("https://www.instagram.com/ajax/bz?x", ig));
        assert!(allowed("https://m.facebook.com/ajax/bz", "https://facebook.com/"));
        assert!(!allowed("https://www.facebook.com/ajax/bz", "https://news.example/"), "Meta logging from other sites stays blocked");
        assert!(!allowed("https://www.instagram.com/ajax/bz", fb), "cross-site within Meta stays blocked");
        assert!(!allowed("https://www.facebook.com/tr/?id=1", fb), "the pixel and other paths are unchanged");
        assert!(!allowed("https://www.facebook.com/ajax/bzz", fb));
        assert!(!allowed("https://connect.facebook.net/en_US/fbevents.js", fb));
        assert!(!allowed("http://www.facebook.com/ajax/bz", "http://www.facebook.com/"), "https only");
        assert!(!allowed("https://evilfacebook.com/ajax/bz", "https://evilfacebook.com/"));
        assert!(!allowed("https://facebook.com.evil.test/ajax/bz", "https://facebook.com.evil.test/"));
    }
}
#[cfg(test)] mod malware_page_tests {
    use super::malware_page;
    #[test] fn host_is_escaped_and_page_is_inert() {
        let p = malware_page("https://a\"><script>x</script>.test");
        assert!(!p.contains("<script") && p.contains("a&quot;&gt;&lt;script&gt;x&lt;/script&gt;.test") && p.contains("This site is unsafe"));
        assert!(malware_page("http://127.0.0.1:8080").contains("127.0.0.1:8080"));
    }
}

// `data:<mime>;base64,<body>` as the engine returns a redirect stand-in. Bounded; the MIME type is restricted to a plain token.
pub fn parse_data_url(data: &str) -> Option<(String, Vec<u8>)> {
    let rest = data.strip_prefix("data:")?; let (mime, body) = rest.split_once(";base64,")?;
    if mime.is_empty() || mime.len() > 64 || !mime.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'+' | b'.' | b'-')) || body.len() > 400_000 { return None; }
    let val = |c: u8| -> Option<u32> { match c { b'A'..=b'Z' => Some((c - b'A') as u32), b'a'..=b'z' => Some((c - b'a') as u32 + 26), b'0'..=b'9' => Some((c - b'0') as u32 + 52), b'+' => Some(62), b'/' => Some(63), _ => None } };
    let bytes = body.trim_end_matches('=').as_bytes(); let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32; for (i, c) in chunk.iter().enumerate() { n |= val(*c)? << (18 - 6 * i as u32); }
        out.push((n >> 16) as u8); if chunk.len() > 2 { out.push((n >> 8) as u8); } if chunk.len() > 3 { out.push(n as u8); }
    }
    Some((mime.to_string(), out))
}
#[cfg(test)] mod redirect_url_tests {
    use super::parse_data_url;
    #[test] fn decodes_padded_and_unpadded_bodies_and_rejects_bad_input() {
        assert_eq!(parse_data_url("data:text/plain;base64,Zm9vYg==").unwrap(), ("text/plain".into(), b"foob".to_vec()));
        assert_eq!(parse_data_url("data:application/javascript;base64,Zm8=").unwrap().1, b"fo".to_vec());
        assert_eq!(parse_data_url("data:image/gif;base64,").unwrap().1, Vec::<u8>::new());
        assert!(parse_data_url("data:text/html,<b>x</b>").is_none() && parse_data_url("data:te xt/plain;base64,Zg==").is_none() && parse_data_url("data:text/plain;base64,Z$==").is_none() && parse_data_url("http://x/").is_none());
    }
}// Opt-in: where the start-up engine load goes (RAIJIN_PACKAGE=<staged build dir> [RAIJIN_DATA=<disposable profile dir with NativeFilters/native-rules.snapshot>] cargo test --release load_stages -- --ignored --nocapture).
#[cfg(test)] mod cache_tests {
    use super::*;
    #[test] fn the_cache_file_is_keyed_checked_and_replaced_atomically() {
        let dir = std::env::temp_dir().join(format!("raijin-cache-test-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); let path = dir.join("NativeFilters").join("engine-cache.bin");
        let key = "a".repeat(64) + &"b".repeat(64); let other = "a".repeat(64) + &"c".repeat(64); let blob: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
        assert!(cache_read(&path, &key).is_none(), "no file yet");
        cache_write(&path, &key, &blob); assert_eq!(cache_read(&path, &key).as_deref(), Some(&blob[..]));
        assert!(cache_read(&path, &other).is_none(), "another engine or rule set never reads it");
        assert!(cache_read(&path, "short").is_none());
        let mut bytes = std::fs::read(&path).unwrap(); let n = bytes.len(); bytes[n / 2] ^= 1; std::fs::write(&path, &bytes).unwrap(); assert!(cache_read(&path, &key).is_none(), "a flipped byte is refused");
        cache_write(&path, &key, &blob); let full = std::fs::read(&path).unwrap(); std::fs::write(&path, &full[..full.len() - 10]).unwrap(); assert!(cache_read(&path, &key).is_none(), "a truncated file is refused");
        std::fs::write(&path, b"RJENGC01 not a cache").unwrap(); assert!(cache_read(&path, &key).is_none());
        cache_write(&path, &other, &blob); assert!(cache_read(&path, &key).is_none() && cache_read(&path, &other).is_some(), "a new key replaces the old file");
        assert!(std::fs::read_dir(path.parent().unwrap()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains(".tmp")), "no temporary file is left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
#[cfg(test)] mod cosmetics_script_dump {
    use super::*;
    // Opt-in: writes the cosmetic script a page at RAIJIN_URL receives (RAIJIN_PACKAGE, optional RAIJIN_DATA, RAIJIN_OUT) and prints its size and how long building it takes.
    #[test] #[ignore] fn cosmetics_script_dump() {
        let (Ok(dir), Ok(out), Ok(url)) = (std::env::var("RAIJIN_PACKAGE"), std::env::var("RAIJIN_OUT"), std::env::var("RAIJIN_URL")) else { return };
        let data = std::env::var("RAIJIN_DATA").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("raijin-load-stages-empty")); let _ = std::fs::create_dir_all(&data);
        let e = Engine::load(std::path::Path::new(&dir), &data, None, true).unwrap();
        let t = std::time::Instant::now(); let mut s = String::new(); for _ in 0..50 { s = e.cosmetics(&url, true); } let per = t.elapsed().as_secs_f64() * 1000.0 / 50.0;
        eprintln!("COSMSCRIPT url={url} bytes={} build_ms={per:.2}", s.len()); std::fs::write(out, s).unwrap();
    }
}
#[cfg(test)] mod load_stages {
    use super::*;
    #[test] #[ignore] fn load_stages() {
        let Ok(dir) = std::env::var("RAIJIN_PACKAGE") else { return };
        let dir = std::path::PathBuf::from(dir); let data = std::env::var("RAIJIN_DATA").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir().join("raijin-load-stages-empty")); let _ = std::fs::create_dir_all(&data);
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        let pins = std::fs::read_to_string(dir.join("native-binaries.json")).unwrap();
        verify(&dir.join("raijin_adblock.dll"), &json_string(&pins, "raijin_adblock.dll").unwrap()).unwrap(); eprintln!("LOAD verify dll          {:7.1} ms", ms(t));
        let prov = std::fs::read_to_string(dir.join("Assets/UnifiedRules.provenance.json")).unwrap();
        let t = std::time::Instant::now(); verify(&dir.join("Assets/UnifiedRules.txt"), &json_string(&prov, "compiledSha256").unwrap()).unwrap(); eprintln!("LOAD verify rules        {:7.1} ms", ms(t));
        let rules = std::fs::read(dir.join("Assets/UnifiedRules.txt")).unwrap();
        let t = std::time::Instant::now(); let table = crate::documents::Table::build(std::str::from_utf8(&rules).unwrap()); eprintln!("LOAD scriptlet table     {:7.1} ms", ms(t));
        let t = std::time::Instant::now(); let _loader = crate::documents::loader(&table); eprintln!("LOAD registered script   {:7.1} ms", ms(t));
        let t = std::time::Instant::now(); let e = Engine::load(&dir, &data, None, true).unwrap(); eprintln!("LOAD Engine::load total  {:7.1} ms  (rules {:.1} MB)", ms(t), rules.len() as f64 / 1048576.0); drop(e);
    }
}
// Opt-in: process memory of an engine load (RAIJIN_PACKAGE=<staged build>, RAIJIN_MEM_CASE=cold|prime|cached, RAIJIN_DATA=<scratch dir> shared by prime and cached; one case per process: the peak is per process).
#[cfg(test)] mod engine_memory {
    use super::*;
    #[repr(C)] #[derive(Default)] struct Pmc { cb: u32, faults: u32, peak_ws: usize, ws: usize, qpp: usize, qp: usize, qnpp: usize, qnp: usize, pagefile: usize, peak_pagefile: usize, private: usize }
    #[link(name = "psapi")] unsafe extern "system" { fn GetProcessMemoryInfo(p: *mut c_void, c: *mut Pmc, cb: u32) -> i32; }
    #[link(name = "kernel32")] unsafe extern "system" { fn GetCurrentProcess() -> *mut c_void; }
    fn mem() -> (f64, f64) { let mut c = Pmc { cb: size_of::<Pmc>() as u32, ..Default::default() }; unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb); } (c.private as f64 / 1048576.0, c.peak_pagefile as f64 / 1048576.0) }
    #[test] #[ignore] fn engine_memory() {
        let (Ok(dir), Ok(case)) = (std::env::var("RAIJIN_PACKAGE"), std::env::var("RAIJIN_MEM_CASE")) else { return };
        let dir = std::path::PathBuf::from(dir); let Ok(data) = std::env::var("RAIJIN_DATA").map(std::path::PathBuf::from) else { return }; if case == "cold" { let _ = std::fs::remove_dir_all(&data); } let _ = std::fs::create_dir_all(&data);
        if case == "prime" { drop(Engine::load(&dir, &data, None, true).unwrap()); return; } // writes the engine and scriptlet-table caches
        let (p0, _) = mem(); let t = std::time::Instant::now();
        let e = if case == "cold" { Engine::load(&dir, &data, None, false).unwrap() } else { Engine::load(&dir, &data, None, true).unwrap() };
        let ms = t.elapsed().as_secs_f64() * 1000.0; let (p1, peak) = mem();
        let reg: usize = e.scriptlets.len() + crate::website_popups::SAME_TAB_LINKS.len();
        eprintln!("ENGMEM case={case} load_ms={ms:.1} private_before={p0:.1} private_after={p1:.1} retained={:.1} peak_commit={peak:.1} scriptlets_chars={} table_cache_bytes={} csp_patterns={} registration_utf16_bytes={}", p1 - p0, e.scriptlets.len(), e.scriptlet_table.to_cache().len(), e.csp_patterns.len(), reg * 2);
        drop(e); let (p2, _) = mem(); eprintln!("ENGMEM case={case} private_after_drop={p2:.1} (released {:.1})", p1 - p2);
    }
}
#[cfg(test)] mod sha_tests {
    use super::*;
    #[test] fn the_hardware_and_portable_hashes_agree_and_match_known_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sha256_hex(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
        let big: Vec<u8> = (0..1_000_003u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        for n in [0usize, 1, 55, 56, 57, 63, 64, 65, 119, 120, 127, 128, 129, 1000, 65_536, 1_000_003] { assert_eq!(sha256_with(&big[..n], true), sha256_with(&big[..n], false), "{n}"); }
        for n in [0usize, 1, 19, 20, 21, 44, 63, 64, 65, 83, 84, 85, 128, 5000] { for h in [0usize, 1, 44, 63, 64, 65, 200] { for hw in [true, false] {
            assert_eq!(sha256_joined(&big[..h], &big[h..h + n], hw), sha256_with(&big[..h + n], hw), "{h}+{n}"); } } }
    }
}
// Opt-in rule-parity replay: the real publisher pipeline (normalize + combine, uBO-hosted lists trusted) over a directory of list files, the real engine DLL, and a TSV of requests
// (`key<TAB>url<TAB>page<TAB>type<TAB>method`); writes `key<TAB>block|redirect|allow`. RAIJIN_LISTS, RAIJIN_PACKAGE, RAIJIN_QUERIES, RAIJIN_OUT.
#[cfg(test)] mod oracle_replay {
    use super::*;
    #[test] #[ignore] fn replay() {
        let (Ok(lists), Ok(pkg), Ok(queries), Ok(out)) = (std::env::var("RAIJIN_LISTS"), std::env::var("RAIJIN_PACKAGE"), std::env::var("RAIJIN_QUERIES"), std::env::var("RAIJIN_OUT")) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let ids = ["easylist", "easyprivacy", "ubo-filters", "ubo-privacy", "ubo-badware", "ubo-unbreak", "peter-lowe", "easylist-cookie", "ubo-quickfixes", "urlhaus"];
        let data: Vec<Vec<u8>> = ids.iter().map(|id| crate::publisher::normalize(&std::fs::read(format!("{lists}/{id}.txt")).unwrap(), None, now).unwrap_or_else(|e| panic!("{id}: {}", e.message()))).collect();
        let refs: Vec<&[u8]> = data.iter().map(|d| d.as_slice()).collect(); let trusted: Vec<bool> = ids.iter().map(|id| id.starts_with("ubo-")).collect();
        let minimum: Vec<usize> = ids.iter().map(|id| crate::publisher::spec(id).unwrap().minimum).collect();
        let rules = crate::publisher::combine_trusted(&refs, &trusted, Some(&minimum), now).unwrap_or_else(|e| panic!("combine: {}", e.message()));
        eprintln!("REPLAY combined rules {:.1} MB", rules.len() as f64 / 1048576.0);
        if let Ok(path) = std::env::var("RAIJIN_RULES_OUT") { std::fs::write(path, &rules).unwrap(); }
        let engine = instantiate(&std::path::PathBuf::from(&pkg).join("raijin_adblock.dll"), &rules, sha256_hex(&rules), None, false, String::new(), crate::documents::Table::build(""), 0, 0, 0, 0).unwrap();
        let mut result = String::new(); let (mut b, mut r) = (0, 0);
        for line in std::fs::read_to_string(&queries).unwrap().lines() {
            let f: Vec<&str> = line.split('\t').collect(); if f.len() != 5 { continue; }
            let source = if f[2].is_empty() { f[1] } else { f[2] };
            let verdict = if f[3] == "document" && engine.rewrite_url(f[1]).is_some() { "rewrite" } else if engine.blocks(f[1], source, f[3], f[4]) { if engine.redirect(f[1], source, f[3], f[4]).is_some() { r += 1; "redirect" } else { b += 1; "block" } } else { "allow" };
            result.push_str(f[0]); result.push('\t'); result.push_str(verdict); result.push('\n');
        }
        std::fs::write(&out, result).unwrap(); eprintln!("REPLAY {b} block, {r} redirect");
    }
}

// The DevTools URL patterns of the documents `$csp` rules can apply to: one `*://host*/*` (also a port) and one `*://*.host*/*` per host named by a rule (`||host...` or `domain=`), at most 192 hosts. The shell pauses
// only responses that match, so a page on any other host is never intercepted. Rules the publisher kept are always scoped this way; an entity (`domain=site.*`) or a regex pattern is not a host and adds none.
// The marked lines the projection writes (publisher::marked_exception, marked_strict): cname exception hosts, and the stand-in exception, strict1p and
// strict3p rules, each as one rules text for a small engine.
// The rules as text. They are valid UTF-8 (checked when they are read), which this confirms far faster than the lossy conversion walks them.
fn rule_text(rules: &[u8]) -> std::borrow::Cow<'_, str> { std::str::from_utf8(rules).map_or_else(|_| String::from_utf8_lossy(rules), std::borrow::Cow::Borrowed) }
// `text[from..].find(needle)` for a needle that is rare in megabytes of text: `contains` is vectorised, `find` is not, so only a block that holds it is searched.
fn find_from(text: &str, from: usize, needle: &str) -> Option<usize> {
    let edge = |mut at: usize| { while !text.is_char_boundary(at) { at += 1; } at };
    let mut at = from;
    while at < text.len() {
        let end = edge((at + 16 * 1024).min(text.len())); let block = &text[at..edge((end + needle.len()).min(text.len()))];
        if block.contains(needle) { return block.find(needle).map(|i| at + i); }
        at = end;
    }
    None
}
#[cfg(test)] #[test] fn block_search_finds_what_find_finds() {
    let text: String = (0..60_000).map(|i| if i % 5000 == 4999 { "$csp=é" } else { "a$cé" }).collect(); let mut from = 0;
    loop { let want = text[from..].find("$csp=").map(|i| from + i); assert_eq!(find_from(&text, from, "$csp="), want); let Some(w) = want else { break }; from = w + 1; }
    assert_eq!((find_from("", 0, "x"), find_from("ab", 2, "b"), find_from("ab", 1, "b")), (None, None, Some(1)));
    for pad in 16_370..16_390 { let t = format!("{}$csp=x", "a".repeat(pad)); assert_eq!(find_from(&t, 0, "$csp="), Some(pad)); }
}
#[derive(Default)] pub(crate) struct Marked { cname: Vec<String>, standin: String, strict1p: String, strict3p: String }
pub(crate) fn marked_lines(rules: &[u8]) -> Marked {
    let text = rule_text(rules);
    let mut m = Marked::default();
    let mut from = 0usize;
    while let Some(at) = find_from(&text, from, "\n! raijin ") {
        let start = at + 1; let end = text[start..].find('\n').map_or(text.len(), |i| start + i); from = end;
        let line = text[start..end].trim_end();
        if let Some(host) = line.strip_prefix(crate::publisher::CNAME_EXCEPTION) { if m.cname.len() < 1024 { m.cname.push(host.to_string()); } continue; }
        let (rule, into) = if let Some(r) = line.strip_prefix(crate::publisher::STANDIN_EXCEPTION) { (r, &mut m.standin) }
            else if let Some(r) = line.strip_prefix(crate::publisher::STRICT1P) { (r, &mut m.strict1p) }
            else if let Some(r) = line.strip_prefix(crate::publisher::STRICT3P) { (r, &mut m.strict3p) } else { continue };
        if into.len() < 262_144 { into.push_str(rule); into.push('\n'); }
    }
    m
}
// `host` (a same-site subdomain) is covered by `||entry^`, or by `||stem.*^` when its site is the stem under a public suffix.
fn cname_exempt(entries: &[String], host: &str, site: fn(&str) -> &str) -> bool {
    entries.iter().any(|e| match e.strip_suffix(".*") {
        Some(stem) => site(host).strip_prefix(stem).is_some_and(|s| s.starts_with('.')),
        None => host == e || host.strip_suffix(e.as_str()).is_some_and(|p| p.ends_with('.')),
    })
}
pub(crate) fn csp_patterns(rules: &[u8]) -> Vec<String> {
    let text = rule_text(rules);
    let mut hosts: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut from = 0usize;
    while let Some(at) = find_from(&text, from, "$csp=") {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1); let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        from = end;
        let line = text[start..end].trim();
        if line.starts_with('!') || line.starts_with("@@") { continue; }
        let Some((pattern, options)) = line.rsplit_once('$') else { continue };
        let plain = |h: &str| !h.is_empty() && h.len() <= 253 && h.contains('.') && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') && !h.starts_with('.') && !h.ends_with('.');
        if let Some(rest) = pattern.strip_prefix("||") {
            let host: String = rest.chars().take_while(|c| !matches!(c, '^' | '/' | ':' | '*' | '?' | '|')).collect();
            if plain(&host) { hosts.insert(host.to_ascii_lowercase()); }
        } else if let Some(list) = line[at - start..].split(',').find_map(|o| o.strip_prefix("domain=")).or_else(|| options.split(',').find_map(|o| o.strip_prefix("domain="))) {
            for d in list.split('|') { if !d.starts_with('~') && plain(d) { hosts.insert(d.to_ascii_lowercase()); } }
        }
        if hosts.len() >= 192 { break; }
    }
    hosts.into_iter().flat_map(|h| [format!("*://{h}*/*"), format!("*://*.{h}*/*")]).collect()
}
#[cfg(test)] mod csp_pattern_tests {
    use super::csp_patterns;
    #[test] fn patterns_cover_only_hosts_named_by_csp_rules() {
        let rules = b"! comment $csp=x\n||ads.example^$csp=worker-src 'none'\n@@||ok.example^$csp\n||path.example/a/b^$csp=frame-src 'none',domain=ignored.example\n*$csp=script-src 'self',domain=a.example|~b.example|site.*\n||plain.example^$script\n";
        let p = csp_patterns(rules);
        assert_eq!(p, ["*://a.example*/*", "*://*.a.example*/*", "*://ads.example*/*", "*://*.ads.example*/*", "*://path.example*/*", "*://*.path.example*/*"].map(String::from));
    }
}
#[cfg(test)] mod marked_exception_tests {
    use super::*;
    #[test] fn marked_lines_are_read_and_cname_hosts_match_subdomains_and_any_suffix() {
        let rules = b"! Raijin generic projection: 1\n! raijin cname exception: crackle.com\n! raijin cname exception: google.*\n! raijin stand-in exception: ||ads.test/a.js$script,domain=v.test\n||x.test^\n";
        let m = marked_lines(rules); let (cname, standin) = (m.cname, m.standin);
        assert_eq!(cname, vec!["crackle.com".to_string(), "google.*".to_string()]);
        assert_eq!(standin, "||ads.test/a.js$script,domain=v.test\n");
        fn site(h: &str) -> &str { let cut = if h.ends_with(".co.uk") { h.len() - 6 } else { h.rfind('.').unwrap() }; &h[h[..cut].rfind('.').map_or(0, |i| i + 1)..] }
        for yes in ["crackle.com", "metrics.crackle.com", "a.b.crackle.com", "www.google.co.uk", "stats.google.com"] { assert!(cname_exempt(&cname, yes, site), "{yes}"); }
        for no in ["notcrackle.com", "crackle.com.evil.test", "googlex.com", "google-analytics.com", "metrics.other.com"] { assert!(!cname_exempt(&cname, no, site), "{no}"); }
    }
    // The pinned engine of this checkout: a stand-in exception keeps the request blocked but drops the stand-in, on the named site only.
    #[test] fn a_stand_in_exception_keeps_the_block_and_drops_the_stand_in() {
        let dll = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries").join("raijin_adblock.dll");
        let rules = b"! Raijin generic projection: 1\n! raijin stand-in exception: ||ads.test/a.js$script,domain=v.test\n||ads.test^$third-party\n||ads.test/a.js$script,redirect-rule=noop.js\n";
        let e = instantiate(&dll, rules, sha256_hex(rules), None, false, String::new(), crate::documents::Table::build(""), 0, 0, 0, 0).unwrap();
        let url = "https://ads.test/a.js";
        for page in ["https://v.test/", "https://other.test/"] { assert!(e.blocks(url, page, "script", "GET"), "{page}"); }
        assert!(e.redirect(url, "https://v.test/", "script", "GET").is_none());
        assert!(e.redirect(url, "https://other.test/", "script", "GET").is_some_and(|(mime, _)| mime.contains("javascript")));
    }
    #[test] fn strict_party_rules_compare_hosts_not_sites() {
        let dll = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries").join("raijin_adblock.dll");
        let rules = b"! Raijin generic projection: 1\n! raijin strict1p: ||site.test/one.js$script,1p\n! raijin strict3p: ||site.test/three.js$script,1p\n||x.test^\n";
        let e = instantiate(&dll, rules, sha256_hex(rules), None, false, String::new(), crate::documents::Table::build(""), 0, 0, 0, 0).unwrap();
        let go = |url: &str, page: &str| e.host_scoped_blocks(url, page, "script", "GET");
        assert!(go("https://site.test/one.js", "https://site.test/") && !go("https://site.test/one.js", "https://www.site.test/"));
        assert!(!go("https://site.test/three.js", "https://site.test/") && go("https://site.test/three.js", "https://www.site.test/"));
        assert!(!go("https://site.test/three.js", "https://other.test/"), "1p still limits the strict3p rule to the same site");
        assert!(!e.blocks("https://site.test/one.js", "https://site.test/", "script", "GET"), "the main engine never sees these rules");
    }
}
#[cfg(test)] mod engine_cache_read_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn alloc(len: usize) -> *mut u8 { LIVE.fetch_add(1, SeqCst); Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8 }
    unsafe extern "C" fn free(p: *mut u8, len: usize) { LIVE.fetch_sub(1, SeqCst); drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len)) }); }
    #[test] fn the_in_place_reader_accepts_only_an_exact_cache_and_frees_what_it_refuses() { unsafe {
        let dir = std::env::temp_dir().join(format!("raijin-cache-into-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let (key, other) = ("a".repeat(128), "b".repeat(128)); let blob: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
        let path = dir.join("engine-cache.bin"); cache_write(&path, &key, &blob);
        let (p, len) = cache_read_into(&path, &key, alloc, free).expect("a good cache loads");
        assert_eq!(std::slice::from_raw_parts(p, len), &blob[..]); assert_eq!(cache_read(&path, &key).as_deref(), Some(&blob[..]), "both readers agree"); free(p, len);
        assert!(cache_read_into(&path, &other, alloc, free).is_none(), "another engine build or rules");
        let good = std::fs::read(&path).unwrap();
        let bad = |edit: &dyn Fn(&mut Vec<u8>)| { let mut b = good.clone(); edit(&mut b); std::fs::write(&path, &b).unwrap(); cache_read_into(&path, &key, alloc, free).is_none() };
        assert!(bad(&|b| { let n = b.len(); b[n - 1] ^= 1; }), "checksum");
        assert!(bad(&|b| b.push(0)), "trailing byte");
        assert!(bad(&|b| { b.pop(); }), "truncated");
        assert!(bad(&|b| b[136] ^= 1), "length field");
        assert!(bad(&|b| b[0] = b'X'), "magic");
        assert!(bad(&|b| b.truncate(CACHE_HEADER)), "header only");
        assert!(cache_read_into(&dir.join("missing.bin"), &key, alloc, free).is_none());
        assert_eq!(LIVE.load(SeqCst), 0, "every refused buffer was freed");
        let _ = std::fs::remove_dir_all(&dir);
    } }
}
