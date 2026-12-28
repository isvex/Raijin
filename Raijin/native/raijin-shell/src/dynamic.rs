// Per-site dynamic filtering (the uBlock Origin "matrix", which uBOL does not have): rules of the form `site  destination  type  block|allow` decided for each request before the
// static filters. The Shield panel writes the common ones (block third-party scripts / frames on this site); the blocked-requests page writes per-host ones.
//  * site: a host (matches it and its subdomains) or `*`. destination: a host (same) or `*`. type: `*`, `3p` (any third-party request), `3p-script`, `3p-frame`, or a request type
//    (script, subdocument, image, stylesheet, font, media, xmlhttprequest, websocket, ping, other).
//  * The most specific matching rule wins (site, then destination, then type); on a tie a block wins. `allow` exempts the request from the static filters on that site, `block` blocks it.
//  * Third-party means the request's site (cname::site: the Public Suffix List registrable domain, private suffixes included) differs from the page's. With no rules the decision costs one atomic-free length check.
//  * Rules live in `NativeFilters/dynamic-rules.txt` of the profile (at most 1,024). A private window uses them but never writes the file.
use std::sync::Mutex;

#[derive(Clone, PartialEq, Debug)] pub struct Rule { pub site: String, pub dest: String, pub kind: String, pub block: bool }
static RULES: Mutex<Vec<Rule>> = Mutex::new(Vec::new());
pub const MAX_RULES: usize = 1024;
const KINDS: [&str; 16] = ["*", "noscript", "3p", "3p-script", "3p-frame", "script", "subdocument", "image", "stylesheet", "font", "media", "xmlhttprequest", "websocket", "ping", "other", "document"];

