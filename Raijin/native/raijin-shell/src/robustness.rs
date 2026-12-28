// Mutation robustness: every parser that reads bytes from outside (a page, a list, a store or update server, an imported or
// stored file) is fed damaged versions of valid input. The shell is built with `panic = "abort"`, so a panic in any of them
// is a browser crash. Deterministic (fixed seed), no dependencies; a failure prints the parser and the input that broke it.
// RAIJIN_FUZZ_ROUNDS raises the number of rounds for a longer run.
use std::panic::{AssertUnwindSafe, catch_unwind};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn below(&mut self, n: usize) -> usize { if n == 0 { 0 } else { (self.next() % n as u64) as usize } }
}

const TOKENS: &[&[u8]] = &[
    b"\"", b"\\", b"\\u", b"\\ud800", b"{", b"}", b"[", b"]", b"(", b")", b"<", b">", b",", b":", b"::", b"#", b"##", b"#@#", b"+js", b"##^", b"$", b"/", b"//",
    b"%", b"%%", b"%e", b"?", b"&", b"=", b"@", b"*", b"~", b".", b"..", b"-", b"+", b" ", b"\n", b"\r", b"\t", b"\0", b"\xc3\xa9", b"\xe2\x80\xa8", b"\xf0\x9f\x98\x80",
    b"0", b"9999999999999999999999", b"-1", b"4294967295", b"http://", b"https://", b"blob:", b"xn--", b"!", b"e+", b"null", b"true", b":has(", b":has-text(", b":upward(", b"<A HREF=\"", b"<H3>", b"</DL>",
];

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        let at = rng.below(v.len() + 1);
        match rng.below(8) {
            0 if at < v.len() => v[at] ^= 1 << rng.below(8),
            1 if at < v.len() => v[at] = rng.next() as u8,
            2 => v.truncate(at),
            3 => { let t = TOKENS[rng.below(TOKENS.len())]; v.splice(at..at, t.iter().copied()); }
            4 => { let end = (at + 1 + rng.below(16)).min(v.len()); if at < end { v.drain(at..end); } }
            5 => { let end = (at + 1 + rng.below(32)).min(v.len()); if at < end { let part = v[at..end].to_vec(); for _ in 0..1 + rng.below(8) { v.splice(at..at, part.iter().copied()); } } }
            6 if at + 4 <= v.len() => { let n = [0u32, 1, 0x7fff_ffff, 0xffff_ffff, 0xffff, v.len() as u32][rng.below(6)]; v[at..at + 4].copy_from_slice(&n.to_le_bytes()); }
            _ => { if at < v.len() { v.drain(..at); } }
        }
        if v.len() > 65536 { v.truncate(65536); }
    }
    v
}

