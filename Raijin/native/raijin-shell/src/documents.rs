// The executable bundles the WPF JavaScript files directly. List input stays JSON data.
pub const SCRIPTLETS: &str = include_str!("../assets/native-scriptlets.js");
// The page script is compiled in EVERY document and frame: whole-line comments and indentation (17% of the file) are not sent. Only whole lines starting with `//` are dropped and leading
// blanks trimmed, which cannot change what runs (the file has no multi-line strings or templates).
pub fn compact_script() -> &'static str {
    static COMPACT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    COMPACT.get_or_init(|| SCRIPTLETS.lines().filter(|l| !l.trim_start().starts_with("//")).map(str::trim_start).collect::<Vec<_>>().join("\n"))
}
const GENERIC: &str = include_str!("../assets/native-generic.js");
const PROCEDURAL: &str = include_str!("../assets/native-procedural.js");
// uBlock Origin Lite's procedural engine (GPL, mechanically adapted: see the asset's header). It is sent only to a page that has rules for it, never to the rest.
const PROCEDURAL_ENGINE: &str = include_str!("../assets/procedural-engine.js");

// A single-quoted JS string literal for text that is full of double quotes (the JSON rule table): only the backslash, the single quote and control characters need an escape,
// which keeps the always-lexed registered script about 10% smaller than the double-quoted form.
pub fn quote_single(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() { match c {
        '\'' => out.push_str("\\'"), '\\' => out.push_str("\\\\"),
        c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push(c),
    }}
    out.push('\''); out
}
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() { match c {
        '"' => out.push_str("\\\""), '\\' => out.push_str("\\\\"),
        c if c < ' ' || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push(c),
    }}
    out.push('"'); out
}

// WebView2 serializes location.href as JSON. Reject malformed or non-string results.
pub fn unquote(s: &str) -> Option<String> {
    let mut chars = s.strip_prefix('"')?.strip_suffix('"')?.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' { out.push(match chars.next()? {
            '"' => '"', '\\' => '\\', '/' => '/', 'b' => '\u{8}', 'f' => '\u{c}', 'n' => '\n', 'r' => '\r', 't' => '\t',
            'u' => { let mut n = 0; for _ in 0..4 { n = n * 16 + chars.next()?.to_digit(16)?; } char::from_u32(n)? },
            _ => return None,
        }); } else if c < ' ' || c == '"' { return None; } else { out.push(c); }
    }
    Some(out)
}

