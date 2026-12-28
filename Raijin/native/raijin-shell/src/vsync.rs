//! Animation frames at the display's refresh rate (owner, 2026-11-16: match Edge/Brave, which draw at the monitor's rate; 180 Hz here).
//! Windows timers cannot fire faster than one system tick (15.6 ms, about 64 a second), so the main window's animations (tab motion,
//! the loading line, the layout crossfade) are driven by the compositor instead: a helper thread waits for each composition with
//! DwmFlush and posts one frame message to the window. The thread sleeps whenever nothing animates, and at most one frame message is
//! in flight, so a slow frame is skipped rather than queued. Every other animation (popup and page fades, hover, wheel scrolling, Welcome,
//! setup) registers a step with `run`; a message-only window of the UI thread calls the steps once per refresh until they report they are done. Without desktop composition it falls back to ~60 frames a second.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::SeqCst};

pub const MESSAGE: u32 = 0x8031; // WM_APP range, posted to the main window once per display refresh while animating
pub const TAB_MOTION: u32 = 1; pub const CHARGE: u32 = 2; pub const CROSSFADE: u32 = 4; const STEPS: u32 = 8;
// Who registered a step (one step each).
pub const FADES: u8 = 1; pub const HOME: u8 = 2; pub const CARDS: u8 = 3; pub const GLIDE: u8 = 4; pub const WELCOME: u8 = 5; pub const SETUP: u8 = 6;
type Step = unsafe fn() -> bool;
static mut RUNNING: Vec<(u8, Step)> = Vec::new(); // UI thread only
static CLOCK: AtomicUsize = AtomicUsize::new(0);
static CLOCK_PENDING: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicU32 = AtomicU32::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static STARTED: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "fault-injection")]
static TEST_DROP: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "fault-injection")]
pub fn test_drop_next() { TEST_DROP.store(true, SeqCst); }
static mut THREAD: Option<std::thread::Thread> = None;

#[link(name = "user32")] unsafe extern "system" { fn PostMessageW(h: crate::Hwnd, m: u32, w: usize, l: isize) -> i32; fn DefWindowProcW(h: crate::Hwnd, m: u32, w: usize, l: isize) -> isize; }
#[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(n: *const u16, f: *mut std::ffi::c_void, flags: u32) -> *mut std::ffi::c_void; fn GetProcAddress(m: *mut std::ffi::c_void, n: *const u8) -> *mut std::ffi::c_void; }
type Flush = unsafe extern "system" fn() -> i32;
// dwmapi.dll from System32 only (LOAD_LIBRARY_SEARCH_SYSTEM32), as ui.rs loads it; the toolchain has no import library for it.
fn dwm_flush() -> Option<Flush> {
    unsafe {
        let m = LoadLibraryExW(crate::webview::wide("dwmapi.dll").as_ptr(), std::ptr::null_mut(), 0x800); if m.is_null() { return None; }
        let p = GetProcAddress(m, b"DwmFlush\0".as_ptr()); if p.is_null() { None } else { Some(std::mem::transmute::<*mut std::ffi::c_void, Flush>(p)) }
    }
}

