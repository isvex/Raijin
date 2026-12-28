//! Popup pages own a separate top-level HWND, so script close cannot close the browser.
use crate::{app, webview::{self, call, handler, wide, Event, Obj, Rect}};
use crate::website_popups::{self, Site};
use std::ptr::{null, null_mut};

const TIMER: usize = 1;
// Toolbar popups size to their page like Chrome's (at most 800 x 600): the page is measured once it has loaded, a few times
// soon after (pages such as iCloud Passwords fill in asynchronously), then once a second while the popup stays open. The
// popup shows at its fitted size (or at the default size after FIT_SHOW_MS if the page never answers).
const FIT: usize = 2; const FIT_SHOW_MS: u32 = 1200;
#[link(name = "kernel32")] unsafe extern "system" { fn GetTickCount64() -> u64; }
#[link(name = "user32")] unsafe extern "system" { fn SetForegroundWindow(window: Obj) -> i32; }
fn tick() -> u64 { unsafe { GetTickCount64() } }
const FIT_STEPS: [u32; 4] = [150, 400, 1000, 1000];
const MEASURE: &str = "(()=>{const b=document.body;if(!b)return null;const s=getComputedStyle(b),r=b.getBoundingClientRect(),d=document.documentElement;return [Math.ceil(r.right+(parseFloat(s.marginRight)||0)),Math.ceil(Math.max(r.bottom+(parseFloat(s.marginBottom)||0),d.scrollHeight>innerHeight?d.scrollHeight:0))]})()";
// SignIn: a website's sign-in window (an OAuth/OpenID request: website_popups::is_sign_in). Click: any other window a click opened.
pub enum Opener { Extension(String), Toolbar(String), SignIn(Site), Click(Site) }
impl Opener {
    // A website's own window (not an extension's). It may open while the opener is still loading a resource.
    fn website(&self) -> bool { matches!(self, Self::SignIn(_) | Self::Click(_)) }
    fn allowed_target(&self, url: &str) -> bool {
        if let Self::Toolbar(origin) = self { return crate::origin(url) == origin; }
        url == "about:blank"
            || matches!(self, Self::Extension(origin) if crate::origin(url) == origin)
            || (crate::permissions::web_origin(url).is_some() && !crate::navigation::block_document(url, &[]))
    }

    fn still_allowed(&self) -> bool {
        match self {
            Self::Extension(_) | Self::Toolbar(_) => !app().preferences.private,
            Self::SignIn(site) | Self::Click(site) => website_popups::sign_in_site().as_ref() == Some(site),
        }
    }
}
struct Pending { args: Obj, deferral: Obj }
impl Drop for Pending {
    fn drop(&mut self) {
        unsafe {
            call!(self.deferral, 3, fn()); // Complete exactly once, including cancellation.
            webview::release(self.deferral);
            webview::release(self.args);
        }
    }
}
struct Setup {
    id: u64,
    window: Obj,
    address: Obj,
    opener: u64,
    epoch: u64,
    source: String,
    policy: Opener,
    pending: Option<Pending>,
    controller: Obj,
    core: Obj,
    top: String,
    blocked: u32,
    anchor: [i32; 2], // toolbar popup: the screen right edge and top it hangs from
    fits: u32,        // toolbar popup: page measurements so far
    last: [i32; 2],   // toolbar popup: the last measured size (shown once two measurements agree)
    since: u64,       // toolbar popup: when its page was requested (GetTickCount64), for the show fallback
    docked: bool,     // an extension side panel docked beside the page (`source` holds its title)
    refused: Option<String>, // an advert address the window was sent to, answered locally before it closes
}
// All access and COM release occur on the UI thread.
static mut SETUP: Option<Setup> = None;
static mut TOOLBAR: Option<Setup> = None;
static mut PANEL: Option<Setup> = None;
fn state() -> Option<&'static mut Setup> { unsafe { (*(&raw mut SETUP)).as_mut() } }
fn toolbar_state() -> Option<&'static mut Setup> { unsafe { (*(&raw mut TOOLBAR)).as_mut() } }
fn panel_state() -> Option<&'static mut Setup> { unsafe { (*(&raw mut PANEL)).as_mut() } }
fn state_for(id: u64) -> Option<&'static mut Setup> {
    state().filter(|s| s.id == id).or_else(|| toolbar_state().filter(|s| s.id == id)).or_else(|| panel_state().filter(|s| s.id == id))
}

/// The popup's web view, for a download that waits on a save prompt.
pub fn controller(id: u64) -> Option<Obj> { state_for(id).map(|s| s.controller).filter(|c| !c.is_null()) }

pub fn callback_live(id: u64) -> bool {
    state_for(id).is_some_and(|s| !s.core.is_null())
}

pub fn website_view() -> Option<(u64, Obj)> {
    let s = state()?;
    (!s.core.is_null() && s.policy.website()).then_some((s.id, s.core))
}

