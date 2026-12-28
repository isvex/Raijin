// WebSocket blocking (ADR 0083). WebView2's request filter never sees ws:/wss: (WEBSOCKET-COVERAGE-0.9.6.2), so normal windows
// register one hidden, script-free extension whose only content is a static declarativeNetRequest ruleset: block rules limited
// to the websocket resource type, generated from the active filter lists' `||host^` rules, and allow rules for list exceptions
// and for sites paused in any open window. Chromium applies it before the handshake (page, frames and workers). Measured cost
// (WEBSOCKET-DNR-PROTOTYPE-2026-11-27): ~10-15 ms per page load, no CPU/memory change; a header-modifying rule (Sec-GPC) would
// cost 100+ ms per page, so there is none. Private windows cannot run extensions in WebView2 and stay without it.
use crate::{app, call, handler, webview::{self, wide, Event, Obj}};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

pub const NAME: &str = "Raijin WebSocket Shield";
pub const TIMER: usize = 0x5753; // A first ruleset is still being written: look again shortly instead of waiting for the 10 s sweep
static mut WAITS: u32 = 0;
// Registering the first shield of a profile makes the engine rebuild its network path, and a navigation or frame that starts at that
// moment is dropped without an error (ADR 0102; replacing an existing shield drops nothing). So the first registration waits for pages that are loading (at most LOADING_WAITS checks of 500 ms), and an address
// opened while it runs is held (main.rs navigate) until it is done. HOLD_TIMER ends the hold, also if the engine never answers.
pub const HOLD_TIMER: usize = 0x5754;
const LOADING_WAITS: u32 = 20;
const HOLD_LIMIT_MS: u32 = 2000;
const SETTLE_MS: u32 = 100;
static mut LOADING_WAITED: u32 = 0;
static mut HOLDING: bool = false;
pub fn holding() -> bool { unsafe { HOLDING } }
// Page loads the engine aborted during the hold: (tab, navigation, address). Each is started again once when the hold ends.
static mut DROPPED: Vec<(u64, u64, String)> = Vec::new();
pub fn dropped(tab: u64, navigation: u64, url: String) { unsafe { (*(&raw mut DROPPED)).push((tab, navigation, url)); } }
unsafe fn settle() { unsafe { if HOLDING { crate::SetTimer(app().main, HOLD_TIMER, SETTLE_MS, null_mut()); } } }
pub unsafe fn release_held() {
    unsafe {
        HOLDING = false;
        let ids: Vec<u64> = app().tabs.iter().filter(|t| t.started && t.navigation_ready && !t.core.is_null() && t.pending.is_some()).map(|t| t.id).collect();
        let dropped = std::mem::take(&mut *(&raw mut DROPPED));
        for (id, navigation, url) in dropped {
            let Some(i) = crate::tab_index(id) else { continue }; let t = &app().tabs[i];
            if t.pending.is_some() || t.loading || t.navigation != navigation || t.core.is_null() { continue; } // The person has gone elsewhere
            crate::security_check("dropped-load-restarted", true);
            // From the page the link was on, so the site sees the same referrer; a tab without a page yet opens the address itself.
            if t.document == 0 { crate::navigate(i, &url); }
            else { call!(t.core, 29, fn(*const u16, Obj), wide(&format!("location.href={}", crate::json::quote(&url))).as_ptr(), null_mut()); }
        }
        for id in ids { if let Some(i) = crate::tab_index(id) && let Some(url) = app().tabs[i].pending.take() { crate::navigate(i, &url); } }
    }
}
const MANIFEST: &str = r#"{"manifest_version":3,"name":"Raijin WebSocket Shield","version":"1.0.0","description":"Raijin's built-in WebSocket blocking: declarative rules only, no scripts.","permissions":["declarativeNetRequest"],"declarative_net_request":{"rule_resources":[{"id":"lists","enabled":true,"path":"lists.json"},{"id":"paused","enabled":true,"path":"paused.json"}]}}"#;

