// Raijin native shell, stage 1 (docs/NATIVE-SHELL-SCOPE.md): a Win32 window with a tab strip, navigation buttons and an
// address bar around WebView2, and network ad blocking through the native engine. No .NET and no third-party crates:
// the prototype measured 236 ms to a window and a 2 MB shell process. Not yet a replacement for the WPF browser: settings,
// session restore, history, downloads UI, extensions and the welcome come in later stages.
#![windows_subsystem = "windows"]
#![deny(unreachable_patterns)] // A window message handled twice (same id) once silently disabled crash handling
core::arch::global_asm!(include_str!(concat!(env!("OUT_DIR"), "/manifest.s")));
mod win32; mod cli; mod ws_shield; mod taskmgr;
mod occlusion; mod native_menus; mod identity;
mod app_links;
#[cfg(test)] mod robustness;
mod tabmotion;
mod favicon; mod bookmark_icons;
mod bookmark_bar;
mod icons;
mod bookmark_box;
mod vsync;
mod dialogs;
mod taskbar;
mod protection;
mod documents;
mod scriptlet_library;
mod sleep;
mod security;
mod profiles;
mod maintenance;
mod permissions;
mod permission_manager;
mod navigation;
mod environment;
mod preferences;
mod extupdates;
mod external;
mod external_app;
mod ed25519;
mod appupdate;
mod update_swap;
mod publisher;
mod filtermaint;
mod setup;
mod ui;
mod home;
mod frame;
mod fullscreen;
mod themes;
mod popups;
mod motion;
mod website_popups;
mod owned_popup;
mod settings;
mod internal_pages;
mod webview;
mod dark;
mod error_page; mod print_panel; mod page_prompts; mod status_chip; mod strip_tip; mod find_bar; mod pdf_bar; mod cert_page; mod engine_update;
mod welcome;
mod uninstall_ui; mod defaultbrowser;
mod history;
mod suggestions;
mod addressbar;
mod tabs;
mod session;
mod session_recovery;
mod controller_request;
mod deferred_error;
mod discard;
mod capture;
mod request_filter;
mod process_failure;
mod theme;
mod downloads;
mod session_cookies;
mod download_start;
mod file_picker;
mod kumo;
mod pagetools;
mod menu_style;
mod bookmarks;
mod library;
mod palette;
mod accessibility;
mod privacydata;
mod startup_privacy;
mod json;
mod csp;
mod frame_filter;
mod cname;
mod dynamic;
mod reqlog; mod crash_log;
#[cfg(feature = "fault-injection")] mod prof { use std::sync::atomic::{AtomicU64, Ordering::Relaxed}; static T: [AtomicU64; 4] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]; static RESP_N: AtomicU64 = AtomicU64::new(0); static BLOCKED: AtomicU64 = AtomicU64::new(0); static HIST: [AtomicU64; 8] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]; pub fn hist() -> String { HIST.iter().map(|h| h.load(Relaxed).to_string()).collect::<Vec<_>>().join("/") } pub fn add(i: usize, d: std::time::Duration) { if i == 3 { let us = d.as_micros() as u64; let b = if us < 10 { 0 } else if us < 20 { 1 } else if us < 40 { 2 } else if us < 80 { 3 } else if us < 160 { 4 } else if us < 320 { 5 } else if us < 1000 { 6 } else { 7 }; HIST[b].fetch_add(1, Relaxed); } T[i].fetch_add(d.as_nanos() as u64, Relaxed); if i == 2 { RESP_N.fetch_add(1, Relaxed); } } pub fn respond_stats() -> (u64, u64) { (T[2].load(Relaxed), RESP_N.load(Relaxed)) } pub fn decide_total() -> u64 { T[3].load(Relaxed) } pub fn count(b: bool) { if b { BLOCKED.fetch_add(1, Relaxed); } } pub fn snapshot() -> (u64, u64, u64) { (T[0].load(Relaxed), T[1].load(Relaxed), BLOCKED.load(Relaxed)) } }
mod reader;
mod media;
mod net;
mod translation_models;
mod translation;
mod translator;
mod browser_import;
mod importer;
mod extensions;
mod zip;
mod crx;
mod store;
mod window_place;
mod secure_dns;

use crate::win32::{DispatchMessageW, GetMessageW, Msg, TranslateMessage, cursor_pos, screen_to_client};
use std::ffi::c_void;
use std::path::PathBuf;
use std::rc::Rc;
use std::ptr::{null, null_mut};
use webview::{call, handler, take_string, wide, Event, Hr, Obj, Rect};

type Hwnd = *mut c_void;
pub(crate) type Hdc = *mut c_void;
#[repr(C)] struct WndClassEx { size: u32, style: u32, proc_: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize, cls: i32, wnd: i32,
    instance: *mut c_void, icon: *mut c_void, cursor: *mut c_void, background: *mut c_void, menu: *const u16, name: *const u16, small_icon: *mut c_void }
