//! `$urlskip` rules (uBlock Origin's "skip the tracking hop"): a top-level link such as `https://go.example/click?url=https%3A%2F%2Fshop.example%2Fitem`
//! goes straight to its destination, so the intermediate tracker is never contacted. A rule is a network pattern plus `urlskip=<steps>`; the steps
//! extract the destination from the URL (a query parameter, a regex group, the hash...), and decode it. This is a port of uBO's `urlSkip` algorithm.
//! Regular expressions use the `regex` crate (linear time, no backtracking), the URL is parsed by the `url` crate, and the result must be an
//! http(s) URL; anything that fails at any step means "no skip".
use regex::Regex;
use std::sync::OnceLock;
use url::Url;

// A step's regex, compiled when a link first needs it: about a hundred rules carry one and a session uses few of them.
pub struct LazyRegex { source: String, regex: OnceLock<Option<Regex>> }
impl LazyRegex {
    fn new(source: &str) -> Self { LazyRegex { source: source.to_string(), regex: OnceLock::new() } }
    fn compile(source: &str) -> Option<Regex> { regex::RegexBuilder::new(source).size_limit(1 << 20).build().ok() }
    fn get(&self) -> Option<&Regex> { self.regex.get_or_init(|| Self::compile(&self.source)).as_ref() }
}
// Whether every regex among the steps compiles (tested without keeping it).
pub fn compiles(steps: &[Step]) -> bool { steps.iter().all(|s| !matches!(s, Step::Regex(r) if LazyRegex::compile(&r.source).is_none())) }

pub enum Step { Param(String), Position(usize), Hash, Regex(LazyRegex), Https, Base64, SafeBase64, UriComponent, Blocked }

const MAX_URL: usize = 8192;

// Splits one filter line into (pattern line without the urlskip option, steps). None if the line is not a (supported) urlskip rule.
pub fn parse_line(line: &str) -> Option<(String, Vec<Step>)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('!') || line.contains("##") || line.contains("#@#") || line.contains("#?#") || line.contains("#$#") || line.len() > 2048 { return None; }
    let key = line.find("urlskip=")?;
    let dollar = line[..key].rfind('$')?;
    let pattern = &line[..dollar];
    if pattern.is_empty() || line[dollar + 1..key].contains(' ') { return None; }
    // Options before the urlskip option, then the urlskip value (steps), then any options after it.
    let before = line[dollar + 1..key].trim_end_matches(',');
    let rest = &line[key + "urlskip=".len()..];
    let (mut steps, mut i) = (Vec::new(), 0usize);
    let b = rest.as_bytes();
    loop {
        while i < b.len() && b[i] == b' ' { i += 1; }
        if i >= b.len() || b[i] == b',' { break; }
        let start = i;
        if b[i] == b'/' { // regex token: up to the next unescaped slash
            i += 1; let (mut escaped, mut class) = (false, false);
            while i < b.len() { if escaped { escaped = false; } else if b[i] == b'\\' { escaped = true; } else if b[i] == b'[' { class = true; } else if b[i] == b']' { class = false; } else if b[i] == b'/' && !class { break; } i += 1; }
            if i >= b.len() { return None; }
            i += 1;
        } else { while i < b.len() && b[i] != b' ' && b[i] != b',' { i += 1; } }
        steps.push(parse_step(&rest[start..i])?);
    }
    if steps.is_empty() || steps.len() > 8 { return None; }
    let after = if i < b.len() && b[i] == b',' { &rest[i + 1..] } else { "" };
    let mut options: Vec<&str> = [before, after].into_iter().filter(|s| !s.is_empty()).flat_map(|s| s.split(',')).collect();
    // Top-level documents only: a pattern without an explicit document type does not match a navigation in this engine, so say it (uBO applies urlskip to navigations).
    if !options.iter().any(|o| matches!(*o, "doc" | "document" | "all")) { options.push("doc"); }
    let pattern_line = format!("{pattern}${}", options.join(","));
    Some((pattern_line, steps))
}
fn parse_step(token: &str) -> Option<Step> {
    let c = token.as_bytes().first()?;
    Some(match c {
        b'#' if token == "#" => Step::Hash,
        b'&' => Step::Position(token[1..].parse::<usize>().ok().filter(|n| *n >= 1)?),
        b'?' if token.len() > 1 => Step::Param(token[1..].to_string()),
        b'/' if token.len() > 2 && token.ends_with('/') => Step::Regex(LazyRegex::new(&token[1..token.len() - 1])),
        b'+' if token == "+https" => Step::Https,
        b'-' => match token { "-base64" => Step::Base64, "-safebase64" => Step::SafeBase64, "-uricomponent" => Step::UriComponent, "-blocked" => Step::Blocked, _ => return None },
        _ => return None,
    })
}

