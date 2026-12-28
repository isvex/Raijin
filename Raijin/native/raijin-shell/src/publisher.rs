// Public filter-list projection (ADR 0056): a line-for-line port of the WPF shell's NativeProtection publisher pipeline
// (PublicRuleProjection, PublicLists, NativeGenericPolicy, NativeCosmeticPolicy, BoundedScriptletPolicy, NativeRuleUpdate).
// Pure functions only: bytes in, bytes out, no I/O, so they can be compared byte for byte with the C# implementation.
// Behaviour is intentionally identical, including every size bound, rollback refusal and "drop the whole rule" decision;
// the one deliberate difference (a malformed attribute marker is dropped instead of raising) is recorded in the ADR.
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

pub const MAX_RULE_BYTES: usize = 16 * 1024 * 1024;
const MAX_LIST_BYTES: usize = 8 * 1024 * 1024;
const MAX_LINE: usize = 32 * 1024;
pub const MARKER: &str = "! Raijin generic projection: 1";
// Rule files written before the code-name rename (2026-11-16) start with this earlier line; they are current, not pre-generic.
const EARLIER_MARKER: &str = "! Aster generic projection: 1"; // Aster was Raijin's early code name
// Below the table's own bound, which also counts the HTML filters converted alongside (about 30 today), so the delivered table is never refused whole.
const MAX_SCRIPTLET_RULES: usize = crate::documents::MAX_RULES - 1024;

// An error that is the file's or the publisher's fault (InvalidDataException, JsonException, ArgumentException) versus an
// I/O or network failure, or a deadline.
#[derive(Debug, Clone, PartialEq)]
pub enum Fault { Invalid(String), Io(String), Cancelled }
impl Fault { #[cfg_attr(not(test), allow(dead_code))] pub fn message(&self) -> &str { match self { Fault::Invalid(m) | Fault::Io(m) => m, Fault::Cancelled => "Cancelled" } } }
impl From<std::io::Error> for Fault { fn from(e: std::io::Error) -> Self { Fault::Io(e.to_string()) } }
pub type R<T> = Result<T, Fault>;
pub fn invalid<T>(m: &str) -> R<T> { Err(Fault::Invalid(m.into())) }

// --- The publisher lists (PublicLists) -------------------------------------------------------------------------------------
pub struct Spec { pub id: &'static str, pub url: &'static str, pub minimum: usize, pub required: bool }
pub const EASYLIST: Spec = Spec { id: "easylist", url: "https://easylist.to/easylist/easylist.txt", minimum: 1000, required: true };
pub const EASYPRIVACY: Spec = Spec { id: "easyprivacy", url: "https://easylist.to/easylist/easyprivacy.txt", minimum: 1000, required: true };
// Supplements never gate an update: an unreachable or older publisher reuses its last good copy.
pub static ALL: [Spec; 10] = [
    EASYLIST, EASYPRIVACY,
    Spec { id: "ubo-filters", url: "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", minimum: 1000, required: false },
    Spec { id: "ubo-privacy", url: "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", minimum: 500, required: false },
    Spec { id: "ubo-badware", url: "https://ublockorigin.github.io/uAssets/filters/badware.min.txt", minimum: 1000, required: false },
    Spec { id: "ubo-unbreak", url: "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", minimum: 300, required: false },
    Spec { id: "peter-lowe", url: "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext", minimum: 1000, required: false },
    Spec { id: "easylist-cookie", url: "https://secure.fanboy.co.nz/fanboy-cookiemonster.txt", minimum: 1000, required: false },
    // uBO quick fixes: the fast-moving anti-adblock and breakage fixes that uBOL folds into its main ruleset.
    Spec { id: "ubo-quickfixes", url: "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", minimum: 40, required: false },
    // Online malicious hosts (URLhaus via malware-filter, host-only rules, refreshed upstream every 12 hours); uBOL ships the same data as its urlhaus-full ruleset.
    Spec { id: "urlhaus", url: "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-agh-online.txt", minimum: 500, required: false },
];
// The one `!#include` a catalogue list carries that applies to this engine: the cookie list's uBlock Origin half (consent scriptlets and `:style` fixes). It is part of that list, not
// an eleventh one, so it shares the list's trust, last good copy and size bound: a list whose second half cannot be fetched is not taken at all.
pub fn include_url(id: &str) -> Option<&'static str> { (id == "easylist-cookie").then_some("https://secure.fanboy.co.nz/easylist_cookie_specific_uBO.txt") }
pub fn append_include(mut list: Vec<u8>, included: &[u8]) -> R<Vec<u8>> {
    if !included.starts_with(b"!") { return invalid("Included list"); } // an error or portal page is not a list
    list.push(b'\n'); list.extend_from_slice(included); Ok(list)
}
pub fn spec(id: &str) -> Option<&'static Spec> { ALL.iter().find(|s| s.id == id) }
pub fn is_supplement(id: &str) -> bool { spec(id).is_some_and(|s| !s.required) }

// --- Dates (UTC only; the C# code uses DateTimeOffset) ----------------------------------------------------------------------
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y }; let era = y.div_euclid(400); let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; (if m <= 2 { y + 1 } else { y }, m, d)
}
fn leap(y: i64) -> bool { y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) }
fn month_days(y: i64, m: i64) -> i64 { match m { 1 | 3 | 5 | 7 | 8 | 10 | 12 => 31, 4 | 6 | 9 | 11 => 30, _ => if leap(y) { 29 } else { 28 } } }
pub fn seconds(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 { days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s }
// "2026-11-03T07:07:40+00:00" (System.Text.Json's DateTimeOffset form for a UTC instant).
pub fn iso_text(unix: i64) -> String { let (y, m, d) = civil_from_days(unix.div_euclid(86400)); let t = unix.rem_euclid(86400); format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00", t / 3600, t % 3600 / 60, t % 60) }
// "yyyyMMddHHmm" of a UTC instant (PublicRuleProjection.Normalize).
pub fn stamp_text(unix: i64) -> String {
    let (y, m, d) = civil_from_days(unix.div_euclid(86400)); let t = unix.rem_euclid(86400);
    format!("{y:04}{m:02}{d:02}{:02}{:02}", t / 3600, t % 3600 / 60)
}
// Dates the way .NET's flexible parser (InvariantCulture, AssumeUniversal) reads the formats publishers use. Its rules matter
// because a date it refuses falls back to the HTTP Last-Modified: zones are only "Z", "GMT" or a numeric offset (not "UTC",
// "EST"...), a weekday must match the date, numeric dates are month/day/year (or year/month/day), a date without a time is
// midnight and without a zone is UTC. A time with no date (which .NET completes with today) is not supported.
pub fn parse_date(text: &str) -> Option<i64> { let t = text.trim(); parse_iso(t).or_else(|| parse_named(t)).or_else(|| parse_numeric(t)) }
fn zone(token: &str) -> Option<i64> {
    if token.eq_ignore_ascii_case("Z") || token.eq_ignore_ascii_case("GMT") { return Some(0); }
    let sign = match token.as_bytes().first()? { b'+' => 1, b'-' => -1, _ => return None }; let digits: String = token[1..].chars().filter(|c| *c != ':').collect();
    if !(digits.len() == 4 || digits.len() == 2) || !digits.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let h: i64 = digits[..2].parse().ok()?; let m: i64 = if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 };
    (h <= 14 && m <= 59).then_some(sign * (h * 3600 + m * 60))
}
fn clock(token: &str) -> Option<(i64, i64, i64)> {
    let p: Vec<&str> = token.split(':').collect(); if !(2..=3).contains(&p.len()) { return None; }
    let n = |s: &str| (!s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<i64>().ok()).flatten();
    let (h, m) = (n(p[0])?, n(p[1])?); let s = if p.len() == 3 { n(p[2].split('.').next()?)? } else { 0 };
    (h <= 23 && m <= 59 && s <= 59).then_some((h, m, s))
}
// Optional time, optional AM/PM, optional zone, nothing else: (hour, minute, second, zone offset in seconds).
fn tail(tokens: &[&str]) -> Option<(i64, i64, i64, i64)> {
    let mut i = 0; let (mut h, mut mi, mut s) = (0, 0, 0);
    if let Some(t) = tokens.get(i) { if t.contains(':') { let c = if t.to_ascii_uppercase().ends_with("AM") || t.to_ascii_uppercase().ends_with("PM") { None } else { clock(t) }; (h, mi, s) = c?; i += 1; } }
    // .NET: PM adds 12 below noon, 12 AM is midnight, nothing else changes.
    if let Some(t) = tokens.get(i) {
        if t.eq_ignore_ascii_case("AM") || t.eq_ignore_ascii_case("PM") { if t.eq_ignore_ascii_case("PM") { if h < 12 { h += 12; } } else if h > 12 { return None; } else if h == 12 { h = 0; } i += 1; }
    }
    let offset = match tokens.get(i) { Some(z) => { i += 1; zone(z)? } None => 0 }; if i < tokens.len() { return None; }
    Some((h, mi, s, offset))
}
fn valid_date(y: i64, mo: i64, d: i64) -> bool { (1..=9999).contains(&y) && (1..=12).contains(&mo) && d >= 1 && d <= month_days(y, mo) }
fn parse_iso(t: &str) -> Option<i64> {
    let (date, rest) = match t.find(['T', ' ']) { Some(i) => (&t[..i], t[i + 1..].trim()), None => (t, "") };
    let d: Vec<&str> = date.split('-').collect(); if d.len() != 3 || d[0].len() != 4 { return None; }
    let (y, mo, da): (i64, i64, i64) = (d[0].parse().ok()?, d[1].parse().ok()?, d[2].parse().ok()?);
    if !valid_date(y, mo, da) { return None; }
    if rest.is_empty() { return Some(seconds(y, mo, da, 0, 0, 0)); }
    // "12:07:29Z" and "12:07:29-05:00" carry the zone without a space.
    let split = rest.find(['Z', 'z', '+']).or_else(|| rest.find(' ')).or_else(|| rest.char_indices().skip(1).find(|c| c.1 == '-').map(|c| c.0));
    let tokens: Vec<&str> = match split { Some(i) => { let mut v = vec![rest[..i].trim()]; v.extend(rest[i..].split(' ').filter(|x| !x.is_empty())); v } None => vec![rest] };
    let (h, mi, s, offset) = tail(&tokens)?; Some(seconds(y, mo, da, h, mi, s) - offset)
}
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
fn month_of(token: &str) -> Option<i64> { MONTHS.iter().position(|m| token.len() >= 3 && token.is_char_boundary(3) && token[..3].eq_ignore_ascii_case(m) && token.chars().all(|c| c.is_ascii_alphabetic())).map(|i| i as i64 + 1) }
fn year_of(token: &str) -> Option<i64> { let y: i64 = token.parse().ok()?; if token.len() > 4 { return None; } Some(if token.len() <= 2 { if y >= 50 { 1900 + y } else { 2000 + y } } else { y }) }
// "Mon, 02 Nov 2026 12:07:29 +0000", "02-Nov-2026 14:23:08 GMT", "Nov 2 2026", "November 2, 2026 3:04 PM"
fn parse_named(t: &str) -> Option<i64> {
    let first = t.split(' ').next().unwrap_or(""); let dashed: String; let t = if first.matches('-').count() == 2 && first.chars().any(|c| c.is_ascii_alphabetic()) { dashed = t.replacen('-', " ", 2); dashed.as_str() } else { t };
    let tokens: Vec<&str> = t.split([' ', ',']).filter(|x| !x.is_empty()).collect(); let mut i = 0; let mut weekday = None;
    if let Some(w) = tokens.first() { if w.chars().all(|c| c.is_ascii_alphabetic()) && w.len() >= 3 && month_of(w).is_none() { weekday = WEEKDAYS.iter().position(|d| w[..3].eq_ignore_ascii_case(d)); weekday?; i = 1; } }
    let (day, mo, y);
    if let Some(m) = tokens.get(i).and_then(|x| month_of(x)) { mo = m; day = tokens.get(i + 1)?.parse::<i64>().ok()?; y = year_of(tokens.get(i + 2)?)?; }
    else { day = tokens.get(i)?.parse::<i64>().ok()?; mo = month_of(tokens.get(i + 1)?)?; y = year_of(tokens.get(i + 2)?)?; }
    if !valid_date(y, mo, day) { return None; }
    if let Some(w) = weekday { if (days_from_civil(y, mo, day) + 4).rem_euclid(7) as usize != w { return None; } }
    let (h, mi, s, offset) = tail(&tokens[i + 3..])?; Some(seconds(y, mo, day, h, mi, s) - offset)
}
// "2026/11/02" (year/month/day) and "11/02/2026" or "02.11.2026" (month/day/year), optionally followed by a time and zone.
fn parse_numeric(t: &str) -> Option<i64> {
    let tokens: Vec<&str> = t.split(' ').filter(|x| !x.is_empty()).collect(); let first = tokens.first()?;
    let p: Vec<&str> = first.split(['/', '.']).collect(); if p.len() != 3 || p.iter().any(|x| x.is_empty() || !x.bytes().all(|b| b.is_ascii_digit())) { return None; }
    let (y, mo, d) = if p[0].len() == 4 { (p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?) } else { (year_of(p[2])?, p[0].parse().ok()?, p[1].parse().ok()?) };
    if !valid_date(y, mo, d) { return None; } let (h, mi, s, offset) = tail(&tokens[1..])?; Some(seconds(y, mo, d, h, mi, s) - offset)
}

// --- String policy helpers (.NET semantics) ---------------------------------------------------------------------------------
fn ascii_alnum(c: char) -> bool { c.is_ascii_alphanumeric() }
// A cosmetic rule's host list: plain hosts plus uBO/adblock-rust entities (`tripadvisor.*`, `~google.*`); `*` only as that final `.*` label.
// One entity used to drop the whole rule for every listed site (EasyList's 303-site `##.ad`, about 1,450 rules across the lists).
fn host_list(s: &str) -> bool { s.split(',').all(|d| { let d = d.strip_suffix(".*").unwrap_or(d); !d.contains('*') && d.chars().all(|c| ascii_alnum(c) || ".~_-".contains(c)) }) }
// UTF-16 code-unit length and ordering, as .NET strings and StringComparer.Ordinal.
fn len16(s: &str) -> usize { s.encode_utf16().count() }
fn cmp16(a: &str, b: &str) -> Ordering { a.encode_utf16().cmp(b.encode_utf16()) }
// string.Contains(value, StringComparison.OrdinalIgnoreCase) for an ASCII `needle`.
fn contains_ci(hay: &str, needle: &str) -> bool { find_ci(hay, needle).is_some() }
fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes()); if n.len() > h.len() { return None; }
    (0..=h.len() - n.len()).find(|&i| h[i..i + n.len()].eq_ignore_ascii_case(n) && hay.is_char_boundary(i))
}
// NativeGenericPolicy.TokenSpan: 1-128 chars, a letter or '_' first, then letters, digits, '_' or '-'.
fn token(t: &str) -> bool {
    let b = t.as_bytes(); if b.is_empty() || b.len() > 128 || !(b[0].is_ascii_alphabetic() || b[0] == b'_') { return false; }
    b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
}
// NativeGenericPolicy.Selector: ".token" or "#token".
fn selector(s: &str) -> bool { s.len() > 1 && matches!(s.as_bytes()[0], b'.' | b'#') && token(&s[1..]) }
// NativeGenericPolicy.IndexedSelector: one class/id anchor plus up to three more classes.
fn indexed_selector(s: &str) -> bool {
    if s.len() < 2 || s.len() > 512 || !matches!(s.as_bytes()[0], b'.' | b'#') { return false; }
    let mut parts = &s[1..]; let mut count = 0;
    loop {
        let at = parts.find('.'); let t = at.map_or(parts, |i| &parts[..i]);
        count += 1; if !token(t) || count > 4 { return false; }
        match at { None => return true, Some(i) => parts = &parts[i + 1..] }
    }
}
// NativeCosmeticPolicy
fn is_relational(s: &str) -> bool { contains_ci(s, ":has(") }
// "[name]" or "[name=\"value\"]". A degenerate `[a="]` made the C# code throw (its slice is out of range, which defers
// the whole list update); here it is simply not an attribute marker, so the one rule is dropped.
fn attribute_marker(s: &str) -> bool {
    if s.len() < 3 || !s.starts_with('[') || !s.ends_with(']') { return false; }
    let inner = &s[1..s.len() - 1];
    match inner.find("=\"") {
        None => token(inner),
        Some(at) => inner.ends_with('"') && token(&inner[..at]) && inner.len() >= at + 3 && token(&inner[at + 2..inner.len() - 1]),
    }
}
// The bounded CSS grammar shared with the engine (the same file, so ingest and output accept exactly the same selectors).
include!("../../raijin-adblock/src/safe_selector.rs");
pub fn is_safe_selector(s: &str) -> bool {
    if s.is_empty() || s.len() > 512 || s.bytes().any(|b| !(b' '..=b'~').contains(&b)) { return false; }
    if is_safe_css_selector(s) { return true; }
    if let Some(at) = find_ci(s, ":has(") {
        if !s.ends_with(')') || !selector(&s[..at]) { return false; }
        let mut inner = s[at + 5..s.len() - 1].trim_matches(' ');
        if let Some(rest) = inner.strip_prefix('>') { inner = rest.trim_start_matches(' '); }
        return selector(inner) || attribute_marker(inner);
    }
    if s.chars().any(|c| "{}\\@<>".contains(c)) { return false; }
    if !s.contains(':') { return true; }
    ![":style(", ":matches-", ":upward(", ":xpath(", ":remove(", ":has-text(", ":remove-", ":others(", ":shadow(", ":watch-attr(", ":min-text-length("].iter().any(|m| contains_ci(s, m))
}
fn safe_cosmetic(line: &str) -> bool {
    let delimiter = if line.contains("#@#") { "#@#" } else { "##" };
    let Some(at) = line.find(delimiter) else { return false };
    // Generic rules: plain class/id selectors (the page's index), and also the safe tag/attribute and class-led complex selectors uBO applies everywhere
    // (EasyList `##ins.adsbygoogle[data-ad-client]`, cookie banners such as `###gdpr[data-cookies-policy-url]`). Generic `:has()` stays out: it would be matched on every page.
    if at == 0 { let sel = &line[delimiter.len()..]; return indexed_selector(sel) || (!is_relational(sel) && is_safe_selector(sel)); }
    if !host_list(&line[..at]) { return false; }
    let sel = &line[at + delimiter.len()..];
    if is_relational(sel) && !line[..at].split(',').any(|d| !d.is_empty() && !d.starts_with('~')) { return false; }
    is_safe_selector(sel)
}