// BoundedScriptletPolicy: three reviewed actions (no-fetch-if and no-xhr-if with a plain needle, and `ra` remove-attribute with plain attribute names and an optional plain
// selector), bounded ASCII data, fail closed on exceptions that could cancel an implemented action and on overflow. No arbitrary script, no regular expression from list data.
// The bounded procedural selector compiler (also used by the publisher at ingest): one source file, so ingest and delivery accept exactly the same selectors.
use crate::publisher::is_safe_css_selector;
include!("../../raijin-adblock/src/procedural_compile.rs");
pub const MAX_RULES: usize = 16384;
// uBO lists carry a few rules for hundreds of hosts (the Ad-Shield clean-up rules name about 1,700): 44 lines of the Nov 2026 lists exceed 128, and they were refused whole.
const MAX_HOSTS: usize = 4096;
pub struct Rule { pub domains: String, pub action: &'static str, pub needle: String, pub attr: String, pub selector: String, pub chain: String, pub exception: bool }
fn valid_attr(a: &str) -> bool { a.len() <= 32 && a.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic()) && a.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') }
fn valid_selector(s: &str) -> bool { !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-.#[]=^$*~>+/\"'".contains(&b)) }
// Arguments split on commas outside quotes (single or double) with surrounding quotes removed, as uBO's argument parser does; a comma written `\,` is literal. None if a quote is left open.
fn split_args(s: &str) -> Option<Vec<String>> {
    // An argument that is wrapped in one pair of quotes loses them; one that merely starts with a quote (`"a":true`) is literal text, quotes included, as in uBO.
    let (mut out, mut cur, mut raw, mut quote, mut escaped) = (Vec::new(), String::new(), String::new(), None::<char>, false);
    let (mut quoted, mut after_close) = (false, false);
    let finish = |out: &mut Vec<String>, cur: &mut String, raw: &mut String, quoted: &mut bool, after: &mut bool| {
        out.push(if *quoted && *after { raw.trim().to_string() } else { cur.trim().to_string() });
        cur.clear(); raw.clear(); *quoted = false; *after = false;
    };
    for c in s.chars() {
        if escaped { if c != ',' { cur.push('\\'); raw.push('\\'); } cur.push(c); raw.push(c); if quoted && quote.is_none() { after_close = true; } escaped = false; continue; }
        match (c, quote) {
            ('\\', _) => escaped = true,
            ('\'' | '"', None) if cur.trim().is_empty() && !quoted => { quote = Some(c); quoted = true; cur.clear(); raw.push(c); }
            (q, Some(open)) if q == open => { quote = None; raw.push(c); }
            (',', None) => finish(&mut out, &mut cur, &mut raw, &mut quoted, &mut after_close),
            _ => { cur.push(c); raw.push(c); if quoted && quote.is_none() && !c.is_whitespace() { after_close = true; } }
        }
    }
    if escaped { cur.push('\\'); raw.push('\\'); }
    // A quote that never closes (`'0x` is a real needle in the lists) is not a quotation: the arguments are split again with quotes taken literally.
    if quote.is_some() { return split_args_literal(s); }
    finish(&mut out, &mut cur, &mut raw, &mut quoted, &mut after_close);
    Some(out)
}
fn split_args_literal(s: &str) -> Option<Vec<String>> {
    let (mut out, mut cur, mut escaped) = (Vec::new(), String::new(), false);
    for c in s.chars() {
        if escaped { if c != ',' { cur.push('\\'); } cur.push(c); escaped = false; continue; }
        match c { '\\' => escaped = true, ',' => { out.push(cur.trim().to_string()); cur.clear(); } _ => cur.push(c) }
    }
    if escaped { cur.push('\\'); }
    out.push(cur.trim().to_string());
    Some(out)
}
// rmnt pattern: a plain substring (printable ASCII without markup) or `/regex/` / `/regex/i` for the page's linear-time matcher (bounded length; an unsupported construct makes the page ignore the rule).
fn valid_node_pattern(p: &str) -> bool {
    !p.is_empty() && p.len() <= 512 && p.bytes().all(|b| (32..=126).contains(&b) && b != b'<' && b != b'>')
}
// A dotted property chain of plain identifiers (at most six parts); `__proto__` is refused.
fn valid_chain(c: &str) -> bool {
    c.len() <= 127 && c.split('.').count() <= 6 && c.split('.').all(|p| {
        p != "__proto__" && p.len() <= 64 && p.as_bytes().first().is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_' || *b == b'$') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
    })
}
// A plain substring (no regular expression, no markup or escapes, no comma because list arguments are comma separated).
fn valid_abort_needle(n: &str) -> bool {
    !n.is_empty() && n.len() <= 256 && !(n.len() > 1 && n.starts_with('/') && n.ends_with('/')) && n.bytes().all(|b| b.is_ascii_alphanumeric() || b" _-./:;?&=%()[]{}+*$'\"".contains(&b))
}
// Whether the page's own linear-time matcher (native-scriptlets.js, `safeRegex`) can read this pattern: plain text, or `/source/` / `/source/i` within its
// subset. It has no word boundaries (`\b`), lookaround, back-references or large repeat counts, and it used to skip a rule it could not read without a word:
// such a rule goes to uBlock Origin's library instead, which matches it with the engine's own regular expressions, as uBlock Origin does.
fn page_matches(p: &str) -> bool {
    let Some((source, flags)) = p.strip_prefix('/').and_then(|r| r.rsplit_once('/')).filter(|(s, f)| !s.is_empty() && f.bytes().all(|b| b"gimsu".contains(&b))) else { return true };
    matches!(flags, "" | "i") && source.len() <= 512 && { let mut r = PageRegex { b: source.as_bytes(), i: 0, states: 0 }; r.alternatives(0) && r.i == r.b.len() && r.states <= 2500 }
}
struct PageRegex<'a> { b: &'a [u8], i: usize, states: usize }
impl PageRegex<'_> {
    fn peek(&self) -> Option<u8> { self.b.get(self.i).copied() }
    fn next(&mut self) -> Option<u8> { let c = self.peek()?; self.i += 1; Some(c) }
    fn alternatives(&mut self, depth: usize) -> bool {
        if depth > 32 || !self.sequence(depth) { return false; }
        while self.peek() == Some(b'|') { self.i += 1; self.states += 1; if !self.sequence(depth) { return false; } }
        true
    }
    fn sequence(&mut self, depth: usize) -> bool {
        while self.peek().is_some_and(|c| c != b'|' && c != b')') {
            let before = self.states; if !self.atom(depth) { return false; }
            let one = self.states - before; // each repetition is a copy of the atom
            match self.peek() {
                Some(b'?' | b'*' | b'+') => { let copies = if self.next() == Some(b'+') { 2 } else { 1 }; self.states = before + copies * one + 1; }
                Some(b'{') => {
                    let Some(end) = self.b[self.i..].iter().position(|c| *c == b'}').map(|e| self.i + e) else { return false };
                    let Ok(body) = std::str::from_utf8(&self.b[self.i + 1..end]) else { return false };
                    let (min, max) = body.split_once(',').map_or((body, None), |(a, b)| (a, Some(b)));
                    let count = |s: &str| (!s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<usize>().unwrap_or(99)).filter(|n| *n <= 20);
                    let Some(min) = count(min) else { return false };
                    let copies = match max { None => min, Some("") => min + 1, Some(m) => { let Some(m) = count(m).filter(|m| *m >= min) else { return false }; m } };
                    self.states = before + copies * (one + 1) + 1; self.i = end + 1;
                }
                _ => continue,
            }
            if self.states > 100_000 { return false; }
            if self.peek() == Some(b'?') { self.i += 1; }
        }
        true
    }
    fn atom(&mut self, depth: usize) -> bool {
        self.states += 1;
        match self.next() {
            Some(b'(') => { if self.peek() == Some(b'?') { if self.b.get(self.i + 1) != Some(&b':') { return false; } self.i += 2; } self.alternatives(depth + 1) && self.next() == Some(b')') }
            Some(b'[') => self.class(),
            Some(b'\\') => self.next().is_some_and(|e| !e.is_ascii_alphabetic() && !matches!(e, b'1'..=b'9') || matches!(e, b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'n' | b't')),
            Some(b'*' | b'+' | b'?' | b'{' | b')') | None => false,
            Some(_) => true,
        }
    }
    // One character of a class: Some(None) for `\d` and the like.
    fn member(&mut self) -> Option<Option<u8>> {
        match self.next()? {
            b'\\' => match self.next()? { b'd' | b'D' | b'w' | b'W' | b's' | b'S' => Some(None), b'n' => Some(Some(b'\n')), b't' => Some(Some(b'\t')), e if e.is_ascii_alphabetic() => None, e => Some(Some(e)) },
            c => Some(Some(c)),
        }
    }
    fn class(&mut self) -> bool {
        if self.peek() == Some(b'^') { self.i += 1; }
        let mut first = true;
        while self.peek().is_some_and(|c| c != b']' || first) {
            first = false;
            let Some(from) = self.member() else { return false };
            let Some(from) = from else { continue };
            if self.peek() == Some(b'-') && self.b.get(self.i + 1).is_some_and(|c| *c != b']') { self.i += 1; if !self.member().flatten().is_some_and(|to| to >= from) { return false; } }
        }
        self.next() == Some(b']')
    }
}
fn regex_form(p: &str) -> bool { p.len() > 2 && p.len() <= 256 && p.starts_with('/') && p.ends_with('/') && valid_node_pattern(&p[1..p.len() - 1]) }
fn valid_storage_key(k: &str) -> bool { !k.is_empty() && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b)) }
fn valid_cookie_value(v: &str) -> bool { (!v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit())) || matches!(v, "true" | "false" | "yes" | "no" | "accept" | "accepted" | "reject" | "on" | "off" | "ok" | "allow" | "denied" | "granted" | "all" | "none" | "necessary" | "essential") }
fn valid_storage_value(v: &str) -> bool { (!v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit())) || matches!(v, "" | "emptyStr" | "undefined" | "false" | "true" | "null" | "yes" | "no" | "0" | "1" | "accept" | "reject" | "on" | "off" | "$remove$") }
fn valid_cookie_name(n: &str) -> bool { !n.is_empty() && n.len() <= 64 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.%".contains(&b)) }
// Space-separated plain dotted property paths (identifier parts, at most six deep).
fn valid_path_list(s: &str, max: usize) -> bool {
    let parts: Vec<&str> = s.split(' ').collect();
    !parts.is_empty() && parts.len() <= max && s.len() <= 1024 && parts.iter().all(|p| valid_json_path(p))
}
// A JSON path part: an identifier, a small array index, or a wildcard (`*`, `[]`, `[-]`) that visits every element or property.
fn valid_json_path(p: &str) -> bool {
    p.len() <= 256 && p.split('.').count() <= 12 && p.split('.').all(|s| {
        matches!(s, "*" | "[]" | "[-]") || (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
            || (s != "__proto__" && !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$'))
    })
}
fn regex_like(p: &str) -> bool { p.starts_with('/') && p.len() > 1 && p.rfind('/').is_some_and(|i| i > 0 && p[i + 1..].bytes().all(|b| b.is_ascii_alphabetic())) }
// rpnt replacement text may only introduce literals and identifiers (no calls, statements or markup), so a list can never inject executable behaviour.
fn valid_replacement(r: &str) -> bool { r.len() <= 128 && r.bytes().all(|b| b.is_ascii_alphanumeric() || b" _.:,\"'{}[]-".contains(&b)) }
fn valid_href_selector(s: &str) -> bool { !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| (32..=126).contains(&b) && !matches!(b, b'<' | b'>' | b'{' | b'}' | b'\\' | b'`')) }
// The constants `set` may pin (uBO set-constant vocabulary subset); the empty string is spelled emptyStr in the policy table.
fn constant_token(v: &str) -> Option<String> {
    if !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()) { return Some(v.to_string()); }
    Some(match v {
        "{}" => "emptyObj", "[]" => "emptyArr",
        "" | "emptyStr" => "emptyStr", "undefined" => "undefined", "false" => "false", "true" => "true", "null" => "null",
        "noopFunc" => "noopFunc", "trueFunc" => "trueFunc", "falseFunc" => "falseFunc", "0" => "0", "1" => "1",
        "emptyObj" => "emptyObj", "emptyArr" => "emptyArr", "yes" => "yes", "no" => "no", _ => return None,
    }.to_string())
}
fn is_option(s: &str) -> bool { !s.is_empty() && s.split_whitespace().all(|t| matches!(t, "asap" | "stay" | "complete" | "quitAfter") || (t.len() <= 5 && t.bytes().all(|b| b.is_ascii_digit()))) }
// A list line is read by the native, bounded implementations first (fast, small and tested); anything they do not implement or refuse is offered to uBlock Origin's own scriptlet library
// (scriptlet_library.rs), the model uBOL uses: bundled functions, list-supplied DATA arguments. A name is never run by both: the native parser claims it or the library does.
// One entry of a scriptlet rule's host list: a host, an entity (`name.*`), either with `~` to exclude, or (uBO) `host>>` / `name.*>>` for a frame whose ANCESTOR is that host (positive entries only).
fn domain_entry(h: &str) -> bool { match h.strip_prefix('~') { Some(d) => domain(d), None => domain(h.strip_suffix(">>").unwrap_or(h)) } }
pub fn parse_line(line: &str) -> Option<Rule> { parse_native(line).or_else(|| parse_library(line)) }
// The library path: `host##+js(name, arg, ...)` where `name` is a library scriptlet (or an alias); arguments stay text for the library function to interpret, bounded in count and size.
fn parse_library(line: &str) -> Option<Rule> {
    let exception = line.contains("#@#+js");
    // An exception the native parser claims by name but cannot read keeps its old effect (the publisher drops the native rules it could cancel); the library must not quietly absorb it.
    if exception && exception_blocks_policy(line) && read_native(line).is_none_or(|r| page_can_match(&r)) { return None; }
    if line.len() > 65536 || !line.chars().all(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')) { return None; }
    let (domains, tail) = line.split_once(if exception { "#@#+js(" } else { "##+js(" })?;
    let hosts: Vec<_> = domains.split(',').collect();
    if domains.len() > 60000 || hosts.len() > MAX_HOSTS || (!exception && !hosts.iter().any(|h| !h.is_empty() && !h.starts_with('~'))) { return None; }
    if !domains.is_empty() && !hosts.iter().all(|h| domain_entry(h)) { return None; }
    let args = split_args(tail.strip_suffix(')')?)?;
    let entry = crate::scriptlet_library::library().resolve(args.first()?)?;
    if args.len() > 17 || args.iter().any(|a| a.len() > 8192 || a.contains('\u{1}')) { return None; }
    Some(Rule { domains: domains.to_string(), action: "lib", needle: args[1..].join("\u{1}"), attr: String::new(), selector: if entry.trust { "T".to_string() } else { String::new() }, chain: entry.name.clone(), exception })
}
// True when the line is a library scriptlet that uBO marks as requiring a trusted list source.
pub fn line_requires_trust(line: &str) -> bool { parse_library(line).is_some_and(|r| r.selector == "T") }
fn parse_native(line: &str) -> Option<Rule> { read_native(line).filter(page_can_match) }
// The patterns of a rule that the page script matches itself.
fn page_can_match(r: &Rule) -> bool {
    match r.action {
        "aopr" | "aopw" | "set" | "ra" | "rpnt" | "hrefsan" | "jprune" | "setck" | "tsetck" => true,
        "setls" | "setss" => r.needle != "$remove$" || page_matches(&r.chain),
        "aeld" => page_matches(&r.attr) && page_matches(&r.needle),
        "rmnt" => page_matches(&r.needle) && page_matches(&r.selector) && page_matches(&r.chain),
        _ => page_matches(&r.needle),
    }
}
fn read_native(line: &str) -> Option<Rule> {
    let exception = line.contains("#@#+js");
    if line.len() > 65536 || !line.bytes().all(|b| (32..=126).contains(&b)) { return None; }
    let (domains, tail) = line.split_once(if exception { "#@#+js(" } else { "##+js(" })?;
    let hosts: Vec<_> = domains.split(',').collect();
    if domains.len() > 60000 || hosts.len() > MAX_HOSTS || (!exception && !hosts.iter().any(|h| !h.is_empty() && !h.starts_with('~'))) { return None; }
    if !domains.is_empty() && !hosts.iter().all(|h| domain_entry(h)) { return None; }
    let args = split_args(tail.strip_suffix(')')?)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (mut needle, mut attr, mut selector, mut chain) = (String::new(), String::new(), String::new(), String::new());
    let action: &'static str = match *args.first()? {
        "no-fetch-if" | "prevent-fetch" | "no-xhr-if" | "prevent-xhr" => {
            let action = if matches!(args[0], "no-fetch-if" | "prevent-fetch") { "no-fetch-if" } else { "no-xhr-if" };
            if args.len() > 2 || (!exception && args.len() != 2) { return None; }
            let n = args.get(1).copied().unwrap_or("");
            if n.len() > 256 || (!exception && n.is_empty()) || !(regex_form(n) || n.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./?&=%-".contains(&b))) { return None; }
            needle = n.to_string(); action
        }
        "ra" | "remove-attr" | "ra.js" | "remove-attr.js" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest[0].is_empty() || rest[0].split('|').count() > 4 || !rest[0].split('|').all(valid_attr) { return None; }
                attr = rest[0].to_string();
                let mut i = 1;
                if i < rest.len() && !is_option(rest[i]) { if !valid_selector(rest[i]) { return None; } selector = rest[i].to_string(); i += 1; }
                if rest[i..].iter().any(|o| !is_option(o)) { return None; }
            }
            "ra"
        }
        "rmnt" | "remove-node-text" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() < 2 || !matches!(rest[0], "script" | "style") || !valid_node_pattern(rest[1]) { return None; }
                attr = rest[0].to_string(); needle = rest[1].to_string();
                // Optional uBO name/value pairs after the pattern: `excludes <text>` (the node must NOT contain it, e.g. keep Next.js page data) and `condition <text>` (it must also contain it).
                let extra = &rest[2..]; if extra.len() % 2 != 0 || extra.len() > 4 { return None; }
                for pair in extra.chunks(2) {
                    let value = pair[1]; if !(valid_abort_needle(value) || regex_form(value)) { return None; }
                    match pair[0] { "excludes" if selector.is_empty() => selector = value.to_string(), "condition" if chain.is_empty() => chain = value.to_string(), _ => return None }
                }
            }
            "rmnt"
        }
        "aopr" | "abort-on-property-read" | "aopw" | "abort-on-property-write" | "acs" | "abort-current-script" => {
            let action: &'static str = match args[0] { "aopr" | "abort-on-property-read" => "aopr", "aopw" | "abort-on-property-write" => "aopw", _ => "acs" };
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if !valid_chain(rest[0]) || rest.len() > if action == "acs" { 2 } else { 1 } { return None; }
                chain = rest[0].to_string();
                if let Some(n) = rest.get(1) { if !(valid_abort_needle(n) || regex_form(n)) { return None; } needle = n.to_string(); }
            }
            action
        }
        // set-constant: pins a property to one value of a fixed vocabulary (no expressions, no object literals); a blank value is the empty string.
        "set" | "set-constant" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                // `runAt, <phase>` (when to run) is accepted and ignored: the rule runs at document start
                let run_at = rest.len() == 4 && rest[2] == "runAt" && matches!(rest[3], "interactive" | "complete" | "loading" | "idle");
                if !(rest.len() == 2 || run_at) || !valid_chain(rest[0]) { return None; }
                let value = constant_token(rest[1])?;
                chain = rest[0].to_string(); needle = value;
            }
            "set"
        }
        // Timer defusers: a setTimeout/setInterval call whose callback text contains the plain needle (and, if given, whose delay equals the number) gets a no-op callback.
        "nostif" | "no-setTimeout-if" | "setTimeout-defuser" | "nosiif" | "no-setInterval-if" | "setInterval-defuser" => {
            let action: &'static str = if matches!(args[0], "nostif" | "no-setTimeout-if" | "setTimeout-defuser") { "nostif" } else { "nosiif" };
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() > 2 || !(valid_abort_needle(rest[0]) || regex_form(rest[0]) || rest[0].is_empty()) { return None; }
                needle = rest[0].to_string();
                // A delay is `N` or a range `A-B`; an empty needle is only meaningful together with a delay.
                if let Some(d) = rest.get(1) { if !d.is_empty() {
                    let ok = d.len() <= 13 && d.split('-').count() <= 2 && d.split('-').all(|x| !x.is_empty() && x.len() <= 6 && x.bytes().all(|b| b.is_ascii_digit()));
                    if !ok { return None; } attr = d.to_string(); } }
                if needle.is_empty() && attr.is_empty() { return None; }
            }
            action
        }
        // addEventListener defuser: calls for one plain event type (optionally with a handler containing the plain needle) are dropped.
        "aeld" | "addEventListener-defuser" | "prevent-addEventListener" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() > 2 || !(rest[0].is_empty() || valid_attr(rest[0]) || regex_form(rest[0])) { return None; }
                attr = rest[0].to_string();
                if let Some(n) = rest.get(1) { if !(valid_abort_needle(n) || regex_form(n)) { return None; } needle = n.to_string(); }
                if attr.is_empty() && needle.is_empty() { return None; }
            }
            "aeld"
        }
        // abort-on-stack-trace: reading the property aborts when the call stack text contains the plain needle (or matches a linear-time /pattern/).
        "aost" | "abort-on-stack-trace" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() != 2 || !valid_chain(rest[0]) || !(valid_abort_needle(rest[1]) || regex_form(rest[1])) { return None; }
                chain = rest[0].to_string(); needle = rest[1].to_string();
            }
            "aost"
        }
        // noeval-if: eval calls whose argument contains the needle (or matches a linear-time /pattern/) return undefined.
        "noeval-if" | "prevent-eval-if" | "noeval-if.js" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else { if rest.len() != 1 || !(valid_abort_needle(rest[0]) || regex_form(rest[0])) { return None; } needle = rest[0].to_string(); }
            "noevalif"
        }
        // set-cookie: one cookie from a name and a value of a fixed vocabulary, written for the whole site.
        "set-cookie" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() != 2 || !valid_cookie_name(rest[0]) || !valid_cookie_value(rest[1]) { return None; }
                chain = rest[0].to_string(); needle = rest[1].to_string();
            }
            "setck"
        }
        // nowebrtc / noeval: no arguments; the page's RTCPeerConnection or eval is replaced by an inert stand-in.
        "nowebrtc" | "noeval" | "noeval.js" => {
            if args.len() > 1 { return None; }
            if args[0] == "nowebrtc" { "nowebrtc" } else { "noeval" }
        }
        // set-local-storage-item / set-session-storage-item: writes one key with a value from a fixed vocabulary (`$remove$` deletes the key).
        "set-local-storage-item" | "set-session-storage-item" => {
            let action: &'static str = if args[0] == "set-local-storage-item" { "setls" } else { "setss" };
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                // a `/regex/` key is allowed only with `$remove$`: it removes every stored item whose key matches (the Ad-Shield clean-up rules)
                if rest.len() != 2 || !(valid_storage_key(rest[0]) || (regex_form(rest[0]) && rest[1] == "$remove$")) || !valid_storage_value(rest[1]) { return None; }
                chain = rest[0].to_string(); needle = if rest[1].is_empty() { "emptyStr".to_string() } else { rest[1].to_string() };
            }
            action
        }
        // remove-cookie: expires script-readable cookies whose name equals the plain name (or matches a linear-time /pattern/).
        "remove-cookie" | "cookie-remover" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() != 1 || !(valid_cookie_name(rest[0]) || regex_form(rest[0])) { return None; }
                needle = rest[0].to_string();
            }
            "rmck"
        }
        // replace-node-text: inside inline <script>/<style> text, the first occurrence of a plain pattern becomes a literal-only replacement; an optional `condition, needle`
        // limits it to nodes that also contain the needle. Regex patterns and any other option are not supported (rule ignored).
        "rpnt" | "replace-node-text" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() < 2 || rest.len() > 5 || !matches!(rest[0], "script" | "style") || !valid_node_pattern(rest[1]) || regex_like(rest[1]) { return None; }
                let replacement = rest.get(2).copied().unwrap_or("");
                if !valid_replacement(replacement) { return None; }
                if rest.len() > 3 { if rest.len() != 5 || rest[3] != "condition" || !valid_abort_needle(rest[4]) { return None; } chain = rest[4].to_string(); }
                attr = rest[0].to_string(); needle = rest[1].to_string(); selector = replacement.to_string();
            }
            "rpnt"
        }
        // href-sanitizer: links matching the selector get their href replaced by the http(s) URL carried in a query parameter (`?name`) or an attribute (`[name]`).
        "href-sanitizer" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                let spec = rest.get(1).copied().unwrap_or("");
                let ok = (spec.len() > 1 && spec.len() <= 33 && spec.starts_with('?') && valid_attr(&spec[1..])) || (spec.len() > 2 && spec.starts_with('[') && spec.ends_with(']') && valid_attr(&spec[1..spec.len() - 1]));
                if rest.len() != 2 || !valid_href_selector(rest[0]) || !ok { return None; }
                selector = rest[0].to_string(); needle = spec.to_string();
            }
            "hrefsan"
        }
        // Transport-specific variants use the bundled library to retain their URL constraints.
        // Generic json-prune deletes plain dotted paths from values returned by JSON.parse and Response.json.
        "json-prune" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                // Retain legacy argument handling for the generic, non-transport scriptlet.
                let rest = if rest.len() == 4 && rest[2] == "propsToMatch" && rest[3].len() <= 256 && rest[3].bytes().all(|b| (32..=126).contains(&b)) { &rest[..2] } else { rest };
                if rest.len() > 2 || !valid_path_list(rest[0], 24) { return None; }
                needle = rest[0].to_string();
                if let Some(n) = rest.get(1) { if !n.is_empty() { if !valid_path_list(n, 8) { return None; } attr = n.to_string(); } }
            }
            "jprune"
        }
        // nano-setInterval-booster / nano-setTimeout-booster: a timer whose callback text contains the needle (empty = any) and whose delay equals `delay` (default 1000, `*` = any)
        // gets its delay multiplied by `boost` (default 0.05, bounded 0.02..50): countdown pages finish sooner. Only the delay changes; the callback is never touched.
        "nano-sib" | "nano-setInterval-booster" | "nano-stb" | "nano-setTimeout-booster" => {
            let action: &'static str = if args[0].starts_with("nano-sib") || args[0] == "nano-setInterval-booster" { "nanosib" } else { "nanostb" };
            let rest = &args[1..];
            // A bare `nano-sib` is a valid rule (every default); only an exception line with no arguments cancels all boosters, which the empty needle already expresses.
            {
                if rest.len() > 3 { return None; }
                if rest.is_empty() { return Some(Rule { domains: domains.to_string(), action, needle, attr, selector, chain, exception }); }
                let n = rest[0]; if !(n.is_empty() || valid_abort_needle(n) || regex_form(n)) { return None; }
                needle = n.to_string();
                if let Some(d) = rest.get(1) { if !d.is_empty() && *d != "*" {
                    if d.len() > 6 || !d.bytes().all(|b| b.is_ascii_digit()) { return None; } } attr = d.to_string(); }
                if let Some(b) = rest.get(2) { if !b.is_empty() {
                    let ok = b.len() <= 6 && b.bytes().all(|c| c.is_ascii_digit() || c == b'.') && b.bytes().filter(|c| *c == b'.').count() <= 1;
                    let v: f64 = if ok { b.parse().unwrap_or(0.0) } else { 0.0 };
                    if !(0.0..=50.0).contains(&v) { return None; } selector = b.to_string(); } }
            }
            action
        }
        // Anti-adblock bait defusers (no arguments): `nobab` (BlockAdBlock/SniffAdBlock), `nofab` (FuckAdBlock) and `popads-dummy`/`popads.net` (PopAds, popns) are replaced by inert
        // stand-ins that report "no ad blocker" and never run anything.
        "nobab" | "bab-defuser" | "bab-defuser.js" | "nobab.js" | "nofab" | "nofab.js" | "fuckadblock.js-3.2.0" | "popads-dummy" | "popads-dummy.js" | "popads.net" | "popads.net.js" => {
            if args.len() > 1 { return None; }
            if args[0].starts_with("nofab") || args[0].starts_with("fuckadblock") { "nofab" } else if args[0].starts_with("popads") { "popads" } else { "nobab" }
        }
        // no-requestAnimationFrame-if: a frame callback whose text contains the needle (plain or /regex/) becomes a no-op.
        "norafif" | "no-requestAnimationFrame-if" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else { if rest.len() != 1 || !(valid_abort_needle(rest[0]) || regex_form(rest[0])) { return None; } needle = rest[0].to_string(); }
            "norafif"
        }
        // trusted-set-cookie (uBO lists only, see publisher.rs): name, value (plain token, may be empty), optional expiry (seconds, `1day`, `1year`; `0` expires the cookie at once), default path,
        // optional `domain, <host>` that must contain the page's own host.
        "trusted-set-cookie" => {
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() < 2 || rest.len() > 6 || !valid_cookie_name(rest[0]) { return None; }
                let v = rest[1]; if v.len() > 64 || !v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)) { return None; }
                let off = rest.get(2).copied().unwrap_or("");
                if !(off.is_empty() || (off.len() <= 9 && off.bytes().all(|b| b.is_ascii_digit())) || matches!(off, "1day" | "1year")) { return None; }
                if !matches!(rest.get(3).copied().unwrap_or(""), "" | "/") { return None; }
                if rest.len() > 4 {
                    if rest.len() != 6 || rest[4] != "domain" { return None; }
                    let d = rest[5]; let h = d.strip_prefix('.').unwrap_or(d);
                    if h.is_empty() || h.len() > 253 || h.split('.').any(str::is_empty) || !h.contains('.') || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') { return None; }
                    selector = d.to_string();
                }
                chain = rest[0].to_string(); needle = v.to_string(); attr = off.to_string();
            }
            "tsetck"
        }
        // trusted-prevent-fetch / trusted-prevent-xhr (uBO lists only): a request whose URL matches the needle is answered with a small fixed XML body (an empty VAST/VMAP ad response).
        "trusted-prevent-fetch" | "trusted-prevent-xhr" => {
            let action: &'static str = if args[0] == "trusted-prevent-fetch" { "tprevfetch" } else { "tprevxhr" };
            let rest = &args[1..];
            if rest.is_empty() { if !exception { return None; } }
            else {
                if rest.len() != 2 { return None; }
                let n = rest[0];
                if n.is_empty() || n.len() > 256 || !(regex_form(n) || n.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./?&=%-".contains(&b))) { return None; }
                let b = rest[1];
                if b.len() > 256 || !b.starts_with('<') || !b.ends_with('>') || b.to_ascii_lowercase().contains("script") || !b.bytes().all(|c| c.is_ascii_alphanumeric() || b" <>/=\"':.-_".contains(&c)) { return None; }
                needle = n.to_string(); attr = b.to_string();
            }
            action
        }
        _ => return None,
    };
    Some(Rule { domains: domains.to_string(), action, needle, attr, selector, chain, exception })
}
// An exception line this policy cannot read matters only if it could cancel an action it implements (or all of them).
pub fn exception_blocks_policy(line: &str) -> bool {
    let Some((_, tail)) = line.split_once("#@#+js(") else { return false };
    let first = tail.trim_end_matches(')').split(',').next().unwrap_or("").trim();
    first.is_empty() || matches!(first, "no-fetch-if" | "no-xhr-if" | "rmnt" | "remove-node-text" | "rmnt.js" | "remove-node-text.js" | "ra" | "remove-attr" | "remove-attr.js" | "ra.js" | "aopr" | "abort-on-property-read" | "aopw" | "abort-on-property-write" | "acs" | "abort-current-script" | "aopr.js" | "aopw.js" | "acs.js" | "abort-on-property-read.js" | "abort-on-property-write.js" | "abort-current-script.js" | "set" | "set-constant" | "set.js" | "set-constant.js" | "nostif" | "no-setTimeout-if" | "setTimeout-defuser" | "nostif.js" | "no-setTimeout-if.js" | "nosiif" | "no-setInterval-if" | "setInterval-defuser" | "nosiif.js" | "no-setInterval-if.js" | "aeld" | "addEventListener-defuser" | "prevent-addEventListener" | "aeld.js" | "addEventListener-defuser.js" | "prevent-addEventListener.js" | "aost" | "abort-on-stack-trace" | "aost.js" | "nowebrtc" | "nowebrtc.js" | "noeval" | "noeval.js" | "set-local-storage-item" | "set-session-storage-item" | "remove-cookie" | "cookie-remover" | "remove-cookie.js" | "cookie-remover.js" | "json-prune" | "json-prune.js" | "noeval-if" | "prevent-eval-if" | "noeval-if.js" | "prevent-fetch" | "prevent-xhr" | "norafif" | "no-requestAnimationFrame-if" | "trusted-set-cookie" | "trusted-prevent-fetch" | "trusted-prevent-xhr" | "nano-sib" | "nano-stb" | "nano-setInterval-booster" | "nano-setTimeout-booster" | "nobab" | "bab-defuser" | "bab-defuser.js" | "nobab.js" | "nofab" | "nofab.js" | "fuckadblock.js-3.2.0" | "popads-dummy" | "popads-dummy.js" | "popads.net" | "popads.net.js" | "set-cookie" | "rpnt" | "replace-node-text" | "rpnt.js" | "replace-node-text.js" | "href-sanitizer")
}
// Hosts named by a scriptlet line (exclusions with `~` are not hosts it applies to). An unreadable exception that names hosts only disables rules for those hosts and their subdomains/parents.
pub fn line_hosts(line: &str) -> Vec<String> {
    let domains = line.split("##+js(").next().unwrap_or("").split("#@#+js(").next().unwrap_or("");
    domains.split(',').filter(|h| !h.is_empty() && !h.starts_with('~')).map(|h| h.to_ascii_lowercase()).collect()
}
pub fn hosts_overlap(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| b.iter().any(|y| x == y || x.ends_with(&format!(".{y}")) || y.ends_with(&format!(".{x}")) || entity_covers(x, y) || entity_covers(y, x) || (x.ends_with(".*") && y.ends_with(".*") && (x.trim_end_matches(".*") == y.trim_end_matches(".*")))))
}
// The rules as the registered page script receives them: one array per rule [domains, action, needle, attr, selector, chain, exception 0/1]. The script is lexed in every document and
// frame, so its size is a per-page cost; this form is about half the size of the object form that `rules` returns (the page script rebuilds objects only on a host that has rules).
// uBO HTML filters (`host##^script:has-text(text)`) remove inline scripts from the page source before it is parsed. WebView2 cannot rewrite a document, but removing the matching inline script
// before it runs has the same effect, so a plain-text filter is read as `rmnt, script, text`. Quoted, escaped or comma-bearing patterns and other HTML filters are not converted.
// An exception (`host#@#^script:has-text(text)`) is converted the same way, so it still cancels the rule it names.
pub fn html_filter_to_rmnt(line: &str) -> Option<String> {
    let (exception, (domains, tail)) = match line.split_once("#@#^script:has-text(") { Some(p) => (true, p), None => (false, line.split_once("##^script:has-text(")?) };
    let pat = tail.strip_suffix(')')?;
    if domains.is_empty() || domains.contains('#') || pat.is_empty() || pat.bytes().any(|b| matches!(b, b'\'' | b'"' | b'\\')) || !valid_abort_needle(pat) { return None; }
    Some(format!("{domains}{}+js(rmnt, script, {pat})", if exception { "#@#" } else { "##" }))
}
// The other uBO HTML filters (`host##^<css selector>[:has-text(text)]`, e.g. `script[src*="html-load.com"]` or `script[data-cfasync]:has-text(/h=decodeURIComponent/)`) remove whole
// elements from the page source. The publisher keeps each one as a comment line `! raijin html: <filter>` (adblock-rust skips comments), the table reads it as action `rmel` (Selector =
// the CSS selector, Needle = the optional text) and the page script removes matching elements while the document is parsed (native-scriptlets.js). Procedural steps (`:upward`,
// `:min-text-length`, `template:content`), `responseheader()` and a refresh `<meta>` (acted on when inserted, too early to remove) are not supported and the filter is dropped.
pub const HTML_FILTER: &str = "! raijin html: ";
pub fn parse_html_filter(line: &str) -> Option<Rule> {
    let (exception, (domains, sel)) = match line.split_once("#@#^") { Some(p) => (true, p), None => (false, line.split_once("##^")?) };
    let hosts: Vec<_> = domains.split(',').collect();
    if domains.is_empty() || domains.len() > 60000 || hosts.len() > MAX_HOSTS || !hosts.iter().all(|h| !h.ends_with(">>") && domain_entry(h)) || (!exception && hosts.iter().all(|h| h.starts_with('~'))) { return None; }
    if sel.is_empty() || sel.len() > 512 || !sel.bytes().all(|b| (32..=126).contains(&b) && b != b'<') { return None; }
    let lower = sel.to_ascii_lowercase();
    if ["responseheader(", ":upward(", ":min-text-length(", ":content(", ":xpath(", ":remove", ":matches-", ":watch-attr", ":others", ":style(", ":spath(", ":if(", ":if-not(", "http-equiv"].iter().any(|m| lower.contains(m)) { return None; }
    let (css, needle) = match sel.rfind(":has-text(") {
        Some(at) => { let pat = sel[at + ":has-text(".len()..].strip_suffix(')')?; if pat.is_empty() || pat.len() > 512 { return None; } (&sel[..at], pat) } // printable (checked above); the page only matches it
        None => (sel, ""),
    };
    if css.is_empty() || css.contains(":has-text(") || css.bytes().any(|b| matches!(b, b'{' | b'}' | b'\\' | b'`' | b';')) || css.trim() != css { return None; }
    Some(Rule { domains: domains.to_string(), action: "rmel", needle: needle.to_string(), attr: String::new(), selector: css.to_string(), chain: String::new(), exception })
}
pub fn html_filter_marked(line: &str) -> Option<String> { parse_html_filter(line).map(|_| format!("{HTML_FILTER}{line}")) }
fn html_filter_lines(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(HTML_FILTER).filter(move |(at, _)| *at == 0 || text.as_bytes()[at - 1] == b'\n')
        .map(move |(at, _)| { let start = at + HTML_FILTER.len(); let end = text[start..].find('\n').map_or(text.len(), |i| start + i); text[start..end].trim() })
}
type RuleTuple = (String, &'static str, String, String, String, String, bool);
// The scriptlet lines of a rule text (`##+js(` and `#@#+js(`), found by searching the text for the one marker instead of testing all of its 165,000 lines (measured about 8 ms -> 2 ms).
fn scriptlet_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut last_start = usize::MAX;
    text.match_indices("+js(").filter_map(move |(at, _)| {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        if start == last_start { return None; } last_start = start;
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let line = text[start..end].trim();
        (line.contains("##+js(") || line.contains("#@#+js(")).then_some(line)
    })
}
fn collect_rules(text: &str) -> Option<Vec<RuleTuple>> {
    let mut result = Vec::new();
    for line in scriptlet_lines(text) {
        match parse_line(line) {
            Some(r) => result.push((r.domains, r.action, r.needle, r.attr, r.selector, r.chain, r.exception)),
            None if line.contains("#@#+js") && exception_blocks_policy(line) => return None,
            None => {}
        }
        if result.len() > MAX_RULES { return None; }
    }
    for line in html_filter_lines(text) {
        if let Some(r) = parse_html_filter(line) { result.push((r.domains, r.action, r.needle, r.attr, r.selector, r.chain, r.exception)); }
        if result.len() > MAX_RULES { return None; }
    }
    result.sort(); result.dedup();
    Some(result)
}
#[cfg(test)] pub fn rules(text: &str) -> String {
    let mut result = Vec::new();
    for line in scriptlet_lines(text) {
        match parse_line(line) {
            Some(r) => result.push((r.domains, r.action, r.needle, r.attr, r.selector, r.chain, r.exception)),
            None if line.contains("#@#+js") && exception_blocks_policy(line) => return "[]".into(),
            None => {}
        }
        if result.len() > MAX_RULES { return "[]".into(); }
    }
    result.sort(); result.dedup();
    format!("[{}]", result.iter().map(|(d, a, n, at, s, c, e)| format!("{{\"Domains\":{},\"Action\":{},\"Needle\":{},\"Attr\":{},\"Selector\":{},\"Chain\":{},\"Exception\":{}}}", quote(d), quote(a), quote(n), quote(at), quote(s), quote(c), e)).collect::<Vec<_>>().join(","))
}
// A host or an entity: `name.*` stands for that name under any public suffix (see `entity_covers`).
fn domain(s: &str) -> bool {
    let (body, entity) = match s.strip_suffix(".*") { Some(b) => (b, true), None => (s, false) };
    s.len() > 2 && s.len() <= 253 && (entity || s.contains('.')) && body.split('.').all(|p| !p.is_empty() && p.len() <= 63 && !p.starts_with('-') && !p.ends_with('-') && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}
const SECOND_LEVEL: [&str; 12] = ["co", "com", "org", "net", "gov", "edu", "ac", "or", "ne", "go", "gob", "nom"];
// `name.*` covers `name.com`, `www.name.co.uk` (one suffix label, or two when the first is a common second-level label) but not `name.evil.com`.
pub fn entity_covers(entity: &str, host: &str) -> bool {
    let Some(name) = entity.strip_suffix(".*") else { return false };
    let n = name.split('.').count(); let labels: Vec<&str> = host.split('.').collect();
    labels.len() > n && (0..labels.len() - n).any(|i| labels[i..i + n].join(".") == name && { let rest = labels.len() - (i + n); rest == 1 || (rest == 2 && SECOND_LEVEL.contains(&labels[i + n])) })
}
// The procedural filters the NATIVE runner does not handle (anything beyond a plain `:has-text()`, `:min-text-length()`, `:upward()` and a safe `:style()`), found in the list text and compiled for the
// bundled procedural engine: `(host list, "proc", compiled task object, raw selector, "", "", exception)`. An exception (`#@#`) carries only its raw selector. Lines that do not compile are left out.
fn collect_procedural(text: &str) -> Vec<RuleTuple> {
    let mut out: Vec<RuleTuple> = Vec::new();
    for line in text.lines() {
        let line = line.trim(); if line.len() < 6 || line.len() > 2048 || !line.contains(':') { continue; }
        let Some((at, delim)) = [("#@?#", true), ("#@#", true), ("#?#", false), ("##", false)].iter().find_map(|(d, exc)| line.find(d).map(|i| (i, (*d, *exc)))) else { continue };
        let (hosts, sel) = (&line[..at], &line[at + delim.0.len()..]);
        if hosts.is_empty() || hosts.len() > 8192 || hosts.split(',').count() > MAX_HOSTS || !hosts.bytes().all(|b| b.is_ascii_alphanumeric() || b".,~_-*".contains(&b)) || !proc_has_op(sel) { continue; }
        if proc_native_handles(sel) { continue; }
        if delim.1 { out.push((hosts.to_string(), "proc", String::new(), sel.to_string(), String::new(), String::new(), true)); }
        else if let Some(json) = compile_procedural(sel) { out.push((hosts.to_string(), "proc", json, sel.to_string(), String::new(), String::new(), false)); }
        if out.len() > MAX_RULES { break; }
    }
    out.sort(); out.dedup(); out
}
// True for the filters the native runner (native-procedural.js through the engine) already runs: a plain base selector, then only a plain-text `:has-text()`, `:min-text-length()` and `:upward()`,
// and at most one safe `:style()` at the end. Everything else goes to the bundled engine, so no filter is run by both.
// The engine library checks each rule again (`procedural_rules` in raijin-adblock) and drops what it does not know, so this must not promise more than it accepts: only ASCII text, at
// most four steps, and its own shorter list of style properties. A rule promised to it and dropped there would run nowhere.
fn proc_native_handles(sel: &str) -> bool {
    const STYLES: &[&str] = &["display", "visibility", "height", "min-height", "max-height", "width", "min-width", "max-width", "margin", "margin-top", "margin-right", "margin-bottom", "margin-left", "padding", "padding-top", "padding-right", "padding-bottom", "padding-left", "position", "top", "left", "right", "bottom", "opacity", "overflow", "overflow-x", "overflow-y", "z-index", "pointer-events", "float", "clear", "background", "background-color", "color", "border", "border-top", "border-bottom", "line-height"];
    let Some(segs) = proc_split(sel) else { return false };
    let n = segs.len();
    if !sel.is_ascii() || n > 5 || (n == 5 && !matches!(segs.last(), Some(ProcSeg::Op("style", _)))) { return false; }
    for (k, seg) in segs.iter().enumerate() {
        match seg {
            // a `*` added after a combinator (`div :has-text(x)`) is not in the text the engine library reads
            ProcSeg::Css(c) => { if k != 0 || !sel.starts_with(c.as_str()) { return false; } }
            ProcSeg::Op(op, arg) => { if k == 0 { return false; } match *op {
                "has-text" => { if arg.starts_with('/') || arg.len() > 128 || arg.contains(['(', ')', '\\', '"', '\'']) { return false; } }
                "min-text-length" | "upward" => {}
                "style" => { if k != n - 1 || arg.contains(['(', ')']) || proc_safe_style(arg).is_none_or(|s| !s.split(';').all(|d| d.split(':').next().is_some_and(|p| STYLES.contains(&p)))) { return false; } }
                _ => return false,
            } }
        }
    }
    true
}
// Every action name a rule can carry (the cache gives them back as `&'static str`); an unknown name makes a cached table unusable and it is rebuilt.
fn static_action(a: &str) -> Option<&'static str> {
    ["no-fetch-if", "no-xhr-if", "ra", "rmnt", "aopr", "aopw", "acs", "set", "nostif", "nosiif", "aeld", "aost", "noevalif", "setck", "nowebrtc", "noeval", "setls", "setss", "rmck", "rpnt", "hrefsan", "jprune",
     "nanosib", "nanostb", "nobab", "nofab", "popads", "tsetck", "tprevfetch", "tprevxhr", "norafif", "lib", "libcode", "proc", "rmel"].into_iter().find(|n| *n == a)
}
// A stamp of everything that decides how a rule line is read (the parser and the library), so a cached table never outlives a parser change.
pub fn parser_stamp() -> u64 { u64::from_str_radix(env!("RAIJIN_PARSER_STAMP"), 16).unwrap() } // build.rs hashes the sources
// --- Scriptlet policy delivery -----------------------------------------------------------------------------------------------------
// The registered page script is lexed in EVERY document and frame, so it must not grow with the rule count. It carries only a small Bloom filter of the hosts the rules name; the rules
// themselves stay in the shell (`Table`) and a page whose host may be listed fetches just its own host's rules through a same-origin request the shell answers locally.
type RuleRef<'a> = (&'a str, &'static str, &'a str, &'a str, &'a str, &'a str, bool);