#[repr(C)] struct Paint { hdc: Hdc, erase: i32, rect: Rect, restore: i32, update: i32, reserved: [u8; 32] }

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassExW(c: *const WndClassEx) -> u16;
    fn CreateWindowExW(ex: u32, cls: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: *mut c_void, inst: *mut c_void, p: *mut c_void) -> Hwnd;
    fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(h: Hwnd) -> i32;
    fn GetClientRect(h: Hwnd, r: *mut Rect) -> i32;
    fn GetWindowRect(h: Hwnd, r: *mut Rect) -> i32;
    fn MoveWindow(h: Hwnd, x: i32, y: i32, w: i32, ht: i32, repaint: i32) -> i32;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, ht: i32, flags: u32) -> i32;
    fn SetTimer(h: Hwnd, id: usize, ms: u32, f: *mut c_void) -> usize;
    fn KillTimer(h: Hwnd, id: usize) -> i32;
    fn PostMessageW(h: Hwnd, message:u32, w:usize, l:isize)->i32;
    fn GetWindowTextW(h: Hwnd, buf: *mut u16, n: i32) -> i32;
    fn GetWindowTextLengthW(h: Hwnd) -> i32;
    fn SetWindowTextW(h: Hwnd, text: *const u16) -> i32;
    fn LoadCursorW(inst: *mut c_void, name: usize) -> *mut c_void;
    fn LoadImageW(inst: *mut c_void, name: usize, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void; fn GetSystemMetrics(i: i32) -> i32;
    fn ShowWindow(h: Hwnd, cmd: i32) -> i32;
    fn InvalidateRect(h: Hwnd, r: *const Rect, erase: i32) -> i32;
    fn BeginPaint(h: Hwnd, p: *mut Paint) -> Hdc;
    fn EndPaint(h: Hwnd, p: *const Paint) -> i32;
    fn FillRect(dc: Hdc, r: *const Rect, brush: *mut c_void) -> i32;
    fn DrawTextW(dc: Hdc, text: *const u16, n: i32, r: *mut Rect, format: u32) -> i32;
    fn SetFocus(h: Hwnd) -> Hwnd;
    fn GetFocus() -> Hwnd;
    fn SetCursor(c: *mut c_void) -> *mut c_void;
    fn SetCapture(h: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn IsWindowVisible(h: Hwnd) -> i32;
    fn IsIconic(h: Hwnd) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn GetKeyState(key: i32) -> i16;
    fn SendMessageW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
    fn GetDpiForWindow(h: Hwnd) -> u32;
    fn GetAncestor(h: Hwnd, flags: u32) -> Hwnd;
    fn ClientToScreen(h: Hwnd, p: *mut crate::win32::Point) -> i32;
    fn SetWinEventHook(min: u32, max: u32, module: *mut c_void, f: unsafe extern "system" fn(*mut c_void, u32, Hwnd, i32, i32, u32, u32), process: u32, thread: u32, flags: u32) -> *mut c_void;
}
// Every message box in the browser goes through the themed dialog (dialogs.rs); the system box is only the fallback if the dialog cannot be created.
#[allow(non_snake_case)] pub unsafe fn MessageBoxW(h: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32 { unsafe { dialogs::message_box(h, text, caption, kind) } }
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
    fn DeleteObject(o: *mut c_void) -> i32;
    fn SelectObject(dc: Hdc, o: *mut c_void) -> *mut c_void;
    fn SetTextColor(dc: Hdc, color: u32) -> u32;
    fn SetBkColor(dc: Hdc, color: u32) -> u32;
    fn SetBkMode(dc: Hdc, mode: i32) -> i32;
    fn RoundRect(dc: Hdc, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, out: u32, clip: u32, quality: u32, pitch: u32, face: *const u16) -> *mut c_void;
    fn CreateCompatibleDC(dc: Hdc) -> Hdc;
    fn CreateCompatibleBitmap(dc: Hdc, w: i32, h: i32) -> *mut c_void;
    fn BitBlt(dst: Hdc, x: i32, y: i32, w: i32, h: i32, src: Hdc, sx: i32, sy: i32, op: u32) -> i32;
    fn DeleteDC(dc: Hdc) -> i32;
    fn SaveDC(dc: Hdc) -> i32;
    fn RestoreDC(dc: Hdc, saved: i32) -> i32;
    fn IntersectClipRect(dc: Hdc, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn SetViewportOrgEx(dc: Hdc, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    fn MoveToEx(dc: Hdc, x: i32, y: i32, old: *mut c_void) -> i32;
    fn LineTo(dc: Hdc, x: i32, y: i32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const u8) -> *mut c_void;
}

// Midnight palette (ThemeService), as Windows COLORREF (0x00BBGGRR).
const fn rgb(hex: u32) -> u32 { ((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF) }

// The new tab page as WPF's HomePanel: the bolt over a soft accent glow, one headline and one search field in a gradient ring.
const HOME: &str = "<!doctype html><meta name=color-scheme content={CSCHEME}><title>New tab</title><style>html,body{margin:0;height:100%;background:{CBG};color:{CFG};font:16px 'Segoe UI Variable Text','Segoe UI',sans-serif}main{height:100%;display:flex;flex-direction:column;align-items:center;justify-content:center;padding-bottom:70px;box-sizing:border-box}.mark{position:relative;width:200px;height:132px;display:flex;align-items:center;justify-content:center}.mark:before{content:'';position:absolute;width:190px;height:190px;left:5px;top:-29px;border-radius:50%;background:radial-gradient(circle,rgba(60,214,180,.40),rgba(60,214,180,0) 70%);opacity:.55}.mark svg{position:relative;width:58px;height:66px}h1{font:700 56px 'Segoe UI Variable Display','Segoe UI';margin:0 0 34px}form{width:min(640px,calc(100vw - 88px))}.ring{padding:2px;border-radius:30px;background:linear-gradient(90deg,rgba(60,214,180,.5),rgba(59,139,234,.5))}.field{display:flex;align-items:center;height:56px;border-radius:28px;background:{CFIELD}}.field:focus-within{box-shadow:0 0 0 1px {CFOCUS}}.icon{font:18px 'Segoe Fluent Icons','Segoe MDL2 Assets';color:{CACCENT};margin:0 14px 0 24px}input{flex:1;min-width:0;border:0;background:transparent;color:{CFG};font-size:16px;outline:none;margin-right:28px}input::placeholder{color:{CMUTED}}</style><main><div class=mark aria-hidden=true><svg viewBox='3 0 20 26'><defs><linearGradient id=g x1=0 y1=0 x2=1 y2=1><stop offset=0 stop-color='#5FE8C8'/><stop offset=1 stop-color='#3B8BEA'/></linearGradient></defs><path d='M13 0L3 14H10L7 26L23 9H15L19 0Z' fill='url(#g)'/></svg></div><h1>Raijin</h1><form action={ACTION}><div class=ring><label class=field><span class=icon aria-hidden=true>&#xE721;</span><input name={FIELD} placeholder='Search the web or type a site' aria-label='Search with {ENGINE} or enter a URL' autofocus></label></div></form></main>";

struct Tab { id: u64, controller: Obj, core: Obj, title: String, url: String, top: String, loading: bool, pending: Option<String>,
    frame: u32, hidden_since: Option<std::time::Instant>, sleeping: bool, navigation_ready: bool,
    started: bool, registration: String, registration_revision: u64, doc_revision: u64,
    epoch:u64, navigation:u64, document:u64, styled:Option<(u64,u64)>, // The document whose hiding rules were sent, and a mark of those rules
    certificate_error:bool, capture:bool, suspend_epoch:Option<u64>, http:navigation::State, internal:bool,
    dark:Option<bool>, // Last website-dark override sent to this controller (None: not yet)
    csp_attached:bool, native_dark:bool, light_canvas:bool, probe_next:Option<(std::time::Instant,bool)>, // This document is dark by its own design (never darkened again); a delayed look is pending
    pinned:bool, // Pinned tabs come first (tabs.rs keeps the order)
    space:u64, // Its space's id, 0 for none (kumo.rs keeps each space's tabs together)
    notifies:String, // The origin the person allowed to notify here (this time only): while the tab stays on it, it is neither frozen nor discarded
    zoom:f64, muted:bool, awake:bool, playing:bool, quiet_since:Option<std::time::Instant>, // Page zoom kept while it has no page; muted by the person; never put to sleep; its document is playing audio (IsDocumentPlayingAudioChanged)
    blocked:u32, // Requests blocked for the current page
    deferred:bool, // Restored but not loaded yet: its page starts when the tab is first selected
    discarded:bool, scroll_back:Option<(f64,f64)>, discard_probe:Option<u64>, // Discarded for memory (discard.rs): scroll to restore after reload; epoch whose probe is in flight or found unsent input
    home:bool, // Shows the native new-tab page; its web view (if any) stays hidden until it is asked to go somewhere
    wanted:bool, // A web view is wanted for this new tab (typing, a click in a field, or a navigation)
    request: controller_request::Request, protection_failed: bool,
    process_failure: process_failure::PageFailure }
impl Tab{
    fn new(id:u64,url:Option<String>)->Self{let home=url.is_none() && !eager_home();Self{id,controller:null_mut(),core:null_mut(),title:String::new(),url:String::new(),top:String::new(),loading:url.is_some(),pending:url,frame:0,hidden_since:None,sleeping:false,navigation_ready:false,started:false,registration:String::new(),registration_revision:0,doc_revision:u64::MAX,epoch:0,navigation:0,document:0,styled:None,certificate_error:false,capture:false,suspend_epoch:None,http:navigation::State::default(),internal:false,dark:None,csp_attached:false,native_dark:false,light_canvas:false,probe_next:None,pinned:false,space:0,zoom:1.0,muted:false,awake:false,playing:false,quiet_since:None,notifies:String::new(),blocked:0,deferred:false,discarded:false,scroll_back:None,discard_probe:None,home,wanted:false,request:controller_request::Request::Idle,protection_failed:false,process_failure:process_failure::PageFailure::None}}
    fn navigation_started(&mut self,navigation:u64){self.epoch+=1;self.blocked=0;self.certificate_error=false;self.navigation=navigation;}
    fn content_loading(&mut self,navigation:u64,error:bool){
        if navigation==self.navigation{
            self.document=if error{0}else{navigation};
            // Old capture survives canceled/blocked navigation, but not replacement content.
            self.capture=false;
            if let Some(u)=self.http.upgrade.as_mut(){if u.navigation==Some(navigation){u.committed=true;}}
        }
    }
}
struct Frame { id: u64, tab: u64, core: Obj, styled: bool, revision: u64 } // `revision`: the scriptlet revision this frame is known to run (u64::MAX: unknown, so the next injection sends the full text)
// `--test-eager-home` (owned tests only, with --test-open-file): new tabs start their web view at once and show the former HTML
// new-tab page, as before 0.9.73, for suites that need a committed document straight after start-up.
static mut EAGER_HOME: bool = false;
fn eager_home() -> bool { unsafe { EAGER_HOME } }
struct App {
    closing: bool,
    environment_failed: bool,
    next_controller: u64,
    controller_fault: Option<controller_request::FixtureFault>,
    response_fault: Option<request_filter::Fault>,
    request_failures: Vec<request_filter::Pending>,
    browser_failure: process_failure::BrowserFailure,
    page_failure_pending: bool,
    browser_pid: u32,
    exit_observer: Option<process_failure::ExitObserver>,
    main: Hwnd, edit: Hwnd, env: Obj, tabs: Vec<Tab>, active: usize, next: u64, scale: f32,
    preferences: profiles::Preferences,
    settings:preferences::Store,settings_ui:Option<settings::Dialog>,settings_parked:Vec<settings::Dialog>,environment_options:Obj,
    maintenance: maintenance::State, policy_revision: u64,
    permission:Option<permissions::Pending>,
    http_review:Option<navigation::Review>,
    font: *mut c_void, icons: *mut c_void, data: PathBuf, test_open_file: bool,
    engine: Option<Rc<protection::Engine>>, engine_loader: Option<std::thread::JoinHandle<Option<SendEngine>>>,
    samples: sleep::Samples, sampling: bool,
    history: history::History, // Address-bar suggestions; private windows keep none
    tab_scroll: i32, tab_scroll_max: i32, top_tab_scroll:i32, top_tab_max:i32, // Independent side/top tab scroll offsets in pixels
    session: session::Session, session_individual_close: bool, // An explicit close can retire its window from the profile session.
    session_save_failed: bool,
    charge_timer_running: bool,
    session_close_prompt: bool,
    downloads_close_confirmed: bool, // The owner chose to close with downloads running: a repeated close (sign-in pass) does not ask again
    spaces: Vec<kumo::Space>, next_space: u64, // Tab groups, in display order
    bookmarks: bookmarks::Bookmarks, library: Option<library::Page>, library_parked: Vec<library::Page>, // Saved bookmarks; the open Bookmarks/History page
    readers: Vec<reader::Page>, // Open Reader mode tabs
    paused: Vec<String>, // Origins where this window does not block (WPF "Pause native adblocking", this window only)
    frames: Vec<Frame>, next_frame: u64,
    website_popups: website_popups::State,
}
struct SendEngine(protection::Engine);
unsafe impl Send for SendEngine {} // The engine is created on the loader thread and then used only on the UI thread.

static mut APP: Option<App> = None;
fn app() -> &'static mut App { unsafe { (*(&raw mut APP)).as_mut().expect("app") } }

fn tab_controller_generation(id: u64) -> Option<u64> {
    unsafe { (*(&raw const APP)).as_ref()? }.tabs.iter().find(|t| t.id == id)?.request.live()
}

// Layout in device-independent pixels, scaled for the window's DPI.
// Horizontal: tabs above the toolbar. Vertical (WPF TabPosition.Side): toolbar across the top, tabs in a left sidebar.
const TOOL_H: f32 = 52.0; const BTN: f32 = 36.0; const SIDE_ROW: f32 = 36.0; // WPF MainWindow rows: title strip 40, toolbar 52
// Where a tab shows its audio state (speaker, or crossed speaker when muted) and where a click toggles mute: before the title, or a corner badge on a pinned icon-only tab.
fn audio_rect(r: &Rect, compact: bool) -> Rect {
    if compact { Rect { left: r.right - px(18.0), top: r.bottom - px(20.0), right: r.right - px(2.0), bottom: r.bottom - px(4.0) } }
    else { let left = r.left + px(if vertical() { 40.0 } else { 34.0 }); Rect { left, top: r.top, right: left + px(18.0), bottom: r.bottom } }
}
fn side_w() -> f32 { app().settings.value.sidebar_width as f32 }
fn px(v: f32) -> i32 { (v * app().scale).round() as i32 }
fn vertical() -> bool { app().settings.value.vertical_tabs }
// Slim vertical tabs (owner's concept K, 2026-12-07): the sidebar is a 60 px strip of site icons beside the page. Since 2026-12-09
// (owner: "make that compact bar the actual vertical tabs and no additional menus") nothing opens over the page: the hovered tab,
// Kumo or button shows its name in a pill beside the strip (strip_tip.rs).
const SLIM_W: f32 = 60.0;
fn rail_slim() -> bool { sidebar() && app().settings.value.slim_sidebar }
fn slim() -> bool { rail_slim() }
fn rail_w() -> f32 { if rail_slim() { SLIM_W } else { side_w() } } // what the page sits beside
fn strip_w() -> f32 { if slim() { SLIM_W } else { side_w() } } // how wide the tabs are laid out now
fn toolbar_top() -> i32 { frame::title_h() }
// WPF 0.9.29.2 sidebar: the New tab bar starts beside the toolbar (y 50 at 1.0 scale), not below it.
fn side_top() -> i32 { if fullscreen::active(){0}else if compact_sidebar(){content_top() + px(9.0)}else{toolbar_top() + px(9.0)} }
// Narrow windows with the sidebar: the toolbar spans the whole width (toolbar_left), so the sidebar and its New tab bar start below
// the toolbar instead of beside it (they overlapped; 2026-12-05 consistency pass). Paint, hit testing, scrolling and accessibility all
// read side_top, so they move together.
fn compact_sidebar() -> bool { let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { GetClientRect(app().main, &mut c); } sidebar() && toolbar_left(c.right) == px(10.0) }
fn content_top() -> i32 { if fullscreen::active(){0}else{toolbar_top() + px(TOOL_H) + bookmark_bar::height()} }
// Ctrl+Shift+B hides the vertical sidebar (WPF SidebarVisible); the page then uses the full width.
fn sidebar() -> bool { vertical() && app().settings.value.sidebar_visible }
fn content_left() -> i32 { if fullscreen::active(){0}else if sidebar() { px(rail_w()) + px(2.0) } else { px(12.0) } }
// The page area: inside the rounded content card (WPF content Border), 12 px from the window's right and bottom edges.
// Frosted glass shows through the title strip in both layouts: no child window sits there. (A glass sidebar for vertical tabs had no backdrop behind it: its tint blended over black, a dark band under the title row; the sidebar is solid now.)
fn glass_area(width: i32, _height: i32) -> (i32, i32, i32, i32) { (0, 0, width, frame::title_h()) }
unsafe fn apply_backdrop() { unsafe { theme::backdrop(app().main, 0, frame::title_h()); } }
// An open extension side panel takes the right of the content area (outside fullscreen); the page keeps the rest.
fn side_panel_rect(client: Rect) -> Rect {
    let right = client.right - px(12.0);
    Rect { left: right - owned_popup::panel_width(), top: content_top(), right, bottom: (client.bottom - px(if vertical() { 24.0 } else { 12.0 })).max(content_top() + 1) }
}
pub unsafe fn refresh_layout() { unsafe { layout(); InvalidateRect(app().main, null(), 0); } }
fn content_rect(client: Rect, right_inset: f32) -> Rect {
    if fullscreen::active() { return client; }
    let left = content_left();
    let top = content_top();
    let panel = owned_popup::panel_width(); let panel = if panel > 0 { panel + px(8.0) } else { 0 };
    Rect {
        left, top,
        right: (client.right - px(right_inset) - panel).max(left + 1),
        bottom: (client.bottom - px(if vertical() { 24.0 } else { 12.0 })).max(top + 1),
    }
}
/// The whole area a web page fills, for a panel that covers the page: `page_rect` stops short of the page's own scroll bar.
fn page_cover() -> Rect { let mut client = NONE; unsafe { GetClientRect(app().main, &mut client); } web_view_rect(client) }
fn page_rect() -> Rect {
    let mut client = NONE;
    unsafe { GetClientRect(app().main, &mut client); }
    page_rect_from_client(client)
}
fn page_rect_from_client(client: Rect) -> Rect {
    content_rect(client, if vertical() { 14.0 } else { 12.0 })
}
fn web_view_rect(client: Rect) -> Rect {
    content_rect(client, 1.0) // Keep the frame line and remove the extra gutter beside the scrollbar.
}
// Empty space in the title strip and toolbar moves the window (HTCAPTION).
fn is_drag_area(x: i32, y: i32, width: i32) -> bool {
    let y = edge_y(y);
    let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { GetClientRect(app().main, &mut c); }
    if bookmark_bar::in_bar(x, y, width) { return false; } // The bookmarks bar strip: buttons and gaps alike are not a drag area
    let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom; let s = strip(width, c.bottom);
    !(s.tabs.iter().chain(s.heads.iter()).any(|r| inside(&clipped_top(*r,width))) || (!vertical()&&(inside(&clipped_top(space_button(),width))||top_scroll_buttons(width).iter().any(inside))) || inside(&clipped_top(s.plus,width)) || toolbar_buttons().iter().any(inside) || inside(&menu_rect(width)) || inside(&address_rect(width)) || inside(&zoom_rect(width)) || frame::caption_buttons(width).iter().any(inside))
}
// The sidebar's right edge (6 px inside it: the page covers everything beyond) drags to resize; double-click resets.
fn over_splitter(x: i32, y: i32) -> bool { sidebar() && !rail_slim() && y >= content_top() && x >= content_left() - px(6.0) && x < content_left() }
static mut RESIZING: bool = false;
static mut BOX_URL: Option<String> = None; // Test channel: the page whose bookmark box opens next
static mut REVIEW_PATH: Option<String> = None; // Fixture: an unpacked install that goes through the real review
unsafe fn set_sidebar_width(x: i32, save: bool) {
    unsafe {
        let a = app();
        let width = ((x as f32 / a.scale).round() as u32).clamp(preferences::SIDEBAR_MIN, preferences::SIDEBAR_MAX);
        if width != a.settings.value.sidebar_width { a.settings.value.sidebar_width = width; layout(); }
        // Saved with the other choices (private windows keep it in memory); a conflicting save keeps it for this window.
        if save { let value = a.settings.value.clone(); let _ = a.settings.apply(value); }
    }
}

fn tab_rects(width: i32, height: i32) -> (Vec<Rect>, Rect) { let s = strip(width, height); (s.tabs, s.plus) }
// Tabs (an empty rect while its space is collapsed), the new-tab button and one header per space (a.spaces order).
#[derive(Clone, Copy)] struct Side { spaces_label: Rect, spaces_plus: Rect, tabs_label: Rect }
struct Strip { tabs: Vec<Rect>, plus: Rect, heads: Vec<Rect>, side: Side }
const NONE: Rect = Rect { left: 0, top: 0, right: 0, bottom: 0 };
const SIDE_NONE: Side = Side { spaces_label: NONE, spaces_plus: NONE, tabs_label: NONE };
fn strip(width: i32, height: i32) -> Strip {
    let a = app();
    let mut tabs = vec![NONE; a.tabs.len()]; let mut heads = vec![NONE; a.spaces.len()];
    if vertical() && !sidebar() { return Strip { tabs, plus: NONE, heads, side: SIDE_NONE }; }
    // Display order: pinned tabs, each space (header then its tabs), then tabs in no space.
    let mut order: Vec<(bool, usize)> = (0..a.tabs.len()).filter(|i| a.tabs[*i].pinned).map(|i| (false, i)).collect();
    for (s, space) in a.spaces.iter().enumerate() {
        order.push((true, s));
        order.extend((0..a.tabs.len()).filter(|i| !a.tabs[*i].pinned && a.tabs[*i].space == space.id && !space.collapsed).map(|i| (false, i)));
    }
    order.extend((0..a.tabs.len()).filter(|i| !a.tabs[*i].pinned && kumo::index(a.tabs[*i].space).is_none()).map(|i| (false, i)));
    if vertical() {
        // WPF sidebar: the New tab bar (13,61 228x39), then the pane from y 120: "Spaces" with its + button, each space and its tabs,
        // a gap, "Tabs" and the pinned and other tabs (rows 44 px, 2 px apart). The pane scrolls between the bar and the bottom strip.
        let (left, right) = if slim() { (px(10.0), px(SLIM_W) - px(10.0)) } else { (px(13.0), px(side_w()) - px(11.0)) };
        let indent = if slim() { 0 } else { px(12.0) }; // a space's tabs sit inside its island
        let top = side_top();
        let new_tab = Rect { left, top, right, bottom: top + px(39.0) };
        let (pane_top, view_bottom) = side_view(height);
        let (row, step, head_row, head_step) = (px(44.0), px(48.0), px(36.0), px(38.0));
        let spaced = !a.spaces.is_empty();
        // The slim strip shows icons only, so it reserves no room for the "Spaces" and "Tabs" headings (that room was an empty gap under New tab).
        let (label_h, label_gap) = if slim() { (0, 0) } else { (px(26.0), px(if spaced { 12.0 } else { 23.0 })) };
        let lead = if !spaced { 0 } else if slim() { px(4.0) } else { px(8.0) }; // the first island's outline starts above its header: clear of the pane's edge and of the "+" button
        let mut content = lead + label_h;
        for sp in &a.spaces { content += head_step + px(14.0); if !sp.collapsed { content += step * a.tabs.iter().filter(|t| !t.pinned && t.space == sp.id).count() as i32; } } // + the gap after each island
        content += label_gap + label_h;
        content += step * a.tabs.iter().filter(|t| t.pinned || kumo::index(t.space).is_none()).count() as i32;
        a.tab_scroll_max = (content - (view_bottom - pane_top)).max(0); a.tab_scroll = a.tab_scroll.clamp(0, a.tab_scroll_max);
        let mut y = pane_top - a.tab_scroll;
        let spaces_plus = Rect { left: right - px(37.0), top: y, right: right - px(10.0), bottom: y + px(26.0) }; // in line with the counts and close buttons below
        let spaces_label = Rect { left: left + px(12.0), top: y + px(5.0), right: right - px(40.0), bottom: y + px(21.0) };
        y += lead + label_h;
        for (si, sp) in a.spaces.iter().enumerate() {
            heads[si] = Rect { left, top: y, right, bottom: y + head_row }; y += head_step;
            if !sp.collapsed { for i in (0..a.tabs.len()).filter(|i| !a.tabs[*i].pinned && a.tabs[*i].space == sp.id) { tabs[i] = Rect { left: left + indent, top: y, right, bottom: y + row }; y += step; } }
            y += px(14.0); // Room between tab islands
        }
        y += label_gap;
        let tabs_label = Rect { left: left + px(12.0), top: y, right, bottom: y + px(16.0) }; y += label_h;
        for i in (0..a.tabs.len()).filter(|i| a.tabs[*i].pinned).chain((0..a.tabs.len()).filter(|i| !a.tabs[*i].pinned && kumo::index(a.tabs[*i].space).is_none())) { tabs[i] = Rect { left, top: y, right, bottom: y + row }; y += step; }
        let side = if slim() { SIDE_NONE } else { Side { spaces_label, spaces_plus, tabs_label } }; // the slim strip shows icons only
        return Strip { tabs, plus: new_tab, heads, side };
    }
    // Horizontal tabs share the strip like Edge's: full width (184) while they fit, then they shrink evenly down to an icon-only
    // minimum; only past that does the strip scroll. While the pointer closes tabs one after another the width holds (the next
    // close button lands under the pointer) until the pointer leaves the strip.
    a.top_tab_max=0;let mut view=top_view(width);let plus=px(32.0);let pin=px(52.0);
    // Tab islands (Next Tech, concept P): each space is a rounded island (its header, then its tabs, slightly smaller) with room
    // around it; the island's outline is drawn in paint. A folded space's header also shows how many tabs it holds.
    let head_w=|s:&kumo::Space|px(22.0)+island_label_width(s).min(px(150.0))+px(8.0); // chevron, the measured name in 11 px bold capitals, then a little room
    let regular=order.iter().filter(|(h,i)|!*h&&!a.tabs[*i].pinned).count() as i32;
    let fixed:i32=order.iter().map(|&(h,i)|if h{px(22.0)+head_w(&a.spaces[i])}else if a.tabs[i].pinned{pin}else{0}).sum();
    let step=tab_step(view.right-view.left-top_lead()-plus-fixed,regular);
    let mut slots:Vec<(bool,usize,i32,i32)>=Vec::new();let mut x=0;let mut k=0;
    while k<order.len(){
        let (head,i)=order[k];
        if head{
            x+=px(14.0);let w=head_w(&a.spaces[i]);slots.push((true,i,x,x+w));x+=w;
            let mut j=k+1;while j<order.len()&&!order[j].0&&!a.tabs[order[j].1].pinned&&a.tabs[order[j].1].space==a.spaces[i].id{slots.push((false,order[j].1,x,x+step));x+=step;j+=1;}
            x+=px(8.0);k=j;continue;
        }
        let w=if a.tabs[i].pinned{pin}else{step};slots.push((false,i,x,x+w));x+=w;k+=1;
    }
    let total=top_lead()+x+plus;
    if total>view.right-view.left{a.top_tab_max=1;view=top_view(width);} // Scrolling: the tabs make room for the left arrow beside the name (they are at their smallest, so the total stays)
    a.top_tab_max=(total-(view.right-view.left)).max(0);a.top_tab_scroll=a.top_tab_scroll.clamp(0,a.top_tab_max);
    let base=view.left+top_lead()-a.top_tab_scroll;
    for (head,i,l,r) in slots{
        let (l,r)=(base+l,base+r);
        if head{heads[i]=Rect{left:l,top:px(9.0),right:r,bottom:px(31.0)};}
        else if !a.tabs[i].pinned&&kumo::index(a.tabs[i].space).is_some(){tabs[i]=Rect{left:l+px(2.0),top:px(8.0),right:r-px(2.0),bottom:px(32.0)};}
        else{tabs[i]=Rect{left:l+px(2.0),top:px(4.0),right:r-px(2.0),bottom:px(36.0)};}
    }
    Strip{tabs,plus:Rect{left:base+x,top:px(4.0),right:base+x+plus,bottom:px(36.0)},heads,side:SIDE_NONE}
}
const TAB_MAX:f32=184.0;const TAB_MIN:f32=56.0;
static mut TAB_STEP:i32=0;static mut FROZEN_STEP:Option<i32>=None;
// The width each unpinned horizontal tab gets for `room` pixels shared by `count` tabs (held while closing with the pointer).
fn tab_step(room:i32,count:i32)->i32{unsafe{
    let fit=if count>0{(room/count).clamp(px(TAB_MIN),px(TAB_MAX))}else{px(TAB_MAX)};
    let step=(*(&raw const FROZEN_STEP)).map_or(fit,|f|f.min(px(TAB_MAX)));TAB_STEP=step;step
}}
// A pointer close (button or middle click) holds the current width; leaving the strip or resizing lets the tabs spread again.
unsafe fn hold_tab_width(){unsafe{if !vertical()&&*(&raw const TAB_STEP)<px(TAB_MAX){FROZEN_STEP=Some(*(&raw const TAB_STEP));}}}
pub unsafe fn release_tab_width(){unsafe{if (*(&raw mut FROZEN_STEP)).take().is_some(){InvalidateRect(app().main,null(),0);}}}
// As Edge's tabs shrink: below 140 px only the selected tab and the one under the pointer show a close button (the others use the room for their title);
// below 72 px a tab is icon-only, and the selected one shows just its close button in the middle.
fn tight_tab(r:&Rect)->bool{!vertical()&&r.right-r.left<px(140.0)}
fn narrow_tab(r:&Rect)->bool{(!vertical()||slim())&&r.right-r.left<px(72.0)}
// Where tab `i` (drawn at `r`) shows its close button, if it shows one.
fn close_box(i:usize,r:&Rect)->Option<Rect>{
    let a=app();if slim()||a.tabs.get(i).is_none_or(|t|t.pinned){return None;} // the slim strip: icons only, close from the open sidebar
    if !tight_tab(r){return Some(tab_close_box(r));}
    let hovered=!narrow_tab(r)&&matches!(frame::hot(),Some((6|7,h)) if h==i); // the tab under the pointer shows its close button too
    if i!=a.active&&!hovered{return None;}
    if narrow_tab(r){let c=(r.left+r.right)/2;return Some(Rect{left:c-px(12.0),right:c+px(12.0),..*r});}
    Some(tab_close_box(r))
}
// The close button's click area: the right end of a tab that shows one (as before), or exactly the button on an icon-only tab.
fn close_hit(i:usize,r:&Rect,x:i32)->bool{match close_box(i,r){None=>false,Some(b)=>if narrow_tab(r){x>=b.left&&x<b.right}else{x>=r.right-px(if vertical(){38.0}else{28.0})}}}
// A horizontal tab island's header label: the space's name in capitals, with its tab count when folded.
fn island_font_slim()->Obj{ui::cached_font(px(12.0),700,"Segoe UI")}
fn island_label(s:&kumo::Space)->String{if s.collapsed{format!("{} \u{00B7} {}",s.name.to_uppercase(),kumo::count(s.id))}else{s.name.to_uppercase()}}
// Its measured width in pixels (11 px bold Segoe UI at the window's scale), cached by text and scale so layout stays cheap.
fn island_label_width(s:&kumo::Space)->i32{unsafe{
    static mut CACHE:Vec<(String,u32,i32)>=Vec::new();let cache=&mut *(&raw mut CACHE);
    let label=island_label(s);let scale=app().scale.to_bits();
    if let Some(&(_,_,w))=cache.iter().find(|(t,k,_)|*t==label&&*k==scale){return w;}
    let dc=CreateCompatibleDC(null_mut());let font=CreateFontW(-px(11.0),0,0,0,700,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());let old=SelectObject(dc,font);
    let mut r=Rect{left:0,top:0,right:0,bottom:0};let t=wide(&label);DrawTextW(dc,t.as_ptr(),-1,&mut r,0x0C20); // DT_CALCRECT|DT_SINGLELINE|DT_NOPREFIX
    SelectObject(dc,old);DeleteObject(font);DeleteDC(dc);
    if cache.len()>=32{cache.remove(0);}cache.push((label,scale,r.right));r.right
}}
// Extra room for the left scroll arrow while the strip scrolls; without it the arrow sat on the "Raijin" name. Private windows have the room already.
fn arrow_room()->i32{if app().top_tab_max>0&&!app().preferences.private{px(16.0)}else{0}}
fn top_view(width:i32)->Rect{let left=frame::brand_w()+px(24.0)+arrow_room();Rect{left,top:px(3.0),right:(frame::caption_buttons(width)[0].left-px(60.0)).max(left+px(1.0)),bottom:px(37.0)}}
fn top_scroll_buttons(width:i32)->[Rect;2]{let view=top_view(width);[Rect{left:view.left-px(24.0),right:view.left,top:px(4.0),bottom:px(36.0)},Rect{left:view.right,right:view.right+px(24.0),top:px(4.0),bottom:px(36.0)}]}
fn clipped_top(r:Rect,width:i32)->Rect{if vertical(){return r;}let v=top_view(width);let r=Rect{left:r.left.max(v.left),right:r.right.min(v.right),top:r.top,bottom:r.bottom};if r.right>r.left{r}else{NONE}}
unsafe fn glide_top(delta:i32,notch:bool){unsafe{motion::glide(motion::SCROLL_TOP,app().top_tab_scroll,delta,app().top_tab_max,notch,top_at);}}
unsafe fn top_at(at:i32){unsafe{let a=app();a.top_tab_scroll=at;let mut r=NONE;GetClientRect(a.main,&mut r);strip(r.right,r.bottom);r.bottom=frame::title_h();InvalidateRect(a.main,&r,0);}}
unsafe fn scroll_top(delta:i32){unsafe{motion::glide_stop(motion::SCROLL_TOP);app().top_tab_scroll=(app().top_tab_scroll+delta).max(0);let mut r=NONE;GetClientRect(app().main,&mut r);strip(r.right,r.bottom);InvalidateRect(app().main,null(),0);}}
fn visible(r: &Rect) -> bool { r.right > r.left }
// The tab under the pointer and whether it is over that tab's close button (hover highlight); same areas as clicks use.
/// The space header (tab island name) under a point, for its hover highlight (Next Tech P); the same visible area as the tabs.
pub fn head_under(x: i32, y: i32) -> Option<usize> {
    unsafe {
        let y = edge_y(y);
        let a = app(); if a.spaces.is_empty() { return None; } let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(a.main, &mut client);
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let shown = if vertical() { let (top, bottom) = side_view(client.bottom); y >= top && y < bottom } else { inside(&top_view(client.right)) };
        if !shown { return None; }
        strip(client.right, client.bottom).heads.iter().position(inside)
    }
}
pub fn tab_under(x: i32, y: i32) -> Option<(usize, bool)> {
    unsafe {
        let y = edge_y(y);
        let a = app(); let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(a.main, &mut client);
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let shown = if vertical() { let (top, bottom) = side_view(client.bottom); y >= top && y < bottom } else { inside(&top_view(client.right)) };
        if !shown { return None; }
        let (i, r) = tab_at(&strip(client.right, client.bottom).tabs, x, y)?;
        Some((i, close_hit(i, &r, x)))
    }
}
// The tab at a point and the rect it is hit in: the one drawn there while tabs move (tabmotion::pick).
fn tab_at(laid: &[Rect], x: i32, y: i32) -> Option<(usize, Rect)> {
    // Drawn places count only while tabs move: once settled they equal the layout after the next paint, and input that arrives
    // before that paint (a reorder, pin or unpin just applied) must not meet the places drawn before it.
    let a = app(); let moving = tabmotion::running();
    let shown: Vec<Option<Rect>> = a.tabs.iter().map(|t| if moving { tabmotion::drawn(t.id) } else { None }).collect();
    tabmotion::pick(laid, &shown, a.active, x, y)
}
fn tab_close_box(r: &Rect) -> Rect { if vertical() { Rect { left: r.right - px(35.0), top: r.top, right: r.right - px(12.0), bottom: r.bottom } } else { Rect { left: r.right - px(26.0), top: r.top, right: r.right - px(6.0), bottom: r.bottom } } }
// Horizontal tabs: the "+ Space" button before the first tab (WPF TopTabsHost).
// Normal windows match WPF 0.9.29.2 (plain name, no mark): the button sits 19 px further right and the first tab follows it.
// The "new space" button before the tabs is an icon (a folder with a plus); its name is in UI Automation.
fn top_lead() -> i32 { px(if app().preferences.private { 36.0 } else { 40.0 } + space_w() - 28.0) }
// A maximized window's tabs reach the top of the screen: the pointer pushed against the screen edge (the few pixels above the
// tab pills) hovers and clicks the tab, new-tab and space buttons below it instead of the window's drag area (a friend's video,
// 2026-12-07: the highlight dropped and a click there moved the window). Drawing is unchanged; restored windows keep that edge for
// resizing. Every strip hit test (hover, click, drag area, menus) reads the point through this.
pub fn edge_y(y: i32) -> i32 { if !vertical() && !fullscreen::active() && frame::maximized() && (0..px(4.0)).contains(&y) { px(20.0) } else { y } }
pub fn space_button() -> Rect { let private=app().preferences.private;let left=frame::brand_w()+px(if private { 28.0 } else { 32.0 })+arrow_room()-app().top_tab_scroll;Rect { left, top:px(6.0), right:left+px(space_w()), bottom:px(34.0) } }
// The new-space button: the Kumo cloud icon and a "Kumo" label (spaces are called Kumos, owner 2026-12-08; was "Space") (owner's choice over icon-only, 2026-12-01).
fn space_w() -> f32 { 74.0 }
// A Kumo (cloud) in the accent color holding a bolt: Raijin's own mark for its tab groups, drawn like the other Kumo Badge icons.
unsafe fn draw_space_icon(dc: Obj, cx: i32, cy: i32, tint: u32) { unsafe {
    let r = Rect { left: cx - px(10.0), top: cy - px(10.0), right: cx + px(10.0), bottom: cy + px(10.0) };
    let old = SetTextColor(dc, theme::strip_accent()); icons::draw_styled(dc, "\u{E753}", &r, tint, 0); SetTextColor(dc, old);
}}
// Vertical sidebar (WPF): New tab bar, then a scrolling pane (Spaces, Tabs), then the Saved / History / Downloads strip.
fn side_view(height: i32) -> (i32, i32) { (side_top() + px(39.0 + 20.0), height - px(if slim() { 112.0 } else { 78.0 })) }
fn nav_buttons(height: i32) -> [Rect; 3] {
    if slim() { // Saved, History and Downloads stacked in the strip
        let b = |t: f32| Rect { left: px(10.0), top: height - px(t), right: px(SLIM_W) - px(10.0), bottom: height - px(t) + px(32.0) };
        return [b(106.0), b(72.0), b(38.0)];
    }
    let top = height - px(70.0);
    let inset = px(10.0);
    let width = px(strip_w()) - inset * 2;
    std::array::from_fn(|i| Rect { left: inset + width * i as i32 / 3, top,
        right: inset + width * (i as i32 + 1) / 3, bottom: top + px(53.0) })
}
// WPF toolbar order: back, forward, reload, the address field, then extensions, downloads, shield, website dark mode and the
// menu. Indices: 0 back, 1 forward, 2 reload/stop, 3 Raijin Shield, 4 website dark mode, 5 downloads, 6 extensions.
fn toolbar_left(width: i32) -> i32 {
    // Span the sidebar at narrow widths to preserve space for the URL and all page actions.
    px(if sidebar() && !rail_slim() && width >= px(side_w() + 750.0) { side_w() + 10.0 } else { 10.0 })
}
fn toolbar_right(width: i32) -> i32 { width - px(12.0) }
fn btn_top() -> i32 { toolbar_top() + (px(TOOL_H) - px(BTN)) / 2 }
// WPF toolbar: [sidebar toggle], back, forward, reload, the address field, extensions, [downloads], shield, website dark mode, menu.
// Indices: 0 back, 1 forward, 2 reload/stop, 3 Raijin Shield, 4 website dark mode, 5 downloads when the sidebar is hidden,
// 6 extensions, 7 show/hide the sidebar (vertical only). Buttons are 36 px wide, touching.
fn toolbar_buttons() -> [Rect; 8] {
    let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { GetClientRect(app().main, &mut c); }
    let (y, b, step) = (btn_top(), px(BTN), px(BTN));
    let menu_left = toolbar_right(c.right) - px(BTN);
    let left = toolbar_left(c.right);
    let x0 = if vertical() { left + step + px(6.0) } else { left };
    std::array::from_fn(|i| { let x = match i {
        0..=2 => x0 + i as i32 * step, 4 => menu_left - step, 3 => menu_left - step * 2,
        5 => { if sidebar() || !downloads::button_shown() { return NONE; } menu_left - step * 3 }
        6 => menu_left - step * if sidebar() || !downloads::button_shown() { 3 } else { 4 },
        _ => { if !vertical() { return NONE; } left } };
        Rect { left: x, top: y, right: x + b, bottom: y + b } })
}
fn address_rect(_width: i32) -> Rect {
    let b = toolbar_buttons(); let top = toolbar_top() + (px(TOOL_H) - px(39.0)) / 2;
    let right = if zoom_label().is_some() { b[6].left - px(60.0) } else { b[6].left - px(6.0) };
    Rect { left: b[2].right + px(10.0), top, right, bottom: top + px(39.0) }
}
fn zoom_label() -> Option<i32> {
    if !web_page() { return None; }
    let value = (app().tabs[app().active].zoom * 100.0).round() as i32;
    (value != 100).then_some(value)
}
fn zoom_rect(width: i32) -> Rect {
    if zoom_label().is_none() { return NONE; }
    let bar = address_rect(width);
    Rect { left: bar.right + px(6.0), right: bar.right + px(56.0), top: bar.top + px(5.0), bottom: bar.bottom - px(5.0) }
}
// The bookmark star, inside the right end of the address pill (web pages only).
fn star_rect(width: i32) -> Rect { let b = address_rect(width); Rect { left: b.right - px(37.0), top: b.top + px(3.0), right: b.right - px(3.0), bottom: b.bottom - px(3.0) } }
// The optional search button (Settings > Layout and search, off by default): while the address is being typed it takes the
// star's place at the end of the field (the star belongs to the open page, not to what is typed) and does what Enter does.
unsafe fn search_button_rect(width: i32) -> Option<Rect> { unsafe { (app().settings.value.search_button && GetFocus() == app().edit).then(|| star_rect(width)) } }
// Enter in the address field, or its search button: go to what was typed and hand the focus to the page.
unsafe fn submit_address(field: Obj) {
    unsafe {
        let a = app();
        // The whole text, not a fixed buffer: a long address (OAuth, data or tracking URLs) must not be cut silently.
        let mut buf = vec![0u16; (GetWindowTextLengthW(field).max(0) as usize).min(MAX_ADDRESS_UNITS) + 1];
        let n = GetWindowTextW(field, buf.as_mut_ptr(), buf.len() as i32);
        let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let i = a.active; navigate(i, &text);
        if let Some(t) = a.tabs.get(a.active) { if !t.controller.is_null() { call!(t.controller, 12, fn(i32), 0); } } // MoveFocus to the page
    }
}
// Reader mode and translate, left of the star inside the field (WPF ReaderButton / TranslateButton).
fn reader_rect(width: i32) -> Rect { let s = star_rect(width); Rect { left: s.left - px(35.0), right: s.left - px(1.0), ..s } }
fn translate_rect(width: i32) -> Rect { let r = reader_rect(width); Rect { left: r.left - px(35.0), right: r.left - px(1.0), ..r } }
fn web_page() -> bool { app().tabs.get(app().active).is_some_and(|t| !t.internal && (t.url.starts_with("https://") || t.url.starts_with("http://"))) }
fn star_page() -> Option<(String, String)> { app().tabs.get(app().active).filter(|t| !t.internal && bookmarks::web(&t.url)).map(|t| (t.url.clone(), t.title.clone())) }
// The star, Ctrl+D and the menu's Bookmark this page (Edge parity): a page not yet saved is saved at once, then the bookmark box shows
// its name and folder; a saved page opens the same box to edit or remove it.
unsafe fn bookmark_star() {
    unsafe {
        let Some((url, title)) = star_page() else { return };
        let added = !app().bookmarks.contains(&url);
        if added { if let Err(e) = app().bookmarks.toggle(&url, &title) { error(&e); return; } library::bookmarks_changed(); bookmark_bar::changed(); }
        bookmark_box::show(&url, added);
        InvalidateRect(app().main, null(), 0);
    }
}
// Test channel only: saves or removes the page without the box.
unsafe fn toggle_bookmark() {
    unsafe {
        let Some((url, title)) = star_page() else { return };
        if let Err(e) = app().bookmarks.toggle(&url, &title) { error(&e); }
        library::bookmarks_changed(); bookmark_bar::changed();
    }
}
// "Add to Raijin" on a Chrome Web Store / Edge Add-ons / Firefox Add-ons listing, left of the star.
#[allow(dead_code)] fn store_rect(width: i32) -> Rect { let s = translate_rect(width); Rect { left: s.left - px(128.0), right: s.left - px(4.0), top: s.top + px(5.0), bottom: s.bottom - px(5.0) } }
// The main menu button, at the right end of the toolbar.
fn menu_rect(width: i32) -> Rect { Rect { left: toolbar_right(width) - px(BTN), top: btn_top(), right: toolbar_right(width), bottom: btn_top() + px(BTN) } }

// Height of one line of the address field's font (TEXTMETRIC tmHeight), 20 px when it cannot be read.
unsafe fn field_line_height() -> i32 {
    unsafe {
        #[link(name = "user32")] unsafe extern "system" { fn GetDC(h: *mut c_void) -> *mut c_void; fn ReleaseDC(h: *mut c_void, dc: *mut c_void) -> i32; }
        #[link(name = "gdi32")] unsafe extern "system" { fn GetTextMetricsW(dc: *mut c_void, tm: *mut i32) -> i32; }
        let dc = GetDC(app().edit); if dc.is_null() { return px(20.0); }
        let old = SelectObject(dc, app().font); let mut tm = [0i32; 15]; let ok = GetTextMetricsW(dc, tm.as_mut_ptr()) != 0; SelectObject(dc, old); ReleaseDC(app().edit, dc);
        if ok && tm[0] > 0 { tm[0] } else { px(20.0) }
    }
}

unsafe fn layout_address(width: i32) {
    unsafe {
        let bar = address_rect(width);
        let h = px(20.0);
        let right = translate_rect(width).left;
        // A single-line edit draws its text from the top of its window, so a centred 20 px box left the text about a pixel high. The box moves down by about a third of its spare height (h minus the font's real line height, 17 px of 20 at 100%): measured, that puts the text's x-height centre on the pill's centre (the full spare half overshot by a pixel).
        let line = field_line_height().min(h);
        MoveWindow(app().edit, bar.left + px(37.0), bar.top + (bar.bottom - bar.top - h) / 2 + (h - line + 2) / 3,(right - bar.left - px(41.0)).max(1), h, 1);
    }
}

unsafe fn refresh_address_layout() {
    unsafe {
        let mut client = NONE;
        GetClientRect(app().main, &mut client);
        layout_address(client.right);
        popups::refresh_zoom();
        InvalidateRect(app().main, null(), 0);
    }
}

unsafe fn layout() {
    unsafe {
        let a = app();
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(a.main, &mut r);
        ShowWindow(a.edit,if fullscreen::active(){0}else{5});
        layout_address(r.right);
        popups::refresh_zoom();
        if owned_popup::panel_open() { owned_popup::place_panel(side_panel_rect(r)); } // an extension side panel beside the page
        let active = a.active; if active < a.tabs.len() { set_visible(active, !a.tabs[active].home); } // The native new-tab page covers a waiting web view
        if let Some(tab) = a.tabs.get(a.active) {
            if !tab.controller.is_null() {
                call!(tab.controller, 6, fn(Rect), web_view_rect(r)); // put_Bounds: inside the content card
            }
        }
        home::place(page_rect());
        place_recovery_button();
        { let kind = match a.tabs.get(a.active) { Some(t) if t.internal => 2u8, Some(t) if t.home => 1, _ => 0 }; if fullscreen::active() { motion::surface(0, page_rect()); } else { motion::surface(kind, page_rect()); } }
        sync_charge_timer();
        internal_pages::resize();library::resize();extensions::resize();reader::resize();frame::round_children();print_panel::relayout();page_prompts::relayout();status_chip::relayout();find_bar::relayout();pdf_bar::relayout();engine_update::relayout();cert_page::relayout();InvalidateRect(a.main, null(), 0);
    }
}

fn mix_color(a: u32, b: u32, t: f32) -> u32 { let ch = |s: u32| { let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32); ((x + (y - x) * t) as u32) & 255 }; ch(0) | ch(8) << 8 | ch(16) << 16 }
// Charge line: while the active page loads, a short bolt of light runs along the top edge of the page (a still bolt when Windows animations are off).
const CHARGE_TIMER: usize = 10;
unsafe fn sync_charge_timer() {
    unsafe {
        let a = app();
        let animate = a.tabs.get(a.active).is_some_and(|tab| tab.loading)
            && IsIconic(a.main) == 0 && !WINDOW_CLOAKED && !WINDOW_OCCLUDED && !fullscreen::active() && motion::enabled();
        if animate == a.charge_timer_running { return; }
        if animate {
            a.charge_timer_running = true; vsync::want(vsync::CHARGE, true); // One frame per display refresh (vsync.rs)
        } else {
            vsync::want(vsync::CHARGE, false);
            a.charge_timer_running = false;
        }
    }
}
// The rows the loading line occupies, between the toolbar and the page card (nothing else is drawn there).
fn charge_rows(p: &Rect) -> Rect { let top = p.top - px(5.0); Rect { left: p.left, top, right: p.right, bottom: top + px(2.0).max(2) } }
unsafe fn charge_line(dc: Hdc, p: &Rect) {
    unsafe {
        let width = (p.right - p.left).max(8); let rows = charge_rows(p); let (top, bottom) = (rows.top, rows.bottom);
        let t = if motion::enabled() { (motion::now_us() % 1_300_000) as f32 / 1_300_000.0 } else { 0.35 };
        let (head, tail) = ((width as f32 * 0.07) as i32, (width as f32 * 0.35) as i32);
        let x = p.left + ((width + head + tail) as f32 * t) as i32 - tail;
        let fill = |l: i32, r: i32, color: u32| { let (l, r) = (l.max(p.left), r.min(p.right)); if r > l { let brush = CreateSolidBrush(color); FillRect(dc, &Rect { left: l, top, right: r, bottom }, brush); DeleteObject(brush); } };
        for k in 0..8 { let seg = tail / 8; fill(x + k * seg, x + (k + 1) * seg, mix_color(theme::app_bg(), theme::accent(), (k + 1) as f32 / 9.0)); }
        fill(x + tail, x + tail + head, theme::accent());
    }
}
fn page_area(client: &Rect) -> Rect { let a = app(); let web_view = a.tabs.get(a.active).is_some_and(|tab| !tab.home && !tab.internal && !tab.controller.is_null()); if web_view { web_view_rect(*client) } else { page_rect() } }
unsafe fn charge_tick(h: Hwnd) {
    unsafe {
        if !app().charge_timer_running { return; }
        sync_charge_timer();
        if !app().charge_timer_running { return; }
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c); let p = page_area(&c);
        let line = charge_rows(&p); InvalidateRect(h, &line, 0);
    }
}
// A thin overall-progress line under the downloads button: the accent while transferring, muted while everything is paused, a dim full line when no
// running download reports its size (no animation, so no timer).
unsafe fn draw_download_progress(dc: Hdc, r: &Rect, fraction: f32, paused: bool) {
    unsafe {
        let (w, h) = (((r.right - r.left) as f32 * 0.5) as i32, px(3.0).max(2));
        let left = r.left + ((r.right - r.left) - w) / 2; let top = r.bottom - px(6.0);
        ui::round_rect(dc, &ui::Rect { left, top, right: left + w, bottom: top + h }, h as f32 / 2.0, Some(theme::line()), None);
        let filled = if fraction < 0.0 { w } else { ((w as f32) * fraction.clamp(0.0, 1.0)) as i32 };
        if filled > 0 { ui::round_rect(dc, &ui::Rect { left, top, right: left + filled.max(h), bottom: top + h }, h as f32 / 2.0, Some(if paused || fraction < 0.0 { theme::muted() } else { theme::accent() }), None); }
    }
}
unsafe fn paint(hwnd: Hwnd) {
    unsafe {
        let _t = vsync::timed("paint-main"); let mut ps: Paint = std::mem::zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        render(hwnd, screen, ps.rect);
        EndPaint(hwnd, &ps);
    }
}
// The frame in window coordinates onto `screen` (the window's own paint DC).
unsafe fn render(hwnd: Hwnd, screen: Hdc, update: Rect) {
    unsafe {
        let a = app();
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(hwnd, &mut client);
        // Loading-line frames (about 64 a second) repaint only its two rows, not the whole frame into a window-sized bitmap.
        // Glass themes too (measured 2026-11-29: a full-frame repaint per loading-line frame cost ~21x the CPU): the line lies below the glass strip.
        if !fullscreen::active() && a.tabs.get(a.active).is_some_and(|t| t.loading) {
            let p = page_area(&client); let line = charge_rows(&p); let u = &update;
            if u.right > u.left && u.left >= line.left && u.right <= line.right && u.top >= line.top && u.bottom <= line.bottom {
                let (w, h) = (line.right - line.left, line.bottom - line.top);
                let dc = CreateCompatibleDC(screen); let bitmap = CreateCompatibleBitmap(screen, w, h); let old = SelectObject(dc, bitmap);
                let panel = CreateSolidBrush(theme::strip()); FillRect(dc, &Rect { left: 0, top: 0, right: w, bottom: h }, panel); DeleteObject(panel);
                charge_line(dc, &Rect { left: p.left - line.left, top: p.top - line.top, right: p.right - line.left, bottom: p.bottom - line.top });
                BitBlt(screen, line.left, line.top, w, h, dc, 0, 0, 0x00CC0020);
                SelectObject(dc, old); DeleteObject(bitmap); DeleteDC(dc); return;
            }
        }
        // Chrome only: the strip above the content, and in vertical mode the sidebar beside it.
        let height = client.bottom.max(content_top()); // The whole frame: title strip, toolbar, sidebar and the card around the page
        let dc = CreateCompatibleDC(screen);
        // A part of the frame (tab motion repaints only its strip, at the display's rate): a bitmap of that part, shifted so all the
        // drawing below keeps its window coordinates, and only that part copied to the screen. Frosted glass works on the whole frame.
        let part = { let u = &update; let r = Rect { left: u.left.max(0), top: u.top.max(0), right: u.right.min(client.right), bottom: u.bottom.min(height) };
            (!fullscreen::active() && r.right > r.left && r.bottom > r.top && (r.right - r.left < client.right || r.bottom - r.top < height)).then_some(r) }; // glass themes: the glass pass runs on the part as well
        let area = part.unwrap_or(Rect { left: 0, top: 0, right: client.right, bottom: height });
        let (bitmap, bits) = theme::frame_bitmap(screen, area.right - area.left, area.bottom - area.top); // 32-bit, so Frosted glass can carry alpha
        let old_bitmap = SelectObject(dc, bitmap);
        if part.is_some() { SetViewportOrgEx(dc, -area.left, -area.top, null_mut()); IntersectClipRect(dc, area.left, area.top, area.right, area.bottom); }
        let panel = CreateSolidBrush(theme::strip());
        FillRect(dc, &Rect { left: 0, top: 0, right: client.right, bottom: height }, panel);
        DeleteObject(panel);
        if !fullscreen::active() { theme::paint_band(dc, client.right, content_top(), toolbar_top(), toolbar_top() + px(TOOL_H) + bookmark_bar::height(), if sidebar() && !compact_sidebar() { px(side_w()) } else { 0 }, a.scale); } // An added store theme: header image and toolbar band
        SetBkMode(dc, 1);
        if fullscreen::active(){if home::shown(){home::paint(dc,page_rect());}BitBlt(screen,0,0,client.right,height,dc,0,0,0x00CC0020);SelectObject(dc,old_bitmap);DeleteObject(bitmap);DeleteDC(dc);return;}
        frame::paint(dc, client.right);
        if theme::glass() { // Frosted glass: a hairline where the glass title strip meets the solid frame below it, so the two surfaces read as intended
            let (gl, _, gr, gb) = glass_area(client.right, height); let edge = CreateSolidBrush(theme::line());
            FillRect(dc, &Rect { left: gl, top: gb - 1, right: gr, bottom: gb }, edge); DeleteObject(edge);
        }
        {
            let web_view = a.tabs.get(a.active).is_some_and(|tab| !tab.home && !tab.internal && !tab.controller.is_null());
            let p = if web_view { web_view_rect(client) } else { page_rect() };
            ui::round_rect(dc, &ui::Rect { left: p.left - 1, top: p.top - 1, right: p.right + 1, bottom: p.bottom + 1 }, 12.0 * a.scale, Some(theme::app_bg()), Some((theme::line(), 1.0)));
            if a.tabs.get(a.active).is_some_and(|t| t.loading) { charge_line(dc, &p); }
        }
        if home::shown() { let p = page_rect(); home::paint(dc, p); }
        let old_font = SelectObject(dc, a.font);
        if let Some(notice) = active_content_notice() {
            let mut area = page_rect();
            SetTextColor(dc, theme::text());
            if can_reload_crashed_page() {
                let card = recovery_card(area);
                ui::page_panel(dc, &ui::Rect { left: card.left, top: card.top, right: card.right, bottom: card.bottom }, theme::surface());
                let mut heading = Rect { top: card.top + px(19.0), bottom: card.top + px(52.0), ..card };
                let title = wide("This page crashed");
                let previous = SelectObject(dc, ui::cached_font(px(20.0), 600, "Segoe UI"));
                DrawTextW(dc, title.as_ptr(), -1, &mut heading, 0x0825);
                SelectObject(dc, previous);
                SetTextColor(dc, theme::muted());
                let mut detail = Rect { left: card.left + px(16.0), top: card.top + px(58.0), right: card.right - px(16.0), bottom: card.bottom - px(55.0) };
                let text = wide("Try reloading this tab. Your other tabs are still open.");
                DrawTextW(dc, text.as_ptr(), -1, &mut detail, 0x0811);
            } else {
                area.left += px(24.0);
                area.top += px(24.0);
                area.right -= px(24.0);
                DrawTextW(dc, wide(notice).as_ptr(), -1, &mut area, 0x0810);
            }
        }
        let Strip { tabs: laid, plus: plus_laid, heads: heads_laid, side } = strip(client.right, client.bottom);
        // Tab motion (tabmotion.rs): draw tabs, space headers and the + button where they are on their way to; clicks use the layout above.
        let (rects, clips, heads, plus, held) = {
            let mut items: Vec<(u64, Rect)> = a.tabs.iter().zip(laid.iter()).map(|(t, r)| (t.id, *r)).collect();
            for (s, r) in a.spaces.iter().zip(heads_laid.iter()) { items.push((tabmotion::head_key(s.id), *r)); }
            items.push((tabmotion::PLUS, plus_laid));
            let mut sig = Vec::with_capacity(a.tabs.len() * 2 + a.spaces.len() * 2);
            for t in &a.tabs { sig.push(t.id); sig.push(t.space | ((t.pinned as u64) << 62)); }
            for s in &a.spaces { sig.push(tabmotion::head_key(s.id)); sig.push(s.collapsed as u64); }
            let bounds = if vertical() { side_view(client.bottom) } else { let v = top_view(client.right); (v.left, v.right) };
            let held = tabs::dragged_id().and_then(|id| tab_index(id).and_then(|i| laid.get(i).and_then(|slot| tabs::held(id, slot, vertical(), bounds)).map(|r| (id, r))));
            let out = tabmotion::display(&items, &sig, vertical(), motion::now(), motion::enabled(), held);
            let n = a.tabs.len(); let m = a.spaces.len();
            if tabmotion::running() { vsync::want(vsync::TAB_MOTION, true); }
            (out[..n].iter().map(|s| s.rect).collect::<Vec<Rect>>(), out[..n].iter().map(|s| s.clip).collect::<Vec<Option<Rect>>>(), out[n..n + m].iter().map(|s| s.rect).collect::<Vec<Rect>>(), out[n + m].rect, held.and_then(|h| tab_index(h.0)))
        };
        let pen = CreatePen(5, 0, 0); let old_pen = SelectObject(dc, pen); // PS_NULL: shapes without outlines.
        let saved = SaveDC(dc); if vertical() { let (pt, vb) = side_view(client.bottom); IntersectClipRect(dc, 0, pt, px(strip_w()) + px(2.0), vb); }else{let v=top_view(client.right);IntersectClipRect(dc,v.left,v.top,v.right,v.bottom);} // Scrolled rows never cover the toolbar.
        let pins = a.tabs.iter().take_while(|t| t.pinned).count();
        if vertical() && pins > 0 && (pins < a.tabs.len() || !a.spaces.is_empty()) { // A line between pinned and other tabs.
            let r = rects[pins - 1];
            let line = CreatePen(0, 1, theme::line()); let old = SelectObject(dc, line);
            MoveToEx(dc, r.left + px(10.0), r.bottom + px(1.0), null_mut()); LineTo(dc, r.right - px(10.0), r.bottom + px(1.0));
            SelectObject(dc, old); DeleteObject(line);
        }
        // Tab islands (both layouts): a rounded outline in the space's colour around its header and tabs; no fill, so a glass
        // theme still shows through.
        for (si, s) in a.spaces.iter().enumerate() {
            let h = heads[si]; if !visible(&h) { continue; }
            let mine = || a.tabs.iter().enumerate().filter(|(i, t)| !t.pinned && t.space == s.id && visible(&rects[*i])).map(|(i, _)| i);
            let c = mix_color(theme::strip(), kumo::shown(s.color), 0.75);
            let island = if vertical() { Rect { left: h.left - px(4.0), top: h.top - px(3.0), right: h.right + px(4.0), bottom: mine().map(|i| rects[i].bottom).fold(h.bottom, i32::max) + if mine().next().is_some() { px(6.0) } else { px(3.0) } } } // a folded space: even padding round its header
                else { Rect { left: h.left - px(4.0), top: px(4.0), right: mine().map(|i| rects[i].right).fold(h.right, i32::max) + px(4.0), bottom: px(36.0) } };
            // The slim strip groups a space's tiles in one softly tinted container (outline as before).
            let fill = if slim() { Some(mix_color(theme::strip(), kumo::shown(s.color), 0.14)) } else { None };
            ui::round_rect(dc, &ui::Rect { left: island.left, top: island.top, right: island.right, bottom: island.bottom }, if vertical() { 14.0 } else { 16.0 } * a.scale, fill, Some((c, 1.5)));
        }
        let island_font = if vertical() { null_mut() } else { CreateFontW(-px(11.0), 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()) };
        // Space headers: open/closed chevron, the space's colour, its name, and how many tabs it holds (vertical; horizontal when folded).
        for (si, (s, r)) in a.spaces.iter().zip(heads.iter()).enumerate() {
            if frame::hot() == Some((9, si)) { let k = if vertical() { 0 } else { px(1.0) }; ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top - k, right: r.right, bottom: r.bottom + k }, if vertical() { 10.0 * a.scale } else { (r.bottom - r.top + 2 * k) as f32 / 2.0 }, Some(theme::strip_hover()), None); } // Hover: the name lights up like a tab (click folds the space)
            if slim() { // The slim strip: the space as a tile in its colour with its initial
                let (cx, cy, d) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2, px(26.0));
                ui::round_rect(dc, &ui::Rect { left: cx - d / 2, top: cy - d / 2, right: cx + d / 2, bottom: cy + d / 2 }, 8.0 * a.scale, Some(kumo::shown(s.color)), None);
                SelectObject(dc, island_font_slim()); SetTextColor(dc, 0xFFFFFF);
                let mut t = Rect { left: cx - d / 2, top: cy - d / 2, right: cx + d / 2, bottom: cy + d / 2 }; let w = wide(&s.name.chars().next().map_or("K".to_string(), |c| c.to_uppercase().to_string())); DrawTextW(dc, w.as_ptr(), -1, &mut t, 0x25);
                continue;
            }
            let mut chevron = Rect { left: r.left + px(4.0), right: r.left + px(20.0), ..*r };
            SelectObject(dc, a.icons); SetTextColor(dc, theme::strip_muted());
            let g = wide(if s.collapsed { "\u{E76C}" } else { "\u{E70D}" }); DrawTextW(dc, g.as_ptr(), -1, &mut chevron, 0x25);
            if vertical() {
                let colour = CreateSolidBrush(kumo::shown(s.color));
                let mid = (r.top + r.bottom) / 2;
                let old = SelectObject(dc, colour); RoundRect(dc, r.left + px(22.0), mid - px(5.0), r.left + px(32.0), mid + px(5.0), px(4.0), px(4.0)); SelectObject(dc, old); DeleteObject(colour);
                SelectObject(dc, a.font);
                let mut words = Rect { left: r.left + px(36.0), right: r.right - px(30.0), ..*r };
                SetTextColor(dc, theme::strip_text()); let t = wide(&s.name); DrawTextW(dc, t.as_ptr(), -1, &mut words, 0x8824); // NOPREFIX: a Kumo named "R&D" keeps its ampersand
            } else {
                let c = kumo::shown(s.color); SelectObject(dc, island_font);
                SetTextColor(dc, if theme::dark() && theme::strip() == theme::panel() { c } else { mix_color(c, theme::strip_text(), 0.45) }); // readable on light themes too
                let label = island_label(s);
                let mut words = Rect { left: r.left + px(22.0), right: r.right - px(2.0), ..*r }; let t = wide(&label); DrawTextW(dc, t.as_ptr(), -1, &mut words, 0x8824);
                SelectObject(dc, a.font);
            }
            if vertical() { let mut n = tab_close_box(r); SetTextColor(dc, theme::strip_muted()); let c = wide(&kumo::count(s.id).to_string()); DrawTextW(dc, c.as_ptr(), -1, &mut n, 0x25); } // centred over the close buttons
        }
        // The selected tab (an opaque pill) and then the held tab are drawn last, so a tab gliding past others stays on top of their titles.
        let top = Some(a.active).filter(|i| Some(*i) != held && *i < a.tabs.len());
        let order: Vec<usize> = (0..a.tabs.len()).filter(|i| Some(*i) != held && Some(*i) != top).chain(top).chain(held).collect();
        for i in order {
            let (tab, r) = (&a.tabs[i], &rects[i]);
            if !visible(r) { continue; }
            let opening = clips[i].map(|c| { let s = SaveDC(dc); IntersectClipRect(dc, c.left, c.top, c.right, c.bottom); s });
            'tab: {
            let compact = tab.pinned && !vertical();
            let selected = i == a.active;
            let hot = frame::hot(); let tab_hot = matches!(hot, Some((6 | 7, h)) if h == i); let close_hot = hot == Some((7, i));
            let radius = if vertical() { 10.0 * a.scale } else { (r.bottom - r.top) as f32 / 2.0 };
            if selected { // The active tab: a full pill with a soft accent edge and a faint outer glow (Raijin's lightning touch in every theme)
                let g = a.scale.max(1.0).round() as i32; ui::round_rect(dc, &ui::Rect { left: r.left - g, top: r.top - g, right: r.right + g, bottom: r.bottom + g }, radius + g as f32, None, Some((mix_color(theme::strip(), theme::accent(), 0.28), 2.0 * a.scale)));
                ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, radius, Some(theme::selected()), Some((mix_color(theme::selected(), theme::accent(), 0.45), 1.0))); }
            else if tab_hot { ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, radius, Some(if slim() { mix_color(theme::strip(), theme::strip_text(), 0.16) } else { theme::strip_hover() }), None); } // Hover: the same pill shape, in the hover colour (brighter than the slim strip's resting tile)
            else if slim() { ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, radius, Some(mix_color(theme::strip(), theme::strip_text(), 0.07)), None); } // The slim strip: every tab sits on its own soft tile
            let narrow = !compact && narrow_tab(r); let close = close_box(i, r);
            // The selected tab sits on its own pill; every other tab is written on the strip.
            let (words, muted, accent) = if selected { (theme::text(), theme::muted(), theme::accent()) } else { (theme::strip_text(), theme::strip_muted(), theme::strip_accent()) };
            if let Some(b) = close.filter(|_| close_hot) { // The close button gets its own rounded highlight on top of the tab's.
                // A small pill, the same fully rounded shape as the tab around it.
                let (pw, ph) = (px(26.0), px(18.0).min(b.bottom - b.top)); let (cx, cy) = ((b.left + b.right) / 2, (b.top + b.bottom) / 2);
                let base = if selected { theme::selected() } else { theme::strip_hover() };
                ui::round_rect(dc, &ui::Rect { left: cx - pw / 2, top: cy - ph / 2, right: cx + pw / 2, bottom: cy + ph / 2 }, ph as f32 / 2.0, Some(mix_color(base, words, 0.14)), None);
            }
            // Bolt glyph for new tabs, a dot while loading, otherwise the title's first letter.
            let centred = compact || (narrow && (!selected || slim())); // icon-only: the icon in the middle
            let iconless = narrow && selected && !slim(); // only the close button fits
            let sound = centred && !vertical() && tabs::audio_glyph(tab.muted, tab.playing).is_some(); // the icon and its speaker sit in the middle as a pair (they ran into each other)
            let mut icon = if centred { Rect { left: r.left, top: r.top, right: r.right - if sound { px(12.0) } else { 0 }, bottom: r.bottom } } else if vertical() { Rect { left: r.left + px(12.0), top: r.top, right: r.left + px(35.0), bottom: r.bottom } } else { Rect { left: r.left + px(10.0), top: r.top, right: r.left + px(30.0), bottom: r.bottom } };
            let pdf = !tab.internal && !tab.loading && pdf_bar::is_pdf_tab(tab.id);
            let glyph = if pdf { "\u{EA90}" } else if tab.internal{library::glyph(tab.id).or_else(||extensions::glyph(tab.id)).or_else(||reader::glyph(tab.id)).unwrap_or("\u{E713}")}else if tab.loading { "\u{E895}" } else if tab.url.is_empty() || tab.url.starts_with("about:") { "\u{E945}" } else { "\u{E774}" };
            SelectObject(dc, a.icons); SetTextColor(dc, accent);
            let site = !tab.internal && !tab.loading && !pdf && !iconless && { let mut b = icon; if !centred { b.right = b.left + (b.right - b.left).max(px(16.0)); } favicon::draw(dc, tab.id, &b, px(if slim() { 22.0 } else { 16.0 })) }; // the website's own icon (larger on the slim strip's tiles)
            if !iconless && !site && !(glyph == "\u{E774}" && icons::letter_tile(dc, &tab.url, &icon, px(if slim() { 22.0 } else { 16.0 }))) && !icons::draw(dc, glyph, &icon) { let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut icon, 0x25); }
            if narrow { // No title: the audio state as a corner badge, and the selected tab's close button.
                if let Some(glyph) = tabs::audio_glyph(tab.muted, tab.playing).filter(|_| !iconless) { let mut b = audio_rect(r, true); SetTextColor(dc, if tab.muted { muted } else { accent }); let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut b, 0x25); }
                if let Some(mut b) = close { SetTextColor(dc, if close_hot { words } else { muted }); if !icons::draw(dc, "\u{E711}", &b) { let c = wide("\u{E711}"); DrawTextW(dc, c.as_ptr(), -1, &mut b, 0x25); } }
                break 'tab;
            }
            if compact { if let Some(glyph) = tabs::audio_glyph(tab.muted, tab.playing) { let mut b = audio_rect(r, true); SelectObject(dc, a.icons); SetTextColor(dc, if tab.muted { muted } else { accent }); let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut b, 0x25); } break 'tab; }
            SelectObject(dc, a.font); SetTextColor(dc, if selected { theme::selected_text() } else { theme::strip_text() });
            let mut text = if vertical() { Rect { left: r.left + px(40.0), top: r.top, right: r.right - px(38.0), bottom: r.bottom } } else { Rect { left: r.left + px(34.0), top: r.top, right: r.right - px(if close.is_some() { 28.0 } else { 10.0 }), bottom: r.bottom } };
            if let Some(glyph) = tabs::audio_glyph(tab.muted, tab.playing) { // A muted tab shows the mute glyph, a tab playing audio the speaker, before its title.
                let mut m = Rect { right: text.left + px(16.0), ..text }; SelectObject(dc, a.icons); SetTextColor(dc, if tab.muted { muted } else { accent }); let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut m, 0x24); SetTextColor(dc, words);
                SelectObject(dc, a.font); text.left += px(20.0);
            }
            let title = if tab.title.is_empty() { "New tab".to_string() } else { tab.title.clone() };
            let t = wide(&title); DrawTextW(dc, t.as_ptr(), -1, &mut text, 0x8824); // SINGLELINE|VCENTER|END_ELLIPSIS|NOPREFIX (literal ampersands)
            if tab.pinned || close.is_some() { // Unpinned tabs show their close button (all but the selected one hide it once tabs are tight); pinned rows show their pin.
                let mut close = tab_close_box(r);
                SelectObject(dc, a.icons); SetTextColor(dc, if close_hot { words } else { muted });
                let cg = if tab.pinned { "\u{E718}" } else { "\u{E711}" }; if !icons::draw(dc, cg, &close) { let c = wide(cg); DrawTextW(dc, c.as_ptr(), -1, &mut close, 0x25); }
            }
            }
            if let Some(s) = opening { RestoreDC(dc, s); }
        }
        SelectObject(dc, a.icons); SetTextColor(dc, theme::strip_muted());
        if vertical() {
            let small = CreateFontW(-px(12.0), 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            let old_small = SelectObject(dc, small); SetTextColor(dc, theme::strip_muted());
            let (spaces_word, tabs_word) = (wide("Kumos"), wide("Tabs"));
            let mut l = side.spaces_label; DrawTextW(dc, spaces_word.as_ptr(), -1, &mut l, 0x8024);
            let mut l = side.tabs_label; DrawTextW(dc, tabs_word.as_ptr(), -1, &mut l, 0x8024);
            SelectObject(dc, old_small); DeleteObject(small);
            SelectObject(dc, a.icons); let mut pr = side.spaces_plus; if !icons::draw(dc, "\u{E710}", &pr) { let g = wide("\u{E710}"); DrawTextW(dc, g.as_ptr(), -1, &mut pr, 0x25); } // Create a space
        } else {
            SetTextColor(dc, theme::strip_text()); let mut p = plus; if !icons::draw(dc, "\u{E710}", &p) { let g = wide("\u{E710}"); DrawTextW(dc, g.as_ptr(), -1, &mut p, 0x25); }
            // New space: an accent-tinted rounded button with two stacked squares (spaces) and a plus, set apart from the plain new-tab plus.
            let sb = space_button(); let hot = frame::hot() == Some((10, 0)); let tint = themes::mix(theme::strip(), theme::strip_accent(), if hot { 0.34 } else { 0.18 });
            ui::round_rect(dc, &ui::Rect { left: sb.left, top: sb.top, right: sb.right, bottom: sb.bottom }, 8.0 * a.scale, Some(tint), Some((themes::mix(theme::strip(), theme::strip_accent(), 0.55), a.scale)));
            draw_space_icon(dc, sb.left + px(15.0), (sb.top + sb.bottom) / 2, tint);
            let old = SelectObject(dc, a.font); SetTextColor(dc, theme::strip_text()); let t = wide("Kumo"); let mut tr = Rect { left: sb.left + px(27.0), top: sb.top, right: sb.right - px(6.0), bottom: sb.bottom }; DrawTextW(dc, t.as_ptr(), -1, &mut tr, 0x24); SelectObject(dc, old);
        }
        RestoreDC(dc, saved); SelectObject(dc, a.icons); if !island_font.is_null() { DeleteObject(island_font); }
        if !vertical()&&a.top_tab_max>0{for (i,mut r) in top_scroll_buttons(client.right).into_iter().enumerate(){let enabled=if i==0{a.top_tab_scroll>0}else{a.top_tab_scroll<a.top_tab_max};if enabled&&frame::hot()==Some((4,i)){ui::round_rect(dc,&ui::Rect{left:r.left,top:r.top,right:r.right,bottom:r.bottom},6.0*a.scale,Some(theme::strip_hover()),None);}SetTextColor(dc,if enabled{theme::strip_text()}else{theme::strip_muted()});let g=wide(if i==0{"\u{E76B}"}else{"\u{E76C}"});DrawTextW(dc,g.as_ptr(),-1,&mut r,0x25);}}
 // RestoreDC also restores the font selected at SaveDC (the text font).
        if vertical() && sidebar() {
            // New tab bar: accent plus and label on a raised pill (WPF NewTabButton)
            ui::round_rect(dc, &ui::Rect { left: plus.left, top: plus.top, right: plus.right, bottom: plus.bottom }, 10.0 * a.scale, Some(if frame::hot() == Some((3, 0)) { theme::strip_hover() } else { theme::highlight() }), None);
            SelectObject(dc, a.icons); SetTextColor(dc, theme::accent()); let mut pl = if slim() { plus } else { Rect { left: plus.left + px(13.0), right: plus.left + px(41.0), ..plus } }; if !icons::draw(dc, "\u{E710}", &pl) { let g = wide("\u{E710}"); DrawTextW(dc, g.as_ptr(), -1, &mut pl, 0x25); }
            if !slim() { SelectObject(dc, a.font); let mut words = Rect { left: plus.left + px(45.0), ..plus }; let t = wide("New tab"); DrawTextW(dc, t.as_ptr(), -1, &mut words, 0x8024); }
            // Saved / History / Downloads along the bottom, a hairline above them
            let nav = nav_buttons(client.bottom);
            let line = CreatePen(0, 1, theme::line()); let old_line = SelectObject(dc, line);
            let first = nav[0]; MoveToEx(dc, first.left + px(6.0), first.top - px(7.0), null_mut()); LineTo(dc, nav[2].right - px(6.0), first.top - px(7.0));
            SelectObject(dc, old_line); DeleteObject(line);
            let small = CreateFontW(-px(10.0), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
            for (k, (label, glyph)) in [("Saved", "\u{E8FD}"), ("History", "\u{E81C}"), ("Downloads", "\u{E896}")].into_iter().enumerate() {
                let r = nav[k]; if !visible(&r) { continue; }
                if frame::hot() == Some((5, k)) { ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 8.0 * a.scale, Some(theme::strip_hover()), None); }
                let lit = k == 2 && downloads::active();
                SelectObject(dc, a.icons); SetTextColor(dc, if lit { theme::strip_accent() } else { theme::strip_text() });
                let mut ir = if slim() { r } else { Rect { left: r.left, top: r.top + px(10.0), right: r.right, bottom: r.top + px(25.0) } }; if !icons::draw(dc, glyph, &ir) { let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut ir, 0x25); }
                if slim() { continue; }
                let old_small = SelectObject(dc, small); SetTextColor(dc, theme::strip_muted());
                let mut lr = Rect { left: r.left, top: r.top + px(30.0), right: r.right, bottom: r.top + px(43.0) }; let w = wide(label); DrawTextW(dc, w.as_ptr(), -1, &mut lr, 0x25);
                SelectObject(dc, old_small);
            }
            DeleteObject(small);
        }
        // Toolbar: back, forward, reload/stop, then the address pill behind the edit control.
        let tab = a.tabs.get(a.active);
        let (back, forward) = tab.map(|t| can_navigate(t.core)).unwrap_or((false, false));
        let loading = tab.map(|t| t.loading).unwrap_or(false);
        let paused_here = tab.is_some_and(|t| paused(&t.url));
        for (i, mut r) in toolbar_buttons().into_iter().enumerate() {
            if !visible(&r) { continue; } // Hidden controls have empty bounds at the origin.
            let enabled = match i { 0 => back, 1 => forward, _ => true };
            if frame::hot() == Some((1, i)) && enabled { ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 8.0 * a.scale, Some(theme::hover()), None); }
            let color = if !enabled { theme::disabled() } else if (i == 5 && downloads::active()) || (i == 3 && !paused_here) { theme::accent() } else if i == 3 { theme::muted() } else { theme::text() }; // Active downloads and an active shield in the accent
            SetTextColor(dc, color);
            let glyph = match i { 0 => "\u{E72B}", 1 => "\u{E72A}", 7 => "\u{E8A0}", 3 => "\u{EA18}", 4 => if dark::now() { "\u{E708}" } else { "\u{E706}" }, 5 => "\u{E896}", 6 => "\u{EA86}", _ => if loading { "\u{E711}" } else { "\u{E72C}" } };
            if !icons::draw(dc, glyph, &r) { let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut r, 0x25); }
            if i == 5 { if let Some((fraction, paused)) = downloads::progress() { draw_download_progress(dc, &r, fraction, paused); } } // Charge: overall progress under the downloads button
        }
        // No blocked-count badge on the shield (owner, 2026-11-15): people never see numbers there. The per-page count is still kept
        // for the test snapshot; the shield's accent colour alone shows that protection is on.
        { let mut m = menu_rect(client.right); if frame::hot() == Some((2, 0)) { ui::round_rect(dc, &ui::Rect { left: m.left, top: m.top, right: m.right, bottom: m.bottom }, 8.0 * a.scale, Some(theme::hover()), None); } SetTextColor(dc, theme::text()); if !icons::draw(dc, "\u{E712}", &m) { let g = wide("\u{E712}"); DrawTextW(dc, g.as_ptr(), -1, &mut m, 0x25); } engine_update::draw_dot(dc, &menu_rect(client.right)); }
        bookmark_bar::paint(dc, client.right); SelectObject(dc, a.icons); // The address-bar glyphs drawn next expect the icon font
        let bar = address_rect(client.right);
        if let Some(zoom) = zoom_label() {
            let mut r = zoom_rect(client.right);
            ui::round_rect(dc, &ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                6.0 * a.scale, Some(theme::surface()), Some((theme::line(), 1.0)));
            SelectObject(dc, a.font);
            SetTextColor(dc, theme::text());
            DrawTextW(dc, wide(&format!("{zoom}%")).as_ptr(), -1, &mut r, 0x25);
            SelectObject(dc, a.icons);
        }
        let focused = GetFocus() == a.edit;
        ui::round_rect(dc, &ui::Rect { left: bar.left, top: bar.top, right: bar.right, bottom: bar.bottom }, (bar.bottom - bar.top) as f32 / 2.0, Some(theme::input()), Some((if focused { theme::accent() } else { theme::line() }, 1.0)));
        { // The site's state at the start of the field: home on new tabs, a lock on secure pages, a globe otherwise (WPF SecurityText)
            let url = tab.map(|t| t.url.as_str()).unwrap_or("");
            let glyph = if url.is_empty() || url.starts_with("about:") || tab.is_some_and(|t| t.internal) { "\u{E80F}" } else if url.starts_with("https://") { "\u{E72E}" } else { "\u{E774}" };
            let mut s = Rect { left: bar.left + px(8.0), top: bar.top, right: bar.left + px(31.0), bottom: bar.bottom }; SetTextColor(dc, theme::field_muted()); if !icons::draw(dc, glyph, &s) { let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut s, 0x25); }
        }
        { // Translate, reader and the star, always shown as in WPF; dimmed where they cannot act. The star fills when bookmarked.
            let web = web_page(); let on = star_page().is_some_and(|(url, _)| a.bookmarks.contains(&url));
            let go = search_button_rect(client.right);
            if let Some(g) = go { // The search button: a small accent pill with an arrow, the same shape as the field around it
                let d = (g.bottom - g.top).min(g.right - g.left); let (cx, cy) = ((g.left + g.right) / 2, (g.top + g.bottom) / 2 + px(1.0));
                let pill = ui::Rect { left: cx - d / 2 - px(1.0), top: cy - d / 2 + px(1.0), right: cx + d / 2 + px(1.0), bottom: cy + d / 2 - px(1.0) };
                let fill = if frame::hot() == Some((11, 0)) { mix_color(theme::fill(), 0xFFFFFF, 0.14) } else { theme::fill() };
                ui::round_rect(dc, &pill, (pill.bottom - pill.top) as f32 / 2.0, Some(fill), None);
                SetTextColor(dc, 0xFFFFFF); let mut t = Rect { left: pill.left, top: pill.top, right: pill.right, bottom: pill.bottom }; if !icons::draw(dc, "\u{E72A}", &t) { let gl = wide("\u{E72A}"); DrawTextW(dc, gl.as_ptr(), -1, &mut t, 0x25); }
            }
            for (mut r, glyph, _active) in [(translate_rect(client.right), "\u{E8C1}", web), (reader_rect(client.right), "\u{E736}", web), (star_rect(client.right), if on { "\u{E735}" } else { "\u{E734}" }, star_page().is_some())] {
                if go.is_some() && glyph != "\u{E8C1}" && glyph != "\u{E736}" { continue; } // the star steps aside while the address is typed
                // No extra offset: centred in the pill, these share the toolbar icons' line within half a pixel at every display scale (a
                // px(1) nudge grew with scale and put them 2-3 px low on 200-250 % displays; glyph review, 2026-12-10).
                SetTextColor(dc, if (on && glyph == "\u{E735}") || (glyph == "\u{E8C1}" && web && translator::offer_active()) { theme::field_accent() } else { theme::field_muted() }); if !icons::draw(dc, glyph, &r) { let g = wide(glyph); DrawTextW(dc, g.as_ptr(), -1, &mut r, 0x25); }
            }
        }
        SelectObject(dc, old_pen); DeleteObject(pen);
        SelectObject(dc, old_font);
        if theme::glass() { let g = glass_area(client.right, height); theme::glass_pass(bits, area.right - area.left, area.bottom - area.top, (g.0 - area.left, g.1 - area.top, g.2 - area.left, g.3 - area.top)); } // in the painted part's own coordinates
        if part.is_some() { SetViewportOrgEx(dc, 0, 0, null_mut()); }
        BitBlt(screen, area.left, area.top, area.right - area.left, area.bottom - area.top, dc, 0, 0, 0x00CC0020); // Children (the page) are clipped out
        SelectObject(dc, old_bitmap); DeleteObject(bitmap); DeleteDC(dc);
    }
}
unsafe fn can_navigate(core: Obj) -> (bool, bool) {
    if core.is_null() { return (false, false); }
    unsafe {
        let (mut back, mut forward) = (0i32, 0i32);
        call!(core, 38, fn(*mut i32), &mut back); call!(core, 39, fn(*mut i32), &mut forward);
        (back != 0, forward != 0)
    }
}

