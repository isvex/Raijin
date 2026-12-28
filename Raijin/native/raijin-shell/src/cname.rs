// CNAME uncloaking (a feature of uBlock Origin that uBOL cannot have, because an extension cannot see DNS answers): a tracker can hide behind a subdomain of the site you visit
// (`metrics.site.com` -> `collect.tracker.net`), where a filter for `tracker.net` never sees it. For a request to a subdomain of the page's own site the shell looks up the canonical name,
// and when the same request to that name would be blocked, it is blocked.
//  * Only same-site subdomains are looked up (a cloaked host is one by definition); IP addresses and the page's own host never are.
//  * Bundled tracker aliases can be matched on the first request. Other lookups run on a worker thread and are remembered for the record's lifetime (ADR 0095).
//    The first request to an unknown subdomain can pass before its answer arrives. At most 4 lookups run at once and 4,096 answers are kept.
//  * It asks the resolver the browser itself uses: the Secure DNS provider when one is chosen (never the plain system resolver then,
//    even if the provider cannot be reached), otherwise the system resolver. The name is sent nowhere else (ADR 0097).
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

#[repr(C)] struct DnsRecord { next: *mut DnsRecord, name: *mut u16, kind: u16, len: u16, flags: u32, ttl: u32, reserved: u32, host: *mut u16 }
type QueryFn = unsafe extern "system" fn(*const u16, u16, u32, *mut c_void, *mut *mut DnsRecord, *mut *mut c_void) -> i32;
type FreeFn = unsafe extern "system" fn(*mut DnsRecord, i32);
// dnsapi.dll is loaded at run time (the toolchain has no import library for it).
fn api() -> Option<(QueryFn, FreeFn)> {
    static API: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    let (q, f) = (*API.get_or_init(|| unsafe {
        let m = crate::LoadLibraryW(crate::webview::wide("dnsapi.dll").as_ptr());
        if m.is_null() { return None; }
        let (q, f) = (crate::GetProcAddress(m, b"DnsQuery_W\0".as_ptr()), crate::GetProcAddress(m, b"DnsRecordListFree\0".as_ptr()));
        (!q.is_null() && !f.is_null()).then_some((q as usize, f as usize))
    }))?;
    Some(unsafe { (std::mem::transmute::<usize, QueryFn>(q), std::mem::transmute::<usize, FreeFn>(f)) })
}

// An answer is used until it expires and then once more while it is looked up again (stale-while-revalidate), so a refresh never lets a
// known alias through. The lifetime is the record's own, within bounds; a failed lookup is retried after the shortest.
const MIN_LIFE: u32 = 60;
const MAX_LIFE: u32 = 3600;
struct Known { canonical: Option<String>, until: Instant }
#[derive(Default)] struct State { known: HashMap<String, Known>, pending: HashSet<String> }
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    #[cfg_attr(not(feature = "fault-injection"), allow(unused_mut))] let mut s = State::default();
    // Test seam (fault-injection builds only): `host=canonical,host=canonical` answers without asking DNS.
    #[cfg(feature = "fault-injection")]
    if let Ok(list) = std::env::var("RAIJIN_TEST_CNAME") { for pair in list.split(',') { if let Some((h, c)) = pair.split_once('=') { s.known.insert(h.to_string(), Known { canonical: Some(c.to_string()), until: Instant::now() + Duration::from_secs(86400) }); } } }
    Mutex::new(s)
});
const MAX_PENDING: usize = 4;
const MAX_KNOWN: usize = 4096;