// Five text fields share one allocation per list. Byte offsets are produced only by
// appending whole UTF-8 strings. The bounded rule input and cache fit in u32 offsets.
struct StoredRule {
    offsets: [u32; 6],
    action: &'static str,
    exception: bool,
}
#[derive(Default)]
struct RuleList {
    text: String,
    entries: Vec<StoredRule>,
}
impl RuleList {
    fn push(&mut self, (domains, action, needle, attribute, selector, call, exception): RuleRef<'_>) {
        let mut offsets = [0u32; 6];
        offsets[0] = self.text.len().try_into().expect("bounded rule text");
        for (field, end) in [domains, needle, attribute, selector, call].iter().zip(&mut offsets[1..]) {
            self.text.push_str(field);
            *end = self.text.len().try_into().expect("bounded rule text");
        }
        self.entries.push(StoredRule { offsets, action, exception });
    }

    fn from_rules(rules: Vec<RuleTuple>) -> Self {
        let mut list = Self { text: String::new(), entries: Vec::with_capacity(rules.len()) };
        for (d, a, n, at, s, c, e) in rules {
            list.push((&d, a, &n, &at, &s, &c, e));
        }
        list.finish()
    }

    fn finish(mut self) -> Self {
        self.text.shrink_to_fit();
        self
    }