fn tab_index(id: u64) -> Option<usize> { app().tabs.iter().position(|t| t.id == id) }

unsafe fn new_tab(url: Option<String>) {
    unsafe {
        settings::hide(); library::hide(); extensions::hide(); reader::hide();
        navigation::dismiss();
        permissions::finish(false);
        let a = app();
        fullscreen::end_page_unless(0);
        let old = a.active; if old < a.tabs.len() { set_visible(old, false); }
        a.next += 1;
        a.tabs.push(Tab::new(a.next,url));
        a.active = a.tabs.len() - 1;
        if !a.env.is_null() && !a.tabs[a.active].home { create_controller(a.next); }
        home::clear();
        tabs::reveal(a.active);
        set_address("");
        layout(); // Shows the native new-tab field (and sizes the page)
        if a.tabs[a.active].home { SetFocus(home::field()); } else { SetFocus(a.edit); }
    }
}
// A tab opened from the page in front (a link, image or search, or a bookmark opened in a new tab) joins that tab's space, so work
// started inside a space stays there (Spaces report, 2026-12-10). Ctrl+T and the + button stay outside spaces, as before.
fn opener_space() -> u64 { let a = app(); a.tabs.get(a.active).filter(|t| !t.pinned).map_or(0, |t| t.space) }
unsafe fn new_tab_from_page(url: String) {
    unsafe {
        let space = opener_space();
        new_tab(Some(url));
        if space != 0 { kumo::assign(app().tabs[app().active].id, space); tabs::reveal(app().active); }
    }
}
// A link opened with the middle button or Ctrl+click: a new tab at the end of the strip (or of the opener's space) that starts loading
// at once while the page you are on stays in front (as other browsers do).
unsafe fn new_background_tab(url: String) {
    unsafe {
        let a = app();
        if a.tabs.get(a.active).is_none() { new_tab(Some(url)); return; }
        let space = opener_space();
        a.next += 1;
        a.tabs.push(Tab::new(a.next, Some(url)));
        if space != 0 { kumo::assign(a.next, space); }
        if !a.env.is_null() { create_controller(a.next); }
        tabs::reveal(a.active);
        InvalidateRect(a.main, null(), 0);
    }
}
unsafe fn create_controller(id: u64) {
    unsafe {
        let Some(i) = tab_index(id) else { return; };
        let (env, hwnd, preferences, token) = {
            let a = app();
            if a.closing || a.env.is_null() || a.tabs[i].internal
                || a.browser_failure != process_failure::BrowserFailure::Healthy { return; }
            let token = a.next_controller + 1;
            if !a.tabs[i].request.begin(token) { return; }
            creation_background();
            a.next_controller = token;
            (a.env, a.main, a.preferences, token)
        };
        if take_controller_fault(controller_request::FixtureFault::Immediate)
            || !profiles::create(env, hwnd, token, preferences)
        {
            controller_rejected(token, webview::E_FAIL);
        }
    }
}

fn take_controller_fault(fault: controller_request::FixtureFault) -> bool {
    let a = app();
    a.test_open_file && a.controller_fault == Some(fault) && a.controller_fault.take().is_some()
}

fn controller_rejected(token: u64, hr: Hr) {
    let Some(tab) = app().tabs.iter_mut().find(|t| t.request == controller_request::Request::Pending(token)) else { return; };
    tab.request.complete(token, false);
    tab.loading = false;
    pagetools::trace().controller_error = Some(hr);
    unsafe { update_title(); InvalidateRect(app().main, null(), 0); }
}

const RECOVERY_BUTTON_ID: usize = 971;
static mut RECOVERY_BUTTON: Hwnd = null_mut();
fn recovery_button() -> Hwnd { unsafe { RECOVERY_BUTTON } }

fn can_reload_crashed_page() -> bool {
    let a = app();
    !browser_failed() && !a.environment_failed && a.tabs.get(a.active).is_some_and(|tab| {
        !tab.home && !tab.internal && !tab.core.is_null() && !tab.certificate_error && !tab.protection_failed
            && tab.process_failure == process_failure::PageFailure::Renderer
    })
}

fn recovery_card(page: Rect) -> Rect {
    let width = (page.right - page.left - px(28.0)).clamp(1, px(480.0).max(1));
    let height = px(161.0);
    let left = page.left + (page.right - page.left - width) / 2;
    let top = page.top + ((page.bottom - page.top - height) / 2).max(0);
    Rect { left, top, right: left + width, bottom: top + height }
}

unsafe fn place_recovery_button() {
    unsafe {
        let mut button = recovery_button();
        if !can_reload_crashed_page() {
            if !button.is_null() && IsWindowVisible(button) != 0 {
                if GetFocus() == button && !fullscreen::active() { SetFocus(app().edit); }
                ShowWindow(button, 0);
            }
            return;
        }
        if button.is_null() {
            button = CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("Reload page").as_ptr(), 0x40010001,
                0, 0, 1, 1, app().main, RECOVERY_BUTTON_ID as Obj, GetModuleHandleW(null()), null_mut());
            if button.is_null() { return; }
            RECOVERY_BUTTON = button;
            ui::style_one(button);
        }
        SendMessageW(button, 0x0030, app().font as usize, 1);
        let card = recovery_card(page_rect());
        let width = px(130.0).min(card.right - card.left);
        SetWindowPos(button, null_mut(), (card.left + card.right - width) / 2,
            card.bottom - px(51.0), width, px(35.0), 0x0050); // SHOWWINDOW | NOACTIVATE
    }
}

fn active_content_notice() -> Option<&'static str> {
    let a = app();
    let tab = a.tabs.get(a.active)?;
    if browser_failed() {
        return Some("The browser engine stopped. Close and reopen Raijin to restore saved tabs.");
    }
    if tab.home || tab.internal { return None; }
    if a.environment_failed {
        return Some("WebView2 could not start. Close and reopen Raijin to try again.");
    }
    if tab.request == controller_request::Request::Failed && tab.protection_failed {
        return Some("Request protection failed. The page was closed and a request may have reached its destination. Press F5 or Reload to try again.");
    }
    if let Some(notice) = tab.process_failure.notice() { return Some(notice); }
    (tab.request == controller_request::Request::Failed)
        .then_some("This page could not open securely. Press F5 or Reload to try again.")
}

fn environment_failed() {
    app().environment_failed = true;
    unsafe { update_title(); InvalidateRect(app().main, null(), 0); }
}

unsafe fn reload_tab() {
    unsafe {
        if browser_failed() { return; }
        let Some(tab) = app().tabs.get(app().active) else { return; };
        if tab.request == controller_request::Request::Failed {
            let id = tab.id;
            create_controller(id);
            update_title();
            InvalidateRect(app().main, null(), 0);
        } else if !tab.core.is_null() {
            let (id, core, sleeping) = (tab.id, tab.core, tab.sleeping);
            if sleeping && let Some(core3) = webview::query_interface(core, &webview::IID_ICOREWEBVIEW2_3) {
                call!(core3, 69, fn()); // Resume
                webview::release(core3);
            }
            if call!(core, 31, fn()) >= 0 && let Some(index) = tab_index(id).filter(|&i| app().tabs[i].core == core) {
                clear_page_failure(index);
            }
        }
    }
}

fn browser_failed() -> bool {
    app().browser_failure != process_failure::BrowserFailure::Healthy
}

fn report_browser_failure() {
    if !app().closing && app().browser_failure.mark() {
        unsafe { PostMessageW(app().main, process_failure::MESSAGE, 0, 0); }
    }
}

fn report_page_failure(id: u64, failure: process_failure::Failure) {
    use process_failure::Failure;
    match failure {
        Failure::Browser => report_browser_failure(),
        Failure::Page(failure) if !browser_failed() => {
            if let Some(i) = tab_index(id)
                && app().tabs[i].process_failure.report(failure)
                && !std::mem::replace(&mut app().page_failure_pending, true)
            {
                unsafe { PostMessageW(app().main, process_failure::MESSAGE, 0, 0); }
            }
        }
        _ => {}
    }
}

unsafe fn clear_page_failure(index: usize) {
    unsafe {
        let tab = &mut app().tabs[index];
        if tab.process_failure == process_failure::PageFailure::None { return; }
        tab.process_failure = process_failure::PageFailure::None;
        if index == app().active {
            set_visible(index, true);
            update_title();
        }
    }
}