// Procedural cosmetic rules (`host#?#base:has-text(x):min-text-length(n):upward(n)`): host-scoped only, a safe base selector, then only these operators with
// paren-free printable arguments. The engine validates them again and the page script only hides matching elements.
// The bounded procedural selector compiler (documents.rs): any selector it accepts is kept for the bundled procedural engine.
use crate::documents::{compile_procedural, proc_has_op};
// A line is procedural when it uses `#?#`, `:style(`, or any procedural operator (`:has-text()`, `:others()`, nested `:not(:has-text())`...) in a plain `##` rule.
fn procedural_candidate(line: &str) -> bool {
    if line.contains("#?#") || (line.contains(":style(") && !line.contains("#@#")) { return true; }
    !line.contains("#@#") && line.find("##").is_some_and(|at| at > 0 && proc_has_op(&line[at + 2..]))
}
fn procedural_line(line: &str) -> bool {
    let delimiter = if line.contains("#?#") { "#?#" } else { "##" };
    let Some(at) = line.find(delimiter) else { return false };
    if at == 0 || !host_list(&line[..at]) || !line[..at].split(',').any(|d| !d.is_empty() && !d.starts_with('~')) { return false; }
    let sel = &line[at + delimiter.len()..];
    if compile_procedural(sel).is_some() { return true; }
    let Some(first) = [":has-text(", ":min-text-length(", ":upward(", ":style("].iter().filter_map(|o| sel.find(o)).min() else { return false };
    if !is_safe_selector(&sel[..first]) { return false; }
    let mut rest = &sel[first..];
    while !rest.is_empty() {
        let Some(op) = [":has-text(", ":min-text-length(", ":upward(", ":style("].iter().find(|o| rest.starts_with(**o)) else { return false };
        let body = &rest[op.len()..]; let Some(end) = body.find(')') else { return false };
        let arg = &body[..end];
        if arg.is_empty() || arg.len() > 128 || arg.bytes().any(|b| !(32..=126).contains(&b) || b == b'(') { return false; }
        rest = &body[end + 1..];
    }
    true
}
// BoundedScriptletPolicy: only no-fetch-if and no-xhr-if with a plain needle.
fn scriptlet_candidate(line: &str) -> bool { line.contains("##+js") || line.contains("#@#+js") }
// Keeps at most MAX_SCRIPTLET_RULES scriptlet lines: every exception, then the best-ranked rules (uBlock Origin's lists first, then list order, then text).
fn keep_scriptlets(mut retained: HashSet<String>, candidates: Vec<String>, rank: &HashMap<String, (bool, usize)>) -> HashSet<String> {
    let (exceptions, mut rules): (Vec<String>, Vec<String>) = candidates.into_iter().partition(|l| l.contains("#@#+js"));
    let room = MAX_SCRIPTLET_RULES.saturating_sub(exceptions.len());
    if rules.len() <= room { return retained; }
    rules.sort_by(|a, b| rank.get(a).copied().unwrap_or((true, usize::MAX)).cmp(&rank.get(b).copied().unwrap_or((true, usize::MAX))).then_with(|| cmp16(a, b)));
    for line in &rules[room..] { retained.remove(line); }
    retained
}
fn scriptlet_parses(line: &str) -> bool { crate::documents::parse_line(line).is_some() }
// PublicRuleProjection options: network options the engine honours; a redirect= keeps its blocking intent as a plain block.
const OPTIONS: [&str; 35] = ["redirect-rule", "script", "image", "stylesheet", "object", "xmlhttprequest", "subdocument", "document", "font", "media", "websocket", "other", "ping", "third-party", "first-party", "domain", "important", "match-case", "badfilter", "generichide", "elemhide", "method", "xhr", "css", "frame", "1p", "3p", "from", "ghide", "all", "beacon", "object-subrequest", "doc", "to", "popup"];
fn is_resource_type(o: &str) -> bool { matches!(o, "script" | "image" | "stylesheet" | "object" | "xmlhttprequest" | "xhr" | "subdocument" | "frame" | "font" | "media" | "websocket" | "ping" | "beacon" | "other" | "css" | "doc" | "document") }
fn redirect_type(resource: &str) -> Option<&'static str> {
    let r = resource.to_lowercase();
    if r.contains("js") && !r.contains("json") { return Some("script"); }
    if r.contains("css") { return Some("stylesheet"); }
    if ["gif", "png", "jpg", "1x1", "2x2", "3x2", "32x32"].iter().any(|k| r.contains(k)) { return Some("image"); }
    if r.contains("html") || r.contains("frame") { return Some("subdocument"); }
    if ["mp4", "mp3", "mpeg"].iter().any(|k| r.contains(k)) { return Some("media"); }
    // uBO applies an untyped rule to every type; these stand-ins are what a page fetches, so the rule is limited to that.
    if ["nooptext", "noop.txt", "noopjson", "noop.json", "empty", "noopvast", "noop-vast", "noopvmap", "noop-vmap"].iter().any(|k| r.starts_with(k)) { return Some("xmlhttprequest"); }
    None
}
// Translate the destination exclusions to the engine's per-rule $to=~host syntax.
// A separate @@ rule would also cancel unrelated blocks for the same request.
fn project_denyallow(pattern: &str, options: &str) -> Option<String> {
    if pattern.starts_with("@@") { return None; }
    let mut kept = Vec::new();
    let mut hosts = None;
    let mut destinations = None;
    for option in options.split(',') {
        if let Some(value) = option.strip_prefix("denyallow=") {
            if hosts.replace(value).is_some() { return None; }
        } else if let Some(value) = option.strip_prefix("to=") {
            if value.is_empty() || destinations.replace(value).is_some() { return None; }
        } else if option.is_empty() || option == "important" {
            return None;
        } else {
            kept.push(option);
        }
    }
    let hosts: Vec<&str> = hosts?.split('|').collect();
    if hosts.len() > 64 || (kept.is_empty() && destinations.is_none()) { return None; }
    if !hosts.iter().all(|h| !h.is_empty() && h.len() <= 253 && h.contains('.') && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') && !h.starts_with('.') && !h.ends_with('.') && !h.contains("..")) { return None; }

    let excluded = hosts.iter().map(|host| format!("~{}", host.to_ascii_lowercase())).collect::<Vec<_>>().join("|");
    let to = match destinations {
        Some(value) => format!("to={value}|{excluded}"),
        None => format!("to={excluded}"),
    };
    kept.push(&to);
    Some(format!("{pattern}${}", kept.join(",")))
}
// `$removeparam=name` (uBO: strip a query parameter; `$queryprune` is its older name): kept for a plain parameter name or a `/regex/[i]` (the engine drops a regex it cannot compile; a negated or a
// bare `$removeparam`, which would strip every parameter, is dropped). The engine rewrites top-level navigations with it (see `raijin_adblock_rewrite`). An EXCEPTION (`@@...$removeparam`,
// bare or with a name) is kept in any bounded printable form: the engine ignores it as a filter, but `raijin_adblock_rewrite` reads these lines as "leave this page alone".
fn removeparam_value(option: &str, exception: bool) -> Option<String> {
    if exception && (option == "removeparam" || option == "queryprune") { return Some("removeparam".to_string()); }
    let value = option.strip_prefix("removeparam=").or_else(|| option.strip_prefix("queryprune="))?;
    let plain = !value.is_empty() && value.len() <= 128 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        // uBO's `/regex/[i]` form (no `$`, bounded): the engine compiles it and drops what Rust's regex cannot express (lookaround, back-references)
        || (value.len() >= 3 && value.len() <= 164 && value.starts_with('/') && (value.ends_with('/') || value.ends_with("/i")) && value.bytes().all(|b| (32..=126).contains(&b) && b != b'$'));
    let printable = !value.is_empty() && value.len() <= 256 && value.bytes().all(|b| (32..=126).contains(&b) && b != b'$');
    ((exception && printable) || plain).then(|| format!("removeparam={value}"))
}
// `$csp=<policy>` (uBO: add a Content-Security-Policy to the matching document or frame response; an exception `@@...$csp[=policy]` cancels it). A policy can only restrict, because it is added next
// to the page's own headers (see csp.rs); kept for a bounded printable policy that names no reporting endpoint (`report-uri`/`report-to` would make the browser send the page address to a
// host the list names). The rule must be scoped to a host (`||host...` or `domain=`): the shell only intercepts documents of the hosts the rules name, never every document.
fn csp_option(option: &str, exception: bool) -> Option<String> {
    if exception && option == "csp" { return Some("csp".to_string()); }
    let value = option.strip_prefix("csp=")?;
    let lower = value.to_ascii_lowercase();
    let ok = !value.is_empty() && value.len() <= 512 && value.bytes().all(|b| (32..=126).contains(&b) && b != b'$') && !lower.contains("report-uri") && !lower.contains("report-to");
    ok.then(|| format!("csp={value}"))
}
fn csp_scoped(pattern: &str, options: &[String]) -> bool {
    let p = pattern.strip_prefix("@@").unwrap_or(pattern);
    (p.starts_with("||") && p.len() > 3) || options.iter().any(|o| o.starts_with("domain=") && o.len() > 7)
}
// uBO's `reason=<text>` only labels a rule for its blocked page. The engine has no such option, so the whole rule used to be dropped (scam and
// phishing domains among them). The label is removed; a quoted one may hold commas. `reason=tracker` rules stay out: they block navigating to
// affiliate and click-tracking hosts, which uBO lets the user proceed through and the shell's blocked page does not.
fn strip_reason(line: &mut String) -> bool {
    let Some(at) = line.find(",reason=").or_else(|| line.find("$reason=")) else { return true };
    let start = at + ",reason=".len();
    let rest = &line[start..];
    let end = match rest.strip_prefix('"') { Some(q) => match q.find('"') { Some(e) => start + e + 2, None => return false }, None => start + rest.find(',').unwrap_or(rest.len()) };
    if line[start..end].trim_matches('"') == "tracker" || !(end == line.len() || line.as_bytes()[end] == b',') { return false; }
    let dollar = line.as_bytes()[at] == b'$';
    // `$reason=x,doc` keeps its `$`; `,reason=x` and a lone `$reason=x` go with their separator
    if dollar && end < line.len() { line.replace_range(at + 1..end + 1, ""); } else { line.replace_range(at..end, ""); }
    true
}
// Adblock Plus writes a stand-in as `$rewrite=abp-resource:<name>`; these are the names this build has a stand-in for.
fn abp_resource(name: &str) -> Option<&'static str> {
    match name { "blank-mp4" => Some("noopmp4-1s"), "blank-mp3" => Some("noopmp3-0.1s"), "blank-js" => Some("noopjs"), _ => None }
}
// Filter lists sometimes write an ordinary identifier character as a CSS hex escape (`#\5f iCD` is `#_iCD`), which the selector checks refuse for
// its backslash. Only escapes of letters, `_` and `-` are written out (a digit can need the escape); every other escape stays and is refused.
fn plain_escapes(line: &str) -> Option<String> {
    let (at, marker) = match (line.find("#@#"), line.find("##")) { (Some(a), _) => (a, 3), (None, Some(a)) => (a, 2), _ => return None };
    let (head, selector) = line.split_at(at + marker);
    if !selector.contains('\\') { return None; }
    let mut out = head.to_string(); let mut rest = selector;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]); let tail = &rest[i + 1..];
        let digits = tail.bytes().take(6).take_while(u8::is_ascii_hexdigit).count();
        let decoded = u32::from_str_radix(&tail[..digits], 16).ok().and_then(char::from_u32).filter(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '-'))?;
        out.push(decoded); rest = &tail[digits..]; rest = rest.strip_prefix(' ').unwrap_or(rest);
    }
    out.push_str(rest); Some(out)
}
fn try_options(line: &mut String) -> bool {
    // `$urlskip=<steps>` rules (skip a tracking hop) are kept exactly as written: the general engine ignores the unknown option, and the engine's
    // urlskip table reads them (raijin-adblock/src/urlskip.rs). Their step lists may contain commas and spaces, so they are not split here.
    if line.contains("urlskip=") || line.contains("uritransform=") { return line.len() <= 2048 && !line.starts_with("@@") && !line.chars().any(char::is_control); }
    // `$uritransform=/regex/replacement/` the same way (raijin-adblock/src/uritransform.rs): its value carries `$`, `,` and `/` escapes.
    // A `$` inside a trailing `removeparam=/regex/` is the end-of-text anchor, not the start of the options: it is written `\z` (the same in a regex without multi-line mode) so the options are found.
    if let Some(r) = line.find("removeparam=/").filter(|r| line[*r..].ends_with('/') || line[*r..].ends_with("/i")) {
        let start = r + "removeparam=/".len(); let mut out = String::new(); let mut escaped = false;
        for c in line[start..].chars() { if escaped { out.push(c); escaped = false; } else if c == '\\' { out.push(c); escaped = true; } else if c == '$' { out.push_str("\\z"); } else { out.push(c); } }
        let head = line[..start].to_string(); *line = head + &out;
    }
    if !strip_reason(line) { return false; }
    // a rule that was only a label has no options left
    if !line.contains('$') { return true; }
    let at = line.rfind('$').unwrap();
    if line[at + 1..].split(',').any(|option| option.starts_with("denyallow=")) {
        let Some(projected) = project_denyallow(&line[..at], &line[at + 1..]) else { return false };
        *line = projected;
    }
    let at = line.rfind('$').unwrap(); let mut kept: Vec<String> = Vec::new(); let mut redirect: Option<String> = None; let mut redirect_rule = false;
    for option in line[at + 1..].split(',') {
        let name = option.trim_start_matches('~').split('=').next().unwrap_or("");
        if name == "redirect" && option.starts_with("redirect=") && !line.starts_with("@@") { redirect = Some(option[9..].to_string()); }
        else if name == "redirect-rule" && option.starts_with("redirect-rule=") && !line.starts_with("@@") { redirect = Some(option[14..].to_string()); redirect_rule = true; }
        // `_`, `__`, ... is uBO's no-op option (it separates long option lists)
        else if !option.is_empty() && option.bytes().all(|b| b == b'_') {}
        else if let Some(resource) = option.strip_prefix("rewrite=abp-resource:") { if line.starts_with("@@") { return false; } match abp_resource(resource) { Some(r) => redirect = Some(r.to_string()), None => return false } }
        else if name == "removeparam" || name == "queryprune" { match removeparam_value(option, line.starts_with("@@")) { Some(v) => kept.push(v), None => return false } }
        else if name == "csp" { match csp_option(option, line.starts_with("@@")) { Some(v) => kept.push(v), None => return false } }
        // The engine has no `elemhide`, and its wrapper turns generic hiding off on EVERY site when one reaches it: the exception becomes the page-scoped `generichide`.
        else if matches!(name, "elemhide" | "ehide") { if !line.starts_with("@@") { return false; } kept.push("generichide".to_string()); }
        // `top=` (uBO: the top-level site) has no engine equivalent; the page that makes the request is the top-level site except inside frames, so it becomes `from=` when
        // the rule names no other site limit (then a matching frame of that site elsewhere is covered too). A rule that also names `domain=`/`from=` is dropped as before.
        else if name == "top" && option.starts_with("top=") && !line[at + 1..].split(',').any(|o| o.starts_with("domain=") || o.starts_with("from=")) { kept.push(format!("from={}", &option[4..])); }
        else if OPTIONS.contains(&name) { kept.push(option.to_string()); }
        else { return false; }
    }
    if kept.iter().any(|k| k == "csp" || k.starts_with("csp=")) {
        // The engine refuses a content type on `$csp`, and only ever asks about documents. A block rule loses `doc` (it then covers that host's frames too);
        // an exception loses every document type (it only gets wider).
        let exception = line.starts_with("@@");
        kept.retain(|k| !(matches!(k.as_str(), "doc" | "document") || (exception && matches!(k.as_str(), "subdocument" | "frame"))));
        if !csp_scoped(&line[..at], &kept) { return false; }
    }
    // The rule keeps its `redirect=<resource>`: the engine blocks as before AND can name the stand-in (a blank script, a 1x1 image, a silent clip...)
    // the blocked request is answered with (uBO's redirect-resource semantics; the WPF pipeline reduced these to plain blocks). Native-only divergence.
    if let Some(r) = redirect { if !kept.iter().any(|k| is_resource_type(k)) { match redirect_type(&r) { Some(t) => kept.insert(0, t.to_string()), None => return false } } kept.push(format!("{}={r}", if redirect_rule { "redirect-rule" } else { "redirect" })); }
    *line = if kept.is_empty() { line[..at].to_string() } else { format!("{}${}", &line[..at], kept.join(",")) }; true
}
// Two uBO exception kinds the engine cannot hold as written. They are kept as marked comment lines, which the engine skips and the shell reads (protection.rs):
//  * `@@||host^$cname`: do not uncloak this site's subdomains (cname.rs). As an engine rule the unknown option dropped it.
//  * `@@...$redirect-rule[=r]` / `$redirect[=r]`: no stand-in for this request, which stays blocked. As an engine rule a named one became a full
//    exception that UNBLOCKED the request (adblock-rust files every exception with the general ones), and an unnamed one was rejected.
// Returns None for any other line, Some(None) for one of these that is malformed (dropped), Some(Some(marked line)) otherwise.
pub const CNAME_EXCEPTION: &str = "! raijin cname exception: ";
pub const STANDIN_EXCEPTION: &str = "! raijin stand-in exception: ";
fn marked_exception(line: &str) -> Option<Option<String>> {
    let (pattern, options) = line.strip_prefix("@@")?.rsplit_once('$')?;
    let options: Vec<&str> = options.split(',').collect();
    if options == ["cname"] {
        let host = pattern.strip_prefix("||").and_then(|p| p.strip_suffix('^')).map(str::to_ascii_lowercase);
        let plain = |h: &str| h.len() <= 253 && h.contains('.') && !h.starts_with('.') && !h.ends_with('.') && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        // `google.*` is the site name under any public suffix.
        let valid = |h: &str| match h.strip_suffix(".*") { Some(stem) => !stem.is_empty() && plain(&format!("{stem}.x")), None => plain(h) };
        return Some(host.filter(|h| valid(h)).map(|h| format!("{CNAME_EXCEPTION}{h}")));
    }
    let redirect = |o: &str| matches!(o, "redirect" | "redirect-rule") || o.starts_with("redirect=") || o.starts_with("redirect-rule=");
    if !options.iter().any(|o| redirect(o)) { return None; }
    let rest: Vec<&str> = options.into_iter().filter(|o| !redirect(o)).collect();
    if pattern.is_empty() || (pattern == "*" && rest.is_empty()) { return Some(None); }
    let mut rule = if rest.is_empty() { pattern.to_string() } else { format!("{pattern}${}", rest.join(",")) };
    if rule.contains('$') && (!try_options(&mut rule) || rule.contains("redirect") || rule.contains("csp") || rule.contains("removeparam")) { return Some(None); }
    Some(Some(format!("{STANDIN_EXCEPTION}{rule}")))
}
// `$strict1p` / `$strict3p` (the request's host is / is not the host of the page making it; `1p`/`3p` compare sites): the engine has no such
// option, so the rule without it is kept as a marked line for a small engine whose matches the shell keeps only when the hosts compare as the
// option says (protection.rs). Exceptions and rules naming both are dropped.
pub const STRICT1P: &str = "! raijin strict1p: ";
pub const STRICT3P: &str = "! raijin strict3p: ";
fn marked_strict(line: &str) -> Option<Option<String>> {
    let at = line.rfind('$')?;
    let options: Vec<&str> = line[at + 1..].split(',').collect();
    let (one, three) = (options.contains(&"strict1p"), options.contains(&"strict3p"));
    if !one && !three { return None; }
    if (one && three) || line.starts_with("@@") { return Some(None); }
    let rest: Vec<&str> = options.into_iter().filter(|o| *o != "strict1p" && *o != "strict3p").collect();
    let mut rule = if rest.is_empty() { line[..at].to_string() } else { format!("{}${}", &line[..at], rest.join(",")) };
    if rule.is_empty() || (rule.contains('$') && (!try_options(&mut rule) || rule.contains("redirect") || rule.contains("csp") || rule.contains("removeparam") || rule.contains("urlskip"))) { return Some(None); }
    Some(Some(format!("{}{rule}", if one { STRICT1P } else { STRICT3P })))
}
// Procedural cosmetic rules (#?#) are kept: the engine validates them to a bounded operator set for the page script and ignores the rest (actions, xpath, matches-css).
fn unsafe_line(line: &str) -> bool { line.chars().any(char::is_control) || ["#$#", "#$?#", "##+js", "##^"].iter().any(|m| line.contains(m)) }

