// Frame-aware enforcement for requests whose Referer cannot identify the initiator.
// All state belongs to this UI thread. A held request is keyed by Fetch's unique ID.
use crate::{
    json,
    webview::{self, Event, Obj, call, handler, wide},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    ptr::null_mut,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const LIMIT: usize = 128;
const MAX_REQUESTS: usize = 4096;
pub const TIMER: usize = 0x4653;
struct Job {
    tab: u64,
    core: usize,
    request: String,
    url: String,
    method: String,
    context: i32,
    session: String,
    initiator: Option<String>,
    referer: String,
}
struct Activation {
    tab: u64,
    core: usize,
    parameters: String,
    headers_ready: bool,
}
struct TargetSetup {
    tab: u64,
    core: usize,
    session: String,
    headers_ready: bool,
    worker: bool,
}
struct WaitingOrigin {
    id: u64,
    job: Job,
    deadline: Instant,
}
struct FrameIdentity { target: String, own: bool }
#[derive(Default)]
struct State {
    next: u64,
    commands: HashMap<u64, (u64, usize, String, String)>,
    activations: HashMap<u64, Activation>,
    ready: HashMap<u64, usize>,
    targets: HashMap<u64, TargetSetup>,
    frame_identity: HashMap<(u64, String), FrameIdentity>,
    worker_owners: HashMap<(u64, String), String>,
    initiators: HashMap<(u64, String, String), Option<String>>,
    waiting: HashMap<(u64, String, String), WaitingOrigin>,
}
impl State {
    fn remove_tab(&mut self, tab: u64) -> bool {
        self.ready.remove(&tab);
        self.activations.retain(|_, value| value.tab != tab);
        self.targets.retain(|_, value| value.tab != tab);
        self.frame_identity.retain(|(owner, _), _| *owner != tab);
        self.worker_owners.retain(|(owner, _), _| *owner != tab);
        self.commands.retain(|_, value| value.0 != tab);
        self.initiators.retain(|(owner, _, _), _| *owner != tab);
        self.waiting.retain(|(owner, _, _), _| *owner != tab);
        self.waiting.is_empty()
    }
}
// Controller recreation and destruction share the same per-tab cleanup. Nothing
// associated with another live tab is evicted, including held request origins.
pub unsafe fn forget(tab: u64) {
    unsafe {
        crate::csp::forget(tab);
        let idle = STATE.lock().unwrap().remove_tab(tab);
        if idle { crate::KillTimer(crate::app().main, TIMER); }
    }
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::default()));
thread_local! { static RESPONSE: RefCell<Option<String>> = const { RefCell::new(None) }; }

