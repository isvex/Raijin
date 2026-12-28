// `$csp` filter rules (uBO adds a Content-Security-Policy header to the matching document or frame). WebView2 cannot edit response headers, so the shell uses the DevTools Fetch domain, narrowly:
//  * CSP response interception stays limited to documents on rule hosts. Request-stage interception shares the Fetch domain
//    with frame_filter.rs, which enforces requests whose Referer cannot identify the initiating document.
//  * A paused response is looked up in the engine (`raijin_adblock_csp`). No policy, a redirect, an error status, a download, or a body over MAX_BODY: the response continues untouched.
//  * With a policy the shell reads the decoded body and answers with the same status, the same headers (minus encoding/length) and one more `Content-Security-Policy` header. Browsers combine
//    policies, so the page's own policy can only become stricter, never looser. The body is held until complete for those documents (no streaming), which is the cost of the mechanism.
//  * Every failure path continues the original response (fail open): a page is never left paused or broken by this module.
use crate::{app, json, webview::{self, call, handler, wide, Event, Obj}};
use std::ptr::null_mut;

const MAX_BODY: usize = 6 << 20;
const MAX_JOBS: usize = 16;
struct Job { id: u64, tab: u64, request: String, status: i64, phrase: String, headers: Vec<(String, String)>, policy: String }
static mut JOBS: Vec<Job> = Vec::new();
static mut NEXT: u64 = 0;

// The tab or its web view is gone: a held response will not be answered, and left here a few of them would use up the places for the rest.
pub fn forget(tab: u64) { unsafe { (*(&raw mut JOBS)).retain(|j| j.tab != tab); } }
unsafe fn method(core: Obj, name: &str, params: &str) {
    unsafe {
        let h = handler(Event::DevTools, 0);
        call!(core, 36, fn(*const u16, *const u16, *mut webview::Handler), wide(name).as_ptr(), wide(params).as_ptr(), h); // CallDevToolsProtocolMethod
        webview::release(h as Obj);
    }
}
unsafe fn proceed(core: Obj, request: &str) { unsafe { method(core, "Fetch.continueResponse", &format!("{{\"requestId\":{}}}", json::quote(request))); } }

// The URL patterns of every document that may need a policy: the hosts `$csp` rules name plus the sites with the "disable JavaScript" switch on (at most 192 hosts in all).
fn patterns() -> Vec<String> {
    let mut out: Vec<String> = app().engine.as_ref().map(|e| e.csp_patterns.clone()).unwrap_or_default();
    for h in crate::dynamic::noscript_hosts() { if out.len() >= 384 { break; } out.push(format!("*://{h}*/*")); out.push(format!("*://*.{h}*/*")); }
    out
}
fn enable_params(list: &[String], requests: bool) -> String {
    let mut p: Vec<String> = list.iter().map(|p| format!("{{\"urlPattern\":{},\"resourceType\":\"Document\",\"requestStage\":\"Response\"}}", json::quote(p))).collect();
    if requests { p.push("{\"urlPattern\":\"http*://*/*\",\"requestStage\":\"Request\"}".into()); }
    else { for g in crate::identity::GOOGLE_PATTERNS { p.push(format!("{{\"urlPattern\":{},\"resourceType\":\"Document\",\"requestStage\":\"Request\"}}", json::quote(g))); } }
    format!("{{\"patterns\":[{}]}}", p.join(","))
}
// A new tab subscribes to shared Fetch events and installs the request/response patterns.
pub unsafe fn attach(core: Obj, tab: u64) {
    unsafe {
        let a = app();
        if a.engine.is_none() { return; }
        let list = if crate::tab_index(tab).is_some() { patterns() } else { Vec::new() };
        if list.is_empty() && !a.test_open_file { /* a later switch re-attaches */ }
        let mut receiver: Obj = null_mut();
        if call!(core, 42, fn(*const u16, *mut Obj), wide("Fetch.requestPaused").as_ptr(), &mut receiver) < 0 || receiver.is_null() { return; }
        let h = handler(Event::CspPaused, tab); let mut token = 0i64;
        let hr = call!(receiver, 3, fn(*mut webview::Handler, *mut i64), h, &mut token); // add_DevToolsProtocolEventReceived
        webview::release(h as Obj); webview::release(receiver);
        if hr < 0 { return; }
        if let Some(t) = crate::tab_index(tab).and_then(|i| a.tabs.get_mut(i)) { t.csp_attached = true; }
        crate::frame_filter::setup(tab, core);
        method(core, "Fetch.enable", &enable_params(&list, false)); // always: Google's page loads (identity::GOOGLE_PATTERNS)
    }
}

pub unsafe fn enable_frames(tab: u64) {
    unsafe {
        let Some(core) = crate::tab_index(tab).map(|i| app().tabs[i].core).filter(|c| !c.is_null()) else { return };
        crate::frame_filter::enable(tab, core, &enable_params(&patterns(), true));
    }
}