// The host of an http(s) URL, lower case, without credentials or port; None for an IP address.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = rest[..end].rsplit('@').next()?;
    if authority.starts_with('[') { return None; }
    let host = authority.split(':').next()?.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty() && host.len() <= 253 && host.contains('.') && !host.bytes().all(|b| b.is_ascii_digit() || b == b'.')).then_some(host)
}
// The site of a host (its registrable domain, eTLD+1): the Public Suffix List with its private section, so tenants of shared hosting
// (alice.github.io, bob.github.io) are separate sites. The list is the one already in the pinned engine DLL (raijin_adblock_site, the
// resolver the engine uses for `$third-party`), bound when the engine loads (protection.rs); no request is decided before then, and
// until then every host is its own site. A host that is itself a public suffix is its own site.
pub type SiteFn = unsafe extern "C" fn(*const u8, usize) -> usize;
static SITE_FN: std::sync::OnceLock<SiteFn> = std::sync::OnceLock::new();
pub fn bind_site(f: SiteFn) -> bool { SITE_FN.set(f).is_ok() }
pub fn site(host: &str) -> &str {
    let Some(f) = SITE_FN.get() else { return host };
    host.get(unsafe { f(host.as_ptr(), host.len()) }..).unwrap_or(host)
}
// Tests bind the pinned engine of this checkout (binaries/raijin_adblock.dll), the same bytes a package carries.
#[cfg(test)] pub fn use_test_engine() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let dll = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries").join("raijin_adblock.dll");
        let m = crate::LoadLibraryW(crate::webview::wide(&dll.to_string_lossy()).as_ptr()); assert!(!m.is_null(), "pinned engine {}", dll.display());
        let f = crate::GetProcAddress(m, b"raijin_adblock_site\0".as_ptr()); assert!(!f.is_null(), "the pinned engine has no raijin_adblock_site");
        bind_site(std::mem::transmute::<*mut c_void, SiteFn>(f as *mut c_void));
    });
}
// A request worth a lookup: a subdomain of the page's own site that is not the page's own host.
pub fn candidate(url_host: &str, top_host: &str) -> bool { url_host != top_host && site(url_host) == site(top_host) && url_host.len() > site(url_host).len() }
// The URL with its host replaced (credentials and port dropped; they play no part in matching a filter).
pub fn with_host(url: &str, host: &str) -> Option<String> {
    let scheme_end = url.find("://")? + 3; let rest = &url[scheme_end..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    Some(format!("{}{}{}", &url[..scheme_end], host, &rest[end..]))
}

// The Secure DNS provider the engine was started with (ADR 0097). Set once, before any page loads, like the engine's own setting.
static PROVIDER: std::sync::OnceLock<Option<crate::net::DnsServer>> = std::sync::OnceLock::new();
pub fn use_secure_dns(choice: usize, custom: &str, strict: bool) {
    let (_, template) = crate::secure_dns::config(choice, custom, strict);
    if !template.is_empty() { let _ = PROVIDER.set(crate::net::DnsServer::new(&template)); }
}
// One DNS query (RFC 1035) for the A record of `host`; id 0, as RFC 8484 asks, recursion desired.
fn query_message(host: &str) -> Option<Vec<u8>> {
    if host.len() > 253 { return None; }
    let mut m = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in host.split('.') {
        if label.is_empty() || label.len() > 63 { return None; }
        m.push(label.len() as u8); m.extend_from_slice(label.as_bytes());
    }
    m.extend_from_slice(&[0, 0, 1, 0, 1]);
    Some(m)
}
// A possibly compressed name at `*at`, which is left after it. Pointers and length are bounded.
fn wire_name(m: &[u8], at: &mut usize) -> Option<String> {
    let (mut i, mut jumps, mut name) = (*at, 0, String::new());
    loop {
        let n = *m.get(i)? as usize;
        match n & 0xC0 {
            0xC0 => {
                if jumps == 0 { *at = i + 2; }
                jumps += 1; if jumps > 16 { return None; }
                i = (n & 0x3F) << 8 | *m.get(i + 1)? as usize;
            }
            0 if n == 0 => { if jumps == 0 { *at = i + 1; } return Some(name); }
            0 => {
                if !name.is_empty() { name.push('.'); }
                name.extend(m.get(i + 1..i + 1 + n)?.iter().map(|b| b.to_ascii_lowercase() as char));
                if name.len() > 255 { return None; }
                i += 1 + n;
            }
            _ => return None,
        }
    }
}
// The CNAME chain and lifetime in a response; None for anything but a complete, successful answer.
pub(crate) fn parse_answer(m: &[u8], host: &str) -> Option<(Option<String>, u32)> {
    let u16at = |i: usize| m.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    if m.len() < 12 || m[2] & 0x80 == 0 || m[2] & 0x02 != 0 || m[3] & 0x0F != 0 { return None; }
    let mut at = 12;
    for _ in 0..u16at(4)? { wire_name(m, &mut at)?; at += 4; }
    let mut cnames: HashMap<String, String> = HashMap::new(); let mut life = MAX_LIFE;
    for _ in 0..u16at(6)?.min(64) {
        let owner = wire_name(m, &mut at)?;
        let kind = u16at(at)?;
        let ttl = u32::from_be_bytes(m.get(at + 4..at + 8)?.try_into().ok()?);
        let data = at + 10; let end = data + u16at(at + 8)? as usize;
        if end > m.len() { return None; }
        if kind == 1 || kind == 5 { life = life.min(ttl); }
        if kind == 5 { let mut p = data; cnames.insert(owner, wire_name(m, &mut p)?); }
        at = end;
    }
    Some((follow(host, &cnames), life.max(MIN_LIFE)))
}

// The canonical name of `host` when it differs (following the answer's CNAME chain) and how long the answer holds, or None when the
// lookup failed.
fn resolve(host: &str) -> Option<(Option<String>, u32)> {
    if let Some(provider) = PROVIDER.get() {
        // A provider was chosen: if it cannot answer, the name is not looked up anywhere else.
        return parse_answer(&provider.as_ref()?.query(&query_message(host)?)?, host);
    }
    let name: Vec<u16> = host.encode_utf16().chain(std::iter::once(0)).collect();
    let mut list: *mut DnsRecord = std::ptr::null_mut();
    // type A, standard options: the resolver cache and its own answer, the same query the browser makes next
    let Some((query, free)) = api() else { return None };
    let status = unsafe { query(name.as_ptr(), 1, 0, std::ptr::null_mut(), &mut list, std::ptr::null_mut()) };
    if status != 0 || list.is_null() { return None; }
    let mut cnames: HashMap<String, String> = HashMap::new(); let mut life = MAX_LIFE;
    let mut at = list;
    unsafe {
        while !at.is_null() {
            let r = &*at;
            if r.kind == 1 || r.kind == 5 { life = life.min(r.ttl); }
            if r.kind == 5 && !r.name.is_null() && !r.host.is_null() { cnames.insert(wide_text(r.name), wide_text(r.host)); }
            at = r.next;
        }
        free(list, 1);
    }
    Some((follow(host, &cnames), life.max(MIN_LIFE)))
}
unsafe fn wide_text(p: *const u16) -> String { unsafe { let mut n = 0; while n < 512 && *p.add(n) != 0 { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)).trim_end_matches('.').to_ascii_lowercase() } }
fn follow(host: &str, cnames: &HashMap<String, String>) -> Option<String> {
    let mut current = host.to_string();
    for _ in 0..8 { match cnames.get(&current) { Some(next) if *next != current => current = next.clone(), _ => break } }
    (current != host).then_some(current)
}