// --- Normalize / Version / Combine -------------------------------------------------------------------------------------------
// Adds the "[Adblock" header and a "! Version:" line when a publisher omits them; the version comes from the publisher's own
// "! Last modified:" date, else the HTTP Last-Modified (unix seconds), else `now`.
pub fn normalize(raw: &[u8], last_modified: Option<i64>, now: i64) -> R<Vec<u8>> {
    normalize_with_fallback(raw, last_modified, now, false)
}
const LOCAL_VERSION_MARKER: &str = "! Raijin unversioned supplement";
pub fn normalize_supplement(raw: &[u8], last_modified: Option<i64>, now: i64) -> R<Vec<u8>> {
    normalize_with_fallback(raw, last_modified, now, true)
}
fn normalize_with_fallback(raw: &[u8], last_modified: Option<i64>, now: i64, is_supplement: bool) -> R<Vec<u8>> {
    if raw.len() < 100 || raw.len() > MAX_LIST_BYTES { return invalid("Public list size"); }
    let mut text = String::from_utf8(raw.to_vec()).map_err(|_| Fault::Invalid("Public list encoding".into()))?;
    if !text.starts_with("[Adblock") { text = format!("[Adblock Plus 2.0]\n{text}"); }
    if !text.contains("\n! Version: ") {
        let mut stamp = last_modified;
        for line in text.split('\n').take(40) {
            if let Some(rest) = line.strip_prefix("! Last modified: ") { if let Some(parsed) = parse_date(rest) { stamp = Some(parsed); break; } }
        }
        let at = text.find('\n').map_or(0, |i| i + 1);
        if is_supplement && stamp.is_none() {
            text.insert_str(at, &format!("! Version: 202001010000\n{LOCAL_VERSION_MARKER}\n"));
        } else {
            text.insert_str(at, &format!("! Version: {}\n", stamp_text(stamp.unwrap_or(now))));
        }
    }
    Ok(text.into_bytes())
}
pub fn local_version(data: &[u8]) -> bool {
    data.split(|b| *b == b'\n').nth(2) == Some(LOCAL_VERSION_MARKER.as_bytes())
}
// The "! Version: yyyyMMddHHmm" of a list; a missing, malformed or future (> a day ahead) stamp is refused.
pub fn version(data: &[u8], now: i64) -> R<u64> {
    let bad = || Fault::Invalid("Public list version".into());
    let text = std::str::from_utf8(data).map_err(|_| bad())?;
    let value = text.split('\n').find_map(|l| l.strip_prefix("! Version: ")).map(str::trim).ok_or_else(bad)?;
    if value.len() != 12 || !value.bytes().all(|b| b.is_ascii_digit()) { return Err(bad()); }
    let n = |a: usize, b: usize| value[a..b].parse::<i64>().unwrap();
    let (y, mo, d, h, mi) = (n(0, 4), n(4, 6), n(6, 8), n(8, 10), n(10, 12));
    if !(1..=9999).contains(&y) || !(1..=12).contains(&mo) || d < 1 || d > month_days(y, mo) || h > 23 || mi > 59 { return Err(bad()); }
    if seconds(y, mo, d, h, mi, 0) > now + 86400 { return Err(bad()); }
    Ok(value.parse().unwrap())
}
// The WPF pipeline allowed 8 lists; native carries two more (URLhaus and uBO quick fixes), so the bound is the catalogue size.
const MAX_LISTS: usize = 10;
// uBO's `!#if` blocks: a list carries rules for one browser or another, and only the branches true for this engine (Chromium in WebView2, the desktop
// Edge runtime) are read. `cap_html_filtering` stays unknown on purpose: the shell emulates those `##^` rules, so both branches are kept. A condition naming anything unknown keeps both
// branches, and a list whose blocks do not balance is read whole, as before; `!#include` stays an ignored comment.
fn condition_token(name: &str) -> Option<bool> {
    match name {
        "env_chromium" | "env_edge" | "cap_user_stylesheet" | "ext_ublock" => Some(true),
        "env_firefox" | "env_safari" | "env_mobile" | "env_mv3" | "env_legacy" | "cap_ipaddress" | "ext_ubol" | "ext_abp" | "ext_devbuild" | "adguard" | "false" => Some(false),
        n if n.starts_with("adguard_") => Some(false),
        _ => None,
    }
}
// `a && !b || c` (no parentheses), in three values: None when the answer depends on something unknown.
fn condition(expression: &str) -> Option<bool> {
    let term = |t: &str| { let t = t.trim(); match t.strip_prefix('!') { Some(n) => condition_token(n.trim()).map(|v| !v), None => condition_token(t) } };
    let all = |part: &str| part.split("&&").map(term).fold(Some(true), |a, v| match (a, v) { (Some(false), _) | (_, Some(false)) => Some(false), (Some(true), Some(true)) => Some(true), _ => None });
    expression.split("||").map(all).fold(Some(false), |a, v| match (a, v) { (Some(true), _) | (_, Some(true)) => Some(true), (Some(false), Some(false)) => Some(false), _ => None })
}
// The lines of `text` that apply here, as a mask; None when nothing needs filtering.
fn applicable_lines(text: &str) -> Option<Vec<bool>> {
    if !text.contains("!#if ") { return None; }
    let (mut stack, mut mask): (Vec<(Option<bool>, bool)>, Vec<bool>) = (Vec::new(), Vec::new());
    for line in text.split('\n') {
        let directive = line.trim();
        if let Some(expression) = directive.strip_prefix("!#if ") { if stack.len() >= 8 { return None; } stack.push((condition(expression), false)); }
        else if directive == "!#else" { let top = stack.last_mut()?; if top.1 { return None; } *top = (top.0.map(|v| !v), true); }
        else if directive == "!#endif" { stack.pop()?; }
        mask.push(stack.iter().all(|(v, _)| *v != Some(false)));
    }
    stack.is_empty().then_some(mask)
}
// Merges lists into one sorted, de-duplicated rule file; `minimum[i]` is the distinct rule count list i must reach.
pub fn combine(lists: &[&[u8]], minimum: Option<&[usize]>, now: i64) -> R<Vec<u8>> { combine_trusted(lists, &[], minimum, now) }
// A scriptlet's `/regex/` argument runs in the page, where a repeated group that itself repeats without limit (`(a+)+`) can freeze it. Looked for only in scriptlet rules of lists
// that are not uBlock Origin's (a narrow check against a bad or compromised list, not a proof that a pattern is fast).
fn stalling_pattern(line: &str) -> bool {
    let Some((_, arguments)) = line.split_once("#+js(") else { return false };
    if !arguments.contains('/') { return false; }
    let b = arguments.as_bytes(); let unbounded = |i: usize| match b.get(i) { Some(b'*' | b'+') => true, Some(b'{') => arguments[i + 1..].split_once('}').is_some_and(|(n, _)| n.ends_with(',')), _ => false };
    let (mut groups, mut class, mut i): (Vec<bool>, bool, usize) = (Vec::new(), false, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => { i += 2; continue; }
            b']' if class => class = false,
            _ if class => {}
            b'[' => class = true,
            b'(' => groups.push(false),
            b')' => { let inner = groups.pop().unwrap_or(false); if inner && unbounded(i + 1) { return true; } if let Some(outer) = groups.last_mut() { *outer |= inner; } }
            _ if unbounded(i) => if let Some(group) = groups.last_mut() { *group = true; },
            _ => {}
        }
        i += 1;
    }
    false
}
// `trusted[i]` marks a list hosted by uBlock Origin itself: only those may carry `trusted-*` scriptlets (uBO's own rule: they act on page internals). A trusted line from any other
// list, and any list when `trusted` is shorter than `lists`, is dropped.
pub fn combine_trusted(lists: &[&[u8]], trusted: &[bool], minimum: Option<&[usize]>, now: i64) -> R<Vec<u8>> {
    if lists.is_empty() || lists.len() > MAX_LISTS || minimum.is_some_and(|m| m.len() != lists.len()) { return invalid("Public list count"); }
    let mut retained: HashSet<String> = HashSet::new(); let mut unsupported_scriptlet = false; let mut cancelled_relational: HashSet<String> = HashSet::new(); let mut blocked_hosts: Vec<String> = Vec::new();
    // Where each scriptlet rule was first met: uBlock Origin's own lists first, then list order (used only if the scriptlet table overflows).
    let mut scriptlet_rank: HashMap<String, (bool, usize)> = HashMap::new();
    for (index, data) in lists.iter().enumerate() {
        if data.len() < 100 || data.len() > MAX_LIST_BYTES { return invalid("Public list size"); }
        version(data, now)?;
        if !data.starts_with(b"[Adblock") { return invalid("Public list header"); }
        let text = std::str::from_utf8(data).map_err(|_| Fault::Invalid("Public list version".into()))?;
        let mut coverage: HashSet<u64> = HashSet::new();
        let applies = applicable_lines(text);
        for (number, raw) in text.split('\n').enumerate() {
            if matches!(raw.as_bytes().first(), Some(b'!') | Some(b'[')) { continue; }
            if applies.as_ref().is_some_and(|mask| !mask[number]) { continue; }
            let mut line = raw.trim().to_string();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') { continue; }
            if let Some(converted) = crate::documents::html_filter_to_rmnt(&line) { line = converted; }
            else if line.contains("##^") || line.contains("#@#^") { if line.len() <= 65536 { if let Some(m) = crate::documents::html_filter_marked(&line) { retained.insert(m); } } continue; }
            if scriptlet_candidate(&line) {
                if (line.contains("js(trusted-") || crate::documents::line_requires_trust(&line)) && !trusted.get(index).copied().unwrap_or(false) { continue; }
                if !trusted.get(index).copied().unwrap_or(false) && stalling_pattern(&line) { continue; }
                if scriptlet_parses(&line) { { let r = (!trusted.get(index).copied().unwrap_or(false), index); scriptlet_rank.entry(line.clone()).and_modify(|o| *o = (*o).min(r)).or_insert(r); } retained.insert(line); }
                else if line.contains("#@#+js") && crate::documents::exception_blocks_policy(&line) { let h = crate::documents::line_hosts(&line); if h.is_empty() { unsupported_scriptlet = true; } else { blocked_hosts.extend(h); } }
                continue;
            }
            // Long multi-site rules are ordinary in the public lists (EasyList `##.ad` 4,316, cookie-list `##.cookies` 7,048, uBO `html-load.com` 5,865 chars).
            if len16(&line) > MAX_LINE || unsafe_line(&line) { continue; }
            // `urlskip` and `uritransform` send a request somewhere else: taken only from the same uBlock Origin lists that may carry `trusted-*` scriptlets.
            if (line.contains("urlskip=") || line.contains("uritransform=")) && !trusted.get(index).copied().unwrap_or(false) { continue; }
            // A `#` inside the regex of a `urlskip`/`uritransform` value (`[^\/?#]`) does not make the line cosmetic; any cosmetic separator still does.
            let redirecting = (line.contains("urlskip=") || line.contains("uritransform=")) && !["##", "#@#", "#?#", "#$#", "#%#", "#@?#", "#@$#", "#@%#"].iter().any(|m| line.contains(m));
            if line.contains('#') && !redirecting {
                if let Some(plain) = plain_escapes(&line) { line = plain; }
                if procedural_candidate(&line) { if !procedural_line(&line) { continue; } } else if !safe_cosmetic(&line) {
                    // A relational exception the engine cannot hold cancels the rules with that same selector (it used to switch off every relational rule of every list, 1,451 of them, for 12 exceptions).
                    if let Some(e) = line.find("#@#") { if is_relational(&line[e + 3..]) { cancelled_relational.insert(line[e + 3..].to_string()); } }
                    continue;
                }
            } else if line.contains('$') {
                if let Some(marked) = marked_exception(&line).or_else(|| marked_strict(&line)) { if let Some(m) = marked { retained.insert(m); } continue; }
                if !try_options(&mut line) { continue; }
            }
            if !line.contains('#') { coverage.insert(fnv(&line)); }
            retained.insert(line);
        }
        if coverage.len() < minimum.map_or(1000, |m| m[index]) { return invalid("Sparse individual public list"); }
    }
    if !cancelled_relational.is_empty() { retained.retain(|l| !(is_relational(l) && l.find("##").is_some_and(|at| cancelled_relational.contains(&l[at + 2..])))); }
    if unsupported_scriptlet { retained.retain(|l| !scriptlet_candidate(l)); }
    else {
        // Over the table's bound the lowest-priority scriptlet rules give way instead of every scriptlet being switched off: all exceptions stay (dropping one could
        // re-enable what it cancels), then rules from uBlock Origin's own lists, then list order and text order. The page-side cost stays bounded either way.
        let candidates: Vec<String> = retained.iter().filter(|l| scriptlet_candidate(l)).cloned().collect();
        if candidates.len() > MAX_SCRIPTLET_RULES { retained = keep_scriptlets(retained, candidates, &scriptlet_rank); }
        if !blocked_hosts.is_empty() { retained.retain(|l| !scriptlet_candidate(l) || !crate::documents::hosts_overlap(&crate::documents::line_hosts(l), &blocked_hosts)); }
    }
    let floor = match minimum { Some(m) if m.len() == 1 => 1000.min(m[0]), _ => 1000 };
    if retained.len() < floor { return invalid("Sparse public lists"); }
    let mut sorted: Vec<&String> = retained.iter().collect(); sorted.sort_by(|a, b| cmp16(a, b));
    let size = MARKER.len() + 1 + sorted.iter().map(|r| r.len() + 1).sum::<usize>();
    if size > MAX_RULE_BYTES { return invalid("Combined list size"); }
    let mut out = Vec::with_capacity(size); out.extend_from_slice(MARKER.as_bytes()); out.push(b'\n');
    for rule in sorted { out.extend_from_slice(rule.as_bytes()); out.push(b'\n'); }
    Ok(out)
}
fn fnv(s: &str) -> u64 { s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) }