pub fn eligible(context: i32, referer: &str) -> bool {
    context != 1 && referer.is_empty()
}
pub unsafe fn document_request(args: Obj) -> bool {
    unsafe {
        const ARGS2: webview::Guid = webview::Guid(
            0x9c562c24,
            0xb219,
            0x4d7f,
            [0x92, 0xf6, 0xb1, 0x87, 0xfb, 0xba, 0xdd, 0x56],
        );
        let Some(args2) = webview::query_interface(args, &ARGS2) else {
            return false;
        };
        let mut kind = 0u32;
        let ok = call!(args2, 8, fn(*mut u32), &mut kind) >= 0 && kind == 1;
        webview::release(args2);
        ok
    }
}
pub unsafe fn active(tab: u64, core: Obj) -> bool {
    STATE.lock().unwrap().ready.get(&tab) == Some(&(core as usize))
}
pub fn view_core(id: u64) -> Option<Obj> {
    crate::tab_index(id).map(|i| crate::app().tabs[i].core)
        .or_else(|| crate::owned_popup::website_view().filter(|(popup, _)| *popup == id).map(|(_, core)| core))
        .filter(|core| !core.is_null())
}
pub unsafe fn setup(tab: u64, core: Obj) {
    unsafe {
        forget(tab);
        for (name, event) in [
            ("Target.attachedToTarget", Event::FrameTargetAttached),
            ("Target.detachedFromTarget", Event::FrameTargetAttached),
            ("Network.requestWillBeSent", Event::FrameRequestOrigin),
            ("Page.frameNavigated", Event::FrameRequestOrigin),
        ] {
            let mut receiver: Obj = null_mut();
            if call!(
                core,
                42,
                fn(*const u16, *mut Obj),
                wide(name).as_ptr(),
                &mut receiver
            ) < 0
                || receiver.is_null()
            {
                webview::release(receiver);
                continue;
            }
            let h = handler(event, tab);
            let mut token = 0i64;
            call!(
                receiver,
                3,
                fn(*mut webview::Handler, *mut i64),
                h,
                &mut token
            );
            webview::release(h as Obj);
            webview::release(receiver);
        }
        send(
            core,
            "Target.setAutoAttach",
            AUTO_ATTACH,
            Event::DevTools,
            0,
        );
    }
}
pub unsafe fn enable(tab: u64, core: Obj, params: &str) {
    unsafe {
        {
            let s = STATE.lock().unwrap();
            if s.ready.get(&tab) == Some(&(core as usize))
                || s.activations
                    .values()
                    .any(|v| v.tab == tab && v.core == core as usize)
            {
                return;
            }
        }
        send(core, "Network.enable", NETWORK_OPTIONS, Event::DevTools, 0);
        let id = {
            let mut s = STATE.lock().unwrap();
            s.ready.remove(&tab);
            s.next += 1;
            let id = s.next;
            s.activations.insert(
                id,
                Activation {
                    tab,
                    core: core as usize,
                    parameters: params.into(),
                    headers_ready: false,
                },
            );
            id
        };
        if !send(
            core,
            "Network.setExtraHTTPHeaders",
            GPC_OPTIONS,
            Event::FrameFilterEnabled,
            id,
        ) {
            enabled(id, -1);
        }
    }
}
const AUTO_ATTACH: &str = r#"{"autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true}"#;
const NETWORK_OPTIONS: &str =
    r#"{"maxTotalBufferSize":1,"maxResourceBufferSize":1,"maxPostDataSize":0}"#;