// Exact CNAMEs confirmed by Windows DNS on 2026-11-20. Adobe documents the destination as an Analytics tracking service:
// https://experienceleague.adobe.com/en/docs/target/using/integrate/a4t/analytics-tracking-server
// Revalidate these records when revisiting coverage. The active filters decide whether to block the canonical URL.
fn bundled_alias(host: &str) -> Option<&'static str> {
    match host {
        "om.wsj.com" => Some("wsj.com.sc.omtrdc.net"),
        "sstats.adobe.com" => Some("adobe.com.ssl.d1.sc.omtrdc.net"),
        _ => None,
    }
}

// Use a bundled or remembered answer. Start a background lookup for an unknown host when capacity permits.
pub fn lookup(host: &str) -> Option<Cow<'static, str>> {
    if let Some(canonical) = bundled_alias(host) {
        return Some(Cow::Borrowed(canonical));
    }
    let mut s = STATE.lock().ok()?;
    let answer = match s.known.get(host) {
        Some(known) if Instant::now() < known.until => return known.canonical.clone().map(Cow::Owned),
        Some(known) => known.canonical.clone(),
        None => None,
    };
    if !s.pending.contains(host) && s.pending.len() < MAX_PENDING {
        s.pending.insert(host.to_string());
        let name = host.to_string();
        std::thread::spawn(move || {
            let fresh = resolve(&name);
            if let Ok(mut s) = STATE.lock() { s.pending.remove(&name); remember(&mut s, name, fresh); }
        });
    }
    answer.map(Cow::Owned)
}
// A failed lookup keeps the last good answer and is tried again soon.
fn remember(s: &mut State, host: String, fresh: Option<(Option<String>, u32)>) {
    let (canonical, life) = match fresh { Some(answer) => answer, None => (s.known.get(&host).and_then(|k| k.canonical.clone()), MIN_LIFE) };
    if s.known.len() >= MAX_KNOWN && !s.known.contains_key(&host) { s.known.clear(); }
    s.known.insert(host, Known { canonical, until: Instant::now() + Duration::from_secs(life.into()) });
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn an_expired_answer_starts_one_refresh_and_a_current_one_none() {
        let due = |host: &str, until: Instant| { STATE.lock().unwrap().known.insert(host.into(), Known { canonical: None, until }); lookup(host); STATE.lock().unwrap().pending.contains(host) };
        assert!(!due("current.example.invalid", Instant::now() + Duration::from_secs(60)));
        let started = due("expired.example.invalid", Instant::now());
        // The refresh may already have finished: it then replaced the entry with a later expiry.
        assert!(started || STATE.lock().unwrap().known["expired.example.invalid"].until > Instant::now());
    }
    #[test] fn answers_expire_but_a_failed_lookup_keeps_the_last_good_one() {
        let mut s = State::default();
        remember(&mut s, "a.example".into(), Some((Some("tracker.example".into()), 60)));
        remember(&mut s, "a.example".into(), None);
        assert_eq!(s.known["a.example"].canonical.as_deref(), Some("tracker.example"));
        remember(&mut s, "a.example".into(), Some((None, 60)));
        assert_eq!(s.known["a.example"].canonical, None);
        remember(&mut s, "b.example".into(), None);
        assert!(s.known["b.example"].canonical.is_none() && s.known["b.example"].until <= Instant::now() + Duration::from_secs(MIN_LIFE.into()));
    }
    // An expired answer is still given while the host is looked up again (`.invalid` never resolves, so the refresh keeps it).
    #[test] fn an_expired_answer_is_served_while_it_is_refreshed() {
        STATE.lock().unwrap().known.insert("stale.example.invalid".into(), Known { canonical: Some("tracker.example".into()), until: Instant::now() });
        assert_eq!(lookup("stale.example.invalid").as_deref(), Some("tracker.example"));
    }
    #[test] fn hosts_sites_and_candidates() {
        use_test_engine();
        assert_eq!(host_of("https://User:pw@Metrics.Site.com:8443/a?b#c").as_deref(), Some("metrics.site.com"));
        assert_eq!(host_of("http://127.0.0.1:80/"), None); assert_eq!(host_of("https://[::1]/"), None); assert_eq!(host_of("ftp://a.b/"), None);
        assert_eq!(host_of("http://localhost:8080/"), None, "a single-label local host is never compared"); assert_eq!(host_of("https://10.0.0.1/"), None);
        assert_eq!((site("a.b.site.com"), site("site.com"), site("x.shop.co.uk"), site("shop.co.uk")), ("site.com", "site.com", "shop.co.uk", "shop.co.uk"));
        assert!(candidate("metrics.site.com", "www.site.com") && candidate("metrics.site.com", "site.com"));
        assert!(!candidate("www.site.com", "www.site.com") && !candidate("site.com", "www.site.com") && !candidate("cdn.other.com", "www.site.com"));
        assert!(candidate("t.shop.co.uk", "www.shop.co.uk") && !candidate("t.other.co.uk", "www.shop.co.uk"));
        // Shared hosting: another tenant is not a cloaking candidate; the tenant's own subdomain still is.
        assert_eq!((site("bob.github.io"), site("assets.alice.github.io"), site("github.io")), ("bob.github.io", "alice.github.io", "github.io"));
        assert!(!candidate("bob.github.io", "alice.github.io") && !candidate("alice.github.io", "assets.alice.github.io"));
        assert!(candidate("metrics.alice.github.io", "alice.github.io") && candidate("metrics.alice.github.io", "www.alice.github.io"));
        assert!(!candidate("x.blogspot.com", "y.blogspot.com") && candidate("t.y.blogspot.com", "y.blogspot.com"));
        // PSL wildcard and exception (*.ck, !www.ck): b.ck is a suffix, so a.b.ck and c.b.ck are separate sites; www.ck is a site.
        assert!(!candidate("a.b.ck", "c.b.ck") && candidate("x.a.b.ck", "a.b.ck") && candidate("x.www.ck", "www.ck"));
    }
    #[test]
    fn bundled_cnames_are_available_cold_for_exact_hosts() {
        assert!(matches!(lookup("om.wsj.com"), Some(Cow::Borrowed("wsj.com.sc.omtrdc.net"))));
        assert!(matches!(lookup("sstats.adobe.com"), Some(Cow::Borrowed("adobe.com.ssl.d1.sc.omtrdc.net"))));
        for host in ["cdn.wsj.com", "sub.om.wsj.com", "om.wsj.com.example.net", "www.python.org"] {
            assert_eq!(bundled_alias(host), None);
        }
    }

    // metrics.site.com CNAME t.tracker.net (compressed owner and target), then its A record.
    fn answer() -> Vec<u8> {
        let mut m = query_message("metrics.site.com").unwrap(); m[2] = 0x81; m[3] = 0x80; m[7] = 2;
        let target = m.len() + 12; // where the CNAME's data begins
        m.extend([0xC0, 12, 0, 5, 0, 1, 0, 0, 1, 44, 0, 15, 1, b't', 7]); m.extend(b"Tracker"); m.extend([3]); m.extend(b"net"); m.push(0);
        let at = m.len() - 15; assert_eq!(at, target);
        m.extend([0xC0, at as u8, 0, 1, 0, 1, 0, 0, 0, 90, 0, 4, 192, 0, 2, 1]);
        m
    }
    #[test] fn wire_answers_are_read_and_damage_is_refused() {
        let m = answer();
        assert_eq!(parse_answer(&m, "metrics.site.com"), Some((Some("t.tracker.net".into()), 90)));
        for n in 0..m.len() { assert_eq!(parse_answer(&m[..n], "metrics.site.com"), None, "cut at {n}"); }
        for (i, bad) in [(2usize, 0x01u8), (2, 0x83), (3, 0x83)] { let mut x = m.clone(); x[i] = bad; assert_eq!(parse_answer(&x, "metrics.site.com"), None); }
        let mut loops = m.clone(); loops[34] = 0xC0; loops[35] = 34; let _ = parse_answer(&loops, "metrics.site.com"); // a pointer to itself ends
        // Deterministic mutation: no input may panic or hang.
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..200_000 {
            let mut x = m.clone();
            for _ in 0..1 + seed % 4 { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; let i = (seed >> 8) as usize % x.len(); x[i] = seed as u8; }
            let _ = parse_answer(&x, "metrics.site.com");
        }
        assert!(query_message("a..b").is_none() && query_message(&"a".repeat(64)).is_none());
    }
    // Opt-in (network): each built-in provider answers over HTTPS. RAIJIN_CNAME_HOST names a host known to be a CNAME.
    #[test] #[ignore] fn providers_resolve_a_real_cname() {
        let host = std::env::var("RAIJIN_CNAME_HOST").unwrap();
        for (name, _, template) in crate::secure_dns::CHOICES.iter().filter(|c| !c.2.is_empty()) {
            let started = Instant::now(); let server = crate::net::DnsServer::new(template).unwrap();
            let first = server.query(&query_message(&host).unwrap()).and_then(|m| parse_answer(&m, &host));
            let cold = started.elapsed(); let started = Instant::now();
            let again = server.query(&query_message(&host).unwrap()).and_then(|m| parse_answer(&m, &host));
            eprintln!("{name}: {first:?} first {cold:?}, reused {:?}", started.elapsed());
            assert!(first.is_some() && again.is_some(), "{name}");
        }
    }
    #[test] fn urls_get_the_canonical_host() {
        assert_eq!(with_host("https://metrics.site.com:8443/px.gif?a=1#x", "collect.tracker.net").as_deref(), Some("https://collect.tracker.net/px.gif?a=1#x"));
        assert_eq!(with_host("http://u@a.b/?q", "c.d").as_deref(), Some("http://c.d/?q"));
    }
    #[test] fn the_chain_is_followed_to_its_end() {
        let m: HashMap<String, String> = [("a.site.com", "b.cdn.net"), ("b.cdn.net", "c.tracker.net")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(follow("a.site.com", &m).as_deref(), Some("c.tracker.net")); assert_eq!(follow("x.site.com", &m), None);
        let looped: HashMap<String, String> = [("a.x", "b.x"), ("b.x", "a.x")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert!(follow("a.x", &looped).is_some_and(|c| c == "a.x" || c == "b.x") || follow("a.x", &looped).is_none(), "a loop ends");
    }
    // Opt-in cost check (cargo test --release -- --ignored site_cost --nocapture): the previous label-counting site() against the
    // engine's Public Suffix List resolver, per call, on representative request hosts.
    #[test] #[ignore] fn site_cost() {
        fn label_site(host: &str) -> &str {
            const SECOND_LEVEL: [&str; 12] = ["co", "com", "org", "net", "gov", "edu", "ac", "or", "ne", "go", "gob", "nom"];
            let labels: Vec<&str> = host.split('.').collect(); let n = labels.len();
            let keep = if n >= 3 && labels[n - 1].len() == 2 && SECOND_LEVEL.contains(&labels[n - 2]) { 3 } else { 2 }.min(n);
            let skip: usize = labels[..n - keep].iter().map(|l| l.len() + 1).sum(); &host[skip..]
        }
        use_test_engine();
        let hosts = ["www.google.com", "pagead2.googlesyndication.com", "static.xx.fbcdn.net", "i.ytimg.com", "cdn.jsdelivr.net", "assets.alice.github.io", "img.shop.co.uk",
            "a.b.c.d.example.com", "metrics.news.bbc.co.uk", "edge.api.cloudfront.net", "s3.us-east-1.amazonaws.com", "x.y.blogspot.com"];
        let n = 200_000;
        for (name, f) in [("label-counting (before)", label_site as fn(&str) -> &str), ("PSL via engine (after)", site as fn(&str) -> &str)] {
            let mut keep = 0usize; let t = std::time::Instant::now();
            for _ in 0..n { for h in hosts { keep += std::hint::black_box(f(std::hint::black_box(h))).len(); } }
            let ns = t.elapsed().as_nanos() as f64 / (n * hosts.len()) as f64; eprintln!("{name}: {ns:.1} ns/call ({keep})");
        }
    }
    // Opt-in (network): the system resolver answers for a name known to be a CNAME.
    #[test] #[ignore] fn resolves_a_real_cname() { let c = resolve(&std::env::var("RAIJIN_CNAME_HOST").unwrap()); eprintln!("CNAME {c:?}"); }
}