// --- Rule sets ------------------------------------------------------------------------------------------------------------
// Lines that are network rules (not comments, cosmetic or exceptions): the coverage measure.
pub fn count_network_rules(rules: &[u8]) -> usize {
    rules.split(|b| *b == b'\n').filter(|l| !(l.is_empty() || l[0] == b'!' || l.contains(&b'#') || l.starts_with(b"@@"))).count()
}
pub struct Input { pub spec: &'static Spec, pub data: Vec<u8>, pub version: u64 }
#[derive(Debug)] pub struct Prepared { pub rules: Vec<u8>, pub easy: u64, pub privacy: u64, #[cfg(test)] pub sha256: String, #[cfg(test)] pub network_rules: usize, pub changed: bool, #[cfg_attr(not(test), allow(dead_code))] pub versions: HashMap<String, u64> }
pub fn sha256_upper(data: &[u8]) -> String { crate::protection::sha256_hex(data).to_ascii_uppercase() }
// NativeRuleUpdate.PrepareSet: rollback, coverage-loss and per-list minimum checks, then the combined rule file.
pub fn prepare_set(lists: &[Input], minimums: &HashMap<String, u64>, active_hash: Option<&str>, active_network_rules: usize, now: i64) -> R<Prepared> {
    fn one<'a>(lists: &'a [Input], id: &str, missing: &str) -> R<&'a Input> { let m: Vec<&Input> = lists.iter().filter(|l| l.spec.id == id).collect(); if m.len() == 1 { Ok(m[0]) } else { invalid(missing) } }
    let easy = one(lists, EASYLIST.id, "EasyList required")?; let privacy = one(lists, EASYPRIVACY.id, "EasyPrivacy required")?;
    for list in lists {
        if (list.spec.required || !local_version(&list.data)) && minimums.get(list.spec.id).is_some_and(|m| list.version < *m) {
            return invalid("Publisher version rollback refused");
        }
    }
    let datas: Vec<&[u8]> = lists.iter().map(|l| l.data.as_slice()).collect(); let min: Vec<usize> = lists.iter().map(|l| l.spec.minimum).collect();
    let trusted: Vec<bool> = lists.iter().map(|l| l.spec.id.starts_with("ubo-")).collect();
    let rules = combine_trusted(&datas, &trusted, Some(&min), now)?; let count = count_network_rules(&rules);
    if active_network_rules > 0 && count < active_network_rules / 2 { return invalid("Unexpected filter coverage loss; existing protection retained"); }
    let sha = sha256_upper(&rules); let changed = !active_hash.is_some_and(|h| h.eq_ignore_ascii_case(&sha));
    Ok(Prepared { rules, easy: easy.version, privacy: privacy.version, #[cfg(test)] sha256: sha, #[cfg(test)] network_rules: count, changed, versions: lists.iter().map(|l| (l.spec.id.to_string(), l.version)).collect() })
}
// NativeGenericPolicy.UpgradeLegacy: a cache from before the generic projection gets the bundled generic selectors added.
pub fn upgrade_legacy(rules: &[u8], bundled: impl FnOnce() -> R<Vec<u8>>) -> R<Vec<u8>> {
    for m in [MARKER, EARLIER_MARKER] { if rules.starts_with(format!("{m}\n").as_bytes()) { return Ok(rules.to_vec()); } }
    let text = String::from_utf8_lossy(rules); if text.split('\n').any(|l| l == MARKER || l == EARLIER_MARKER) { return Ok(rules.to_vec()); }
    let seed = bundled()?; let seed = String::from_utf8_lossy(&seed).into_owned();
    let extra: Vec<&str> = seed.split('\n').filter(|x| (x.starts_with("##") && selector(&x[2..])) || (x.starts_with("#@#") && selector(&x[3..]))).collect();
    let next = format!("{MARKER}\n{text}\n{}\n", extra.join("\n"));
    if next.len() > MAX_RULE_BYTES { return invalid("Generic seed bound"); } Ok(next.into_bytes())
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn conditional_blocks_keep_only_this_browsers_rules() {
        let text = "a\n!#if env_firefox\nfirefox\n!#else\nchromium\n!#endif\n!#if env_chromium && !env_mobile\ndesktop\n!#if ext_ubol\nubol\n!#endif\n!#endif\n!#if something_new\nkept\n!#else\nkept too\n!#endif\n  !#if env_safari || env_mobile\nno\n  !#endif\nz";
        let mask = applicable_lines(text).unwrap();
        let rules: Vec<&str> = text.split('\n').zip(mask).filter(|(l, keep)| *keep && !l.trim().starts_with('!')).map(|(l, _)| l).collect();
        assert_eq!(rules, ["a", "chromium", "desktop", "kept", "kept too", "z"]);
        assert!(applicable_lines("||a.example^\n").is_none());
        assert!(applicable_lines("!#if env_firefox\nx").is_none() && applicable_lines("!#endif\n!#if env_firefox\n").is_none() && applicable_lines("!#if env_firefox\n!#else\n!#else\n!#endif\n").is_none());
        assert_eq!((condition("env_firefox || unknown"), condition("env_firefox && unknown"), condition("!(env_firefox)")), (None, Some(false), None));
    }
    #[test] fn supplements_without_publisher_dates_have_clock_independent_bytes() {
        let data = "||somewhere.example^\n".repeat(50);
        let first = normalize_supplement(data.as_bytes(), None, NOW).unwrap();
        let later = normalize_supplement(data.as_bytes(), None, NOW + 8 * 86400).unwrap();
        assert_eq!(first, later);
        assert!(local_version(&first));
        assert!(!local_version(&normalize_supplement(data.as_bytes(), Some(NOW), NOW).unwrap()));
    }
    const NOW: i64 = 1_793_700_000; // 2026-11-03
    fn list(extra: &str, pad: usize) -> Vec<u8> {
        let mut t = String::from("[Adblock Plus 2.0]\n! Version: 202611020000\n"); for i in 0..pad { t.push_str(&format!("||pad{i}.example^\n")); } t.push_str(extra); t.into_bytes()
    }
    fn rules(extra: &str) -> Vec<String> { let out = combine(&[list(extra, 1100).as_slice()], Some(&[1000]), NOW).unwrap(); String::from_utf8(out).unwrap().lines().filter(|l| !l.starts_with("||pad") && !l.starts_with('!')).map(String::from).collect() }
    #[test] fn stamps_and_versions_follow_the_publisher_formats() {
        assert_eq!(stamp_text(1_793_629_380), "202611021423"); assert_eq!(parse_date("Mon, 02 Nov 2026 12:07:29 +0000"), Some(1_793_621_249));
        assert_eq!(parse_date("02 Nov 2026 14:23 UTC"), None); // .NET does not read the text zone "UTC": the HTTP date is used instead
        assert_eq!(parse_date("Tue, 02 Nov 2026 12:00 GMT"), None); // a weekday that does not match the date
        assert_eq!(version(&list("", 5), NOW).unwrap(), 202611020000);
        for bad in ["20261102000", "2026110200000", "abcdefghijkl", "202602300000", "202611022400", "202611020060", "000011020000"] { assert!(version(format!("[Adblock Plus 2.0]\n! Version: {bad}\n").as_bytes(), NOW).is_err(), "{bad}"); }
        assert!(version(b"[Adblock Plus 2.0]\n! Version: 209911020000\n", NOW).is_err()); // more than a day ahead
        assert_eq!(version(b"[Adblock Plus 2.0]\r\n! Version:  202611020000 \r\n", NOW).unwrap(), 202611020000);
    }
    #[test] fn normalize_adds_the_header_and_the_publisher_version() {
        let body = "! Title: t\n! Last modified: Mon, 02 Nov 2026 12:07:29 +0000\n".to_string() + &"||a.example^\n".repeat(20);
        let out = String::from_utf8(normalize(body.as_bytes(), Some(NOW), NOW).unwrap()).unwrap();
        assert!(out.starts_with("[Adblock Plus 2.0]\n! Version: 202611021207\n! Title: t\n"));
        let plain = "||a.example^\n".repeat(20); // no date inside: HTTP Last-Modified, else the fetch time
        assert!(String::from_utf8(normalize(plain.as_bytes(), Some(1_793_000_000), NOW).unwrap()).unwrap().contains("! Version: 202610270000") == false);
        assert!(String::from_utf8(normalize(plain.as_bytes(), None, NOW).unwrap()).unwrap().starts_with(&format!("[Adblock Plus 2.0]\n! Version: {}\n", stamp_text(NOW))));
        assert!(normalize(&[b'a'; 99], None, NOW).is_err()); assert!(normalize(&[0xFF; 200], None, NOW).is_err()); assert!(normalize(&vec![b'a'; MAX_LIST_BYTES + 1], None, NOW).is_err());
    }
    #[test] fn cname_and_stand_in_exceptions_become_marked_lines() {
        let all = |extra: &str| { let out = combine(&[list(extra, 1100).as_slice()], Some(&[1000]), NOW).unwrap(); String::from_utf8(out).unwrap().lines().filter(|l| !l.starts_with("||pad")).map(String::from).collect::<Vec<_>>() };
        let r = all("@@||crackle.com^$cname
@@||Google.*^$cname
@@||a.test/x$cname,script
@@||b test^$cname
            @@||ads.test/apstag.js$script,redirect-rule=amazon_apstag.js,domain=video.test
@@*$xhr,redirect-rule,method=head,domain=a.test|b.test
            @@||ga.test/a.js$redirect-rule,script,3p,domain=c.test
@@*$redirect-rule
@@||x.test^$redirect-rule,bogus
");
        for kept in ["! raijin cname exception: crackle.com", "! raijin cname exception: google.*",
            "! raijin stand-in exception: ||ads.test/apstag.js$script,domain=video.test", "! raijin stand-in exception: *$xhr,method=head,domain=a.test|b.test",
            "! raijin stand-in exception: ||ga.test/a.js$script,3p,domain=c.test"] { assert!(r.contains(&kept.to_string()), "{kept}: {r:?}"); }
        // Nothing reaches the engine as an exception that would unblock the request, and malformed or global forms are dropped.
        assert!(!r.iter().any(|l| l.starts_with("@@") || l.contains("bogus") || l.contains("a.test/x") || l.contains("b test")), "{r:?}");
        assert_eq!(r.iter().filter(|l| l.starts_with("! raijin ")).count(), 5, "{r:?}");
    }
    #[test] fn html_filters_become_rmnt_rules_or_marked_lines() {
        let out = combine(&[list(r#"a.test##^script[src*="html-load.com"]
a.test##^script:has-text(adblockDetector)
a.test##^meta[http-equiv="refresh"]
a.test##^responseheader(location)
e.test#@#^script:has-text((window);)
"#, 1100).as_slice()], Some(&[1000]), NOW).unwrap();
        let r: Vec<String> = String::from_utf8(out).unwrap().lines().filter(|l| l.contains(".test")).map(String::from).collect();
        for kept in [r#"! raijin html: a.test##^script[src*="html-load.com"]"#, "a.test##+js(rmnt, script, adblockDetector)", "e.test#@#+js(rmnt, script, (window);)"] { assert!(r.contains(&kept.to_string()), "{kept}: {r:?}"); }
        assert!(!r.iter().any(|l| l.contains("http-equiv") || l.contains("responseheader") || l.starts_with("a.test##^")), "{r:?}");
    }
    #[test] fn strict_party_rules_become_marked_lines() {
        let all = |extra: &str| { let out = combine(&[list(extra, 1100).as_slice()], Some(&[1000]), NOW).unwrap(); String::from_utf8(out).unwrap().lines().filter(|l| l.starts_with("! raijin ") || l.contains(".test")).filter(|l| !l.starts_with("||pad")).map(String::from).collect::<Vec<_>>() };
        let r = all(r"/\/m\/js(?:drive|nom)\.js\b/$script,1p,strict1p
/\.com\/[0-9a-z]{5,8}\.js$/$script,1p,strict3p,match-case,domain=a.test|b.test
*$strict3p,ipaddress=0.0.0.0
@@||c.test^$strict1p
||d.test^$strict1p,strict3p
");
        for kept in [r"! raijin strict1p: /\/m\/js(?:drive|nom)\.js\b/$script,1p", r"! raijin strict3p: /\.com\/[0-9a-z]{5,8}\.js$/$script,1p,match-case,domain=a.test|b.test"] { assert!(r.contains(&kept.to_string()), "{kept}: {r:?}"); }
        assert_eq!(r.iter().filter(|l| l.starts_with("! raijin ")).count(), 2, "{r:?}");
        assert!(!r.iter().any(|l| l.contains("c.test") || l.contains("d.test") || l.contains("ipaddress")), "{r:?}");
    }
    #[test] fn unsafe_and_unsupported_lines_are_dropped_and_options_are_filtered() {
        let kept = rules("||ok.test^$script,third-party\n||bad.test^$bogus\n||r.test^$redirect=noopjs\n||n.test^$redirect=unknownthing\nsite.com##.fine\nsite.com#?#.proc:has-text(Ad)\nsite.com#?#.x:xpath(//x)\nsite.com#?#.y:has-text(a):remove()\n#?#.g:has-text(Ad)\nsite.com##.s:style(height: 1px !important)\nsite.com##.t:style(background: url(x))\nsite.com##.a:xpath(//x)\n");
        assert!(kept.contains(&"||ok.test^$script,third-party".to_string()) && kept.contains(&"||r.test^$script,redirect=noopjs".to_string()) && kept.contains(&"site.com##.fine".to_string()) && kept.contains(&"site.com#?#.proc:has-text(Ad)".to_string()) && kept.contains(&"site.com##.s:style(height: 1px !important)".to_string()) && !kept.iter().any(|l| l.contains("url(x)")) && !kept.iter().any(|l| l.contains("#?#.g:")));
        // xpath and the remove action are kept now (they run in the bundled procedural engine); an unsafe style, a host-less rule and bogus options are not
        assert!(kept.contains(&"site.com#?#.x:xpath(//x)".to_string()) && kept.contains(&"site.com#?#.y:has-text(a):remove()".to_string()) && kept.contains(&"site.com##.a:xpath(//x)".to_string()));
        assert!(!kept.iter().any(|l| l.contains("bogus") || l.contains("unknownthing")));
    }
    #[test] fn a_malformed_attribute_marker_is_dropped_where_wpf_raised() {
        let kept = rules("site.com##.a:has([b=\"])\nsite.com##.a:has([b=\"c\"])\nsite.com##.keep\n");
        assert!(kept.contains(&"site.com##.a:has([b=\"c\"])".to_string()) && kept.contains(&"site.com##.keep".to_string()) && !kept.iter().any(|l| l.ends_with("[b=\"])")));
    }
    #[test] fn scriptlets_exceptions_and_the_sparse_floor_follow_wpf() {
        let kept = rules("a.com##+js(no-fetch-if, ads)\nb.com##+js(rpnt, x, 1)\n");
        assert_eq!(kept, vec!["a.com##+js(no-fetch-if, ads)".to_string()]);
        // an exception for a scriptlet this policy does not implement cannot cancel what it does implement; one it implements but cannot read removes them all
        assert_eq!(rules("a.com##+js(no-fetch-if, ads)\nb.org#@#+js(rpnt, x, 1)\n"), vec!["a.com##+js(no-fetch-if, ads)".to_string()]);
        // an unreadable exception for an implemented action disables rules only for the hosts it names (and their subdomains/parents); with no host it disables them all
        assert_eq!(rules("a.com##+js(no-fetch-if, ads)\nb.org#@#+js(ra, onerror, script:has-text(x))\n"), vec!["a.com##+js(no-fetch-if, ads)".to_string()]);
        assert!(rules("a.com##+js(no-fetch-if, ads)\nb.org##+js(no-fetch-if, ads)\nb.org#@#+js(ra, onerror, script:has-text(x))\n").iter().all(|l| !l.starts_with("b.org")));
        assert!(rules("a.com##+js(no-fetch-if, ads)\n#@#+js(ra, onerror, script:has-text(x))\n").is_empty());
        assert_eq!(combine(&[list("", 900).as_slice()], Some(&[1000]), NOW).unwrap_err(), Fault::Invalid("Sparse individual public list".into()));
        assert!(combine(&[list("", 600).as_slice()], Some(&[500]), NOW).is_ok());
    }
    #[test] fn too_many_scriptlets_drop_the_lowest_priority_not_all() {
        // uBlock Origin's list holds the site fix and an exception; another list overflows the table. Before, every scriptlet was switched off.
        let many: String = (0..MAX_SCRIPTLET_RULES + 50).map(|i| format!("h{i}.com##+js(no-fetch-if, ads)\n")).collect();
        let (a, b) = (list("keep.com##+js(no-fetch-if, ads)\nx.com#@#+js(no-fetch-if, ads)", 1100), list(&many, 1100));
        let out = String::from_utf8(combine_trusted(&[b.as_slice(), a.as_slice()], &[false, true], Some(&[1000, 1000]), NOW).unwrap()).unwrap();
        assert!(out.contains("keep.com##+js(no-fetch-if, ads)") && out.contains("x.com#@#+js(no-fetch-if, ads)"));
        assert_eq!(out.lines().filter(|l| scriptlet_candidate(l)).count(), MAX_SCRIPTLET_RULES);
        // Under the bound nothing changes.
        let few = String::from_utf8(combine_trusted(&[list("h1.com##+js(no-fetch-if, ads)", 1100).as_slice(), a.as_slice()], &[false, true], Some(&[1000, 1000]), NOW).unwrap()).unwrap();
        assert_eq!(few.lines().filter(|l| scriptlet_candidate(l)).count(), 3);
    }
    #[test] fn stalling_scriptlet_patterns_are_refused_from_other_lists() {
        for bad in ["a.com##+js(aopr, x, /(a+)+$/)", "a.com##+js(rmnt, script, /^(\\w+\\s?)*x/)", "a.com##+js(x, /((ab)*c){2,}/)"] { assert!(stalling_pattern(bad), "{bad}"); }
        for good in ["a.com##+js(aopr, ads)", "a.com##+js(rmnt, script, /(?:\\d+\\.){3}\\d+/)", "a.com##+js(x, /^(a|b)+$/)", "a.com##+js(x, /[(a+)]+/)", "a.com##+js(x, /\\(a+\\)+/)", "a.com##.ad:has(a+b)"] { assert!(!stalling_pattern(good), "{good}"); }
    }
    #[test] fn trusted_scriptlets_come_only_from_trusted_lists() {
        let line = "a.com##+js(trusted-set-cookie, k, v)";
        let mk = |extra: &str| list(extra, 1100);
        let (a, b) = (mk(line), mk("b.com##+js(no-fetch-if, ads)"));
        let kept = |trusted: &[bool]| String::from_utf8(combine_trusted(&[a.as_slice(), b.as_slice()], trusted, Some(&[1000, 1000]), NOW).unwrap()).unwrap();
        assert!(kept(&[true, false]).contains("trusted-set-cookie"));
        assert!(!kept(&[false, true]).contains("trusted-set-cookie") && !kept(&[]).contains("trusted-set-cookie"));
        assert!(kept(&[false, false]).contains("no-fetch-if"));
    }
    #[test] fn denyallow_stays_on_the_original_block_rule() {
        let r = rules("*$script,3p,denyallow=google.com|GSTATIC.com,domain=a.test\n");
        assert!(r.contains(&"*$script,3p,domain=a.test,to=~google.com|~gstatic.com".to_string()), "{r:?}");
        assert!(r.iter().all(|line| !line.starts_with("@@")), "{r:?}");
        assert!(rules("$image,3p,denyallow=cdn.test,from=a.test|b.test\n")
            .contains(&"$image,3p,from=a.test|b.test,to=~cdn.test".to_string()));
        assert!(rules("||cdn.test/path$script,to=cdn.test|~assets.cdn.test,denyallow=widget.cdn.test,domain=a.test\n")
            .contains(&"||cdn.test/path$script,domain=a.test,to=cdn.test|~assets.cdn.test|~widget.cdn.test".to_string()));
        for dropped in [
            "*$script,denyallow=g.com,important,domain=a.test",
            "@@*$script,denyallow=g.com,domain=a.test",
            "*$script,denyallow=*.g.com,domain=a.test",
            "*$script,denyallow=g.com/x,domain=a.test",
            "*$script,denyallow=,domain=a.test",
            "*$denyallow=g.com",
            "*$script,denyallow=a.com,denyallow=b.com,domain=a.test",
            "*$script,to=a.com,to=b.com,denyallow=g.com",
        ] {
            assert!(rules(&format!("{dropped}\n")).iter().all(|line| !line.contains("denyallow") && !line.contains("to=~")), "{dropped}");
        }
    }
    #[test] fn ancestor_scriptlet_rules_are_kept() {
        let r = rules("127.0.0.1>>##+js(set-attr, #target, data-anc, true)\nnomatch.example>>##+js(set-attr, #target, data-no, true)\nshort.pe##+js(nostif, '0x)\n");
        assert!(r.iter().any(|l| l.contains("data-anc")) && r.iter().any(|l| l.contains("data-no")) && r.iter().any(|l| l.contains("'0x")), "{r:?}");
    }
    #[test] fn removeparam_and_redirect_rule_lines_are_kept_in_bounded_form() {
        let r = rules("||a.test^$removeparam=utm_source\n||b.test^$queryprune=fbclid,document\n@@||d.test^$removeparam\n@@||e.test^$removeparam=gclid\n@@||i.test^$removeparam=/^ad/\n||f.test/x.js$redirect-rule=noopjs\n@@||g.test/x.js$redirect-rule\n");
        for kept in ["||a.test^$removeparam=utm_source", "||b.test^$removeparam=fbclid,document", "@@||d.test^$removeparam", "@@||e.test^$removeparam=gclid", "@@||i.test^$removeparam=/^ad/", "||f.test/x.js$script,redirect-rule=noopjs"] { assert!(r.contains(&kept.to_string()), "{kept} in {r:?}"); }
        // The stand-in exception is a marked line now (see cname_and_stand_in_exceptions_become_marked_lines), not an engine rule.
        assert!(!r.iter().any(|l| l.starts_with("@@||g.test")));
        for dropped in ["||h.test^$removeparam\n", "||h.test^$removeparam=\n", "||h.test^$removeparam=a$b\n", "||h.test/x$redirect-rule=unknownthing\n"] { assert!(rules(dropped).iter().all(|l| !l.starts_with("||c.test") && !l.starts_with("||h.test")), "{dropped}"); }
    }
    #[test] fn a_relational_exception_cancels_only_the_rules_with_its_selector() {
        let r = rules("a.test##div:has(> a.ad)\nb.test##div:has(> a.ad)\nc.test##p:has(> span.sp)\na.test#@#div:has(> a.ad):has-text(x)\nb.test#@#div:has(> a.ad)\nc.test#@#div[class]:has(>div:first-child:has-text(AD):not(:has(>*)))\n");
        assert!(r.iter().any(|l| l == "c.test##p:has(> span.sp)"), "{r:?}");
        assert!(r.iter().any(|l| l == "b.test#@#div:has(> a.ad)"), "an exception the engine can hold stays an exception: {r:?}");
    }
    #[test] fn output_is_sorted_by_utf16_code_units_like_net() {
        let out = String::from_utf8(combine(&[list("zz.com##.a\n\u{1F600}.example^\n\u{FF21}.example^\n", 1100).as_slice()], Some(&[1000]), NOW).unwrap()).unwrap();
        let (astral, wide) = (out.find("\u{1F600}.example").unwrap(), out.find("\u{FF21}.example").unwrap()); assert!(astral < wide, "a surrogate pair sorts before U+FF21 in UTF-16 order");
    }
    #[test] fn network_rule_counts_and_rollback_refusals() {
        assert_eq!(count_network_rules(b"! c\n||a^\n@@||b^\nx##.y\n\n||c^$script\n"), 2);
        let input = |spec: &'static Spec, v: u64| Input { spec, data: list(&format!("||{}.only^\n", spec.id), 1100), version: v };
        let lists = vec![input(&EASYLIST, 202611020000), input(&EASYPRIVACY, 202611020000)];
        let ok = prepare_set(&lists, &HashMap::new(), None, 0, NOW).unwrap(); assert!(ok.changed && ok.easy == 202611020000);
        assert!(!prepare_set(&lists, &HashMap::new(), Some(&ok.sha256.to_lowercase()), 0, NOW).unwrap().changed);
        assert_eq!(prepare_set(&lists, &HashMap::from([("easylist".to_string(), 202611030000)]), None, 0, NOW).unwrap_err(), Fault::Invalid("Publisher version rollback refused".into()));
        assert!(prepare_set(&lists, &HashMap::new(), None, 1_000_000, NOW).is_err()); // less than half the current network rules
        assert!(prepare_set(&lists[..1], &HashMap::new(), None, 0, NOW).is_err());
    }
    // Generic tag/attribute and class-led complex rules are kept (uBO applies them on every page); generic :has() and unsafe CSS are not.
    #[test] fn generic_complex_cosmetics_are_kept() {
        for keep in ["##ins.adsbygoogle[data-ad-client]", "###gdpr[data-cookies-policy-url]", "##.ad > div", "##[class^=\"amp-ad-\"]", "#@#ins.adsbygoogle[data-ad-slot]", "##.plain"] { assert!(safe_cosmetic(keep), "{keep}"); }
        for drop in ["##.sponsor:has(.x)", "##div{color:red}", "##a[href=\"\\x\"]", "##.x:style(opacity: 0)"] { assert!(!safe_cosmetic(drop), "{drop}"); }
        for keep in ["a.com,tripadvisor.*,b.org##.ad", "~google.*,x.com##.y"] { assert!(safe_cosmetic(keep), "{keep}"); }
        for drop in ["a*.com##.ad", "*.com##.ad", "a.*.com##.ad", "a.com/x##.ad"] { assert!(!safe_cosmetic(drop), "{drop}"); }
        assert!(procedural_line("tripadvisor.*,a.com##.x:has-text(Ad)") && !procedural_line("a*b.com##.x:has-text(Ad)"));
    }
    #[test] fn legacy_caches_get_the_generic_seed() {
        let bundled = || Ok(b"! Raijin generic projection: 1\n##.seed\n#@#.keep\n##div > .no\n||x.test^\n".to_vec());
        let up = String::from_utf8(upgrade_legacy(b"||old.test^\n", bundled).unwrap()).unwrap(); assert!(up.starts_with("! Raijin generic projection: 1\n||old.test^\n") && up.contains("##.seed") && up.contains("#@#.keep") && !up.contains("div > .no"));
        let current = b"! Raijin generic projection: 1\n||new.test^\n"; assert_eq!(upgrade_legacy(current, bundled).unwrap(), current.to_vec());
        // Caches written before the rename keep the earlier first line and are left exactly as they are.
        let earlier = format!("{EARLIER_MARKER}\n||kept.test^\n"); assert_eq!(upgrade_legacy(earlier.as_bytes(), bundled).unwrap(), earlier.as_bytes().to_vec());
        let inside = format!("||a.test^\n{EARLIER_MARKER}\n"); assert_eq!(upgrade_legacy(inside.as_bytes(), bundled).unwrap(), inside.as_bytes().to_vec());
    }
}