pub unsafe fn show_toolbar(target: &str, anchor: Rect) {
    unsafe {
        let a = app();
        if a.preferences.private || a.env.is_null() || a.engine.is_none() || crate::browser_failed() { return; }
        let origin = crate::origin(target);
        if !origin.starts_with("chrome-extension://") { return; }
        let owner = a.tabs.get(a.active).map_or(0, |tab| tab.id);
        let toggle = toolbar_state().is_some_and(|s| s.top == target);
        close_toolbar();
        if toggle { return; }
        let instance = crate::GetModuleHandleW(null());
        let class = wide("RaijinExtensionToolbarPopup");
        register_class(&class, instance);
        let mut size = [crate::px(380.0), crate::px(420.0)];
        let mut point = crate::menu_style::screen_point([anchor.right - size[0], anchor.bottom + crate::px(4.0)]);
        if let Some(work) = crate::fullscreen::work_area(a.main) {
            size[0] = size[0].min(work.right - work.left);
            size[1] = size[1].min(work.bottom - work.top);
            point[0] = point[0].clamp(work.left, work.right - size[0]);
            point[1] = point[1].clamp(work.top, work.bottom - size[1]);
        }
        let window = crate::CreateWindowExW(0x80, class.as_ptr(), wide("Extension - Raijin").as_ptr(),
            0x82000000, point[0], point[1], size[0], size[1], a.main, null_mut(), instance, null_mut());
        if window.is_null() { return; }
        crate::ui::round_window(window); // a borderless popup: rounded like every other Raijin panel
        a.next += 1;
        let id = a.next;
        TOOLBAR = Some(Setup { id, window, address: null_mut(), opener: owner, epoch: 0, source: String::new(),
            policy: Opener::Toolbar(origin.into()), pending: None, controller: null_mut(), core: null_mut(),
            top: target.into(), blocked: 0, anchor: [point[0] + size[0], point[1]], fits: 0, last: [0, 0], since: 0, docked: false, refused: None });
        if crate::SetTimer(window, TIMER, 8000, null_mut()) == 0
            || !crate::profiles::create_for(a.env, window, id, a.preferences, Event::SetupController) {
            close_toolbar();
        }
    }
}