unsafe extern "system" fn clock_proc(h: crate::Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if m != MESSAGE { return DefWindowProcW(h, m, w, l); }
        CLOCK_PENDING.store(false, SeqCst); FRAMES.fetch_add(1, SeqCst);
        let _t = timed("step");
        for (id, step) in (*(&raw const RUNNING)).clone() { if !step() { (*(&raw mut RUNNING)).retain(|r| r.0 != id); } }
        if (*(&raw const RUNNING)).is_empty() { want(STEPS, false); }
        0
    }
}
/// Calls `step` once per display refresh, on the UI thread, until it returns false. It also works before the browser window exists.
pub unsafe fn run(id: u8, step: Step) {
    unsafe {
        if CLOCK.load(SeqCst) == 0 {
            let class = crate::webview::wide("RaijinFrameClock"); let inst = crate::GetModuleHandleW(std::ptr::null());
            let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: clock_proc, cls: 0, wnd: 0, instance: inst, icon: std::ptr::null_mut(), cursor: std::ptr::null_mut(), background: std::ptr::null_mut(), menu: std::ptr::null(), name: class.as_ptr(), small_icon: std::ptr::null_mut() };
            crate::RegisterClassExW(&wc);
            CLOCK.store(crate::CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, -3isize as crate::Hwnd, std::ptr::null_mut(), inst, std::ptr::null_mut()) as usize, SeqCst); // HWND_MESSAGE
        }
        let running = &mut *(&raw mut RUNNING); if !running.iter().any(|r| r.0 == id) { running.push((id, step)); }
        want(STEPS, true);
    }
}
// Owned fault builds only: RAIJIN_TEST_FRAME_LOG names a file that receives "what,start,duration" (microseconds) for every step and paint.
#[cfg(feature = "fault-injection")]
pub struct Timed(&'static str, u64);
#[cfg(feature = "fault-injection")]
impl Drop for Timed { fn drop(&mut self) { use std::io::Write; static LOG: std::sync::OnceLock<Option<std::fs::File>> = std::sync::OnceLock::new();
    if let Some(mut f) = LOG.get_or_init(|| std::env::var_os("RAIJIN_TEST_FRAME_LOG").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())).as_ref() { let _ = writeln!(f, "{},{},{}", self.0, self.1, crate::motion::now_us() - self.1); } } }
#[cfg(feature = "fault-injection")]
pub fn timed(what: &'static str) -> Timed { Timed(what, crate::motion::now_us()) }
#[cfg(not(feature = "fault-injection"))]
pub fn timed(_: &'static str) {}

/// Starts or stops one animation's need for frames.
pub fn want(what: u32, on: bool) {
    let before = if on { WANTED.fetch_or(what, SeqCst) } else { WANTED.fetch_and(!what, SeqCst) };
    if on && before == 0 { wake(); }
}
pub fn active(what: u32) -> bool { WANTED.load(SeqCst) & what != 0 }
pub fn frames() -> u32 { FRAMES.load(SeqCst) } // motion-state probe
fn wake() {
    unsafe {
        WINDOW.store((*(&raw const crate::APP)).as_ref().map_or(0, |a| a.main as usize), SeqCst); // none yet while Welcome or setup shows
        if !STARTED.swap(true, SeqCst) {
            let t = std::thread::Builder::new().name("raijin-vsync".into()).spawn(wait_for_frames).ok().map(|h| h.thread().clone());
            *(&raw mut THREAD) = t; return;
        }
        if let Some(t) = (*(&raw const THREAD)).as_ref() { t.unpark(); }
    }
}
fn wait_for_frames() {
    let flush = dwm_flush();
    loop {
        if WANTED.load(SeqCst) == 0 { std::thread::park(); continue; }
        // Waits for the next composition (the display's refresh); without it, or on an error, pace at about 60 a second instead.
        if flush.is_none_or(|f| unsafe { f() } < 0) { std::thread::sleep(std::time::Duration::from_millis(16)); }
        let wanted = WANTED.load(SeqCst);
        if wanted & STEPS != 0 { queue_frame(&CLOCK_PENDING, || { let h = CLOCK.load(SeqCst); h != 0 && unsafe { PostMessageW(h as crate::Hwnd, MESSAGE, 0, 0) != 0 } }); }
        if wanted & !STEPS != 0 {
            queue_frame(&PENDING, || {
                #[cfg(feature = "fault-injection")]
                if TEST_DROP.swap(false, SeqCst) { return false; }
                let h = WINDOW.load(SeqCst);
                h != 0 && unsafe { PostMessageW(h as crate::Hwnd, MESSAGE, 0, 0) != 0 }
            });
        }
    }
}
fn queue_frame(pending: &AtomicBool, post: impl FnOnce() -> bool) {
    if !pending.swap(true, SeqCst) && !post() { pending.store(false, SeqCst); }
}
/// The main window received MESSAGE: the caller advances every animation that wants frames.
pub fn frame_received() { PENDING.store(false, SeqCst); FRAMES.fetch_add(1, SeqCst); }

#[test]
fn a_failed_post_can_be_retried_without_queuing_twice() {
    let pending = AtomicBool::new(false);
    queue_frame(&pending, || false);
    assert!(!pending.load(SeqCst));
    queue_frame(&pending, || true);
    assert!(pending.load(SeqCst));
    queue_frame(&pending, || panic!("frame already queued"));
}