// --- Parity with the WPF implementation (opt-in; Test-PublisherParity.ps1 prepares the oracle output) ----------------------------
#[cfg(test)] mod parity {
    use super::*;
    use crate::json::{self, Value};
    use std::path::{Path, PathBuf};
    fn real_now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 }
    fn load(path: &Path) -> Value { json::parse_limited(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())), 256 << 20, 20_000_000).expect("json") }
    fn s<'a>(v: &'a Value, k: &str) -> &'a str { v.get(k).and_then(|x| x.str()).unwrap_or("") }
    fn n(v: &Value, k: &str) -> Option<i64> { v.get(k).and_then(|x| x.num()).map(|x| x as i64) }
    fn batch_list(lines: &[String], pad: usize) -> Vec<u8> {
        let mut t = String::from("[Adblock Plus 2.0]\n! Version: 202611020000\n! Title: fuzz\n");
        for i in 0..pad { t.push_str(&format!("||pad{i}.example^\n")); }
        for l in lines { t.push_str(l); t.push('\n'); } t.into_bytes()
    }
    fn first_difference(a: &[u8], b: &[u8]) -> String {
        let (x, y): (Vec<&str>, Vec<&str>) = (std::str::from_utf8(a).unwrap_or("").lines().collect(), std::str::from_utf8(b).unwrap_or("").lines().collect());
        let (sx, sy): (std::collections::HashSet<&str>, std::collections::HashSet<&str>) = (x.iter().copied().collect(), y.iter().copied().collect());
        let only_rust: Vec<&&str> = x.iter().filter(|l| !sy.contains(**l)).take(5).collect(); let only_oracle: Vec<&&str> = y.iter().filter(|l| !sx.contains(**l)).take(5).collect();
        format!("only in Rust: {only_rust:?}; only in C#: {only_oracle:?}; lengths {} vs {}", a.len(), b.len())
    }
    #[test] #[ignore = "needs the C# oracle output: run tools/development/Test-PublisherParity.ps1"]
    fn rust_matches_the_wpf_pipeline() {
        let dir = PathBuf::from(std::env::var("RAIJIN_PUBLISHER_ORACLE").expect("RAIJIN_PUBLISHER_ORACLE")); let mut report: Vec<String> = Vec::new(); let mut checked = 0usize;
        // 1. Cases: normalize, version, combine, prepare, count, upgrade over the real lists and edge cases.
        let cases = load(&dir.join("cases.json")); let results = load(&dir.join("oracle-out/results.json"));
        for c in cases.arr().unwrap() {
            let name = s(c, "name"); let kind = s(c, "kind"); let at = n(c, "now").unwrap_or(0); let expected = results.get(name).unwrap_or_else(|| panic!("no result for {name}"));
            let lists = c.get("lists").and_then(|l| l.arr()).unwrap_or(&[]); let read = |f: &str| std::fs::read(dir.join(f)).unwrap();
            let oracle_ok = expected.get("ok").and_then(|b| b.bool()).unwrap_or(false);
            let rust: R<(Vec<u8>, String)> = (|| match kind {
                "normalize" => { let l = &lists[0]; normalize(&read(s(l, "file")), n(l, "lastModified"), at).map(|b| (b, String::new())) }
                "version" => version(&read(s(&lists[0], "file")), real_now()).map(|v| (Vec::new(), v.to_string())),
                "combine" => { let datas: Vec<Vec<u8>> = lists.iter().map(|l| read(s(l, "file"))).collect(); let refs: Vec<&[u8]> = datas.iter().map(|d| d.as_slice()).collect(); let min: Vec<usize> = lists.iter().map(|l| n(l, "min").unwrap() as usize).collect(); combine(&refs, Some(&min), real_now()).map(|b| (b, String::new())) }
                "prepare" => {
                    let mut inputs = Vec::new();
                    for l in lists { let sp = spec(s(l, "id")).unwrap(); let data = normalize(&read(s(l, "file")), n(l, "lastModified"), at)?; let v = version(&data, real_now())?; inputs.push(Input { spec: sp, data, version: v }); }
                    let mins: HashMap<String, u64> = match c.get("minimums") { Some(Value::Obj(o)) => o.iter().map(|(k, v)| (k.clone(), v.num().unwrap() as u64)).collect(), _ => HashMap::new() };
                    let active = c.get("activeHash").and_then(|h| h.str());
                    let u = prepare_set(&inputs, &mins, active, n(c, "activeNetworkRules").unwrap_or(0) as usize, real_now())?;
                    let mut v: Vec<String> = u.versions.iter().map(|(k, v)| format!("{k}={v}")).collect(); v.sort();
                    Ok((u.rules, format!("{}|{}|{}|{}|{}|{}", u.easy, u.privacy, u.sha256, u.network_rules, u.changed, v.join(","))))
                }
                "count" => Ok((Vec::new(), count_network_rules(&read(s(&lists[0], "file"))).to_string())),
                "upgrade" => upgrade_legacy(&read(s(&lists[0], "file")), || Ok(read(s(c, "bundled")))).map(|b| (b, String::new())),
                other => panic!("kind {other}"),
            })();
            checked += 1;
            match (&rust, oracle_ok) {
                (Ok((bytes, extra)), true) => {
                    let want = if matches!(kind, "version" | "count") { Vec::new() } else { std::fs::read(dir.join(format!("oracle-out/{name}.bin"))).unwrap() };
                    if *bytes != want { report.push(format!("{name}: bytes differ ({})", first_difference(bytes, &want))); }
                    let ex = expected.get("extra");
                    let want_extra = match kind {
                        "version" => expected.get("version").and_then(|v| v.num()).map(|v| (v as u64).to_string()).unwrap_or_default(),
                        "count" => expected.get("count").and_then(|v| v.num()).map(|v| (v as u64).to_string()).unwrap_or_default(),
                        "prepare" => { let e = ex.unwrap(); let mut v: Vec<String> = match e.get("versions") { Some(Value::Obj(o)) => o.iter().map(|(k, v)| format!("{k}={}", v.num().unwrap() as u64)).collect(), _ => vec![] }; v.sort();
                            format!("{}|{}|{}|{}|{}|{}", n(e, "EasyList").unwrap(), n(e, "EasyPrivacy").unwrap(), s(e, "Sha256"), n(e, "NetworkRules").unwrap(), e.get("Changed").and_then(|b| b.bool()).unwrap(), v.join(",")) }
                        _ => String::new(),
                    };
                    if *extra != want_extra { report.push(format!("{name}: details differ: Rust '{extra}' vs C# '{want_extra}'")); }
                }
                (Err(e), false) => {
                    // Same refusal: the C# message is "<ExceptionType>: <text>" and InvalidData texts were kept identical.
                    let want = s(expected, "error"); if want.starts_with("InvalidDataException") && !want.ends_with(e.message()) { report.push(format!("{name}: refused for another reason: Rust '{}' vs C# '{want}'", e.message())); }
                }
                (Ok(_), false) => report.push(format!("{name}: C# refused ({}) but Rust accepted", s(expected, "error"))),
                (Err(e), true) => report.push(format!("{name}: Rust refused ({}) but C# accepted", e.message())),
            }
        }
        // 2. Fuzz batches: mutated real lines and synthetic rules; C# set aside the lines that make it throw, Rust must drop those.
        let summary = load(&dir.join("oracle-fuzz/fuzz-summary.json")); let mut fuzz_lines = 0usize; let mut throwers = 0usize;
        for b in summary.arr().unwrap() {
            let idx = n(b, "batch").unwrap(); let batch = load(&dir.join(format!("oracle-fuzz/batch{idx}.json")));
            let all: Vec<String> = batch.get("lines").unwrap().arr().unwrap().iter().map(|l| l.str().unwrap().to_string()).collect();
            let thrown: Vec<String> = batch.get("throwers").unwrap().arr().unwrap().iter().map(|l| l.str().unwrap().to_string()).collect();
            let want = std::fs::read(dir.join(format!("oracle-fuzz/batch{idx}.bin"))).unwrap();
            let got = combine(&[batch_list(&all, 1100).as_slice()], Some(&[1000]), real_now());
            fuzz_lines += all.len(); throwers += thrown.len();
            match got { Ok(g) => if g != want { report.push(format!("fuzz batch {idx}: bytes differ ({})", first_difference(&g, &want))); }, Err(e) => report.push(format!("fuzz batch {idx}: Rust refused ({})", e.message())) }
            let pad_only = combine(&[batch_list(&[], 1100).as_slice()], Some(&[1000]), real_now()).unwrap();
            for t in &thrown { match combine(&[batch_list(std::slice::from_ref(t), 1100).as_slice()], Some(&[1000]), real_now()) { Ok(g) if g == pad_only => {}, other => report.push(format!("fuzz: C# throws on {t:?} but Rust did not simply drop it: {:?}", other.map(|g| first_difference(&g, &pad_only)))) } }
        }
        // 3. Dates: the formats publishers use.
        let mut date_mismatch = 0usize; let dates = load(&dir.join("oracle-dates/dates.json"));
        for d in dates.arr().unwrap() { let input = s(d, "input"); let want = n(d, "unix"); let got = parse_date(input); checked += 1; if got != want { date_mismatch += 1; report.push(format!("date {input:?}: Rust {got:?} vs C# {want:?}")); } }
        // 4. Selector, relational and scriptlet decisions per string.
        let lines = load(&dir.join("oracle-lines/lines.json")); let mut policy = 0usize;
        for l in lines.arr().unwrap() {
            let input = s(l, "input"); let b = |k: &str| l.get(k).and_then(|x| x.bool()).unwrap_or(false); policy += 1;
            let got = [("safe", is_safe_selector(input)), ("relational", is_relational(input)), ("generic", selector(input)), ("indexed", indexed_selector(input)), ("scriptlet", scriptlet_parses(input))];
            for (k, v) in got { if v != b(k) { report.push(format!("policy {k} of {input:?}: Rust {v} vs C# {}", b(k))); } }
        }
        println!("parity: {checked} cases, {fuzz_lines} fuzz lines ({throwers} that make the C# code throw), {policy} policy strings, {date_mismatch} date differences");
        assert!(report.is_empty(), "{} differences:\n{}", report.len(), report.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
    }
}