    fn rule(&self, index: usize) -> RuleRef<'_> {
        let rule = &self.entries[index];
        let field = |i: usize| &self.text[rule.offsets[i] as usize..rule.offsets[i + 1] as usize];
        (field(0), rule.action, field(1), field(2), field(3), field(4), rule.exception)
    }

    fn iter(&self) -> impl Iterator<Item = RuleRef<'_>> {
        (0..self.len()).map(|i| self.rule(i))
    }
    fn len(&self) -> usize { self.entries.len() }
    fn is_empty(&self) -> bool { self.entries.is_empty() }
}

pub struct Table { rules: RuleList, rules_index: HostIndex, lib: RuleList, lib_index: HostIndex, proc: RuleList, proc_index: HostIndex, lib_cache: std::cell::RefCell<std::collections::HashMap<String, Option<String>>>, pub revision: String, gate_bits: usize, gate: String }
fn fnv1a(text: &str) -> u32 { let mut h: u32 = 0x811c_9dc5; for b in text.bytes() { h ^= u32::from(b); h = h.wrapping_mul(0x0100_0193); } h }
// Same matching as the page script's `applies`: a host, `~host` exclusions and `name.*` entities; the rule applies when no exclusion matches and (some listed host matches, or only exclusions are listed).
fn host_matches(host: &str, d: &str) -> bool { if d.ends_with(".*") { entity_covers(d, host) } else { host == d || (host.len() > d.len() && host.ends_with(d) && host.as_bytes()[host.len() - d.len() - 1] == b'.') } }
// Which rules can apply to a host without testing them all: rules by each plain host they name (the host or any parent domain is a key), plus the "loose" ones (an entity `name.*` or only
// exclusions), which are always candidates. A candidate is then confirmed with `rule_applies`. (Testing all 9,500 rules per lookup cost about 4 ms on the real lists.)
// Entries are (64-bit hash of a host or entity label, rule index) in sorted vectors, 12 bytes each, instead of a map of owned strings (about 100 bytes per entry; the table is held for the life of the
// window). A hash collision only adds a candidate, which `rule_applies` then rejects, so the answers are the same.
struct HostIndex { by_host: Vec<(u64, u32)>, by_entity: Vec<(u64, u32)>, by_anc: Vec<(u64, u32)>, by_anc_entity: Vec<(u64, u32)>, loose: Vec<u32> }
fn key64(text: &str) -> u64 { let mut h: u64 = 0xcbf2_9ce4_8422_2325; for b in text.bytes() { h ^= u64::from(b); h = h.wrapping_mul(0x0000_0100_0000_01b3); } h ^ (h >> 29) }
fn finish(mut v: Vec<(u64, u32)>) -> Vec<(u64, u32)> { v.sort_unstable(); v.dedup(); v.shrink_to_fit(); v }
fn matching(v: &[(u64, u32)], key: u64) -> impl Iterator<Item = u32> + '_ { let start = v.partition_point(|e| e.0 < key); v[start..].iter().take_while(move |e| e.0 == key).map(|e| e.1) }
impl HostIndex {
    fn build(rules: &RuleList) -> HostIndex {
        let (mut by_host, mut by_entity, mut by_anc, mut by_anc_entity): (Vec<(u64, u32)>, Vec<(u64, u32)>, Vec<(u64, u32)>, Vec<(u64, u32)>) = Default::default();
        let mut loose = Vec::new();
        for (i, r) in rules.iter().enumerate() {
            let i = i as u32; let (mut exact, mut entity) = (false, false);
            for d in r.0.split(',') {
                if d.is_empty() || d.starts_with('~') { continue; }
                // `host>>`: the rule also applies to a frame on the host itself (indexed like a plain entry) and to frames whose ancestors include it (the ancestor lists)
                let d = match d.strip_suffix(">>") {
                    Some(name) => {
                        if let Some(e) = name.strip_suffix(".*") { by_anc_entity.push((key64(e.split('.').next().unwrap_or(e)), i)); } else { by_anc.push((key64(name), i)); }
                        name
                    }
                    None => d,
                };
                if let Some(name) = d.strip_suffix(".*") { entity = true; by_entity.push((key64(name.split('.').next().unwrap_or(name)), i)); } else { exact = true; by_host.push((key64(d), i)); }
            }
            if !exact && !entity { loose.push(i); }
        }
        HostIndex { by_host: finish(by_host), by_entity: finish(by_entity), by_anc: finish(by_anc), by_anc_entity: finish(by_anc_entity), loose }
    }
    // The candidates for a frame on `host` whose ancestors are `ancestors`: those of the host itself plus the `>>` rules that name an ancestor.
    fn candidates_with(&self, host: &str, ancestors: &[String]) -> Vec<u32> {
        let mut out = self.candidates(host);
        if !ancestors.is_empty() && !(self.by_anc.is_empty() && self.by_anc_entity.is_empty()) {
            for a in ancestors {
                let mut s = a.as_str();
                loop { out.extend(matching(&self.by_anc, key64(s))); match s.find('.') { Some(p) => s = &s[p + 1..], None => break } }
                for label in a.split('.') { out.extend(matching(&self.by_anc_entity, key64(label))); }
            }
            out.sort_unstable(); out.dedup();
        }
        out
    }
    fn candidates(&self, host: &str) -> Vec<u32> {
        let mut out: Vec<u32> = self.loose.clone(); let mut s = host;
        loop { out.extend(matching(&self.by_host, key64(s))); match s.find('.') { Some(p) => s = &s[p + 1..], None => break } }
        // an entity `name.*` can only apply to a host that has the entity's first label somewhere in it
        for label in host.split('.') { out.extend(matching(&self.by_entity, key64(label))); }
        out.sort_unstable(); out.dedup(); out
    }
}
pub fn rule_applies(domains: &str, host: &str) -> bool { rule_applies_with(domains, host, &[]) }
// With the hostnames of the frame's ancestors: a `host>>` entry also matches when an ancestor is that host, and an exclusion that matches an ancestor cancels a rule that has such an entry.
pub fn rule_applies_with(domains: &str, host: &str, ancestors: &[String]) -> bool {
    if domains.is_empty() { return true; }
    let parts: Vec<&str> = domains.split(',').collect(); let mut included = parts.iter().all(|p| p.starts_with('~'));
    let has_anc = parts.iter().any(|p| p.ends_with(">>"));
    for part in parts {
        if let Some(d) = part.strip_prefix('~') { if host_matches(host, d) || (has_anc && ancestors.iter().any(|a| host_matches(a, d))) { return false; } }
        else if let Some(name) = part.strip_suffix(">>") { if host_matches(host, name) || ancestors.iter().any(|a| host_matches(a, name)) { included = true; } }
        else if host_matches(host, part) { included = true; }
    }
    included
}
impl Table {
    pub fn build(list_text: &str) -> Table {
        let proc = collect_procedural(list_text);
        let all = collect_rules(list_text).unwrap_or_default();
        let (lib, rules): (Vec<RuleTuple>, Vec<RuleTuple>) = all.into_iter().partition(|r| r.1 == "lib");
        // The revision identifies this rule set under this parser: the selected scriptlet lines plus the parser's version (building the full compact text for it cost about 13 ms).
        let revision = { let mut h = String::from(concat!("table-1:", env!("CARGO_PKG_VERSION"), "\n")); for line in scriptlet_lines(list_text) { h.push_str(line); h.push('\n'); } for r in &proc { h.push_str(&format!("{}|{}|{}\n", r.0, r.3, u8::from(r.6))); } crate::protection::sha256_hex(h.as_bytes()) };
        let mut keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for r in rules.iter().chain(lib.iter()) { for p in r.0.split(',') { if !p.is_empty() && !p.starts_with('~') { match p.strip_suffix(">>") { Some(name) => { keys.insert(name.to_string()); keys.insert(format!(">>{name}")); } None => { keys.insert(p.to_string()); } } } } }
        let (rules, lib, proc) = (RuleList::from_rules(rules), RuleList::from_rules(lib), RuleList::from_rules(proc));
        if keys.is_empty() { return Table { rules_index: HostIndex::build(&rules), lib_index: HostIndex::build(&lib), proc_index: HostIndex::build(&proc), rules, lib, proc, lib_cache: Default::default(), revision, gate_bits: 0, gate: String::new() }; }
        let m = ((keys.len() * 16).max(1024) + 5) / 6 * 6; let mut bits = vec![0u8; m / 6];
        for k in &keys { let (a, b) = (u64::from(fnv1a(k)), u64::from(fnv1a(&format!("{k}#")))); for i in 0..4u64 { let p = ((a + i * b) % m as u64) as usize; bits[p / 6] |= 1 << (p % 6); } }
        let gate: String = bits.iter().map(|v| char::from(48 + *v)).collect();
        Table { rules_index: HostIndex::build(&rules), lib_index: HostIndex::build(&lib), proc_index: HostIndex::build(&proc), rules, lib, proc, lib_cache: Default::default(), revision, gate_bits: m, gate }
    }
    fn compact<'a>(rules: impl Iterator<Item = RuleRef<'a>>) -> String {
        format!("[{}]", rules.map(|(d, a, n, at, s, c, e)| format!("[{},{},{},{},{},{},{}]", quote(d), quote(a), quote(n), quote(at), quote(s), quote(c), u8::from(e))).collect::<Vec<_>>().join(","))
    }
    // The compact rules of one host (`[]` when none); the page script turns each array into a rule object.
    #[cfg(test)] pub fn rules_for(&self, host: &str) -> String { self.rules_for_in(host, &[]) }
    // The rules of a frame on `host` whose ancestors are `ancestors` (hostnames, nearest first; empty for a top-level page).
    pub fn rules_for_in(&self, host: &str, ancestors: &[String]) -> String {
        // the native rules of the host, plus (when the host has library scriptlets) one `libcode` rule carrying the composed script the page compiles
        let code = self.lib_code(host, ancestors);
        let extra = code.as_deref().map(|code| ("", "libcode", code, "", "", "", false));
        let candidates = self.rules_index.candidates_with(host, ancestors);
        Self::compact(candidates.iter().map(|&i| self.rules.rule(i as usize)).filter(|r| rule_applies_with(r.0, host, ancestors)).take(4096).chain(extra))
    }
    // The composed library script of one host: its applicable calls minus those an exception cancels (same scriptlet and the same arguments, or an exception with none), each distinct call once.
    fn lib_code(&self, host: &str, ancestors: &[String]) -> Option<String> {
        if self.lib.is_empty() { return None; }
        let key = if ancestors.is_empty() { host.to_string() } else { format!("{host}|{}", ancestors.join(",")) };
        if let Some(hit) = self.lib_cache.borrow().get(&key) { return hit.clone(); }
        let mut applicable = self.lib_index.candidates_with(host, ancestors);
        applicable.retain(|&i| rule_applies_with(self.lib.rule(i as usize).0, host, ancestors));
        let applicable = || applicable.iter().map(|&i| self.lib.rule(i as usize));
        let exceptions: Vec<_> = applicable().filter(|r| r.6).map(|r| (r.5, r.2)).collect();
        let mut calls: Vec<(&str, Vec<String>)> = Vec::new(); let mut seen: std::collections::HashSet<(&str, &str)> = std::collections::HashSet::new();
        for r in applicable().filter(|r| !r.6) {
            if exceptions.iter().any(|&(call, args)| call == r.5 && (args.is_empty() || args == r.2)) || !seen.insert((r.5, r.2)) { continue; }
            calls.push((r.5, if r.2.is_empty() { Vec::new() } else { r.2.split('\u{1}').map(str::to_string).collect() }));
        }
        let code = (!calls.is_empty()).then(|| crate::scriptlet_library::library().compose(&calls));
        let mut cache = self.lib_cache.borrow_mut(); if cache.len() >= 64 { cache.clear(); } cache.insert(key, code.clone());
        code
    }
    pub fn is_empty(&self) -> bool { self.rules.is_empty() && self.lib.is_empty() }
    #[cfg(test)] pub fn rule_counts(&self) -> (usize, usize, usize) { (self.rules.len(), self.lib.len(), self.proc.len()) }
    // The rich procedural rules of a host as task objects for the bundled procedural engine: its applicable rules minus those a `#@#` exception with the same selector cancels (the exception's own
    // host list decides where it applies), each distinct rule once, at most 64.
    pub fn procedural_for(&self, host: &str) -> Vec<String> {
        if self.proc.is_empty() { return Vec::new(); }
        let mut applicable = self.proc_index.candidates(host);
        applicable.retain(|&i| rule_applies(self.proc.rule(i as usize).0, host));
        let applicable = || applicable.iter().map(|&i| self.proc.rule(i as usize));
        let excepted: std::collections::HashSet<&str> = applicable().filter(|r| r.6).map(|r| r.3).collect();
        let mut out: Vec<String> = Vec::new();
        for r in applicable().filter(|r| !r.6 && !excepted.contains(r.3)) { if !out.iter().any(|s| s == r.2) { out.push(r.2.to_string()); } if out.len() >= 64 { break; } }
        out
    }
    // The parsed table as text, so a start with unchanged rules and an unchanged parser skips parsing the 9,500 scriptlet lines: header, revision, the Bloom gate, then the native and the
    // library rules, one per line with tab-separated fields (the fields are printable ASCII, the library joins its arguments with U+0001, so nothing needs escaping).
    pub fn to_cache(&self) -> String {
        let mut out = format!("{}\n{}\n{}\n", self.revision, self.gate_bits, self.gate);
        for (tag, list) in [("R", &self.rules), ("L", &self.lib), ("P", &self.proc)] {
            out.push_str(&format!("{tag} {}\n", list.len()));
            for r in list.iter() { out.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\t{}\n", r.0, r.1, r.2, r.3, r.4, r.5, u8::from(r.6))); }
        }
        out
    }
    pub fn from_cache(text: &str) -> Option<Table> {
        let mut lines = text.split('\n');
        let revision = lines.next()?.to_string(); let gate_bits: usize = lines.next()?.parse().ok()?; let gate = lines.next()?.to_string();
        let mut lists = Vec::new();
        for tag in ["R", "L", "P"] {
            let count: usize = lines.next()?.strip_prefix(tag)?.trim().parse().ok()?; if count > MAX_RULES { return None; }
            let mut list = RuleList { text: String::new(), entries: Vec::with_capacity(count) };
            for _ in 0..count {
                let mut f = lines.next()?.split('\t'); let mut next = || f.next();
                let rule = (next()?, static_action(next()?)?, next()?, next()?, next()?, next()?, next()? == "1"); if next().is_some() { return None; }
                list.push(rule);
            }
            lists.push(list.finish());
        }
        let proc = lists.pop()?; let lib = lists.pop()?; let rules = lists.pop()?;
        Some(Table { rules_index: HostIndex::build(&rules), lib_index: HostIndex::build(&lib), proc_index: HostIndex::build(&proc), rules, lib, proc, lib_cache: Default::default(), revision, gate_bits, gate })
    }
}
// The registered script: the page script plus the Bloom gate. No rule text.
pub fn loader(table: &Table) -> String {
    if table.is_empty() { return format!("({})(\"raijin-scriptlets-native\",\"{}\",[],[],false,\"\");", compact_script(), table.revision); }
    format!("({})(\"raijin-scriptlets-native\",\"{}\",null,[],false,{{m:{},b:{}}});", compact_script(), table.revision, table.gate_bits, quote_single(&table.gate))
}
// Kept for tests and tools: the loader for list text.
#[cfg(test)] pub fn scriptlets(list_text: &str) -> String { loader(&Table::build(list_text)) }
pub fn cosmetics(url: &str, selectors: &str, generic: &str, procedural: &str) -> String {
    let url = quote(url);
    let run_generic = if generic == "[]" { String::new() } else { format!("({GENERIC})(\"raijin-generic-native\",{url},{generic});") };
    let run_generic = if procedural == "[]" { run_generic } else { format!("{run_generic}({PROCEDURAL})(\"raijin-procedural-native\",{url},{procedural});") };
    // the task objects (the rules the native runner leaves alone; it ignores them) run in the bundled engine, whose CSS goes in through a constructed stylesheet (allowed under a strict page CSP)
    let run_generic = if !procedural.contains("\"tasks\"") { run_generic } else {
        format!("{run_generic}((url,rules)=>{{if(location.origin!==new URL(url).origin)return;const k='raijin-procedural-ubo';const prev=window[k];if(prev&&prev.reset)try{{prev.reset();}}catch{{}}const css={{insert(text){{try{{const s=new CSSStyleSheet();s.replaceSync(text);document.adoptedStyleSheets=[...document.adoptedStyleSheets,s];}}catch{{}}}}}};try{{const API=({PROCEDURAL_ENGINE})(css);const api=new API();window[k]=api;api.addProcedurals(rules.filter(r=>!Array.isArray(r)));}}catch{{}}}})({url},{procedural});")
    };
    format!("((url,selectors)=>{{if(location.origin!==new URL(url).origin)return;const k='raijin-native-sheet';let s=document.getElementById('raijin-native-cosmetic');try{{if(window[k])document.adoptedStyleSheets=document.adoptedStyleSheets.filter(x=>x!==window[k]);}}catch{{}}if(!selectors.length){{s?.remove();return;}}if(!s){{s=document.createElement('style');s.id='raijin-native-cosmetic';(document.head||document.documentElement).appendChild(s);}}const css=selectors.map(x=>x+' {{ display: none !important; }}').join('\\n');s.textContent=css;if(s.sheet===null)try{{const c=window[k]||=new CSSStyleSheet();c.replaceSync(css);document.adoptedStyleSheets=[...document.adoptedStyleSheets,c];}}catch{{}}}})({url},{selectors});if(location.origin===new URL({url}).origin){{window['raijin-generic-native']?.stop();window['raijin-procedural-native']?.stop();{run_generic}}}")
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] #[ignore] fn report_valid_rule_count_on_real_lists() {
        let dir = std::env::var("RAIJIN_LISTS").unwrap(); let mut all = String::new();
        for e in std::fs::read_dir(dir).unwrap() { all.push_str(&std::fs::read_to_string(e.unwrap().path()).unwrap()); all.push_str("\n"); }
        let mut by = std::collections::BTreeMap::new(); let mut n = 0;
        for l in all.lines().map(str::trim).filter(|l| l.contains("##+js") || l.contains("#@#+js")) { if let Some(r) = parse_native(l) { *by.entry(r.action).or_insert(0) += 1; n += 1; } }
        let (mut global_bad, mut host_bad) = (Vec::new(), 0);
        for l in all.lines().map(str::trim).filter(|l| l.contains("#@#+js")) { if parse_native(l).is_none() && exception_blocks_policy(l) { if line_hosts(l).is_empty() { global_bad.push(l.to_string()); } else { host_bad += 1; } } }
        println!("UNREADABLE_GLOBAL_EXCEPTIONS {global_bad:?} host_scoped_unreadable={host_bad}");
        let kept: String = all.lines().map(str::trim).filter(|l| !(l.contains("#@#+js") && parse_native(l).is_none())).map(|l| format!("{l}
")).collect();
        let json = rules(&kept);
        println!("VALID {n} {by:?} table_bytes={} empty={}", json.len(), json == "[]");
    }
    #[test] fn the_table_serves_only_the_rules_of_one_host() {
        let table = Table::build("a.test,b.test##+js(nostif, x)\nsite.*##+js(set, cfg, true)\na.test,~skip.a.test##+js(nosiif, y)\nc.test#@#+js(nostif, x)\nplain.test##+js(rmnt, script, nowprocket, excludes, self.__next)\n");
        let host = |h: &str| -> Vec<String> { let json = table.rules_for(h); json.matches("[\"").map(|_| String::new()).collect() };
        assert_eq!(host("a.test").len(), 2, "{}", table.rules_for("a.test")); // nostif on a.test plus the exclusion-only rule
        assert!(table.rules_for("www.site.co.uk").contains("\"set\"") && table.rules_for("site.com").contains("\"set\"") && !table.rules_for("site.evil.com").contains("\"set\""));
        assert!(table.rules_for("skip.a.test").contains("nostif") && !table.rules_for("skip.a.test").contains("nosiif") && table.rules_for("a.test").contains("nosiif"));
        assert!(table.rules_for("plain.test").contains("self.__next") && table.rules_for("nowhere.test") == "[]");
        assert_eq!(table.rules_for("c.test").matches("[\"c.test\"").count(), 1, "exceptions travel with the rules of their host");
        let s = loader(&table); assert!(s.contains("null,[],false,{m:") && !s.contains("nowprocket") && s.len() < 60_000, "{}", s.len());
        assert!(loader(&Table::build("")).contains("[],[],false"));
    }
    #[test] fn defusers_cookies_and_eval_take_the_wider_list_forms() {
        assert_eq!(parse_native("a.test##+js(set, cfg, {})").unwrap().needle, "emptyObj");
        assert_eq!(parse_native("a.test##+js(set, cfg, [])").unwrap().needle, "emptyArr");
        assert_eq!(parse_native("a.test##+js(set, cfg, 240)").unwrap().needle, "240");
        let t = parse_native("a.test##+js(nostif, , 101-250)").unwrap(); assert_eq!((t.needle.as_str(), t.attr.as_str()), ("", "101-250"));
        assert!(parse_native("a.test##+js(nostif, /adblock/i)").is_some() && parse_native("a.test##+js(nosiif, visibility, 1000)").is_some());
        let l = parse_native("a.test##+js(aeld, , _0x)").unwrap(); assert_eq!((l.attr.as_str(), l.needle.as_str()), ("", "_0x"));
        assert!(parse_native("a.test##+js(aeld, beforeunload, /[Ww]orker/)").is_some());
        assert_eq!(parse_native("a.test##+js(noeval-if, tigervip2)").unwrap().action, "noevalif");
        assert!(parse_native("a.test##+js(noeval-if, /x+y/)").is_some() && parse_native("a.test##+js(noeval-if)").is_none());
        let c = parse_native("a.test##+js(set-cookie, popunder_stop, 1)").unwrap(); assert_eq!((c.action, c.chain.as_str(), c.needle.as_str()), ("setck", "popunder_stop", "1"));
        assert!(parse_native("a.test##+js(set-cookie, k, <b>)").is_none() && parse_native("a.test##+js(set-cookie, bad name, 1)").is_none());
        assert_eq!(parse_native("a.test##+js(set-local-storage-item, adf_plays, 2)").unwrap().needle, "2");
        assert!(exception_blocks_policy("a.test#@#+js(noeval-if, x)") && exception_blocks_policy("a.test#@#+js(set-cookie, k, 1)"));
    }
    #[test] fn plain_html_script_filters_become_node_removal() {
        assert_eq!(html_filter_to_rmnt("a.test,b.test##^script:has-text(adserverDomain)").unwrap(), "a.test,b.test##+js(rmnt, script, adserverDomain)");
        assert!(parse_native(&html_filter_to_rmnt("a.test##^script:has-text(AaDetector)").unwrap()).is_some());
        for bad in ["a.test##^script:has-text('shift')", "a.test##^script:has-text(x, y)", "a.test##^script[data-cfasync]:has-text(x)", "##^script:has-text(x)", "a.test##^meta[http-equiv=\"refresh\"]", "a.test##^script:has-text()"] { assert!(html_filter_to_rmnt(bad).is_none(), "{bad}"); }
        assert_eq!(html_filter_to_rmnt("e.test#@#^script:has-text((window);)").unwrap(), "e.test#@#+js(rmnt, script, (window);)");
    }
    #[test] fn other_html_filters_become_element_removal_rules() {
        let r = parse_html_filter(r#"a.test,site.*##^script[src*="html-load.com"]"#).unwrap();
        assert_eq!((r.action, r.selector.as_str(), r.needle.as_str(), r.exception), ("rmel", r#"script[src*="html-load.com"]"#, "", false));
        let r = parse_html_filter("a.test##^script[data-cfasync]:has-text(/h=decodeURIComponent|popundersPerIP/)").unwrap();
        assert_eq!((r.selector.as_str(), r.needle.as_str()), ("script[data-cfasync]", "/h=decodeURIComponent|popundersPerIP/"));
        let r = parse_html_filter(r#"a.test##^script:is([src$="/app.js"],[src$="/core.js"])"#).unwrap(); assert_eq!(r.selector, r#"script:is([src$="/app.js"],[src$="/core.js"])"#);
        assert!(parse_html_filter(r"e.test#@#^script:has-text(,window\);)").unwrap().exception);
        assert_eq!(parse_html_filter("a.test##^script:has-text(()=>eval)").unwrap().needle, "()=>eval");
        for bad in [r#"a.test##^meta[http-equiv="refresh"]"#, "a.test##^responseheader(location)", "a.test##^html > head > script:has-text(x):upward(1) > script", "a.test##^template:content(script)",
                    "a.test##^script:min-text-length(50000)", "##^script#ad", "~a.test##^script#ad", "a.test>>##^script#ad", "a.test##^script{x}", "a.test##^", "a.test##^script:has-text(a):has-text(b)", "a.test##^<b>", "a.test##^script:has-text()"] {
            assert!(parse_html_filter(bad).is_none(), "{bad}");
        }
        let text = format!("[Adblock Plus]\n{HTML_FILTER}a.test##^script#adsinit\n{HTML_FILTER}a.test,~b.a.test##^script[onload*=\"error-report.com\"]\nx.test##+js(nostif, y)\n");
        let all = collect_rules(&text).unwrap();
        assert_eq!(all.iter().filter(|r| r.1 == "rmel").count(), 2);
        let t = Table::build(&text); assert!(t.rules_for("a.test").contains("rmel") && !t.rules_for("c.test").contains("rmel"));
        let cached = Table::from_cache(&t.to_cache()).unwrap(); assert!(cached.rules_for("a.test").contains("adsinit"));
    }
    #[test] fn entity_domains_are_read_and_matched() {
        assert!(parse_native("123link.*##+js(set, blurred, false)").is_some() && parse_native("a.test,123link.*##+js(nostif, ads)").is_some());
        assert!(parse_native("*.*##+js(nostif, ads)").is_none() && parse_native("##+js(nostif, ads)").is_none());
        assert!(entity_covers("foo.*", "foo.com") && entity_covers("foo.*", "www.foo.co.uk") && entity_covers("foo.bar.*", "x.foo.bar.org"));
        assert!(!entity_covers("foo.*", "foo.evil.com") && !entity_covers("foo.*", "evilfoo.com") && !entity_covers("foo.*", "foo") && !entity_covers("foo.*", "foo.com.evil.org") && !entity_covers("foo.com", "foo.com"));
        assert!(hosts_overlap(&["foo.*".to_string()], &["www.foo.co.uk".to_string()]) && hosts_overlap(&["foo.com".to_string()], &["foo.*".to_string()]) && !hosts_overlap(&["foo.*".to_string()], &["bar.com".to_string()]));
    }
    #[test] fn node_text_removal_takes_excludes_and_condition() {
        let r = parse_native("a.test##+js(rmnt, script, nowprocket, excludes, self.__next)").unwrap();
        assert_eq!((r.action, r.attr.as_str(), r.needle.as_str(), r.selector.as_str(), r.chain.as_str()), ("rmnt", "script", "nowprocket", "self.__next", ""));
        let r = parse_native("a.test##+js(rmnt, script, /adbl/i, condition, wbads)").unwrap(); assert_eq!((r.needle.as_str(), r.chain.as_str(), r.selector.as_str()), ("/adbl/i", "wbads", ""));
        assert!(parse_native("a.test##+js(rmnt, script, x, excludes)").is_none() && parse_native("a.test##+js(rmnt, script, x, bogus, y)").is_none() && parse_native("a.test##+js(rmnt, script, x, excludes, y, excludes, z)").is_none());
        assert!(parse_native("a.test##+js(rmnt, script, nowprocket)").is_some());
    }
    #[test] fn node_text_href_and_json_wildcards_are_bounded() {
        assert!(parse_native("a.test##+js(rpnt, script, useAdBlockDefend: true, useAdBlockDefend: false)").is_some());
        let r = parse_native("a.test##+js(rpnt, script, \"adBlockWallEnabled\":true, \"adBlockWallEnabled\":false)").unwrap();
        assert_eq!((r.needle.as_str(), r.selector.as_str()), ("\"adBlockWallEnabled\":true", "\"adBlockWallEnabled\":false"));
        let r = parse_native("a.test##+js(rpnt, script, adsEnabled:true, adsEnabled:false, condition, adsConfig)").unwrap(); assert_eq!(r.chain, "adsConfig");
        assert!(parse_native("a.test##+js(rpnt, script, /x+/g, y)").is_none(), "regex patterns are not supported");
        assert!(parse_native("a.test##+js(rpnt, script, a, alert(1))").is_none() && parse_native("a.test##+js(rpnt, script, a, b;c)").is_none() && parse_native("a.test##+js(rpnt, script, a, b, sedCount, 2)").is_none());
        let h = parse_native("a.test##+js(href-sanitizer, a[href^=\"https://go.example/?url=http\"], ?url)").unwrap(); assert_eq!((h.action, h.needle.as_str()), ("hrefsan", "?url"));
        assert_eq!(parse_native("a.test##+js(href-sanitizer, a[href*=\"/visit/\"][title^=\"https://\"], [title])").unwrap().needle, "[title]");
        assert!(parse_native("a.test##+js(href-sanitizer, a, javascript)").is_none() && parse_native("a.test##+js(href-sanitizer, a<b, ?url)").is_none());
        assert!(parse_native("a.test##+js(json-prune, entries.[-].command.isAd)").is_some() && parse_native("a.test##+js(json-prune, require.0.3.[].x.y, a.b)").is_some() && parse_line("a.test##+js(json-prune-fetch-response, a.*.b)").is_some_and(|r| r.action == "lib"));
        assert!(parse_native("a.test##+js(json-prune, a.__proto__.b)").is_none() && parse_native("a.test##+js(json-prune, a.[x].b)").is_none());
    }
    #[test] fn timer_booster_and_bait_defuser_rules_are_bounded() {
        let b = parse_native("a.test##+js(nano-sib)").unwrap(); assert_eq!((b.action, b.needle.as_str(), b.attr.as_str(), b.selector.as_str()), ("nanosib", "", "", ""));
        let b = parse_native("a.test##+js(nano-stb, tick, 2000, 0.1)").unwrap(); assert_eq!((b.action, b.needle.as_str(), b.attr.as_str(), b.selector.as_str()), ("nanostb", "tick", "2000", "0.1"));
        assert!(parse_native("a.test##+js(nano-stb, , 10000)").is_some() && parse_native("a.test##+js(nano-sib, /sec.*/, *)").is_some());
        assert!(parse_native("a.test##+js(nano-sib, x, 1000, 0.001)").is_some() && parse_native("a.test##+js(nano-sib, x, 1000, 99)").is_none());
        assert!(parse_native("a.test##+js(nano-sib, x, abc)").is_none() && parse_native("a.test##+js(nano-sib, x, 1, 1, 1)").is_none());
        assert_eq!(parse_native("a.test##+js(nobab)").unwrap().action, "nobab");
        assert_eq!(parse_native("a.test##+js(nofab)").unwrap().action, "nofab");
        assert_eq!(parse_native("a.test##+js(popads-dummy)").unwrap().action, "popads");
        assert_eq!(parse_native("a.test##+js(popads.net)").unwrap().action, "popads");
        assert!(parse_native("a.test##+js(nobab, x)").is_none());
    }
    #[test] fn ubol_scriptlet_forms_that_were_refused_are_accepted_in_bounded_form() {
        assert_eq!(parse_native("a.test##+js(set-constant, gnt.x.uam, undefined, runAt, interactive)").unwrap().action, "set");
        assert!(parse_native("a.test##+js(set-constant, x.y, undefined, runAt, someday)").is_none() && parse_native("a.test##+js(set-constant, x.y, undefined, extra)").is_none());
        let r = parse_native("a.test##+js(set-local-storage-item, /_fa_YWI=$/, $remove$)").unwrap(); assert_eq!((r.action, r.chain.as_str(), r.needle.as_str()), ("setls", "/_fa_YWI=$/", "$remove$"));
        assert!(parse_native("a.test##+js(set-local-storage-item, /_fa_YWI=$/, accept)").is_none(), "a regex key only removes");
        assert!(parse_native("a.test##+js(set-session-storage-item, /k/, $remove$)").is_some());
        assert_eq!(parse_native("a.test##+js(nano-setInterval-booster, show, 1000, 0.001)").unwrap().selector, "0.001");
        assert!(parse_native("a.test##+js(nano-sib, x, 1000, 51)").is_none());
        assert_eq!(parse_native("a.test##+js(addEventListener-defuser, /^(?:click|mousedown)$/, bypass)").unwrap().attr, "/^(?:click|mousedown)$/");
        assert_eq!(parse_native("a.test##+js(abort-current-script, Math.random, /parseInt|localStorage/)").unwrap().needle, "/parseInt|localStorage/");
        assert_eq!(parse_native("a.test##+js(remove-attr, onerror, script[onerror], asap, quitAfter, 10)").unwrap().action, "ra");
    }
    #[test] fn library_scriptlets_are_read_composed_per_host_and_cancelled_by_exceptions() {
        let r = parse_line("a.test##+js(set-attr, #x, data-k, 1)").unwrap(); assert_eq!((r.action, r.chain.as_str(), r.selector.as_str(), r.needle.as_str()), ("lib", "set-attr.js", "", "#x\u{1}data-k\u{1}1"));
        assert_eq!(parse_line("a.test##+js(trusted-replace-argument, Math.floor, 0, 7)").unwrap().selector, "T");
        assert!(line_requires_trust("a.test##+js(trusted-replace-argument, Math.floor, 0, 7)") && !line_requires_trust("a.test##+js(set-attr, #x, k, 1)") && !line_requires_trust("a.test##+js(acs, a, b)"));
        assert_eq!(parse_line("a.test##+js(acs, document.write)").unwrap().action, "aopr".replace("aopr", "acs"), "a name the native parser implements stays native");
        assert!(parse_line("a.test##+js(nowoif)").is_none() && parse_line("a.test##+js(safe-self.fn)").is_none() && parse_line("a.test##+js(no-such)").is_none());
        let text = "a.test##+js(set-attr, #zq1x, data-k, v1)\nb.test##+js(set-attr, #zq1y, data-k, v2)\na.test#@#+js(set-attr, #zq1z, data-k, v3)\nc.test##+js(set-attr, #zq1x, data-k, v1)\nc.test#@#+js(set-attr, #zq1x, data-k, v1)\nd.test##+js(set-attr, #zq1x, data-k, v1)\nd.test#@#+js(set-attr)\n";
        let t = Table::build(text);
        let a = t.rules_for("a.test");
        for (needle, want) in [("libcode", true), ("function setAttr(", true), ("zq1x", true), ("zq1y", false)] { assert_eq!(a.contains(needle), want, "{needle}: {}", a.len()); }
        let b = t.rules_for("b.test"); assert!(b.contains("zq1y") && !b.contains("zq1x"));
        let c = t.rules_for("c.test"); assert!(!c.contains("zq1x"), "an exception with the same arguments cancels the call");
        let d = t.rules_for("d.test"); assert!(!d.contains("zq1x"), "an exception with no arguments cancels every call of that scriptlet on the host");
        assert!(parse_line("##+js(set-attr, #g, k, v)").is_none(), "a scriptlet with no host at all is refused, as before");
        let t2 = Table::build("a.test##+js(set-attr, #zq1x, data-k, v1)\n"); assert_ne!(t.revision, t2.revision, "the revision covers library rules");
        assert!(Table::build("").rules_for("a.test").trim() == "[]");
    }
    #[test] fn a_cached_table_answers_like_the_built_one_and_refuses_damage() {
        let text = "a.test,b.test##+js(set-attr, #zq1x, data-k, v1)\ny.example##+js(aopr, adsBlocked)\nx.*##+js(acs, Math.random, y)\n~c.test,d.test#@#+js(set-attr)\nc.test##+js(json-edit, ..a)\n";
        let built = Table::build(text); let cached = Table::from_cache(&built.to_cache()).unwrap();
        assert_eq!(built.revision, cached.revision);
        for host in ["a.test", "www.a.test", "b.test", "c.test", "d.test", "x.com", "x.co.uk", "other.test"] { assert_eq!(built.rules_for(host), cached.rules_for(host), "{host}"); }
        let damaged = built.to_cache().replace("\taopr\t", "\tnot-an-action\t");
        assert!(Table::from_cache(&damaged).is_none() && Table::from_cache("garbage").is_none() && Table::from_cache(&built.to_cache()[..40]).is_none());
        assert!(Table::from_cache(&Table::build("").to_cache()).unwrap().is_empty());
    }
    #[test] fn the_page_script_is_sent_without_whole_line_comments_and_indentation() {
        let c = compact_script();
        assert!(c.len() < SCRIPTLETS.len() * 9 / 10 && c.lines().all(|l| !l.starts_with("//") && !l.starts_with(' ') && !l.starts_with('\t')));
        assert!(c.contains("function needleMatches") && c.contains("libcode") && c.trim_end().ends_with("})"));
        assert!(loader(&Table::build("a.test##+js(aopr, x)\n")).contains(&c[..60]));
    }
    #[test] fn the_bundled_procedural_engine_is_sent_only_when_task_objects_exist() {
        let native = "[[[\"css-selector\",\".x\"],[\"has-text\",\"Ad\"]]]";
        let rich = "[{\"selector\":\".x\",\"tasks\":[[\"others\",\"\"]]}]";
        assert!(!cosmetics("https://a.test/", "[]", "[]", native).contains("ProceduralFiltererAPI") && !cosmetics("https://a.test/", "[]", "[]", "[]").contains("raijin-procedural-ubo"));
        let s = cosmetics("https://a.test/", "[]", "[]", rich); assert!(s.contains("class") && s.contains("uBOL_cssProceduralAPI") && s.contains("raijin-procedural-ubo") && s.contains(rich));
    }
    #[test] fn rich_procedural_rules_are_compiled_per_host_and_the_native_ones_are_left_alone() {
        let text = "a.test#?#div:matches-css(z-index: /^2147483/)\na.test#?#.n:has-text(Ad)\na.test##.s:style(opacity: 0)\nb.test#?#div:others()\nc.test,d.test#?#.x:has-text(/re/i):remove()\nd.test#@?#.x:has-text(/re/i):remove()\na.test#?#div:has-text(Ad):matches-attr(data-k=v)\n";
        let t = Table::build(text);
        let a = t.procedural_for("a.test"); assert_eq!(a.len(), 2, "{a:?}"); assert!(a.iter().any(|x| x.contains("\"^2147483\"")) && a.iter().any(|x| x.contains("matches-attr")), "{a:?}");
        assert!(!a.iter().any(|x| x.contains(".n") || x.contains(".s")), "the native runner keeps the plain has-text and style rules");
        assert_eq!(t.procedural_for("b.test").len(), 1); assert!(t.procedural_for("other.test").is_empty());
        assert_eq!(t.procedural_for("c.test").len(), 1, "an exception for d.test does not cancel the rule on c.test"); assert!(t.procedural_for("d.test").is_empty(), "the exception cancels the same selector on its own host");
        let again = Table::from_cache(&t.to_cache()).unwrap(); assert_eq!(again.procedural_for("a.test"), a); assert_eq!(again.revision, t.revision);
        assert_ne!(Table::build("a.test#?#div:others()\n").revision, Table::build("a.test#?#div:xpath(//p)\n").revision, "the revision covers procedural rules");
    }
    #[test] fn trusted_and_small_rules_are_bounded() {
        let c = parse_native("a.test##+js(trusted-set-cookie, _sharedid, , 0, , domain, .a.test)").unwrap(); assert_eq!((c.action, c.chain.as_str(), c.needle.as_str(), c.attr.as_str(), c.selector.as_str()), ("tsetck", "_sharedid", "", "0", ".a.test"));
        assert!(parse_native("a.test##+js(trusted-set-cookie, DEVICEFP, 00000000000, , , domain, .a.test)").is_some() && parse_native("a.test##+js(trusted-set-cookie, k, v, 1day)").is_some());
        assert!(parse_native("a.test##+js(trusted-set-cookie, k, v;x)").is_none() && parse_native("a.test##+js(trusted-set-cookie, k, v, 0, /deep)").is_none());
        assert!(parse_native("a.test##+js(trusted-set-cookie, k, v, 0, , domain, ..bad)").is_none() && parse_native("a.test##+js(trusted-set-cookie, k, v, 0, , path, x)").is_none());
        let f = parse_native("a.test##+js(trusted-prevent-fetch, v.fwmrm.net/ad/g/, <VAST version=\"3.0\"></VAST>)").unwrap(); assert_eq!((f.action, f.needle.as_str(), f.attr.as_str()), ("tprevfetch", "v.fwmrm.net/ad/g/", "<VAST version=\"3.0\"></VAST>"));
        assert_eq!(parse_native("a.test##+js(trusted-prevent-xhr, x.test, <a></a>)").unwrap().action, "tprevxhr");
        assert!(parse_native("a.test##+js(trusted-prevent-xhr, x.test, <script>x</script>)").is_none() && parse_native("a.test##+js(trusted-prevent-fetch, x.test, plain)").is_none());
        assert!(parse_native("a.test##+js(trusted-prevent-fetch, x.test, length:20000, {\"h\":1})").is_none());
        assert_eq!(parse_native("a.test##+js(prevent-xhr, /api/1.1/flow/viewer.json)").unwrap().action, "no-xhr-if");
        assert_eq!(parse_native("a.test##+js(norafif, exoframe)").unwrap().action, "norafif");
        assert!(parse_native("a.test##+js(trusted-rpnt, script, a, b)").is_none() && parse_native("a.test##+js(trusted-set, x.y, 1)").is_none());
    }
    #[test] fn transport_json_pruning_preserves_scope_and_exceptions() {
        for transport in ["fetch", "xhr"] {
            let name = format!("json-prune-{transport}-response");
            let filter = format!("a.test##+js({name}, ad, , propsToMatch, /api/ads)");
            let exception = format!("a.test#@#+js({name}, ad, , propsToMatch, /api/ads)");
            let rule = parse_line(&filter).unwrap();
            assert_eq!(rule.action, "lib");
            assert_eq!(rule.chain, format!("{name}.js"));
            assert_eq!(rule.needle.split('\u{1}').collect::<Vec<_>>(), ["ad", "", "propsToMatch", "/api/ads"]);
            assert!(!exception_blocks_policy(&exception));
            assert!(Table::build(&filter).rules_for("a.test").contains("/api/ads"));
            assert_eq!(Table::build(&format!("{filter}\n{exception}")).rules_for("a.test"), "[]");
        }
    }
    #[test] fn stack_storage_cookie_and_json_rules_are_bounded() {
        let a = parse_native("a.test##+js(aost, Math, inlineScript)").unwrap(); assert_eq!((a.action, a.chain.as_str(), a.needle.as_str()), ("aost", "Math", "inlineScript"));
        assert!(parse_native("a.test##+js(aost, HTMLElement.prototype.insertBefore, /[A-Z] .+chunks\\/\\d{4}\\./)").is_some());
        assert!(parse_native("a.test##+js(aost, Math)").is_none() && parse_native("a.test##+js(aost, __proto__.x, y)").is_none());
        assert_eq!(parse_native("a.test##+js(nowebrtc)").unwrap().action, "nowebrtc");
        assert_eq!(parse_native("a.test##+js(noeval)").unwrap().action, "noeval");
        assert!(parse_native("a.test##+js(nowebrtc, x)").is_none());
        let s = parse_native("a.test##+js(set-local-storage-item, consent, accept)").unwrap(); assert_eq!((s.action, s.chain.as_str(), s.needle.as_str()), ("setls", "consent", "accept"));
        assert_eq!(parse_native("a.test##+js(set-session-storage-item, k, $remove$)").unwrap().action, "setss");
        assert!(parse_native("a.test##+js(set-local-storage-item, k, <script>)").is_none() && parse_native("a.test##+js(set-local-storage-item, bad key, 1)").is_none());
        assert_eq!(parse_native("a.test##+js(remove-cookie, sessionid)").unwrap().needle, "sessionid");
        assert!(parse_native("a.test##+js(cookie-remover, /^ad_\\d+$/)").is_some() && parse_native("a.test##+js(remove-cookie, a;b)").is_none());
        let j = parse_native("a.test##+js(json-prune, playerResponse.adPlacements playerAds, adSlots)").unwrap(); assert_eq!((j.action, j.needle.as_str(), j.attr.as_str()), ("jprune", "playerResponse.adPlacements playerAds", "adSlots"));
        assert!(parse_native("a.test##+js(json-prune, a, b, stack)").is_none());
        assert!(exception_blocks_policy("a.test#@#+js(json-prune)") && exception_blocks_policy("a.test#@#+js(remove-cookie, x)"));
    }
    #[test] fn timer_and_listener_defusers_are_bounded() {
        let r = parse_native("a.test##+js(nostif, adblock, 2000)").unwrap(); assert_eq!((r.action, r.needle.as_str(), r.attr.as_str()), ("nostif", "adblock", "2000"));
        assert_eq!(parse_native("a.test##+js(no-setInterval-if, ads)").unwrap().action, "nosiif");
        let l = parse_native("a.test##+js(aeld, click, popunder)").unwrap(); assert_eq!((l.action, l.attr.as_str(), l.needle.as_str()), ("aeld", "click", "popunder"));
        assert_eq!(parse_native("a.test##+js(aeld, load)").unwrap().needle, "");
        assert!(parse_native("a.test#@#+js(nostif)").is_some() && parse_native("a.test##+js(nostif)").is_none() && parse_native("a.test##+js(aeld)").is_none());
        for bad in ["##+js(nostif, x)", "a.test##+js(nostif, , )", "a.test##+js(nostif, x, abc)", "a.test##+js(nostif, x, 1234567)", "a.test##+js(nostif, x, 5-)", "a.test##+js(nostif, x, 1, 2)", "a.test##+js(aeld, , )", "a.test##+js(aeld, 1bad)", "a.test##+js(nosiif, <x>)"] { assert!(parse_native(bad).is_none(), "{bad}"); }
        assert_eq!(rules("a.test##+js(nostif, x)
b.test#@#+js(aeld, click, <<<)"), "[]");
    }
    #[test] fn set_constant_is_bounded() {
        let r = parse_native("a.test,b.test##+js(set, adsBlocked, false)").unwrap(); assert_eq!((r.action, r.chain.as_str(), r.needle.as_str()), ("set", "adsBlocked", "false"));
        assert_eq!(parse_native("a.test##+js(set, config.ads, '')").unwrap().needle, "emptyStr");
        assert_eq!(parse_native("a.test##+js(set-constant, x.y, noopFunc)").unwrap().needle, "noopFunc");
        assert!(parse_native("a.test#@#+js(set)").is_some() && parse_native("a.test##+js(set)").is_none());
        for bad in ["##+js(set, a, true)", "a.test##+js(set, a.__proto__.b, true)", "a.test##+js(set, a, 1234567890)", "a.test##+js(set, a, -5)", "a.test##+js(set, a, function(){})", "a.test##+js(set, a, true, as, callback)", "a.test##+js(set, a.b.c.d.e.f.g, true)"] { assert!(parse_native(bad).is_none(), "{bad}"); }
        assert!(rules("a.test##+js(set, adsBlocked, false)").contains("\"Action\":\"set\""));
        assert_eq!(rules("a.test##+js(set, adsBlocked, false)
b.test#@#+js(set, a, ???)"), "[]");
    }
    #[test] fn procedural_cosmetics_are_embedded_only_when_present() {
        let none = cosmetics("https://a.test/", "[]", "[]", "[]");
        assert!(!none.contains(PROCEDURAL)); // The small cleanup call is allowed; the runner payload is omitted.
        let some = cosmetics("https://a.test/", "[]", "[]", "[[[\"css-selector\",\".x\"],[\"has-text\",\"Ad\"]]]");
        assert!(some.contains(PROCEDURAL) && some.contains("has-text"));
    }
    #[test] fn json_boundaries() { for s in ["https://a.test/?q=\"\\", "\n\u{2028}", "é"] { assert_eq!(unquote(&quote(s)).as_deref(), Some(s)); } assert_eq!(unquote("null"), None); }
    #[test] fn scriptlet_boundaries() {
        assert!(rules("test.example##+js(no-fetch-if, /ads)\ntest.example#@#+js(no-fetch-if)").contains("\"Exception\":true"));
        // an exception for an action this policy does not implement cannot cancel anything it does: the rule stays; one it implements but cannot read fails closed
        assert!(rules("test.example##+js(no-fetch-if, /ads)\n#@#+js(unknown)").contains("no-fetch-if"));
        assert_eq!(rules("test.example##+js(no-fetch-if, /ads)\ntest.example#@#+js(ra, onerror, script:has-text(x))"), "[]");
        assert_eq!(rules("##+js(no-fetch-if, /ads)"), "[]");
        assert!(parse_native("test.example##+js(no-fetch-if, /doubleclick|googlesyndication/)").is_some() && parse_native("test.example##+js(no-xhr-if, method:HEAD)").is_none());
        assert_eq!(rules(&"a.test##+js(no-xhr-if, ads)\n".repeat(MAX_RULES + 1)), "[]");
    }
    #[test] fn remove_attribute_action_is_bounded() {
        let ok = parse_native("a.test,b.test,~c.test##+js(ra, onerror, script[id][onerror], asap, quitAfter, 10)").unwrap();
        assert_eq!((ok.action, ok.attr.as_str(), ok.selector.as_str(), ok.exception), ("ra", "onerror", "script[id][onerror]", false));
        assert_eq!(parse_native("a.test##+js(ra, onclick)").unwrap().selector, "");
        assert_eq!(parse_native("a.test##+js(ra, href|target, a[href^=\"//\"])").unwrap().attr, "href|target");
        assert!(parse_native("a.test##+js(ra, href, #clickfakeplayer)").is_some());
        assert!(parse_native("a.test#@#+js(ra)").is_some() && parse_native("a.test##+js(ra)").is_none());
        // no hosts, a script or procedural selector, a bad attribute name, too many attributes, or a non-ASCII byte: refused
        for bad in ["##+js(ra, onclick)", "a.test##+js(ra, onerror, script:has-text(x))", "a.test##+js(ra, 1bad)", "a.test##+js(ra, a|b|c|d|e)", "a.test##+js(ra, onclick, a\u{e9})", "a.test##+js(ra, onclick, a, notanoption)"] { assert!(parse_native(bad).is_none(), "{bad}"); }
        let json = rules("a.test##+js(ra, onerror, script[id][onerror])");
        assert!(json.contains("\"Action\":\"ra\"") && json.contains("\"Attr\":\"onerror\"") && json.contains("\"Selector\":\"script[id][onerror]\""), "{json}");
        let long = format!("{}##+js(ra, onclick)", (0..MAX_HOSTS + 1).map(|i| format!("h{i}.test")).collect::<Vec<_>>().join(","));
        assert!(parse_native(&long).is_none());
    }
    // Development measurement (ignored): how many rules the policy keeps from real list files. RAIJIN_UNION_DIR names a folder of *.txt lists.
    #[test] #[ignore] fn real_lists_policy_counts() {
        let dir = std::env::var("RAIJIN_UNION_DIR").unwrap();
        let mut text = String::new();
        for e in std::fs::read_dir(dir).unwrap() { let p = e.unwrap().path(); if p.extension().is_some_and(|x| x == "txt") { text.push_str(&std::fs::read_to_string(p).unwrap()); text.push('\n'); } }
        let (mut by_action, mut candidates, mut unparsed_exceptions_relevant) = (std::collections::BTreeMap::new(), 0, 0);
        for line in text.lines().map(str::trim).filter(|l| l.contains("##+js") || l.contains("#@#+js")) {
            candidates += 1;
            match parse_native(line) { Some(r) => *by_action.entry((r.action, r.exception)).or_insert(0) += 1, None if line.contains("#@#+js") && exception_blocks_policy(line) => unparsed_exceptions_relevant += 1, None => {} }
        }
        let kept: String = text.lines().map(str::trim).filter(|l| parse_native(l).is_some()).collect::<Vec<_>>().join("
"); let json = rules(&kept);
        println!("candidates={candidates} kept={by_action:?} relevantUnparsedExceptions={unparsed_exceptions_relevant} rulesJsonBytes={} failedClosed={}", json.len(), json == "[]");
    }
    #[test] fn property_abort_actions_are_bounded() {
        let r = parse_native("a.test,b.test##+js(aopr, adsBlocked)").unwrap(); assert_eq!((r.action, r.chain.as_str(), r.needle.as_str()), ("aopr", "adsBlocked", ""));
        assert_eq!(parse_native("a.test##+js(abort-on-property-write, window.canRunAds)").unwrap().action, "aopw");
        let acs = parse_native("a.test##+js(acs, document.getElementsByTagName, .pubads)").unwrap(); assert_eq!((acs.action, acs.chain.as_str(), acs.needle.as_str()), ("acs", "document.getElementsByTagName", ".pubads"));
        assert!(parse_native("a.test#@#+js(aopr)").is_some() && parse_native("a.test##+js(aopr)").is_none());
        // regular expressions, escapes, markup, prototype access, over-long chains, a context argument on aopr, or no host: refused
        for bad in ["a.test##+js(acs, a.b, x\\y)", "a.test##+js(acs, a.b, <x>)", "a.test##+js(aopr, a.__proto__.b)", "a.test##+js(aopr, a.b.c.d.e.f.g)", "a.test##+js(aopr, a.b, extra)", "##+js(aopr, adsBlocked)", "a.test##+js(aopr, 1abc)", "a.test##+js(acs, a.b, x, y)"] { assert!(parse_native(bad).is_none(), "{bad}"); }
        let json = rules("a.test##+js(aopr, adsBlocked)");
        assert!(json.contains("\"Action\":\"aopr\"") && json.contains("\"Chain\":\"adsBlocked\""), "{json}");
        assert_eq!(rules("a.test##+js(aopr, adsBlocked)\nb.test#@#+js(acs, a.b, x y!)"), "[]"); // an unreadable exception for an implemented action fails closed
    }
    #[test] fn remove_node_text_action_and_quote_aware_arguments() {
        assert_eq!(split_args(r#"rmnt, script, '/html-load\.com|:\[?window,/'"#).unwrap(), vec!["rmnt", "script", r"/html-load\.com|:\[?window,/"]);
        assert_eq!(split_args(r"a, 'b, c', d\, e").unwrap(), vec!["a", "b, c", "d, e"]);
        assert_eq!(split_args("a, 'open").unwrap(), vec!["a", "'open"], "an unclosed quote is literal text");
        let r = parse_native(r#"a.test,b.test##+js(rmnt, script, '/html-load\.com|:\[?window,/')"#).unwrap();
        assert_eq!((r.action, r.attr.as_str(), r.needle.as_str()), ("rmnt", "script", r"/html-load\.com|:\[?window,/"));
        assert_eq!(parse_native("a.test##+js(remove-node-text, style, PLAINTOKEN)").unwrap().attr, "style");
        assert!(parse_native("a.test#@#+js(rmnt)").is_some() && parse_native("a.test##+js(rmnt)").is_none());
        // other node names, an unknown option name, markup, or an over-long pattern: refused
        for bad in ["a.test##+js(rmnt, #text, x)", "a.test##+js(rmnt, script, x, bogus, y)", "a.test##+js(rmnt, script, <b>)", "a.test##+js(rmnt, script)", "##+js(rmnt, script, x)"] { assert!(parse_native(bad).is_none(), "{bad}"); }
        assert!(parse_native(&format!("a.test##+js(rmnt, script, {})", "x".repeat(513))).is_none());
        let json = rules("a.test##+js(rmnt, script, '/a,b/')");
        assert!(json.contains("\"Action\":\"rmnt\"") && json.contains("\"Attr\":\"script\"") && json.contains("/a,b/"), "{json}");
    }
}
#[cfg(test)] mod dump_scriptlets {
    // Measurement helper (ignored): writes the registered scriptlet script built from the real lists (RAIJIN_LISTS) to RAIJIN_OUT.
    #[test] #[ignore] fn dump() {
        let dir = std::env::var("RAIJIN_LISTS").unwrap(); let mut all = String::new();
        for e in std::fs::read_dir(dir).unwrap() { let p = e.unwrap().path(); if p.extension().is_some_and(|x| x == "txt") { all.push_str(&std::fs::read_to_string(p).unwrap()); all.push('\n'); } }
        // Raw lists carry global exceptions the publisher would reduce to host scope; drop them so the table is representative.
        let all: String = all.lines().filter(|l| !l.contains("#@#+js") || super::parse_native(l).is_some()).map(|l| format!("{l}\n")).collect();
        std::fs::write(std::env::var("RAIJIN_OUT").unwrap(), super::scriptlets(&all)).unwrap();
    }
}
#[cfg(test)] mod unparsed_report {
    // Measurement helper (ignored): which scriptlet lines of the real lists the policy cannot read, grouped by action (RAIJIN_LISTS = directory of lists).
    #[test] #[ignore] fn report() {
        let dir = std::env::var("RAIJIN_LISTS").unwrap(); let mut all = String::new();
        for e in std::fs::read_dir(dir).unwrap() { let p = e.unwrap().path(); if p.extension().is_some_and(|x| x == "txt") { all.push_str(&std::fs::read_to_string(p).unwrap()); all.push('\n'); } }
        let mut by: std::collections::BTreeMap<String, (usize, String)> = Default::default(); let (mut ok, mut bad, mut entity_only) = (0, 0, 0);
        for l in all.lines().map(str::trim).filter(|l| l.contains("##+js(")) {
            if super::parse_native(l).is_some() { ok += 1; continue; } bad += 1;
            let (dom, _) = l.split_once("##+js(").unwrap();
            if dom.contains(".*") && super::parse_native(&l.replacen("##+js(", "##+js(", 1).replace(".*", ".com")).is_some() { entity_only += 1; }
            let tail = l.split_once("##+js(").unwrap().1; let name = tail.split(|c| c == ',' || c == ')').next().unwrap_or("").trim().to_string();
            let e = by.entry(name).or_insert((0, String::new())); e.0 += 1; if e.1.is_empty() { e.1 = l.chars().take(150).collect(); }
        }
        let mut v: Vec<_> = by.into_iter().collect(); v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
        eprintln!("PARSED {ok} UNPARSED {bad} of which only an entity (name.*) domain blocks parsing: {entity_only}");
        for (n, (c, s)) in v.iter().take(25) { eprintln!("UNP {c:4} {n:32} e.g. {s}"); }
    }
}
// Opt-in: which of a file of `host##+js(...)` lines the scriptlet policy accepts (RAIJIN_LINES, RAIJIN_OUT: one `1`/`0` per line, in order).
#[cfg(test)] mod parse_replay {
    #[test] #[ignore] fn parse_replay() {
        let (Ok(lines), Ok(out)) = (std::env::var("RAIJIN_LINES"), std::env::var("RAIJIN_OUT")) else { return };
        let text = std::fs::read_to_string(lines).unwrap(); let mut result = String::new();
        for line in text.lines() { result.push(if super::parse_line(line).is_some() { '1' } else { '0' }); result.push('\n'); }
        std::fs::write(out, result).unwrap();
    }
}
// Opt-in: cost of the scriptlet table on real rules (RAIJIN_RULES = combined rules text, RAIJIN_HOSTS = comma-separated hosts).
#[cfg(test)] mod table_cost {
    #[test] #[ignore] fn table_cost() {
        let (Ok(rules), Ok(hosts)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_HOSTS")) else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now(); let _ = super::scriptlet_lines(&text).count(); eprintln!("TABLE  find scriptlet lines {:.1} ms", ms(t));
        let t = std::time::Instant::now(); let all = super::collect_rules(&text).unwrap_or_default(); eprintln!("TABLE  collect_rules (parse, sort, dedup) {:.1} ms ({} rules)", ms(t), all.len());
        let t = std::time::Instant::now(); let compact = super::Table::compact(all.iter().map(|(d,a,n,at,s,c,e)| (d.as_str(), *a, n.as_str(), at.as_str(), s.as_str(), c.as_str(), *e))); eprintln!("TABLE  compact {:.1} ms ({:.2} MB)", ms(t), compact.len() as f64 / 1048576.0);
        let t = std::time::Instant::now(); let _ = crate::protection::sha256_hex(compact.as_bytes()); eprintln!("TABLE  sha256 {:.1} ms", ms(t));
        let t = std::time::Instant::now(); let table = super::Table::build(&text); eprintln!("TABLE build total {:.1} ms", ms(t));
        // size distribution of the per-host library script over every plain host the rules name
        let mut hosts_seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for r in table.lib.iter() { for d in r.0.split(',') { if !d.is_empty() && !d.starts_with('~') && !d.ends_with(".*") { hosts_seen.insert(d.to_string()); } } }
        let mut sizes: Vec<(usize, String)> = hosts_seen.iter().filter_map(|h| table.lib_code(h, &[]).map(|c| (c.len(), h.clone()))).collect(); sizes.sort();
        if !sizes.is_empty() { let q = |f: f64| sizes[((sizes.len() - 1) as f64 * f) as usize].0; eprintln!("TABLE  library hosts {} : script bytes min {} p50 {} p90 {} p99 {} max {} ({})", sizes.len(), sizes[0].0, q(0.5), q(0.9), q(0.99), sizes[sizes.len()-1].0, sizes[sizes.len()-1].1); }
        if let Ok(dir) = std::env::var("RAIJIN_DUMP_DIR") { for (len, host) in [sizes.first(), sizes.get(sizes.len() / 2), sizes.get(sizes.len() * 9 / 10), sizes.last()].into_iter().flatten().map(|(l, h)| (*l, h.clone())) { if let Some(c) = table.lib_code(&host, &[]) { let _ = std::fs::write(format!("{dir}/{len}-{host}.js"), c); } } }
        if let (Ok(dir), Ok(list)) = (std::env::var("RAIJIN_DUMP_DIR"), std::env::var("RAIJIN_DUMP_FOR")) { let names = std::fs::read_to_string(&list).unwrap_or_default(); let mut found = 0; for host in names.split([',', '\n']).take(4000) { let host = host.trim(); for h in [host.to_string(), format!("www.{host}")] { if h.len() > 3 { if let Some(c) = table.lib_code(&h, &[]) { found += 1; let _ = std::fs::write(format!("{dir}/{h}.js"), c); } } } } eprintln!("TABLE  popular hosts with library scripts: {found}"); }
        eprintln!("TABLE  registered script: {} bytes total (Bloom gate {} chars, {} bits; page script {} bytes)", super::loader(&table).len(), table.gate.len(), table.gate_bits, super::SCRIPTLETS.len());
        let cache = table.to_cache(); eprintln!("TABLE  cache text {:.2} MB", cache.len() as f64 / 1048576.0);
        let t = std::time::Instant::now(); let again = super::Table::from_cache(&cache).unwrap(); eprintln!("TABLE from_cache {:.1} ms", ms(t)); assert_eq!(again.revision, table.revision);
        for host in hosts.split(',') {
            let t = std::time::Instant::now(); let first = table.rules_for(host); let a = ms(t);
            let t = std::time::Instant::now(); let _ = table.rules_for(host); let b = ms(t);
            eprintln!("TABLE host {host:30} first {a:6.2} ms  again {b:6.3} ms  {} KB", first.len() / 1024);
        }
    }
}
// Opt-in: the exact cosmetic script a page receives for a procedural rules JSON (RAIJIN_PROC_JSON = file, RAIJIN_OUT = result; the URL is the placeholder `https://placeholder.test/`).
#[cfg(test)] mod dump_runner {
    #[test] #[ignore] fn dump_runner() {
        let (Ok(json), Ok(out)) = (std::env::var("RAIJIN_PROC_JSON"), std::env::var("RAIJIN_OUT")) else { return };
        std::fs::write(out, super::cosmetics("https://placeholder.test/", "[]", "[]", std::fs::read_to_string(json).unwrap().trim())).unwrap();
    }
}
// Opt-in: the cosmetic script a page of `RAIJIN_HOST` receives for a rules file (RAIJIN_RULES, RAIJIN_OUT): rich procedural rules from the table, wrapped exactly as `Engine::cosmetics` does.
#[cfg(test)] mod dump_table_runner {
    #[test] #[ignore] fn dump_table_runner() {
        let (Ok(rules), Ok(host), Ok(out)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_HOST"), std::env::var("RAIJIN_OUT")) else { return };
        let table = super::Table::build(&std::fs::read_to_string(rules).unwrap()); let rich = table.procedural_for(&host);
        std::fs::write(out, super::cosmetics("https://placeholder.test/", "[]", "[]", &format!("[{}]", rich.join(",")))).unwrap();
        eprintln!("RUNNER {} rich rules", rich.len());
    }
}
// Opt-in procedural parity (RAIJIN_RULES = combined rules text, RAIJIN_COSMETIC = TSV `host<TAB>plain|style|proc<TAB>selector<TAB>ruleset`, RAIJIN_ENGINE = per-line `0/1` of what the engine's native runner
// and plain list already found): prints how many procedural/style entries the table's rich rules add.
#[cfg(test)] mod proc_parity {
    #[test] #[ignore] fn proc_parity() {
        let (Ok(rules), Ok(queries), Ok(engine)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_COSMETIC"), std::env::var("RAIJIN_ENGINE")) else { return };
        let table = super::Table::build(&std::fs::read_to_string(rules).unwrap());
        let engine: Vec<bool> = std::fs::read_to_string(engine).unwrap().lines().map(|l| l.trim() == "1").collect();
        let mut cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let (mut total, mut engine_found, mut union) = ([0usize; 2], [0usize; 2], [0usize; 2]);
        for (i, line) in std::fs::read_to_string(queries).unwrap().lines().enumerate() {
            let f: Vec<&str> = line.split('\t').collect(); if f.len() < 3 { continue; }
            let k = match f[1] { "proc" => 0, "style" => 1, _ => continue };
            let rich = cache.entry(f[0].to_string()).or_insert_with(|| table.procedural_for(f[0]).join("\n"));
            let head = f[2].split(',').next().unwrap_or("").trim(); let key = super::pj(head);
            let in_table = rich.contains(&format!("\"selector\":{}", key));
            if k == 0 && !engine.get(i).copied().unwrap_or(false) && !in_table { if let Ok(path) = std::env::var("RAIJIN_MISSES") { use std::io::Write; if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(path) { let _ = writeln!(fh, "{}	{}", f[0], f[2]); } } }
            total[k] += 1; let e = engine.get(i).copied().unwrap_or(false); if e { engine_found[k] += 1; } if e || in_table { union[k] += 1; }
        }
        for (name, k) in [("procedural", 0), ("style", 1)] { eprintln!("PARITY {name}: {} entries, engine alone {} ({:.1}%), engine + table {} ({:.1}%)", total[k], engine_found[k], 100.0 * engine_found[k] as f64 / total[k].max(1) as f64, union[k], 100.0 * union[k] as f64 / total[k].max(1) as f64); }
    }
}
// Opt-in: for each host named in the file RAIJIN_DUMP_FOR (one per line, `www.` tried too) that has rich procedural rules, writes `<RAIJIN_DUMP_DIR>/<host>.js` with the cosmetic script such a page receives.
#[cfg(test)] mod dump_popular_runners {
    #[test] #[ignore] fn dump_popular_runners() {
        let (Ok(rules), Ok(dir), Ok(list)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_DUMP_DIR"), std::env::var("RAIJIN_DUMP_FOR")) else { return };
        let table = super::Table::build(&std::fs::read_to_string(rules).unwrap()); let mut found = 0;
        for host in std::fs::read_to_string(list).unwrap().lines().take(6000) { let host = host.trim(); for h in [host.to_string(), format!("www.{host}")] { if h.len() > 3 { let rich = table.procedural_for(&h); if !rich.is_empty() { found += 1; let _ = std::fs::write(format!("{dir}/{h}.js"), super::cosmetics("https://placeholder.test/", "[]", "[]", &format!("[{}]", rich.join(",")))); } } } }
        eprintln!("POPULAR hosts with rich procedural rules: {found}");
    }
}
#[cfg(test)] mod ancestor_tests {
    use super::*;
    fn anc(list: &[&str]) -> Vec<String> { list.iter().map(|s| s.to_string()).collect() }
    #[test] fn host_arrow_rules_apply_to_frames_below_that_host() {
        let t = Table::build("p.test,site.test>>##+js(set-attr, #t, data-anc, true)\nq.test##+js(set-attr, #t, data-other, true)\nsite.test>>,~bad.example##+js(set-attr, #t, data-excl, true)\n");
        assert!(t.rules_for_in("p.test", &[]).contains("libcode"), "the rule still applies on its own host");
        assert!(t.rules_for_in("frame.example", &anc(&["site.test"])).contains("data-anc"), "a frame below site.test");
        assert!(t.rules_for_in("frame.example", &anc(&["www.site.test"])).contains("data-anc"), "a subdomain of the ancestor");
        assert!(t.rules_for_in("frame.example", &anc(&["other.example", "site.test"])).contains("data-anc"), "any ancestor counts");
        assert_eq!(t.rules_for_in("frame.example", &anc(&["top.example"])), "[]");
        assert_eq!(t.rules_for("frame.example"), "[]", "a top-level page has no ancestors");
        let both = t.rules_for_in("frame.example", &anc(&["site.test"])); assert!(both.contains("data-excl"));
        assert!(!t.rules_for_in("frame.example", &anc(&["site.test", "bad.example"])).contains("data-excl"), "an exclusion that matches an ancestor cancels the rule");
        assert!(parse_line("a.test>>,b.test##+js(set-constant, x, true)").is_some() && parse_line("~a.test>>##+js(set-constant, x, true)").is_none());
        assert!(rule_applies_with("site.test>>", "x.example", &anc(&["site.test"])) && !rule_applies_with("site.test>>", "x.example", &[]));
    }
    #[test] fn an_unclosed_quote_is_a_literal_character() {
        assert_eq!(split_args("nostif, '0x").unwrap(), vec!["nostif", "'0x"]);
        assert_eq!(split_args("acs, Math, '0x").unwrap(), vec!["acs", "Math", "'0x"]);
        assert_eq!(split_args("a, 'b, c', d").unwrap(), vec!["a", "b, c", "d"], "a closed pair is still a quotation");
        assert!(parse_line("short.pe##+js(nostif, '0x)").is_some());
    }
    #[test] fn text_node_removal_with_non_ascii_needles_runs_from_the_library() {
        let t = Table::build("jisakuhibi.jp,rank1-media.com##+js(rmnt, #text, スポンサードリンク)
");
        assert!(t.rules_for("jisakuhibi.jp").contains("スポンサードリンク"), "{}", t.rules_for("jisakuhibi.jp"));
        assert_eq!(t.rules_for("other.example"), "[]");
    }
}
// Opt-in comparison of table output on the same rule snapshot and browsing hosts.
#[cfg(test)]
mod table_replay {
    use super::Table;

