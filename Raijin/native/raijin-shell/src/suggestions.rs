// Address-bar suggestions, ported from the WPF shell's Models/AddressSuggestions.cs (same ranking, same popular-site list):
// history plus a short built-in list, with inline completion of the best match. Local only; nothing typed is sent anywhere.
pub const POPULAR: [&str; 45] = [
    "google.com", "youtube.com", "facebook.com", "instagram.com", "x.com", "reddit.com", "wikipedia.org", "amazon.com",
    "twitch.tv", "netflix.com", "github.com", "linkedin.com", "tiktok.com", "discord.com", "spotify.com", "ebay.com",
    "microsoft.com", "apple.com", "outlook.live.com", "mail.google.com", "chatgpt.com", "claude.ai", "bing.com",
    "duckduckgo.com", "search.brave.com", "stackoverflow.com", "imdb.com", "pinterest.com", "walmart.com", "espn.com",
    "cnn.com", "bbc.com", "nytimes.com", "weather.com", "paypal.com", "steamcommunity.com", "store.steampowered.com",
    "roblox.com", "yahoo.com", "zillow.com", "craigslist.org", "quora.com", "medium.com", "hulu.com", "disneyplus.com"];

// Site search shortcuts: "yt cats" searches YouTube for cats. Only these exact keywords followed by a space; each goes straight to
// the site's own search page, so nothing extra is sent to the default search engine. Keywords are short and rarely a search's first word.
pub const SITE_SEARCHES: [(&str, &str, &str); 5] = [
    ("yt", "YouTube", "https://www.youtube.com/results?search_query="),
    ("wiki", "Wikipedia", "https://en.wikipedia.org/w/index.php?search="),
    ("amazon", "Amazon", "https://www.amazon.com/s?k="),
    ("reddit", "Reddit", "https://www.reddit.com/search/?q="),
    ("gh", "GitHub", "https://github.com/search?q="),
];
/// (site name, the search address, the words searched) when the text is "<keyword> <words>".
pub fn site_search(text: &str) -> Option<(&'static str, String, String)> {
    let t = text.trim_start();
    let (word, rest) = t.split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() || rest.len() > 2000 { return None; }
    let &(_, name, base) = SITE_SEARCHES.iter().find(|(k, _, _)| k.eq_ignore_ascii_case(word))?;
    let query: String = rest.bytes().map(|b| match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(), b' ' => "+".into(), _ => format!("%{b:02X}") }).collect();
    Some((name, format!("{base}{query}"), rest.to_string()))
}