// The URLhaus list ships plain `||host^` rules. uBOL strict-blocks navigations to them, so each plain host rule becomes `||host^$all`
// (every type including the top-level document); everything else (comments, other shapes) is left untouched.
pub fn strict_hosts(raw: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(raw.len() + raw.len() / 8);
    for line in text.split('\n') {
        let t = line.trim_end_matches('\r');
        let host = t.strip_prefix("||").and_then(|r| r.strip_suffix('^'));
        let plain = host.is_some_and(|h| !h.is_empty() && h.len() <= 253 && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')));
        out.push_str(t); if plain { out.push_str("$all"); } out.push('\n');
    }
    out.pop(); out.into_bytes()
}
#[cfg(test)] mod strict_tests {
    use super::strict_hosts;
    #[test] fn only_plain_host_rules_become_strict() {
        let out = String::from_utf8(strict_hosts(b"! Title: x\r\n||bad.example^\r\n||1.2.3.4^\n||a_b-c.example^\n||path.example/x^\n||has.example^$third-party\n@@||ok.example^\n##.ad\n")).unwrap();
        assert_eq!(out, "! Title: x\n||bad.example^$all\n||1.2.3.4^$all\n||a_b-c.example^$all\n||path.example/x^\n||has.example^$third-party\n@@||ok.example^\n##.ad\n");
        assert_eq!(strict_hosts(b"||x.example^"), b"||x.example^$all");
    }
}

