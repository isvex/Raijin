//! `$uritransform=/regex/replacement/` rules (uBlock Origin): a request matching the rule's pattern goes to the same origin with its path, query and
//! fragment rewritten by the regex (for example Amazon's `/ref=...` tracking segment removed, or a site's `reklama=1` ad flag turned off). Ported from
//! uBO's `transformURL`: the regex runs once over everything after the origin; the result must still start with `/`. The `regex` crate is linear time.
//! A rewrite is refused when its result would be rewritten again (so a redirect can never loop) or would change the origin.
use regex::Regex;

const MAX_URL: usize = 8192;
pub struct Transform { re: Regex, with: String }

// Splits one filter line into (pattern line without the uritransform option, transform). None if the line is not a (supported) uritransform rule.
pub fn parse_line(line: &str) -> Option<(String, Transform)> {
    let line = line.trim();
    if line.starts_with("@@") || line.starts_with('!') || line.contains("##") || line.contains("#@#") || line.len() > 2048 { return None; }
    let key = line.find("uritransform=")?;
    let dollar = line[..key].rfind('$')?;
    let (pattern, before) = (&line[..dollar], line[dollar + 1..key].trim_end_matches(','));
    let rest = &line[key + "uritransform=".len()..];
    // `/regex/replacement/`: three unescaped slashes (a `/` inside a character class does not count).
    let b = rest.as_bytes();
    if b.first() != Some(&b'/') { return None; }
    let (mut cuts, mut i, mut escaped, mut class) = (Vec::new(), 1usize, false, false);
    while i < b.len() && cuts.len() < 2 {
        if escaped { escaped = false; } else if b[i] == b'\\' { escaped = true; } else if b[i] == b'[' && cuts.is_empty() { class = true; } else if b[i] == b']' { class = false; }
        else if b[i] == b'/' && !class { cuts.push(i); }
        i += 1;
    }
    let [mid, end] = cuts[..] else { return None; };
    let after = match &rest[end + 1..] { "" => "", s => s.strip_prefix(',')? };
    // An empty regex means the rule's own pattern, which must then be a `/regex/` (uBO).
    let re = match &rest[1..mid] { "" if pattern.len() > 2 && pattern.starts_with('/') && pattern.ends_with('/') => pattern[1..pattern.len() - 1].to_string(), "" => return None, r => unescape(r) };
    let with = replacement(&unescape(&rest[mid + 1..end]))?;
    let re = regex::RegexBuilder::new(&re).size_limit(1 << 20).build().ok()?;
    let mut options: Vec<&str> = [before, after].into_iter().filter(|s| !s.is_empty()).flat_map(|s| s.split(',')).collect();
    if options.iter().any(|o| o.starts_with("uritransform")) { return None; }
    // A pattern-less rule (`$uritransform=...,to=x`) matches any address the other options allow.
    let pattern = if pattern.is_empty() { "*" } else { pattern };
    if options.is_empty() { options.push("doc"); }
    Some((format!("{pattern}${}", options.join(",")), Transform { re, with }))
}
// The filter syntax escapes `$`, `,` and `/` inside an option value; the regex and the replacement are read without those escapes.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len()); let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() { if c == '\\' && matches!(chars.peek(), Some('$' | ',' | '/')) { out.push(chars.next().unwrap()); } else { out.push(c); } }
    out
}
// JavaScript replacement text (`$1`, `$$`) to the regex crate's (`${1}`, `$$`): a JS `$1a` is group 1 then `a`, which the regex crate would read as a group named `1a`.
// Named groups and `$&`-style forms are not used by the lists and are refused rather than guessed.
fn replacement(s: &str) -> Option<String> {
    let (mut out, b) = (String::with_capacity(s.len() + 8), s.as_bytes());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'$' {
            match b.get(i + 1) {
                Some(b'$') => { out.push_str("$$"); i += 2; continue; }
                Some(d) if d.is_ascii_digit() => { out.push_str("${"); out.push(*d as char); out.push('}'); i += 2; continue; }
                _ => return None,
            }
        }
        let ch = s[i..].chars().next()?; out.push(ch); i += ch.len_utf8();
    }
    Some(out)
}
fn origin_len(url: &str) -> Option<usize> {
    let scheme = if url.starts_with("https://") { 8 } else if url.starts_with("http://") { 7 } else { return None; };
    Some(url[scheme..].find(['/', '?', '#']).map_or(url.len(), |at| scheme + at))
}
fn once(url: &str, t: &Transform) -> Option<String> {
    let at = origin_len(url)?;
    let before = &url[at..];
    let after = t.re.replacen(before, 1, t.with.as_str());
    if after == before { return None; }
    let after = if after.starts_with('/') { after.into_owned() } else { format!("/{after}") };
    let out = format!("{}{after}", &url[..at]);
    (out.len() <= MAX_URL && !out.chars().any(char::is_control)).then_some(out)
}
// The rewritten URL, or None when the rule does not change it, the result is not a plain same-origin http(s) URL, or a second pass would change it again.
pub fn apply(url: &str, t: &Transform) -> Option<String> {
    if url.len() > MAX_URL { return None; }
    let out = once(url, t)?;
    if once(&out, t).is_some() || origin_len(&out).map(|n| &out[..n]) != origin_len(url).map(|n| &url[..n]) { return None; }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(line: &str, url: &str) -> Option<String> { let (_, t) = parse_line(line)?; apply(url, &t) }
    #[test] fn list_rules_rewrite_as_ublock_origin_does() {
        assert_eq!(parse_line("||idnes.cz/_servix/media/video.aspx$script,uritransform=/reklama=1/reklama=0/").unwrap().0, "||idnes.cz/_servix/media/video.aspx$script");
        assert_eq!(run("||idnes.cz/_servix/media/video.aspx$script,uritransform=/reklama=1/reklama=0/", "https://www.idnes.cz/_servix/media/video.aspx?a=1&reklama=1").as_deref(), Some("https://www.idnes.cz/_servix/media/video.aspx?a=1&reklama=0"));
        let amazon = "/dp/*/ref=$doc,uritransform=/\\/ref=[^\\/?#]+//,to=www.amazon.com";
        assert_eq!(parse_line(amazon).unwrap().0, "/dp/*/ref=$doc,to=www.amazon.com");
        assert_eq!(run(amazon, "https://www.amazon.com/Thing/dp/B0X/ref=sr_1_1?k=v").as_deref(), Some("https://www.amazon.com/Thing/dp/B0X?k=v"));
        assert_eq!(run("||vw.mangaz.com/navi/$doc,uritransform=/navi(\\/\\d+(?:\\/i:\\d+)?)/virgo\\/view\\$1/", "https://vw.mangaz.com/navi/123/i:4").as_deref(), Some("https://vw.mangaz.com/virgo/view/123/i:4"));
        assert_eq!(run("$uritransform=/#Echobox=[\\d]{10}$//,to=hs.fi", "https://www.hs.fi/a/1#Echobox=1234567890").as_deref(), Some("https://www.hs.fi/a/1"));
        assert_eq!(parse_line("$uritransform=/#Echobox=[\\d]{10}$//,to=hs.fi").unwrap().0, "*$to=hs.fi");
        assert_eq!(run("||upera.shop/ref/$doc,uritransform=/^\\/ref\\/[^\\/]+//", "https://upera.shop/ref/abc").as_deref(), Some("https://upera.shop/"));
        assert_eq!(run("/(.*\\/GetPlaybackResources\\?.*)%2CCuepointPlaylist(.*)/$xhr,uritransform=//$1$2/,domain=www.amazon.com", "https://atv-ps.amazon.com/cdp/catalog/GetPlaybackResources?x=a%2CCuepointPlaylist%2Cb").as_deref(), Some("https://atv-ps.amazon.com/cdp/catalog/GetPlaybackResources?x=a%2Cb"));
    }
    #[test] fn unsafe_or_unreadable_rules_are_refused() {
        // a result that the rule would rewrite again (a loop), a different origin, exceptions, unknown replacement forms, a missing slash
        assert_eq!(run("||a.test^$doc,uritransform=/x/xx/", "https://a.test/x"), None);
        assert_eq!(run("||a.test^$doc,uritransform=/^\\/(.*)/\\/\\/evil.test\\/$1/", "https://a.test/p"), None); // would apply again on its own result
        for bad in ["@@||a.test^$uritransform", "||a.test^$uritransform=/a/$<n>/", "||a.test^$uritransform=/a/b", "||a.test^$uritransform=/(/b/", "||a.test^$uritransform=/a/b/x"] { assert!(parse_line(bad).is_none(), "{bad}"); }
        assert_eq!(run("||a.test^$doc,uritransform=/zzz/y/", "https://a.test/p"), None);
        assert_eq!(run("||a.test^$doc,uritransform=/p/q/", "ftp://a.test/p"), None);
    }
}
#[cfg(test)]
mod live {
    // RAIJIN_LISTS=<folder of downloaded public lists>: every uritransform rule in them is read (the run prints any refused).
    #[test] #[ignore] fn live_rules_parse() {
        let dir = std::env::var("RAIJIN_LISTS").unwrap(); let (mut ok, mut bad) = (0, Vec::new());
        for f in std::fs::read_dir(dir).unwrap() { for l in std::fs::read_to_string(f.unwrap().path()).unwrap().lines().filter(|l| l.contains("uritransform=") && !l.starts_with('!')) {
            if super::parse_line(l).is_some() { ok += 1 } else { bad.push(l.to_string()) } } }
        eprintln!("uritransform parsed {ok}, refused {}: {bad:#?}", bad.len());
    }
}