// --- Extension side panels (Chrome's side_panel.default_path; WebView2 has no browser UI to show them) -------------------
// Opened from the extension's toolbar entry, docked to the right of the page and kept across tab switches (as Chrome's global
// panel is); its web view exists only while it is open. Same boundaries as toolbar popups: its own extension origin, the
// request filter, no host bridge, normal windows only.
pub const PANEL_HEAD: f32 = 40.0; const PANEL_W: f32 = 400.0;
// WebView2 presents a toolbar popup as the current tab, but omits its extension document from getAllFrames.
// After pairing, iCloud hides its PIN UI and expects a frame before showing its own status and Manage Passwords.
// Report only the popup's own frame when WebView2 returns an empty list for it. Apple handles the pairing state
// and the button. No other tab, URL, credential, permission or native message is supplied by Raijin.
const ICLOUD_ORIGIN: &str = "chrome-extension://pejdijmoenmkgeppbflobdenhhabjlaj";
const ICLOUD_TOOLBAR_SHIM: &str = r#";(() => {
    if (window !== top || location.origin !== "chrome-extension://pejdijmoenmkgeppbflobdenhhabjlaj"
        || location.pathname !== "/page_popup.html" || new URLSearchParams(location.search).get("popupWindow")) return;
    const navigation = chrome.webNavigation;
    if (typeof navigation?.getAllFrames !== "function" || typeof chrome.tabs?.getCurrent !== "function") return;
    const getFrames = navigation.getAllFrames.bind(navigation);
    navigation.getAllFrames = function(details, callback) {
        if (typeof callback !== "function") return getFrames(...arguments);
        chrome.tabs.getCurrent(popup => {
            if (chrome.runtime.lastError || !popup || !Number.isInteger(popup.id) || popup.id !== details?.tabId) {
                getFrames(details, callback);
                return;
            }
            getFrames(details, frames => {
                if (!chrome.runtime.lastError && Array.isArray(frames) && frames.length === 0) {
                    callback([{frameId: 0, parentFrameId: -1, frameType: "outermost_frame", url: location.href}]);
                } else {
                    callback(frames);
                }
            });
        });
    };
})();"#;
// OpenAI's ChatGPT extension (hehggadaopoacecdllhhajmbjkdcmajg) signs in from its side panel by asking its background to open
// chatgpt.com in a new browser tab (chrome.tabs.create), which WebView2 cannot do: nothing opened. For that extension only, in
// its own side panel page only, this maps the panel's sign-in/sign-out/open request to a window opened by the click itself,
// which Raijin shows in its extension sign-in window (same origin rules as any extension window). No other extension, page or
// API is touched; the panel reloads when that window closes.
const CHATGPT_ORIGIN: &str = "chrome-extension://hehggadaopoacecdllhhajmbjkdcmajg";
const CHATGPT_PANEL_SHIM: &str = r#";(()=>{try{if(location.origin!=="chrome-extension://hehggadaopoacecdllhhajmbjkdcmajg"||!location.pathname.startsWith("/codex-work-sidepanel"))return;const r=chrome.runtime,send=r.sendMessage.bind(r);r.sendMessage=function(m,...rest){if(m&&typeof m==="object"&&m.type==="CODEX_WORK_SIDE_PANEL_AUTH_OPEN"){const p=m.action==="logout"?"/auth/logout":m.action==="login"?"/auth/login?next=%2F":"/";window.open("https://chatgpt.com"+p,"_blank");return Promise.resolve({ok:true});}return send(m,...rest);};}catch(e){}})();"#;
pub fn panel_width() -> i32 { if panel_state().is_some() { crate::px(PANEL_W) } else { 0 } }
pub fn panel_open() -> bool { panel_state().is_some() }
pub unsafe fn place_panel(r: Rect) { unsafe { if let Some(s) = panel_state() { crate::MoveWindow(s.window, r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1), 1); } } }
pub unsafe fn toggle_panel(target: &str, title: &str) {
    unsafe {
        let a = app();
        if a.preferences.private || a.env.is_null() || a.engine.is_none() || crate::browser_failed() { return; }
        let origin = crate::origin(target);
        if !origin.starts_with("chrome-extension://") { return; }
        let same = panel_state().is_some_and(|s| crate::origin(&s.top) == origin);
        close_panel();
        if same { return; } // the toolbar entry again: the panel closes
        let instance = crate::GetModuleHandleW(null());
        let class = wide("RaijinExtensionSidePanel");
        register_class(&class, instance);
        let window = crate::CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), 0x52000000, 0, 0, 1, 1, a.main, null_mut(), instance, null_mut()); // WS_CHILD|WS_VISIBLE|WS_CLIPCHILDREN
        if window.is_null() { return; }
        a.next += 1;
        let id = a.next;
        PANEL = Some(Setup { id, window, address: null_mut(), opener: a.tabs.get(a.active).map_or(0, |t| t.id), epoch: 0, source: title.chars().take(80).collect(),
            policy: Opener::Toolbar(origin.into()), pending: None, controller: null_mut(), core: null_mut(), top: target.into(), blocked: 0,
            anchor: [0, 0], fits: 0, last: [0, 0], since: 0, docked: true, refused: None });
        crate::refresh_layout(); // the page makes room and the panel takes its place
        if crate::SetTimer(window, TIMER, 8000, null_mut()) == 0
            || !crate::profiles::create_for(a.env, window, id, a.preferences, Event::SetupController) {
            close_panel();
        }
    }
}
/// The main window moved: the docked side panel's page is told, as the tab's is.
pub unsafe fn main_moved() { unsafe { if let Some(s) = panel_state() && !s.controller.is_null() { call!(s.controller, 23, fn()); } } }
pub unsafe fn close_panel() {
    unsafe {
        let Some(s) = (*(&raw mut PANEL)).take() else { return; };
        if state().is_some_and(|child| child.opener == s.id) { close(); }
        release(s);
        crate::refresh_layout();
    }
}
// The panel's header: its extension's name and a close button, in the theme's panel colours.
fn panel_close_box(width: i32) -> Rect { Rect { left: width - crate::px(40.0), top: crate::px(4.0), right: width - crate::px(8.0), bottom: crate::px(PANEL_HEAD - 4.0) } }
unsafe fn paint_panel_head(h: Obj, s: &Setup) {
    unsafe {
        #[repr(C)] struct Paint { dc: Obj, erase: i32, rect: Rect, restore: i32, update: i32, reserved: [u8; 32] }
        #[link(name = "user32")] unsafe extern "system" { fn BeginPaint(h: Obj, p: *mut Paint) -> Obj; fn EndPaint(h: Obj, p: *const Paint) -> i32; }
        let mut p: Paint = std::mem::zeroed(); let dc = BeginPaint(h, &mut p);
        let mut r = crate::NONE; crate::GetClientRect(h, &mut r);
        let head = Rect { left: 0, top: 0, right: r.right, bottom: crate::px(PANEL_HEAD) };
        let bg = crate::CreateSolidBrush(crate::theme::app_bg()); crate::FillRect(dc, &head, bg); crate::DeleteObject(bg);
        let line = crate::CreateSolidBrush(crate::theme::line()); crate::FillRect(dc, &Rect { left: 0, top: 0, right: 1, bottom: r.bottom }, line); crate::FillRect(dc, &Rect { left: 0, top: head.bottom - 1, right: r.right, bottom: head.bottom }, line); crate::DeleteObject(line);
        crate::SetBkMode(dc, 1);
        let old = crate::SelectObject(dc, crate::ui::cached_font(crate::px(13.0), 600, "Segoe UI")); crate::SetTextColor(dc, crate::theme::text());
        let mut t = Rect { left: crate::px(14.0), top: 0, right: r.right - crate::px(48.0), bottom: head.bottom }; let w = wide(&s.source); crate::DrawTextW(dc, w.as_ptr(), -1, &mut t, 0x8824);
        let close = panel_close_box(r.right);
        crate::SelectObject(dc, app().icons); crate::SetTextColor(dc, crate::theme::muted()); let mut c = close; let x = wide("\u{E711}"); crate::DrawTextW(dc, x.as_ptr(), -1, &mut c, 0x25);
        crate::SelectObject(dc, old); EndPaint(h, &p);
    }
}