#[cfg(test)] mod redirect_tests {
    use super::try_options;
    fn opts(s: &str) -> Option<String> { let mut l = s.to_string(); try_options(&mut l).then_some(l) }
    #[test] fn redirect_options_survive_with_their_type() {
        assert_eq!(opts("||ads.example/a.js$redirect=noopjs").as_deref(), Some("||ads.example/a.js$script,redirect=noopjs"));
        assert_eq!(opts("||ads.example/p.gif$image,redirect=1x1.gif").as_deref(), Some("||ads.example/p.gif$image,redirect=1x1.gif"));
        assert_eq!(opts("||ads.example/v$media,redirect=noopmp4-1s,domain=a.test").as_deref(), Some("||ads.example/v$media,domain=a.test,redirect=noopmp4-1s"));
        assert_eq!(opts("||ads.example/x$redirect=google-ima.js:10").as_deref(), Some("||ads.example/x$script,redirect=google-ima.js:10"));
        assert!(opts("@@||ads.example/a.js$redirect=noopjs").is_none(), "redirect on an exception is still dropped");
        assert_eq!(opts("||ads.example^$third-party").as_deref(), Some("||ads.example^$third-party"));
     }
    #[test] fn reason_labels_noop_options_and_abp_rewrites_keep_their_rule() {
        assert_eq!(opts("||scam.example^$all,reason=malicious").as_deref(), Some("||scam.example^$all"));
        assert_eq!(opts("||scam.example^$doc,reason=\"Not the official site, really\"").as_deref(), Some("||scam.example^$doc"));
        assert_eq!(opts("||scam.example^$reason=malicious,doc").as_deref(), Some("||scam.example^$doc"));
        assert_eq!(opts("||scam.example^$reason=malicious").as_deref(), Some("||scam.example^"));
        assert_eq!(opts("||old.example^$doc,reason=Siehe: https://new.example").as_deref(), Some("||old.example^$doc"));
        assert!(opts("||click.example^$doc,reason=tracker").is_none(), "no unbypassable page on affiliate hosts");
        assert!(opts("||scam.example^$doc,reason=\"unterminated").is_none());
        assert!(opts("||scam.example^$doc,reason=a, b").is_none(), "an unquoted comma leaves an unknown option");
        assert_eq!(opts("/x\\.js$/$script,3p,redirect=noopjs,to=com,_____,from=a.test").as_deref(), Some("/x\\.js$/$script,3p,to=com,from=a.test,redirect=noopjs"));
        assert_eq!(opts("||v.example/a/$rewrite=abp-resource:blank-mp4,domain=a.test").as_deref(), Some("||v.example/a/$media,domain=a.test,redirect=noopmp4-1s"));
        assert_eq!(opts("||v.example/a.js$rewrite=abp-resource:blank-js").as_deref(), Some("||v.example/a.js$script,redirect=noopjs"));
        assert!(opts("||v.example/a$rewrite=abp-resource:unknown").is_none() && opts("||v.example/a$rewrite=/x").is_none() && opts("@@||v.example/a$rewrite=abp-resource:blank-js").is_none());
    }
    #[test] fn elemhide_csp_untyped_stand_ins_and_escapes_are_projected() {
        assert_eq!(opts("@@||a.example^$elemhide").as_deref(), Some("@@||a.example^$generichide"));
        assert_eq!(opts("@@||a.example^$ehide").as_deref(), Some("@@||a.example^$generichide"));
        assert!(opts("||a.example^$elemhide").is_none());
        assert_eq!(opts("||a.example/x^$doc,csp=script-src 'none'").as_deref(), Some("||a.example/x^$csp=script-src 'none'"));
        assert_eq!(opts("@@||a.example/r/$csp,subdocument").as_deref(), Some("@@||a.example/r/$csp"));
        assert_eq!(opts("||a.example/api/$redirect=nooptext").as_deref(), Some("||a.example/api/$xmlhttprequest,redirect=nooptext"));
        for json in ["noopjson", "noop.json"] { assert_eq!(opts(&format!("||a.example/api/$redirect={json}")), Some(format!("||a.example/api/$xmlhttprequest,redirect={json}")), "a JSON stand-in is not a script"); }
        assert_eq!(super::plain_escapes("a.test###\\5f iCD").as_deref(), Some("a.test###_iCD"));
        assert_eq!(super::plain_escapes("a.test#@#.x\\5f\\2d y").as_deref(), Some("a.test#@#.x_-y"));
        for kept in ["a.test##.H\\(400px\\)", "a.test##.a\\31 b", "a.test##.a\\7b x", "||a.example^", "a.test##.plain"] { assert!(super::plain_escapes(kept).is_none(), "{kept}"); }
    }
    #[test] fn uritransform_rules_with_a_hash_in_their_regex_reach_the_rules() {
        let rule = "/dp/*/ref=$doc,uritransform=/\\/ref=[^\\/?#]+//,to=www.amazon.com";
        let out = String::from_utf8(super::combine_trusted(&[format!("[Adblock Plus 2.0]\n! Version: 202611020000\n{}{rule}\na.test#@#+js(uritransform=x)\n", (0..1100).map(|i| format!("||pad{i}.example^\n")).collect::<String>()).as_bytes()], &[true], Some(&[1000]), 1_793_700_000).unwrap()).unwrap();
        assert!(out.lines().any(|l| l == rule), "kept verbatim");
        assert!(!out.lines().any(|l| l.contains("+js(uritransform")), "a cosmetic line naming the option is not taken as a network rule");
    }
    #[test] fn only_trusted_lists_may_redirect_a_navigation() {
        let rule = "||go.example^$urlskip=?url";
        let has = |trusted: &[bool]| String::from_utf8(super::combine_trusted(&[format!("[Adblock Plus 2.0]\n! Version: 202611020000\n{}{rule}\n", (0..1100).map(|i| format!("||pad{i}.example^\n")).collect::<String>()).as_bytes()], trusted, Some(&[1000]), 1_793_700_000).unwrap()).unwrap().lines().any(|l| l == rule);
        assert!(has(&[true]) && !has(&[false]) && !has(&[]));
    }
    // uBO `$popup` rules reach the engine (website_popups::listed), with their exceptions and other options.
    #[test] fn popup_rules_are_kept() {
        assert_eq!(opts("||ads.example^$popup,third-party").as_deref(), Some("||ads.example^$popup,third-party"));
        assert_eq!(opts("@@||pay.example^$popup,domain=shop.test").as_deref(), Some("@@||pay.example^$popup,domain=shop.test"));
    }
}
#[cfg(test)] mod urlskip_tests {
    use super::try_options;
    fn opts(s: &str) -> Option<String> { let mut l = s.to_string(); try_options(&mut l).then_some(l) }
    #[test] fn urlskip_rules_are_kept_verbatim_with_their_commas_and_spaces() {
        for rule in ["||go.example/click*^url=http$doc,urlskip=?url", "||t.example/$urlskip=/\\/([a-z]{1,3})\\// -uricomponent +https", "/^https?:\\/\\/[a-z]+\\.x\\.example\\/c\\/(\\d+)/$doc,to=com|io,urlskip=?u"] { assert_eq!(opts(rule).as_deref(), Some(rule)); }
        assert!(opts("@@||go.example^$urlskip=?url").is_none() && opts("||go.example^$urlskip=?u\u{7}").is_none());
        for rule in ["/dp/*/ref=$doc,uritransform=/\\/ref=[^\\/?#]+//,to=www.amazon.com", "||vw.mangaz.com/navi/$doc,uritransform=/navi(\\/\\d+)/virgo\\/view\\$1/"] { assert_eq!(opts(rule).as_deref(), Some(rule)); }
        assert!(opts("@@||a.test^$uritransform").is_none());
        assert_eq!(opts("/^https:\\/\\/[a-z]{8}\\.com\\/a\\.js$/$script,3p,match-case,top=avtub.net|vidara.*").as_deref(), Some("/^https:\\/\\/[a-z]{8}\\.com\\/a\\.js$/$script,3p,match-case,from=avtub.net|vidara.*"));
        assert!(opts("||a.test^$script,top=b.test,domain=c.test").is_none());
    }
}#[cfg(test)] mod csp_tests {
    use super::try_options;
    fn opts(s: &str) -> Option<String> { let mut l = s.to_string(); try_options(&mut l).then_some(l) }
    #[test] fn csp_rules_are_kept_only_when_scoped_to_a_host_and_without_reporting() {
        assert_eq!(opts("||site.example^$csp=worker-src 'none'").as_deref(), Some("||site.example^$csp=worker-src 'none'"));
        assert_eq!(opts("*$csp=script-src 'self',domain=a.example|b.example").as_deref(), Some("*$csp=script-src 'self',domain=a.example|b.example"));
        assert_eq!(opts("@@||site.example^$csp").as_deref(), Some("@@||site.example^$csp"));
        assert_eq!(opts("@@||site.example^$csp=worker-src 'none'").as_deref(), Some("@@||site.example^$csp=worker-src 'none'"));
        assert!(opts("$csp=script-src 'none'").is_none(), "an unscoped policy would need every document intercepted");
        assert!(opts("||site.example^$csp=default-src 'none'; report-uri https://x.example/r").is_none());
        assert!(opts("||site.example^$csp=").is_none());
    }
    #[test] fn a_trailing_end_anchor_in_a_removeparam_regex_does_not_break_the_options() {
        assert_eq!(opts(r"||l.example/s/*$xhr,domain=a.example,removeparam=/^((?!formats|profile).)*$/").as_deref(), Some(r"||l.example/s/*$xhr,domain=a.example,removeparam=/^((?!formats|profile).)*\z/"));
    }
    #[test] fn removeparam_accepts_the_regex_form_in_bounded_form() {
        assert_eq!(opts("||x.example^$xhr,removeparam=/^ad/i").as_deref(), Some("||x.example^$xhr,removeparam=/^ad/i"));
        assert_eq!(opts("||x.example^$removeparam=/web_only=/").as_deref(), Some("||x.example^$removeparam=/web_only=/"));
        assert_eq!(opts(r"||x.example^$removeparam=/a$/").as_deref(), Some(r"||x.example^$removeparam=/a\z/"), "a trailing end anchor is written \\z");
        assert!(opts("||x.example^$removeparam=/").is_none());
        assert!(opts("||x.example^$removeparam=~/a/").is_none());
    }
}
// Opt-in measurement tool: combines a directory of the real publisher lists (RAIJIN_LISTS: files named like the catalogue ids, `.txt`) the way the maintenance worker does and writes the rule file (RAIJIN_OUT).
#[cfg(test)] mod combine_dir {
    #[test] #[ignore] fn combine_dir() {
        let (Ok(dir), Ok(out)) = (std::env::var("RAIJIN_LISTS"), std::env::var("RAIJIN_OUT")) else { return };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let mut raw: Vec<Vec<u8>> = Vec::new(); let mut trusted: Vec<bool> = Vec::new(); let mut minimum: Vec<usize> = Vec::new();
        for spec in super::ALL.iter() {
            let bytes = std::fs::read(std::path::Path::new(&dir).join(format!("{}.txt", spec.id))).unwrap_or_default();
            if bytes.is_empty() { continue; }
            raw.push(super::normalize(&bytes, None, now).unwrap()); trusted.push(spec.id.starts_with("ubo-")); minimum.push(spec.minimum / 2);
        }
        let refs: Vec<&[u8]> = raw.iter().map(Vec::as_slice).collect();
        let rules = super::combine_trusted(&refs, &trusted, Some(&minimum), now).unwrap();
        std::fs::write(out, rules).unwrap();
    }
}