// Quick answers: arithmetic typed in the address bar ("12*7", "15% of 80", "(3+4)^2", "250/3") is worked out here, on this PC.
// Numbers, + - * x / ÷ ^ %, parentheses and "% of"; at least one operator between two numbers, so a lone number, a date-like
// "2024-12" (still computed, as in Edge) or an address with letters is not mistaken for maths. Results are rounded to 10 places.
pub fn calculate(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.len() > 120 { return None; }
    let lower = t.to_lowercase();
    if let Some((p, of)) = lower.split_once("% of ") { let (p, of) = (calc_expr(p)?, calc_expr(of)?); return format_number(p / 100.0 * of); }
    if !lower.chars().all(|c| c.is_ascii_digit() || " .,+-*/x×÷^%()".contains(c)) || !lower.chars().any(|c| c.is_ascii_digit()) { return None; }
    let body = lower.trim_start_matches(['-', '(', ' ']);
    if !body.chars().skip_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',').any(|c| "+-*/x×÷^".contains(c)) { return None; } // needs an operator after a number
    format_number(calc_expr(&lower)?)
}
fn format_number(v: f64) -> Option<String> {
    if !v.is_finite() || v.abs() >= 1e15 { return None; }
    let r = (v * 1e10).round() / 1e10;
    let mut s = format!("{r:.10}"); while s.ends_with('0') { s.pop(); } if s.ends_with('.') { s.pop(); }
    Some(if s == "-0" { "0".into() } else { s })
}
fn calc_expr(s: &str) -> Option<f64> {
    let tokens: Vec<char> = s.chars().filter(|c| !c.is_whitespace() && *c != ',').map(|c| match c { 'x' | '×' => '*', '÷' => '/', c => c }).collect();
    let mut p = Calc { t: tokens, i: 0, depth: 0 };
    let v = p.sum()?; if p.i == p.t.len() { Some(v) } else { None }
}
struct Calc { t: Vec<char>, i: usize, depth: u32 }
impl Calc {
    fn peek(&self) -> Option<char> { self.t.get(self.i).copied() }
    fn sum(&mut self) -> Option<f64> { let mut v = self.product()?; while let Some(c @ ('+' | '-')) = self.peek() { self.i += 1; let r = self.product()?; v = if c == '+' { v + r } else { v - r }; } Some(v) }
    fn product(&mut self) -> Option<f64> { let mut v = self.power()?; while let Some(c @ ('*' | '/')) = self.peek() { self.i += 1; let r = self.power()?; v = if c == '*' { v * r } else { if r == 0.0 { return None; } v / r }; } Some(v) }
    fn power(&mut self) -> Option<f64> { let b = self.unary()?; if self.peek() == Some('^') { self.i += 1; let e = self.power()?; return Some(b.powf(e)); } Some(b) }
    fn unary(&mut self) -> Option<f64> { if self.peek() == Some('-') { self.i += 1; return Some(-self.unary()?); } if self.peek() == Some('+') { self.i += 1; } self.postfix() }
    fn postfix(&mut self) -> Option<f64> { let mut v = self.atom()?; while self.peek() == Some('%') { self.i += 1; v /= 100.0; } Some(v) }
    fn atom(&mut self) -> Option<f64> {
        if self.peek() == Some('(') { self.depth += 1; if self.depth > 32 { return None; } self.i += 1; let v = self.sum()?; if self.peek() != Some(')') { return None; } self.i += 1; self.depth -= 1; return Some(v); }
        let start = self.i; while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') { self.i += 1; }
        if start == self.i { return None; }
        self.t[start..self.i].iter().collect::<String>().parse().ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion { pub url: String, pub title: String, pub display: String, pub kind: Kind }
/// Where a suggestion comes from: this profile's history, its favorites or an open tab, or the built-in popular sites.
#[derive(Clone, Copy, Debug, PartialEq)] pub enum Kind { History, Bookmark, Tab, Popular }
// Sites you go to often rank higher (as in Edge): a small bonus by how many different pages of that site are in history, counted once
// per lookup from the history already in memory; nothing extra is stored. 1 page +2.1, 10 pages +7.2, 20 or more +9.
// The site of an address as a slice of it (no copies: this runs over the whole history on every keystroke): "https://www.a.com/x" -> "a.com".
fn site(url: &str) -> &str {
    let mut v = url;
    for scheme in ["https://", "http://"] { if starts(v, scheme) { v = &v[scheme.len()..]; break; } }
    if starts(v, "www.") { v = &v[4..]; }
    host(v)
}
fn site_pages(history: &[crate::history::Entry]) -> std::collections::HashMap<&str, u32> {
    let mut m = std::collections::HashMap::with_capacity(history.len() / 4);
    for (url, _, _) in history { *m.entry(site(url)).or_insert(0) += 1; }
    m
}
fn frequency(pages: &std::collections::HashMap<&str, u32>, url: &str) -> f64 { pages.get(site(url)).map_or(0.0, |&n| ((1.0 + n as f64).ln() * 3.0).min(9.0)) }

// A directory of popular sites, offline: the Majestic Million's top domains (CC BY 3.0, Majestic-12 Ltd), filtered of adult,
// gambling, infrastructure and machine-generated names, in rank order (tools/development/New-PopularSiteDirectory.py).
// Built into the program; nothing is looked up online. Matched only by the start of a domain, so typing never leaves this PC.
const DIRECTORY: &str = include_str!("popular_sites.txt");
const DIRECTORY_MAX: usize = 4;
// Up to `max` directory domains starting with what was typed (two or more characters, no spaces or paths), best ranked first.
pub fn directory(query: &str, max: usize) -> Vec<(&'static str, usize)> {
    let q = query.trim().trim_start_matches("www.");
    if q.len() < 2 || q.len() > 64 || !q.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') { return Vec::new(); }
    DIRECTORY.lines().enumerate().filter(|(_, d)| starts(d, q)).map(|(i, d)| (d, i)).take(max).collect()
}
fn starts(s: &str, prefix: &str) -> bool { s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix) }
fn contains(s: &str, part: &str) -> bool { s.to_lowercase().contains(&part.to_lowercase()) }

// "https://www.youtube.com/watch?v=1" -> "youtube.com/watch?v=1".
pub fn display(url: &str) -> String {
    let mut v = url.trim();
    for scheme in ["https://", "http://"] { if starts(v, scheme) { v = &v[scheme.len()..]; break; } }
    if starts(v, "www.") { v = &v[4..]; }
    if v.ends_with('/') && v.find('/') == Some(v.len() - 1) { v = &v[..v.len() - 1]; }
    v.to_string()
}
fn host(display: &str) -> &str { display.find(['/', '?', '#']).map_or(display, |i| &display[..i]) }
fn web(url: &str) -> bool { (starts(url, "https://") || starts(url, "http://")) && url.len() <= 8192 }

fn score(query: &str, typed: &str, display: &str, title: &str) -> f64 {
    let h = host(display);
    if starts(h, query) { return 100.0 - ((h.len() - query.len()).min(20) as f64) * 0.5; }
    if starts(display, query) { return 90.0; }
    if h.split('.').any(|part| starts(part, query)) { return 70.0; }
    if query.chars().count() >= 2 {
        if title.split([' ', '-', '|', ':', '·', '—', ',']).filter(|w| !w.is_empty()).any(|w| starts(w, typed)) { return 55.0; }
        if query.chars().count() >= 3 && contains(display, query) { return 40.0; }
        if typed.chars().count() >= 3 && contains(title, typed) { return 35.0; }
    }
    0.0
}

// history: newest first, as (url, title, visited); extra: favorites and open tabs as (url, title, kind).
pub fn find(input: &str, history: &[crate::history::Entry], extra: &[(&str, &str, Kind)], max: usize) -> Vec<Suggestion> {
    let typed = input.trim();
    if typed.is_empty() || typed.len() > 300 { return Vec::new(); }
    let query = display(typed);
    // One entry per display form (case and trailing slash ignored), kept at its first-seen position and replaced in place by a better
    // score, exactly as before; the index makes the duplicate check O(1) instead of a rescan of every kept entry per candidate.
    let mut scored: Vec<(Suggestion, f64)> = Vec::new(); let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let pages = site_pages(history);
    let mut consider = |url: &str, title: &str, kind: Kind, recency: f64| {
        if !web(url) { return; }
        let d = display(url);
        let s = score(&query, typed, &d, title);
        if s <= 0.0 { return; }
        let s = s + recency + frequency(&pages, url);
        let key = d.trim_end_matches('/').to_lowercase();
        match seen.get(&key) {
            Some(&i) => { if scored[i].1 < s { scored[i] = (Suggestion { url: url.into(), title: title.into(), display: d, kind }, s); } }
            None => { seen.insert(key, scored.len()); scored.push((Suggestion { url: url.into(), title: title.into(), display: d, kind }, s)); }
        }
    };
    let n = history.len().max(1) as f64;
    for (i, (url, title, _)) in history.iter().enumerate() { consider(url, title, Kind::History, 20.0 * (history.len() - i) as f64 / n); }
    for &(url, title, kind) in extra { consider(url, title, kind, if kind == Kind::Tab { 16.0 } else { 12.0 }); } // Open tabs and favorites: above all but the newest history
    for site in POPULAR { consider(&format!("https://{site}/"), "", Kind::Popular, -5.0); }
    for (site, rank) in directory(&query, DIRECTORY_MAX) { consider(&format!("https://{site}/"), "", Kind::Popular, -8.0 - 4.0 * (rank as f64 / 20_000.0).min(1.0)); } // Below history and the curated list; more popular first
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.display.len().cmp(&b.0.display.len())));
    scored.into_iter().take(max).map(|(s, _)| s).collect()
}