unsafe fn register_class(class: &[u16], instance: Obj) {
    unsafe {
        crate::RegisterClassExW(&crate::WndClassEx {
            size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: window_proc,
            cls: 0, wnd: 0, instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512),
            background: 6usize as Obj, menu: null(), name: class.as_ptr(), small_icon: null_mut(),
        });
    }
}

pub unsafe fn open(opener: u64, source: String, policy: Opener, target: &str, args: Obj) {
    unsafe {
        let a = app();
        if a.env.is_null() || a.engine.is_none()
            || !policy.still_allowed() || !policy.allowed_target(target) { return; }
        let epoch = if toolbar_state().is_some_and(|s| s.id == opener) || panel_state().is_some_and(|s| s.id == opener) { 0 } else {
            let Some(index) = crate::tab_index(opener) else { return; };
            let tab = &a.tabs[index];
            if !crate::permissions::current(opener, tab.core) || (tab.loading && !policy.website()) { return; }
            tab.epoch
        };
        if let Some(existing) = state() {
            // A window a click opened gives way to the next click's window, so it never silently swallows it. A sign-in
            // window stays (it may be mid-way through something) and is brought forward.
            if !(policy.website() && matches!(existing.policy, Opener::Click(_))) {
                if existing.opener == opener && existing.epoch == epoch && policy.website() && existing.policy.website() {
                    SetForegroundWindow(existing.window);
                }
                return;
            }
            close();
        }
        let mut deferral = null_mut();
        if call!(args, 9, fn(*mut Obj), &mut deferral) < 0 || deferral.is_null() {
            webview::release(deferral);
            return;
        }
        webview::add_ref(args);
        let pending = Pending { args, deferral };
        let instance = crate::GetModuleHandleW(null());
        let (class, title) = match policy {
            Opener::Extension(_) => ("RaijinExtensionSetup", "Extension setup - Raijin"),
            Opener::SignIn(_) | Opener::Click(_) if a.preferences.private => ("RaijinWebsitePopup", "Website pop-up - Raijin — Private"),
            Opener::SignIn(_) | Opener::Click(_) => ("RaijinWebsitePopup", "Website pop-up - Raijin"),
            Opener::Toolbar(_) => return,
        };
        let class = wide(class);
        register_class(&class, instance);
        let owner = toolbar_state().filter(|s| s.id == opener).map_or(a.main, |s| s.window);
        let window = crate::CreateWindowExW(0x80, class.as_ptr(), wide(title).as_ptr(),
            0x02CF0000, i32::MIN, i32::MIN, crate::px(720.0), crate::px(640.0),
            owner, null_mut(), instance, null_mut());
        if window.is_null() { return; }
        let address = crate::CreateWindowExW(0x200, wide("EDIT").as_ptr(), wide(target).as_ptr(),
            0x50010880, 0, 0, 1, 1, window, null_mut(), instance, null_mut());
        if address.is_null() { crate::DestroyWindow(window); return; }
        crate::SendMessageW(address, 0x30, a.font as usize, 1);
        a.next += 1;
        let id = a.next;
        SETUP = Some(Setup { id, window, address, opener, epoch, source, policy, pending: Some(pending),
            controller: null_mut(), core: null_mut(), top: target.into(), blocked: 0, anchor: [0, 0], fits: 0, last: [0, 0], since: 0, docked: false, refused: None });
        crate::security_check("setup-window-created", true);
        if crate::SetTimer(window, TIMER, 8000, null_mut()) == 0
            || !crate::profiles::create_for(a.env, window, id, a.preferences, Event::SetupController) {
            close();
        }
    }
}

pub unsafe fn close() {
    unsafe {
        if let Some(s) = (*(&raw mut SETUP)).take() {
            let from_panel = panel_state().filter(|p| p.id == s.opener).map(|p| p.core);
            release(s);
            if let Some(core) = from_panel.filter(|c| !c.is_null()) { call!(core, 31, fn()); } // a sign-in window from the side panel closed: the panel reloads (Reload)
        }
    }
}

pub unsafe fn close_toolbar() {
    unsafe {
        if let Some(s) = (*(&raw mut TOOLBAR)).take() {
            if state().is_some_and(|child| child.opener == s.id) { close(); }
            release(s);
        }
    }
}

unsafe fn close_id(id: u64) {
    unsafe {
        if toolbar_state().is_some_and(|s| s.id == id) { close_toolbar(); }
        else if panel_state().is_some_and(|s| s.id == id) { close_panel(); }
        else if state().is_some_and(|s| s.id == id) { close(); }
    }
}