const GPC_OPTIONS: &str = r#"{"headers":{"Sec-GPC":"1"}}"#;
const CORE11: webview::Guid = webview::Guid(
    0x0be78e56,
    0xc193,
    0x4051,
    [0xb9, 0x43, 0x23, 0xb4, 0x60, 0xc0, 0x8b, 0xdb],
);
const ARGS2: webview::Guid = webview::Guid(
    0x2dc4959d,
    0x1494,
    0x4393,
    [0x95, 0xba, 0xbe, 0xa4, 0xcb, 0x9e, 0xbd, 0x1b],
);
unsafe fn session_of(args: Obj) -> String {
    unsafe {
        let Some(args2) = webview::query_interface(args, &ARGS2) else {
            return String::new();
        };
        let mut p = null_mut();
        call!(args2, 4, fn(*mut *mut u16), &mut p);
        webview::release(args2);
        webview::take_string(p)
    }
}
pub unsafe fn attached(tab: u64, args: Obj) {
    unsafe {
        let Some(core) = view_core(tab) else { return; };
        let mut raw = null_mut();
        if call!(args, 3, fn(*mut *mut u16), &mut raw) < 0 {
            return;
        }
        let text = webview::take_string(raw);
        let Some(v) = json::parse(&text) else { return };
        let Some(session) = v.get("sessionId").and_then(|v| v.str()) else {
            return;
        };
        // Detached targets have a sessionId but no targetInfo.
        let Some(info) = v.get("targetInfo") else {
            let mut state = STATE.lock().unwrap();
            state.worker_owners.remove(&(tab, session.into()));
            state.frame_identity.remove(&(tab, session.into()));
            state
                .targets
                .retain(|_, value| value.tab != tab || value.session != session);
            return;
        };
        // A service worker starts paused like every attached target and answers no setup command until it runs, so waiting for one
        // left its registration pending for ever. Resume it at once: the engine's request filter already sees its requests.
        if info.get("type").and_then(|v| v.str()) == Some("service_worker") {
            send_session(core, session, "Runtime.runIfWaitingForDebugger", "{}", Event::DevTools, 0);
            return;
        }
        let worker = info.get("type").and_then(|v| v.str()) == Some("worker");
        let parent = session_of(args);
        if info.get("type").and_then(|v| v.str()) == Some("iframe") {
            crate::csp::enable_frames(tab);
        }
        // A frame from another site runs in its own engine process, which the tab's identity (identity.rs) does not reach: set it here,
        // while the frame is still paused, so its requests and scripts see Edge's brand list too (measured: they carried the engine brand).
        // A Google frame ("Sign in with Google" on another site) keeps the engine's own identity there, as Edge does (identity::engine_own).
        if info.get("type").and_then(|v| v.str()) == Some("iframe")
            && let Some(target) = info.get("targetId").and_then(|v| v.str())
        {
            let own = info.get("url").and_then(|v| v.str()).is_some_and(crate::identity::engine_own);
            let mut state = STATE.lock().unwrap();
            if state.frame_identity.len() < MAX_REQUESTS {
                state.frame_identity.insert((tab, session.into()), FrameIdentity { target: target.into(), own });
            }
            drop(state);
            if let Some(p) = crate::identity::frame_params(own) {
                send_session(core, session, "Emulation.setUserAgentOverride", &p, Event::DevTools, 0);
            }
            send_session(core, session, "Page.enable", "{}", Event::DevTools, 0);
        }
        send_session(
            core,
            session,
            "Network.enable",
            NETWORK_OPTIONS,
            Event::DevTools,
            0,
        );
        send_session(
            core,
            session,
            "Target.setAutoAttach",
            AUTO_ATTACH,
            Event::DevTools,
            0,
        );
        let id = {
            let mut s = STATE.lock().unwrap();
            if s.targets.len() >= LIMIT || (worker && s.worker_owners.len() >= MAX_REQUESTS) {
                s.ready.remove(&tab);
                drop(s);
                restore_native(tab, core);
                send_session(
                    core,
                    session,
                    "Runtime.runIfWaitingForDebugger",
                    "{}",
                    Event::DevTools,
                    0,
                );
                return;
            }
            if worker {
                // Dedicated workers emit Network events on their own session, but
                // Fetch pauses and commands belong to the owning frame session.
                let owner = s
                    .worker_owners
                    .get(&(tab, parent.clone()))
                    .cloned()
                    .unwrap_or(parent);
                s.worker_owners.insert((tab, session.into()), owner);
            }
            s.next += 1;
            let id = s.next;
            s.targets.insert(
                id,
                TargetSetup {
                    tab,
                    core: core as usize,
                    session: session.into(),
                    headers_ready: false,
                    worker,
                },
            );
            id
        };
        if !send_session(
            core,
            session,
            "Network.setExtraHTTPHeaders",
            GPC_OPTIONS,
            Event::FrameTargetEnabled,
            id,
        ) {
            target_enabled(id, -1);
        }
    }
}
unsafe fn frame_identity(tab: u64, core: Obj, session: &str, frame_id: &str, url: &str) {
    let own = crate::identity::engine_own(url);
    let mut state = STATE.lock().unwrap();
    let key = (tab, session.to_owned());
    let Some(frame) = state.frame_identity.get_mut(&key) else { return; };
    if frame.target != frame_id || frame.own == own { return; }
    frame.own = own;
    drop(state);
    if let Some(params) = crate::identity::frame_params(own) {
        unsafe { send_session(core, session, "Emulation.setUserAgentOverride", &params, Event::DevTools, 0); }
    }
}

