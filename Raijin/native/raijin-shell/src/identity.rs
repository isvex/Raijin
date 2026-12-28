//! Raijin identifies to websites exactly as Microsoft Edge on the same engine (owner, 2026-12-10: Google refused sign-in, "This browser or app
//! may not be secure"; "we can break that rule as long as Google works properly"). The engine adds one brand, "Microsoft Edge WebView2", to the
//! browser names it sends (Sec-CH-UA headers, navigator.userAgentData); Edge sends the same list without it. Nothing else differs (measured
//! against Edge 158). So each tab sets, through the engine's own DevTools method, the engine's real identity minus that one brand, in Edge's
//! order: every version is the engine's own, nothing is invented. The engine's values are read once per engine version from a tab's first blank
//! document, or else from the first page, in an isolated script world that the page's own scripts cannot reach (2026-12-12 audit: read
//! in the page's world, a site could rewrite navigator.userAgent and the GREASE brand and so plant a lasting tracking value in every
//! site's headers), strictly validated, and kept in the profile folder; a new engine version reads them again. The unused
//! host bridge object (window.chrome.webview) is removed from pages by the page script (website_popups.rs).
use crate::{app, json, webview::{self, call, handler, wide, Event, Obj}};

// Version 2 (2026-12-12): values saved by 0.9.9.25 and 0.9.9.26 were read in the page's own world and are not trusted, so they are
// read again once; the old file is removed.
const FILE: &str = "engine-identity-v2.txt";
const OLD_FILE: &str = "engine-identity.txt";
const OVERRIDE: &str = "Emulation.setUserAgentOverride";
const EMBEDDED: &str = "Microsoft Edge WebView2";
const PROBE: &str = "(async()=>{const d=navigator.userAgentData;if(!d)return '';const h=await d.getHighEntropyValues(['architecture','bitness','fullVersionList','model','platformVersion','wow64','formFactors']);return JSON.stringify({ua:navigator.userAgent,h})})()";

static mut PARAMS: Option<String> = None; // the Emulation.setUserAgentOverride parameters for this engine version
static mut CHROME_PARAMS: Option<String> = None; // the same engine's Google compatibility form for isolated frames
static mut LOADED: bool = false;
static mut PROBING: bool = false;
static mut PROBE_CORE: Obj = std::ptr::null_mut(); // the web view being read (held until the read ends)