unsafe fn release(s: Setup) {
    unsafe {
        crate::identity::closed(s.id);
        crate::frame_filter::forget(s.id);
        crate::KillTimer(s.window, TIMER);
        drop(s.pending);
        if !s.controller.is_null() && crate::downloads::active_for(s.id) {
            // Its download keeps running: the hidden view moves to the main window and is closed when the download ends.
            call!(s.controller, 22, fn(Obj), app().main); // put_ParentWindow
            crate::downloads::retain(s.id, s.controller, s.core);
        } else {
            if !s.controller.is_null() { call!(s.controller, 24, fn()); }
            webview::release(s.core);
            webview::release(s.controller);
        }
        crate::DestroyWindow(s.window);
    }
}

pub unsafe fn opener_changed(id: u64) {
    unsafe {
        if toolbar_state().is_some_and(|s| s.opener == id) { close_toolbar(); }
        if state().is_some_and(|s| s.opener == id) { close(); }
    }
}

unsafe fn resize(s: &Setup) {
    unsafe {
        let mut r = crate::NONE;
        crate::GetClientRect(s.window, &mut r);
        if s.docked { r.top = crate::px(PANEL_HEAD); } // the side panel's own header (title and close)
        if !s.address.is_null() {
            r.top = crate::px(32.0);
            crate::MoveWindow(s.address, 0, 0, r.right, r.top, 1);
        }
        if !s.controller.is_null() && r.bottom > r.top { call!(s.controller, 6, fn(Rect), r); }
    }
}

unsafe extern "system" fn window_proc(h: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        let id = state().filter(|s| s.window == h).or_else(|| toolbar_state().filter(|s| s.window == h)).or_else(|| panel_state().filter(|s| s.window == h)).map(|s| s.id);
        if let Some(id) = id {
            match msg {
                0x0113 if w == FIT => { if let Some(s) = toolbar_state().filter(|s| s.id == id) {
                    if tick().saturating_sub(s.since) >= FIT_SHOW_MS as u64 { show_fitted(s); } // the page never settled: show it anyway
                    measure(s);
                } return 0; }
                0x000F if panel_state().is_some_and(|s| s.id == id) => { if let Some(s) = panel_state() { paint_panel_head(h, s); } return 0; }
                0x0202 if panel_state().is_some_and(|s| s.id == id) => { // the header's close button
                    let mut r = crate::NONE; crate::GetClientRect(h, &mut r); let c = panel_close_box(r.right);
                    let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                    if x >= c.left && x < c.right && y >= c.top && y < c.bottom { close_panel(); }
                    return 0;
                }
                0x0010 | 0x0113 => { close_id(id); return 0; } // WM_CLOSE or initialization timeout
                0x0014 => { // WM_ERASEBKGND: the theme's page colour (never a white flash in dark themes)
                    let mut r = crate::NONE; crate::GetClientRect(h, &mut r); let (cr, cg, cb) = crate::page_rgb();
                    let brush = crate::CreateSolidBrush(cr | (cg << 8) | (cb << 16)); crate::FillRect(w as Obj, &r, brush); crate::DeleteObject(brush); return 1;
                }
                0x0005 => if let Some(s) = state_for(id) { resize(s); },
                0x0003 => if let Some(s) = state_for(id) && !s.controller.is_null() { call!(s.controller, 23, fn()); }, // WM_MOVE: the page's drop-downs follow
                0x0007 => { if let Some(s) = state_for(id) && !s.docked && !s.controller.is_null() && crate::IsWindowVisible(h) != 0 { call!(s.controller, 12, fn(i32), 0); } return 0; } // WM_SETFOCUS (opened, or back from another window): typing goes to the page
                0x0006 if w & 0xffff == 0 && toolbar_state().is_some_and(|s| s.id == id) => {
                    crate::PostMessageW(h, 0x8001, 0, 0);
                }
                0x8001 if toolbar_state().is_some_and(|s| s.id == id) => {
                    if crate::GetForegroundWindow() != h && !state().is_some_and(|s| s.opener == id) { close_toolbar(); }
                    return 0;
                }
                _ => {}
            }
        }
        crate::DefWindowProcW(h, msg, w, l)
    }
}

unsafe fn subscribe(core: Obj, slot: usize, event: Event, id: u64) -> bool {
    unsafe {
        let h = handler(event, id);
        let mut token = 0i64;
        let hr = call!(core, slot, fn(*mut webview::Handler, *mut i64), h, &mut token);
        webview::release(h as Obj);
        hr >= 0
    }
}