pub(crate) fn request_id(text: &str) -> Option<String> {
    let at = text.find("\"requestId\"")? + 11; let rest = &text[at..];
    let start = rest.find('"')? + 1; let end = rest[start..].find('"')? + start;
    let id = &rest[start..end];
    (!id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')).then(|| id.to_string())
}

// Fetch.requestPaused for a document response of a rule host.
pub unsafe fn paused(tab: u64, args: Obj) {
    unsafe {
        let mut raw: *mut u16 = null_mut();
        if args.is_null() || call!(args, 3, fn(*mut *mut u16), &mut raw) < 0 { return; } // get_ParameterObjectAsJson
        let text = webview::take_string(raw);
        let Some(request) = request_id(&text) else { return };
        let a = app();
        let Some(core) = crate::frame_filter::view_core(tab) else { return };
        if crate::frame_filter::paused(tab, core, &text, args, &request) { return; }
        if !a.settings.value.adblock { proceed(core, &request); return; } // Raijin Bolt is off
        let plan = (|| {
            let v = json::parse_without(&text, crate::frame_filter::UPLOAD)?;
            let status = v.get("responseStatusCode")?.num()? as i64;
            if status != 200 { return None; }
            let url = v.get("request")?.get("url")?.str()?.to_string();
            let mut headers = Vec::new();
            for h in v.get("responseHeaders")?.arr()? { headers.push((h.get("name")?.str()?.to_string(), h.get("value")?.str()?.to_string())); }
            if headers.len() > 64 { return None; }
            for (n, val) in &headers {
                let n = n.to_ascii_lowercase();
                if n == "content-disposition" || (n == "content-length" && val.trim().parse::<usize>().map_or(true, |l| l > MAX_BODY)) { return None; }
            }
            let mut parts: Vec<String> = a.engine.as_ref()?.csp_for(&url).into_iter().collect();
            if crate::cname::host_of(&url).is_some_and(|h| crate::dynamic::noscript_for(&h)) { parts.push("script-src 'none'".to_string()); }
            if parts.is_empty() { return None; }
            let policy = parts.join(",");
            Some((status, v.get("responseStatusText").and_then(|p| p.str()).unwrap_or("").to_string(), headers, policy))
        })();
        let Some((status, phrase, headers, policy)) = plan else { proceed(core, &request); return };
        // SAFETY: the shell's UI thread is the only caller
        let jobs = &mut *(&raw mut JOBS);
        if jobs.len() >= MAX_JOBS { proceed(core, &request); return; }
        NEXT += 1; let id = NEXT;
        jobs.push(Job { id, tab, request: request.clone(), status, phrase, headers, policy });
        let h = handler(Event::CspBody, id);
        call!(core, 36, fn(*const u16, *const u16, *mut webview::Handler), wide("Fetch.getResponseBody").as_ptr(), wide(&format!("{{\"requestId\":{}}}", json::quote(&request))).as_ptr(), h);
        webview::release(h as Obj);
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char); out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' }); out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

// The body arrived (Fetch.getResponseBody completed): answer with it and the added policy, or let the original through.
pub unsafe fn body(job: u64, hr: i32, result: Obj) {
    unsafe {
        let jobs = &mut *(&raw mut JOBS);
        let Some(at) = jobs.iter().position(|j| j.id == job) else { return };
        let j = jobs.remove(at);
        let a = app();
        let Some(core) = crate::tab_index(j.tab).map(|i| a.tabs[i].core).filter(|c| !c.is_null()) else { return };
        let answer = (|| {
            if hr < 0 || result.is_null() { return None; }
            let p = result as *const u16; let mut n = 0; while n <= MAX_BODY * 2 && *p.add(n) != 0 { n += 1; }
            if n > MAX_BODY * 2 { return None; }
            let v = json::parse_limited(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n)), MAX_BODY * 2 + 1024, 64)?;
            let body = v.get("body")?.str()?;
            let encoded = if v.get("base64Encoded").and_then(|b| b.bool()).unwrap_or(false) { body.to_string() } else { base64(body.as_bytes()) };
            if encoded.len() > MAX_BODY * 2 { return None; }
            let mut headers: Vec<String> = j.headers.iter()
                .filter(|(n, _)| !matches!(n.to_ascii_lowercase().as_str(), "content-encoding" | "content-length" | "transfer-encoding"))
                .map(|(n, val)| format!("{{\"name\":{},\"value\":{}}}", json::quote(n), json::quote(val))).collect();
            headers.push(format!("{{\"name\":\"Content-Security-Policy\",\"value\":{}}}", json::quote(&j.policy)));
            let phrase = if j.phrase.is_empty() { String::new() } else { format!(",\"responsePhrase\":{}", json::quote(&j.phrase)) };
            Some(format!("{{\"requestId\":{},\"responseCode\":{}{},\"responseHeaders\":[{}],\"body\":\"{}\"}}", json::quote(&j.request), j.status, phrase, headers.join(","), encoded))
        })();
        match answer { Some(params) => method(core, "Fetch.fulfillRequest", &params), None => proceed(core, &j.request) }
    }
}

#[cfg(test)] mod tests {
    use super::{base64, request_id};
    #[test] fn base64_matches_the_standard_alphabet_with_padding() {
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] { assert_eq!(base64(i.as_bytes()), o); }
    }
    #[test] fn the_request_id_is_read_without_parsing_the_whole_event() {
        assert_eq!(request_id("{\"requestId\":\"interception-job-1.0\",\"x\":1}").as_deref(), Some("interception-job-1.0"));
        assert_eq!(request_id("{\"requestId\":\"a b\"}"), None);
        assert_eq!(request_id("{}"), None);
    }
}