unsafe fn send(core: Obj, method: &str, params: &str, event: Event, tab: u64) {
    unsafe {
        let h = handler(event, tab);
        call!(core, 36, fn(*const u16, *const u16, *mut webview::Handler), wide(method).as_ptr(), wide(params).as_ptr(), h); // CallDevToolsProtocolMethod
        webview::release(h as Obj);
    }
}
unsafe fn load() {
    unsafe {
        if LOADED { return; } LOADED = true;
        let _ = std::fs::remove_file(app().data.join(OLD_FILE));
        let engine = crate::store::engine_version();
        if engine.is_empty() { return; }
        if let Ok(text) = std::fs::read_to_string(app().data.join(FILE)) && let Some((version, params)) = text.split_once('\n')
            && version == engine && params.len() <= 4096 && params.bytes().all(|b| (32..=126).contains(&b)) { HINTS = hints(params); CHROME_PARAMS = chrome_params(params); PARAMS = Some(params.to_string()); }
    }
}
// A new tab or website window: Edge's identity before its first page, or a read of the engine's values from its blank first document.
pub unsafe fn configure(core: Obj, tab: u64) {
    unsafe {
        closed(tab); // a new web view starts with Edge's identity (its first navigation picks the site's: navigating)
        load();
        match (*(&raw const PARAMS)).as_deref() {
            Some(p) => send(core, OVERRIDE, p, Event::DevTools, 0),
            None => probe(core, tab),
        }
    }
}
// A page finished loading and the engine's values are still unknown (the blank document had none): read them now (validated as below).
pub unsafe fn completed(index: usize) {
    unsafe { if (*(&raw const PARAMS)).is_none() && let Some(t) = app().tabs.get(index) && !t.core.is_null() { probe(t.core, t.id); } }
}
// The read runs in an isolated world of the main frame: the main frame's id (Page.getFrameTree), a world of Raijin's own there
// (Page.createIsolatedWorld), then the probe in that world (Runtime.evaluate with its contextId). Page scripts share the DOM with that
// world but not its JavaScript objects, so they cannot change what navigator answers there. Any failed step ends the read; the next
// completed page tries again. The page's own world is never read.
unsafe fn probe(core: Obj, tab: u64) {
    unsafe {
        if PROBING || core.is_null() { return; }
        PROBING = true; webview::add_ref(core); PROBE_CORE = core;
        send(core, "Page.getFrameTree", "{}", Event::IdentityFrame, tab);
    }
}
unsafe fn finish() {
    unsafe { PROBING = false; let core = std::mem::replace(&mut *(&raw mut PROBE_CORE), std::ptr::null_mut()); webview::release(core); }
}
pub unsafe fn frame_tree(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let core = PROBE_CORE;
        if hr < 0 || result.is_null() || core.is_null() { finish(); return; }
        let text = borrowed(result as *const u16, json::MAX_BYTES);
        let Some(frame) = main_frame(&text) else { finish(); return };
        send(core, "Page.createIsolatedWorld", &format!("{{\"frameId\":{},\"worldName\":\"raijin-identity\"}}", json::quote(&frame)), Event::IdentityWorld, tab);
    }
}
pub unsafe fn world(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let core = PROBE_CORE;
        if hr < 0 || result.is_null() || core.is_null() { finish(); return; }
        let Some(context) = context_id(&borrowed(result as *const u16, 4096)) else { finish(); return };
        send(core, "Runtime.evaluate", &probe_params(context), Event::IdentityProbe, tab);
    }
}
pub(crate) fn main_frame(cdp: &str) -> Option<String> {
    let id = json::parse(cdp)?.get("frameTree")?.get("frame")?.get("id")?.str()?.to_string();
    printable(&id, 128).then_some(id)
}
pub(crate) fn context_id(cdp: &str) -> Option<u64> {
    let n = json::parse(cdp)?.get("executionContextId")?.num()?;
    (n >= 1.0 && n <= 9.0e15 && n.fract() == 0.0).then_some(n as u64)
}
fn probe_params(context: u64) -> String { format!("{{\"expression\":{},\"awaitPromise\":true,\"returnByValue\":true,\"contextId\":{context}}}", json::quote(PROBE)) }
pub unsafe fn learned(_tab: u64, hr: i32, result: Obj) {
    unsafe {
        finish();
        if hr < 0 || result.is_null() || (*(&raw const PARAMS)).is_some() { return; }
        let text = borrowed(result as *const u16, 1 << 16);
        let engine = crate::store::engine_version();
        let Some(params) = build(&text, &engine) else { return };
        if !engine.is_empty() { let _ = std::fs::write(app().data.join(FILE), format!("{engine}\n{params}")); }
        for t in app().tabs.iter().filter(|t| !t.core.is_null() && !(*(&raw const OWN)).contains(&t.id)) { send(t.core, OVERRIDE, &params, Event::DevTools, 0); }
        if let Some((id, core)) = crate::owned_popup::website_view() && !(*(&raw const OWN)).contains(&id) {
            send(core, OVERRIDE, &params, Event::DevTools, 0);
        }
        HINTS = hints(&params);
        CHROME_PARAMS = chrome_params(&params);
        PARAMS = Some(params.clone());
        crate::frame_filter::identity_learned(&params);
    }
}
// Google's own sites (google.<any suffix>, YouTube): there the engine already presents itself as Google Chrome, exactly as Edge does
// (Microsoft's compatibility rule; measured on google.com, accounts.google.com, regional Google domains, YouTube; not on Blogger, Bing
// or other sites), and Google refuses Raijin's Edge identity there (owner's sign-in test, 2026-12-10) but accepts the engine's own.
// Raijin's override steps aside on them, so Raijin matches Edge on every site.
pub fn engine_own(url: &str) -> bool {
    let Some(host) = crate::pagetools::site_of(url) else { return false };
    let host = host.split(':').next().unwrap_or("");
    matches!(crate::cname::site(host).split('.').next(), Some("google" | "youtube"))
}
static mut OWN: Vec<u64> = Vec::new(); // tabs and website windows whose current page is one of Google's own sites (override cleared)
// A tab or website window starts loading `url` (and again for each redirect): the identity for that site, sent before its request.
pub unsafe fn navigating(id: u64, core: Obj, url: &str) {
    unsafe {
        let own = engine_own(url);
        let list = &mut *(&raw mut OWN);
        let was = list.contains(&id);
        if core.is_null() || own == was { return; }
        if own { list.push(id); send(core, OVERRIDE, r#"{"userAgent":""}"#, Event::DevTools, 0); } // an empty override restores the engine's own
        else { list.retain(|t| *t != id); if let Some(p) = (*(&raw const PARAMS)).as_deref() { send(core, OVERRIDE, p, Event::DevTools, 0); } }
    }
}
// The address patterns of Google's own pages (engine_own), paused at the request stage in every tab (csp.rs), so a page load that
// still carries Edge's identity (the per-site switch reaches the engine after it) continues with the engine's Google form instead
// (frame_filter::paused). Regional Google domains redirect to these; a redirect is paused again.
pub const GOOGLE_PATTERNS: [&str; 4] = ["*://*.google.com/*", "*://google.com/*", "*://*.youtube.com/*", "*://youtube.com/*"];
// Fetch.continueRequest parameters for a paused page load of Google's own sites whose headers still carry Edge's identity, else None.
pub fn google_request(request: &str, url: &str, headers: &[(String, json::Value)]) -> Option<String> {
    let h = unsafe { (*(&raw const HINTS)).as_ref() }?;
    if !engine_own(url) { return None; }
    let agent = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("user-agent")).and_then(|(_, v)| v.str())?;
    if !agent.contains(" Edg/") { return None; }
    let s = |v: &Vec<u16>| String::from_utf16_lossy(&v[..v.len() - 1]);
    let out: Vec<String> = headers.iter().filter_map(|(k, v)| {
        let value = match k.to_ascii_lowercase().as_str() {
            "user-agent" => s(&h.chrome[2]),
            "sec-ch-ua" => s(&h.chrome[0]),
            "sec-ch-ua-full-version-list" => s(&h.chrome[1]),
            _ => v.str()?.to_string(),
        };
        Some(format!("{{\"name\":{},\"value\":{}}}", json::quote(k), json::quote(&value)))
    }).collect();
    Some(format!("{{\"requestId\":{},\"headers\":[{}]}}", json::quote(request), out.join(",")))
}
pub fn closed(id: u64) { unsafe { (*(&raw mut OWN)).retain(|t| *t != id); } }
// Request headers, set in Raijin's request filter before each request leaves (main.rs read_web_request), so they are right from the
// first request even where the page-script identity changes with the site (an override sent when a page starts loading reaches the
// engine only after that page's own request; measured). Exactly what Edge sends: Edge's identity wherever the engine would send its
// WebView2 brand, and the engine's own Google form (Google Chrome, no "Edg/") for a page of Google's own sites.
struct Hints { edge: [Vec<u16>; 2], chrome: [Vec<u16>; 3] } // [sec-ch-ua, full version list], [.., .., user agent]
static mut HINTS: Option<Hints> = None;
fn header_list(list: &json::Value) -> Option<String> {
    Some(brand_list(list)?.iter().map(|(b, v)| format!("\"{b}\";v=\"{v}\"")).collect::<Vec<_>>().join(", "))
}
fn hints(params: &str) -> Option<Hints> {
    let p = json::parse(params)?; let m = p.get("userAgentMetadata")?;
    let (ua, brands, full) = (p.get("userAgent")?.str()?, header_list(m.get("brands")?)?, header_list(m.get("fullVersionList")?)?);
    let chromium = |list: &str| list.split(", ").find(|e| e.starts_with("\"Chromium\";")).and_then(|e| e.split("v=").nth(1)).map(str::to_string);
    let chrome = |list: &str| { let v = chromium(list)?; Some(list.split(", ").map(|e| if e.starts_with("\"Microsoft Edge\";") { format!("\"Google Chrome\";v={v}") } else { e.to_string() }).collect::<Vec<_>>().join(", ")) };
    let chrome_ua = ua.split(" Edg/").next()?;
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    Some(Hints { edge: [w(&brands), w(&full)], chrome: [w(&chrome(&brands)?), w(&chrome(&full)?), w(chrome_ua)] })
}
#[cfg(test)] pub fn header_forms(params: &str) -> Option<[String; 5]> {
    let h = hints(params)?; let s = |v: &Vec<u16>| String::from_utf16_lossy(&v[..v.len() - 1]);
    Some([s(&h.edge[0]), s(&h.edge[1]), s(&h.chrome[0]), s(&h.chrome[1]), s(&h.chrome[2])])
}
pub unsafe fn fix_headers(headers: Obj, url: &str, document: bool) {
    unsafe {
        let Some(h) = (*(&raw const HINTS)).as_ref() else { return };
        static NAMES: std::sync::OnceLock<[Vec<u16>; 3]> = std::sync::OnceLock::new();
        let [ch, full, agent] = NAMES.get_or_init(|| ["Sec-CH-UA", "Sec-CH-UA-Full-Version-List", "User-Agent"].map(|n| n.encode_utf16().chain([0]).collect()));
        let mut has = 0i32; call!(headers, 5, fn(*const u16, *mut i32), ch.as_ptr(), &mut has);
        if has == 0 { return; }
        let mut v: *mut u16 = std::ptr::null_mut(); call!(headers, 3, fn(*const u16, *mut *mut u16), ch.as_ptr(), &mut v);
        let current = crate::take_string(v);
        let set = |name: &Vec<u16>, value: &Vec<u16>| { call!(headers, 6, fn(*const u16, *const u16), name.as_ptr(), value.as_ptr()); };
        let mut full_present = 0i32; call!(headers, 5, fn(*const u16, *mut i32), full.as_ptr(), &mut full_present);
        if document && engine_own(url) {
            if current.contains("Microsoft Edge") { set(ch, &h.chrome[0]); if full_present != 0 { set(full, &h.chrome[1]); } set(agent, &h.chrome[2]); }
        } else if current.contains(EMBEDDED) {
            set(ch, &h.edge[0]); if full_present != 0 { set(full, &h.edge[1]); }
        }
    }
}
// The override parameters for frames in other processes (frame_filter.rs).
pub fn frame_params(own: bool) -> Option<String> {
    let edge = unsafe { (*(&raw const PARAMS)).as_deref() };
    if !own { return edge.map(str::to_owned); }
    Some(unsafe { (*(&raw const CHROME_PARAMS)).clone() }.unwrap_or_else(|| r#"{"userAgent":""}"#.into()))
}
pub(crate) fn chrome_params(params: &str) -> Option<String> {
    let base = json::parse(params)?;
    let mut metadata = base.get("userAgentMetadata")?.clone();
    let json::Value::Obj(ref mut fields) = metadata else { return None; };
    for (_, list) in fields.iter_mut().filter(|(key, _)| key == "brands" || key == "fullVersionList") {
        let mut brands = brand_list(list)?;
        let chromium = brands.iter().find(|(name, _)| name == "Chromium")?.1.clone();
        let edge = brands.iter_mut().find(|(name, _)| name == "Microsoft Edge")?;
        *edge = ("Google Chrome".into(), chromium);
        *list = json::parse(&list_json(&brands))?;
    }
    let ua = base.get("userAgent")?.str()?.split(" Edg/").next()?;
    Some(format!("{{\"userAgent\":{},\"userAgentMetadata\":{}}}", json::quote(ua), json::to_string(&metadata)))
}
pub fn snapshot() -> String { unsafe { format!("identity={}\nengineOwn={}\n", (*(&raw const PARAMS)).as_deref().unwrap_or("none"), (*(&raw const OWN)).len()) } }

// The answer string the engine lends to the completion handler (not owned: never freed here), at most `limit` units.
unsafe fn borrowed(p: *const u16, limit: usize) -> String {
    unsafe { let mut n = 0; while n < limit && *p.add(n) != 0 { n += 1; } if n == limit { return String::new(); } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) }
}
fn printable(s: &str, max: usize) -> bool { s.len() <= max && s.bytes().all(|b| (32..=126).contains(&b)) }
fn numeric(s: &str) -> bool { !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !s.starts_with('.') }
fn brand_list(v: &json::Value) -> Option<Vec<(String, String)>> {
    let list: Vec<(String, String)> = v.arr()?.iter().map(|b| Some((b.get("brand")?.str()?.to_string(), b.get("version")?.str()?.to_string()))).collect::<Option<_>>()?;
    (list.len() <= 6 && list.iter().all(|(b, v)| !b.is_empty() && printable(b, 64) && numeric(v))).then_some(list)
}
// Chromium's reduced user-agent string on Windows (the platform part is frozen for every Windows version and architecture), with Edge's token.
fn user_agent(major: u32) -> String {
    format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0")
}
// Chromium's GREASE brand for a major version (embedder_support GetGreasedUserAgentBrandVersion, seeded by the major version): the name
// and the major version it carries; its full version is that number followed by ".0.0.0".
fn grease(major: u32) -> (String, &'static str) {
    const CHARS: [&str; 11] = [" ", "(", ":", "-", ".", "/", ")", ";", "=", "?", "_"];
    const VERSIONS: [&str; 3] = ["8", "99", "24"];
    let m = major as usize;
    (format!("Not{}A{}Brand", CHARS[m % 11], CHARS[(m + 1) % 11]), VERSIONS[m % 3])
}
// Chromium's own brand order for a three-brand list (embedder_support ShuffleBrandList: the GREASE brand, Chromium, the browser, placed by the
// major version), so the list is in the order Edge itself sends.
fn edge_order(list: &[(String, String)], major: u32) -> Option<Vec<(String, String)>> {
    let find = |name: &str| list.iter().find(|(b, _)| b == name).cloned();
    let (chromium, edge) = (find("Chromium")?, find("Microsoft Edge")?);
    let grease = list.iter().find(|(b, _)| b != "Chromium" && b != "Microsoft Edge" && b != EMBEDDED).cloned()?;
    const ORDERS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let order = ORDERS[major as usize % 6];
    let mut out = vec![(String::new(), String::new()); 3];
    out[order[0]] = grease; out[order[1]] = chromium; out[order[2]] = edge;
    Some(out)
}
fn list_json(list: &[(String, String)]) -> String {
    format!("[{}]", list.iter().map(|(b, v)| format!("{{\"brand\":{},\"version\":{}}}", json::quote(b), json::quote(v))).collect::<Vec<_>>().join(","))
}
// The DevTools Runtime.evaluate answer -> Emulation.setUserAgentOverride parameters, or None unless every value is the engine's own and well formed:
// the embedded brand and Edge must both carry the engine's version, Chromium the same major version, and nothing may be added or unusual.
pub fn build(cdp: &str, engine: &str) -> Option<String> {
    let outer = json::parse(cdp)?;
    let value = outer.get("result")?.get("value")?.str()?;
    let inner = json::parse(value)?;
    let mut ua = inner.get("ua")?.str()?.to_string();
    let h = inner.get("h")?;
    let mut brands = brand_list(h.get("brands")?)?;
    let mut full = brand_list(h.get("fullVersionList")?)?;
    let version = |list: &[(String, String)], name: &str| list.iter().find(|(b, _)| b == name).map(|(_, v)| v.clone());
    // On Google's sites the engine presents itself as Google Chrome (Microsoft's own compatibility rule; Google refuses it, measured
    // 2026-12-10), so a first page there reads Chrome's brand and a user agent without "Edg/". Everything else is the engine's own
    // (Chromium's full version, platform), so the engine's identity is restored from it: Edge and WebView2 at the engine's exact
    // version, and the engine's default user agent, which is that string plus " Edg/<major>.0.0.0" (Browser.getVersion).
    if !engine.is_empty() && brands.len() == 3 && full.len() == 3 && !ua.contains(" Edg/") && ua.ends_with(" Safari/537.36")
        && let (Some(chrome), Some(chromium)) = (version(&full, "Google Chrome"), version(&full, "Chromium")) && chrome == chromium {
        let major = engine.split('.').next()?.to_string();
        ua = format!("{ua} Edg/{major}.0.0.0");
        for (list, v) in [(&mut brands, major.clone()), (&mut full, engine.to_string())] {
            *list.iter_mut().find(|(b, _)| b == "Google Chrome")? = ("Microsoft Edge".into(), v.clone());
            list.push((EMBEDDED.into(), v));
        }
    }
    let ua = ua.as_str();
    if !printable(ua, 512) || !ua.contains(" Edg/") { return None; }
    let edge_full = version(&full, "Microsoft Edge")?;
    let major: u32 = edge_full.split('.').next()?.parse().ok()?;
    // Nothing a page could choose: the user agent is Chromium's reduced Windows string for this major version, and the GREASE brand is
    // the one Chromium derives from the major version (2026-12-12 audit: both were free text a page could fill with a tracking value).
    if ua != user_agent(major) { return None; }
    let (g, gv) = grease(major);
    if version(&brands, &g).as_deref() != Some(gv) || version(&full, &g) != Some(format!("{gv}.0.0.0")) { return None; }
    if !engine.is_empty() && (edge_full != engine || version(&full, EMBEDDED)? != engine) { return None; }
    if version(&full, "Chromium")?.split('.').next()? != major.to_string() || !ua.contains(&format!("Chrome/{major}.")) { return None; }
    if brands.len() != 4 || full.len() != 4 || version(&brands, EMBEDDED).is_none() { return None; }
    let platform = h.get("platform")?.str()?; let platform_version = h.get("platformVersion")?.str()?;
    let arch = h.get("architecture")?.str()?; let bitness = h.get("bitness")?.str()?; let model = h.get("model")?.str()?;
    let wow64 = matches!(h.get("wow64")?, json::Value::Bool(true)); let mobile = matches!(h.get("mobile")?, json::Value::Bool(true));
    if platform != "Windows" || !(platform_version.is_empty() || numeric(platform_version)) || !matches!(arch, "x86" | "arm" | "") || !matches!(bitness, "64" | "32" | "") || !model.is_empty() || mobile { return None; }
    let forms: Vec<String> = h.get("formFactors")?.arr()?.iter().map(|f| f.str().map(str::to_string)).collect::<Option<_>>()?;
    if forms.len() > 4 || !forms.iter().all(|f| matches!(f.as_str(), "Desktop" | "Automotive" | "Mobile" | "Tablet" | "XR" | "EInk" | "Watch")) { return None; }
    let brands = edge_order(&brands, major)?; let full = edge_order(&full, major)?;
    Some(format!("{{\"userAgent\":{},\"userAgentMetadata\":{{\"brands\":{},\"fullVersionList\":{},\"platform\":\"Windows\",\"platformVersion\":{},\"architecture\":{},\"model\":\"\",\"mobile\":false,\"bitness\":{},\"wow64\":{},\"formFactors\":{}}}}}",
        json::quote(ua), list_json(&brands), list_json(&full), json::quote(platform_version), json::quote(arch), json::quote(bitness), wow64, json::array(&forms)))
}

#[cfg(test)] mod tests {
    use super::build;
    // The request headers in both forms, from the same values the page scripts get.
    #[test] fn request_headers_are_edges_and_the_engines_google_form() {
        let p = build(&answer(BRANDS, FULL), ENGINE).unwrap();
        let [b, f, cb, cf, ua] = super::header_forms(&p).unwrap();
        assert_eq!(b, r#""Chromium";v="158", "Not.A/Brand";v="24", "Microsoft Edge";v="158""#);
        assert_eq!(f, r#""Chromium";v="158.0.8127.108", "Not.A/Brand";v="24.0.0.0", "Microsoft Edge";v="158.0.4370.61""#);
        assert_eq!(cb, r#""Chromium";v="158", "Not.A/Brand";v="24", "Google Chrome";v="158""#);
        assert_eq!(cf, r#""Chromium";v="158.0.8127.108", "Not.A/Brand";v="24.0.0.0", "Google Chrome";v="158.0.8127.108""#);
        assert_eq!(ua, "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36");
        let chrome = super::json::parse(&super::chrome_params(&p).unwrap()).unwrap();
        assert_eq!(chrome.get("userAgent").and_then(|v| v.str()), Some(ua.as_str()));
        let metadata = chrome.get("userAgentMetadata").unwrap();
        assert_eq!(super::header_list(metadata.get("brands").unwrap()).as_deref(), Some(cb.as_str()));
        assert_eq!(super::header_list(metadata.get("fullVersionList").unwrap()).as_deref(), Some(cf.as_str()));
    }
    #[test] fn googles_own_sites_keep_the_engines_identity() {
        crate::cname::use_test_engine();
        for yes in ["https://accounts.google.com/v3/signin", "https://www.google.com/", "https://www.google.co.uk/search?q=a", "https://www.youtube.com/watch?v=1", "https://mail.google.com:443/"] { assert!(super::engine_own(yes), "{yes}"); }
        for no in ["https://www.blogger.com/", "https://example.com/?google.com", "https://google.example.com/", "https://www.bing.com/", "about:blank", "https://notgoogle.com/"] { assert!(!super::engine_own(no), "{no}"); }
    }
    const ENGINE: &str = "158.0.4370.61";
    fn answer(brands: &str, full: &str) -> String {
        let inner = format!(r#"{{"ua":"Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0","h":{{"architecture":"x86","bitness":"64","brands":{brands},"formFactors":["Desktop"],"fullVersionList":{full},"mobile":false,"model":"","platform":"Windows","platformVersion":"19.0.0","wow64":false}}}}"#);
        format!(r#"{{"result":{{"type":"string","value":{}}}}}"#, crate::json::quote(&inner))
    }
    const BRANDS: &str = r#"[{"brand":"Microsoft Edge","version":"158"},{"brand":"Chromium","version":"158"},{"brand":"Not.A/Brand","version":"24"},{"brand":"Microsoft Edge WebView2","version":"158"}]"#;
    const FULL: &str = r#"[{"brand":"Microsoft Edge","version":"158.0.4370.61"},{"brand":"Chromium","version":"158.0.8127.108"},{"brand":"Not.A/Brand","version":"24.0.0.0"},{"brand":"Microsoft Edge WebView2","version":"158.0.4370.61"}]"#;
    #[test] fn the_engine_identity_becomes_edges_own_list_in_edges_order() {
        let p = build(&answer(BRANDS, FULL), ENGINE).unwrap();
        // Exactly what Edge 158 sends (measured 2026-12-10): Chromium, the GREASE brand, Microsoft Edge; no WebView2 brand.
        assert!(p.contains(r#""brands":[{"brand":"Chromium","version":"158"},{"brand":"Not.A/Brand","version":"24"},{"brand":"Microsoft Edge","version":"158"}]"#), "{p}");
        assert!(p.contains(r#""fullVersionList":[{"brand":"Chromium","version":"158.0.8127.108"},{"brand":"Not.A/Brand","version":"24.0.0.0"},{"brand":"Microsoft Edge","version":"158.0.4370.61"}]"#), "{p}");
        assert!(!p.contains("WebView2") && p.contains(r#""platformVersion":"19.0.0""#) && p.contains(r#""formFactors":["Desktop"]"#));
    }
    // A first page on Google's sites: the engine's own Chrome compatibility identity there becomes the same Edge identity.
    #[test] fn the_engines_google_compatibility_identity_gives_the_same_result() {
        let chrome = |brands: &str| brands.replace(r#"{"brand":"Microsoft Edge","version":"158"},"#, "").replace(r#"{"brand":"Microsoft Edge","version":"158.0.4370.61"},"#, "")
            .replace(r#"{"brand":"Microsoft Edge WebView2","version":"158"}"#, r#"{"brand":"Google Chrome","version":"158"}"#)
            .replace(r#"{"brand":"Microsoft Edge WebView2","version":"158.0.4370.61"}"#, r#"{"brand":"Google Chrome","version":"158.0.8127.108"}"#);
        let google = answer(&chrome(BRANDS), &chrome(FULL)).replace(" Edg/158.0.0.0", "");
        assert!(google.contains("Google Chrome") && !google.contains("Edg/"), "{google}");
        assert_eq!(build(&google, ENGINE), build(&answer(BRANDS, FULL), ENGINE));
        assert!(build(&google.replacen("\\\"Google Chrome\\\",\\\"version\\\":\\\"158.0.8127.108", "\\\"Google Chrome\\\",\\\"version\\\":\\\"157.0.1.1", 1), ENGINE).is_none(), "Chrome's version must be the engine's Chromium");
        assert!(build(&google, "").is_none(), "the engine version is needed to restore Edge's");
    }
    // 2026-12-12 audit: a page that rewrote navigator (were it ever read there) could not plant its own text.
    #[test] fn a_planted_user_agent_or_grease_brand_is_refused() {
        assert!(build(&answer(BRANDS, FULL).replace("Safari/537.36 Edg/", "Safari/537.36 track-8f3a91 Edg/"), ENGINE).is_none());
        assert!(build(&answer(BRANDS, FULL).replace("Win64; x64", "Win64; x64; uid=1"), ENGINE).is_none());
        assert!(build(&answer(&BRANDS.replace("Not.A/Brand", "uid-8f3a91"), &FULL.replace("Not.A/Brand", "uid-8f3a91")), ENGINE).is_none());
        assert!(build(&answer(&BRANDS.replace("Not.A/Brand", "Not(A:Brand"), &FULL.replace("Not.A/Brand", "Not(A:Brand")), ENGINE).is_none());
        assert!(build(&answer(BRANDS, &FULL.replace("24.0.0.0", "24.0.0.17")), ENGINE).is_none());
    }
    #[test] fn grease_is_chromiums_for_the_major_version() {
        assert_eq!(super::grease(158), ("Not.A/Brand".to_string(), "24"));
        assert_eq!(super::user_agent(158), "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36 Edg/158.0.0.0");
    }
    #[test] fn the_probe_steps_read_the_main_frame_and_world() {
        assert_eq!(super::main_frame(r#"{"frameTree":{"frame":{"id":"A1B2","url":"https://example.com/"},"childFrames":[]}}"#).as_deref(), Some("A1B2"));
        assert!(super::main_frame(r#"{"frameTree":{}}"#).is_none());
        assert_eq!(super::context_id(r#"{"executionContextId":7}"#), Some(7));
        assert!(super::context_id(r#"{"executionContextId":0}"#).is_none() && super::context_id(r#"{"executionContextId":1.5}"#).is_none());
        let p = super::probe_params(7);
        assert!(p.ends_with(r#""contextId":7}"#) && crate::json::parse(&p).is_some(), "{p}");
    }
    #[test] fn values_that_are_not_the_engines_own_are_refused() {
        assert!(build(&answer(BRANDS, &FULL.replace("158.0.4370.61", "159.0.1.1")), ENGINE).is_none()); // another version than the engine
        assert!(build(&answer(&BRANDS.replace(r#",{"brand":"Microsoft Edge WebView2","version":"158"}"#, ""), FULL), ENGINE).is_none()); // already overridden
        assert!(build(&answer(BRANDS, &FULL.replace("158.0.8127.108", "157.0.1.1")), ENGINE).is_none()); // Chromium of another major
        assert!(build(&answer(BRANDS, FULL).replace(r#"\"model\":\"\""#, r#"\"model\":\"x\""#), ENGINE).is_none());
        assert!(build(&answer(BRANDS, FULL).replace("Windows", "Linux"), ENGINE).is_none());
        assert!(build(r#"{"result":{"type":"string","value":""}}"#, ENGINE).is_none());
    }
}