// At most `per_site` rows from one site, keeping the order, up to `max`: one site's many pages no longer push favorites, open tabs
// and other sites out of the list (Edge varies its list the same way).
pub fn varied(found: Vec<Suggestion>, per_site: usize, max: usize) -> Vec<Suggestion> {
    let mut count: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    found.into_iter().filter(|s| { let n = count.entry(host(&s.display).to_ascii_lowercase()).or_insert(0); *n += 1; *n <= per_site }).take(max).collect()
}
// Inline completion: the rest of the best site whose address begins with what was typed ("yout" -> "youtube.com"). Your own sites
// (history, favorites, open tabs) complete before a built-in popular one, as in Edge.
pub fn completion(typed: &str, suggestions: &[Suggestion]) -> Option<String> {
    if typed.is_empty() || typed.chars().any(char::is_whitespace) { return None; }
    let query = display(typed);
    if query.is_empty() { return None; }
    // `display` can also drop a trailing slash ("ü/"), so the cut is not always between two characters.
    let Some((prefix, _)) = typed.len().checked_sub(query.len()).and_then(|at| typed.split_at_checked(at)).filter(|(_, rest)| rest.eq_ignore_ascii_case(&query)) else { return None };
    for s in suggestions.iter().filter(|s| s.kind != Kind::Popular).chain(suggestions.iter().filter(|s| s.kind == Kind::Popular)) {
        let target = if query.contains('/') { s.display.as_str() } else { host(&s.display) };
        if target.len() > query.len() && starts(target, &query) && target.is_char_boundary(query.len()) {
            return Some(format!("{prefix}{query}{}", &target[query.len()..]));
        }
    }
    None
}