    #[test]
    #[ignore]
    fn table_replay() {
        let (Ok(rules), Ok(hosts)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_TABLE_HOSTS")) else { return };
        let text = std::fs::read_to_string(rules).unwrap();
        let table = Table::build(&text);
        let cache = table.to_cache();
        let cached = Table::from_cache(&cache).unwrap();
        let hosts = std::fs::read_to_string(hosts).unwrap();
        let started = std::time::Instant::now();
        let mut output = String::new();
        for host in hosts.lines() {
            let (host, ancestor) = host.split_once('\t').unwrap();
            let ancestors = [ancestor.to_string()];
            let rules = table.rules_for_in(host, &ancestors);
            let procedural = table.procedural_for(host);
            assert_eq!(rules, cached.rules_for_in(host, &ancestors));
            assert_eq!(procedural, cached.procedural_for(host));
            output.push_str(&rules);
            output.push('\n');
            output.push_str(&procedural.join("\n"));
            output.push('\n');
        }
        eprintln!("TABLE-REPLAY cases={} output={} cache={} elapsed_ms={:.2}", hosts.lines().count(),
            crate::protection::sha256_hex(output.as_bytes()), crate::protection::sha256_hex(cache.as_bytes()), started.elapsed().as_secs_f64() * 1000.0);
    }
}

// Opt-in memory measurement (RAIJIN_RULES = combined rules): the heap the scriptlet table keeps once built, by a counting allocator that exists only in test builds.
#[cfg(test)] mod alloc_probe {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);
    pub struct Counting;
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 { LIVE.fetch_add(l.size(), Relaxed); unsafe { System.alloc(l) } }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) { LIVE.fetch_sub(l.size(), Relaxed); unsafe { System.dealloc(p, l) } }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 { LIVE.fetch_add(n, Relaxed); LIVE.fetch_sub(l.size(), Relaxed); unsafe { System.realloc(p, l, n) } }
    }
    #[global_allocator] static A: Counting = Counting;
    #[test] #[ignore] fn table_memory() {
        let Ok(path) = std::env::var("RAIJIN_RULES") else { return };
        let text = std::fs::read_to_string(path).unwrap();
        let before = LIVE.load(Relaxed); let table = super::Table::build(&text); let after = LIVE.load(Relaxed);
        let loader = super::loader(&table); let with_loader = LIVE.load(Relaxed);
        eprintln!("MEM table_retained_kb={} loader_kb={} rules={} lib={} proc={}", (after as i64 - before as i64) / 1024, (with_loader as i64 - after as i64) / 1024, table.rule_counts().0, table.rule_counts().1, table.rule_counts().2);
        drop(loader);
    }
}