// decodeURIComponent: percent escapes must form valid UTF-8, otherwise the step fails.
fn decode_uri_component(s: &str) -> Option<String> {
    let b = s.as_bytes(); let mut out = Vec::with_capacity(b.len()); let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = |c: u8| (c as char).to_digit(16);
            let (h, l) = (hex(*b.get(i + 1)?)?, hex(*b.get(i + 2)?)?); out.push((h * 16 + l) as u8); i += 3;
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8(out).ok()
}
// atob: standard alphabet, padding optional, whitespace ignored; the result is a binary string (each byte one char).
fn atob(s: &str) -> Option<String> {
    let mut bits = 0u32; let mut count = 0u32; let mut out = String::new(); let mut chars = 0usize;
    for c in s.chars().filter(|c| !c.is_ascii_whitespace()) {
        if c == '=' { break; }
        let v = match c { 'A'..='Z' => c as u32 - 'A' as u32, 'a'..='z' => c as u32 - 'a' as u32 + 26, '0'..='9' => c as u32 - '0' as u32 + 52, '+' => 62, '/' => 63, _ => return None };
        bits = bits << 6 | v; count += 6; chars += 1;
        if count >= 8 { count -= 8; out.push(((bits >> count) & 0xFF) as u8 as char); bits &= (1 << count) - 1; }
    }
    if chars % 4 == 1 { return None; }
    Some(out)
}

// The uBO algorithm. `blocked`: the request would be blocked by the filters; such a request is skipped only if a `-blocked` step is present.
pub fn apply(url: &str, blocked: bool, steps: &[Step]) -> Option<String> {
    if url.len() > MAX_URL { return None; }
    let (mut current, mut redirect_blocked) = (url.to_string(), false);
    for step in steps {
        let input = std::mem::take(&mut current);
        current = match step {
            Step::Hash => input.split_once('#').map_or(String::new(), |(_, h)| h.to_string()),
            Step::Position(i) => { let u = Url::parse(&input).ok()?; let name = u.query_pairs().nth(i - 1)?.0.into_owned(); decode_uri_component(&name)? }
            Step::Https => { let s = input.strip_prefix("https://").or_else(|| input.strip_prefix("http://")).unwrap_or(&input); let b = s.as_bytes(); if b.len() >= 4 && (b[0].is_ascii_alphanumeric() || b[0] == b'_' || b[0] == b'-') && &b[1..4] == b"://" { return None; } format!("https://{s}") }
            Step::Base64 => atob(&input)?,
            Step::SafeBase64 => atob(&input.replace('-', "+").replace('_', "/"))?,
            Step::UriComponent => decode_uri_component(&input)?,
            Step::Blocked => { redirect_blocked = true; input }
            Step::Regex(re) => { let m = re.get()?.captures(&input)?; m.get(1)?.as_str().to_string() }
            Step::Param(name) => { let u = Url::parse(&input).ok()?; let v = u.query_pairs().find(|(k, _)| k == name.as_str())?.1.into_owned(); v.replace(' ', "%20") }
        };
        if current.len() > MAX_URL { return None; }
    }
    let dest = Url::parse(&current).ok()?;
    if dest.scheme() != "https" && dest.scheme() != "http" { return None; }
    if blocked && !redirect_blocked { return None; }
    if dest.as_str() == url { return None; }
    Some(dest.as_str().to_string()) // normalised: no raw control characters can reach a header
}