#[cfg(test)] mod tests {
    use super::*;

    // Deterministic synthetic history (newest first): realistic hosts and titles, Unicode, duplicate display forms
    // (http/https/www/trailing slash), long paths. Shared by the typing-cost benchmark and the parity tests.
    pub(crate) fn synthetic_history(n: usize) -> Vec<crate::history::Entry> {
        let hosts = ["github.com", "www.youtube.com", "docs.rs", "en.wikipedia.org", "ja.wikipedia.org", "stackoverflow.com", "www.reddit.com", "news.ycombinator.com",
            "www.bbc.co.uk", "developer.mozilla.org", "crates.io", "learn.microsoft.com", "www.amazon.de", "mail.google.com", "www.straße-café.de", "maps.google.com",
            "gitlab.com", "www.twitch.tv", "store.steampowered.com", "www.nytimes.com", "zh.wikipedia.org", "forum.example.org", "blog.rust-lang.org", "www.ebay.com"];
        let words = ["Tutorial", "Release notes", "Straße und Café", "東京 - Wikipedia", "Issue tracker", "Pull request", "Ünïcödé test", "Weekly digest", "How to compile Rust",
            "Résumé – Profil", "Документация", "Video | Watch", "Inbox (3)", "Settings · Account", "Live stream", "Deals of the day"];
        (0..n).map(|i| {
            let h = hosts[(i * 7 + i / 13) % hosts.len()];
            let scheme = if i % 9 == 0 { "http://" } else { "https://" };
            let path = match i % 6 {
                0 if i < 200 => String::new(), 1 if i < 200 => "/".into(), 0 | 1 => format!("/page/{i}"), 2 => format!("/item/{i}"), 3 => format!("/wiki/%E6%9D%B1%E4%BA%AC_{i}"),
                4 => format!("/search?q=rust+compile+error+{i}&page=2&sort=relevance&{}", "x".repeat(200 + i % 300)), _ => format!("/watch?v={:08x}", i * 2654435761usize % 4294967296)
            };
            (format!("{scheme}{h}{path}"), format!("{} {i} - {}", words[i % words.len()], h), 1_790_000_000 - i as u64)
        }).collect()
    }
    // The previous implementation, kept for the parity test.
    fn find_reference(input: &str, history: &[crate::history::Entry], max: usize) -> Vec<Suggestion> {
        let typed = input.trim();
        if typed.is_empty() || typed.len() > 300 { return Vec::new(); }
        let query = display(typed);
        let mut scored: Vec<(Suggestion, f64)> = Vec::new();
        let pages = site_pages(history);
        let mut consider = |url: &str, title: &str, kind: Kind, recency: f64| {
            if !web(url) { return; }
            let d = display(url);
            let s = score(&query, typed, &d, title);
            if s <= 0.0 { return; }
            let s = s + recency + frequency(&pages, url);
            let key = d.trim_end_matches('/').to_lowercase();
            match scored.iter_mut().find(|(e, _)| e.display.trim_end_matches('/').to_lowercase() == key) {
                Some(existing) => { if existing.1 < s { *existing = (Suggestion { url: url.into(), title: title.into(), display: d, kind }, s); } }
                None => scored.push((Suggestion { url: url.into(), title: title.into(), display: d, kind }, s)),
            }
        };
        let n = history.len().max(1) as f64;
        for (i, (url, title, _)) in history.iter().enumerate() { consider(url, title, Kind::History, 20.0 * (history.len() - i) as f64 / n); }
        for site in POPULAR { consider(&format!("https://{site}/"), "", Kind::Popular, -5.0); }
        for (site, rank) in directory(&query, DIRECTORY_MAX) { consider(&format!("https://{site}/"), "", Kind::Popular, -8.0 - 4.0 * (rank as f64 / 20_000.0).min(1.0)); } // Below history and the curated list; more popular first
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.display.len().cmp(&b.0.display.len())));
        scored.into_iter().take(max).map(|(s, _)| s).collect()
    }

    #[test] fn the_indexed_lookup_returns_exactly_what_the_previous_one_did() {
        let mut inputs: Vec<String> = Vec::new();
        for w in ["github.com/rust-lang", "youtube", "zh.wikipedia", "qqzzxx", "tutorial", "straße", "東京", "Résumé", "www.", "http://", "https://www.youtube.com/watch", "WWW.GitHub.COM/", "deals", "inbox (3)", "maps", "a", "x", "ünï", "docs.rs/serde"] {
            for k in 1..=w.len() { if w.is_char_boundary(k) { inputs.push(w[..k].to_string()); } }
        }
        inputs.push(format!("https://stackoverflow.com/search?q=rust+compile+error+4&page=2&sort=relevance&{}", "x".repeat(204)));
        let mut dup = synthetic_history(400); dup.push(("https://GitHub.com/".into(), "Upper".into(), 0)); dup.push(("http://www.github.com".into(), "Www".into(), 0)); dup.push(("https://github.com//".into(), "Slashes".into(), 0));
        for history in [Vec::new(), synthetic_history(300), synthetic_history(2000), dup] {
            for q in &inputs { for max in [1usize, 6, 50] {
                let (a, b) = (find(q, &history, &[], max), find_reference(q, &history, max));
                let key = |v: &[Suggestion]| v.iter().map(|s| (s.url.clone(), s.title.clone(), s.display.clone(), s.kind)).collect::<Vec<_>>();
                assert_eq!(key(&a), key(&b), "{q:?} max={max} history={}", history.len());
                assert_eq!(completion(q, &a), completion(q, &b), "{q:?}");
            } }
        }
    }
    // Opt-in: writes the synthetic history as a profile file (RAIJIN_SYNTH_HISTORY=<path>, RAIJIN_SYNTH_COUNT=<n>), for the typing fixture.
    #[test] #[ignore] fn write_synthetic_history() {
        let path = std::env::var("RAIJIN_SYNTH_HISTORY").expect("RAIJIN_SYNTH_HISTORY"); let n: usize = std::env::var("RAIJIN_SYNTH_COUNT").map_or(2000, |v| v.parse().unwrap());
        let mut text = String::from("RaijinNativeHistory=2\n"); for (u, t, v) in synthetic_history(n) { text.push_str(&format!("{u}\t{v}\t{t}\n")); }
        std::fs::write(path, text).unwrap();
    }
    // Opt-in typing-cost benchmark (cargo test --release -- --ignored typing_cost --nocapture): per call of find + completion, as refresh() runs them.
    #[test] #[ignore] fn typing_cost() {
        fn quantiles(mut v: Vec<f64>) -> (f64, f64) { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); (v[v.len() / 2], v[(v.len() * 95 / 100).min(v.len() - 1)]) }
        let typed_sequence = |w: &str| -> Vec<String> { (1..=w.len()).filter(|k| w.is_char_boundary(*k)).map(|k| w[..k].to_string()).collect() };
        let cases: Vec<(&str, Vec<String>)> = vec![
            ("common prefix g", vec!["g".into()]), ("common prefix gi", vec!["gi".into()]), ("rapid typing github.com/rust", typed_sequence("github.com/rust")),
            ("rapid typing youtube", typed_sequence("youtube")), ("rare prefix zh.", vec!["zh.".into()]), ("complete miss qqzzxx", vec!["qqzzxx".into()]),
            ("title-only tutorial", vec!["tutorial".into()]), ("title-only straße", vec!["straße".into()]), ("backspace github.com/r -> g", { let mut v = typed_sequence("github.com/r"); v.reverse(); v }),
            ("paste long url", vec![format!("https://stackoverflow.com/search?q=rust+compile+error+4&page=2&sort=relevance&{}", "x".repeat(204))]),
        ];
        for (label, n) in [("empty", 0usize), ("typical", 300), ("full", 2000)] {
            let history = synthetic_history(n);
            for (name, inputs) in &cases {
                let mut per = Vec::new(); let mut dir = Vec::new();
                for _ in 0..40 { for q in inputs {
                    let t = std::time::Instant::now(); let found = find(q, &history, &[], 6); let _ = std::hint::black_box(completion(q, &found)); per.push(t.elapsed().as_secs_f64() * 1e6);
                    let t = std::time::Instant::now(); let _ = std::hint::black_box(directory(&display(q.trim()), DIRECTORY_MAX)); dir.push(t.elapsed().as_secs_f64() * 1e6);
                } }
                let (m, p) = quantiles(per.clone()); let (dm, dp) = quantiles(dir);
                eprintln!("BENCH history={label:<7} case={name:<30} n={:<4} find+completion median={m:8.1}us p95={p:8.1}us | directory median={dm:6.1}us p95={dp:6.1}us", per.len());
            }
        }
    }
    #[test] fn the_directory_completes_popular_domains_offline_by_prefix_only() {
        assert!(DIRECTORY.lines().count() >= 10_000 && DIRECTORY.lines().all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')));
        let r = directory("wikip", 4); assert!(!r.is_empty() && r.iter().all(|(d, _)| d.starts_with("wikip")) && r.windows(2).all(|w| w[0].1 < w[1].1));
        assert!(directory("w", 4).is_empty() && directory("you tube", 4).is_empty() && directory("a/b", 4).is_empty());
        assert!(directory("ama", 10).len() <= 10 && directory("www.github", 4).iter().any(|(d, _)| *d == "github.com"));
        let s = find("spotif", &[], &[], 8); assert!(s.iter().any(|x| x.url == "https://spotify.com/" || x.url.starts_with("https://open.spotify.com")));
    }
    #[test] fn favorites_tabs_and_often_visited_sites_rank_and_complete_before_popular_ones() {
        // A favorite and an open tab are suggested with their kind; they outrank a popular site with the same match.
        let extra = [("https://news.example.net/today", "Morning news", Kind::Bookmark), ("https://notes.example.org/", "My notes", Kind::Tab)];
        let found = find("n", &[], &extra, 6);
        assert_eq!(found[0].kind, Kind::Tab); assert_eq!(found[1].kind, Kind::Bookmark);
        assert!(find("morning", &[], &extra, 6).iter().any(|s| s.kind == Kind::Bookmark)); // favorite titles match too
        // Inline fill-in prefers your own site over a popular one, even when the popular one is shorter.
        let mine = [("https://gitea.example.com/", "Gitea", Kind::Bookmark)];
        assert_eq!(completion("git", &find("git", &[], &mine, 6)).as_deref(), Some("gitea.example.com"));
        assert_eq!(completion("git", &find("git", &[], &[], 6)).as_deref(), Some("github.com"));
        // Of two old history sites with the same match, the one with more pages visited ranks first.
        let mut history: Vec<crate::history::Entry> = (0..12).map(|i| (format!("https://often.example.com/p{i}"), String::new(), 0)).collect();
        history.insert(0, ("https://oftener.example.com/".into(), String::new(), 0));
        assert_eq!(host(&find("often", &history, &[], 6)[0].display), "often.example.com");
        // Many pages of one site leave room for others: two rows per site.
        let many: Vec<crate::history::Entry> = (0..8).map(|i| (format!("https://games.example.com/r{i}"), String::new(), 0)).chain([("https://gallery.example.org/".to_string(), String::new(), 0)]).collect();
        let v = varied(find("ga", &many, &[], 18), 2, 6);
        assert_eq!(v.iter().filter(|s| host(&s.display) == "games.example.com").count(), 2); assert!(v.iter().any(|s| host(&s.display) == "gallery.example.org"));
        // Non-web favorites and tabs are never suggested.
        assert!(find("c", &[], &[("chrome://settings", "c", Kind::Tab), ("file:///c:/x", "c", Kind::Bookmark)], 6).iter().all(|s| s.kind == Kind::Popular));
    }
    #[test] fn site_search_keywords_go_to_the_site_search_page_only_with_words_after_them() {
        let (name, url, words) = site_search("yt lofi beats").unwrap();
        assert_eq!((name, url.as_str(), words.as_str()), ("YouTube", "https://www.youtube.com/results?search_query=lofi+beats", "lofi beats"));
        assert_eq!(site_search("WIKI Straße & café").unwrap().1, "https://en.wikipedia.org/w/index.php?search=Stra%C3%9Fe+%26+caf%C3%A9");
        assert!(site_search("yt").is_none() && site_search("yt   ").is_none() && site_search("youtube cats").is_none() && site_search("ytcats").is_none());
    }
    #[test] fn the_calculator_answers_plain_arithmetic_and_ignores_everything_else() {
        for (q, a) in [("12*7", "84"), ("15% of 80", "12"), ("(3+4)^2", "49"), ("250/3", "83.3333333333"), ("2 x 3 + 1", "7"), ("-5+2", "-3"), ("10 ÷ 4", "2.5"), ("1,000 * 3", "3000"), ("2^3^2", "512"), ("50%*4", "2"), ("0.1+0.2", "0.3")] {
            assert_eq!(calculate(q).as_deref(), Some(a), "{q}");
        }
        for q in ["42", "-5", "github.com", "1.2.3.4", "1/0", "rust 2+2", "(1+2", "2+", "", "1e5*2", "9^999"] { assert_eq!(calculate(q), None, "{q}"); }
        let deep = format!("{}1{}", "(".repeat(40), ")".repeat(40)); assert_eq!(calculate(&format!("{deep}+1")), None); // bounded nesting
    }
    #[test] fn ranks_like_the_wpf_shell_and_completes_inline() {
        assert_eq!(display("https://www.youtube.com/"), "youtube.com");
        assert_eq!(display("https://example.com/a/"), "example.com/a/");
        let found = find("yout", &[], &[], 6);
        assert_eq!(found[0].display, "youtube.com");
        assert_eq!(completion("yout", &found).as_deref(), Some("youtube.com"));
        assert_eq!(completion("www.yout", &found).as_deref(), Some("www.youtube.com"));
        assert_eq!(completion("you tube", &found), None);
        // A trailing slash is dropped for the lookup: the rest need not start between two characters (this closed the browser).
        for typed in ["ü/", "東京/", "é.com/", "https://ü/"] { assert_eq!(completion(typed, &found), None, "{typed}"); }
        // History outranks a popular site with the same score, and duplicates collapse.
        let history = vec![("https://mail.example.org/inbox".to_string(), "Inbox".to_string(), 0), ("https://www.youtube.com/".to_string(), "YouTube".to_string(), 0)];
        let found = find("mail", &history, &[], 6);
        assert!(found[0].kind == Kind::History && found[0].display == "mail.example.org/inbox");
        assert_eq!(find("youtube", &history, &[], 6).iter().filter(|s| s.display == "youtube.com").count(), 1);
        // Title words match from two letters; nothing for empty, non-web or oversized input.
        assert!(find("in", &history, &[], 6).iter().any(|s| s.title == "Inbox"));
        assert!(find("", &history, &[], 6).is_empty() && find(&"a".repeat(301), &history, &[], 6).is_empty());
        assert!(find("file", &[("file:///c:/x".into(), "file".into(), 0)], &[], 6).iter().all(|s| s.url != "file:///c:/x"));
    }
}
