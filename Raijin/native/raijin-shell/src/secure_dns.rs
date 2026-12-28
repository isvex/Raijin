// Secure DNS (DNS over HTTPS) for the browsing engine (ADR 0092; owner, 2026-12-10: on by default with the best provider).
// WebView2 ignores Chromium's DoH command-line feature parameters, but honours the engine's own "dns_over_https" preference in
// the user-data folder's Local State file (measured: a broken server stops name lookups; Quad9/Cloudflare/Mullvad load pages;
// the engine connects to the chosen provider only when set). Local State also holds the engine's key for saved passwords and
// cookies, so this edits it surgically: only the top-level "dns_over_https" member's bytes change, every other byte stays as
// written, the result must parse and match the original member for member, and anything unexpected leaves the file untouched.
// Applied before the engine starts (the engine reads it at start and writes it back on exit), so a change takes effect at the
// next start. Normal and private windows share the engine folder, so they share the choice.
use std::path::Path;

pub const FILE: &str = "Local State";
const MEMBER: &str = "dns_over_https";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
// (saved key, Settings label, DoH template)
pub const CHOICES: [(&str, &str, &str); 6] = [
    ("Off", "Off: use the DNS set in Windows", ""),
    ("Automatic", "Automatic: encrypt with your current DNS provider when it supports it", ""),
    ("Quad9", "Quad9 (recommended): non-profit, no IP logging, blocks malicious sites", "https://dns.quad9.net/dns-query"),
    ("Cloudflare", "Cloudflare (1.1.1.1): fast, audited, logs deleted within 24 hours", "https://cloudflare-dns.com/dns-query"),
    ("Mullvad", "Mullvad: no logs", "https://dns.mullvad.net/dns-query"),
    ("Custom", "Custom: enter a secure DNS address (https://...)", ""),
];
pub const CUSTOM: usize = 5;

// One https:// DoH template (RFC 8484 URI template allowed); no spaces (the engine splits templates on spaces), quotes or controls.
pub fn valid_template(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '{', '?']).next().unwrap_or("");
    t.len() <= 512 && !host.is_empty() && !host.contains('@') && rest.contains('/')
        && t.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '<' | '>' | '`'))
}

// The engine's mode and template for a choice: providers fall back to the network's DNS unless strict.
pub fn config(choice: usize, custom: &str, strict: bool) -> (&'static str, String) {
    match choice {
        0 => ("off", String::new()),
        1 => ("automatic", String::new()),
        c => {
            let t = if c == CUSTOM { custom.to_string() } else { CHOICES.get(c).map_or("", |x| x.2).to_string() };
            if !valid_template(&t) { return ("automatic", String::new()); }
            (if strict { "secure" } else { "automatic" }, t)
        }
    }
}

fn member_json(mode: &str, templates: &str) -> String {
    format!("{{\"mode\":{},\"templates\":{}}}", crate::json::quote(mode), crate::json::quote(templates))
}