#[cfg(test)] mod tests {
    use super::*;
    fn skip(rule: &str, url: &str) -> Option<String> { let (_, steps) = parse_line(rule).expect("parses"); apply(url, false, &steps) }
    #[test] fn parses_options_around_the_steps_and_keeps_regex_commas() {
        let (p, s) = parse_line("||go.example/click*^url=http$doc,urlskip=?url,to=com|io").unwrap(); assert_eq!(p, "||go.example/click*^url=http$doc,to=com|io"); assert_eq!(s.len(), 1);
        let (p, s) = parse_line("||x.example/$urlskip=/\\/([a-z]{1,3})\\// -uricomponent +https").unwrap(); assert_eq!(p, "||x.example/$doc"); assert_eq!(s.len(), 3);
        assert!(parse_line("||x.example^$doc").is_none() && parse_line("||x.example^$urlskip=").is_none() && parse_line("||x.example^$urlskip=%oops").is_none() && parse_line("example.com##.ad").is_none());
        assert!(!compiles(&parse_line("||x.example^$urlskip=/(/").unwrap().1), "an invalid regex drops the rule");
        let (_, s) = parse_line("||c.example/$doc,urlskip=/([^/]+$)/ -base64").unwrap(); assert_eq!(s.len(), 2, "a slash inside a character class does not end the regex");
    }
    #[test] fn query_parameter_extraction_decodes_and_requires_http() {
        assert_eq!(skip("||go.example^$urlskip=?url", "https://go.example/c?x=1&url=https%3A%2F%2Fshop.example%2Fa%3Fb%3D1").as_deref(), Some("https://shop.example/a?b=1"));
        assert_eq!(skip("||go.example^$urlskip=?url", "https://go.example/c?url=javascript%3Aalert(1)"), None);
        assert_eq!(skip("||go.example^$urlskip=?url", "https://go.example/c?other=1"), None);
        assert_eq!(skip("||go.example^$urlskip=?url", "https://go.example/c?url=not a url"), None);
        assert_eq!(skip("||go.example^$urlskip=?url", "https://go.example/c?url=http%3A%2F%2Fa.example%2F%0D%0Ax").as_deref(), Some("http://a.example/x"), "the URL parser drops raw control characters, so none can reach a header");
    }
    #[test] fn regex_steps_modifiers_and_encodings() {
        assert_eq!(skip("||click.example/CL0/$urlskip=/\\/CL0\\/(http.*?)\\/\\d\\/[a-f0-9-]+\\// -uricomponent", "https://click.example/CL0/https%3A%2F%2Fa.example%2Fp/1/ab-12/").as_deref(), Some("https://a.example/p"));
        assert_eq!(skip("||t.example^$urlskip=?u +https", "https://t.example/?u=a.example/x").as_deref(), Some("https://a.example/x"));
        assert_eq!(skip("||t.example^$urlskip=?u -base64", "https://t.example/?u=aHR0cHM6Ly9hLmV4YW1wbGUvcA").as_deref(), Some("https://a.example/p"));
        assert_eq!(skip("||t.example^$urlskip=?u -safebase64", "https://t.example/?u=aHR0cHM6Ly9hLmV4YW1wbGUvcD8-").as_deref(), Some("https://a.example/p?%3E"), "the result is the normalised URL");
        assert_eq!(skip("||t.example^$urlskip=&1", "https://t.example/?https%3A%2F%2Fa.example%2F&x=1").as_deref(), Some("https://a.example/"));
        assert_eq!(skip("||t.example^$urlskip=#", "https://t.example/p#https://a.example/h").as_deref(), Some("https://a.example/h"));
        assert_eq!(skip("||t.example^$urlskip=?a ?b", "https://t.example/?a=https%3A%2F%2Ft2.example%2F%3Fb%3Dhttps%253A%252F%252Fz.example%252F").as_deref(), Some("https://z.example/"));
    }
    #[test] fn blocked_requests_are_skipped_only_with_the_blocked_modifier() {
        let (_, plain) = parse_line("||t.example^$urlskip=?u").unwrap(); let (_, allow) = parse_line("||t.example^$urlskip=?u -blocked").unwrap();
        let url = "https://t.example/?u=https%3A%2F%2Fa.example%2F";
        assert!(apply(url, true, &plain).is_none() && apply(url, true, &allow).is_some() && apply(url, false, &plain).is_some());
        assert!(apply("https://t.example/?u=https%3A%2F%2Ft.example%2F%3Fu%3Dx", false, &plain).is_some());
        assert!(apply(url, false, &[Step::Param("u".into()), Step::Regex(LazyRegex::new("^(x)$"))]).is_none());
    }
}

#[cfg(test)] mod real_list {
    // Opt-in: RAIJIN_URLSKIP_LIST=<ubo-privacy.txt> cargo test real_list -- --ignored --nocapture
    #[test] #[ignore] fn how_many_real_rules_parse() {
        let Ok(path) = std::env::var("RAIJIN_URLSKIP_LIST") else { return; };
        let text = std::fs::read_to_string(path).unwrap();
        let (mut total, mut ok) = (0, 0); let mut failed = Vec::new();
        for l in text.lines().filter(|l| l.contains("urlskip=")) { total += 1; if super::parse_line(l).is_some_and(|(_, s)| super::compiles(&s)) { ok += 1 } else if failed.len() < 12 { failed.push(l.to_string()); } }
        println!("urlskip lines {total}, parsed {ok}"); for f in failed { println!("  FAIL {f}"); }
    }
}