unsafe fn apply_process_failure() {
    use process_failure::{BrowserFailure, PageFailure};
    unsafe {
        if app().browser_failure == BrowserFailure::Pending {
            app().browser_failure = BrowserFailure::Handled;
            app().page_failure_pending = false;
            KillTimer(app().main, session::RESTORE_TIMER);
            // Save logical state before retiring the dead controllers. An interrupted
            // restore retains its marker and original snapshot for next-launch recovery.
            save_session();
            fullscreen::leave();
            owned_popup::close_toolbar();
            owned_popup::close();
            translator::stop_engine(); privacydata::release();
            downloads::shutdown();
            for i in 0..app().tabs.len() {
                if !matches!(app().tabs[i].request, controller_request::Request::Idle) {
                    close_content(i);
                }
            }
        } else if std::mem::take(&mut app().page_failure_pending) {
            for i in 0..app().tabs.len() {
                if app().tabs[i].process_failure != PageFailure::Renderer { continue; }
                if i == app().active { fullscreen::leave(); }
                if app().permission.as_ref().is_some_and(|p| p.tab == app().tabs[i].id) {
                    permissions::finish(false);
                }
                app().tabs[i].loading = false;
                app().tabs[i].capture = false;
                set_visible(i, false);
            }
        } else {
            return;
        }
        update_title();
        InvalidateRect(app().main, null(), 0);
    }
}
// A new tab's web view is wanted (typing, pasting or a click in the address bar or the new-tab field): create it in the
// background so it is ready by the time Enter is pressed; the native page stays in front until the first navigation.
unsafe fn wake(index: usize) {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get_mut(index) else { return };
        if !t.home || t.wanted || t.internal { return; }
        t.wanted = true; let id = t.id;
        if !a.env.is_null() { create_controller(id); }
    }
}
unsafe fn select(index: usize) {
    unsafe {
        if index!=app().active{popups::close_shield();popups::close_zoom();settings::hide();library::hide();extensions::hide();reader::hide();permissions::finish(false);navigation::dismiss();}
        let a = app();
        if index >= a.tabs.len() { return; }
        let old = a.active; if old < a.tabs.len() && old != index { set_visible(old, false); }
        settings::activate_tab(a.tabs[index].id);library::activate_tab(a.tabs[index].id);
        a.active = index; fullscreen::end_page_unless(a.tabs[index].id); translator::activated(index); kumo::expand_for(index); kumo::note_active(a.tabs[index].id); tabs::reveal(index); accessibility::selection_changed(index);
        if a.tabs[index].deferred { // A restored tab loads the first time it is shown.
            let tab = &mut a.tabs[index]; tab.deferred = false; tab.discarded = false; tab.loading = tab.pending.is_some();
            if !a.env.is_null() && (!tab.home || tab.wanted) { create_controller(tab.id); }
        }
        let url = a.tabs[index].url.clone();
        // Explicit tab selection replaces the prior tab's edit text, even when the address field has focus.
        SetWindowTextW(a.edit,wide(if url.starts_with("about:"){ "" }else{&url}).as_ptr());
        layout();
        PostMessageW(a.main,0x8003,0,0);
        settings::focus_page(); library::focus_page(); extensions::focus_page(); reader::focus_page();
        update_title();
    }
}
// The pass of session_cookies.rs runs when this window closes: not in private windows, only while tabs are restored, once.
fn keep_sign_ins() -> bool { !session_cookies::done() && !app().preferences.private && (app().settings.value.restore_session || appupdate::restarting()) && !browser_failed() }
// As in Chrome and Edge: closing the window cancels running and paused downloads (WebView2 cannot resume them later), so ask first.
// Closing other tabs never asks (their downloads keep running), nor does an update restart.
unsafe fn downloads_allow_close() -> bool {
    unsafe {
        let n = downloads::running_count();
        if n == 0 || app().downloads_close_confirmed || appupdate::restarting() { return true; }
        let text = if n == 1 { "A download is in progress. If you close Raijin now, it will be canceled.".to_string() }
            else { format!("{n} downloads are in progress. If you close Raijin now, they will be canceled.") };
        app().session_close_prompt = true;
        let answer = dialogs::choose(app().main, "Downloads in progress", &text, &[(2, "Keep downloading"), (6, "Close anyway")], 2);
        app().session_close_prompt = false;
        app().downloads_close_confirmed = answer == 6;
        answer == 6
    }
}
unsafe fn close_tab(index: usize) {
    unsafe {
        if app().tabs.len() == 1 && index == 0 && !downloads_allow_close() { return; } // The last tab closes the window
        // Closing the last tab closes the window: keep sign-ins first, while its page can still answer; the pass then closes it.
        if app().tabs.len() == 1 && index == 0 && keep_sign_ins() && !app().tabs[0].core.is_null()
            && session_cookies::start(app().tabs[0].core, app().main, session_cookies::Then::CloseTab(app().tabs[0].id)) { return; }
        if index == app().active { popups::close_zoom(); }
        if let Some(id)=app().tabs.get(index).map(|t|t.id){settings::detach_tab(id);}
        if let Some(t)=app().tabs.get(index){let id=t.id;library::detach_tab(id);extensions::detach_tab(id);reader::detach_tab(id);}
        navigation::dismiss();
        permissions::finish(false);
        let a = app();
        if index >= a.tabs.len() { return; }
        owned_popup::opener_changed(a.tabs[index].id);
        let closed_active_page=index==a.active && a.tabs[index].internal;
        pagetools::remember(index);
        let tab = a.tabs.remove(index);
        if !tab.controller.is_null() && downloads::active_for(tab.id) { downloads::retain(tab.id, tab.controller, tab.core); } // Its downloads keep running
        else { webview::close_controller(tab.controller, tab.core); }
        capture::page_gone(tab.id); release_tab_frames(tab.id); favicon::forget(tab.id); pdf_bar::tab_closed(tab.id); cert_page::tab_closed(tab.id);
        if a.tabs.is_empty() { DestroyWindow(a.main); return; }
        let next = if a.active > index || a.active >= a.tabs.len() { a.active.saturating_sub(1) } else { a.active };
        a.active = usize::MAX; select(next.min(a.tabs.len() - 1));
        if closed_active_page && GetForegroundWindow()==a.main && !a.tabs[a.active].controller.is_null(){call!(a.tabs[a.active].controller,12,fn(i32),0);}
    }
}
// Recolours the frame after a theme change; open new tab pages pick it up when next opened or reloaded.
unsafe fn apply_theme() {
    unsafe {
        let a = app();
        // Choosing a built-in theme ends an added store theme (it stays in Settings to pick again).
        if theme::imported().is_some() { if !a.preferences.private { let _ = themes::set_active(&a.data, None); } theme::set_imported(None); }
        else if theme::current() == a.settings.value.theme { return; }
        theme::set(a.settings.value.theme); refresh_theme();
    }
}
// Redraws everything that carries the theme's colours (frame, title bar, page backgrounds, internal pages).
unsafe fn refresh_theme() {
    unsafe {
        let a = app();
        theme::frame(a.main); apply_backdrop();
        let (text, icons) = fonts(a.scale); if !text.is_null() { DeleteObject(text); } if !icons.is_null() { let old = std::mem::replace(&mut a.icons, icons); if !old.is_null() { DeleteObject(old); } } // Icon smoothing follows dark/light
        for i in 0..a.tabs.len() { page_background(i); }
        InvalidateRect(a.main, null(), 1); InvalidateRect(a.edit, null(), 1); home::retheme(); library::retheme(); extensions::retheme(); reader::retheme();
        if let Some(d) = a.settings_ui.as_mut() { d.view.retheme(); }
    }
}
/// Uses an added store theme (by id), or the built-in one with None. Normal windows remember the choice.
pub(crate) unsafe fn use_imported_theme(id: Option<&str>) {
    unsafe {
        let a = app();
        match id.and_then(|id| themes::list(&a.data).into_iter().find(|t| t.id == id)) {
            Some(t) => { if !a.preferences.private { let _ = themes::set_active(&a.data, Some(&t.id)); } let image = t.frame_image.as_ref().map(|_| themes::folder(&a.data, &t.id).join("header")); theme::set_imported(Some((t, image))); }
            None => { if !a.preferences.private { let _ = themes::set_active(&a.data, None); } theme::set_imported(None); theme::set(a.settings.value.theme); }
        }
        refresh_theme();
        settings::themes_changed();
    }
}
// Reopens the last session's tabs: only the selected one loads now, the others when first selected.
unsafe fn restore_session() -> bool {
    unsafe {
        let a = app();
        let Some(snapshot) = a.session.load() else { return false };
        // Spaces come back even when tabs are not restored.
        let ids: Vec<u64> = snapshot.spaces.iter().filter_map(|s| { let id = kumo::add(&s.name, s.color)?; app().spaces.last_mut().unwrap().collapsed = s.collapsed; Some(id) }).collect();
        if !(a.settings.value.restore_session || RESTORE_ONCE) || snapshot.tabs.is_empty() { return false; }
        let (saved, active) = (snapshot.tabs, snapshot.active);
        let active = active.min(saved.len() - 1);
        if !saved[active].url.is_empty() && a.session.begin_restore(a.next + active as u64 + 1).is_err() {
            return false;
        }
        for (i, s) in saved.into_iter().enumerate() {
            a.next += 1;
            let mut tab = Tab::new(a.next, (!s.url.is_empty()).then(|| s.url.clone()));
            tab.pinned = s.pinned; tab.url = s.url; tab.title = s.title;
            tab.space = s.space.checked_sub(1).and_then(|i| ids.get(i)).copied().unwrap_or(0);
            tab.zoom = s.zoom as f64 / 100.0; tab.awake = s.awake;
            if i != active { tab.deferred = true; tab.loading = false; }
            a.tabs.push(tab);
        }
        a.active = active; kumo::normalize(); kumo::expand_for(a.active);
        let url = cert_page::address(a.tabs[a.active].id).unwrap_or_else(|| a.tabs[a.active].url.clone()); set_address(&url);
        true
    }
}
// Called every sweep and when the window closes; writes only on change. Native pages (Settings) are not saved.
// Set when Raijin reopens after installing an update: the tabs come back once even if restoring is off.
static mut RESTORE_ONCE: bool = false;
// The last snapshot this window wrote (or found already on disk) while the session was settled, and whether tabs were enabled then.
// Every value the session file is made from is compared with it, so an unchanged session skips building and serializing the text
// (each 10 s sweep). It is only set after a successful save, so a failed write is retried at the next sweep.
static mut SAVED_SESSION: Option<(bool, session::Snapshot)> = None;
static SESSION_BUILDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SESSION_SKIPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn session_space(id: u64) -> usize { kumo::index(id).map_or(0, |i| i + 1) }
fn session_unchanged(enabled: bool) -> bool {
    let a = app();
    let Some((was_enabled, prev)) = (unsafe { &*(&raw const SAVED_SESSION) }) else { return false };
    if *was_enabled != enabled || !a.session.settled() || !a.session.saved_file_unchanged() || session_recovery::pending() { return false; }
    let active = a.tabs.iter().take(a.active.min(a.tabs.len())).filter(|t| !t.internal).count();
    session::unchanged(prev, active, a.spaces.iter().map(|s| (s.name.as_str(), s.color, s.collapsed)),
        a.tabs.iter().enumerate().filter(|(_, t)| !t.internal).map(|(i, t)| session::LiveTab { url: &t.url, title: &t.title, pinned: t.pinned, space: session_space(t.space), zoom: (unsafe { pagetools::zoom_of(i) } * 100.0).round() as u16, awake: t.awake }))
}
fn save_session() -> bool {
    let a = app();
    if !a.session.writable() { return !a.session.persistence_unavailable() || !a.settings.value.restore_session; }
    let restarting = appupdate::restarting();
    let Ok(enabled) = a.session.restore_enabled() else { return false; };
    let enabled = enabled || restarting;
    if session_unchanged(enabled) { SESSION_SKIPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); return true; }
    SESSION_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tabs: Vec<session::Saved> = a.tabs.iter().enumerate().filter(|(_, t)| !t.internal).map(|(i, t)| session::Saved { url: session::address(&t.url), title: t.title.clone(), pinned: t.pinned, space: session_space(t.space), zoom: (unsafe { pagetools::zoom_of(i) } * 100.0).round() as u16, awake: t.awake }).collect();
    let active = a.tabs.iter().take(a.active.min(a.tabs.len())).filter(|t| !t.internal).count();
    let spaces = a.spaces.iter().map(|s| session::SavedSpace { name: s.name.clone(), color: s.color, collapsed: s.collapsed }).collect();
    let snapshot = session::Snapshot { spaces, tabs, active };
    let failed = if restarting { a.session.save_for_restart(&snapshot) } else { a.session.save(enabled, &snapshot) }.is_err();
    // Only a save made while settled describes what is on disk (during a restore, save writes nothing).
    unsafe { *(&raw mut SAVED_SESSION) = (!failed && a.session.settled()).then_some((enabled, snapshot)); }
    if !failed && enabled && a.session.settled() { unsafe { session_recovery::saved(); } } // Reopened archived tabs are now in the saved session
    if std::mem::replace(&mut a.session_save_failed, failed) != failed && !a.closing {
        unsafe { update_title(); }
    }
    !failed
}
// New tab page with the chosen search engine (its form target and query field).
fn home_page() -> String {
    let engine = app().settings.value.search_engine;
    let url = preferences::search_url(engine); let (action, field) = url.trim_end_matches('=').rsplit_once('?').map(|(a, f)| (a, f)).unwrap_or((url, "q"));
    let page = HOME.replace("{ACTION}", action).replace("{FIELD}", field).replace("{ENGINE}", preferences::SEARCH_ENGINES[engine]);
    theme::css().iter().fold(page, |page, (key, value)| page.replace(key, value)) // The new tab page follows the browser theme.
}
unsafe fn navigate(index: usize, input: &str) {
    unsafe {
        let a = app();
        if input.trim().is_empty() { return; }
        match input.trim(){"raijin://extensions"=>{extensions::show();return;},"raijin://privacy"=>{settings::show_privacy();return;},"raijin://blocked"=>{library::show_blocked();return;},"raijin://settings"=>{settings::show();return;},"raijin://bookmarks"=>{library::show(true);return;},"raijin://history"=>{library::show(false);return;},"raijin://downloads"=>{library::show_downloads();return;},_=>{}}
        if a.tabs.get(index).is_some_and(|t| t.home) {
            let t = &mut a.tabs[index]; t.home = false; t.wanted = true;
            home::clear(); if index == a.active { layout(); }
        }
        let Some(tab) = a.tabs.get_mut(index) else { return };
        let text = input.trim();
        if text.is_empty() { return; }
        // Like the WPF shell's Navigation.Resolve: an address with a dot and no spaces is a site, anything else a search.
        let url = resolve_input(text, preferences::search_url(a.settings.value.search_engine));
        if tab.internal{
            let id=tab.id;settings::detach_tab(id);library::detach_tab(id);extensions::detach_tab(id);reader::detach_tab(id);let tab=&mut a.tabs[index];tab.internal=false;tab.title.clear();tab.pending=Some(url);tab.loading=true;
            if !a.env.is_null(){create_controller(id);}return;
        }
        if tab.core.is_null() || !tab.navigation_ready || ws_shield::holding() {
            tab.pending = Some(url);
            if tab.core.is_null() { create_controller(tab.id); }
            return;
        }
        let url=if a.settings.value.remove_tracking{preferences::clean_tracking(&url)}else{url};
        let url=if a.settings.value.https_first{tab.http.prepare(&url)}else{tab.http.upgrade=None;tab.http.blocked=None;url};
        if tab.http.upgrade.is_some(){SetTimer(a.main,3,250,null_mut());}
        // An address that differs from the current page only by its #fragment is a same-document jump: the engine reports no navigation start or completion for it, so the tab must not be marked loading.
        let fragment_only = url.split_once('#').is_some_and(|(base, _)| tab.url.split('#').next() == Some(base));
        if !fragment_only { tab.loading = true; }
        // An address the engine refuses outright starts no navigation, so nothing would ever end the loading state.
        if call!(tab.core, 5, fn(*const u16), wide(&url).as_ptr()) < 0 { tab.loading = false; tab.http.upgrade = None; update_title(); InvalidateRect(a.main, null(), 0); }
    }
}
// What the address bar's text means: an address that starts with a scheme (scheme:// at the very start) or about:, a bare host
// (a dot and no spaces) or a search. A "://" later in the text (a pasted question containing a link) is part of a search, not a scheme.
fn resolve_input(text: &str, search: &str) -> String {
    let scheme = text.find("://").is_some_and(|i| i > 0 && text.as_bytes()[0].is_ascii_alphabetic() && text[..i].bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')));
    // "localhost:3000/x" is a server on this PC, not a search; such servers speak plain http.
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let local = !text.contains(' ') && host.split_once(':').map_or(host == "localhost" && text.len() > host.len(), |(h, port)| h == "localhost" && port.parse::<u16>().is_ok());
    if scheme || text.starts_with("about:") { text.to_string() }
    else if local || !text.contains(' ') && navigation::local_address(text) { format!("http://{text}") }
    else if !text.contains(' ') && text.contains('.') && !host.contains('@') // an e-mail address is searched, as in Chrome: the browser opens no address with a user name in it
        { format!("https://{text}") }
    else if let Some((_, url, _)) = suggestions::site_search(text) { url } // "yt cats": the site's own search
    else { format!("{search}{}", encode(text)) }
}
// Longest address-bar text that is used (the Edit control itself limits input to 30,000 units unless raised).
const MAX_ADDRESS_UNITS: usize = 65_535;
fn encode(s: &str) -> String {
    s.bytes().map(|b| match b { b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(), b' ' => "+".into(), _ => format!("%{b:02X}") }).collect()
}
// The page's address replaces the bar's text unless the person is typing something there.
unsafe fn set_address(text: &str) {
    unsafe {
        let a = app();
        let mut buf = [0u16; 2];
        let typing = GetFocus() == a.edit && GetWindowTextW(a.edit, buf.as_mut_ptr(), 2) > 0;
        if !typing || text.is_empty() { SetWindowTextW(a.edit, wide(text).as_ptr()); }
    }
}

// Keyboard shortcuts shared by the address bar and pages (Chrome/Edge keys).
// Website dark mode on/off for every tab (Ctrl+Shift+D, the moon button and the menu). Normal windows save it with the other choices; private windows keep it in memory.
// Raijin Bolt on/off for every site and window: saved (other windows take it at their next sweep, within 10 s), WebSocket rules follow, and the
// current page loads again so it shows the change.
unsafe fn toggle_bolt() {
    unsafe {
        let a = app();
        let mut value = a.settings.value.clone(); value.adblock = !value.adblock;
        if let Err(message) = a.settings.apply(value) { error(&message); return; }
        settings::saved_elsewhere(); bolt_changed();
        if let Some(t) = a.tabs.get(a.active) && valid_document(&t.url) && !t.core.is_null() { call!(t.core, 31, fn()); } // Reload
    }
}
unsafe fn bolt_changed() { unsafe { ws_shield::changed(); popups::refresh_shield(); InvalidateRect(app().main, null(), 0); } }
unsafe fn toggle_website_dark() {
    unsafe {
        let a = app();
        let mut value = a.settings.value.clone(); value.website_mode = if value.darkening() { 1 } else { 2 }; // WPF switch: Off <-> On
        if let Err(message) = a.settings.apply(value) { error(&message); return; }
        dark::refresh_all(); settings::saved_elsewhere();
        InvalidateRect(a.main, null(), 0);
    }
}
fn window_args(private: bool) -> Vec<String> {
    let a = app();
    let mut v = vec!["--data-dir".to_string(), a.data.to_string_lossy().into_owned()];
    if private { v.push("--private".into()); }
    // Fresh windows read the normal saved snapshot. A private
    // window's temporary choices never become normal overrides.
    if !a.preferences.private{
        if !a.preferences.save_passwords{v.push("--disable-password-saving".into());}
        if !a.preferences.autofill{v.push("--disable-autofill".into());}
        if a.preferences.strict{v.push("--strict-tracking".into());}
        // Online reputation checks are not passed on: the new window reads the saved choice. This window's copy may be
        // older (turned off in another window), and a flag would turn the checks, which send addresses out, back on.
    }
    v
}
unsafe fn open_window(private: bool) {
    if let Ok(exe) = std::env::current_exe() { let _ = std::process::Command::new(exe).args(window_args(private)).spawn(); }
}
// "Open link in private window" (the page's right-click menu): a new private window that opens the link. Only http/https links; the
// new process opens it itself and never hands it to another window (see private_link at startup).
unsafe fn open_private_link(url: &str) {
    if let (Ok(exe), Some(url)) = (std::env::current_exe(), external::normalize(url)) {
        let mut args = window_args(true); args.push("--private-link".into()); args.push(url);
        let _ = std::process::Command::new(exe).args(args).spawn();
    }
}
// "Sleep other tabs now" (task manager, command palette): every other tab that may sleep goes to sleep at once.
unsafe fn sleep_others() {
    unsafe { let a = app(); for i in 0..a.tabs.len() { if i != a.active && can_sleep(i, std::time::Duration::ZERO) { try_sleep(i); } } InvalidateRect(a.main, null(), 0); }
}
// Tab layout and sidebar choices from the menu or keyboard: applied now and saved (private windows keep them in memory).
unsafe fn set_layout(change: impl FnOnce(&mut preferences::Values)) {
    unsafe {
        let a = app();
        let mut value = a.settings.value.clone(); change(&mut value);
        // Switching the tab layout or the sidebar moves the whole window: crossfade from a snapshot instead of showing each step.
        let moves = value.vertical_tabs != a.settings.value.vertical_tabs || value.slim_sidebar != a.settings.value.slim_sidebar || value.sidebar_visible != a.settings.value.sidebar_visible || value.bookmarks_bar != a.settings.value.bookmarks_bar || value.search_button != a.settings.value.search_button;
        if moves { motion::crossfade(); }
        if a.settings.apply(value.clone()).is_err() { a.settings.value = value; } // A conflicting save keeps it for this window
        settings::saved_elsewhere(); layout(); tabs::reveal(a.active);
        if moves { motion::repaint_now(a.main); motion::crossfade_go(); } // INVALIDATE|ERASE|ALLCHILDREN|UPDATENOW: the new layout is drawn before the fade starts
    }
}
unsafe fn shortcut(key: u32, ctrl: bool, shift: bool, alt: bool) -> bool {
    unsafe {
        // AltGr reaches programs as Ctrl+Alt, and many keyboards type letters and signs with it (Polish AltGr+N is \u{144}, German AltGr+E
        // the euro sign): never a browser shortcut. No shortcut here uses Ctrl and Alt together.
        if typed_with_altgr(ctrl) { return false; }
        let a = app();
        match (key, ctrl, alt) {
            (0x7A,false,false)=>fullscreen::toggle(), // F11; shared by native controls and the WebView accelerator event.
            (0x1B,false,false) if fullscreen::active()=>fullscreen::leave(),
            (0xBC,true,false)=>{settings::show();},
            (0x44,true,false) if shift=>toggle_website_dark(), // Ctrl+Shift+D, as in the WPF shell // Ctrl+, privacy controls; no visible shortcut label.
            (0x1B, false, false) if shift => taskmgr::request(), // Shift+Esc: task manager (Chrome/Edge)
            (0x4E, true, false) => open_window(shift), // Ctrl+N normal window; Ctrl+Shift+N genuine InPrivate.
            (0x54, true, false) if shift => pagetools::reopen(),                           // Ctrl+Shift+T
            (0x54, true, false) => new_tab(None),                                          // Ctrl+T
            (0x46, true, false) if !shift => pagetools::find(),                            // Ctrl+F
            (0x50, true, false) if !shift => pagetools::print(),                           // Ctrl+P
            (0xBB | 0x6B, true, false) => pagetools::zoom(1),                              // Ctrl+= / Ctrl+numpad +
            (0xBD | 0x6D, true, false) => pagetools::zoom(-1),                             // Ctrl+- / Ctrl+numpad -
            (0x31..=0x39, true, false) if !shift => { let n = a.tabs.len(); let i = if key == 0x39 { n.saturating_sub(1) } else { (key - 0x31) as usize }; if i < n { select(i); } } // Ctrl+1..8 that tab, Ctrl+9 the last (Chrome/Edge)
            (0x31..=0x39, true, false) if shift => { kumo::focus((key - 0x31) as usize); InvalidateRect(a.main, null(), 0); } // Ctrl+Shift+1..9: focus space N
            (0x30, true, false) if shift => { kumo::show_all(); InvalidateRect(a.main, null(), 0); }               // Ctrl+Shift+0: show all spaces
            (0x30 | 0x60, true, false) => pagetools::zoom(0),                              // Ctrl+0
            (0x7B, false, false) | (0x49, true, false) if key == 0x7B || shift => pagetools::devtools(), // F12, Ctrl+Shift+I
            (0x42, true, false) if shift => set_layout(|v| v.sidebar_visible = !v.sidebar_visible), // Ctrl+Shift+B
            (0x44, true, false) if !shift => bookmark_star(),                            // Ctrl+D
            (0x50, true, false) if shift => palette::show(false),                          // Ctrl+Shift+P
            (0x41, true, false) if shift => palette::show(true),                           // Ctrl+Shift+A
            (0x53, true, false) if shift => capture::request(capture::Kind::Area, None, None, false), // Ctrl+Shift+S: select a screenshot area
            (0x2E, true, false) if shift => privacydata::show(false),                      // Ctrl+Shift+Delete
            (0x48, true, false) if !shift => library::show(false),                         // Ctrl+H
            (0x4F, true, false) if shift => library::show(true),                           // Ctrl+Shift+O

            (0x4A, true, false) => downloads::toggle(),                                    // Ctrl+J
            (0x57, true, false) => { let i = a.active; close_tab(i); }                      // Ctrl+W
            (0x4C, true, false) | (0x44, false, true) => { if fullscreen::active(){fullscreen::leave();}SetFocus(a.edit); SendMessageW(a.edit, 0xB1, 0, -1); } // Ctrl+L, Alt+D
            (0x09, true, false) => { let n = a.tabs.len(); if n > 1 { select(if shift { (a.active + n - 1) % n } else { (a.active + 1) % n }); } }
            (0x52, true, false) | (0x74, false, false) => reload_tab(), // Ctrl+R, F5
            (0x25, false, true) => if let Some(t) = a.tabs.get(a.active) { if !t.core.is_null() { call!(t.core, 40, fn()); } }, // Alt+Left
            (0x27, false, true) => if let Some(t) = a.tabs.get(a.active) { if !t.core.is_null() { call!(t.core, 41, fn()); } }, // Alt+Right
            _ => return false,
        }
        true
    }
}

pub unsafe fn typed_with_altgr(ctrl: bool) -> bool { unsafe { ctrl && GetKeyState(0x12) < 0 } } // VK_MENU
// Every WebView2 completion and event arrives here on the UI thread.
unsafe fn close_content(index: usize) {
    unsafe {
        owned_popup::opener_changed(app().tabs[index].id);
        navigation::dismiss();
        if app().permission.as_ref().is_some_and(|p|app().tabs.get(index).is_some_and(|t|t.id==p.tab)){permissions::finish(false);}
        let (id, controller, core) = {
            let tab = &mut app().tabs[index];
            if tab.pending.is_none() && valid_document(&tab.url) { tab.pending = Some(tab.url.clone()); }
            tab.request = controller_request::Request::Failed;
            tab.loading = false;
            tab.navigation_ready = false;
            tab.started = false;
            tab.registration.clear();
            tab.sleeping = false;
            tab.suspend_epoch = None;
            tab.capture = false;
            tab.playing = false;
            tab.frame = 0;
            tab.epoch += 1;
            tab.http.upgrade = None;
            tab.http.blocked = None;
            (tab.id, std::mem::replace(&mut tab.controller, null_mut()), std::mem::replace(&mut tab.core, null_mut()))
        };
        fullscreen::page(id, false); capture::page_gone(id);
        webview::close_controller(controller, core);
        release_tab_frames(id);
        update_title();
        InvalidateRect(app().main, null(), 0);
    }
}
unsafe fn release_tab_frames(id: u64) {
    identity::closed(id);
    unsafe { frame_filter::forget(id); }
    let frames: Vec<_> = app().frames.extract_if(.., |frame| frame.tab == id).collect();
    for frame in frames { unsafe { webview::release(frame.core); } }
}

unsafe fn release_browser() {
    unsafe {
        pagetools::discard_capture();
        privacydata::release();
        startup_privacy::release_profile();
        for frame in std::mem::take(&mut app().frames) { webview::release(frame.core); }
        // Take each pair before calling into COM. A callback during Close sees the closing gate.
        for index in 0..app().tabs.len() {
            let tab = &mut app().tabs[index];
            tab.request = controller_request::Request::Idle;
            let controller = std::mem::replace(&mut tab.controller, null_mut());
            let core = std::mem::replace(&mut tab.core, null_mut());
            webview::close_controller(controller, core);
        }
        engine_update::detach();
        drop(app().exit_observer.take());
        webview::release(std::mem::replace(&mut app().env, null_mut()));
        webview::release(std::mem::replace(&mut app().environment_options, null_mut()));
    }
}

fn exit_trace() {
    let a = app();
    if !a.test_open_file { return; }
    let (retained, operations) = downloads::owned_counts();
    let controllers = a.tabs.iter().filter(|tab| !tab.controller.is_null()).count();
    let cores = a.tabs.iter().filter(|tab| !tab.core.is_null()).count();
    let _ = std::fs::write(a.data.join("exit-ownership.txt"), format!(
        "controllers={controllers};cores={cores};frames={};env={};options={};retained={retained};downloadOps={operations}\n",
        a.frames.len(), !a.env.is_null(), !a.environment_options.is_null()));
}

fn security_check(kind: &str, ok: bool) {
    // Owned QA only: record outcomes, never URLs or page data.
    if app().test_open_file {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(app().data.join("security-checks.txt")) {
            let _ = writeln!(f, "{kind}={ok}");
        }
    }
}
fn maintenance_trace(value: &str) {
    if app().test_open_file {
        use std::io::Write;
        if let Ok(mut f)=std::fs::OpenOptions::new().create(true).append(true).open(app().data.join("maintenance-checks.txt")){let _=writeln!(f,"{value}");}
    }
}
unsafe fn update_title() {
    unsafe {
        let a=app();let title=active_content_notice().or_else(|| a.tabs.get(a.active).map(|t|t.title.as_str()).filter(|t|!t.is_empty())).unwrap_or("New tab");
        let filters = if a.maintenance.outdated { " — Some filter lists out of date" } else if a.maintenance.deferred { " — Filter updates deferred" } else { "" };
        let session = if a.session_save_failed { " — Session could not be saved" } else { "" };
        SetWindowTextW(a.main,wide(&format!("{}{filters}{session}",a.preferences.title(title))).as_ptr());
        place_recovery_button();
    }
}
// The document-start script (scriptlet loader and same-tab links), as the NUL-terminated UTF-16 text WebView2 takes. It depends
// only on the engine (no per-document data), so it is converted once per engine instead of once per tab and registration.
fn policy_script(engine: &protection::Engine) -> &[u16] {
    engine.registration.get_or_init(|| { POLICY_CONVERSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); wide(&format!("{}{}", engine.scriptlets, website_popups::page_links())) })
}
// Conversions of the policy script (reported with the fixture state, so a test can confirm the text is reused).
static POLICY_CONVERSIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static POLICY_REGISTRATIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
unsafe fn register_policy(index: usize) {
    unsafe {
        let a=app();let Some(engine)=a.engine.clone() else{return;};
        let tab=&mut a.tabs[index];if tab.core.is_null(){return;}
        tab.navigation_ready=false;tab.registration_revision=a.policy_revision;
        POLICY_REGISTRATIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Keep the previous registration until replacement succeeds; new documents
        // always have a policy during asynchronous registration.
        let h=handler(Event::ScriptsReady,tab.id);
        // Measurement seam (fault-injection builds): RAIJIN_BISECT=stubscript registers an empty script, to time what the injected script costs per document and frame.
        #[cfg(feature = "fault-injection")] let stub = (bisect() == "stubscript").then(|| wide(";"));
        #[cfg(not(feature = "fault-injection"))] let stub: Option<Vec<u16>> = None;
        let text: &[u16] = match &stub { Some(s) => s, None => policy_script(&engine) };
        let hr=call!(tab.core,27,fn(*const u16,*mut webview::Handler),text.as_ptr(),h);
        webview::release(h as Obj);
        if hr < 0 { close_content(index); }
    }
}
unsafe fn poll_maintenance() {
    unsafe {
        let a=app();let maintenance_status=(a.maintenance.deferred,a.maintenance.outdated);if let Some(current)=a.engine.clone(){
            if let Some(candidate)=a.maintenance.tick(&current){
                if maintenance::older(&current,candidate.easy.get(),candidate.privacy.get(),candidate.checked_at.get()) {
                    maintenance_trace("older-cache-refused");return;
                }
                let changed=candidate.rules_hash!=current.rules_hash;
                let hash=candidate.rules_hash.clone();a.engine=Some(Rc::new(candidate));
                maintenance_trace(&format!("active-rules={hash}"));
                if changed {
                    a.policy_revision+=1;
                    for i in 0..a.tabs.len(){if a.tabs[i].navigation_ready && !a.tabs[i].core.is_null(){register_policy(i);}}
                }
            }
        }
        if maintenance_status!=(a.maintenance.deferred,a.maintenance.outdated){update_title();}
    }
}

pub unsafe fn on_event(event: Event, id: u64, first: usize, second: Obj) {
    unsafe {
        if app().closing {
            // The completion owns its argument. Close a late controller without releasing the borrowed pointer.
            if matches!(event, Event::Controller | Event::SetupController | Event::TranslatorController | Event::ClearController)
                && (first as i32) >= 0 && !second.is_null()
            {
                webview::close_view(second);
            }
            return;
        }
        if browser_failed() && matches!(event, Event::Controller | Event::SetupController | Event::TranslatorController | Event::ClearController) {
            if (first as i32) >= 0 && !second.is_null() {
                webview::close_view(second);
            }
            return;
        }
        if owned_popup::event(event, id, first, second) { return; }
        let a = app();
        match event {
            Event::Environment => {
                let options=std::mem::replace(&mut a.environment_options,null_mut());
                let privacy_ok=environment::consumed(options);security_check("environment-extensions-requested",environment::extensions_requested(options));webview::release(options);security_check("environment-privacy-consumed",privacy_ok);
                if (first as i32) < 0 || second.is_null() || !privacy_ok {
                    maintenance_trace(&format!("environment-failed hr=0x{:08X} env={} privacy={privacy_ok}", first as u32, !second.is_null()));
                    environment_failed();
                    return;
                }
                let observer = process_failure::ExitObserver::attach(second);
                security_check("browser-exit-observer", observer.is_some());
                let Some(observer) = observer else { environment_failed(); return; };
                webview::add_ref(second); a.env = second;
                a.exit_observer = Some(observer);
                engine_update::attach(second);
                // Owned test seam (needs --test-open-file): the browser-process failure arrives exactly here, with the environment ready and no controller created yet.
                if fault_flag("browser-before-controller") { report_browser_failure(); }
                let ids: Vec<u64> = a.tabs.iter().filter(|t|!t.internal && !t.deferred && (!t.home || t.wanted)).map(|t| t.id).collect(); // A new tab waits until it is wanted
                for id in ids { create_controller(id); }
                privacydata::environment_ready();
            }
            Event::Controller => {
                if take_controller_fault(controller_request::FixtureFault::Completion) {
                    if (first as i32) >= 0 { webview::close_view(second); }
                    controller_rejected(id, webview::E_FAIL);
                    return;
                }
                if (first as i32) < 0 || second.is_null() {
                    controller_rejected(id, if (first as i32) < 0 { first as i32 } else { webview::E_FAIL });
                    return;
                }
                let Some(tab) = a.tabs.iter().find(|t| t.request == controller_request::Request::Pending(id)) else {
                    if !a.tabs.iter().any(|t| t.controller == second) { webview::close_view(second); }
                    return;
                };
                let tab_id = tab.id;
                webview::add_ref(second);
                let mut core: Obj = null_mut();
                let hr = if take_controller_fault(controller_request::FixtureFault::NullCore) {
                    0
                } else {
                    call!(second, 25, fn(*mut Obj), &mut core)
                };
                if hr < 0 || core.is_null() {
                    controller_rejected(id, if hr < 0 { hr } else { webview::E_FAIL });
                    webview::close_controller(second, core);
                    return;
                }
                let Some(index) = tab_index(tab_id).filter(|&i| app().tabs[i].request.complete(id, true)) else {
                    webview::close_controller(second, core);
                    return;
                };
                let id = tab_id;
                let a = app();
                let tab = &mut a.tabs[index];
                tab.controller = second; tab.core = core;
                tab.protection_failed = false;
                tab.process_failure = process_failure::PageFailure::None;
                pagetools::trace().controller_error = None;
                let mut pid = 0;
                if call!(core, 37, fn(*mut u32), &mut pid) >= 0 && pid != 0 { a.browser_pid = pid; }
                let Some(profile_summary) = profiles::configure(core, a.preferences) else {
                    close_content(index); return;
                };
                page_background(index); dark::attach(index); pagetools::apply_zoom(index); pagetools::apply_mute(index); extensions::startup();
                if a.test_open_file {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(a.data.join("profile-checks.txt")) {
                        let _ = writeln!(f, "{profile_summary}");
                    }
                }
                let secured = security::configure(core, id);
                security_check("content-boundaries", secured);
                // Raijin's website dialogs, sign-in box and link chip instead of the engine's Edge-style ones (main tabs only).
                let raijin_prompts = page_prompts::configure(core, id) & status_chip::configure(core, id) & pdf_bar::configure(core);
                if a.test_open_file && !raijin_prompts { security_check("raijin-prompts", false); }
                if !secured {
                    close_content(index);
                    return;
                }
                let mut token = 0i64;
                let mut events_ok=true;
                for (slot, ev) in [(7, Event::NavigationStarting), (15, Event::NavigationCompleted), (11, Event::SourceChanged), (46, Event::TitleChanged), (44, Event::NewWindow), (13, Event::History), (25, Event::ProcessFailed)] {
                    let h = handler(ev, id);events_ok &= call!(core, slot, fn(*mut webview::Handler, *mut i64), h, &mut token)>=0; webview::release(h as Obj);
                }
                security_check("navigation-boundaries",events_ok);
                favicon::attach(core, id); // website icons on tabs (optional: older runtimes keep the glyph)
                if !events_ok{close_content(index);return;}
                website_popups::attach_context_menu(core, id);
                downloads::attach_security_check(core, id); // program downloads ask Keep/Delete instead of hanging at 100%
                // Audio state is informational (tab speaker): a runtime without ICoreWebView2_8 simply never shows it.
                if let Some(core8) = webview::query_interface(core, &webview::IID_ICOREWEBVIEW2_8) { let h = handler(Event::AudioChanged, id); call!(core8, 85, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); webview::release(core8); }
                // A page asking for full screen (a video player's button): the whole window goes full screen, not only the page area.
                let h = handler(Event::PageFullscreen, id); call!(core, 52, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); // add_ContainsFullScreenElementChanged
                let zoom = handler(Event::ZoomChanged, id);
                call!(second, 9, fn(*mut webview::Handler, *mut i64), zoom, &mut token); webview::release(zoom as Obj);
                let h = handler(Event::Accelerator, id); call!(second, 19, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj);
                // The download policy is a required boundary: without its DownloadStarting registration the runtime's own
                // download behavior would apply, so the tab fails closed like every other setup step.
                let downloads_ready = !take_controller_fault(controller_request::FixtureFault::Downloads) && downloads::attach(core, id);
                security_check("downloads-attached", downloads_ready);
                if !downloads_ready { close_content(index); return; }
                if !attach_protection(core, id){close_content(index);return;}
                if a.engine.is_none(){close_content(index);return;}
                if index != a.active { a.tabs[index].hidden_since = None; set_visible(index, false); }
                // Registration is asynchronous: the first navigation must wait for it.
                register_policy(index);
                layout();
            }
            Event::ScriptsReady => if let Some(i) = tab_index(id) {
                if (first as i32) < 0 || second.is_null() { close_content(i);return; }
                let p=second as *const u16;let mut n=0;while *p.add(n)!=0{n+=1;}
                let registration=String::from_utf16_lossy(std::slice::from_raw_parts(p,n));
                if registration.is_empty(){close_content(i);return;}
                if a.tabs[i].registration_revision!=a.policy_revision {
                    call!(a.tabs[i].core,28,fn(*const u16),wide(&registration).as_ptr());register_policy(i);return;
                }
                let old=std::mem::replace(&mut a.tabs[i].registration,registration);
                if !old.is_empty(){call!(a.tabs[i].core,28,fn(*const u16),wide(&old).as_ptr());}
                if !startup_privacy::wait(id){policy_ready(i);}
                // Bring existing frames to the current policy without navigating them.
                let frames:Vec<_>=a.frames.iter().filter(|f|f.tab==id && f.styled).map(|f|f.id).collect();
                for frame in frames { on_event(Event::FrameDomLoaded,frame,0,null_mut()); }
            },
            Event::DomLoaded => if let Some(i) = tab_index(id) { apply_cosmetics(i, true); dark::probe(i); store::page_button(i); },
            Event::DarkProbe => dark::probed(id, first as i32, second, true),
            Event::DarkLastLook => dark::probed(id, first as i32, second, false),
            Event::FaviconChanged => if let Some(i) = tab_index(id) { favicon::changed(id, a.tabs[i].core); },
            Event::ScriptDialog => if tab_index(id).is_some() { page_prompts::script_dialog(id, second); },
            Event::SignIn => if tab_index(id).is_some() { page_prompts::sign_in(id, second); },
            Event::StatusText => status_chip::changed(id, first as Obj),
            Event::PrintPdf => print_panel::pdf_ready(id, first as i32, second),
            Event::PrintDone => print_panel::printed(first as i32, second as usize as i32),
            Event::PdfProbe => pdf_bar::probed(id, first as i32, second),
            Event::PdfSaved => pdf_bar::saved(id, first as i32, second as usize as i32),
            Event::Favicon => if tab_index(id).is_some() && favicon::received(id, first as i32, second) { bookmark_icons::tab_icon(id); InvalidateRect(a.main, null(), 0); },
            Event::DiscardProbe => discard_probed(id, first as i32, second),
            Event::FrameDiscardProbe => frame_discard_probed(id, first as i32, second),
            Event::ErrorPage => error_page::answered(id, first as i32, second),
            Event::FrameCreated | Event::ChildFrameCreated => attach_frame(id, second),
            Event::FrameDestroyed => if let Some(i) = a.frames.iter().position(|f| f.id == id) { let f = a.frames.remove(i); webview::release(f.core); },
            Event::FrameDomLoaded => if let Some(f) = a.frames.iter().find(|f| f.id == id) {
                let h = handler(Event::FrameUrl, id);
                call!(f.core, 19, fn(*const u16, *mut webview::Handler), wide("location.href").as_ptr(), h); webview::release(h as Obj);
            },
            Event::FrameUrl => if (first as i32) >= 0 && !second.is_null() {
                // Completion strings belong to WebView2, unlike allocated property getters.
                let p = second as *const u16; let mut n = 0; while *p.add(n) != 0 { n += 1; }
                if let Some(url) = documents::unquote(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n))) {
                    if let Some(f) = a.frames.iter().find(|f| f.id == id) {
                        if let Some(i) = tab_index(f.tab) {
                            if valid_document(&url) && !paused(&a.tabs[i].url) { if let Some(e) = a.engine.clone() {
                                // The registered script already ran in this frame once the tab's policy registration is current; only a stale or pending registration needs the full text again.
                                let registered = a.tabs[i].navigation_ready && f.revision == a.policy_revision;
                                let cosmetics = e.cosmetics(&url, origin(&url) == origin(&a.tabs[i].url)); let script = if registered { cosmetics } else { format!("{}{}", e.scriptlets, cosmetics) };
                                call!(f.core, 19, fn(*const u16, Obj), wide(&script).as_ptr(), null_mut());
                                if !registered { let rev = a.policy_revision; if let Some(fm) = a.frames.iter_mut().find(|x| x.id == id) { fm.revision = rev; } }
                            }}
                        }
                    }
                }
            },
            Event::NavigationStarting => if let Some(i) = tab_index(id) {
                let mut uri: *mut u16 = null_mut();let uri_read=call!(second, 3, fn(*mut *mut u16), &mut uri)>=0;
                let url=take_string(uri);
                // WebView2 handles external schemes without replacing the source document.
                if uri_read && external_app::is_external_target(&url) { return; }
                cert_page::navigating(id);
                // A document created from here on runs the registered script of the current revision (when registration is complete); the scriptlet text need not be resent to it.
                a.tabs[i].doc_revision = if a.tabs[i].navigation_ready { a.tabs[i].registration_revision } else { u64::MAX };
                owned_popup::opener_changed(id);
                if a.session.restoring(id) { KillTimer(a.main, session::RESTORE_TIMER); }
                if a.permission.as_ref().is_some_and(|p|p.tab==id){permissions::finish(false);}
                let mut navigation=0;let navigation_read=call!(second,9,fn(*mut u64),&mut navigation)>=0;
                a.tabs[i].navigation_started(navigation);
                if !navigation_read || !uri_read || url.is_empty(){close_content(i);return;}
                identity::navigating(id, a.tabs[i].core, &url); // page scripts: the site's identity from this page on (its requests: identity::fix_headers)
                a.tabs[i].top = url.clone(); a.tabs[i].loading = true; sync_charge_timer(); a.tabs[i].native_dark = false; dark::sync(i, &url); // Before the new page paints.
                navigation::starting(i,second,&url,navigation);InvalidateRect(a.main, null(), 0);
            },
            Event::NavigationCompleted => if let Some(i) = tab_index(id) {let mut navigation=0;if call!(second,5,fn(*mut u64),&mut navigation)>=0 && navigation==a.tabs[i].navigation{a.tabs[i].loading=false;if i==a.active{refresh_address_layout();}if a.session.restoring(id){SetTimer(a.main, session::RESTORE_TIMER, 5000, null_mut());}navigation::completed(i,second,navigation);identity::completed(i);if let Some((x,y))=a.tabs[i].scroll_back.take(){call!(a.tabs[i].core,29,fn(*const u16,Obj),wide(&format!("scrollTo({x},{y})")).as_ptr(),null_mut());}library::blocked_changed();dark::probe(i);dark::probe_later(i);pdf_bar::probe(i);translator::offer_probe(i);let mut ok=0i32;call!(second,3,fn(*mut i32),&mut ok);if ok!=0{clear_page_failure(i);let (u,t)=(a.tabs[i].url.clone(),a.tabs[i].title.clone());a.history.record(&u,&t);home::data_changed();}else{error_page::patch(i);}}InvalidateRect(a.main,null(),0);},
            Event::ContentLoading=>if let Some(i)=tab_index(id){
                let(mut navigation,mut error)=(0u64,1i32);
                if call!(second,4,fn(*mut u64),&mut navigation)>=0 && navigation==a.tabs[i].navigation{
                    call!(second,3,fn(*mut i32),&mut error);
                    a.tabs[i].content_loading(navigation,error!=0);
                }
            },
            Event::FramePermission=>permissions::frame_request(second),
            Event::Permission=>{if let Some(i)=tab_index(id){permissions::request(id,a.tabs[i].core,second);}else{call!(second,7,fn(i32),2);}},
            Event::CspPaused => csp::paused(id, second),
            Event::CspBody => csp::body(id, first as i32, second),
            Event::FrameFilterCommand => frame_filter::completed(id, first as i32),
            Event::FrameFilterEnabled => frame_filter::enabled(id, first as i32),
            Event::FrameTargetAttached => frame_filter::attached(id,second),
            Event::FrameTargetEnabled => frame_filter::target_enabled(id,first as i32),
            Event::FrameRequestOrigin => frame_filter::origin(id,second),
            Event::DevTools | Event::FindStarted => {} // These completions have no shell UI state.
            Event::DownloadStarting => downloads::starting(id, second),
            Event::DownloadState => downloads::state_changed(id),
            Event::DownloadBytes => downloads::bytes_changed(id),
            Event::ShotMetrics => capture::metrics(id, first as i32, second),
            Event::IdentityProbe => identity::learned(id, first as i32, second),
            Event::IdentityFrame => identity::frame_tree(id, first as i32, second),
            Event::IdentityWorld => identity::world(id, first as i32, second),
            Event::ShotData => capture::captured(id, first as i32, second),
            Event::StartupPrivacy => startup_privacy::completed(id,first as i32),
            Event::ClearData => privacydata::cleared(id, first as i32),
            Event::ClearController => privacydata::helper_ready(first as i32, second),
            Event::Reader => reader::answered(id, first as i32, second),
            Event::Media => media::answered(id, first as i32, second),
            Event::TranslatorController => translator::controller(first as i32, second),
            Event::TranslatorNavigation => translator::navigation(second),
            Event::TranslatorNewWindow => translator::new_window(second),
            Event::TranslatorMessage => translator::message(second),
            Event::TranslatorProcessFailed => translator::process_failed(second),
            Event::TranslateCollect => translator::collected(id, first as i32, second),
            Event::TranslateLang => translator::page_language(id, first as i32, second),
            Event::ExtList => extensions::listed(first as i32, second),
            Event::ExtAdded => extensions::added(first as i32, second),
            Event::ExtFind => extensions::found(first as i32, second),
            Event::ExtEnabled => extensions::enabled_done(id, first as i32),
            Event::ExtRemoved => extensions::removed(id, first as i32),
            Event::WsShieldList => ws_shield::listed(first as i32, second),
            Event::WsShieldAdded => ws_shield::added(first as i32, second),
            Event::WsShieldRemoved => {}
            Event::ScreenCapture=>{if let Some(i)=tab_index(id){permissions::screen_capture(id,a.tabs[i].core,second);}else{call!(second,4,fn(i32),1);}},
            Event::History => { InvalidateRect(a.main, null(), 0); }
            Event::SourceChanged => if let Some(i) = tab_index(id) {
                let mut src: *mut u16 = null_mut(); call!(a.tabs[i].core, 4, fn(*mut *mut u16), &mut src);
                a.tabs[i].url = take_string(src);
                pagetools::site_changed(i); // another site: that site's zoom
                let mut new_document = 1i32; call!(second, 3, fn(*mut i32), &mut new_document);
                if new_document == 0 { apply_cosmetics(i, false); store::page_button(i); }
                { let u = a.tabs[i].url.clone(); if u.ends_with(store::ADD_MARK) { store::page_button_pressed(i, &u); } } // the store page's Add to Raijin
                if i == a.active && !a.tabs[i].url.ends_with(store::ADD_MARK) { let u = a.tabs[i].url.clone(); set_address(if u.starts_with("about:") { "" } else { &u }); refresh_address_layout(); }
            },
            Event::TitleChanged => if let Some(i) = tab_index(id) {
                let mut title: *mut u16 = null_mut(); call!(a.tabs[i].core, 48, fn(*mut *mut u16), &mut title);
                a.tabs[i].title = take_string(title);
                { let (u, t) = (a.tabs[i].url.clone(), a.tabs[i].title.clone()); a.history.title(&u, &t); }
                if i == a.active { update_title(); }
                InvalidateRect(a.main, null(), 0);
            },
            Event::SetupController | Event::SetupScripts | Event::SetupNavigation | Event::SetupSource | Event::SetupPopup | Event::SetupClose | Event::SetupResource | Event::SetupProcessFailed | Event::PopupSize => {},
            Event::ProcessFailed => {
                if let Some(failure) = process_failure::read(second) { report_page_failure(id, failure); }
            }
            Event::EngineUpdate => engine_update::available(),
            Event::BrowserExited => {
                if process_failure::unexpected_exit(second, a.browser_pid) { report_browser_failure(); }
            }
            Event::NewWindow => website_popups::requested(id, first as Obj, second),
            Event::LinkContextMenu => website_popups::context_menu(id, first as Obj, second),
            Event::SaveCheck => downloads::security_check(id, second),
            Event::LinkMenuSelected => website_popups::link_selected(id),
            Event::PageFullscreen => if let Some(i) = tab_index(id) && a.tabs[i].core == first as Obj {
                let mut on = 0i32;
                if call!(a.tabs[i].core, 54, fn(*mut i32), &mut on) >= 0 { fullscreen::page(id, i == a.active && on != 0); } // get_ContainsFullScreenElement
            },
            Event::AudioChanged => if let Some(i) = tab_index(id) {
                let mut audio = 0i32;
                let ok = webview::query_interface(a.tabs[i].core, &webview::IID_ICOREWEBVIEW2_8).is_some_and(|core8| { let ok = call!(core8, 87, fn(*mut i32), &mut audio) >= 0; webview::release(core8); ok }); // get_IsDocumentPlayingAudio
                let now = ok && audio != 0;
                if a.tabs[i].playing != now { a.tabs[i].playing = now; a.tabs[i].quiet_since = (!now).then(std::time::Instant::now); InvalidateRect(a.main, null(), 0); }
            },
            Event::ZoomChanged => if let Some(i) = tab_index(id) {
                let factor = pagetools::zoom_of(i);
                if factor.is_finite() { a.tabs[i].zoom = factor; pagetools::remember_zoom(i); }
                if i == a.active { refresh_address_layout(); }
            },
            Event::Accelerator => {
                let (mut kind, mut key) = (0i32, 0u32);
                call!(second, 3, fn(*mut i32), &mut kind); call!(second, 4, fn(*mut u32), &mut key);
                if kind == 0 || kind == 2 {
                    let ctrl = GetKeyState(0x11) < 0; let shift = GetKeyState(0x10) < 0; let alt = kind == 2;
                    let mut key_lparam=0i32;if key==0x7A{call!(second,5,fn(*mut i32),&mut key_lparam);}
                    if (key==0x7A&&!ctrl&&!alt&&key_lparam&(1<<30)!=0)||shortcut(key,ctrl,shift,alt){call!(second,8,fn(i32),1);}
                }
            }
            Event::Resource => if let Some(i) = tab_index(id) { block_if_needed(i, second); },
            Event::ExternalScheme => {
                if !security::external_scheme(id, first as Obj, second)
                    && let Some(i) = tab_index(id) { close_content(i); }
            },
            Event::CertificateError => {
                // The engine also reports pictures, scripts and frames with a bad certificate. All are cancelled; only a failure of
                // the address the tab is loading is the page's own, with the warning page and the tab's certificate mark.
                let mut uri: *mut u16 = null_mut(); call!(second, 4, fn(*mut *mut u16), &mut uri); let failed = take_string(uri);
                let page = tab_index(id).is_some_and(|i| failed.is_empty() || failed.split('#').next() == a.tabs[i].top.split('#').next());
                if page && let Some(i)=tab_index(id){a.tabs[i].certificate_error=true;}
                if page && a.permission.as_ref().is_some_and(|p|p.tab==id){permissions::finish(false);}
                let ok = security::cancel_certificate(second);
                if ok && page { cert_page::blocked(id, second); }
                security_check("certificate-cancel", ok);
                if !ok { if let Some(i) = tab_index(id) { close_content(i); } }
            },
            Event::SessionCookies => session_cookies::finished(first as i32, second),
            Event::ProcessInfos if id == taskmgr::REQUEST => { if (first as i32) >= 0 && !second.is_null() { taskmgr::collect(second); } }
            Event::ProcessInfos => { a.sampling = false; if (first as i32) >= 0 && !second.is_null() { busy_tabs(second); } }
            Event::Suspended => if let Some(i) = tab_index(id) {
                let requested=a.tabs[i].suspend_epoch.take();
                if a.tabs[i].core.is_null(){return;}
                if (first as i32)>=0 && second as usize as i32!=0{
                    if sleep::suspension_is_current(requested,a.tabs[i].epoch,can_sleep(i,std::time::Duration::ZERO)){a.tabs[i].sleeping=true;}
                    else{if let Some(core3)=webview::query_interface(a.tabs[i].core,&webview::IID_ICOREWEBVIEW2_3){call!(core3,69,fn());webview::release(core3);}}
                }
            },
        }
    }
}