pub unsafe fn identity_learned(params: &str) {
    let sessions: Vec<_> = STATE.lock().unwrap().frame_identity.iter()
        .map(|(key, frame)| (key.clone(), frame.own)).collect();
    let chrome = crate::identity::frame_params(true);
    for ((id, session), own) in sessions {
        if let Some(core) = view_core(id) {
            if let Some(identity) = if own { chrome.as_deref() } else { Some(params) } {
                unsafe { send_session(core, &session, "Emulation.setUserAgentOverride", identity, Event::DevTools, 0); }
            }
        }
    }
}
const MAX_ADDRESS: usize = 256 * 1024;
pub const UPLOAD: &[&str] = &["postData", "postDataEntries"]; // the body in a paused request's event
fn document_source(url: &str) -> Option<String> {
    // A blob worker inherits the HTTP(S) origin embedded in its object URL.
    let source = url.strip_prefix("blob:").unwrap_or(url);
    (url.len() <= MAX_ADDRESS && source.get(..source.len().min(8192)).and_then(crate::permissions::web_origin).is_some()) // the origin is at the start of a long address
        .then(|| source.to_string())
}
pub unsafe fn origin(tab: u64, args: Obj) {
    unsafe {
        let mut raw = null_mut();
        if call!(args, 3, fn(*mut *mut u16), &mut raw) < 0 {
            return;
        }
        let text = webview::take_string(raw);
        let Some(v) = json::parse_without(&text, UPLOAD) else { return };
        if let Some(frame) = v.get("frame") {
            if let (Some(core), Some(id), Some(url)) = (view_core(tab), frame.get("id").and_then(|p| p.str()), frame.get("url").and_then(|p| p.str())) {
                let session = session_of(args);
                if !session.is_empty() { frame_identity(tab, core, &session, id, url); }
            }
            return;
        }
        if crate::tab_index(tab).is_none() { return; } // Popups keep the native request filters.
        let Some(request) = v.get("requestId").and_then(|v| v.str()) else {
            return;
        };

        let document = v
            .get("documentURL")
            .and_then(|v| v.str())
            .and_then(document_source);
        let session = session_of(args);
        let mut s = STATE.lock().unwrap();
        let owner = s
            .worker_owners
            .get(&(tab, session.clone()))
            .cloned()
            .unwrap_or(session);
        let key = (tab, owner, request.into());
        if let Some(mut waiting) = s.waiting.remove(&key) {
            waiting.job.initiator = document;
            if s.waiting.is_empty() {
                crate::KillTimer(crate::app().main, TIMER);
            }
            drop(s);
            enforce(waiting.id, waiting.job);
            return;
        }
        if s.initiators.len() >= MAX_REQUESTS {
            s.initiators.clear();
        }
        s.initiators.insert(key, document);
    }
}
pub unsafe fn target_enabled(id: u64, hr: i32) {
    unsafe {
        let Some(mut setup) = STATE.lock().unwrap().targets.remove(&id) else {
            return;
        };
        let (tab, expected, session) = (setup.tab, setup.core, setup.session.clone());
        let Some(core) = view_core(tab).filter(|c| *c as usize == expected)
        else {
            return;
        };
        if hr < 0 {
            restore_native(tab, core);
            crate::security_check("frame-target-filter-enabled", false);
        } else if !setup.headers_ready && !setup.worker {
            setup.headers_ready = true;
            STATE.lock().unwrap().targets.insert(id, setup);
            let patterns = if crate::tab_index(tab).is_some() {
                r#"{"patterns":[{"urlPattern":"http*://*/*","requestStage":"Request"}]}"#
            } else {
                r#"{"patterns":[{"urlPattern":"http*://*/*","resourceType":"Document","requestStage":"Request"}]}"#
            };
            if !send_session(
                core,
                &session,
                "Fetch.enable",
                patterns,
                Event::FrameTargetEnabled,
                id,
            ) {
                target_enabled(id, -1);
            }
            return;
        }
        send_session(
            core,
            &session,
            "Runtime.runIfWaitingForDebugger",
            "{}",
            Event::DevTools,
            0,
        );
    }
}
unsafe fn restore_native(tab: u64, core: Obj) {
    unsafe {
        STATE.lock().unwrap().ready.remove(&tab);
        if crate::tab_index(tab).is_none() { return; } // A popup never trims its native filters.
        if !crate::restore_frame_request_filters(core)
            && let Some(generation) = crate::tab_controller_generation(tab)
        {
            crate::request_filter::contain(
                crate::request_filter::Target::Tab(tab, generation),
                core,
                null_mut(),
            );
        }
    }
}
unsafe fn send_session(
    core: Obj,
    session: &str,
    method: &str,
    params: &str,
    event: Event,
    id: u64,
) -> bool {
    unsafe {
        if session.is_empty() {
            return send(core, method, params, event, id);
        }
        let Some(core11) = webview::query_interface(core, &CORE11) else {
            return false;
        };
        let h = handler(event, id);
        let ok = call!(
            core11,
            99,
            fn(*const u16, *const u16, *const u16, *mut webview::Handler),
            wide(session).as_ptr(),
            wide(method).as_ptr(),
            wide(params).as_ptr(),
            h
        ) >= 0;
        webview::release(h as Obj);
        webview::release(core11);
        ok
    }
}
pub unsafe fn enabled(id: u64, hr: i32) {
    let mut s = STATE.lock().unwrap();
    let Some(mut activation) = s.activations.remove(&id) else {
        return;
    };
    let (tab, core) = (activation.tab, activation.core);
    s.ready.retain(|tab, core| {
        crate::tab_index(*tab).is_some_and(|i| crate::app().tabs[i].core as usize == *core)
    });
    if hr >= 0 && crate::tab_index(tab).is_some_and(|i| crate::app().tabs[i].core as usize == core)
    {
        if !activation.headers_ready {
            activation.headers_ready = true;
            let parameters = activation.parameters.clone();
            s.activations.insert(id, activation);
            drop(s);
            if !unsafe {
                send(
                    core as Obj,
                    "Fetch.enable",
                    &parameters,
                    Event::FrameFilterEnabled,
                    id,
                )
            } {
                unsafe {
                    enabled(id, -1);
                }
            }
            return;
        }
        s.ready.insert(tab, core);
        drop(s);
        let trimmed = unsafe { crate::trim_frame_request_filters(core as Obj) };
        crate::security_check("frame-request-native-filter-trimmed", trimmed);
    }
}