unsafe fn controller_ready(id: u64, hr: i32, controller: Obj) {
    unsafe {
        let Some(s) = state_for(id) else {
            if hr >= 0 && !controller.is_null() { call!(controller, 24, fn()); }
            return;
        };
        if hr < 0 || controller.is_null() { close_id(id); return; }
        crate::security_check("setup-controller-ready", true);
        webview::add_ref(controller);
        s.controller = controller;
        let mut core = null_mut();
        let core_hr = call!(controller, 25, fn(*mut Obj), &mut core);
        s.core = core;
        if core_hr < 0 || core.is_null() { close_id(id); return; }
        let profile = crate::profiles::configure(core, app().preferences).is_some();
        crate::security_check("setup-profile", profile);
        let security = crate::security::configure(core, id);
        crate::security_check("setup-security", security);
        let mut configured = profile && security;
        for (slot, event, check) in [
            (7, Event::SetupNavigation, "setup-navigation"), (11, Event::SetupSource, "setup-source"),
            (44, Event::SetupPopup, "setup-popup"), (59, Event::SetupClose, "setup-close"),
            (25, Event::SetupProcessFailed, "setup-process-failed"),
            (15, Event::NavigationCompleted, "setup-navigation-completed"),
        ] {
            let ok = subscribe(core, slot, event, id);
            crate::security_check(check, ok);
            configured &= ok;
        }
        let downloads = crate::downloads::attach(core, id);
        crate::security_check("setup-downloads", downloads);
        configured &= downloads;
        crate::security_check("setup-boundaries-ready", configured);
        if !configured {
            close_id(id);
            return;
        }
        if s.policy.website() {
            // The engine's "this file can harm your device" question, which the downloads panel answers.
            crate::downloads::attach_security_check(core, id);
            crate::identity::configure(core, id);
            crate::csp::attach(core, id);
        }
        let Some(engine) = app().engine.clone() else { close_id(id); return; };
        let mut script = format!("{}{}", engine.scriptlets, crate::website_popups::page_links());
        if s.docked && crate::origin(&s.top) == CHATGPT_ORIGIN { script.push_str(CHATGPT_PANEL_SHIM); } // see CHATGPT_PANEL_SHIM
        if !s.docked && matches!(&s.policy, Opener::Toolbar(origin) if origin == ICLOUD_ORIGIN) {
            script.push_str(ICLOUD_TOOLBAR_SHIM);
        }
        let h = handler(Event::SetupScripts, id);
        let result = call!(core, 27, fn(*const u16, *mut webview::Handler), wide(&script).as_ptr(), h);
        crate::security_check("setup-scripts-requested", result >= 0);
        webview::release(h as Obj);
        if result < 0 { close_id(id); }
    }
}

unsafe fn handoff(id: u64, hr: i32, result: Obj) {
    unsafe {
        let Some(s) = state_for(id) else { return; };
        crate::security_check("setup-scripts-ready", hr >= 0 && !result.is_null());
        if hr < 0 || result.is_null() { close_id(id); return; }
        if matches!(s.policy, Opener::Toolbar(_)) {
            let ready = crate::attach_request_filter(s.core, id, Event::SetupResource)
                && call!(s.core, 5, fn(*const u16), wide(&s.top).as_ptr()) >= 0;
            if !ready { close_id(id); return; }
            if s.docked { // the side panel is already in place beside the page: show its page at once
                crate::KillTimer(s.window, TIMER); resize(s); crate::set_page_background(s.controller); call!(s.controller, 4, fn(i32), 1);
                return;
            }
            crate::KillTimer(s.window, TIMER);
            resize(s);
            crate::set_page_background(s.controller); // the theme colour, not white, before the page paints
            call!(s.controller, 4, fn(i32), 1);
            s.since = tick();
            crate::SetTimer(s.window, FIT, FIT_SHOW_MS, null_mut()); // shown at its fitted size once measured (or then)
            return;
        }
        let live = s.policy.still_allowed() && (toolbar_state().filter(|t| t.id == s.opener).or_else(|| panel_state().filter(|t| t.id == s.opener)).is_some_and(|t| {
            !t.core.is_null() && crate::website_popups::string(t.core, 4).as_deref() == Some(s.source.as_str())
        }) || crate::tab_index(s.opener).is_some_and(|i| {
            let tab = &app().tabs[i];
            tab.epoch == s.epoch && (!tab.loading || s.policy.website()) && !tab.core.is_null()
                && crate::permissions::current(s.opener, tab.core)
                && crate::website_popups::string(tab.core, 4).as_deref() == Some(s.source.as_str())
        }));
        crate::security_check("setup-opener-current", live);
        if !live { close(); return; }
        let Some(pending) = s.pending.take() else { return; };
        let attached = call!(pending.args, 4, fn(Obj), s.core) >= 0;
        crate::security_check("setup-opener-attached", attached);
        if !attached || !crate::attach_request_filter(s.core, s.id, Event::SetupResource) {
            close();
            return;
        }
        let window = s.window;
        let controller = s.controller;
        crate::KillTimer(window, TIMER);
        resize(s);
        drop(pending);
        if state().is_some_and(|s| s.window == window) {
            call!(controller, 4, fn(i32), 1);
            crate::ShowWindow(window, 5);
        }
    }
}