// Byte spans of the top-level object's members: (key, value start, value end). None for anything but one plain JSON object.
fn members(s: &[u8]) -> Option<(usize, Vec<(String, usize, usize)>)> {
    fn ws(s: &[u8], mut i: usize) -> usize { while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\r') { i += 1; } i }
    fn string_end(s: &[u8], mut i: usize) -> Option<usize> { // i at the opening quote; returns the index after the closing quote
        if s.get(i) != Some(&b'"') { return None; } i += 1;
        loop { match *s.get(i)? { b'"' => return Some(i + 1), b'\\' => i += 2, 0..=0x1F => return None, _ => i += 1 } }
    }
    fn value_end(s: &[u8], i: usize) -> Option<usize> {
        match *s.get(i)? {
            b'"' => string_end(s, i),
            b'{' | b'[' => {
                let mut depth = 0usize; let mut j = i;
                loop {
                    match *s.get(j)? {
                        b'"' => { j = string_end(s, j)?; continue; }
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => { depth -= 1; if depth == 0 { return Some(j + 1); } }
                        _ => {}
                    }
                    j += 1;
                }
            }
            _ => { let mut j = i; while j < s.len() && !matches!(s[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') { j += 1; } (j > i).then_some(j) }
        }
    }
    let mut i = ws(s, 0);
    if s.get(i) != Some(&b'{') { return None; }
    let open = i; i = ws(s, i + 1);
    let mut out = Vec::new();
    if s.get(i) == Some(&b'}') { return (ws(s, i + 1) == s.len()).then_some((open, out)); }
    loop {
        let k_end = string_end(s, i)?;
        let key = std::str::from_utf8(&s[i + 1..k_end - 1]).ok()?.to_string();
        i = ws(s, k_end); if s.get(i) != Some(&b':') { return None; }
        let v = ws(s, i + 1); let v_end = value_end(s, v)?;
        out.push((key, v, v_end));
        i = ws(s, v_end);
        match *s.get(i)? { b',' => i = ws(s, i + 1), b'}' => return (ws(s, i + 1) == s.len()).then_some((open, out)), _ => return None }
    }
}

// The file text with the member set; None when the text is not a plain JSON object or the edit cannot be verified.
pub fn edit(text: &str, mode: &str, templates: &str) -> Option<String> {
    let want = member_json(mode, templates);
    let (open, list) = members(text.as_bytes())?;
    let found = list.iter().filter(|m| m.0 == MEMBER).count();
    if found > 1 { return None; }
    let out = match list.iter().find(|m| m.0 == MEMBER) {
        Some(&(_, a, b)) => {
            let current = crate::json::parse(&text[a..b]);
            if current.as_ref().and_then(|v| v.get("mode")).and_then(|v| v.str()) == Some(mode)
                && current.as_ref().and_then(|v| v.get("templates")).and_then(|v| v.str()) == Some(templates) { return Some(text.to_string()); }
            format!("{}{}{}", &text[..a], want, &text[b..])
        }
        None => format!("{}\"{}\":{}{}{}", &text[..open + 1], MEMBER, want, if list.is_empty() { "" } else { "," }, &text[open + 1..]),
    };
    // Verify: both parse, and every other member is identical.
    let parse = |t: &str| crate::json::parse_limited(t, MAX_BYTES as usize, 2_000_000);
    let (crate::json::Value::Obj(old), crate::json::Value::Obj(new)) = (parse(text)?, parse(&out)?) else { return None };
    let others = |o: &Vec<(String, crate::json::Value)>| o.iter().filter(|(k, _)| k != MEMBER).cloned().collect::<Vec<_>>();
    if others(&old) != others(&new) || new.iter().filter(|(k, _)| k == MEMBER).count() != 1 { return None; }
    let set = new.iter().find(|(k, _)| k == MEMBER).map(|(_, v)| v)?;
    (set.get("mode").and_then(|v| v.str()) == Some(mode) && set.get("templates").and_then(|v| v.str()) == Some(templates)).then_some(out)
}

// The engine holds "lockfile" in its folder from start to exit, after its last write there; Windows deletes the file with the
// engine's handle. A copy nothing holds (left by a power cut) can be deleted, and then the folder is free.
fn in_use(engine_dir: &Path) -> bool {
    let lock = engine_dir.join("lockfile");
    std::fs::symlink_metadata(&lock).is_ok() && std::fs::remove_file(&lock).is_err_and(|e| e.kind() != std::io::ErrorKind::NotFound)
}
pub const CLOSING_MS: u64 = 3000;
// Raijin reopened right after it was closed: the previous engine is still writing its files, and Local State is missing for some
// milliseconds while the engine replaces it. Starting then lost the key in it, and with it every sign-in and saved password
// (ADR 0104). So the start waits for that engine to finish. shared: another Raijin window uses the engine, which stays; do not wait.
pub fn wait_for_closing_engine(engine_dir: &Path, limit_ms: u64, shared: impl Fn() -> bool) -> bool {
    let started = std::time::Instant::now();
    while in_use(engine_dir) {
        if shared() || started.elapsed().as_millis() as u64 >= limit_ms { return false; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

// Before the engine starts. Ok(true) when the file was written; Err leaves the file exactly as it was.
pub fn apply(engine_dir: &Path, choice: usize, custom: &str, strict: bool) -> Result<bool, &'static str> {
    if in_use(engine_dir) { return Err("engine running"); } // It writes the file itself; the choice was set when it started
    let (mode, templates) = config(choice, custom, strict);
    let path = engine_dir.join(FILE);
    let text = match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if choice == 0 { return Ok(false); } // Nothing to turn off in a new folder
            std::fs::create_dir_all(engine_dir).map_err(|_| "folder")?;
            // Only a new folder gets a new file: in a used one the missing file held the key of the sign-ins and passwords.
            if std::fs::read_dir(engine_dir).map_err(|_| "folder")?.next().is_some() { return Err("missing"); }
            String::from("{}")
        }
        Err(_) => return Err("inspect"),
        Ok(m) => {
            if !m.is_file() || m.len() > MAX_BYTES { return Err("not a bounded regular file"); }
            String::from_utf8(std::fs::read(&path).map_err(|_| "read")?).map_err(|_| "utf8")?
        }
    };
    let out = edit(&text, mode, &templates).ok_or("unverifiable")?;
    if out == text { return Ok(false); }
    let tmp = engine_dir.join("Local State.raijin-tmp");
    std::fs::write(&tmp, out.as_bytes()).map_err(|_| "write")?;
    if in_use(engine_dir) { let _ = std::fs::remove_file(&tmp); return Err("engine started"); }
    if std::fs::rename(&tmp, &path).is_err() { let _ = std::fs::remove_file(&tmp); return Err("replace"); }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = r#"{"browser":{"enabled_labs_experiments":[],"last_redirect_origin":""},"os_crypt":{"audit_enabled":true,"encrypted_key":"RFBBUEkBAAAA0Iyd3wEV0RGMegDAT8KX6wEAAAA="},"profile":{"info_cache":{"Default":{"name":"Profile 1","is_using_default_name":true}}},"n":1.5e-7,"s":"a \"quoted\" } { ] [ , : value","uc":"é😀"}"#;
    #[test]
    fn inserts_replaces_and_leaves_every_other_byte() {
        let a = edit(SAMPLE, "automatic", "https://dns.quad9.net/dns-query").unwrap();
        assert!(a.starts_with(r#"{"dns_over_https":{"mode":"automatic","templates":"https://dns.quad9.net/dns-query"},"browser""#));
        assert_eq!(a.replace(r#""dns_over_https":{"mode":"automatic","templates":"https://dns.quad9.net/dns-query"},"#, ""), SAMPLE);
        let b = edit(&a, "secure", "https://cloudflare-dns.com/dns-query").unwrap();
        assert_eq!(b, a.replace(r#"{"mode":"automatic","templates":"https://dns.quad9.net/dns-query"}"#, r#"{"mode":"secure","templates":"https://cloudflare-dns.com/dns-query"}"#));
        assert_eq!(edit(&b, "secure", "https://cloudflare-dns.com/dns-query").unwrap(), b); // already set: unchanged
        // Pretty-printed, engine-written member in the middle with spaces: only its value bytes change.
        let pretty = "{\n  \"a\": 1,\n  \"dns_over_https\": {\"mode\": \"off\", \"templates\": \"\"},\n  \"z\": [1, {\"k\": \"v\"}]\n}\n";
        let c = edit(pretty, "automatic", "").unwrap();
        assert_eq!(c, pretty.replace("{\"mode\": \"off\", \"templates\": \"\"}", "{\"mode\":\"automatic\",\"templates\":\"\"}"));
        assert_eq!(edit("{}", "off", "").unwrap(), r#"{"dns_over_https":{"mode":"off","templates":""}}"#);
    }
    #[test]
    fn refuses_anything_unexpected() {
        for bad in ["", "[]", "{", "{\"a\":1", "{\"a\":1}x", "{\"a\" 1}", "{\"dns_over_https\":1,\"dns_over_https\":2}", "nul", "{\"a\":\"\u{1}\"}"] {
            assert!(edit(bad, "automatic", "").is_none(), "{bad:?}");
        }
    }
    #[test]
    fn choices_and_templates() {
        assert_eq!(config(2, "", false), ("automatic", "https://dns.quad9.net/dns-query".to_string())); // the default: Quad9 with fallback
        assert_eq!(config(2, "", true).0, "secure");
        assert_eq!(config(0, "", true), ("off", String::new()));
        assert_eq!(config(1, "", true), ("automatic", String::new())); // strict needs a provider
        assert_eq!(config(CUSTOM, "https://doh.example/dns-query{?dns}", true), ("secure", "https://doh.example/dns-query{?dns}".to_string()));
        assert_eq!(config(CUSTOM, "http://plain.example/dns", true), ("automatic", String::new()));
        for good in ["https://dns.quad9.net/dns-query", "https://a.b/x{?dns}", "https://[2620:fe::fe]/dns-query"] { assert!(valid_template(good), "{good}"); }
        for bad in ["", "http://a.b/x", "https://", "https:///x", "https://a.b", "https://a.b/x y", "https://u@a.b/x", "https://a.b/\"x", &format!("https://a.b/{}", "x".repeat(600))] { assert!(!valid_template(bad), "{bad}"); }
    }
    #[test]
    fn applies_to_a_folder_and_keeps_damage_untouched() {
        let dir = std::env::temp_dir().join(format!("raijin-securedns-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(apply(&dir, 0, "", false), Ok(false)); // off in a new folder writes nothing
        assert!(!dir.join(FILE).exists());
        assert_eq!(apply(&dir, 2, "", false), Ok(true));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), r#"{"dns_over_https":{"mode":"automatic","templates":"https://dns.quad9.net/dns-query"}}"#);
        assert_eq!(apply(&dir, 2, "", false), Ok(false));
        std::fs::write(dir.join(FILE), "{\"os_crypt\":{\"encrypted_key\":\"K\"},").unwrap();
        assert_eq!(apply(&dir, 2, "", false), Err("unverifiable"));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), "{\"os_crypt\":{\"encrypted_key\":\"K\"},");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn a_closing_engine_never_loses_its_key() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("raijin-securedns-closing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        // As the engine opens it: readable by others, deleted with the handle.
        let hold = || std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(1).custom_flags(0x0400_0000).open(dir.join("lockfile")).unwrap();
        let (lock, state) = (hold(), dir.join(FILE));
        // The moment that lost the key: the engine is replacing the file, so it is missing.
        assert_eq!(apply(&dir, 2, "", false), Err("engine running")); assert!(!state.exists());
        std::fs::write(&state, SAMPLE).unwrap();
        assert_eq!(apply(&dir, 2, "", false), Err("engine running")); assert_eq!(std::fs::read_to_string(&state).unwrap(), SAMPLE);
        assert!(!wait_for_closing_engine(&dir, 60_000, || true)); // another window uses it: no wait
        assert!(!wait_for_closing_engine(&dir, 30, || false)); // it never closes: the start goes on
        let closing = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(80)); drop(lock); });
        assert!(wait_for_closing_engine(&dir, 60_000, || false)); closing.join().unwrap();
        assert_eq!(apply(&dir, 2, "", false), Ok(true)); assert!(std::fs::read_to_string(&state).unwrap().contains("encrypted_key"));
        // Missing in a used folder, no engine running: never replaced by one without the key.
        std::fs::remove_file(&state).unwrap(); std::fs::create_dir(dir.join("Default")).unwrap();
        assert_eq!(apply(&dir, 2, "", false), Err("missing")); assert!(!state.exists());
        // Left by a power cut: nothing holds it, so it does not block anything.
        std::fs::write(dir.join("lockfile"), "").unwrap();
        assert!(wait_for_closing_engine(&dir, 0, || false)); assert!(!dir.join("lockfile").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