unsafe fn send(core: Obj, method: &str, params: &str, event: Event, id: u64) -> bool {
    unsafe {
        let h = handler(event, id);
        let ok = call!(
            core,
            36,
            fn(*const u16, *const u16, *mut webview::Handler),
            wide(method).as_ptr(),
            wide(params).as_ptr(),
            h
        ) >= 0;
        webview::release(h as Obj);
        ok
    }
}
unsafe fn proceed(core: Obj, session: &str, request: &str) {
    unsafe {
        send_session(
            core,
            session,
            "Fetch.continueRequest",
            &format!("{{\"requestId\":{}}}", json::quote(request)),
            Event::DevTools,
            0,
        );
    }
}
unsafe fn deny(core: Obj, session: &str, request: &str) {
    unsafe {
        send_session(
            core,
            session,
            "Fetch.failRequest",
            &format!(
                "{{\"requestId\":{},\"errorReason\":\"BlockedByClient\"}}",
                json::quote(request)
            ),
            Event::DevTools,
            0,
        );
    }
}
fn context(kind: &str) -> i32 {
    match kind {
        "Document" => 1,
        "Stylesheet" => 2,
        "Image" => 3,
        "Media" => 4,
        "Font" => 5,
        "Script" => 6,
        "XHR" | "Preflight" => 7,
        "Fetch" => 8,
        "EventSource" => 10,
        "Ping" => 14,
        _ => 0,
    }
}
pub unsafe fn paused(tab: u64, core: Obj, text: &str, args: Obj, request: &str) -> bool {
    unsafe {
        let Some(v) = json::parse_without(text, UPLOAD) else {
            deny(core, &session_of(args), request);
            return true;
        };
        if v.get("responseStatusCode").is_some() || v.get("responseErrorReason").is_some() {
            return false;
        }
        let session = session_of(args);
        if v.get("resourceType").and_then(|t| t.str()) == Some("Document")
            && let Some(r) = v.get("request") && let Some(url) = r.get("url").and_then(|u| u.str())
        {
            // The real document request carries the destination even when the paused target attached with an empty URL.
            if !session.is_empty() && let Some(frame_id) = v.get("frameId").and_then(|p| p.str()) {
                frame_identity(tab, core, &session, frame_id, url);
            }
            if let Some(json::Value::Obj(h)) = r.get("headers")
                && let Some(params) = crate::identity::google_request(request, url, h)
            {
                send_session(core, &session, "Fetch.continueRequest", &params, Event::DevTools, 0);
                return true;
            }
        }
        if crate::tab_index(tab).is_none() {
            proceed(core, &session, request);
            return true;
        }
        // Network's documentURL belongs to this exact request, including during frame navigation.
        let initiator = v.get("networkId").and_then(|v| v.str()).and_then(|id| {
            STATE
                .lock()
                .unwrap()
                .initiators
                .remove(&(tab, session.clone(), id.into()))
        });

        let plan = (|| {
            let r = v.get("request")?;
            let ctx = context(v.get("resourceType")?.str()?);
            let headers = match r.get("headers")? {
                json::Value::Obj(h) => h,
                _ => return None,
            };
            let referer = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("referer"))
                .and_then(|(_, v)| v.str())
                .unwrap_or("");
            if ctx == 1 {
                return None;
            }
            Some(Job {
                tab,
                core: core as usize,
                request: request.into(),
                url: r.get("url")?.str()?.into(),
                method: r.get("method")?.str()?.into(),
                context: ctx,
                session: session.clone(),
                initiator: if referer.is_empty() {
                    initiator.clone().flatten()
                } else {
                    None
                },
                referer: referer.to_string(),
            })
        })();
        let Some(job) = plan else {
            proceed(core, &session, request);
            return true;
        };
        // Bounded before a paused request is kept; the engine itself matches a long address by its beginning (protection::matched).
        if job.url.len() > MAX_ADDRESS || job.method.len() > 16 {
            deny(core, &session, request);
            return true;
        }
        let id = {
            let mut s = STATE.lock().unwrap();
            s.next += 1;
            let id = s.next;
            id
        };
        if job.referer.is_empty()
            && initiator.is_none()
            && let Some(network) = v.get("networkId").and_then(|v| v.str())
        {
            let mut s = STATE.lock().unwrap();
            if s.waiting.len() >= MAX_REQUESTS {
                drop(s);
                deny(core, &session, request);
                return true;
            }
            let first = s.waiting.is_empty();
            let key = (tab, session.clone(), network.into());
            s.waiting.insert(
                key.clone(),
                WaitingOrigin {
                    id,
                    job,
                    deadline: Instant::now() + Duration::from_secs(5),
                },
            );
            drop(s);
            if first && crate::SetTimer(crate::app().main, TIMER, 100, null_mut()) == 0 {
                STATE.lock().unwrap().waiting.remove(&key);
                deny(core, &session, request);
            }
            return true;
        }
        enforce(id, job);
        true
    }
}
unsafe fn enforce(id: u64, job: Job) {
    unsafe {
        let Some(i) = crate::tab_index(job.tab) else {
            return;
        };
        let tab = &crate::app().tabs[i];
        let core = tab.core;
        if core.is_null() || core as usize != job.core {
            return;
        }
        let top = tab.top.clone();
        let allowed = tab.http.allowed.clone();
        let origin = job.initiator.clone();
        RESPONSE.with(|r| r.borrow_mut().take());
        let request = crate::WebRequest {
            url: job.url.clone(),
            method: job.method.clone(),
            referer: job.referer.clone(),
            initiator: origin,
            context: job.context,
        };
        let outcome = crate::block_request(null_mut(), request, &top, &allowed);
        let response = RESPONSE.with(|r| r.borrow_mut().take());
        match outcome {
            crate::request_filter::Outcome::Allow => proceed(core, &job.session, &job.request),
            crate::request_filter::Outcome::Failed => deny(core, &job.session, &job.request),
            _ => {
                let Some(response) = response else {
                    deny(core, &job.session, &job.request);
                    return;
                };
                let params = format!(
                    "{{\"requestId\":{},{} }}",
                    json::quote(&job.request),
                    response
                );
                let mut s = STATE.lock().unwrap();
                if s.commands.len() >= MAX_REQUESTS {
                    drop(s);
                    deny(core, &job.session, &job.request);
                    return;
                }
                s.commands.insert(
                    id,
                    (job.tab, job.core, job.session.clone(), job.request.clone()),
                );
                drop(s);
                if !send_session(
                    core,
                    &job.session,
                    "Fetch.fulfillRequest",
                    &params,
                    Event::FrameFilterCommand,
                    id,
                ) {
                    completed(id, -1);
                }
            }
        }
        if outcome == crate::request_filter::Outcome::Blocked {
            crate::app().tabs[i].blocked = crate::app().tabs[i].blocked.saturating_add(1);
        }
        #[cfg(feature = "fault-injection")]
        {
            use std::io::Write;
            if std::env::var_os("RAIJIN_TEST_REQUEST_TRACE").is_some()
                && let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(crate::app().data.join("frame-filter-trace.txt"))
            {
                let what = match outcome {
                    crate::request_filter::Outcome::Allow => "allow",
                    crate::request_filter::Outcome::Blocked => "blocked",
                    crate::request_filter::Outcome::Served => "served",
                    _ => "failed",
                };
                let _ = writeln!(f, "{what}\t{}", job.url);
                if let Ok(mut all) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(crate::app().data.join("request-trace.txt"))
                {
                    let _ = writeln!(all, "{}\t{what}\t{}", job.tab, job.url);
                }
            }
        }
    }
}
pub unsafe fn timed_out() {
    unsafe {
        let now = Instant::now();
        let mut state = STATE.lock().unwrap();
        let keys: Vec<_> = state
            .waiting
            .iter()
            .filter(|(_, entry)| entry.deadline <= now)
            .map(|(key, _)| key.clone())
            .collect();
        let expired: Vec<_> = keys
            .iter()
            .filter_map(|key| state.waiting.remove(key))
            .collect();
        if state.waiting.is_empty() {
            crate::KillTimer(crate::app().main, TIMER);
        }
        drop(state);
        for entry in expired {
            if let Some(core) = crate::tab_index(entry.job.tab)
                .map(|i| crate::app().tabs[i].core)
                .filter(|c| !c.is_null() && *c as usize == entry.job.core)
            {
                deny(core, &entry.job.session, &entry.job.request);
            }
        }
    }
}
pub unsafe fn completed(id: u64, hr: i32) {
    unsafe {
        let Some((tab, expected, session, request)) = STATE.lock().unwrap().commands.remove(&id)
        else {
            return;
        };
        if hr < 0
            && let Some(core) = crate::tab_index(tab)
                .map(|i| crate::app().tabs[i].core)
                .filter(|c| !c.is_null() && *c as usize == expected)
        {
            deny(core, &session, &request);
        }
    }
}
pub unsafe fn capture(content: Obj, status: i32, reason: &str, headers: &str) -> bool {
    unsafe {
        let mut bytes = Vec::new();
        if !content.is_null() {
            let mut position = 0u64;
            if call!(content, 5, fn(i64, u32, *mut u64), 0, 0, &mut position) < 0 {
                return false;
            }
            loop {
                let mut chunk = [0u8; 8192];
                let mut count = 0u32;
                if call!(
                    content,
                    3,
                    fn(*mut u8, u32, *mut u32),
                    chunk.as_mut_ptr(),
                    8192,
                    &mut count
                ) < 0
                    || count > 8192
                {
                    return false;
                }
                if count == 0 {
                    break;
                }
                bytes.extend_from_slice(&chunk[..count as usize]);
                if bytes.len() > 6 << 20 {
                    return false;
                }
            }
        }
        let fields: Vec<String> = headers
            .split("\r\n")
            .filter_map(|line| line.split_once(':'))
            .map(|(k, v)| {
                format!(
                    "{{\"name\":{},\"value\":{}}}",
                    json::quote(k.trim()),
                    json::quote(v.trim())
                )
            })
            .collect();
        RESPONSE.with(|r| *r.borrow_mut()=Some(format!("\"responseCode\":{status},\"responsePhrase\":{},\"responseHeaders\":[{}],\"body\":{}",json::quote(reason),fields.join(","),json::quote(&crate::csp::base64(&bytes)))));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teardown_releases_only_the_destroyed_tabs_request_state() {
        let mut s = State::default();
        for tab in [1, 2] {
            s.ready.insert(tab, tab as usize);
            s.activations.insert(tab, Activation { tab, core: tab as usize, parameters: "{}".into(), headers_ready: false });
            s.targets.insert(tab, TargetSetup { tab, core: tab as usize, session: "worker".into(), headers_ready: false, worker: true });
            s.frame_identity.insert((tab, "frame".into()), FrameIdentity { target: "target".into(), own: true });
            s.worker_owners.insert((tab, "worker".into()), "frame".into());
            s.commands.insert(tab, (tab, tab as usize, "frame".into(), "fetch".into()));
            s.initiators.insert((tab, "frame".into(), "network".into()), Some("https://source.test/".into()));
            s.waiting.insert((tab, "frame".into(), "held".into()), WaitingOrigin {
                id: tab, deadline: Instant::now(), job: Job { tab, core: tab as usize,
                    request: "held-fetch".into(), url: "https://asset.test/".into(),
                    method: "GET".into(), context: 8, session: "frame".into(), initiator: None, referer: String::new() }
            });
        }
        assert!(!s.remove_tab(1)); // Another tab still needs the origin deadline timer.
        assert_eq!(s.ready.len(), 1);
        assert_eq!(s.activations.get(&2).unwrap().tab, 2);
        assert_eq!(s.targets.get(&2).unwrap().tab, 2);
        assert_eq!(s.commands.get(&2).unwrap().0, 2);
        assert_eq!(s.worker_owners.len(), 1);
        assert_eq!(s.frame_identity.len(), 1);
        assert_eq!(s.initiators.len(), 1);
        assert_eq!(s.waiting.values().next().unwrap().job.tab, 2);
        assert!(!s.remove_tab(1)); // Repeated cleanup preserves the other tab.
        assert!(s.remove_tab(2));
        assert!(s.ready.is_empty() && s.activations.is_empty() && s.targets.is_empty()
            && s.worker_owners.is_empty() && s.frame_identity.is_empty() && s.commands.is_empty()
            && s.initiators.is_empty() && s.waiting.is_empty());
    }
    #[test]
    fn referrer_and_document_requests_keep_their_existing_path() {
        assert!(!eligible(1, "") && !eligible(6, "https://frame.test/") && eligible(6, ""));
        assert_eq!(
            crate::protection::request_type(context("Ping"), false),
            "ping"
        );
        for kind in ["XHR", "Fetch", "Preflight", "EventSource"] {
            assert_eq!(
                crate::protection::request_type(context(kind), false),
                "xmlhttprequest"
            );
        }
    }
    #[test]
    fn blob_worker_source_keeps_only_a_valid_inherited_web_origin() {
        assert_eq!(
            document_source("blob:https://frame.test/opaque-id").as_deref(),
            Some("https://frame.test/opaque-id")
        );
        assert!(document_source("blob:null/opaque-id").is_none());
        assert!(document_source("blob:blob:https://frame.test/id").is_none());
        assert!(document_source("data:text/javascript,code").is_none());
        assert!(
            document_source(&format!("blob:https://frame.test/{}", "a".repeat(MAX_ADDRESS))).is_none()
        );
    }
    #[test]
    fn synthetic_response_keeps_status_headers_and_body() {
        unsafe {
            let stream = crate::memory_stream(b"hello").unwrap();
            assert!(capture(
                stream,
                200,
                "OK",
                "Content-Type: text/plain\r\nCache-Control: no-store\r\n"
            ));
            webview::release(stream);
            let body = RESPONSE.with(|r| r.borrow_mut().take()).unwrap();
            let value = json::parse(&format!("{{{body}}}")).unwrap();
            assert_eq!(value.get("responseCode").unwrap().num(), Some(200.0));
            assert_eq!(value.get("body").unwrap().str(), Some("aGVsbG8="));
            assert_eq!(
                value.get("responseHeaders").unwrap().arr().unwrap().len(),
                2
            );
        }
    }
}

#[cfg(feature = "fault-injection")]
pub fn state_snapshot() -> String {
    let s = STATE.lock().unwrap();
    format!("{{\"ready\":{},\"activations\":{},\"targets\":{},\"workers\":{},\"commands\":{},\"initiators\":{},\"waiting\":{}}}", s.ready.len(), s.activations.len(), s.targets.len(), s.worker_owners.len(), s.commands.len(), s.initiators.len(), s.waiting.len())
}