fn valid_name(s: &str) -> bool { s == "*" || (!s.is_empty() && s.len() <= 253 && s.contains('.') && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-') && !s.starts_with('.') && !s.ends_with('.')) }
pub fn valid(r: &Rule) -> bool { valid_name(&r.site) && valid_name(&r.dest) && KINDS.contains(&r.kind.as_str()) && !(r.site == "*" && r.dest == "*" && r.kind == "*") }
fn covers(rule_host: &str, host: &str) -> Option<u8> { if rule_host == "*" { Some(0) } else if host == rule_host { Some(2) } else if host.len() > rule_host.len() && host.ends_with(rule_host) && host.as_bytes()[host.len() - rule_host.len() - 1] == b'.' { Some(1) } else { None } }
// Some(type score) when the rule's type applies to this request.
fn type_score(kind: &str, request_type: &str, third_party: bool) -> Option<u8> {
    match kind {
        "*" => Some(0),
        "noscript" => None, // a site switch, applied to the site's documents by csp.rs, never to a request
        "3p" => third_party.then_some(0),
        "3p-script" => (third_party && request_type == "script").then_some(1),
        "3p-frame" => (third_party && request_type == "subdocument").then_some(1),
        k => (k == request_type).then_some(2),
    }
}
// The decision for one request: Some(true) block, Some(false) allow, None no rule applies.
pub fn decide(top_host: &str, url_host: &str, request_type: &str) -> Option<bool> {
    let rules = RULES.lock().ok()?;
    if rules.is_empty() { return None; }
    let third_party = crate::cname::site(url_host) != crate::cname::site(top_host);
    let mut best: Option<((u8, u8, u8), bool)> = None;
    for r in rules.iter() {
        let (Some(s), Some(d), Some(t)) = (covers(&r.site, top_host), covers(&r.dest, url_host), type_score(&r.kind, request_type, third_party)) else { continue };
        let score = (s, d, t);
        if best.is_none_or(|(b, was_block)| score > b || (score == b && r.block && !was_block)) { best = Some((score, r.block)); }
    }
    best.map(|(_, block)| block)
}
// The sites whose documents get `script-src 'none'` (the per-site "disable JavaScript" switch), and whether one covers a host.
pub fn noscript_hosts() -> Vec<String> { RULES.lock().map_or_else(|_| Vec::new(), |r| r.iter().filter(|x| x.kind == "noscript" && x.block && x.dest == "*" && x.site != "*").map(|x| x.site.clone()).collect()) }
pub fn noscript_for(host: &str) -> bool { RULES.lock().is_ok_and(|r| r.iter().any(|x| x.kind == "noscript" && x.block && x.dest == "*" && x.site != "*" && covers(&x.site, host).is_some())) }
pub fn any() -> bool { RULES.lock().map_or(false, |r| !r.is_empty()) }
pub fn rules() -> Vec<Rule> { RULES.lock().map_or_else(|_| Vec::new(), |r| r.clone()) }
// Adds a rule (replacing one with the same site, destination and type); false when invalid or the set is full.
pub fn add(rule: Rule) -> bool {
    if !valid(&rule) { return false; }
    let Ok(mut rules) = RULES.lock() else { return false };
    rules.retain(|r| !(r.site == rule.site && r.dest == rule.dest && r.kind == rule.kind));
    if rules.len() >= MAX_RULES { return false; }
    rules.push(rule); true
}
#[cfg(test)] pub fn remove(site: &str, dest: &str, kind: &str) -> bool { RULES.lock().is_ok_and(|mut r| { let n = r.len(); r.retain(|x| !(x.site == site && x.dest == dest && x.kind == kind)); r.len() != n }) }
// The on/off state of a site switch (`3p-script`, `3p-frame`).
#[cfg(test)] pub fn site_switch(site: &str, kind: &str) -> bool { RULES.lock().is_ok_and(|r| r.iter().any(|x| x.site == site && x.dest == "*" && x.kind == kind && x.block)) }
#[cfg(test)] pub fn set_site_switch(site: &str, kind: &str, on: bool) -> bool { if on { add(Rule { site: site.into(), dest: "*".into(), kind: kind.into(), block: true }) } else { remove(site, "*", kind); true } }

pub fn to_text(rules: &[Rule]) -> String {
    let mut out = String::from("raijin-dynamic-rules 1\n");
    for r in rules { out.push_str(&format!("{}\t{}\t{}\t{}\n", r.site, r.dest, r.kind, if r.block { "block" } else { "allow" })); }
    out
}
pub fn parse(text: &str) -> Vec<Rule> {
    let mut lines = text.lines();
    if lines.next() != Some("raijin-dynamic-rules 1") { return Vec::new(); }
    let mut out: Vec<Rule> = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 4 || !matches!(f[3], "block" | "allow") { continue; }
        let r = Rule { site: f[0].into(), dest: f[1].into(), kind: f[2].into(), block: f[3] == "block" };
        if valid(&r) && !out.iter().any(|x| x.site == r.site && x.dest == r.dest && x.kind == r.kind) { out.push(r); }
        if out.len() >= MAX_RULES { break; }
    }
    out
}
fn path(data: &std::path::Path) -> std::path::PathBuf { data.join("NativeFilters").join("dynamic-rules.txt") }
pub fn load(data: &std::path::Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let mut run = false; ONCE.call_once(|| run = true); if !run { return; }
    if let (Ok(text), Ok(mut rules)) = (std::fs::read_to_string(path(data)), RULES.lock()) { if text.len() <= 1 << 20 { *rules = parse(&text); } }
}
// Saves a rule just added (atomic replace). Every window is its own process with its own copy of the set, so the file on disk is read
// again under a lock first: writing only this window's copy dropped the rules another window had saved. Not called for a private window.
pub fn remember(data: &std::path::Path, rule: &Rule) -> bool {
    let p = path(data); let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
    if let Some(dir) = p.parent() { let _ = std::fs::create_dir_all(dir); }
    let Ok(_lock) = crate::preferences::Lock::open(&p.with_extension("lock")) else { return false };
    if let (Ok(text), Ok(mut rules)) = (std::fs::read_to_string(&p), RULES.lock()) { if text.len() <= 1 << 20 { *rules = parse(&text); } }
    add(rule.clone()) && std::fs::write(&tmp, to_text(&rules())).is_ok() && std::fs::rename(&tmp, &p).is_ok()
}
#[cfg(test)] pub fn clear_for_tests() { if let Ok(mut r) = RULES.lock() { r.clear(); } }

#[cfg(test)] mod tests {
    use super::*;
    static GUARD: Mutex<()> = Mutex::new(());
    fn r(site: &str, dest: &str, kind: &str, block: bool) -> Rule { Rule { site: site.into(), dest: dest.into(), kind: kind.into(), block } }
    #[test] fn the_most_specific_rule_wins_and_a_block_wins_a_tie() {
        let _g = GUARD.lock().unwrap_or_else(|e| e.into_inner()); clear_for_tests(); crate::cname::use_test_engine();
        assert_eq!(decide("www.site.com", "cdn.other.net", "script"), None);
        assert!(add(r("site.com", "*", "3p-script", true)));
        assert_eq!(decide("www.site.com", "cdn.other.net", "script"), Some(true), "a subdomain of the site");
        assert_eq!(decide("www.site.com", "cdn.site.com", "script"), None, "first party is not third party");
        assert_eq!(decide("www.site.com", "cdn.other.net", "image"), None);
        assert_eq!(decide("www.elsewhere.com", "cdn.other.net", "script"), None);
        assert!(add(r("site.com", "cdn.other.net", "*", false)));
        assert_eq!(decide("www.site.com", "x.cdn.other.net", "script"), Some(false), "a destination rule is more specific than the type switch");
        assert!(add(r("site.com", "cdn.other.net", "script", true)));
        assert_eq!(decide("www.site.com", "cdn.other.net", "script"), Some(true), "an exact type is more specific still");
        assert!(add(r("*", "*", "3p", true)) && add(r("site.com", "*", "3p", false)));
        assert_eq!(decide("www.site.com", "t.tracker.io", "image"), Some(false), "the site-specific rule beats the global one");
        assert_eq!(decide("www.news.com", "t.tracker.io", "image"), Some(true));
        assert!(set_site_switch("a.com", "3p-frame", true) && site_switch("a.com", "3p-frame") && set_site_switch("a.com", "3p-frame", false) && !site_switch("a.com", "3p-frame"));
        clear_for_tests();
    }
    // Shared hosting (PSL private suffixes): tenants of github.io are separate sites; one tenant's subdomains are one site.
    #[test] fn block_third_party_scripts_separates_shared_hosting_tenants() {
        let _g = GUARD.lock().unwrap_or_else(|e| e.into_inner()); clear_for_tests(); crate::cname::use_test_engine();
        assert!(set_site_switch("alice.github.io", "3p-script", true));
        assert_eq!(decide("alice.github.io", "bob.github.io", "script"), Some(true), "another tenant is third party");
        assert_eq!(decide("alice.github.io", "assets.alice.github.io", "script"), None, "the tenant's own subdomain is first party");
        assert_eq!(decide("www.alice.github.io", "alice.github.io", "script"), None);
        assert_eq!(decide("alice.github.io", "cdn.other.net", "script"), Some(true));
        assert!(set_site_switch("shop.co.uk", "3p-script", true));
        assert_eq!(decide("www.shop.co.uk", "img.shop.co.uk", "script"), None); assert_eq!(decide("www.shop.co.uk", "x.other.co.uk", "script"), Some(true));
        clear_for_tests();
        assert_eq!(decide("alice.github.io", "bob.github.io", "script"), None, "no rules: nothing decided");
    }
    #[test] fn saving_a_rule_keeps_the_rules_another_window_saved() {
        let _g = GUARD.lock().unwrap_or_else(|e| e.into_inner()); clear_for_tests();
        let dir = std::env::temp_dir().join(format!("raijin-dynamic-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("NativeFilters")).unwrap();
        std::fs::write(path(&dir), to_text(&[r("other.com", "*", "3p", true)])).unwrap(); // another window's save
        let mine = r("mine.com", "*", "3p", true); assert!(add(mine.clone()) && remember(&dir, &mine));
        assert_eq!(parse(&std::fs::read_to_string(path(&dir)).unwrap()), [r("other.com", "*", "3p", true), mine]);
        clear_for_tests(); let _ = std::fs::remove_dir_all(dir);
    }
    #[test] fn invalid_rules_are_refused_and_the_file_round_trips() {
        let _g = GUARD.lock().unwrap_or_else(|e| e.into_inner()); clear_for_tests();
        for bad in [r("", "*", "3p", true), r("site", "*", "3p", true), r("a.com", "B.com", "3p", true), r("a.com", "*", "weird", true), r("*", "*", "*", true), r("a.com", "b c.com", "*", true)] { assert!(!add(bad.clone()), "{bad:?}"); }
        assert!(add(r("a.com", "b.net", "image", true)) && add(r("*", "c.org", "3p", false)));
        let text = to_text(&rules()); assert_eq!(parse(&text), rules());
        assert!(parse("garbage\na.com\tb.net\timage\tblock\n").is_empty() && parse("raijin-dynamic-rules 1\na.com\tb.net\timage\tmaybe\nbad\tline\n").is_empty());
        clear_for_tests();
    }
}