fn valid_document(url: &str) -> bool {
    permissions::web_origin(url).is_some() // of any ordinary length: a page with a long address gets hiding rules, sleep and crash recovery like any other
}
// Raijin Bolt switched off counts as every site paused: one check for requests, hiding, scriptlets, popup lists and link rewrites.
fn paused(url: &str) -> bool { let a = app(); if !a.settings.value.adblock { return true; } let o = origin(url); !o.is_empty() && a.paused.iter().any(|p| p == o) }
// Pauses or resumes blocking for a tab's site in this window and reloads the page (at most 64 sites, as WPF).
unsafe fn toggle_pause(index: usize) {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get(index) else { return };
        let o = origin(&t.url).to_string();
        if !valid_document(&t.url) { return; }
        if a.paused.contains(&o) { a.paused.retain(|p| *p != o); } else if a.paused.len() < 64 { a.paused.push(o); } else { error("Resume ad blocking on another site in this window before pausing one more."); return; }
        ws_shield::paused_changed();
        if !t.core.is_null() { call!(t.core, 31, fn()); } // Reload
    }
}
// Password saving and autofill choices from the passwords dialog: saved (private windows keep them) and applied to every page.
unsafe fn apply_profile_choice(change: impl FnOnce(&mut preferences::Values)) {
    unsafe {
        let a = app();
        let mut value = a.settings.value.clone(); change(&mut value);
        if let Err(m) = a.settings.apply(value) { error(&m); return; }
        a.preferences = a.settings.value.profile; settings::saved_elsewhere();
        for i in 0..a.tabs.len() { let core = a.tabs[i].core; if !core.is_null() && profiles::configure(core, a.preferences).is_none() { close_content(i); } }
    }
}
unsafe fn resume_sleepers()->bool{unsafe{
    let mut resumed=true;
    for i in 0..app().tabs.len(){if app().tabs[i].sleeping{
        let ok=if let Some(core)=webview::query_interface(app().tabs[i].core,&webview::IID_ICOREWEBVIEW2_3){let result=call!(core,69,fn());webview::release(core);result>=0}else{false};
        if ok{app().tabs[i].sleeping=false;}else{resumed=false;}
    }}
    app().samples.clear();InvalidateRect(app().main,null(),0);resumed
}}
fn origin(url: &str) -> &str {
    let Some(at) = url.find("://") else { return ""; };
    let end = url[at + 3..].find(['/', '?', '#']).map_or(url.len(), |n| at + 3 + n);
    if end <= at + 3 { "" } else { &url[..end] }
}
unsafe fn policy_ready(index:usize){unsafe{
    ws_shield::sync(); // The first page of a window: register as soon as a profile exists (cheap when already current)
    if app().tabs[index].core.is_null(){return;}
    if app().tabs[index].registration_revision!=app().policy_revision{register_policy(index);return;}
    app().tabs[index].navigation_ready=true;
    if !app().tabs[index].started{start_tab(index);}else if let Some(url)=app().tabs[index].pending.take(){navigate(index,&url);}else{apply_cosmetics(index, true);}
}}
unsafe fn start_tab(index: usize) {
    unsafe {
        let core = app().tabs[index].core;
        if core.is_null() { return; }
        app().tabs[index].navigation_ready = true;
        app().tabs[index].started = true;
        match app().tabs[index].pending.take() {
            Some(url) => navigate(index, &url),
            None if eager_home() => { call!(core, 6, fn(*const u16), wide(&home_page()).as_ptr()); }
            None => {} // Pre-created for a new tab: it waits, hidden, for the first navigation
        }
    }
}
// `fresh`: the page needs them whatever it has (a new document, new lists). Otherwise the page only changed its own address, and they are sent
// only when the new address has other rules.
unsafe fn apply_cosmetics(index: usize, fresh: bool) {
    unsafe {
        let a = app(); let tab = &a.tabs[index];
        if !valid_document(&tab.url) || paused(&tab.url) { return; }
        if let Some(engine) = a.engine.clone() {
            // Same rule as for frames: the registered script has already run for this document, so only cosmetics are sent (about 240 KB less per navigation).
            // After a live rule reload the open document still runs the old revision: send the full text once, then remember it.
            let registered = tab.navigation_ready && tab.doc_revision == a.policy_revision;
            let last = tab.styled.filter(|s| !fresh && registered && s.0 == tab.document && tab.document != 0).map(|s| s.1);
            let Some((cosmetics, mark)) = engine.cosmetics_unless(&tab.url, last) else { return };
            app().tabs[index].styled = Some((app().tabs[index].document, mark)); let tab = &app().tabs[index];
            let script = if registered { cosmetics } else { format!("{}{}", engine.scriptlets, cosmetics) };
            call!(tab.core, 29, fn(*const u16, Obj), wide(&script).as_ptr(), null_mut());
            if !registered { app().tabs[index].doc_revision = app().policy_revision; }
        }
    }
}
const MAX_FRAMES: usize = 64;
unsafe fn attach_frame(tab: u64, args: Obj) {
    unsafe {
        if tab_index(tab).is_none() { return; }
        csp::enable_frames(tab);
        let a = app();
        let mut frame: Obj = null_mut(); call!(args, 3, fn(*mut Obj), &mut frame);
        let frame2 = webview::query_interface(frame, &webview::IID_FRAME2); webview::release(frame);
        let Some(core) = frame2 else { return; };
        let mut token = 0i64;
        // Every frame, however many, denies its own permission requests and reports its child frames: the 4-frame cap below
        // only limits the cosmetic bookkeeping, so a page cannot hide a request behind more frames. Frames past it are still
        // kept (to MAX_FRAMES) so the check for unsent input before a discard asks each of them.
        if let Some(f3) = webview::query_interface(core, &webview::IID_FRAME3) {
            let h = handler(Event::FramePermission, tab); call!(f3, 24, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); webview::release(f3);
        }
        if let Some(f7) = webview::query_interface(core, &webview::IID_FRAME7) {
            let h = handler(Event::ChildFrameCreated, tab); call!(f7, 30, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); webview::release(f7);
        }
        if a.frames.iter().filter(|f| f.tab == tab).count() >= MAX_FRAMES { webview::release(core); return; }
        let styled = a.frames.iter().filter(|f| f.tab == tab && f.styled).count() < 4;
        a.next_frame += 1; let id = a.next_frame;
        let revision = tab_index(tab).filter(|&i| a.tabs[i].navigation_ready).map_or(u64::MAX, |i| a.tabs[i].registration_revision);
        a.frames.push(Frame { id, tab, core, styled, revision });
        for (slot, ev) in [(8, Event::FrameDestroyed), (17, Event::FrameDomLoaded)] {
            if !styled && slot == 17 { continue; }
            let h = handler(ev, id); call!(core, slot, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj);
        }
    }
}
unsafe fn attach_protection(core: Obj, id: u64)->bool {
    unsafe {
        let a = app();
        if let Some(loader) = a.engine_loader.take() {
            a.engine = loader.join().ok().flatten().map(|e| Rc::new(e.0));
            if a.engine.is_none() { error("Raijin's protection could not start. Close this window and repair the application before browsing."); }
            else if let Some(e)=a.engine.as_ref(){maintenance_trace(&format!("active-rules={}",e.rules_hash));}
        }
        if a.engine.is_none() { return false; }
        dynamic::load(&a.data);
        let network_ok = attach_request_filter(core, id, Event::Resource);
        security_check("document-request-boundaries", network_ok);
        if !network_ok { return false; }
        let mut token = 0i64;
        if let Some(c2) = webview::query_interface(core, &webview::IID_CORE2) {
            let h = handler(Event::DomLoaded, id); call!(c2, 64, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); webview::release(c2);
        }
        if let Some(c4) = webview::query_interface(core, &webview::IID_CORE4) {
            let h = handler(Event::FrameCreated, id); call!(c4, 73, fn(*mut webview::Handler, *mut i64), h, &mut token); webview::release(h as Obj); webview::release(c4);
        }
        csp::attach(core, id);
        true
    }
}
#[cfg(feature = "fault-injection")] fn bisect() -> &'static str { static B: std::sync::OnceLock<String> = std::sync::OnceLock::new(); B.get_or_init(|| std::env::var("RAIJIN_BISECT").unwrap_or_default()) }
unsafe fn attach_request_filter(core: Obj, id: u64, event: Event) -> bool {
    unsafe {
        // Measurement seam (fault-injection builds): RAIJIN_BISECT=nofilter registers no request filter at all, to time the browser without the per-request callback.
        #[cfg(feature = "fault-injection")] if bisect() == "nofilter" { return true; }
        // Requests from documents and frames, and from service workers (as the WPF shell subscribes).
        let mut core22: Obj = null_mut();
        let mut network_ok=true;
        if call!(core, 0, fn(*const webview::Guid, *mut Obj), &webview::IID_ICOREWEBVIEW2_22, &mut core22) >= 0 && !core22.is_null() {
            for pattern in ["http://*/*", "https://*/*"] { network_ok &= call!(core22, 123, fn(*const u16, i32, u32), wide(pattern).as_ptr(), 0, 0x1 | 0x4)>=0; }
            webview::release(core22);
        } else {
            for pattern in ["http://*/*", "https://*/*"] { network_ok &= call!(core, 57, fn(*const u16, i32), wide(pattern).as_ptr(), 0)>=0; }
        }
        let mut token = 0i64;
        let h = handler(event, id);network_ok &= call!(core, 55, fn(*mut webview::Handler, *mut i64), h, &mut token)>=0; webview::release(h as Obj);
        network_ok
    }
}
// After Fetch activation, keep native document and worker interception while Fetch enforces document subresources.
pub unsafe fn trim_frame_request_filters(core: Obj) -> bool {
    unsafe {
        let Some(core22) = webview::query_interface(core, &webview::IID_ICOREWEBVIEW2_22) else { return false };
        let mut documents_ready = true;
        for pattern in ["http://*/*", "https://*/*"] {
            documents_ready &= call!(core22, 123, fn(*const u16, i32, u32), wide(pattern).as_ptr(), 1, 1) >= 0;
        }
        let mut trimmed = documents_ready;
        if documents_ready {
            for pattern in ["http://*/*", "https://*/*"] {
                trimmed &= call!(core22, 124, fn(*const u16, i32, u32), wide(pattern).as_ptr(), 0, 1) >= 0;
            }
        }
        webview::release(core22);
        trimmed
    }
}
pub unsafe fn restore_frame_request_filters(core: Obj) -> bool {
    unsafe {
        let Some(core22) = webview::query_interface(core, &webview::IID_ICOREWEBVIEW2_22) else { return false };
        let mut restored = true;
        for pattern in ["http://*/*", "https://*/*"] {
            restored &= call!(core22, 123, fn(*const u16, i32, u32), wide(pattern).as_ptr(), 0, 1) >= 0;
        }
        webview::release(core22);
        restored
    }
}
struct WebRequest { url: String, method: String, referer: String, initiator: Option<String>, context: i32 }
unsafe fn read_web_request(args: Obj) -> Option<WebRequest> {
    unsafe {
        let mut request: Obj = null_mut();let request_ok=call!(args, 3, fn(*mut Obj), &mut request)>=0;
        if !request_ok || request.is_null() { webview::release(request);return None; }
        let mut uri: *mut u16 = null_mut();let uri_ok=call!(request, 3, fn(*mut *mut u16), &mut uri)>=0;
        let mut method: *mut u16 = null_mut(); call!(request, 5, fn(*mut *mut u16), &mut method);
        let (url, method) = (take_string(uri), take_string(method));
        let mut referer = String::new();
        let mut context = 0i32;let context_ok=call!(args, 7, fn(*mut i32), &mut context)>=0;
        let mut headers: Obj = null_mut(); call!(request, 9, fn(*mut Obj), &mut headers);
        if !headers.is_null() {
            identity::fix_headers(headers, &url, context == 1); // Edge's identity on every request, the engine's own Google form on Google's pages
            // Global Privacy Control: every request says the user opts out of sale/sharing of their data (a legal signal in several regions; the page-side half is navigator.globalPrivacyControl in native-scriptlets.js)
            static GPC: std::sync::OnceLock<(Vec<u16>, Vec<u16>)> = std::sync::OnceLock::new();
            let (gn, gv) = GPC.get_or_init(|| (wide("Sec-GPC"), wide("1")));
            static REFERER: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new(); let rn = REFERER.get_or_init(|| wide("Referer"));
            call!(headers, 6, fn(*const u16, *const u16), gn.as_ptr(), gv.as_ptr()); // SetHeader
            let mut has = 0i32; call!(headers, 5, fn(*const u16, *mut i32), rn.as_ptr(), &mut has);
            if has != 0 { let mut v: *mut u16 = null_mut(); call!(headers, 3, fn(*const u16, *mut *mut u16), rn.as_ptr(), &mut v); referer = take_string(v); }
            webview::release(headers);
        }
        webview::release(request);
        if !uri_ok || url.is_empty() || !context_ok{return None;}
        Some(WebRequest { url, method, referer, initiator: None, context })
    }
}
// Skipped tracking hops: navigation::starting cancels the hop and queues the destination here; the message loop then navigates the tab.
const SKIP_MSG: u32 = 0x8018;
static mut SKIPS: Vec<(u64, String)> = Vec::new(); // (tab id, destination) waiting for the message loop
static mut SKIP_RATE: Vec<(u64, u64, u32)> = Vec::new(); // (tab id, window start ms, count): a cycle of hops never loops forever
// Queues the destination of a skipped hop for `tab_id`; false when that tab already skipped too many hops in a few seconds (a cycle of hops never loops).
pub unsafe fn queue_skip(tab_id: u64, dest: String) -> bool {
    unsafe {
        let now = motion::now(); let rate = &mut *(&raw mut SKIP_RATE);
        let entry = match rate.iter().position(|r| r.0 == tab_id) { Some(p) => p, None => { rate.push((tab_id, now, 0)); rate.len() - 1 } };
        if now - rate[entry].1 > 4000 { rate[entry] = (tab_id, now, 0); }
        rate[entry].2 += 1;
        if rate[entry].2 > 5 { return false; }
        (*(&raw mut SKIPS)).push((tab_id, dest)); PostMessageW(app().main, SKIP_MSG, 0, 0); true
    }
}
unsafe fn block_if_needed(index: usize, args: Obj) {
    unsafe {
        // Measurement seam (fault-injection builds): RAIJIN_BISECT=emptyfilter keeps the callback but answers nothing, to time the cost of the callback itself.
        #[cfg(feature = "fault-injection")] if bisect() == "emptyfilter" { return; }
        let id = app().tabs[index].id;
        let Some(generation) = tab_controller_generation(id) else { return; };
        #[cfg(feature = "fault-injection")] let t_start = std::time::Instant::now();
        let request = read_web_request(args);
        #[cfg(feature = "fault-injection")] let t_read = t_start.elapsed();
        let Some(index) = tab_index(id).filter(|_| tab_controller_generation(id) == Some(generation)) else { return; };
        if request.as_ref().is_some_and(|r| frame_filter::eligible(r.context, &r.referer) && frame_filter::active(id, app().tabs[index].core) && frame_filter::document_request(args)) { return; }
        let tab = &app().tabs[index];
        // Request trace (fault-injection builds, RAIJIN_TEST_REQUEST_TRACE=1): every request that reached this callback and Raijin's outcome, so a
        // test can tell "Raijin passed it" from "Raijin never saw it" (another layer, e.g. WebView2 tracking prevention, acted first).
        #[cfg(feature = "fault-injection")] let traced = request.as_ref().filter(|_| std::env::var_os("RAIJIN_TEST_REQUEST_TRACE").is_some()).map(|r| r.url.clone());
        let outcome = request.map_or(request_filter::Outcome::Failed, |request| block_request(args, request, &tab.top, &tab.http.allowed));
        #[cfg(feature = "fault-injection")] if let Some(url) = traced {
            use std::io::Write; let what = match &outcome { request_filter::Outcome::Allow => "allow", request_filter::Outcome::Blocked => "blocked", request_filter::Outcome::Served => "served", request_filter::Outcome::Failed => "failed" };
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(app().data.join("request-trace.txt")) { let _ = writeln!(f, "{id}\t{what}\t{url}"); }
        }
        // Per-request cost trace (fault-injection builds only): reading the request through COM vs deciding, appended every 500 requests.
        #[cfg(feature = "fault-injection")]
        {
            use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
            static N: AtomicU64 = AtomicU64::new(0); static READ: AtomicU64 = AtomicU64::new(0); static TOTAL: AtomicU64 = AtomicU64::new(0);
            READ.fetch_add(t_read.as_nanos() as u64, Relaxed); TOTAL.fetch_add(t_start.elapsed().as_nanos() as u64, Relaxed);
            let n = N.fetch_add(1, Relaxed) + 1;
            if n % 500 == 0 { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(app().data.join("request-timing.txt")) { let (rw, sb, blocked) = prof::snapshot(); let (rt, rn) = prof::respond_stats(); let dec = prof::decide_total(); let _ = writeln!(f, "requests={n} read_us_avg={:.1} total_us_avg={:.1} rewrite_us_avg={:.1} static_us_avg={:.1} blocked={blocked} respond_us_avg_per_block={:.1} decide_ffi_us_avg={:.1} decide_hist(<10/<20/<40/<80/<160/<320/<1000/more)={}", READ.load(Relaxed) as f64 / n as f64 / 1000.0, TOTAL.load(Relaxed) as f64 / n as f64 / 1000.0, rw as f64 / n as f64 / 1000.0, sb as f64 / n as f64 / 1000.0, rt as f64 / rn.max(1) as f64 / 1000.0, dec as f64 / n as f64 / 1000.0, prof::hist()); } }
        }
        let Some(index) = tab_index(id).filter(|_| tab_controller_generation(id) == Some(generation)) else { return; };
        let tab = &mut app().tabs[index];
        match outcome {
            request_filter::Outcome::Allow | request_filter::Outcome::Served => {}
            request_filter::Outcome::Blocked => tab.blocked = tab.blocked.saturating_add(1),
            request_filter::Outcome::Failed => request_filter::contain(request_filter::Target::Tab(id, generation), tab.core, args),
        }
    }
}

unsafe fn contain_failed_requests() {
    unsafe {
        // Stop has already been requested inside the callback; keep each request held and close its view after the delay.
        let failed = std::mem::take(&mut app().request_failures);
        if failed.is_empty() { return; }
        for pending in failed { request_filter::hold_for_close(pending); }
        SetTimer(app().main, request_filter::CLOSE_TIMER, request_filter::CLOSE_DELAY_MS, null_mut());
    }
}

unsafe fn close_contained_requests() {
    unsafe {
        KillTimer(app().main, request_filter::CLOSE_TIMER);
        let mut popup_closed = false;
        for pending in request_filter::take_closing() {
            match pending.target {
                request_filter::Target::Tab(id, generation) => {
                    if let Some(index) = tab_index(id).filter(|_| tab_controller_generation(id) == Some(generation)) {
                        app().tabs[index].protection_failed = true;
                        close_content(index);
                    }
                }
                request_filter::Target::Popup(id) => {
                    popup_closed |= owned_popup::close_failed_request(id);
                }
            }
            // Pending completes and releases its deferral after the affected view has closed.
        }
        if popup_closed && !app().test_open_file {
            error("Request protection failed. The popup was closed and a request may have reached its destination.");
        }
    }
}