fn run(name: &str, seeds: &[&[u8]], parse: impl Fn(&[u8])) {
    let rounds: usize = std::env::var("RAIJIN_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ name.len() as u64);
    for round in 0..rounds {
        let seed = seeds[round % seeds.len()];
        let input = if round < seeds.len() { seed.to_vec() } else { mutate(&mut rng, seed) };
        assert!(catch_unwind(AssertUnwindSafe(|| parse(&input))).is_ok(), "{name} panicked in round {round} on {:?}", String::from_utf8_lossy(&input));
    }
}
fn text(name: &str, seeds: &[&str], parse: impl Fn(&str)) {
    let seeds: Vec<&[u8]> = seeds.iter().map(|s| s.as_bytes()).collect();
    run(name, &seeds, |b| parse(&String::from_utf8_lossy(b)));
}

#[test]
fn json_and_stored_files_survive_damage() {
    text("json", &[r#"{"a":[1,-2.5e3,true,null,"xé😀"],"b":{"c":""}}"#, "[[[[[[[[1]]]]]]]]"], |t| { let _ = crate::json::parse(t); });
    text("probe", &["[0,120.5,1]"], |t| { let _ = crate::discard::parse_probe(t); });
    text("bookmarks", &[r#"{"version":2,"entries":[{"url":"https://a.test/","title":"A","folder":"x"}],"folders":["x"],"order":["f:x"]}"#, r#"[{"url":"https://a.test/","title":"A"}]"#], |t| { let _ = crate::bookmarks::parse_all(t); let _ = crate::bookmarks::from_json(t); });
    text("history", &[r#"[{"Url":"https://a.test/","Title":"A","At":1}]"#, "https://a.test/\tA\t1\n"], |t| { let _ = crate::history::parse(t); });
    text("preferences", &[r#"{"version":1,"theme":2,"blocked":[{"origin":"https://a.test","kind":1}]}"#, "{}"], |t| { let _ = crate::preferences::Values::parse(t); });
    text("dynamic", &["a.test b.test script block\n* c.test 3p allow\n"], |t| { let _ = crate::dynamic::parse(t); });
    text("journal", &[r#"[{"id":"abcdefghijklmnopabcdefghijklmnop","version":"1.0","provider":"chrome"}]"#], |t| { let _ = crate::extupdates::parse_journal(t); });
}

#[test]
fn filter_list_text_survives_damage() {
    text("scriptlet", &["a.test,~b.a.test##+js(set-constant, a.b, true)", "a.test##+js(trusted-set-cookie, n, v, 1day, /, domain, a.test)", "a.test##+js(rmnt, script, \"x,y\")", "a.*##+js(nano-stb, x, 1000, 0.5)", "a.test##+js(href-sanitizer, a[href], ?url)"], |t| {
        let _ = crate::documents::parse_line(t); let _ = crate::documents::line_requires_trust(t); let _ = crate::documents::exception_blocks_policy(t); let _ = crate::documents::line_hosts(t);
    });
    text("html-filter", &["a.test##^script:has-text(ads)", "a.test##^script[src*=\"x\"]:has-text(/a{2}/)"], |t| { let _ = crate::documents::html_filter_to_rmnt(t); let _ = crate::documents::parse_html_filter(t); });
    text("procedural", &["a:matches-css(position: /fix)", "div:has-text(/ad/i):upward(2):style(display: none !important)", "a:matches-css(position: fixed):matches-attr(\"data-x\"=\"y\"):others()", ".a:has(> .b:has-text(x)):watch-attr(class):remove()"], |t| { let _ = crate::documents::compile_procedural(t); });
    text("selector", &["div#a.b[c^=\"d\" i] > e:nth-child(2n+1):not(:has(f))", ".lg\\:flex ~ *:is(a, b)"], |t| { let _ = crate::publisher::is_safe_selector(t); });
    text("date", &["2026-12-16T\u{1F600}0", "2026-12-16T01:02:03+02:00", "16 Dec 2026 10:00 UTC", "Wed, 16 Dec 2026 10:00:00 GMT", "12/16/2026"], |t| { let _ = crate::publisher::parse_date(t); });
    let list = format!("[Adblock Plus 2.0]\n! Last modified: 16 Dec 2026 10:00 UTC\n!#if env_chromium\n||a.test^\n!#endif\na.test##.ad\n{}", "||pad.test^\n".repeat(20));
    text("list", &[&list], |t| { if let Ok(n) = crate::publisher::normalize(t.as_bytes(), None, 1_800_000_000) { let _ = crate::publisher::version(&n, 1_800_000_000); let _ = crate::publisher::combine_trusted(&[&n], &[true], None, 1_800_000_000); } });
}

#[test]
fn addresses_and_server_answers_survive_damage() {
    text("url", &["https://user@a.test:8443/p?utm_source=x&q=1#h", "http://[::1]:80/", "blob:https://a.test/x"], |t| {
        let _ = crate::permissions::web_origin(t); let _ = crate::cname::host_of(t); let _ = crate::cname::with_host(t, "b.test"); let _ = crate::preferences::clean_tracking(t); let _ = crate::browser_import::url(t); let _ = crate::store::listing(t);
    });
    text("store-update", &["<?xml version='1.0'?><gupdate><app appid='abcdefghijklmnopabcdefghijklmnop' status='ok'><updatecheck codebase='https://x.test/a.crx' hash_sha256='00' size='10' version='1.2' status='ok'/></app></gupdate>"], |t| {
        for p in ["chrome", "edge"] { let _ = crate::store::parse_check(t, "abcdefghijklmnopabcdefghijklmnop", p); }
    });
    text("release", &[r#"[{"tag_name":"v0.10.1.0","draft":false,"prerelease":false,"assets":[{"name":"raijin-update.json","browser_download_url":"https://x.test/r/raijin-update.json"}]}]"#], |t| {
        if let Some(v) = crate::json::parse(t) { let _ = crate::appupdate::newest_release(&v, "r", "https://x.test/"); }
    });
    text("envelope", &[r#"{"payload":"aGVsbG8=","signature":"AAAA"}"#], |t| { let _ = crate::appupdate::open_envelope(t.as_bytes(), &[0x30, 0x82]); });
    text("clock", &["2026-12-16T01:02:03Z", "1.2.3.4"], |t| { let _ = crate::appupdate::utc_seconds(t); let _ = crate::appupdate::version(t); let _ = crate::extupdates::version(t); });
}

#[test]
fn typed_addresses_survive_anything() {
    let history: Vec<crate::history::Entry> = vec![("https://www.straße.test/ü/".into(), "Straße – ü".into(), 0), ("https://github.com/a".into(), "A".into(), 1)];
    text("typed", &["github.com/", "https://www.ü.test/ä/", "東京/", "12*(3+4)%", "yt größe", "15% of 80"], |t| {
        let found = crate::suggestions::find(t, &history, &[], 6); let _ = crate::suggestions::completion(t, &found);
        let _ = crate::suggestions::calculate(t); let _ = crate::suggestions::site_search(t); let _ = crate::icons::site_letter(t); let _ = crate::icons::parse(t);
    });
}

#[test]
fn imported_bookmarks_survive_damage() {
    text("html-import", &["<!DOCTYPE NETSCAPE-Bookmark-file-1><DL><DT><H3>f</H3><DL><DT><A HREF=\"https://a.test/?a=1&amp;b=2\" ADD_DATE=\"1\">t &#x41; &#65;</A></DL></DL>"], |t| { let _ = crate::browser_import::parse_html(t); });
    text("chromium-import", &[r#"{"roots":{"bookmark_bar":{"type":"folder","name":"b","children":[{"type":"url","name":"a","url":"https://a.test/","date_added":"13300000000000000"}]}}}"#], |t| { let _ = crate::browser_import::parse_bookmarks(t, "x"); });
}

#[test]
fn archives_and_signed_packages_survive_damage() {
    // A stored (uncompressed) one-file ZIP and a deflated block, built by hand.
    let name = b"manifest.json"; let data = b"{\"name\":\"x\"}"; let crc = crate::zip::crc32(data);
    let mut zip = Vec::new();
    let mut local = vec![0x50, 0x4b, 3, 4, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    local.extend(crc.to_le_bytes()); local.extend((data.len() as u32).to_le_bytes()); local.extend((data.len() as u32).to_le_bytes()); local.extend((name.len() as u16).to_le_bytes()); local.extend([0, 0]); local.extend(name); local.extend(data);
    zip.extend(&local);
    let at = zip.len() as u32;
    let mut central = vec![0x50, 0x4b, 1, 2, 20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    central.extend(crc.to_le_bytes()); central.extend((data.len() as u32).to_le_bytes()); central.extend((data.len() as u32).to_le_bytes()); central.extend((name.len() as u16).to_le_bytes()); central.extend([0u8; 12]); central.extend(0u32.to_le_bytes()); central.extend(name);
    zip.extend(&central);
    zip.extend([0x50, 0x4b, 5, 6, 0, 0, 0, 0, 1, 0, 1, 0]); zip.extend((central.len() as u32).to_le_bytes()); zip.extend(at.to_le_bytes()); zip.extend([0, 0]);
    assert_eq!(crate::zip::entries(&zip).map(|e| e.len()), Ok(1), "the seed archive must be valid");
    run("zip", &[&zip], |b| { if let Ok(list) = crate::zip::entries(b) { for e in list.iter().take(8) { let _ = crate::zip::read(b, e); } } });
    run("inflate", &[&[0x01, 3, 0, 0xfc, 0xff, b'a', b'b', b'c'], &[0x4b, 0x4c, 0x4a, 0x06, 0x00], &[0x05, 0xc0, 0x81, 0x08, 0, 0, 0, 0, 0x20, 0x7f, 0xeb, 0x0b]], |b| { for n in [0, 3, 4096] { let _ = crate::zip::inflate(b, n); } });
    let mut crx = b"Cr24".to_vec(); crx.extend(3u32.to_le_bytes()); crx.extend(10u32.to_le_bytes()); crx.extend([0x12, 8, 0x0a, 2, 1, 2, 0x12, 2, 3, 4]); crx.extend(&zip);
    run("crx", &[&crx], |b| { let _ = crate::crx::verify_crx(b); });
}

#[test]
fn page_and_engine_answers_survive_damage() {
    text("reader", &[r#"{"Title":"T","Byline":"B","Site":"S","Date":"2026-01-02","Rtl":true,"Truncated":false,"Blocks":["1:T","p:First \u00e9 \ud83d\ude00","l:Item","c:let x = 1;\n"]}"#], |t| { if let Some(a) = crate::reader::parse(t) { let _ = crate::reader::rtf(&a, "https://a.test", 0, 1); let _ = crate::reader::minutes(&a); } });
    text("media", &[r#"{"title":"a","artist":"b","paused":false,"ended":false,"duration":1e300,"position":-3,"seekable":true}"#], |t| { if let Some(m) = crate::media::parse(t) { let _ = crate::media::time(m.duration); let _ = crate::media::time(m.position); } });
    text("identity", &[r#"{"userAgent":"Mozilla/5.0 Chrome/159.0.0.0 Safari/537.36 Edg/159.0.0.0","userAgentMetadata":{"brands":[{"brand":"Chromium","version":"159"},{"brand":"Microsoft Edge","version":"159"}],"fullVersionList":[{"brand":"Chromium","version":"159.0.1.2"},{"brand":"Microsoft Edge","version":"159.0.1.2"}],"platform":"Windows"}}"#, r#"{"result":{"value":"{\"ua\":\"x Safari/537.36\",\"h\":{\"brands\":[],\"fullVersionList\":[]}}"}}"#, r#"{"frameTree":{"frame":{"id":"A"}},"executionContextId":7}"#], |t| {
        let _ = crate::identity::header_forms(t); let _ = crate::identity::chrome_params(t); let _ = crate::identity::main_frame(t); let _ = crate::identity::context_id(t); let _ = crate::identity::build(t, "159.0.4402.78");
    });
    text("engine-json", &[r#"{"requestId":"interception-job-1.0","request":{"url":"https://a.test/","postData":"xx\u00e9","headers":{"A":"b"}},"n":[1,2]}"#, r#"{"cssContentSize":{"width":10,"height":1e9},"cssVisualViewport":{"pageX":0,"pageY":1},"data":"aGVsbG8="}"#], |t| {
        let _ = crate::json::parse_without(t, &["postData"]); let _ = crate::csp::request_id(t); let _ = crate::protection::json_string(t, "url"); let _ = crate::capture::parse_metrics(t);
        let wide: Vec<u16> = t.encode_utf16().collect(); if let Some(d) = crate::capture::data_field(&wide) { let _ = crate::capture::b64_decode(d); }
    });
    text("data-url", &["data:text/javascript;base64,YWJjZA==", "data:image/gif;base64,R0lGODlh"], |t| { let _ = crate::protection::parse_data_url(t); });
    run("dns", &[&[0, 0, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 1, b'a', 4, b't', b'e', b's', b't', 0, 0, 1, 0, 1, 0xc0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 4, 1, b'b', 0xc0, 14]], |b| { let _ = crate::cname::parse_answer(b, "a.test"); });
    run("png", &[b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\0\0\0\0"], |b| { let _ = crate::pagetools::valid_png(b); });
}

#[test]
fn links_and_sign_in_addresses_survive_damage() {
    text("link", &["https://accounts.google.com/o/oauth2/v2/auth?client_id=1&redirect_uri=https%3A%2F%2Fa.test%2Fcb&response_type=code", "mailto:a@b.test", "file:///C:/a%20b/\u{e9}.html", "https://user:p@a.test:8443/x", "C:\\a\\b.pdf"], |t| {
        let _ = crate::website_popups::is_sign_in(t, "https://a.test/"); let _ = crate::website_popups::is_sign_in("https://accounts.google.com/", t); let _ = crate::website_popups::redirect_allowed(t, "a.test"); let _ = crate::website_popups::percent_decoded(t); let _ = crate::website_popups::is_gmail_link(t, true, t);
        let _ = crate::external_app::is_external_target(t); let _ = crate::external::local_file_url(t);
        let _ = crate::permissions::without_sign_in(t); let _ = crate::navigation::public_http(t, &[]); let _ = crate::navigation::https(t); let _ = crate::navigation::local_address(t);
        let _ = crate::page_prompts::site_of(t); let _ = crate::pagetools::site_of(t); let _ = crate::permission_manager::parse_site(t); let _ = crate::download_start::suggested_name(t);
        let _ = crate::origin(t); let _ = crate::resolve_input(t, "https://s.test/?q="); let _ = crate::encode(t); let _ = crate::session::address(t); let _ = crate::secure_dns::valid_template(t);
    });
}

#[test]
fn more_stored_files_survive_damage() {
    let session = "RaijinNativeSession=4\nactive\t0\nspace\t1\t0\tWork\ntab\t0\t1\t100\t1\thttps://a.test/\tA\n";
    assert!(crate::session::parse(session).is_some(), "the seed session must be valid");
    text("session", &[session], |t| { let _ = crate::session::checked_body(t); let _ = crate::session::parse(t); });
    text("local-state", &[r#"{"a":{"b":"}\\\""},"dns_over_https":{"mode":"secure","templates":"x"},"protocol_handler":{"allowed_origin_protocol_pairs":{"https://a.test":{"zoommtg":true}}}}"#, "{}"], |t| { let _ = crate::secure_dns::edit(t, "secure", "https://q.test/dns-query"); let pairs = crate::app_links::pairs_in(t); let _ = crate::app_links::without(t, &pairs); });
    text("small-files", &["https://a.test\t120\n", "1,2,3,4,0\n", r#"[{"path":"C:\\a","url":"https://a.test/","state":2}]"#], |t| { let _ = crate::pagetools::parse_site_zooms(t); let _ = crate::window_place::parse(t); let _ = crate::downloads::parse(t); });
    text("filter-state", &[r#"{"version":1,"checked":1800000000,"rules":"aGVsbG8=","easy":202612160000,"privacy":202612160000,"hash":"00"}"#, r#"[{"id":"urlhaus","checked":1800000000,"etag":"\"x\"","hash":"00"}]"#], |t| {
        let b = t.as_bytes(); let _ = crate::filtermaint::parse_cache(b, 1_800_000_000); let _ = crate::filtermaint::parse_supplements(b); let _ = crate::filtermaint::parse_index(b); let _ = crate::filtermaint::parse_attempt(b); let _ = crate::filtermaint::parse_validators(b);
        let _ = crate::filtermaint::b64_decode(t); let _ = crate::filtermaint::json_content(b); let _ = crate::maintenance::floors(t);
    });
    text("translation-files", &["model|en|00|12|a/b\n", r#"{"data":[{"name":"x","version":"1.0"}]}"#], |t| { let _ = crate::translation_models::records(t); let _ = crate::translation_models::file_of(t); });
}

#[test]
fn combined_rules_and_themes_survive_damage() {
    let rules = "||a.test^$websocket\n||b.test^$third-party,domain=c.test|~d.test\n@@||a.test^$websocket\n||e.test^$csp=script-src 'none'\n||a.test^$badfilter\na.test##+js(set, a, true)\na.test##div:has-text(x):upward(1)\n";
    text("rules", &[rules], |t| {
        let _ = crate::ws_shield::lists_json(t); let _ = crate::protection::marked_lines(t.as_bytes()); let _ = crate::protection::csp_patterns(t.as_bytes());
        let cached = crate::documents::Table::build(t).to_cache(); let _ = crate::documents::Table::from_cache(&cached);
    });
    let cache = crate::documents::Table::build(rules).to_cache();
    text("rule-cache", &[&cache], |t| { let _ = crate::documents::Table::from_cache(t); });
    text("theme", &[r##"{"name":"x","version":"1","theme":{"colors":{"frame":[1,2,3],"toolbar":"#abc","tab_background_text":"rgba(1,2,3,.5)"},"images":{"theme_frame":"a/b.png"}}}"##], |t| { if let Some(v) = crate::json::parse(t) { let _ = crate::themes::from_chrome(&v, "abcdefghijklmnopabcdefghijklmnop", "chrome"); let _ = crate::themes::from_firefox(&v, "x"); } });
}