#[cfg(test)] mod page_pattern_tests {
    use super::*;
    #[test] fn patterns_the_page_matcher_cannot_read_go_to_the_library() {
        for good in ["adblock", "/api/analytics", "/adb/i", "/^2147[0-9]{3}$/", "/a|b(?:c|d)+x?/", r"/\d+\.js/", "/[^a-z\\d-]+/", "/a{2,}/", "/x{0,20}?/", "/path/"] { assert!(page_matches(good), "{good}"); }
        for bad in [r"/\badblock\b/", "/(?!x)y/", "/(?<=a)b/", r"/(a)\1/", "/x{1800,}/", "/a{3/", "/x/g", "/a**/", "/(a/", "/[a/", r"/\x41/", r"/[\x20-z]/", "/[z-a]/"] { assert!(!page_matches(bad), "{bad}"); }
        let r = parse_line(r"a.test##+js(rmnt, script, /\badblock\b/)").unwrap(); assert_eq!((r.action, r.chain.as_str()), ("lib", "remove-node-text.js"));
        assert_eq!(parse_line("a.test##+js(rmnt, script, /adblock/)").unwrap().action, "rmnt");
        // The exception takes the same way as the rule it cancels.
        let e = parse_line(r"a.test#@#+js(rmnt, script, /\badblock\b/)").unwrap(); assert_eq!((e.action, e.exception, e.needle.as_str()), ("lib", true, r.needle.as_str()));
        assert!(parse_line("a.test#@#+js(rmnt, script, x, bogus, y)").is_none(), "an unreadable exception keeps its effect");
    }
    // Opt-in: RAIJIN_LISTS=<folder of downloaded lists>, RAIJIN_OUT=<file>: every rule the page matcher cannot read, with what reads it now.
    #[test] #[ignore] fn unreadable_page_patterns() {
        let (Ok(dir), Ok(out)) = (std::env::var("RAIJIN_LISTS"), std::env::var("RAIJIN_OUT")) else { return };
        let (mut n, mut lost, mut text) = (0, 0, String::new());
        for f in std::fs::read_dir(dir).unwrap() { for l in std::fs::read_to_string(f.unwrap().path()).unwrap().lines() {
            if let Some(r) = l.contains("##^").then(|| parse_html_filter(l)).flatten() && !page_matches(&r.needle) { eprintln!("PAGE rmel {l}"); }
            let Some(r) = read_native(l) else { continue };
            for p in [&r.needle, &r.attr, &r.selector, &r.chain] { if p.len() > 2 && p.starts_with('/') { text.push_str(&format!("{}\t{p}\n", page_matches(p))); } }
            if !page_can_match(&r) { n += 1; let now = parse_line(l); if now.is_none() { lost += 1; } eprintln!("PAGE {} {} -> {:?} {}", r.action, r.domains.chars().take(40).collect::<String>(), now.map(|x| x.chain), r.needle); }
        } }
        std::fs::write(out, text).unwrap(); eprintln!("PAGE unreadable {n}, still unread {lost}");
    }
    // What `proc_native_handles` answered until 0.10.243.
    fn proc_promised_before(sel: &str) -> bool {
        let Some(segs) = proc_split(sel) else { return false };
        segs.iter().enumerate().all(|(k, seg)| match seg { ProcSeg::Css(_) => k == 0, ProcSeg::Op(op, arg) => k > 0 && match *op { "has-text" => !arg.starts_with('/'), "min-text-length" | "upward" => true, "style" => k == segs.len() - 1 && proc_safe_style(arg).is_some(), _ => false } })
    }
    #[test] fn only_rules_the_engine_library_accepts_are_left_to_it() {
        for yes in ["div:has-text(Ad)", ".a > .b:upward(2)", "div:has-text(Ad):upward(.x):style(display: none !important)"] { assert!(proc_native_handles(yes), "{yes}"); }
        for no in ["div:has-text(Реклама)", "div:has-text(Don't)", "div:has-text((ad))", "div:style(filter: none)", "div:style(order: 1)", "div :has-text(x)", "a:has-text(a):has-text(b):has-text(c):has-text(d)", "div:has-text(/x/)"] { assert!(!proc_native_handles(no) && compile_procedural(no).is_some(), "{no}"); }
    }
    // Opt-in (RAIJIN_LISTS): procedural selectors of the lists that `compile_procedural` refuses.
    #[test] #[ignore] fn refused_procedural_selectors() {
        let Ok(dir) = std::env::var("RAIJIN_LISTS") else { return };
        let (mut n, mut refused, mut moved) = (0, 0, 0);
        for f in std::fs::read_dir(dir).unwrap() { for l in std::fs::read_to_string(f.unwrap().path()).unwrap().lines().filter(|l| !l.starts_with('!') && !l.contains("+js(") && !l.contains("##^")) {
            let Some(sel) = l.split_once("#?#").or_else(|| l.split_once("##")).map(|p| p.1) else { continue };
            if !proc_has_op(sel) { continue; }
            if proc_promised_before(sel) && !proc_native_handles(sel) { moved += 1; eprintln!("MOVED {}", l.chars().take(170).collect::<String>()); }
            n += 1; if compile_procedural(sel).is_none() { refused += 1; eprintln!("PROC {}", l.chars().take(230).collect::<String>()); }
        } }
        eprintln!("PROC selectors {n}, refused {refused}, no longer promised to the engine library {moved}");
    }
}