// Asks the toolbar popup's page for its size (host-initiated; the page has no channel to the browser).
unsafe fn measure(s: &Setup) {
    unsafe {
        if s.core.is_null() { return; }
        let h = handler(Event::PopupSize, s.id);
        call!(s.core, 29, fn(*const u16, *mut webview::Handler), wide(MEASURE).as_ptr(), h); // ExecuteScript
        webview::release(h as Obj);
    }
}
// The page's size in CSS pixels, as the window size it needs (Chrome's popup limits), hung from the toolbar button.
fn fit_size(css: [f64; 2], scale: f32) -> [i32; 2] {
    [((css[0].clamp(25.0, 800.0) as f32) * scale).round() as i32, ((css[1].clamp(25.0, 600.0) as f32) * scale).round() as i32]
}
unsafe fn fitted(id: u64, hr: i32, result: Obj) {
    unsafe {
        let Some(s) = toolbar_state().filter(|s| s.id == id) else { return; };
        let mut measured = None;
        if hr >= 0 && !result.is_null() {
            let p = result as *const u16; let mut n = 0; while n < 64 && *p.add(n) != 0 { n += 1; }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let v: Vec<f64> = text.trim_matches(|c| c == '[' || c == ']').split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if let [w, h] = v[..] && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                let mut size = fit_size([w, h], app().scale);
                let mut r = crate::NONE; crate::GetWindowRect(s.window, &mut r);
                let mut point = [s.anchor[0] - size[0], s.anchor[1]];
                if let Some(work) = crate::fullscreen::work_area(app().main) {
                    size = [size[0].min(work.right - work.left), size[1].min(work.bottom - work.top)];
                    point = [point[0].clamp(work.left, work.right - size[0]), point[1].clamp(work.top, work.bottom - size[1])];
                }
                if (r.right - r.left - size[0]).abs() > 1 || (r.bottom - r.top - size[1]).abs() > 1 {
                    crate::SetWindowPos(s.window, null_mut(), point[0], point[1], size[0], size[1], 0x0014); // NOZORDER|NOACTIVATE
                }
                measured = Some(size);
            }
        }
        if crate::IsWindowVisible(s.window) == 0 {
            // Not shown yet: wait (briefly) until the page's size settles, so the popup never jumps as it appears.
            let stable = measured.is_some_and(|m| m == s.last);
            if let Some(m) = measured { s.last = m; }
            s.fits = s.fits.saturating_add(1);
            if !stable && s.fits < 10 && tick().saturating_sub(s.since) < FIT_SHOW_MS as u64 { crate::SetTimer(s.window, FIT, 60, null_mut()); return; }
            s.fits = 0;
        }
        show_fitted(s);
        // Next measurement: soon after loading, then once a second while open.
        s.fits = s.fits.saturating_add(1);
        let next = FIT_STEPS[(s.fits as usize - 1).min(FIT_STEPS.len() - 1)];
        crate::SetTimer(s.window, FIT, next, null_mut());
    }
}
unsafe fn show_fitted(s: &mut Setup) {
    unsafe {
        if crate::IsWindowVisible(s.window) != 0 { return; }
        crate::popups::round_corners(s.window);
        crate::ShowWindow(s.window, 5);
        call!(s.controller, 12, fn(i32), 0);
    }
}

pub unsafe fn close_failed_request(id: u64) -> bool {
    unsafe {
        if state_for(id).is_none() { return false; }
        close_id(id);
        true
    }
}