// Chromium refuses a whole ruleset over one malformed domain, so only plain lower-case host names are taken.
fn valid_host(h: &str) -> bool {
    !h.is_empty() && h.len() <= 253 && h.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}
// `||host^` with no options, `$third-party`/`$3p`, `$websocket`, `$all` (the malware list) and plain `$domain=` lists. Anything narrower stays with the
// network engine only, so nothing here blocks more than the lists already block over HTTP.
#[derive(Debug, PartialEq, Default)]
struct HostRule<'a> { allow: bool, host: &'a str, third: bool, include: Vec<&'a str>, exclude: Vec<&'a str> }
fn host_rule(line: &str) -> Option<HostRule<'_>> {
    let (allow, rest) = match line.strip_prefix("@@") { Some(r) => (true, r), None => (false, line) };
    let rest = rest.strip_prefix("||")?;
    let (pattern, options) = rest.split_once('$').unwrap_or((rest, ""));
    let host = pattern.strip_suffix('^').unwrap_or(pattern);
    if !valid_host(host) { return None; }
    let mut r = HostRule { allow, host, ..Default::default() };
    for o in options.split(',').filter(|o| !o.is_empty()) {
        if let Some(list) = o.strip_prefix("domain=") {
            for d in list.split('|') { match d.strip_prefix('~') { Some(x) if valid_host(x) => r.exclude.push(x), None if valid_host(d) => r.include.push(d), _ => return None } }
            continue;
        }
        match o { "websocket" | "all" => {}, "third-party" | "3p" if !allow => r.third = true, _ => return None }
    }
    Some(r)
}
fn domains<S: AsRef<str>>(list: impl IntoIterator<Item = S>) -> String { list.into_iter().map(|d| format!("\"{}\"", d.as_ref())).collect::<Vec<_>>().join(",") }
pub fn lists_json(text: &str) -> String {
    use std::collections::BTreeSet;
    let (mut all, mut third, mut allow) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut scoped = Vec::new(); // `$domain=` rules: one DNR rule each (a few hundred in the public lists)
    // `$badfilter` switches another rule off (the network engine honours it, so this ruleset must too).
    let cancelled: std::collections::HashSet<String> = text.lines().filter_map(|l| {
        let (pattern, options) = l.trim().split_once('$')?;
        let rest: Vec<&str> = options.split(',').filter(|o| *o != "badfilter").collect();
        (rest.len() != options.split(',').count()).then(|| if rest.is_empty() { pattern.to_string() } else { format!("{pattern}${}", rest.join(",")) })
    }).collect();
    for line in text.lines().map(str::trim).filter(|l| !cancelled.contains(*l)) {
        let Some(r) = host_rule(line) else { continue };
        if !r.include.is_empty() || !r.exclude.is_empty() { if scoped.len() < 5000 { scoped.push(r); } continue; }
        if r.allow { allow.insert(r.host); } else if r.third { third.insert(r.host); } else { all.insert(r.host); }
    }
    let third: BTreeSet<&str> = third.difference(&all).copied().collect();
    let mut rules = Vec::new();
    if !all.is_empty() { rules.push(format!(r#"{{"id":1,"priority":1,"action":{{"type":"block"}},"condition":{{"requestDomains":[{}],"resourceTypes":["websocket"]}}}}"#, domains(&all))); }
    if !third.is_empty() { rules.push(format!(r#"{{"id":2,"priority":1,"action":{{"type":"block"}},"condition":{{"requestDomains":[{}],"domainType":"thirdParty","resourceTypes":["websocket"]}}}}"#, domains(&third))); }
    if !allow.is_empty() { rules.push(format!(r#"{{"id":3,"priority":2,"action":{{"type":"allow"}},"condition":{{"requestDomains":[{}],"resourceTypes":["websocket"]}}}}"#, domains(&allow))); }
    for (i, r) in scoped.iter().enumerate() {
        let mut c = format!(r#""requestDomains":["{}"]"#, r.host);
        if !r.include.is_empty() { c += &format!(r#","initiatorDomains":[{}]"#, domains(&r.include)); }
        if !r.exclude.is_empty() { c += &format!(r#","excludedInitiatorDomains":[{}]"#, domains(&r.exclude)); }
        if r.third { c += r#","domainType":"thirdParty""#; }
        rules.push(format!(r#"{{"id":{},"priority":{},"action":{{"type":"{}"}},"condition":{{{c},"resourceTypes":["websocket"]}}}}"#, 10 + i, if r.allow { 2 } else { 1 }, if r.allow { "allow" } else { "block" }));
    }
    format!("[{}]", rules.join(","))
}
const ALLOW_ALL: &str = r#"[{"id":1,"priority":2,"action":{"type":"allow"},"condition":{"resourceTypes":["websocket"]}}]"#;
pub fn paused_json(hosts: &[String]) -> String {
    let set: std::collections::BTreeSet<&str> = hosts.iter().map(String::as_str).filter(|h| valid_host(h)).collect();
    if set.is_empty() { return "[]".into(); }
    format!(r#"[{{"id":1,"priority":2,"action":{{"type":"allow"}},"condition":{{"initiatorDomains":[{}],"resourceTypes":["websocket"]}}}}]"#, domains(&set))
}

fn root(data: &Path) -> PathBuf { data.join("WebSocketShield") }
// Engine loader thread (normal windows only): the lists ruleset for these exact rules, written once per rules change (keyed by
// the rules' SHA-256 and the version of the conversion below), so a normal start only checks that the file exists.
const FORMAT: &str = "3"; // Raise when lists_json changes, or an installed copy keeps the ruleset the old code wrote.
pub fn prepare(data: &Path, rules: &[u8], rules_hash: &str) -> Option<String> {
    if rules_hash.len() < 16 || !rules_hash.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let key = crate::protection::sha256_hex(format!("{FORMAT}:{}", rules_hash.to_ascii_lowercase()).as_bytes())[..16].to_ascii_lowercase();
    let file = root(data).join(format!("lists-{key}.json"));
    if !file.is_file() {
        let text = String::from_utf8_lossy(rules).into_owned(); let (dir, target) = (root(data), file.clone());
        std::thread::spawn(move || { // Off the startup path: the first tab never waits for this.
            let json = lists_json(&text); let _ = std::fs::create_dir_all(&dir);
            let temp = dir.join(format!(".lists-{}.tmp", std::process::id()));
            if std::fs::write(&temp, json).is_ok() && std::fs::rename(&temp, &target).is_err() { let _ = std::fs::remove_file(&temp); }
        });
    }
    Some(key)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn GetExitCodeProcess(h: *mut std::ffi::c_void, code: *mut u32) -> i32;
    fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
}
fn alive(pid: u32) -> bool {
    unsafe { let h = OpenProcess(0x1000, 0, pid); if h.is_null() { return false; } let mut code = 0u32; let ok = GetExitCodeProcess(h, &mut code) != 0 && code == 259; CloseHandle(h); ok }
}
fn host_of(origin: &str) -> Option<String> {
    let rest = origin.split_once("://")?.1; let host = rest.rsplit_once(':').map_or(rest, |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { rest });
    Some(host.to_ascii_lowercase()).filter(|h| valid_host(h))
}
// Sites paused in any open normal window (each window writes its own list; lists of closed windows are ignored and removed).
fn paused_union(data: &Path) -> Vec<String> {
    let dir = root(data).join("paused"); let mut out = Vec::new();
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten().take(64) {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_suffix(".txt").and_then(|p| p.parse::<u32>().ok()) else { continue };
        if pid != std::process::id() && !alive(pid) { let _ = std::fs::remove_file(e.path()); continue; }
        if let Ok(t) = std::fs::read_to_string(e.path()) { out.extend(t.lines().take(64).filter(|h| valid_host(h)).map(str::to_string)); }
    }
    out.sort(); out.dedup(); out
}

#[derive(Clone, Copy, PartialEq)] enum Phase { Idle, Check, Add, Cleanup }
static mut PHASE: Phase = Phase::Idle;
static mut CURRENT: Option<String> = None; // token whose extension is active
static mut WANT: String = String::new();
static mut FAILED: Option<String> = None; // a refused token is not retried until the rules or paused sites change
fn marker(data: &Path) -> PathBuf { root(data).join("active.txt") }

fn desired() -> Option<(String, PathBuf)> {
    let a = app(); if a.preferences.private { return None; }
    let key = a.engine.as_ref()?.ws_key.clone()?;
    let lists = root(&a.data).join(format!("lists-{key}.json")); if !lists.is_file() { return None; }
    let paused = paused_union(&a.data); let off = if a.settings.value.adblock { "" } else { "\noff" }; // Raijin Bolt off: one allow-everything rule
    let token = format!("{key}-{}", &crate::protection::sha256_hex(format!("{}{off}", paused.join("\n")).as_bytes())[..8].to_ascii_lowercase());
    Some((token, lists))
}
// Every sweep (10 s), after the rules change and after a pause toggle: cheap when nothing changed.
pub unsafe fn sync() {
    unsafe {
        if *(&raw const PHASE) != Phase::Idle { return; }
        let Some((token, _)) = desired() else {
            let a = app();
            let pending = !a.preferences.private && a.engine.as_ref().and_then(|e| e.ws_key.as_ref()).is_some_and(|k| !root(&a.data).join(format!("lists-{k}.json")).is_file());
            if pending && WAITS < 40 { WAITS += 1; crate::SetTimer(a.main, TIMER, 500, null_mut()); }
            return;
        };
        WAITS = 0;
        if (*(&raw const CURRENT)).as_deref() == Some(token.as_str()) || (*(&raw const FAILED)).as_deref() == Some(token.as_str()) { return; }
        let Some(p) = crate::extensions::profile7() else { return };
        *(&raw mut WANT) = token; PHASE = Phase::Check;
        let h = handler(Event::WsShieldList, 0); let hr = call!(p, 23, fn(*mut webview::Handler), h); webview::release(h as Obj); webview::release(p);
        if hr < 0 { PHASE = Phase::Idle; }
    }
}
fn shields(list: Obj) -> Vec<(String, Obj)> {
    let mut out = Vec::new(); let mut n = 0u32;
    unsafe {
        call!(list, 3, fn(*mut u32), &mut n);
        for i in 0..n.min(500) {
            let mut e: Obj = null_mut(); if call!(list, 4, fn(u32, *mut Obj), i, &mut e) < 0 || e.is_null() { continue; }
            let (mut id, mut name): (*mut u16, *mut u16) = (null_mut(), null_mut());
            call!(e, 3, fn(*mut *mut u16), &mut id); call!(e, 4, fn(*mut *mut u16), &mut name);
            if webview::take_string(name) == NAME { out.push((webview::take_string(id), e)); } else { webview::take_string(id); webview::release(e); }
        }
    }
    out
}
fn remove_all(found: Vec<(String, Obj)>, keep: &str) {
    for (id, e) in found { unsafe { if id != keep { let h = handler(Event::WsShieldRemoved, 0); call!(e, 5, fn(*mut webview::Handler), h); webview::release(h as Obj); } webview::release(e); } }
}
pub unsafe fn listed(hr: i32, list: Obj) {
    unsafe {
        let a = app(); let phase = *(&raw const PHASE); let want = (*(&raw const WANT)).clone();
        if hr < 0 || list.is_null() { PHASE = Phase::Idle; return; }
        let found = shields(list);
        let (mark_token, mark_id) = std::fs::read_to_string(marker(&a.data)).ok().and_then(|t| t.split_once('\n').map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))).unwrap_or_default();
        if phase == Phase::Cleanup || (phase == Phase::Check && mark_token == want && found.iter().any(|(id, _)| *id == mark_id)) {
            remove_all(found, &mark_id); *(&raw mut CURRENT) = Some(want.clone()); PHASE = Phase::Idle;
            // Folders of earlier tokens are no longer used by any window that finished switching.
            // Earlier rulesets are removed once an hour old, so another window that is still switching can finish with its copy.
            for e in std::fs::read_dir(root(&a.data)).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                let stale = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 3600);
                let current = n == format!("shield-{want}") || n.strip_prefix("lists-").and_then(|k| k.strip_suffix(".json")).is_some_and(|k| want.starts_with(k));
                if stale && !current && (n.starts_with("shield-") || n.starts_with("lists-")) { let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) }; }
            }
            crate::security_check("websocket-shield", true); return;
        }
        let first = found.is_empty();
        for (_, e) in found { webview::release(e); } // Older copies stay active until the new one is registered (Cleanup removes them).
        let Some((token, lists)) = desired().filter(|(t, _)| *t == want) else { PHASE = Phase::Idle; return };
        if first && LOADING_WAITED < LOADING_WAITS && a.tabs.iter().any(|t| t.loading && !t.core.is_null()) {
            LOADING_WAITED += 1; PHASE = Phase::Idle; crate::SetTimer(a.main, TIMER, 500, null_mut()); return;
        }
        LOADING_WAITED = 0;
        let folder = root(&a.data).join(format!("shield-{token}"));
        let built = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(&folder)?; std::fs::write(folder.join("manifest.json"), MANIFEST)?; std::fs::copy(&lists, folder.join("lists.json"))?;
            std::fs::write(folder.join("paused.json"), if a.settings.value.adblock { paused_json(&paused_union(&a.data)) } else { ALLOW_ALL.to_string() })
        })();
        if built.is_err() { PHASE = Phase::Idle; return; } // Retried at the next sweep
        let Some(p) = crate::extensions::profile7() else { PHASE = Phase::Idle; return };
        PHASE = Phase::Add;
        if first { HOLDING = true; crate::SetTimer(a.main, HOLD_TIMER, HOLD_LIMIT_MS, null_mut()); }
        let h = handler(Event::WsShieldAdded, 0); let hr = call!(p, 22, fn(*const u16, *mut webview::Handler), wide(&folder.to_string_lossy()).as_ptr(), h);
        webview::release(h as Obj); webview::release(p);
        if hr < 0 { PHASE = Phase::Idle; *(&raw mut FAILED) = Some(want); crate::security_check("websocket-shield", false); settle(); }
    }
}
pub unsafe fn added(hr: i32, ext: Obj) {
    unsafe {
        settle();
        let a = app(); let want = (*(&raw const WANT)).clone();
        if hr < 0 || ext.is_null() { PHASE = Phase::Idle; *(&raw mut FAILED) = Some(want); crate::security_check("websocket-shield", false); return; }
        let mut id: *mut u16 = null_mut(); call!(ext, 3, fn(*mut *mut u16), &mut id); let id = webview::take_string(id);
        let _ = std::fs::write(marker(&a.data), format!("{want}\n{id}\n"));
        let Some(p) = crate::extensions::profile7() else { PHASE = Phase::Idle; *(&raw mut CURRENT) = Some(want); return };
        PHASE = Phase::Cleanup;
        let h = handler(Event::WsShieldList, 0); let hr = call!(p, 23, fn(*mut webview::Handler), h); webview::release(h as Obj); webview::release(p);
        if hr < 0 { PHASE = Phase::Idle; *(&raw mut CURRENT) = Some(want); }
    }
}
// This window's paused sites changed (toggle_pause): publish them for every window's ruleset, then apply.
pub unsafe fn paused_changed() {
    unsafe {
        let a = app(); if a.preferences.private { return; }
        let dir = root(&a.data).join("paused"); let file = dir.join(format!("{}.txt", std::process::id()));
        let hosts: Vec<String> = a.paused.iter().filter_map(|o| host_of(o)).collect();
        if hosts.is_empty() { let _ = std::fs::remove_file(&file); } else { let _ = std::fs::create_dir_all(&dir); let _ = std::fs::write(&file, hosts.join("\n")); }
        *(&raw mut FAILED) = None; sync();
    }
}
// Raijin Bolt switched (here or in another window): rebuild the shared ruleset for the new state.
pub unsafe fn changed() { unsafe { *(&raw mut FAILED) = None; sync(); } }
pub fn exit() { let a = app(); if !a.preferences.private { let _ = std::fs::remove_file(root(&a.data).join("paused").join(format!("{}.txt", std::process::id()))); } }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn only_plain_host_rules_become_websocket_rules() {
        let h = |l| host_rule(l).map(|r| (r.allow, r.host, r.third, r.include, r.exclude));
        assert_eq!(h("||ads.example.com^"), Some((false, "ads.example.com", false, vec![], vec![])));
        assert_eq!(h("||t.example.com^$third-party"), Some((false, "t.example.com", true, vec![], vec![])));
        assert_eq!(h("||ws.example.com^$websocket"), Some((false, "ws.example.com", false, vec![], vec![])));
        assert_eq!(h("||bad.example.com^$all"), Some((false, "bad.example.com", false, vec![], vec![])));
        assert_eq!(h("@@||ok.example.com^"), Some((true, "ok.example.com", false, vec![], vec![])));
        assert_eq!(h("@@||x.com^$websocket,domain=a.com|~b.a.com"), Some((true, "x.com", false, vec!["a.com"], vec!["b.a.com"])));
        for narrower in ["||a.com^$script", "||a.com/path^", "||a.com^$domain=b.*", "@@||a.com^$third-party", "||A.com^", "||a_b.com^", "||-a.com^", "|a.com^", "a.com", "##.ad", "||a.com^$domain=", "||a.com^$important"] { assert_eq!(h(narrower), None, "{narrower}"); }
    }
    #[test] fn lists_and_paused_rulesets_are_valid_json_shapes() {
        let j = lists_json("! c\n||a.com^\n||b.com^$3p\n||a.com^$third-party\n@@||ok.com^\n||x.com^$image\n");
        assert_eq!(j, r#"[{"id":1,"priority":1,"action":{"type":"block"},"condition":{"requestDomains":["a.com"],"resourceTypes":["websocket"]}},{"id":2,"priority":1,"action":{"type":"block"},"condition":{"requestDomains":["b.com"],"domainType":"thirdParty","resourceTypes":["websocket"]}},{"id":3,"priority":2,"action":{"type":"allow"},"condition":{"requestDomains":["ok.com"],"resourceTypes":["websocket"]}}]"#);
        assert_eq!(lists_json("##.ad\n"), "[]");
        assert_eq!(lists_json("||a.com^\n||a.com^$badfilter\n||b.com^$third-party\n||b.com^$third-party,badfilter\n"), "[]", "a badfiltered rule is off");
        assert_eq!(paused_json(&[]), "[]");
        assert_eq!(paused_json(&["b.com".into(), "a.com".into(), "BAD_".into()]), r#"[{"id":1,"priority":2,"action":{"type":"allow"},"condition":{"initiatorDomains":["a.com","b.com"],"resourceTypes":["websocket"]}}]"#);
        assert!(MANIFEST.contains(NAME) && !MANIFEST.contains("host_permissions") && !MANIFEST.contains("background"));
    }
    #[test] fn paused_origins_map_to_hosts() {
        assert_eq!(host_of("https://www.example.com").as_deref(), Some("www.example.com"));
        assert_eq!(host_of("http://127.0.0.1:8080").as_deref(), Some("127.0.0.1"));
        assert_eq!(host_of("http://site.localhost:51234").as_deref(), Some("site.localhost"));
        assert_eq!(host_of("file:///c:/x"), None);
    }
}