unsafe fn block_request(args: Obj, request: WebRequest, top: &str, allowed: &[String]) -> request_filter::Outcome {
    use request_filter::Outcome::*;
    unsafe {
        let a = app();
        let Some(engine) = a.engine.clone() else { return Failed; };
        let env = a.env;
        let WebRequest { url, method, referer, initiator, context } = request;
        // Navigation cancellation alone is insufficient on the measured runtime.
        // Use the existing pre-network resource interception for public HTTP
        // documents too, including embedded documents. No per-subresource scan.
        if context==1 && navigation::block_document(&url,allowed){
            let ok = request_filter::respond(env, args, null_mut(), 403, "Unencrypted document blocked", "Content-Length: 0\r\nCache-Control: no-store\r\n", None);
            security_check("http-document-held", ok);
            return if ok { Allow } else { Failed };
        }
        let main = context == 1 && url == top;
        // Skip a tracking hop, second layer (navigation::starting cancels the navigation and sends the tab to the destination; cancelling alone does not
        // stop the request on the measured runtime): a top-level GET that a `$urlskip` rule shortens is answered locally and never reaches the tracker.
        // (Synthetic 302 and 204 answers were tried and hang the page, so the tab is moved by navigation::starting instead.)
        if main && method.eq_ignore_ascii_case("GET") && !paused(&url) && (engine.url_skip(&url, engine.strict_blocks(&url)).is_some() || engine.rewrite_url(&url).is_some()) {
            let ok = request_filter::respond(env, args, null_mut(), 403, "Skipped hop", "Content-Length: 0\r\nCache-Control: no-store\r\nX-Raijin-Skip: 1\r\n", None);
            security_check("urlskip-hop-held", ok);
            return if ok { Blocked } else { Failed };
        }
        // uBOL strictblock: a top-level document on the strict malware set (`$document`/`$all` rules, the URLhaus hosts) is answered locally
        // with a Raijin page and never reaches the network; no prompt and no per-site bypass here (pausing Shield for the site is the only way
        // through). Navigation-level cancel alone does not stop the request on the measured runtime, so this is the one enforcement point.
        if main && !paused(&url) && engine.strict_blocks(&url) {
            let page = permissions::web_origin(&url).map(|o| protection::malware_page(&o)).unwrap_or_default();
            let stream = memory_stream(page.as_bytes());
            let ok = stream.is_some_and(|s| { let ok = request_filter::respond(env, args, s, 403, "Malware site blocked", "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\r\n", None); webview::release(s); ok });
            security_check("malware-document-held", ok);
            return if ok { Allow } else { Failed };
        }
        // The registered scriptlet script asks for the rules of its own host with a same-origin request; it is answered here and never reaches the network (not even on a paused site).
        if !main && method.eq_ignore_ascii_case("GET") {
            if let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) {
                let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                if rest[end..].split(['?', '#']).next() == Some("/__raijin/rules") {
                    let host = rest[..end].rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_ascii_lowercase();
                    // `a=host,host` (the frame's ancestor hostnames, from location.ancestorOrigins): rules written `host>>` apply to frames below that host
                    let ancestors: Vec<String> = rest[end..].split(['?', '&']).find_map(|q| q.strip_prefix("a=")).map(|list| list.split("%2C").flat_map(|x| x.split(',')).map(|h| h.to_ascii_lowercase())
                        .filter(|h| !h.is_empty() && h.len() <= 253 && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')).take(8).collect()).unwrap_or_default();
                    let body = if paused(top) || host.is_empty() { "[]".to_string() } else { engine.scriptlet_table.rules_for_in(&host, &ancestors) };
                    return match memory_stream(body.as_bytes()) {
                        Some(stream) => { let ok = request_filter::respond(env, args, stream, 200, "OK", "Content-Type: application/json; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n", None); webview::release(stream); if ok { Served } else { Failed } }
                        None => Failed,
                    };
                }
            }
        }
        if main || paused(top) { return Allow; }
        let kind = protection::request_type(context, main);
        let source = initiator.as_deref().unwrap_or_else(|| if referer.is_empty() { top } else { referer.as_str() });
        // `$removeparam` for subresources (images, frames, scripts, media, styles, fonts, XHR and fetch): the request is answered with a redirect to the same address without the tracking parameters
        // (GET only; the rewritten address has none left, so it cannot loop). A cross-origin request must pass CORS on the redirect hop too, so the answer names the page's origin (taken from the
        // Referer, which is the origin itself for cross-origin requests) and allows credentials; without a usable origin a cross-origin request is left alone rather than risk failing it.
        #[cfg(feature = "fault-injection")] let t_rw = std::time::Instant::now();
        // One engine pass answers both "rewrite the parameters?" and "block?" for a subresource (a request without a query string needs no second look); an older engine library falls back to two calls.
        let subresource = matches!(kind, "image" | "subdocument" | "xmlhttprequest" | "script" | "media" | "stylesheet" | "font" | "other");
        #[cfg(feature = "fault-injection")] let t_dec = std::time::Instant::now();
        let decision = if subresource { engine.decide(&url, source, kind, &method) } else { None };
        #[cfg(feature = "fault-injection")] { prof::add(3, t_dec.elapsed()); }
        let (static_match, rewrite) = match decision {
            Some((blocked, clean)) => (Some(blocked), clean),
            None if subresource => (None, engine.rewrite_for_request(&url, source, kind, &method)),
            None => (None, None),
        };
        if let Some(clean) = rewrite {
            // Only a redirect response needs origins for its CORS headers.
            let origin = permissions::web_origin(source).unwrap_or_default();
            let same_origin = !origin.is_empty() && permissions::web_origin(&url).as_deref() == Some(origin.as_str());
            if same_origin || !referer.is_empty() {
                let cors = if same_origin || origin.is_empty() { String::new() } else { format!("Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Credentials: true\r\nVary: Origin\r\n") };
                let headers = format!("Location: {clean}\r\nContent-Length: 0\r\nCache-Control: no-store\r\n{cors}");
                let ok = request_filter::respond(env, args, null_mut(), 307, "Parameters removed", &headers, None);
                security_check("removeparam-request-redirected", ok);
                if ok { reqlog::push(top, &url, kind, "Parameters removed"); }
                return if ok { Blocked } else { Failed };
            }
        }
        // CNAME uncloaking (cname.rs): apply filters to the canonical URL for known same-site aliases. Unknown aliases start a background lookup.
        #[cfg(feature = "fault-injection")] { prof::add(0, t_rw.elapsed()); }
        // Per-site dynamic filtering (dynamic.rs): the most specific rule for this site and destination decides before the static filters; an allow exempts the request from them.
        let dynamic_decision = if dynamic::any() { cname::host_of(top).zip(cname::host_of(&url)).and_then(|(t, h)| dynamic::decide(&t, &h, kind)) } else { None };
        if dynamic_decision == Some(false) { return Allow; }
        #[cfg(feature = "fault-injection")] let t_sb = std::time::Instant::now();
        // Measurement seam (fault-injection builds): RAIJIN_SAMPLE_REQUESTS=1 appends the first 8,000 requests (url, page, kind, method) to request-sample.tsv for replay through the engine (raijin-adblock `replay_cost`).
        #[cfg(feature = "fault-injection")] { static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0); if std::env::var_os("RAIJIN_SAMPLE_REQUESTS").is_some() && N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 8000 { use std::io::Write; if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(app().data.join("request-sample.tsv")) { let _ = writeln!(f, "{url}	{source}	{kind}	{method}"); } } }
        // Hyperlink auditing (`<a ping>`) and beacons to another site are tracking-only requests (they report a click or page exit to a third party): blocked without needing a list entry (ADR 0073).
        // A per-site allow rule above still wins.
        let cross_site_ping = kind == "ping" && permissions::web_origin(source).is_some_and(|o| permissions::web_origin(&url).as_deref() != Some(o.as_str()));
        let static_block = dynamic_decision == Some(true) || cross_site_ping || static_match.unwrap_or_else(|| engine.blocks(&url, source, kind, &method))
            || engine.host_scoped_blocks(&url, source, kind, &method); // `$strict1p`/`$strict3p` rules (a small engine; nothing to check when the lists have none)
        #[cfg(feature = "fault-injection")] { prof::add(1, t_sb.elapsed()); }
        let cloaked = !static_block && cname::host_of(&url).zip(cname::host_of(top)).is_some_and(|(h, t)| cname::candidate(&h, &t) && !engine.cname_exempt(&h)
            && matches!(cname::lookup(&h), Some(canonical) if cname::with_host(&url, &canonical).is_some_and(|u| engine.blocks(&u, source, kind, &method))));
        #[cfg(feature = "fault-injection")] { prof::count(static_block || cloaked); }
        if !static_block && !cloaked { return Allow; }
        // A `$redirect=<resource>` rule answers the blocked request with its stand-in (a blank script, a 1x1 image, a silent clip, an ad-player stub...) so
        // players and pages waiting on it carry on; no stand-in means a failed request (a blocked frame gets an empty 403).
        let redirect = if method.eq_ignore_ascii_case("GET") && kind != "subdocument" { engine.redirect(&url, source, kind, &method) } else { None };
        if let Some((mime, body)) = redirect {
            if let Some(stream) = memory_stream(&body) {
                let headers = format!("Content-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nAccess-Control-Allow-Origin: *\r\nCross-Origin-Resource-Policy: cross-origin\r\nX-Raijin-Stub: 1\r\n", body.len());
                let ok = request_filter::respond(env, args, stream, 200, "OK", &headers, None); webview::release(stream);
                security_check("redirect-resource-served", ok);
                if ok { reqlog::push(top, &url, kind, "Replaced by a stand-in"); }
                return if ok { Blocked } else { Failed };
            }
        }
        let (status, reason, headers, content) = if kind == "subdocument" { (403, "Blocked by Raijin", "Content-Length: 0\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n", null_mut()) }
            else { (307, "Blocked by Raijin", "Location: data:,\r\nContent-Length: 0\r\nCache-Control: no-store\r\n", null_mut()) };
        let fault = if app().test_open_file && url.ends_with("/ads?client=raijin-test") { app().response_fault.take() } else { None };
        #[cfg(feature = "fault-injection")] let t_resp = std::time::Instant::now();
        let applied = request_filter::respond(env, args, content, status, reason, headers, fault);
        #[cfg(feature = "fault-injection")] { prof::add(2, t_resp.elapsed()); }
        if cloaked { security_check("cname-uncloaked-blocked", applied); }
        if applied { reqlog::push(top, &url, kind, if dynamic_decision == Some(true) { "Blocked by a site rule" } else if cloaked { "Blocked (hidden behind a CNAME)" } else { "Blocked by filter lists" }); }
        webview::release(content);
        if applied { Blocked } else { Failed }
    }
}
// An IStream over the stub bytes (SHCreateMemStream, loaded at run time like dwmapi).
unsafe fn memory_stream(bytes: &[u8]) -> Option<Obj> {
    unsafe {
        static mut CREATE: Option<unsafe extern "system" fn(*const u8, u32) -> Obj> = None;
        if (*(&raw const CREATE)).is_none() {
            let f = GetProcAddress(LoadLibraryW(wide("shlwapi.dll").as_ptr()), b"SHCreateMemStream\0".as_ptr());
            if f.is_null() { return None; }
            *(&raw mut CREATE) = Some(std::mem::transmute(f));
        }
        let stream = ((*(&raw const CREATE)).unwrap())(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() { None } else { Some(stream) }
    }
}

// The colour WebView2 paints before a page has drawn (tab switch, wake from sleep): the theme background in dark themes, so no white flash.
unsafe fn page_background(index: usize) { unsafe { let t = &app().tabs[index]; let url = if t.top.is_empty() { t.url.clone() } else { t.top.clone() }; page_background_for(index, &url); } }
// A web page that website dark mode is not darkening (a site exception, the mode off, or dark blocks over a light canvas) sits on white, as in
// other browsers: a page that paints no background of its own would otherwise show the theme colour behind its dark text. A page whose own canvas
// is dark keeps the theme colour, so it does not flash white.
pub unsafe fn page_background_for(index: usize, url: &str) {
    unsafe {
        let t = &app().tabs[index];
        let plain = t.dark == Some(false) && (!t.native_dark || t.light_canvas) && (url.starts_with("http:") || url.starts_with("https:") || url.starts_with("file:"));
        if plain { set_background(t.controller, (255, 255, 255)); } else { set_page_background(t.controller); }
    }
}
pub unsafe fn set_page_background(controller: Obj) { unsafe { set_background(controller, page_rgb()); } }
unsafe fn set_background(controller: Obj, (r, g, b): (u32, u32, u32)) {
    unsafe {
        if controller.is_null() { return; }
        if let Some(c2) = webview::query_interface(controller, &webview::IID_CONTROLLER2) {
            // COREWEBVIEW2_COLOR is the bytes A, R, G, B
            call!(c2, 27, fn(u32), 0xFF | (r << 8) | (g << 16) | (b << 24)); // put_DefaultBackgroundColor
            webview::release(c2);
        }
    }
}
pub fn page_rgb() -> (u32, u32, u32) { if theme::dark() { let c = theme::app_bg(); (c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF) } else { (255, 255, 255) } } // COLORREF 0x00BBGGRR
// A page view that is created when its tab is selected (restored, slept or unloaded tabs, often those in a space) showed one white frame
// before page_background ran. WebView2 reads this variable when a controller is created, so the view starts in the theme colour.
unsafe fn creation_background() { let (r, g, b) = page_rgb(); unsafe { std::env::set_var("WEBVIEW2_DEFAULT_BACKGROUND_COLOR", format!("FF{r:02X}{g:02X}{b:02X}")); } }
// Shows or hides a tab's page. Hidden pages ask Chromium for its low memory target and start the sleep clock; showing a
// page that went to sleep wakes it first.
unsafe fn set_visible(index: usize, visible: bool) {
    unsafe {
        let tab = &mut app().tabs[index];
        if tab.controller.is_null() { return; }
        let visible = visible && !WINDOW_CLOAKED && !WINDOW_OCCLUDED && tab.process_failure != process_failure::PageFailure::Renderer && !cert_page::blocks(tab.id);
        if visible && tab.sleeping {
            if let Some(core3) = webview::query_interface(tab.core, &webview::IID_ICOREWEBVIEW2_3) { call!(core3, 69, fn()); webview::release(core3); } // Resume
            tab.sleeping = false;
        }
        if visible { tab.hidden_since = None; } else if tab.hidden_since.is_none() { tab.hidden_since = Some(std::time::Instant::now()); }
        call!(tab.controller, 4, fn(i32), visible as i32); // put_IsVisible
        if let Some(core19) = webview::query_interface(tab.core, &webview::IID_ICOREWEBVIEW2_19) { call!(core19, 120, fn(i32), (!visible) as i32); webview::release(core19); } // MemoryUsageTargetLevel
    }
}
// WM_SIZE SIZE_MINIMIZED. A child web view is not told when its top window is minimized, so the active page kept drawing at the
// display's refresh rate (measured 2026-11-15: 180 frames/s, page still "visible"). WebView2's guidance is to hide it: Chromium
// stops painting and throttles the page, audio keeps playing. The active tab still never sleeps or is discarded (eligible() vetoes
// it), and restoring runs layout(), which shows it again.
unsafe fn minimized() {
    unsafe {
        let active = app().active;
        if active < app().tabs.len() { set_visible(active, false); }
        sync_charge_timer();
    }
}
// Windows cloaks a window that is on another virtual desktop (and in a few other cases, such as a suspended app). Like a
// minimized window, a cloaked one is not told to its child web view, so the active page kept rendering; it is hidden while
// cloaked (Chromium treats its own cloaked windows the same way) and shown again by layout() when the window is uncloaked.
static mut WINDOW_CLOAKED: bool = false;
unsafe extern "system" fn cloak_event(_hook: *mut c_void, event: u32, window: Hwnd, object: i32, _child: i32, _thread: u32, _time: u32) {
    unsafe {
        if object != 0 || (*(&raw const APP)).is_none() || window != app().main { return; } // OBJID_WINDOW of the main window only
        #[cfg(feature = "fault-injection")] if bisect() == "nocloak" { return; } // Measurement seam: the old behaviour
        let cloaked = event == 0x8017; // EVENT_OBJECT_CLOAKED (0x8018: UNCLOAKED)
        if WINDOW_CLOAKED == cloaked { return; }
        WINDOW_CLOAKED = cloaked;
        if cloaked { let active = app().active; if active < app().tabs.len() { set_visible(active, false); } sync_charge_timer(); } else { layout(); }
    }
}
// Fully covered by other windows (occlusion.rs): the active page is hidden the same way. Window events (foreground, show/hide, minimize,
// cloak, end of a move or resize, by any process) schedule one check 50 ms later; while covered the check repeats every 250 ms, so a
// covering window that shrinks or moves away is noticed quickly. Window-position changes are not followed: mouse movement alone produces
// them (up to 1,000 a second with gaming mice), which is the overhead this avoids while a game runs.
static mut WINDOW_OCCLUDED: bool = false;
const OCCLUSION_TIMER: usize = 0x0CC1;
unsafe extern "system" fn occlusion_event(_hook: *mut c_void, _event: u32, window: Hwnd, object: i32, child: i32, _thread: u32, _time: u32) {
    unsafe {
        if object != 0 || child != 0 || (*(&raw const APP)).is_none() { return; } // OBJID_WINDOW, CHILDID_SELF
        let root = GetAncestor(window, 2); if !root.is_null() && root != window { return; } // top-level windows only (a destroyed window has no ancestor)
        SetTimer(app().main, OCCLUSION_TIMER, 50, null_mut());
    }
}
unsafe fn watch_occlusion() {
    unsafe { for (min, max) in [(0x0003, 0x0003), (0x000B, 0x000B), (0x0016, 0x0017), (0x8001, 0x8003), (0x8017, 0x8018)] { SetWinEventHook(min, max, null_mut(), occlusion_event, 0, 0, 0); } } // all processes, out of context
}
unsafe fn check_occlusion() {
    unsafe {
        KillTimer(app().main, OCCLUSION_TIMER);
        let a = app();
        let mut covered = false;
        if !a.closing && !WINDOW_CLOAKED && IsIconic(a.main) == 0 {
            let r = page_rect(); let mut p = crate::win32::Point { x: r.left, y: r.top }; let mut q = crate::win32::Point { x: r.right, y: r.bottom };
            ClientToScreen(a.main, &mut p); ClientToScreen(a.main, &mut q);
            covered = occlusion::page_covered(a.main, occlusion::R { l: p.x, t: p.y, r: q.x, b: q.y });
            #[cfg(feature = "fault-injection")] if bisect() == "noocclusion" { covered = false; } // Measurement seam: the old behaviour
        }
        if covered { SetTimer(a.main, OCCLUSION_TIMER, 250, null_mut()); }
        if covered == WINDOW_OCCLUDED { return; }
        WINDOW_OCCLUDED = covered;
        // Uncovered: show the page again, unless the window is minimized or cloaked (those keep it hidden; restoring runs layout()).
        if covered { let active = a.active; if active < a.tabs.len() { set_visible(active, false); } sync_charge_timer(); } else if IsIconic(a.main) == 0 && !WINDOW_CLOAKED { layout(); }
    }
}
unsafe fn watch_cloaking() { unsafe { SetWinEventHook(0x8017, 0x8018, null_mut(), cloak_event, std::process::id(), 0, 0); } } // WINEVENT_OUTOFCONTEXT, this process only
unsafe fn can_sleep(index: usize, hidden_for: std::time::Duration) -> bool { unsafe { eligible(index, hidden_for, false) } }
// Shared vetoes for freezing and discarding; a frozen tab may still be discarded.
unsafe fn eligible(index: usize, hidden_for: std::time::Duration, allow_sleeping: bool) -> bool {
    unsafe {
        let tab = &app().tabs[index];
        if !app().settings.value.sleep_tabs || tab.controller.is_null() || tab.process_failure != process_failure::PageFailure::None || tab.awake || (tab.sleeping && !allow_sleeping) || tab.suspend_epoch.is_some() || tab.loading || tab.capture || downloads::active_for(tab.id) || (!tab.notifies.is_empty() && permissions::origin(&tab.url).as_deref()==Some(tab.notifies.as_str())) || index == app().active || app().permission.as_ref().is_some_and(|p|p.tab==tab.id) { return false; }
        if !tab.hidden_since.is_some_and(|t| t.elapsed() >= hidden_for) { return false; }
        // A pause between two tracks or messages is not the end of them (Chromium protects recently audible tabs the same way).
        if tab.quiet_since.is_some_and(|t| t.elapsed() < sleep::RECENTLY_AUDIBLE) { return false; }
        let(mut audio,mut fullscreen)=(1i32,1i32);
        let full_ok=call!(tab.core,54,fn(*mut i32),&mut fullscreen)>=0;
        let audio_ok=if let Some(core8)=webview::query_interface(tab.core,&webview::IID_ICOREWEBVIEW2_8){let ok=call!(core8,87,fn(*mut i32),&mut audio)>=0;webview::release(core8);ok}else{false};
        sleep::media_allows_sleep(tab.capture,app().permission.as_ref().is_some_and(|p|p.tab==tab.id),audio_ok.then_some(audio!=0),full_ok.then_some(fullscreen!=0))
    }
}
// A tab may be discarded when it is eligible to sleep (frozen or not), not pinned, a real web page with a controller that has
// finished loading, and its current page load has not already been found to hold unsent input.
unsafe fn discardable(index: usize, hidden_for: std::time::Duration) -> bool {
    unsafe {
        let tab = &app().tabs[index];
        !tab.pinned && !tab.internal && !tab.deferred && !tab.home && valid_document(&tab.url) && eligible(index, hidden_for, true)
    }
}
unsafe fn can_discard(index: usize, hidden_for: std::time::Duration) -> bool { unsafe { app().tabs[index].discard_probe != Some(app().tabs[index].epoch) && discardable(index, hidden_for) } }
// Every sweep: at most one tab, the longest hidden, is probed for unsent input and then discarded.
unsafe fn discard_sweep() {
    unsafe {
        let a = app();
        if (0..a.tabs.len()).all(|i| i == a.active || a.tabs[i].controller.is_null()) { return; }
        let threshold = discard::test_threshold().unwrap_or_else(|| discard::threshold(discard::under_pressure(), a.settings.value.sleep_after_minutes));
        // Tabs of a parked (collapsed) space are due sooner (discard::tab_threshold); everything else keeps the ordinary threshold.
        let candidates: Vec<(usize, std::time::Duration, std::time::Duration)> = (0..a.tabs.len()).filter(|&i| a.tabs[i].hidden_since.is_some())
            .filter_map(|i| { let own = discard::tab_threshold(threshold, kumo::hidden(a.tabs[i].space)); if can_discard(i, own) { Some((i, a.tabs[i].hidden_since?.elapsed(), own)) } else { None } }).collect();
        if let Some(i) = discard::choose_each(&candidates) { probe_discard(i); }
    }
}
unsafe fn probe_discard(index: usize) {
    unsafe {
        let tab = &mut app().tabs[index];
        tab.discard_probe = Some(tab.epoch); // One probe per page load: a page with unsent input is not asked again until it navigates
        // Unsent input inside an embedded frame (a comment box, an editor, a payment form) is invisible to the top document, even a
        // same-origin one: each tracked frame answers the same probe in its own document first; only if none holds input is the
        // top document asked. Results come back to Raijin only (never to another origin); a frame that cannot answer (gone) counts as clean.
        let (id, epoch) = (tab.id, tab.epoch);
        let frames: Vec<Obj> = app().frames.iter().filter(|f| f.tab == id).map(|f| f.core).collect();
        if frames.len() >= MAX_FRAMES { return; } // More frames than are kept: one of the others may hold input, so keep the tab
        if frames.is_empty() { probe_top(index); return; }
        FRAME_PROBES.with(|p| p.borrow_mut().insert(id, (epoch, frames.len(), false)));
        for core in frames {
            let h = handler(Event::FrameDiscardProbe, id);
            if call!(core, 19, fn(*const u16, *mut webview::Handler), wide(discard::PROBE).as_ptr(), h) < 0 { frame_discard_probed(id, -1, null_mut()); }
            webview::release(h as Obj);
        }
    }
}
thread_local! { static FRAME_PROBES: std::cell::RefCell<std::collections::HashMap<u64, (u64, usize, bool)>> = std::cell::RefCell::new(std::collections::HashMap::new()); } // tab id -> (epoch, frames still to answer, any held input)
unsafe fn probe_top(index: usize) {
    unsafe {
        let tab = &app().tabs[index];
        let h = handler(Event::DiscardProbe, tab.id);
        call!(tab.core, 29, fn(*const u16, *mut webview::Handler), wide(discard::PROBE).as_ptr(), h);
        webview::release(h as Obj);
    }
}
unsafe fn frame_discard_probed(id: u64, hr: i32, result: Obj) {
    unsafe {
        let held = hr >= 0 && !result.is_null() && {
            let p = result as *const u16; let mut n = 0; while n < 256 && *p.add(n) != 0 { n += 1; }
            discard::parse_probe(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n))).is_none_or(|(_, _, dirty)| dirty)
        };
        let done = FRAME_PROBES.with(|p| { let mut p = p.borrow_mut(); let Some(e) = p.get_mut(&id) else { return None };
            e.1 = e.1.saturating_sub(1); e.2 |= held; if e.1 > 0 { return None; } p.remove(&id) });
        let Some((epoch, _, held)) = done else { return };
        if held { return; } // discard_probe stays set: not asked again until the page navigates
        if let Some(i) = tab_index(id) && app().tabs[i].discard_probe == Some(epoch) && app().tabs[i].epoch == epoch && app().tabs[i].hidden_since.is_some() { probe_top(i); }
    }
}
// The probe came back: discard unless the page holds unsent input or the tab changed meanwhile.
unsafe fn discard_probed(id: u64, hr: i32, result: Obj) {
    unsafe {
        let Some(i) = tab_index(id) else { return };
        if hr < 0 || result.is_null() { return; }
        let p = result as *const u16; let mut n = 0; while n < 256 && *p.add(n) != 0 { n += 1; }
        let Some((x, y, dirty)) = discard::parse_probe(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n))) else { return };
        let tab = &app().tabs[i];
        if dirty || tab.discard_probe != Some(tab.epoch) || !discardable(i, std::time::Duration::ZERO) || tab.hidden_since.is_none() { return; }
        let url = tab.url.clone();
        close_content(i); // Closes the web view, remembers the address to load again
        let tab = &mut app().tabs[i];
        tab.pending = Some(url); tab.deferred = true; tab.discarded = true; tab.scroll_back = Some((x, y)); tab.hidden_since = None;
        InvalidateRect(app().main, null(), 0);
    }
}
unsafe fn try_sleep(index: usize) {
    unsafe {
        let tab = &app().tabs[index];
        if let Some(core3) = webview::query_interface(tab.core, &webview::IID_ICOREWEBVIEW2_3) {
            let id=tab.id;let epoch=tab.epoch;app().tabs[index].suspend_epoch=Some(epoch);
            let h=handler(Event::Suspended,id);let hr=call!(core3,68,fn(*mut webview::Handler),h);webview::release(h as Obj);webview::release(core3);
            if hr<0{if let Some(i)=tab_index(id){app().tabs[i].suspend_epoch=None;}}
        }
    }
}
// Every 10 s: tabs hidden for five minutes sleep; renderer CPU is sampled for the busy-tab rule.
unsafe fn sweep() {
    unsafe {
        contain_failed_requests();
        if !fault_flag("skip-failure-handler") { apply_process_failure(); } // The negative-control bypass must cover this redundant path too, or the sweep handles the failure inside the suite's window (found 2026-11-10: 6 of 15 runs)
        let _ = app().history.save(); // Every 10 s at most, only when something changed.
        save_session();
        poll_maintenance();
        if app().settings.adopt_adblock() { bolt_changed(); }
        ws_shield::sync();
        let a = app();
        if !a.settings.value.sleep_tabs{a.samples.clear();return;}
        discard_sweep();
        let a = app();
        if !(0..a.tabs.len()).any(|i| i != a.active && !a.tabs[i].sleeping && !a.tabs[i].controller.is_null()) { a.samples.clear(); return; }
        let ordinary = std::time::Duration::from_secs(a.settings.value.sleep_after_minutes as u64*60);
        for i in 0..a.tabs.len() { if can_sleep(i, discard::sleep_delay(ordinary, kumo::hidden(a.tabs[i].space))) { try_sleep(i); } } // a parked space's tabs sleep after a minute
        if a.sampling || a.env.is_null() { return; }
        if let Some(env13) = webview::query_interface(a.env, &webview::IID_ENVIRONMENT13) {
            // sampling is cleared by the completion handler; a request the runtime rejects never calls it.
            sleep::request_sampling(&mut a.sampling, || {
                let h = handler(Event::ProcessInfos, 0);
                let hr = call!(env13, 25, fn(*mut webview::Handler), h);
                webview::release(h as Obj);
                hr
            });
            webview::release(env13);
        }
    }
}
// For each renderer: its CPU since the last sample, and the tabs whose main frame it hosts. A runaway renderer's tabs sleep
// only if every one of them may (so a visible page sharing the process is never frozen).
unsafe fn busy_tabs(collection: Obj) {
    unsafe {
        let a = app();
        let now = std::time::Instant::now();
        // A tab's main-frame id is assigned once its first page loads, so it is read here rather than when the tab is created.
        for tab in a.tabs.iter_mut().filter(|t| !t.core.is_null()) {
            if let Some(core20) = webview::query_interface(tab.core, &webview::IID_ICOREWEBVIEW2_20) { call!(core20, 121, fn(*mut u32), &mut tab.frame); webview::release(core20); }
        }
        let mut count = 0u32; call!(collection, 3, fn(*mut u32), &mut count);
        let mut live = Vec::new();
        for i in 0..count {
            let mut info: Obj = null_mut(); call!(collection, 4, fn(u32, *mut Obj), i, &mut info);
            if info.is_null() { continue; }
            let mut process: Obj = null_mut(); call!(info, 3, fn(*mut Obj), &mut process);
            let (mut pid, mut kind) = (0u32, 0i32);
            if !process.is_null() { call!(process, 3, fn(*mut u32), &mut pid); call!(process, 4, fn(*mut i32), &mut kind); webview::release(process); }
            if kind == 1 { // Renderer
                live.push(pid);
                if let Some(cpu) = sleep::process_cpu(pid) {
                    if a.samples.runaway(pid, cpu, now) {
                        if let Some(frames) = frame_ids(info) {
                            let tabs: Vec<_> = a.tabs.iter().enumerate().map(|(i, t)| (t.frame, i)).collect();
                            if let Some(owners) = sleep::owners(&frames, &tabs) {
                                if owners.iter().all(|&t| can_sleep(t, sleep::BUSY_HIDDEN)) {
                                    for t in owners { try_sleep(t); }
                                    a.samples.reset(pid);
                                }
                            }
                        }
                    }
                }
            }
            webview::release(info);
        }
        a.samples.keep(&live);
    }
}
unsafe fn frame_ids(info: Obj) -> Option<Vec<u32>> {
    unsafe {
        let mut ids = Vec::new();
        let mut frames: Obj = null_mut(); call!(info, 4, fn(*mut Obj), &mut frames);
        if frames.is_null() { return None; }
        let mut it: Obj = null_mut(); call!(frames, 3, fn(*mut Obj), &mut it);
        if !it.is_null() {
            loop {
                let mut has = 0i32; call!(it, 3, fn(*mut i32), &mut has);
                if has == 0 { break; }
                let mut frame: Obj = null_mut(); call!(it, 4, fn(*mut Obj), &mut frame);
                let root = root_frame_id(frame);
                webview::release(frame);
                let Some(root) = root else { webview::release(it); webview::release(frames); return None; };
                ids.push(root);
                let mut more = 0i32; call!(it, 5, fn(*mut i32), &mut more);
                if more == 0 { break; }
            }
            webview::release(it);
        }
        webview::release(frames);
        if ids.is_empty() { None } else { Some(ids) }
    }
}

// Renderer attribution includes out-of-process iframe descendants. Retain/release
// each COM parent; decline unknown or pathological ancestry rather than sleeping
// only the recognized subset of a renderer's owners.
unsafe fn root_frame_id(frame: Obj) -> Option<u32> {
    unsafe {
        if frame.is_null() { return None; }
        webview::add_ref(frame); let mut current = frame;
        for _ in 0..128 {
            let Some(f2) = webview::query_interface(current, &webview::IID_FRAMEINFO2) else { webview::release(current); return None; };
            let mut parent: Obj = null_mut();
            let hr = call!(f2, 5, fn(*mut Obj), &mut parent);
            if hr < 0 { webview::release(parent); webview::release(f2); webview::release(current); return None; }
            if parent.is_null() {
                let mut id = 0u32; let hr = call!(f2, 6, fn(*mut u32), &mut id);
                webview::release(f2); webview::release(current);
                return if hr >= 0 && id != 0 { Some(id) } else { None };
            }
            webview::release(f2); webview::release(current); current = parent;
        }
        webview::release(current); None
    }
}

// Callers include WebView2 completion handlers, so the box is queued and shown from the main loop (see deferred_error.rs).
const ERROR_MESSAGE: u32 = 0x8030; // Not 0x8017: that is process_failure::MESSAGE (a collision once made browser/renderer failure handling unreachable)
fn error(text: &str) {
    unsafe {
        if deferred_error::push(text) && PostMessageW(app().main, ERROR_MESSAGE, 0, 0) == 0 { show_deferred_errors(); } // No window to post to: show it now
    }
}
// Owned-fixture command files are claimed by renaming them first: the rename fails while the test still has the file open for
// writing, so a half-written batch is never read, and a claimed batch can never be read and run a second time.
fn claim_commands(path:&std::path::Path)->Option<String>{
    let mut claimed=path.as_os_str().to_owned(); claimed.push(".claimed"); let claimed=std::path::PathBuf::from(claimed);
    std::fs::rename(path,&claimed).ok()?;
    let text=std::fs::metadata(&claimed).ok().filter(|m|m.len()<=4096).and_then(|_|std::fs::read_to_string(&claimed).ok());
    let _=std::fs::remove_file(&claimed); text
}
unsafe fn show_deferred_errors() { unsafe { for text in deferred_error::take() { MessageBoxW(app().main, wide(&text).as_ptr(), wide("Raijin").as_ptr(), 0x30); } } }

// Deliberate fault injection exists only in builds made with `--features fault-injection` (never the normal build): there the
// flag must also be accompanied by --test-open-file. In the normal build this is constant false and the names are not in the binary.
#[cfg(feature = "fault-injection")]
fn fault_flag(name: &str) -> bool { app().test_open_file && std::env::args().any(|x| x.strip_prefix("--test-fault=") == Some(name)) }
#[cfg(not(feature = "fault-injection"))]
#[inline(always)]
fn fault_flag(_: &str) -> bool { false }
// Pure geometry: the window rectangle brought inside a work area (size first, then position).
fn fit_rect(r: Rect, work: Rect) -> Rect {
    let w = (r.right - r.left).min(work.right - work.left).max(1); let h = (r.bottom - r.top).min(work.bottom - work.top).max(1);
    let x = r.left.clamp(work.left, (work.right - w).max(work.left)); let y = r.top.clamp(work.top, (work.bottom - h).max(work.top));
    Rect { left: x, top: y, right: x + w, bottom: y + h }
}
// The first window is created at its preferred size; on a small display or at high scaling it is brought inside the monitor's usable area.
// Owned tests only (--test-open-file --test-work-area=L,T,R,B): a simulated usable area, so small displays can be checked on any host.
static mut TEST_WORK: Option<Rect> = None;
unsafe fn work_area(h: Hwnd) -> Option<Rect> { unsafe { (*(&raw const TEST_WORK)).or_else(|| fullscreen::work_area(h)) } }
unsafe fn fit_window() {
    unsafe {
        let h = app().main; let Some(work) = work_area(h) else { return };
        let mut r = NONE; if GetWindowRect(h, &mut r) == 0 { return; }
        let f = fit_rect(r, work);
        if (f.left, f.top, f.right, f.bottom) != (r.left, r.top, r.right, r.bottom) { SetWindowPos(h, null_mut(), f.left, f.top, f.right - f.left, f.bottom - f.top, 0x14); } // SWP_NOZORDER|NOACTIVATE
    }
}
// The engine places a page's own drop-downs and tooltips from the window position it was last told.
unsafe fn window_moved() { unsafe { let a = app(); if let Some(t) = a.tabs.get(a.active) && !t.controller.is_null() { call!(t.controller, 23, fn()); } owned_popup::main_moved(); } }
unsafe fn fit_limits(h: Hwnd, w: i32, hh: i32) -> (i32, i32) {
    unsafe { work_area(h).map_or((w, hh), |a| (w.min(a.right - a.left), hh.min(a.bottom - a.top))) }
}

unsafe fn fonts(scale: f32) -> (*mut c_void, *mut c_void) {
    unsafe {
        let text = CreateFontW(-(13.0 * scale) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI Variable Text").as_ptr());
        let icons = CreateFontW(-(14.0 * scale) as i32, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, crate::ui::icon_quality(), 0, wide("Segoe Fluent Icons").as_ptr());
        (text, icons)
    }
}

unsafe fn replace_control_font(old: Obj, new: Obj) {
    type Visit = unsafe extern "system" fn(Hwnd, isize) -> i32;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(thread: u32, callback: Visit, data: isize) -> i32;
        fn EnumChildWindows(window: Hwnd, callback: Visit, data: isize) -> i32;
        fn GetWindowThreadProcessId(window: Hwnd, pid: *mut u32) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetCurrentThreadId() -> u32; }
    struct FontChange { thread: u32, old: Obj, new: Obj }
    unsafe extern "system" fn child(window: Hwnd, data: isize) -> i32 {
        unsafe {
            let change = &*(data as *const FontChange);
            if GetWindowThreadProcessId(window, null_mut()) == change.thread
                && SendMessageW(window, 0x31, 0, 0) == change.old as isize // WM_GETFONT
            { SendMessageW(window, 0x30, change.new as usize, 1); }
        }
        1
    }
    unsafe extern "system" fn top(window: Hwnd, data: isize) -> i32 {
        unsafe { EnumChildWindows(window, child, data); }
        1
    }
    unsafe {
        let change = FontChange { thread: GetCurrentThreadId(), old, new };
        EnumThreadWindows(change.thread, top, &change as *const FontChange as isize);
    }
}