pub unsafe fn event(event: Event, id: u64, first: usize, second: Obj) -> bool {
    unsafe {
        if matches!(event, Event::SetupController) {
            controller_ready(id, first as i32, second);
            return true;
        }
        let Some(s) = state_for(id) else {
            return matches!(event, Event::SetupScripts | Event::SetupNavigation | Event::SetupSource |
                Event::SetupPopup | Event::SetupClose | Event::SetupResource | Event::SetupProcessFailed);
        };
        match event {
            Event::SetupScripts => handoff(id, first as i32, second),
            Event::SetupNavigation => {
                let url = crate::website_popups::string(second, 3);
                if let Some(u) = url.as_deref() && s.policy.website() { crate::identity::navigating(id, s.core, u); }
                // A website window that opened blank and is now sent on (a popunder's usual path): the lists' popup rules apply to where it goes.
                // A sign-in window skipped the site's popup consent, so every place it is sent on is checked, not only a first blank page.
                if matches!(s.policy, Opener::SignIn(_) | Opener::Click(_))
                    && url.as_deref().is_some_and(|u| crate::website_popups::listed(u, &s.source)) {
                    // Cancelling alone does not stop the request on the measured runtime (seen in private windows), so
                    // the request filter answers it too. The window closes once the navigation has ended (below): closing
                    // it here let the request out before the filter was asked.
                    s.refused = url;
                    call!(second, 8, fn(i32), 1);
                    return true;
                }
                match url {
                    Some(url) if s.policy.allowed_target(&url) => {
                        if s.top != url { opener_changed(id); }
                        // A sign-in window opened from the ChatGPT side panel is done once ChatGPT sends it back to its start page.
                        let signed_in = panel_state().is_some_and(|p| p.id == s.opener) && crate::origin(&url) == "https://chatgpt.com"
                            && { let path = &url["https://chatgpt.com".len()..]; path.is_empty() || path == "/" || path.starts_with("/?") } && s.top != url && s.top.contains("/auth/");
                        s.top = url;
                        if signed_in { crate::PostMessageW(s.window, 0x0010, 0, 0); }
                    }
                    _ => if call!(second, 8, fn(i32), 1) < 0 { close_id(id); },
                }
            }
            Event::SetupSource => {
                if !s.address.is_null() && let Some(url) = crate::website_popups::string(s.core, 4) {
                    crate::SetWindowTextW(s.address, wide(&url).as_ptr());
                }
            }
            Event::SetupResource => {
                use crate::request_filter::{self, Outcome, Target};
                let request = crate::read_web_request(second);
                let Some(s) = state_for(id) else { return true; };
                let outcome = request.map_or(Outcome::Failed, |request| {
                    if s.refused.as_deref() == Some(request.url.as_str()) {
                        let answered = request_filter::respond(app().env, second, null_mut(), 403, "Blocked by Raijin", "Content-Length: 0\r\nCache-Control: no-store\r\n", None);
                        return if answered { Outcome::Blocked } else { Outcome::Failed };
                    }
                    crate::block_request(second, request, &s.top, &[])
                });
                let Some(s) = state_for(id) else { return true; };
                match outcome {
                    Outcome::Allow | Outcome::Served => {}
                    Outcome::Blocked => s.blocked = s.blocked.saturating_add(1),
                    Outcome::Failed => request_filter::contain(Target::Popup(id), s.core, second),
                }
            }
            Event::SetupProcessFailed => {
                use crate::process_failure::{self, Failure, PageFailure};
                match process_failure::read(second) {
                    Some(Failure::Browser) => crate::report_browser_failure(),
                    Some(Failure::Page(PageFailure::Renderer)) => {
                        crate::PostMessageW(app().main, process_failure::MESSAGE, 1, id as isize);
                    }
                    _ => {}
                }
            }
            Event::SetupPopup => {
                if call!(second, 6, fn(i32), 1) < 0 { close_id(id); return true; }
                if let Opener::Toolbar(origin) = &s.policy {
                    let mut gesture = 0;
                    if call!(second, 8, fn(*mut i32), &mut gesture) >= 0 && gesture != 0
                        && let Some(source) = website_popups::string(s.core, 4)
                        && crate::origin(&source) == origin
                        && website_popups::frame_source(second).is_some_and(|frame| crate::origin(&frame) == origin)
                        && let Some(target) = website_popups::string(second, 3) {
                        open(id, source, Opener::Extension(origin.clone()), &target, second);
                    }
                }
            }
            Event::SetupClose => { crate::PostMessageW(s.window, 0x0010, 0, 0); }
            Event::NavigationCompleted => {
                if s.refused.is_some() { crate::PostMessageW(s.window, 0x0010, 0, 0); }
                else if matches!(s.policy, Opener::Toolbar(_)) && !s.docked { s.fits = s.fits.min(1); measure(s); }
            }
            Event::PopupSize => if matches!(s.policy, Opener::Toolbar(_)) && !s.docked { fitted(id, first as i32, second); },
            Event::CertificateError => if !crate::security::cancel_certificate(second) { close_id(id); },
            Event::ExternalScheme => if !crate::security::cancel_external_scheme(second) { close_id(id); },
            Event::Permission => {
                let safe = webview::query_interface(second, &crate::permissions::ARGS3).is_some_and(|args3| {
                    let mut saves = 1;
                    let ok = call!(args3, 12, fn(i32), 0) >= 0 && call!(args3, 11, fn(*mut i32), &mut saves) >= 0 && saves == 0;
                    webview::release(args3);
                    ok
                });
                if call!(second, 7, fn(i32), 2) < 0 || !safe { close_id(id); }
            }
            Event::ScreenCapture => { if call!(second, 4, fn(i32), 1) < 0 { close_id(id); } }
            Event::DownloadStarting => {
                if !s.policy.website() { if call!(second, 5, fn(i32), 1) < 0 { close_id(id); } return true; }
                // A website window's download goes to the downloads panel like a tab's. A window that never showed a page
                // was only there to start the download, so it closes (release() keeps its download running).
                let blank = website_popups::string(s.core, 4).is_none_or(|u| u == "about:blank");
                let window = s.window;
                crate::downloads::starting(id, second);
                if blank { crate::PostMessageW(window, 0x0010, 0, 0); }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)] mod tests {
    #[test] fn toolbar_popups_fit_their_page_within_chromes_limits() {
        assert_eq!(super::fit_size([320.0, 140.0], 1.0), [320, 140]);
        assert_eq!(super::fit_size([320.0, 140.0], 1.5), [480, 210]);
        assert_eq!(super::fit_size([2000.0, 5000.0], 1.0), [800, 600]);
        assert_eq!(super::fit_size([1.0, 1.0], 1.25), [31, 31]);
    }
}