unsafe extern "system" fn wnd_proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x002B if home::owns(w) => { home::draw_item(l); 1 } // WM_DRAWITEM: the new-tab page's entry buttons (Next Tech K)
            0x002B|0x002C => menu_style::message(m,l).unwrap_or_else(||DefWindowProcW(h,m,w,l)),
            0x0120 => menu_style::character(w,l as Obj).unwrap_or_else(||DefWindowProcW(h,m,w,l)),
            0x0121 => {menu_style::round_popup(w,l as Obj);DefWindowProcW(h,m,w,l)},
            0x0007=>{settings::focus_page();library::focus_page();extensions::focus_page();0}, // Focus stays on the visible native page, never its hidden web tab.
            0x0024=>{let m=l as *mut i32;if !m.is_null(){let (w,h)=fit_limits(h,px(800.0),px(560.0));*m.add(6)=w;*m.add(7)=h;}0}, // The minimum never exceeds the monitor's usable area (small displays, high scaling)
            0x0005 => { popups::close_zoom(); if (*(&raw const APP)).is_some() && !app().edit.is_null() { if w == 1 { minimized(); } else { addressbar::hide(); downloads::hide(); FROZEN_STEP = None; layout(); } } 0 } // WM_SIZE: no layout at zero-sized minimized bounds
            0x0003 => { if (*(&raw const APP)).is_some() { addressbar::hide(); downloads::hide(); print_panel::relayout(); page_prompts::relayout(); status_chip::relayout(); find_bar::relayout(); pdf_bar::relayout();engine_update::relayout(); window_moved(); } 0 } // WM_MOVE: the list is positioned under the address bar
            0x000F => { paint(h); 0 } // WM_PAINT
            0x0014 => 1,              // WM_ERASEBKGND: painted with the strip; avoids flicker
            0x0111 if w == RECOVERY_BUTTON_ID && l as Hwnd == recovery_button() => { if can_reload_crashed_page() { reload_tab(); } 0 }
            0x0111 if home::owns(w & 0xFFFF) && (w >> 16) == 0 => { home::command(w & 0xFFFF); 0 } // BN_CLICKED on one of them
            0x0135 if !recovery_button().is_null() && l as Hwnd == recovery_button() => { SetTextColor(w as Hdc, theme::text()); home::brush() as isize } // The crash card behind the Reload button (its corners were white)
            0x0133 if l as Hwnd == home::field() => { SetTextColor(w as Hdc, theme::text()); SetBkColor(w as Hdc, theme::surface()); home::brush() as isize } // The new-tab field
            0x0111 if (w & 0xFFFF) == home::FIELD_ID && matches!((w >> 16) as u16, 0x0100 | 0x0200) => { InvalidateRect(h, null(), 0); 0 } // Its focus ring
            0x0111 if (w & 0xFFFF) == 1 && l as Hwnd == app().edit && matches!((w >> 16) as u16, 0x0100 | 0x0200) => { let mut c = NONE; GetClientRect(h, &mut c); let r = address_rect(c.right); let t = Rect { left: r.left - px(2.0), top: r.top - px(2.0), right: r.right + px(2.0), bottom: r.bottom + px(2.0) }; InvalidateRect(h, &t, 0); 0 } // EN_SETFOCUS / EN_KILLFOCUS: the address bar's focus ring and search button
            0x0133 => { // WM_CTLCOLOREDIT: the address field on the input colour
                SetTextColor(w as Hdc, theme::input_text()); SetBkColor(w as Hdc, theme::input());
                theme::edit_brush() as isize
            }
            0x0200 if bookmark_bar::dragging() => { bookmark_bar::drag_to((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); 0 } // WM_MOUSEMOVE while holding a bookmarks-bar button
            0x0200 if tabs::dragging() => { tabs::drag_to((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); 0 } // WM_MOUSEMOVE while dragging a tab
            0x0200 if RESIZING => { set_sidebar_width((l & 0xFFFF) as i16 as i32, false); 0 }
            0x0200 => { frame::hover((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); 0 } // Hover on caption and toolbar buttons
            0x00A0 => { let mut p = [(l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32]; screen_to_client(h, &mut p); frame::hover(p[0], p[1]); DefWindowProcW(h, m, w, l) } // WM_NCMOUSEMOVE (maximize button)
            0x02A3 | 0x02A2 => { frame::leave(); DefWindowProcW(h, m, w, l) } // WM_MOUSELEAVE / WM_NCMOUSELEAVE
            0x0083 => frame::calc_size(w, l), // WM_NCCALCSIZE: no system caption (WPF WindowChrome)
            0x00AE | 0x00AF => 0, // WM_NCUAHDRAWCAPTION / WM_NCUAHDRAWFRAME (undocumented): sent on activate, minimize, restore, maximize and while moving; the default paints a system caption over the strip.
            0x000A | 0x000C | 0x0080 => frame::without_system_caption(h, m, w, l), // WM_ENABLE too: a modal dialog (spaces, palette...) disables the owner. // WM_SETTEXT / WM_SETICON: never repaint a system caption
            0x0085=>0, // Custom non-client visuals; keep WS_CAPTION for the Windows transition/snap contract.
            0x0086=>frame::without_system_caption(h,m,w,-1), // Change activation without painting a second system caption over the glass.
            0x007E=>{fullscreen::display_changed();DefWindowProcW(h,m,w,l)}, // Monitor configuration changed.
            0x0084 => frame::hit_test(l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)),
            0x00A1 if w == 9 => 0, // WM_NCLBUTTONDOWN on maximize: handled on release
            0x00A2 if w == 9 => { frame::toggle_maximize(); 0 }
            0x0202 => { if RESIZING { RESIZING = false; ReleaseCapture(); set_sidebar_width((l & 0xFFFF) as i16 as i32, true); } bookmark_bar::release((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); tabs::release(); 0 } // WM_LBUTTONUP (the bar first: tabs::release drops the capture, whose WM_CAPTURECHANGED cancels a held bar button)
            0x0215 => { if RESIZING { RESIZING = false; set_sidebar_width(content_left(), true); } tabs::cancel(); bookmark_bar::cancel(); 0 } // WM_CAPTURECHANGED
            0x0020 if (l & 0xFFFF) == 1 => { // WM_SETCURSOR over the client area: resize cursor on the sidebar edge
                let mut p = [0, 0]; cursor_pos(&mut p); screen_to_client(h, &mut p);
                if RESIZING || over_splitter(p[0], p[1]) { SetCursor(LoadCursorW(null_mut(), 32644)); 1 } else { DefWindowProcW(h, m, w, l) }
            }
            0x0203 => { // WM_LBUTTONDBLCLK: on the edge resets the width; elsewhere it is an ordinary click
                let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                if over_splitter(x, y) { set_sidebar_width(px(preferences::SIDEBAR_MAX as f32), true); } else { on_click(false, x, y); }
                0
            }
            0x0205 => { // WM_RBUTTONUP: tab menu
                let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
                if bookmark_bar::context(x, y) { return 0; }
                let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut client);
                let Strip { tabs: rects, heads, .. } = strip(client.right, client.bottom);
                let inside = |r: &Rect| {let r=clipped_top(*r,client.right);x >= r.left && x < r.right && y >= r.top && y < r.bottom};
                let (pane_top, view_bottom) = side_view(client.bottom);
                if !vertical() || (y >= pane_top && y < view_bottom) {
                    if let Some((i, _)) = tab_at(&rects, x, y).filter(|_| { let v = top_view(client.right); vertical() || (x >= v.left && x < v.right && y >= v.top && y < v.bottom) }) { tabs::menu(i, x, y); }
                    else if let Some(s) = heads.iter().position(inside) { kumo::menu(s, x, y); }
                }
                0
            }
            0x020A => { // WM_MOUSEWHEEL over the vertical sidebar scrolls the tabs
                let mut p = [(l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32]; screen_to_client(h, &mut p);
                if !vertical()&&{let mut r=NONE;GetClientRect(h,&mut r);let v=top_view(r.right);p[0]>=v.left&&p[0]<v.right&&p[1]>=v.top&&p[1]<v.bottom}{let d=(w>>16) as i16 as i32;glide_top(-d*px(1.0),d%120==0);0}else if vertical() && p[0] < content_left() && p[1] >= side_top() { let d = (w >> 16) as i16 as i32; tabs::wheel_by(-d * px(SIDE_ROW) * 3 / 120, d % 120 == 0); 0 } else { DefWindowProcW(h, m, w, l) }
            }
            0x0201 if over_splitter((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32) => { RESIZING = true; SetCapture(h); 0 }
            0x0201 | 0x0208 => { on_click(m == 0x0208, (l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); 0 } // LBUTTONDOWN, MBUTTONUP
            0x02E0 => { // WM_DPICHANGED
                let a = app(); a.scale = (w & 0xFFFF) as f32 / 96.0;
                let (f, i) = fonts(a.scale);
                if !f.is_null() {
                    let old = std::mem::replace(&mut a.font, f);
                    if !old.is_null() { replace_control_font(old, f); DeleteObject(old); }
                    else { SendMessageW(a.edit, 0x30, f as usize, 1); }
                }
                if !i.is_null() {
                    let old = std::mem::replace(&mut a.icons, i);
                    if !old.is_null() { DeleteObject(old); }
                }
                let r = &*(l as *const Rect); if fullscreen::active(){fullscreen::display_changed();}else{SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, 0x14);}
                0
            }
            session_cookies::CLOSE_LAST_TAB => { if let Some(i) = tab_index(w as u64) && app().tabs.len() == 1 { close_tab(i); } else { session_cookies::rearm(); } 0 }
            m if m == vsync::MESSAGE => { // One display refresh: advance whatever animates (vsync.rs)
                vsync::frame_received();
                if vsync::active(vsync::CHARGE) { charge_tick(h); }
                if vsync::active(vsync::TAB_MOTION) { // Only the tab strip moves: the title row (tabs on top) or the sidebar
                    if IsIconic(h) != 0 { vsync::want(vsync::TAB_MOTION, false); } // Nothing paints while minimized; the next paint finishes the motion
                    else if tabmotion::running() { frame::rehover(); let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c);
                        let strip = if vertical() { Rect { left: 0, top: 0, right: content_left(), bottom: c.bottom } } else { Rect { left: 0, top: 0, right: c.right, bottom: frame::title_h() } };
                        InvalidateRect(h, &strip, 0); }
                    else { vsync::want(vsync::TAB_MOTION, false); frame::rehover(); InvalidateRect(h, null(), 0); }
                }
                if vsync::active(vsync::CROSSFADE) { motion::crossfade_step(); }
                0
            }
            0x0113 => { if w == ws_shield::TIMER { KillTimer(h, w); ws_shield::sync(); return 0; } if w == ws_shield::HOLD_TIMER { KillTimer(h, w); ws_shield::release_held(); return 0; } if w == frame_filter::TIMER { frame_filter::timed_out(); return 0; } if w == CHARGE_TIMER { charge_tick(h); return 0; } if w == OCCLUSION_TIMER { check_occlusion(); return 0; } if w == session_cookies::TIMER { session_cookies::timed_out(); return 0; } if w == request_filter::CLOSE_TIMER { close_contained_requests(); return 0; } if w == session::RESTORE_TIMER { KillTimer(h, w); if !browser_failed() { app().session.finish_restore(); } return 0; } if w == startup_privacy::TIMER { startup_privacy::poll(); return 0; } if w == appupdate::TIMER { appupdate::tick(); return 0; } if w == dark::PROBE_TIMER { dark::probe_due(); return 0; } if w == extupdates::TIMER { extupdates::tick(); return 0; } if w == dark::TIMER { dark::recheck(); return 0; } if w == 5 { translator::idle(); return 0; } if w == downloads::TIMER { downloads::tick(); return 0; } if w == 2 { sweep(); } else if w==3{navigation::tick();}else { poll_open_file(); } 0 } // WM_TIMER: 2 = background tab check
            0x001A if l!=0 && String::from_utf16_lossy(std::slice::from_raw_parts(l as *const u16,(0..64).take_while(|i|*(l as *const u16).add(*i)!=0).count()))=="ImmersiveColorSet" => { dark::recheck(); DefWindowProcW(h, m, w, l) } // WM_SETTINGCHANGE: Windows light/dark
            0x001E => { dark::recheck(); 0 } // WM_TIMECHANGE: clock or time zone
            0x0218 => { if w == 0x12 || w == 7 { dark::recheck(); } 1 } // WM_POWERBROADCAST: resumed
            0x004A => external::received(l), // WM_COPYDATA: a link handed over by another Raijin process
            download_start::MESSAGE=>{download_start::choose();0},
            request_filter::MESSAGE => { contain_failed_requests(); 0 },
            ERROR_MESSAGE => { show_deferred_errors(); 0 },
            process_failure::MESSAGE => {
                if w == 0 {
                    if fault_flag("skip-failure-handler") { return 0; } // Negative control only (fault-injection builds): the handler is bypassed
                    apply_process_failure();
                } else if owned_popup::close_failed_request(l as u64) && !app().test_open_file {
                    error("A popup page crashed. Reopen the popup to try again.");
                }
                0
            },
            0x8003=>{navigation::show();0},
            native_menus::TEXT_MSG=>{native_menus::text_menu(w as Obj,l);0},
            native_menus::WINDOW_MSG=>{native_menus::window_menu(w as Obj,l);0},
            0x0313=>{native_menus::window_menu(h,l);0}, // WM_POPUPSYSTEMMENU (Shift+right-click on the taskbar button): Raijin's window menu, not Windows'
            downloads::SEEN_MSG=>{downloads::seen();0}, // the downloads panel closed: the button may hide (downloads.rs)
            SKIP_MSG=>{for (id, dest) in std::mem::take(&mut *(&raw mut SKIPS)) { if let Some(i) = tab_index(id) { navigate(i, &dest); } } 0},
            0x8005=>{palette::show(w!=0);0},
            0x8021=>{session_recovery::show();0},
            taskmgr::MESSAGE=>{taskmgr::show();0},
            website_popups::PAGE_MENU_MESSAGE=>{website_popups::show_page_menu();0}, // Raijin's page right-click menu (posted by its ContextMenuRequested handler)
            downloads::CHECK_MESSAGE=>{downloads::ask_checks();0}, // a program download's Keep/Delete question // Task manager numbers ready (from the engine's callback) // Reopen previous tabs (archived after an interrupted restore)
            0x8023=>{permission_manager::show();0}, // Site permission manager, opened from the message loop
            0x8022=>{capture::present();0}, // Screenshot result dialog, opened from the message loop (not from inside the engine's callback)
            0x8006=>{accessibility::perform(w);0},
            0x8007=>{privacydata::show(w!=0);0},
            0x8008=>{media::show();0},
            0x8009=>{translator::prepared();InvalidateRect(h,null(),0);0}, // Translation files ready or failed (worker thread)
            0x800A=>{translator::show();0},
            0x800B=>{importer::finished();0}, // Import read on a worker thread
            0x800C=>{importer::show();0},
            0x8042=>{translator::crashed();0}, // Posted, so the crashed page is closed outside its own event
            0x8041=>{page_prompts::relayout();0}, // A permission question was answered: a page prompt that waited behind it can show now
            0x800D=>{extensions::show();0},
            0x800E=>{store::downloaded();0},
            0x8013=>{let mut r=Rect{left:0,top:0,right:0,bottom:0};GetClientRect(h,&mut r);pagetools::menu(menu_rect(r.right));0},
            extensions::TOOLBAR_MESSAGE=>{if !fullscreen::active(){extensions::toolbar(toolbar_buttons()[6]);}0},
            0x8011=>{appupdate::checked();0}, // A Raijin update check finished on its worker thread
            0x8012=>{appupdate::downloaded(w);0}, // Update download progress / finished
            0x8010=>{extupdates::checked();0}, // An extension update batch finished on its worker thread
            0x800F=>{if let Some(p)=(*(&raw mut REVIEW_PATH)).take(){extensions::install(std::path::Path::new(&p),false);}0}, // Store package downloaded and verified on a worker thread // Clear data (0) or passwords (1), opened outside the command that asked // A screen reader's default action, run outside its request
            0x003D=>accessibility::get_object(w,l).unwrap_or_else(||DefWindowProcW(h,m,w,l)), // WM_GETOBJECT // Palette or tab search, opened outside the command that asked for it
            bookmark_box::MESSAGE=>{if let Some(u)=(*(&raw mut BOX_URL)).take(){if !app().bookmarks.contains(&u)&&let Some(t)=app().tabs.get(app().active).filter(|t|t.url==u).map(|t|t.title.clone()){let _=app().bookmarks.toggle(&u,&t);}bookmark_box::show(&u,w==1);}0}, // Test channel: the real bookmark box, opened outside the command loop
            0x8004=>{if w==2{kumo::edit(None,None);}else if w==0{kumo::edit(None,Some(l as u64));}else{kumo::edit(Some(l as u64),None);}0}, // The space dialog, opened outside the command that asked for it
            0x0006 if w&0xffff!=0=>{PostMessageW(h,0x8003,0,0);DefWindowProcW(h,m,w,l)},
            // Windows is shutting down, restarting or signing out: no WM_CLOSE comes. Keep tabs, history and sign-ins as a normal close
            // would; the cookie pass starts now, while the engine still runs, and WM_ENDSESSION waits briefly for it (session_cookies.rs).
            0x0011 => { // WM_QUERYENDSESSION
                let _ = save_session();
                if keep_sign_ins() && let Some(core) = app().tabs.iter().map(|t| t.core).find(|c| !c.is_null()) { session_cookies::start(core, h, session_cookies::Then::WindowsEnding); }
                1
            }
            0x0016 => { // WM_ENDSESSION
                if w != 0 {
                    appupdate::windows_ending();
                    session_cookies::finish_before_windows_ends();
                    let engine = app().browser_pid;
                    if !app().closing { DestroyWindow(h); } // The normal close path (WM_DESTROY): saves tabs and history, closes every page
                    session_cookies::wait_for_engine_exit(engine);
                } else { session_cookies::rearm(); } // shutdown canceled: a later close runs the pass again
                0
            }
            0x0010 => { // WM_CLOSE
                if app().closing || app().session_close_prompt { return 0; }
                if !downloads_allow_close() { return 0; }
                if w == session::PRESERVE_CLOSE || appupdate::restarting() { app().session.preserve_on_close(); }
                // Keep "until the browser closes" sign-ins while tabs are restored (session_cookies.rs); the pass posts WM_CLOSE again.
                if keep_sign_ins() && let Some(core) = app().tabs.iter().map(|t| t.core).find(|c| !c.is_null())
                    && session_cookies::start(core, h, session_cookies::Then::CloseWindow) { return 0; }
                if !save_session() && !app().test_open_file && !appupdate::restarting() {
                    app().session_close_prompt = true;
                    let answer = MessageBoxW(h, wide("Raijin could not save the current tabs. Any previous saved session was kept. Close anyway?").as_ptr(), wide("Raijin").as_ptr(), 0x134);
                    app().session_close_prompt = false;
                    if answer != 6 { return 0; } // IDYES
                }
                app().session_individual_close = true;
                DestroyWindow(h);
                0
            }
            0x0002 => { // WM_DESTROY
                if app().closing { return 0; }
                app().closing = true;
                engine_update::leave_profile();
                if !app().preferences.private { window_place::save(h, &app().data, fullscreen::windowed()); } // Reopen at this size and place
                ws_shield::exit();
                let _ = app().history.save();
                if !browser_failed() { app().session.finish_restore(); }
                let saved = save_session();
                app().session.close_window(saved && app().session_individual_close);
                navigation::dismiss();
                permissions::finish(false);
                owned_popup::close_toolbar();
                owned_popup::close();
                store::shutdown();
                downloads::hide();
                downloads::shutdown();
                addressbar::hide();
                settings::detach();
                library::detach();
                extensions::detach();
                reader::detach();
                translator::stop_engine();
                release_browser();
                drop(std::mem::take(&mut app().request_failures));
                drop(request_filter::take_closing());
                appupdate::on_exit({
                    let mut v = window_args(false);
                    v.push("--restore-tabs-once".into());
                    if let Some(slot) = app().session.slot() { v.push(format!("--restart-session-window={slot}")); }
                    if app().test_open_file { v.push("--test-open-file".into()); }
                    v
                });
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
unsafe fn on_click(middle: bool, x: i32, y: i32) {
    unsafe {
        let y = edge_y(y);
        if fullscreen::active(){return;}
        let a = app();
        if !middle { let mut c = NONE; GetClientRect(a.main, &mut c); if let Some(g) = search_button_rect(c.right) && x >= g.left && x < g.right && y >= g.top && y < g.bottom { addressbar::hide(); submit_address(a.edit); return; } } // the address bar's search button (while typing)
        if !middle && frame::click(x, y) { return; } // Minimize and close
        if !middle && bookmark_bar::press(x, y) { downloads::hide(); return; } // held: opens on release unless dragged
        if bookmark_bar::click(x, y, middle) { downloads::hide(); return; }
        let was_open = downloads::visible(); downloads::hide();
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        GetClientRect(a.main, &mut client);
        let dl = if sidebar() { nav_buttons(client.bottom)[2] } else { toolbar_buttons()[5] };
        if was_open && dl.left <= x && x < dl.right && dl.top <= y && y < dl.bottom { return; } // Clicking the button again closes it
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let Strip { tabs: rects, plus, heads, side } = strip(client.right, client.bottom);
        let (pane_top, view_bottom) = side_view(client.bottom);
        if !middle && vertical() && sidebar() {
            let nav = nav_buttons(client.bottom);
            if inside(&nav[0]) { library::show(true); return; }
            if inside(&nav[1]) { library::show(false); return; }
            if inside(&nav[2]) { downloads::toggle(); return; }
            if inside(&side.spaces_plus) && y >= pane_top && y < view_bottom { kumo::edit(None, None); return; }
        }
        if !middle&&!vertical()&&a.top_tab_max>0{if let Some(i)=top_scroll_buttons(client.right).iter().position(inside){glide_top(px(if i==0{-200.0}else{200.0}),true);return;}}
        if !middle && !vertical() && inside(&clipped_top(space_button(),client.right)) { kumo::edit(None, None); return; }
        if !middle && inside(&toolbar_buttons()[7]) { set_layout(|v| v.sidebar_visible = !v.sidebar_visible); return; }
        if inside(&clipped_top(plus,client.right)) && !middle && (!vertical() || y >= side_top()) { new_tab(None); return; }
        let shown = if vertical(){y >= pane_top && y < view_bottom}else{inside(&top_view(client.right))}; // Rows scrolled under the New tab bar or the bottom strip are not clickable.
        if let Some(s) = heads.iter().position(|r| inside(r)).filter(|_| shown) { if !middle { kumo::toggle(s); InvalidateRect(a.main, null(), 0); } return; }
        if let Some((i, r)) = tab_at(&rects, x, y).filter(|_| shown) {
            let pinned = a.tabs[i].pinned;
            if middle { if !pinned { hold_tab_width(); close_tab(i); } }
            else if close_hit(i, &r, x) { hold_tab_width(); close_tab(i); }
            else if (a.tabs[i].muted || a.tabs[i].playing) && { let g = audio_rect(&r, (pinned && !vertical()) || narrow_tab(&r)); x >= g.left && x < g.right && y >= g.top && y < g.bottom } { pagetools::toggle_mute(i); InvalidateRect(a.main, null(), 0); } // Click the speaker: mute or unmute without leaving the current tab
            else { select(i); tabs::press(i, &r, x, y); }
            return;
        }
        if middle { return; }
        if inside(&toolbar_buttons()[3]){popups::shield(toolbar_buttons()[3]);return;}
        if inside(&toolbar_buttons()[4]){popups::dark(toolbar_buttons()[4]);return;}
        if inside(&toolbar_buttons()[5]){downloads::toggle();return;}
        if inside(&toolbar_buttons()[6]){PostMessageW(a.main,extensions::TOOLBAR_MESSAGE,0,0);return;}
        if inside(&menu_rect(client.right)){pagetools::menu(menu_rect(client.right));return;}
        let zoom = zoom_rect(client.right);
        if inside(&zoom){popups::zoom(zoom);return;}
        if inside(&star_rect(client.right)){bookmark_star();return;}
        if inside(&reader_rect(client.right)){if web_page(){reader::request();}return;}
        if inside(&translate_rect(client.right)){if web_page(){translator::show();}return;}
        let tab = a.tabs.get(a.active).map(|t| t.core).unwrap_or(null_mut());
        if inside(&toolbar_buttons()[2]) && !a.tabs.get(a.active).is_some_and(|t| t.loading && !tab.is_null()) {
            reload_tab();
            return;
        }
        if tab.is_null() { return; }
        for (i, r) in toolbar_buttons().iter().enumerate() {
            if inside(r) {
                match i { 0 => { call!(tab, 40, fn()); } 1 => { call!(tab, 41, fn()); } 2 => { if a.tabs[a.active].loading { call!(tab, 43, fn()); } else { call!(tab, 31, fn()); } } _ => {} }
            }
        }
    }
}
// Benchmark hook only (`--test-open-file`): URLs appended to <data>\open.txt open as tabs, as the harness drives the WPF shell.
unsafe fn poll_open_file() {
    unsafe {
        let a = app();
        if a.test_open_file{
            let _=std::fs::write(a.data.join("native-download-start-state.txt"),download_start::snapshot());
            if download_start::choosing(){
                // During an owned save-dialog test, allow only observation, source closure
                // and orderly shutdown through the existing bounded fixture channel.
                let path=a.data.join(format!("native-commands-{}.txt",std::process::id()));
                if std::fs::metadata(&path).is_ok_and(|m|m.len()<=4096){if let Ok(text)=std::fs::read_to_string(&path){
                    let allowed=|t:&str|t.lines().all(|line|line=="state"||line=="exit"||line.strip_prefix("close:").is_some_and(|s|s.parse::<usize>().is_ok()));
                    if allowed(&text){if let Some(text)=claim_commands(&path).filter(|t|allowed(t)){for line in text.lines(){
                        if line=="exit"{DestroyWindow(a.main);return;}
                        if let Some(i)=line.strip_prefix("close:").and_then(|s|s.parse::<usize>().ok()){if i<a.tabs.len(){close_tab(i);}}
                    }}let _=std::fs::write(a.data.join("native-downloads-state.txt"),downloads::snapshot());}
                }}return;
            }
        }
        if !a.test_open_file || kumo::editing() || palette::open() || session_recovery::open() || permission_manager::open() || app_links::open() || privacydata::open() || media::open() || translator::dialog_open() || importer::dialog_open() || extensions::review_open() { return; } // Not while a modal dialog (space, palette) owns the window
        // Opt-in owned-fixture channel: no permission grant/focus bypass and no page bridge.
        let specific=a.data.join(format!("native-commands-{}.txt",std::process::id()));
        let commands=if specific.exists(){specific}else{a.data.join("native-commands.txt")};
        if let Ok(meta)=std::fs::metadata(&commands){if meta.len()<=4096{if let Some(text)=claim_commands(&commands){
            for line in text.lines(){
                if line=="exit"{DestroyWindow(a.main);return;}
                if line == "controller-retry" { reload_tab(); }
                if cfg!(feature = "fault-injection") && let Some(kind) = line.strip_prefix("fixture-process-failed:").and_then(|value| value.parse::<i32>().ok()) {
                    if let Some(tab) = a.tabs.get(a.active).filter(|tab| tab.request.live().is_some()) {
                        report_page_failure(tab.id, process_failure::classify(kind));
                    }
                }
                if cfg!(feature = "fault-injection") && let Some(fault) = line.strip_prefix("response-fault:") {
                    a.response_fault = match fault {
                        "create" => Some(request_filter::Fault::Create),
                        "attach" => Some(request_filter::Fault::Attach),
                        "persistent-attach" => Some(request_filter::Fault::PersistentAttach),
                        _ => None,
                    };
                }
                if cfg!(feature = "fault-injection") && let Some(fault) = line.strip_prefix("controller-fault:") {
                    a.controller_fault = match fault {
                        "immediate" => Some(controller_request::FixtureFault::Immediate),
                        "completion" => Some(controller_request::FixtureFault::Completion),
                        "null-core" => Some(controller_request::FixtureFault::NullCore),
                        "downloads" => Some(controller_request::FixtureFault::Downloads),
                        _ => None,
                    };
                }
                if let Some(text)=line.strip_prefix("fixture-error:"){error(text);} // Owned test channel: raises the real error box
                if let Some(v)=line.strip_prefix("startup-hold:"){startup_privacy::hold(v=="true");}
                if line=="privacy-page"{settings::show_privacy();}
                // Fault-injection builds only: add a store theme from a local package file (CRX verified as the store flow does, or a Firefox XPI),
                // so theme rendering can be qualified without the toolbar click. Format: theme-file:<chrome|edge|firefox>|<id>|<path>
                if cfg!(feature = "fault-injection") && let Some(spec)=line.strip_prefix("theme-file:") { let parts: Vec<&str> = spec.splitn(3, '|').collect();
                    if let [provider, id, path] = parts[..] && let Ok(bytes) = std::fs::read(path) {
                        let found = if provider == "firefox" { themes::from_package(&bytes, &format!("firefox:{id}"), "Firefox Add-ons", true) } else { crx::verify_crx(&bytes).map_err(|e| e.to_string()).and_then(|v| themes::from_package(&bytes[v.zip_at..], &format!("{provider}:{}", v.id), store::provider_name(provider), false)) };
                        let note = match found { Ok((t, image)) => match themes::save(&a.data, &t, image.as_deref()) { Ok(()) => { use_imported_theme(Some(&t.id)); format!("ok {}", t.name) } Err(e) => e }, Err(e) => e };
                        let _ = std::fs::write(a.data.join("native-theme-import.txt"), note);
                    } }
                if let Some(id)=line.strip_prefix("imported-theme:"){use_imported_theme((!id.is_empty()).then_some(id));} // Owned test channel: an added store theme, or none
                if let Some(name)=line.strip_prefix("theme:"){if let Some(i)=theme::NAMES.iter().position(|n|*n==name){a.settings.value.theme=i;apply_theme();}} // Owned test channel: switches the browser theme for visual checks (not saved)
                // Owned test channel: sample themed dialogs for visual checks (modal, answered by the test through window messages or by closing the browser).
                if line=="dialog-preview-permission"{permissions::preview();}
                if line=="dialog-preview-confirm"{MessageBoxW(a.main,wide("Delete your Raijin browsing history? Bookmarks and cookies will stay.").as_ptr(),wide("Clear history").as_ptr(),0x24);}
                if line=="dialog-preview-info"{MessageBoxW(a.main,wide("Raijin could not save the current tabs. Any previous saved session was kept. Close this window and try again, or keep browsing and Raijin will retry in a moment.").as_ptr(),wide("Raijin").as_ptr(),0x10);}
                if line=="settings"{settings::show();}
                if line=="close-settings"{settings::close();}
                if line=="new-tab"{new_tab(None);} // As Ctrl+T
                if let Some(i)=line.strip_prefix("select-tab:").and_then(|s|s.parse::<usize>().ok()){select(i);} // Owned test channel: as clicking that tab
                if line=="error-page-patch"{error_page::patch(a.active);} // Owned test channel: reruns the (idempotent) error-page rebranding on the active tab and records its answer
                if let Some(offset)=line.strip_prefix("settings-scroll:").and_then(|s|s.parse::<i32>().ok()){internal_pages::scroll_to(offset);}
                if let Some(p)=line.strip_prefix("settings-page:").and_then(|s|s.parse::<usize>().ok()){internal_pages::set_page(p);} // Owned test channel: shows one settings page
                if let Some((from,to))=line.strip_prefix("move-tab:").and_then(|s|s.split_once(',')).and_then(|(f,t)|Some((f.parse::<usize>().ok()?,t.parse::<usize>().ok()?))){if tabs::move_tab(from,to){InvalidateRect(a.main,null(),0);}}
                if let Some(delta)=line.strip_prefix("scroll-tabs:").and_then(|s|s.parse::<i32>().ok()){tabs::scroll_by(delta);let mut c=Rect{left:0,top:0,right:0,bottom:0};GetClientRect(a.main,&mut c);tab_rects(c.right,c.bottom);}
                if line=="reveal-active"{tabs::reveal(a.active);}
                if line=="focus-page"{if let Some(t)=a.tabs.get(a.active){if !t.controller.is_null(){call!(t.controller,12,fn(i32),0);}}} // MoveFocus to the page: the address field shows its unfocused (site-highlighted) look
                if line=="downloads"{downloads::show(false);}if line=="downloads-hide"{downloads::hide();}
                if line=="fullscreen"{shortcut(0x7A,false,false,false);}
                if line=="exit-fullscreen"&&fullscreen::active(){shortcut(0x1B,false,false,false);}
                if line=="downloads-keyboard"{downloads::show(true);}
                if line=="downloads-clear"{downloads::clear();}
                if let Some(w)=line.strip_prefix("sidebar-width:").and_then(|s|s.parse::<f32>().ok()){set_sidebar_width(px(w),true);}if let Some(on)=line.strip_prefix("slim-sidebar:"){let on=on=="1";set_layout(|v|v.slim_sidebar=on);}if let Some(c)=line.strip_prefix("page-dialog:"){page_prompts::command(c);let _=std::fs::write(app().data.join("native-page-dialog-state.txt"),page_prompts::snapshot());}if let Some(c)=line.strip_prefix("find-bar:"){find_bar::command(c);let _=std::fs::write(app().data.join("native-find-state.txt"),find_bar::snapshot());}if let Some(c)=line.strip_prefix("cert-page:"){cert_page::command(c);let _=std::fs::write(app().data.join("native-cert-page-state.txt"),cert_page::snapshot());}if let Some(c)=line.strip_prefix("engine-update:"){engine_update::command(c);let _=std::fs::write(app().data.join("native-engine-update-state.txt"),engine_update::snapshot());}if let Some(c)=line.strip_prefix("pdf-bar:"){pdf_bar::command(c);let _=std::fs::write(app().data.join("native-pdf-bar-state.txt"),pdf_bar::snapshot());}if line=="link-chip"{let _=std::fs::write(app().data.join("native-link-chip-state.txt"),status_chip::snapshot());}if line=="strip-tip"{let _=std::fs::write(app().data.join("native-strip-tip-state.txt"),strip_tip::snapshot());}if let Some(c)=line.strip_prefix("print-panel:"){print_panel::command(c);let _=std::fs::write(app().data.join("native-print-state.txt"),print_panel::snapshot());}
                if let Some((cmd,i))=line.split_once(':').and_then(|(c,i)|Some((c,i.parse::<usize>().ok()?))){match cmd{"download-pause"=>downloads::pause(i),"download-resume"=>downloads::resume(i),"download-cancel"=>downloads::cancel(i),"download-retry"=>downloads::retry(i),_=>()}}
                #[cfg(feature = "fault-injection")] if let Some(v)=line.strip_prefix("test-cloak:"){let set=GetProcAddress(LoadLibraryW(wide("dwmapi.dll").as_ptr()),b"DwmSetWindowAttribute\0".as_ptr());if !set.is_null(){let set:unsafe extern "system" fn(Hwnd,u32,*const i32,u32)->i32=std::mem::transmute(set);let on=(v=="1") as i32;set(a.main,13,&on,4);}} // DWMWA_CLOAK on the own window: an owned stand-in for a virtual-desktop switch
                if let Some(url)=line.strip_prefix("navigate-active:"){if valid_document(url) || url=="about:blank"{navigate(a.active,url);}}
                // Tabs opened from the page in front: page-tab:<url> as a middle-click/Open link in new tab, page-new-tab:<url> as a bookmark's Open in new tab.
                if let Some(url)=line.strip_prefix("page-tab:"){if valid_document(url) || url=="about:blank"{new_background_tab(url.to_string());}}
                if let Some(url)=line.strip_prefix("page-new-tab:"){if valid_document(url) || url=="about:blank"{new_tab_from_page(url.to_string());}}
                // Spaces: space-new:<tab>:<color>:<name>, space-move:<tab>:<space|->, space-toggle/remove/tab:<space>, space-dialog:<tab> (the real dialog, posted).
                if let Some([t,c,name])=line.strip_prefix("space-new:").and_then(|s|{let v:Vec<&str>=s.splitn(3,':').collect();<[&str;3]>::try_from(v).ok()}){if let (Some(t),Ok(c))=(t.parse::<usize>().ok().and_then(|t|a.tabs.get(t)).map(|t|t.id),c.parse::<usize>()){if let Some(id)=kumo::add(name,c){kumo::assign(t,id);}}}
                if let Some((t,s))=line.strip_prefix("space-move:").and_then(|s|s.split_once(':')){if let Some(t)=t.parse::<usize>().ok().and_then(|t|a.tabs.get(t)).map(|t|t.id){let id=s.parse::<usize>().ok().and_then(|s|a.spaces.get(s)).map_or(0,|s|s.id);kumo::assign(t,id);}}
                if let Some(t)=line.strip_prefix("space-dialog:").and_then(|t|t.parse::<usize>().ok()).and_then(|t|a.tabs.get(t)){PostMessageW(a.main,0x8004,0,t.id as isize);}
                // Page tools: the menu's own commands, and a screenshot path inside owned test data only.
                if let Some(c)=line.strip_prefix("menu-command:").and_then(|c|c.parse::<usize>().ok()){if c!=14{let links=[pagetools::recent_bookmarks(),pagetools::recent_history()];pagetools::choose(c,&links,pagetools::recently_closed().len());}}
                if let Some((x,y))=line.strip_prefix("hover-at:").and_then(|s|s.split_once(':')){if let (Ok(x),Ok(y))=(x.parse::<i32>(),y.parse::<i32>()){frame::hover_test(px(x as f32),px(y as f32));}} else if let Some((x,y))=line.strip_prefix("click-at:").and_then(|s|s.split_once(':')){if let (Ok(x),Ok(y))=(x.parse::<i32>(),y.parse::<i32>()){on_click(false,x,y);tabs::release();}} else if let Some(z)=line.strip_prefix("zoom:"){pagetools::zoom(match z{"in"=>1,"out"=>-1,_=>0});}
                if line=="reopen"{pagetools::reopen();}
                if line=="permission-manager"{PostMessageW(a.main,0x8023,0,0);}
                if line=="recover-tabs"{PostMessageW(a.main,0x8021,0,0);} // The real dialog, posted so this poll is not inside it
                if let Some(k)=line.strip_prefix("palette:"){PostMessageW(a.main,0x8005,(k=="tabs") as usize,0);}
                if cfg!(feature = "fault-injection") && let Some(k)=line.strip_prefix("clear-data:").and_then(|k|k.parse::<u32>().ok()){privacydata::clear(k);}
                if let Some(k)=line.strip_prefix("privacy-dialog:"){PostMessageW(a.main,0x8007,(k=="passwords") as usize,0);}
                if let Some(i)=line.strip_prefix("pause-site:").and_then(|i|i.parse::<usize>().ok()){toggle_pause(i);}
                if line=="reader"{reader::request();}
                if line=="menu-open"{PostMessageW(a.main,0x8013,0,0);}
                if let Some(k)=line.strip_prefix("popup:"){let b=toolbar_buttons();if k=="shield"{popups::shield(b[3]);}else if k=="dark"{popups::dark(b[4]);}else{popups::close();}}
                if let Some(i)=line.strip_prefix("popup-press:").and_then(|i|i.parse::<usize>().ok()){popups::press(i);}if let Some(d)=line.strip_prefix("test-dpi:").and_then(|s|s.parse::<u32>().ok()).filter(|d|(96..=288).contains(d)){#[cfg(feature="fault-injection")]{ui::TEST_SCALE=d as f32/96.0;}let mut r=NONE;GetWindowRect(a.main,&mut r);let f=d as f32/(a.scale*96.0);let nr=Rect{left:r.left,top:r.top,right:r.left+((r.right-r.left) as f32*f) as i32,bottom:r.top+((r.bottom-r.top) as f32*f) as i32};SendMessageW(a.main,0x02E0,(d|d<<16) as usize,&nr as *const Rect as isize);} // owned tests: the window as at another display scale
                // Website appearance: a fixture clock/Windows theme (test-only), then the real recheck message path.
                if let Some(c)=line.strip_prefix("dark-clock:"){dark::TEST_CLOCK=preferences::parse_time(c);PostMessageW(a.main,0x001E,0,0);}
                if let Some(c)=line.strip_prefix("dark-system:"){dark::TEST_SYSTEM=match c{"dark"=>Some(true),"light"=>Some(false),_=>None};}
                if let Some((from,to))=line.strip_prefix("translation-prepare:").and_then(|s|s.split_once('>')){let main=a.main as usize;translation::prepare(a.data.clone(),from.into(),to.into(),true,move||{PostMessageW(main as Hwnd,0x8009,0,0);});}
                if line=="translation-remove"{translation_models::Store::new(&a.data).remove_all();}
                if let Some((from,to))=line.strip_prefix("translate:").and_then(|s|s.split_once('>')){translator::start(from,to,true);}
                if line=="translate-original"{translator::show_original();}
                if line=="translate-stop"{translator::stop();}
                if let Some(v)=line.strip_prefix("translate-auto:"){translator::set_auto_enabled(v=="on");} // Owned test channel: the Translate dialog's switch
                if line=="translate-dialog"{PostMessageW(a.main,0x800A,0,0);}
                if cfg!(feature = "fault-injection") && let Some(b)=line.strip_prefix("import:"){importer::start_browser(b);}
                if let Some(p)=line.strip_prefix("import-html:").filter(|_|cfg!(feature = "fault-injection")).filter(|p|std::env::var("LOCALAPPDATA").is_ok_and(|l|std::path::Path::new(p).starts_with(std::path::Path::new(&l).join("RaijinDevTests")))&&!p.contains("..")){importer::start_html(Some(p.into()));}
                if line=="import-dialog"{PostMessageW(a.main,0x800C,0,0);}
                if let Some(p)=line.strip_prefix("ext-add:").filter(|_|cfg!(feature = "fault-injection")).filter(|p|std::env::var("LOCALAPPDATA").is_ok_and(|l|std::path::Path::new(p).starts_with(std::path::Path::new(&l).join("RaijinDevTests")))&&!p.contains("..")){extensions::install(std::path::Path::new(p),true);}
                if line=="ext-list"{extensions::list();}
                if line=="ext-update-check"{extupdates::check(true);}
                if cfg!(feature = "fault-injection") && line=="update-check"{appupdate::check();}
                if let Some(i)=line.strip_prefix("ext-update-review:").filter(|_|cfg!(feature = "fault-injection")).and_then(|i|i.parse::<usize>().ok()){if let Some(l)=extensions::live_at(i){extupdates::REVIEWED=true;extupdates::review(&l.id);extupdates::REVIEWED=false;}}
                if let Some(i)=line.strip_prefix("ext-update-discard:").and_then(|i|i.parse::<usize>().ok()){if let Some(l)=extensions::live_at(i){extupdates::discard(&l.id);}}
                if let Some(on)=line.strip_prefix("ext-update-auto:"){let _=extupdates::set_auto(on=="1");}
                // The real install review (no fixture approval): opened outside the command handler.
                if let Some(p)=line.strip_prefix("ext-add-review:").filter(|p|std::env::var("LOCALAPPDATA").is_ok_and(|l|std::path::Path::new(p).starts_with(std::path::Path::new(&l).join("RaijinDevTests")))&&!p.contains("..")){*(&raw mut REVIEW_PATH)=Some(p.into());PostMessageW(a.main,0x800F,0,0);}
                if let Some((id,p))=line.strip_prefix("store-install:").filter(|_|cfg!(feature = "fault-injection")).and_then(|s|s.split_once(':')){if extensions::valid_id(id)&&(p=="chrome"||p=="edge"){store::install(store::Listing{id:id.into(),provider:if p=="edge"{"edge"}else{"chrome"}},true);}}
                if line=="ext-close"{extensions::close();}
                if line=="ext-dialog"{PostMessageW(a.main,0x800D,0,0);}
                if let Some((i,on))=line.strip_prefix("ext-enable:").and_then(|s|s.split_once(':')){if let Some(l)=extensions::live_at(i.parse::<usize>().unwrap_or(usize::MAX)){extensions::set_enabled(&l.id,on=="1");}}
                if let Some(i)=line.strip_prefix("ext-remove:").and_then(|i|i.parse::<usize>().ok()){if let Some(l)=extensions::live_at(i){extensions::remove(&l.id);}}
                if let Some((i,k))=line.strip_prefix("ext-open:").and_then(|s|s.split_once(':')){if let Some(l)=extensions::live_at(i.parse::<usize>().unwrap_or(usize::MAX)){extensions::open_page(&l.id,k=="options");}}
                if let Some(id)=line.strip_prefix("ext-toolbar:"){extensions::toolbar_activate(id);}
                if let Some(v)=line.strip_prefix("motion:"){motion::force(v=="on");sync_charge_timer();}
                #[cfg(feature = "fault-injection")]
                if line == "vsync-drop-next" { vsync::test_drop_next(); }
                #[cfg(feature="fault-injection")]if line=="crash-now"{panic!("https://secret.test/ must never be recorded");}else if line=="crash-fault"{std::ptr::null_mut::<u32>().write_volatile(1);}
                #[cfg(feature="fault-injection")]if let Some(v)=line.strip_prefix("motion-clock:"){motion::hold(v.parse::<u64>().ok());} // holds the animation clock, `n` ms further on each time; anything else lets it run
                if line=="tab-places"{let mut c=NONE;GetClientRect(a.main,&mut c);let s=strip(c.right,c.bottom);let show=|r:&Rect|format!("{},{},{},{}",r.left,r.top,r.right,r.bottom);let mut out=String::new();for (t,r) in a.tabs.iter().zip(s.tabs.iter()){out+=&format!("tab={};at={};drawn={};hot={}\n",t.id,show(r),tabmotion::drawn(t.id).map_or(String::new(),|r|show(&r)),matches!(frame::hot(),Some((6|7,i)) if a.tabs.get(i).is_some_and(|x|x.id==t.id)));}let _=std::fs::write(a.data.join("native-tab-places.txt"),out);}
                if line=="motion-state"{let (n,f)=motion::stats();let _=std::fs::write(a.data.join("native-motion-state.txt"),format!("enabled={};started={n};frames={f};vsyncFrames={}\n",motion::enabled(),vsync::frames()));}
                if line=="ext-toolbar-open"{PostMessageW(a.main,extensions::TOOLBAR_MESSAGE,0,0);}
                if line=="ext-toolbar-state"{let _=std::fs::write(a.data.join("native-extension-toolbar-state.txt"),extensions::toolbar_snapshot());}
                if line=="media-scan"{media::scan(true);}
                #[cfg(feature = "fault-injection")] if line=="frame-state"{let _=std::fs::write(a.data.join("frame-state.json"),frame_filter::state_snapshot());}
                if line=="media-dialog"{PostMessageW(a.main,0x8008,0,0);}
                if let Some((c,i))=line.strip_prefix("media:").and_then(|s|s.split_once(':')).and_then(|(c,i)|Some((c,i.parse::<usize>().ok()?))){if let Some(t)=a.tabs.get(i){media::command(t.id,c);}}
                // Library pages; export/import paths inside owned test data only.
                if line=="bookmark"{toggle_bookmark();}
                // Bookmark folders: the box for the active page (posted), and the folder operations the bar and the box use.
                if line=="bookmark-box"{if let Some((u,_))=star_page(){let added=!a.bookmarks.contains(&u);*(&raw mut BOX_URL)=Some(u);PostMessageW(a.main,bookmark_box::MESSAGE,added as usize,0);}}
                if let Some((p,n))=line.strip_prefix("bookmark-folder-new:").and_then(|s|s.split_once('|')){let r=a.bookmarks.add_folder(p,n);let _=std::fs::write(a.data.join("native-bookmark-folder-result.txt"),format!("{r:?}"));bookmark_bar::changed();}
                if let Some((p,n))=line.strip_prefix("bookmark-folder-rename:").and_then(|s|s.split_once('|')){let r=a.bookmarks.rename_folder(p,n);let _=std::fs::write(a.data.join("native-bookmark-folder-result.txt"),format!("{r:?}"));bookmark_bar::changed();}
                if let Some(p)=line.strip_prefix("bookmark-folder-delete:"){let r=a.bookmarks.delete_folder(p);let _=std::fs::write(a.data.join("native-bookmark-folder-result.txt"),format!("{r:?}"));library::bookmarks_changed();bookmark_bar::changed();}
                if let Some(s)=line.strip_prefix("bookmark-set:"){let p:Vec<&str>=s.splitn(3,'|').collect();if let [u,t,f]=p[..]{let r=a.bookmarks.set(u,t,f);let _=std::fs::write(a.data.join("native-bookmark-folder-result.txt"),format!("{r:?}"));library::bookmarks_changed();bookmark_bar::changed();}}
                if let Some(k)=line.strip_prefix("library:"){if k=="downloads"{library::show_downloads();}else if k=="blocked"{library::show_blocked();}else{library::show(k=="bookmarks");}}
                if line=="downloads-full"{downloads::full_history();}
                if let Some(q)=line.strip_prefix("library-filter:"){library::set_filter(q);}
                if let Some(i)=line.strip_prefix("library-open:").and_then(|i|i.parse::<usize>().ok()){library::open(Some(library::entry_line(i)));}
                if let Some(i)=line.strip_prefix("library-remove:").and_then(|i|i.parse::<usize>().ok()){library::remove(Some(library::entry_line(i)));}
                if line=="library-clear"{library::clear_history(true);}
                let owned=|p:&str|std::env::var("LOCALAPPDATA").is_ok_and(|l|std::path::Path::new(p).starts_with(std::path::Path::new(&l).join("RaijinDevTests"))&&!p.contains(".."));
                if let Some(p)=line.strip_prefix("library-export:").filter(|p|owned(p)){library::export(Some(p.into()));}
                if let Some(p)=line.strip_prefix("library-import:").filter(|p|owned(p)){library::import(Some(p.into()));}
                if let Some(p)=line.strip_prefix("screenshot-to:"){let owned=std::env::var("LOCALAPPDATA").map(|l|std::path::Path::new(&l).join("RaijinDevTests"));if owned.is_ok_and(|o|std::path::Path::new(p).starts_with(o)&&!p.contains("..")){pagetools::screenshot(Some(p.into()));}}
                // Screenshot toolkit fixtures: `screenshot-full-to:<path>`, `screenshot-area-to:x,y,w,h:<path>` (physical pixels from the page area's corner), `screenshot-select-to:<path>` (opens the real selection overlay), `screenshot-copy:visible|full` (replaces the clipboard), `screenshot-dialog:visible|full|area:x,y,w,h` (opens the real result dialog).
                if let Some(rest)=line.strip_prefix("screenshot-full-to:").map(|p|("full",p)).or_else(||line.strip_prefix("screenshot-area-to:").map(|p|("area",p))).or_else(||line.strip_prefix("screenshot-select-to:").map(|p|("select",p))){
                    let owned=std::env::var("LOCALAPPDATA").map(|l|std::path::Path::new(&l).join("RaijinDevTests"));
                    let (kind,arg)=rest;let (rect,path)=if kind=="area"{let mut it=arg.splitn(2,':');let r=it.next().unwrap_or("");let p=it.next().unwrap_or("");let v:Vec<i32>=r.split(',').filter_map(|x|x.trim().parse().ok()).collect();(if v.len()==4{Some([v[0],v[1],v[2],v[3]])}else{None},p)}else{(None,arg)};
                    if owned.is_ok_and(|o|std::path::Path::new(path).starts_with(o)&&!path.contains("..")){match kind{"full"=>capture::request(capture::Kind::Full,None,Some(path.into()),false),"area"=>capture::request(capture::Kind::Area,rect,Some(path.into()),false),_=>capture::select(Some(path.into()))}}
                }
                if let Some(rest)=line.strip_prefix("screenshot-copy:").map(|r|(true,r)).or_else(||line.strip_prefix("screenshot-dialog:").map(|r|(false,r))){
                    let (copy,arg)=rest;let mut it=arg.splitn(2,':');let kind=it.next().unwrap_or("");let v:Vec<i32>=it.next().unwrap_or("").split(',').filter_map(|x|x.trim().parse().ok()).collect();
                    let (kind,rect)=match kind{"full"=>(capture::Kind::Full,None),"area" if v.len()==4=>(capture::Kind::Area,Some([v[0],v[1],v[2],v[3]])),_=>(capture::Kind::Visible,None)};
                    capture::request(kind,rect,None,copy);
                }
                if let Some((cmd,i))=line.split_once(':').and_then(|(c,i)|Some((c,i.parse::<usize>().ok()?))){if i<a.tabs.len(){match cmd{"mute"=>pagetools::toggle_mute(i),"awake"=>pagetools::toggle_awake(i),_=>()}}}
                if let Some(s)=line.strip_prefix("space-edit-dialog:").and_then(|s|s.parse::<usize>().ok()).and_then(|s|a.spaces.get(s)){PostMessageW(a.main,0x8004,1,s.id as isize);}
                if let Some((cmd,s))=line.split_once(':').and_then(|(c,s)|Some((c,s.parse::<usize>().ok()?))){if s<a.spaces.len(){match cmd{"space-toggle"=>kumo::toggle(s),"space-remove"=>kumo::remove(s),"space-tab"=>kumo::new_tab_in(s),"space-focus"=>kumo::focus(s),_=>()}}}
                if line=="space-all"{kumo::show_all();}
                let (command,index)=line.split_once(':').unwrap_or((line,""));
                if let Ok(i)=index.parse::<usize>(){if i<a.tabs.len(){match command{
                    "select"=>select(i),"close"=>close_tab(i),"pin"=>tabs::set_pinned(i,true),"unpin"=>tabs::set_pinned(i,false),"close-others"=>{let id=a.tabs[i].id;tabs::close_others(id);},
                    "suspend"=>{if can_sleep(i,std::time::Duration::ZERO){try_sleep(i);}},"discard"=>{if i<app().tabs.len()&&app().tabs[i].hidden_since.is_some()&&can_discard(i,std::time::Duration::ZERO){probe_discard(i);}},_=>(),
                }}}
            }
            let mut state=String::new();
            let mut client=NONE;GetClientRect(a.main,&mut client);let strip=strip(client.right,client.bottom);
            for (i,s) in app().spaces.iter().enumerate(){let h=strip.heads[i];state.push_str(&format!("space={i};id={};color={};collapsed={};tabs={};head={},{};name={}\n",s.id,kumo::COLORS[s.color].0,s.collapsed,kumo::count(s.id),h.left,h.top,s.name));}
            for i in 0..app().tabs.len(){let t=&app().tabs[i];let r=strip.tabs[i];state.push_str(&format!("tab={i};id={};space={};shown={};at={},{};pinned={};deferred={}",t.id,kumo::index(t.space).map_or("-".to_string(),|s|s.to_string()),visible(&r),r.left,r.top,t.pinned,t.deferred));state.push_str(&format!(";zoom={};muted={};playing={};awake={};blocked={};paused={};discarded={}",(pagetools::zoom_of(i)*100.0).round(),t.muted,t.playing,t.awake,t.blocked,paused(&t.url),t.discarded));state.push_str(&format!(";active={};home={};capture={};sleeping={};loading={};epoch={};navigation={};document={};eligible={};review={};httpBlocked={};httpUpgrade={};httpExceptions={}\n",i==app().active,t.home,t.capture,t.sleeping,t.loading,t.epoch,t.navigation,t.document,can_sleep(i,std::time::Duration::ZERO),app().permission.as_ref().is_some_and(|p|p.tab==t.id),t.http.blocked.is_some(),t.http.upgrade.is_some(),t.http.allowed.len()));}
            let _=std::fs::write(a.data.join("native-state.txt"),state);let _=std::fs::write(a.data.join("native-policy-state.txt"),format!("policyChars={};conversions={};registrations={};sessionWrites={};sessionSkips={}
",a.engine.as_ref().and_then(|e|e.registration.get()).map_or(0,|v|v.len()),POLICY_CONVERSIONS.load(std::sync::atomic::Ordering::Relaxed),POLICY_REGISTRATIONS.load(std::sync::atomic::Ordering::Relaxed),SESSION_BUILDS.load(std::sync::atomic::Ordering::Relaxed),SESSION_SKIPS.load(std::sync::atomic::Ordering::Relaxed)));
            let _=std::fs::write(a.data.join("native-settings-state.txt"),internal_pages::snapshot());
            let _=std::fs::write(a.data.join("native-startup-privacy-state.txt"),startup_privacy::snapshot());
            let _=std::fs::write(a.data.join("native-fullscreen-state.txt"),fullscreen::snapshot());
            let _=std::fs::write(a.data.join("native-errorpage-state.txt"),error_page::snapshot());
            let _=std::fs::write(a.data.join(format!("native-startup-privacy-{}.txt",std::process::id())),startup_privacy::snapshot());
            let _=std::fs::write(a.data.join("native-cue-state.txt"),format!("address={}\nlibrary={}\nhome={}\n",ui::cue_banner(a.edit),library::search_cue(),ui::cue_banner(home::field())));
            let _=std::fs::write(a.data.join("native-dark-state.txt"),dark::snapshot());
            let _=std::fs::write(a.data.join("native-popup-state.txt"),popups::snapshot());
            let _=std::fs::write(a.data.join("native-update-state.txt"),appupdate::snapshot());
            let _=std::fs::write(a.data.join("native-menu-style-state.txt"),menu_style::snapshot()+&native_menus::snapshot());let _=std::fs::write(a.data.join("native-identity-state.txt"),identity::snapshot());
            if !a.preferences.private{let _=std::fs::write(a.data.join("native-extupdates-state.txt"),extupdates::snapshot());}
            let _=std::fs::write(a.data.join("native-downloads-state.txt"),downloads::snapshot());
            #[cfg(feature = "fault-injection")] { let _=std::fs::write(a.data.join("native-address-timing.txt"),addressbar::timing::dump(a.history.entries.len())); }
            let _=std::fs::write(a.data.join("native-translation-state.txt"),format!("{}\nstored={};estimateDeFr={}\ntranslator={};busy={};engine={};offer={};auto={}\n",translation::describe(),translation_models::Store::new(&a.data).stored_bytes(),translation::estimate_mb("de","fr",&a.data),(*(&raw const translator::STATUS)).replace('\n',"  "),translator::busy(),translator::engine_running(),translator::offer_active(),translator::auto_enabled()));
            {let mut e=format!("status={}\n",(*(&raw const extensions::STATUS)).replace('\n'," | "));for l in (*(&raw const extensions::LIVE)).iter(){let src=extensions::load_index().into_iter().find(|r|r.id==l.id).map(|r|r.source).unwrap_or_default();e.push_str(&format!("ext={};enabled={};bundled={};source={};name={}\n",l.id,l.enabled,extensions::is_bundled(&l.id),src,l.name));}
             e.push_str(&format!("index={}\nurls={}\n",extensions::load_index().iter().filter(|r|!r.folder.starts_with("builtin-")).count(),a.tabs.iter().map(|t|t.url.clone()).collect::<Vec<_>>().join("|")));let _=std::fs::write(a.data.join("native-extensions-state.txt"),e);}
            let _=std::fs::write(a.data.join("native-import-state.txt"),format!("{}\n",(*(&raw const importer::STATUS)).replace('\n'," | ")));
            {let mut m=format!("reader={};readers={}\n",(*(&raw const reader::STATUS)).clone(),reader::count());
             for (id,_,s) in (*(&raw const media::SEEN)).iter(){if let (Some(i),Some(s))=(tab_index(*id),s){m.push_str(&format!("media={i};paused={};position={:.1};duration={:.1};seekable={};muted={}\n",s.paused,s.position,s.duration,s.seekable,a.tabs[i].muted));}}
             m.push_str(&format!("readermeta={}\n",(*(&raw const reader::META)).clone()));m.push_str(&format!("readerms={}\n",*(&raw const reader::MILLIS)));
             m.push_str(&format!("text={}\n",reader::text_of_current().replace("\r\n","\\n")));
             let _=std::fs::write(a.data.join("native-reader-media-state.txt"),m);}
            {let view=top_view(client.right);let arrows=top_scroll_buttons(client.right);let badge=frame::private_badge();let space=clipped_top(space_button(),client.right);let cap=frame::caption_buttons(client.right)[0];let rect=|r:Rect|format!("{},{},{},{}",r.left,r.top,r.right,r.bottom);let mut text=format!("private={};vertical={};offset={};max={};view={};left={};right={};space={};badge={};caption={};address={};zoom={};download={};toggle={};footer={};shield={}\n",a.preferences.private,vertical(),a.top_tab_scroll,a.top_tab_max,rect(view),rect(arrows[0]),rect(arrows[1]),rect(space),rect(badge),rect(cap),rect(address_rect(client.right)),rect(zoom_rect(client.right)),rect(toolbar_buttons()[5]),rect(toolbar_buttons()[7]),rect(nav_buttons(client.bottom)[2]),rect(toolbar_buttons()[3]));for (i,r) in strip.tabs.iter().enumerate(){text.push_str(&format!("tab={i};raw={};clip={}\n",rect(*r),rect(clipped_top(*r,client.right))));}let _=std::fs::write(a.data.join("native-chrome-state.txt"),text);}
            let _=std::fs::write(a.data.join("native-extension-page-state.txt"),extensions::page_snapshot());
            let _=std::fs::write(a.data.join("native-library-state.txt"),format!("bookmarks={};history={};starred={}\n{}",a.bookmarks.entries.len(),a.history.entries.len(),star_page().is_some_and(|(u,_)|a.bookmarks.contains(&u)),library::snapshot()));
            {let tr=pagetools::trace();let mut tools=format!("closed={};find={:?};print={:?};devtools={:?};screenshot={};controllerError={:?};clearData={};titles={}\n",pagetools::closed_count(),tr.find,tr.print,tr.devtools,tr.screenshot,tr.controller_error,(*(&raw const privacydata::LAST)).clone(),a.tabs.iter().map(|t|t.title.replace(['|',';','\n'],"")).collect::<Vec<_>>().join("|"));
             if let Some(tab) = a.tabs.get(a.active).filter(|tab| !tab.controller.is_null()) {
                 let mut bounds = NONE;
                 if call!(tab.controller, 5, fn(*mut Rect), &mut bounds) >= 0 {
                     tools.push_str(&format!("webRight={};clientRight={};border={}\n", bounds.right, client.right, if fullscreen::active() { 0 } else { px(1.0) }));
                 }
             }
             tools.push_str(&format!("browserFailure={};browserPid={}
", match a.browser_failure { process_failure::BrowserFailure::Healthy => "healthy", process_failure::BrowserFailure::Pending => "pending", process_failure::BrowserFailure::Handled => "handled" }, a.browser_pid));
             for item in pagetools::items().iter().flatten(){tools.push_str(&format!("item={};label={};enabled={};checked={}\n",item.id,item.label.split('\t').next().unwrap_or(""),item.enabled,item.checked));}
             let _=std::fs::write(a.data.join("native-tools-state.txt"),tools);}
            let v=&a.settings.value;let p=a.preferences;
            let _=std::fs::write(a.data.join("native-preferences-state.txt"),format!("private={};httpsFirst={};quietNotifications={};removeTracking={};blockedRules={};savePasswords={};autofill={};strictTracking={};onlineReputation={};verticalTabs={};contentLeft={};contentTop={};tabScroll={};restoreSession={};sessionPrimary={};theme={};sidebarWidth={};sidebarVisible={};sleepTabs={};sleepAfterMinutes={};askWhereToSave={}\n",p.private,v.https_first,v.quiet_notifications,v.remove_tracking,v.blocked.len(),p.save_passwords,p.autofill,p.strict,p.online_reputation,v.vertical_tabs,content_left(),content_top(),a.tab_scroll,v.restore_session,a.session.primary(),theme::name(),v.sidebar_width,v.sidebar_visible,v.sleep_tabs,v.sleep_after_minutes,v.ask_where_to_save));
        }}}
        let path = a.data.join("open.txt");
        if let Ok(text) = std::fs::read_to_string(&path) {
            let _ = std::fs::remove_file(&path);
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) { new_tab(Some(line.to_string())); }
        }
    }
}

fn main() {
    unsafe {
        let args: Vec<String> = std::env::args().collect();
        // Filter-list maintenance: a short-lived child of the running browser (ADR 0056), no window and no profile work.
        if args.get(1).is_some_and(|a| a == "--maintenance") { std::process::exit(filtermaint::worker_main(&args[2..])); }
        // Print preview pages: a short-lived child of the open print panel, no window and no profile (print_panel.rs).
        if args.get(1).is_some_and(|a| a == "--print-preview") { std::process::exit(print_panel::helper_main()); }
        if args.get(1).is_some_and(|a| a == "--update-self-check") { std::process::exit(appupdate::self_check()); }
        if args.get(1).is_some_and(|a| a == "--relaunch-after") { std::process::exit(engine_update::relaunch_main(&args[2..])); }
        if args.get(1).is_some_and(|a| a == "--apply-update") { std::process::exit(appupdate::apply_main(&args[1..])); }
        if args.get(1).is_some_and(|a| a == "--background-update") { std::process::exit(appupdate::background_main(&args[1..])); }
        // Uninstall from Windows' installed apps, or a setup file (this program with a signed package appended): no browser.
        if args.get(1).is_some_and(|a| a == "--uninstall") { std::process::exit(setup::uninstall_main(&args[1..])); }
        if let Some((zip, envelope)) = setup::payload() { std::process::exit(setup::install_main(zip, envelope, &args[1..])); }
        match update_swap::startup(&appupdate::program_dir()) {
            Ok(false) => {}
            Ok(true) => {
                // An update replaced the program while this launch waited: it runs the old image. Restart from the published path before opening browser data.
                let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(&args[1..]).spawn()).is_ok();
                std::process::exit(if started { 0 } else { 2 });
            }
            Err(_) => std::process::exit(2),
        }
        RESTORE_ONCE = args.iter().any(|a| a == "--restore-tabs-once");
        EAGER_HOME = args.iter().any(|a| a == "--test-open-file") && args.iter().any(|a| a == "--test-eager-home");
        // An explicit --data-dir must name an absolute folder; a malformed one is refused here, before any profile file exists (cli.rs).
        let data = match cli::data_dir(&args) {
            Ok(Some(folder)) => folder,
            Ok(None) => PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Raijin Native"),
            Err(message) => {
                if !args.iter().any(|a| a == "--test-open-file") { MessageBoxW(null_mut(), wide(message).as_ptr(), wide("Raijin").as_ptr(), 0x30); } else { eprintln!("{message}"); }
                std::process::exit(cli::INVALID_DATA_DIR);
            }
        };
        let _ = std::fs::create_dir_all(&data);
        crash_log::install(&data);
        let mut settings=match preferences::Store::load(&data,&args){Ok(v)=>v,Err(message)=>{
            if args.iter().any(|a|a=="--test-open-file"){let _=std::fs::write(data.join("preferences-error.txt"),&message);}
            else{MessageBoxW(null_mut(),wide(&message).as_ptr(),wide("Raijin — Saved preferences").as_ptr(),0x10);}
            std::process::exit(2);
        }};
        // A link or document from Windows: handed to a running window of this profile when there is one, else opened here.
        let external = match external::parse(&args) { Ok(v) => v, Err(message) => {
            if !args.iter().any(|a| a == "--test-open-file") { MessageBoxW(null_mut(), wide(&message).as_ptr(), wide("Raijin").as_ptr(), 0x30); }
            std::process::exit(2);
        } };
        if let Some(url) = &external && external::hand_over(&data, url) { std::process::exit(0); }
        // A link Raijin's own "Open link in private window" passed to this new private window (http/https only, never handed over).
        let private_link = if args.iter().any(|a| a == "--private") { args.iter().position(|a| a == "--private-link").and_then(|i| args.get(i + 1)).and_then(|u| external::normalize(u)) } else { None };
        let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf())).unwrap_or_default();
        // The rule engine compiles on a worker while the window appears; the first tab waits for it before loading anything.
        let engine_dir = dir.clone();
        let engine_data = data.clone();
        let engine_cache_write = !settings.value.profile.private;
        let loader = std::thread::spawn(move || protection::Engine::load(&engine_dir,&engine_data,None,engine_cache_write).ok().map(SendEngine));
        SetProcessDpiAwarenessContext(-4); // Per-monitor v2: crisp text at any scaling.
        if webview::CoInitializeEx(null_mut(), 2) < 0 {
            MessageBoxW(null_mut(), wide("The browser UI could not initialize Windows COM.").as_ptr(), wide("Raijin").as_ptr(), 0x10);
            std::process::exit(2);
        }
        ui::initialize(); // GDI+ startup may dispatch window messages: never initialize it from first paint.
        theme::set(settings.value.theme);
        // Fresh normal profile: the welcome comes first (test harness and private windows skip it). Its choices are saved,
        // so it appears once; a save failure is reported and the browser still opens with the chosen values in memory.
        net::LOOPBACK_TESTS.store(net::test_hooks(args.iter().any(|a| a == "--test-open-file")), std::sync::atomic::Ordering::Relaxed);
        let mut welcome_import: Option<String> = None;
        // `--test-welcome`: owned test runs may drive the real welcome (otherwise the fixture channel skips it).
        if settings.first_run() && (!args.iter().any(|a| a == "--test-open-file") || args.iter().any(|a| a == "--test-welcome")) {
            let (chosen, import) = welcome::show(settings.value.clone(), importer::found()); welcome_import = import;
            if let Err(message) = settings.apply(chosen) { MessageBoxW(null_mut(), wide(&message).as_ptr(), wide("Raijin").as_ptr(), 0x30); }
        }
        theme::set(settings.value.theme);
        if let Some(t) = themes::active(&data) { let image = t.frame_image.as_ref().map(|_| themes::folder(&data, &t.id).join("header")); theme::set_imported(Some((t, image))); } // An added store theme (themes.rs)
        theme::set_private(settings.value.profile.private);
        let preferences=settings.value.profile;
        let restart_session = args.iter().find_map(|arg| arg.strip_prefix("--restart-session-window=")).filter(|_| RESTORE_ONCE);
        let requested_session = restart_session.or_else(|| args.iter().find_map(|arg| arg.strip_prefix("--session-window=")));
        let requested_slot = requested_session.and_then(|slot| slot.parse::<u8>().ok());
        let no_session = preferences.private;
        let mut session = session::Session::open_window(&data, no_session, requested_slot, restart_session.is_some());
        if requested_session.is_some() && (requested_slot.is_none() || !session.writable()) {
            if restart_session.is_none() { return; }
            session = session::Session::open_window(&data, no_session, None, false);
        }
        if !settings.value.restore_session && !RESTORE_ONCE { let _ = session.clear_saved_tabs(); }
        *(&raw mut APP) = Some(App { closing: false, environment_failed: false, next_controller: 0, controller_fault: None, response_fault: None, request_failures: Vec::new(),
            browser_failure: process_failure::BrowserFailure::Healthy, page_failure_pending: false, browser_pid: 0, exit_observer: None,
            main: null_mut(), edit: null_mut(), env: null_mut(), tabs: Vec::new(), active: 0, next: 0, scale: 1.0, preferences,
            maintenance:maintenance::State::new(preferences.private,dir.clone(),data.clone()),policy_revision:1,permission:None,http_review:None,settings,settings_ui:None,settings_parked:Vec::new(),environment_options:null_mut(),
            font: null_mut(), icons: null_mut(), data: data.clone(), test_open_file: { let t = args.iter().any(|a| a == "--test-open-file"); net::LOOPBACK_TESTS.store(net::test_hooks(t), std::sync::atomic::Ordering::Relaxed); t }, engine: None, engine_loader: Some(loader),
            samples: sleep::Samples::default(), sampling: false, history: history::History::load((!preferences.private).then_some(data.as_path())), tab_scroll: 0, tab_scroll_max: 0, top_tab_scroll:0, top_tab_max:0, session, session_individual_close: false, session_save_failed: false, charge_timer_running: false, session_close_prompt: false, downloads_close_confirmed: false, spaces: Vec::new(), next_space: 0, bookmarks: bookmarks::Bookmarks::load(&data, preferences.private), library: None, library_parked: Vec::new(), readers: Vec::new(), paused: Vec::new(), frames: Vec::new(), next_frame: 0, website_popups: website_popups::State::default() });
        let a = app();
        let inst = GetModuleHandleW(null());
        let cls = wide("RaijinNativeShell");
        let wc = WndClassEx { size: std::mem::size_of::<WndClassEx>() as u32, style: 0xB, proc_: wnd_proc, cls: 0, wnd: 0, instance: inst, icon: LoadImageW(inst, 1, 1, GetSystemMetrics(11), GetSystemMetrics(12), 0), // The embedded Raijin icon (resource 1): taskbar, Alt+Tab, title bar
            cursor: LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: LoadImageW(inst, 1, 1, GetSystemMetrics(49), GetSystemMetrics(50), 0) };
        RegisterClassExW(&wc);
        if a.test_open_file && let Some(v) = args.iter().find_map(|x| x.strip_prefix("--test-work-area=")) {
            let n: Vec<i32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
            if let [l, t, r, b] = n[..] && r > l && b > t { *(&raw mut TEST_WORK) = Some(Rect { left: l, top: t, right: r, bottom: b }); }
        }
        a.main = CreateWindowExW(0, cls.as_ptr(), wide(&a.preferences.title("New tab")).as_ptr(), 0x02CF0000, 120, 80, 1360, 900, null_mut(), null_mut(), inst, null_mut()); // WS_OVERLAPPEDWINDOW|WS_CLIPCHILDREN
        SetWindowPos(a.main, null_mut(), 0, 0, 0, 0, 0x27); // SWP_FRAMECHANGED|NOMOVE|NOSIZE|NOZORDER: apply the frameless client area
        let start_maximized = window_place::apply(a.main, (!a.preferences.private).then_some(a.data.as_path()), work_area(a.main)); // Last size and place, or a first-start size for the display
        fit_window();
        apply_backdrop();
        a.scale = GetDpiForWindow(a.main) as f32 / 96.0;
        let (font, icons) = fonts(a.scale); a.font = font; a.icons = icons;
        // Dark, Midnight-coloured title bar so the frame matches the tab strip.
        // dwmapi is loaded at run time: the bundled MinGW linker has no import library for it.
        theme::frame(a.main);
        watch_cloaking(); watch_occlusion();
        native_menus::install(); // every menu Windows would draw itself becomes a Raijin menu (native_menus.rs)
        a.edit = CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x50010080, 0, 0, 100, 20, a.main, 1 as *mut c_void, inst, null_mut());
        SendMessageW(a.edit, 0x30, a.font as usize, 1);
        SendMessageW(a.edit, 0x1501, 1, wide(addressbar::SEARCH_CUE).as_ptr() as isize);
        ui::readable_cue(a.edit);
        home::create(a.main);
        downloads::load((!a.preferences.private).then_some(a.data.as_path()));
        let recovery = a.session.recover_interrupted();
        let restored = recovery.is_ok() && restore_session();
        match external.or(private_link) { Some(url) => new_tab(Some(url)), None if !restored => new_tab(None), None => {} } // A link opens in its own tab after the restored ones
        ShowWindow(a.main, if start_maximized { 3 } else { 1 }); // SW_SHOWMAXIMIZED / SW_SHOWNORMAL
        layout();
        if !a.test_open_file {
            match recovery {
                Ok(Some(_)) => error("Raijin stopped unexpectedly while reopening your last tabs, so it started with a new tab. Your previous tabs were kept: open the main menu and choose Reopen previous tabs to pick which ones to open."),
                Err(_) => error("Raijin could not archive the interrupted session. It opened a fresh tab and protected the previous session from being overwritten."),
                Ok(None) => {}
            }
        }
        if a.test_open_file { SetTimer(a.main, 1, 300, null_mut()); }
        SetTimer(a.main, 2, sleep::SAMPLE_MS, null_mut());
        dark::refresh_all(); // Evaluates the saved mode before the first controller exists.
        startup_privacy::initialize(&args);
        extupdates::before_engine(); extupdates::schedule(); appupdate::schedule(); // Ready extension updates replace files only before our engine starts.
        // Let the initiating window consume the updater result and apply staged
        // extensions before a restored peer can contend for the same profile.
        let slots = a.session.take_restore_slots();
        if let Ok(exe) = std::env::current_exe() {
            let mut args = window_args(false);
            if a.test_open_file { args.push("--test-open-file".into()); }
            if RESTORE_ONCE { args.push("--restore-tabs-once".into()); }
            for slot in slots {
                let _ = std::process::Command::new(&exe).args(&args).arg(format!("--session-window={slot}")).spawn();
            }
        }
        // The welcome's import choice runs now that bookmarks and history are open; the Import dialog shows progress and the result.
        if let Some(b) = welcome_import { importer::start_browser(&b); PostMessageW(a.main, 0x800C, 0, 0); }
        let loader = LoadLibraryW(dir.join("WebView2Loader.dll").to_string_lossy().encode_utf16().chain(Some(0)).collect::<Vec<u16>>().as_ptr());
        let create = GetProcAddress(loader, b"CreateCoreWebView2EnvironmentWithOptions\0".as_ptr());
        if create.is_null() { maintenance_trace("environment-loader-missing"); environment_failed(); } else {
            let create: unsafe extern "system" fn(*const u16, *const u16, Obj, *mut webview::Handler) -> Hr = std::mem::transmute(create);
            let h = handler(Event::Environment, 0);
            // Secure DNS lives in the engine's own Local State (secure_dns.rs); set it before the engine reads it.
            let engine_dir = data.join("WebView2").join("EBWebView");
            if !secure_dns::wait_for_closing_engine(&engine_dir, secure_dns::CLOSING_MS, engine_update::profile_open_elsewhere) { maintenance_trace("engine-in-use"); }
            if let Err(e) = secure_dns::apply(&engine_dir, a.settings.value.secure_dns, &a.settings.value.secure_dns_custom, a.settings.value.secure_dns_strict) { maintenance_trace(&format!("secure-dns-not-applied {e}")); }
            cname::use_secure_dns(a.settings.value.secure_dns, &a.settings.value.secure_dns_custom, a.settings.value.secure_dns_strict);
            a.environment_options=environment::options();
            let hr=create(null(), wide(&data.join("WebView2").to_string_lossy()).as_ptr(), a.environment_options, h);
            webview::release(h as Obj);
            if hr < 0 {
                maintenance_trace(&format!("environment-create-failed hr=0x{:08X}", hr as u32));
                webview::release(std::mem::replace(&mut app().environment_options, null_mut()));
                environment_failed();
            }
        }
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if find_bar::key_message(&msg){continue;}
            if print_panel::key_message(&msg){continue;}
            if page_prompts::dialog_message(&mut msg){continue;}
            if permissions::dialog_message(&mut msg){continue;}
            if navigation::dialog_message(&mut msg){continue;}
            if settings::dialog_message(&mut msg){continue;}
            if library::dialog_message(&mut msg){continue;}
            if extensions::dialog_message(&mut msg){continue;}
            if reader::dialog_message(&mut msg){continue;}
            if matches!(msg.message, 0x0102 | 0x0201 | 0x0204) && (msg.hwnd == a.edit || msg.hwnd == home::field()) { wake(a.active); } // WM_CHAR (typing, Ctrl+V), clicks
            addressbar::note_before(&msg);
            if addressbar::context_menu(&msg) { addressbar::after_message(&msg); continue; } // Raijin's own address-bar menu, with Paste and go
            if addressbar::before_key(&msg) { continue; }
            // First click into the address bar selects the whole address, as other browsers do; later clicks place the caret.
            if msg.message == 0x0201 && msg.hwnd == a.edit && GetFocus() != a.edit { SetFocus(a.edit); SendMessageW(a.edit, 0xB1, 0, -1); continue; }
            if msg.message == 0x0100 || msg.message == 0x0104 { // WM_KEYDOWN / WM_SYSKEYDOWN outside the page (address bar, strip)
                let ctrl = GetKeyState(0x11) < 0; let shift = GetKeyState(0x10) < 0; let alt = msg.message == 0x0104;
                let recovery = recovery_button();
                if !recovery.is_null() && IsWindowVisible(recovery) != 0 && !ctrl && !alt {
                    if msg.wparam == 0x09 && matches!(msg.hwnd, h if h == a.main || h == a.edit || h == recovery) {
                        SetFocus(if msg.hwnd == recovery && !fullscreen::active() { a.edit } else { recovery });
                        continue;
                    }
                    if msg.hwnd == recovery && msg.wparam == 0x0D { SendMessageW(recovery, 0x00F5, 0, 0); continue; }
                }
                if msg.wparam == 0x09 && !ctrl && !alt && home::keyboard_owner(msg.hwnd) { home::tab_focus(msg.hwnd, shift); continue; }
                if msg.wparam == 0x0D && !ctrl && msg.hwnd != home::field() && home::keyboard_owner(msg.hwnd) { SendMessageW(msg.hwnd, 0x00F5, 0, 0); continue; } // Enter on a focused entry opens it (BM_CLICK) // Tab / Shift+Tab: search field and the page's entries (Next Tech K)
                if (msg.hwnd == a.edit || msg.hwnd == home::field()) && msg.wparam == 0x0D && !ctrl {
                    submit_address(msg.hwnd);
                    continue;
                }
                if msg.wparam==0x7A&&!ctrl&&!alt&&msg.lparam&(1<<30)!=0{continue;} // Holding F11 must not repeatedly enter/exit fullscreen.
                if (ctrl || alt || matches!(msg.wparam,0x74|0x7A|0x7B) || (msg.wparam==0x1B&&(fullscreen::active()||shift))) && shortcut(msg.wparam as u32, ctrl, shift, alt) { continue; }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
            addressbar::after_message(&msg);
        }
        // Keep the closing gate alive because COM teardown can dispatch pending calls.
        app().maintenance.stop();
        webview::CoUninitialize();
        exit_trace();
    }
}

#[cfg(test)]
mod frame_ancestry_tests {
    use super::*;
    use std::cell::Cell;
    #[test]fn capture_survives_canceled_navigation_and_ignores_stale_content(){
        let mut tab=Tab::new(1,None);tab.navigation_started(10);tab.content_loading(10,false);tab.capture=true;
        tab.navigation_started(11); // A blocked/stopped navigation never commits replacement content.
        assert!(tab.capture);assert_ne!(tab.navigation,tab.document);
        tab.content_loading(10,false);assert!(tab.capture); // A late old notification cannot release it.
        tab.content_loading(11,false);assert!(!tab.capture);assert_eq!(tab.document,11);
        tab.capture=true;tab.navigation_started(12);tab.content_loading(12,true);
        assert!(!tab.capture);assert_eq!(tab.document,0); // Error replacement cannot prompt for permissions.
    }
    #[repr(C)] struct Mock { vtbl: *const *const c_void, refs: Cell<u32>, parent: Obj, id: u32 }
    unsafe extern "system" fn query(this: Obj, _: *const webview::Guid, out: *mut Obj) -> Hr {
        unsafe { *out = this; add(this); } 0
    }
    unsafe extern "system" fn add(this: Obj) -> u32 { unsafe { let m = &*(this as *const Mock); let n = m.refs.get() + 1; m.refs.set(n); n } }
    unsafe extern "system" fn release(this: Obj) -> u32 { unsafe { let m = &*(this as *const Mock); let n = m.refs.get() - 1; m.refs.set(n); n } }
    unsafe extern "system" fn unused(_: Obj, _: Obj) -> Hr { -1 }
    unsafe extern "system" fn parent(this: Obj, out: *mut Obj) -> Hr {
        unsafe { let m = &*(this as *const Mock); *out = m.parent; if !m.parent.is_null() { add(m.parent); } } 0
    }
    unsafe extern "system" fn id(this: Obj, out: *mut u32) -> Hr { unsafe { *out = (*(this as *const Mock)).id; } 0 }
    #[test] fn iframe_ancestry_resolves_root_and_balances_com_references() {
        let vtbl = [query as *const c_void, add as *const c_void, release as *const c_void, unused as *const c_void, unused as *const c_void, parent as *const c_void, id as *const c_void];
        let mut root = Mock { vtbl: vtbl.as_ptr(), refs: Cell::new(1), parent: null_mut(), id: 42 };
        let mut child = Mock { vtbl: vtbl.as_ptr(), refs: Cell::new(1), parent: &mut root as *mut Mock as Obj, id: 7 };
        let child_ptr = &mut child as *mut Mock as Obj;
        assert_eq!(unsafe { root_frame_id(child_ptr) }, Some(42));
        assert_eq!((root.refs.get(), child.refs.get()), (1, 1));
        child.parent = child_ptr;
        assert_eq!(unsafe { root_frame_id(child_ptr) }, None);
        assert_eq!(child.refs.get(), 1);
        assert_eq!(unsafe { root_frame_id(null_mut()) }, None);
    }
}

#[cfg(test)]
mod window_fit_tests {
    use super::*;
    fn r(l: i32, t: i32, rr: i32, b: i32) -> Rect { Rect { left: l, top: t, right: rr, bottom: b } }
    fn t(x: Rect) -> (i32, i32, i32, i32) { (x.left, x.top, x.right, x.bottom) }
    #[test] fn window_is_brought_inside_the_work_area() {
        let work = r(0, 0, 1024, 728); // 1024x768 minus the taskbar
        assert_eq!(t(fit_rect(r(120, 80, 1480, 980), work)), (0, 0, 1024, 728)); // larger than the screen: shrunk, moved to the corner
        assert_eq!(t(fit_rect(r(120, 80, 920, 580), work)), (120, 80, 920, 580)); // already inside: unchanged
        assert_eq!(t(fit_rect(r(900, 600, 1300, 900), work)), (624, 428, 1024, 728)); // hanging off the corner: moved in, size kept
        let second = r(1920, 0, 3840, 1040); // a second monitor to the right
        assert_eq!(t(fit_rect(r(1800, 80, 3160, 980), second)), (1920, 80, 3280, 980)); // left edge pulled onto the monitor
    }
    #[test] fn address_text_is_an_address_a_host_or_a_search() {
        let q = "https://search.test/?q=";
        assert_eq!(resolve_input("https://a.test/x y", q), "https://a.test/x y");
        assert_eq!(resolve_input("HTTP://A.test", q), "HTTP://A.test");
        assert_eq!(resolve_input("about:blank", q), "about:blank");
        assert_eq!(resolve_input("example.com/path", q), "https://example.com/path");
        assert_eq!(resolve_input("localhost:3000/a", q), "http://localhost:3000/a");
        assert_eq!(resolve_input("localhost/", q), "http://localhost/");
        for (typed, url) in [("192.168.1.1", "http://192.168.1.1"), ("10.0.0.1:8080/admin", "http://10.0.0.1:8080/admin"), ("127.0.0.1", "http://127.0.0.1"), ("8.8.8.8", "https://8.8.8.8"), ("someone@mail.test", "https://search.test/?q=someone%40mail.test"), ("a.test/@name", "https://a.test/@name")] { assert_eq!(resolve_input(typed, q), url); }
        assert_eq!(resolve_input("localhost", q), "https://search.test/?q=localhost");
        assert_eq!(resolve_input("localhost:abc", q), "https://search.test/?q=localhost%3Aabc");
        assert_eq!(resolve_input("rust lifetimes", q), "https://search.test/?q=rust+lifetimes");
        assert_eq!(resolve_input("yt rust lifetimes", q), "https://www.youtube.com/results?search_query=rust+lifetimes");
        assert_eq!(resolve_input("youtube rust", q), "https://search.test/?q=youtube+rust");
        assert_eq!(resolve_input("why does https://a.test break", q), "https://search.test/?q=why+does+https%3A%2F%2Fa.test+break"); // a link inside a question is still a search
        assert_eq!(resolve_input("://nothing", q), "https://search.test/?q=%3A%2F%2Fnothing");
        assert_eq!(resolve_input("1http://x", q), "https://search.test/?q=1http%3A%2F%2Fx");
        assert_eq!(resolve_input("javascript:alert(1)", q), "https://search.test/?q=javascript%3Aalert%281%29"); // never run as an address
    }
    #[test] fn custom_window_message_ids_are_unique() {
        let mut ids = [ERROR_MESSAGE, process_failure::MESSAGE, request_filter::MESSAGE, download_start::MESSAGE, 0x8021, 0x8022, 0x8023];
        ids.sort(); for w in ids.windows(2) { assert_ne!(w[0], w[1], "two handlers share window message {:#X}", w[0]); }
    }
    #[test] fn degenerate_work_area_never_panics() {
        let _ = fit_rect(r(0, 0, 100, 100), r(0, 0, 0, 0)); let _ = fit_rect(r(0, 0, 0, 0), r(5, 5, 5, 5));
    }
}
