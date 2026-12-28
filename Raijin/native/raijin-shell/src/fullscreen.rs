// F11 changes the native frame and monitor bounds in one step, like Chromium on Windows.
use crate::{app, webview::{Obj, Rect}};
use std::ptr::null_mut;

const GWL_STYLE: i32 = -16;
const WINDOWED_FRAME: isize = 0x00C00000 | 0x00040000 | 0x01000000; // caption, sizing frame, maximized
const WS_POPUP: isize = 0x80000000u32 as isize;
const FRAME_CHANGE: u32 = 0x0034; // SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER

#[repr(C)]
#[derive(Clone, Copy)]
struct Placement { size: u32, flags: u32, show: u32, min: [i32; 2], max: [i32; 2], normal: Rect }
#[repr(C)]
struct Monitor { size: u32, bounds: Rect, work: Rect, flags: u32 }
#[derive(Clone, Copy)]
struct Saved { placement: Placement, style: isize }

// Accessed only on the window's UI thread. Update before synchronous Win32 messages can query the frame.
static mut SAVED: Option<Saved> = None;
// A page's own full screen (a video player's button): the tab that asked, and whether the window went full screen for it (not already F11).
static mut PAGE: Option<(u64, bool)> = None;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowPlacement(h: Obj, p: *mut Placement) -> i32;
    fn SetWindowPlacement(h: Obj, p: *const Placement) -> i32;
    fn GetWindowLongPtrW(h: Obj, index: i32) -> isize;
    fn SetWindowLongPtrW(h: Obj, index: i32, value: isize) -> isize;
    fn MonitorFromWindow(h: Obj, flags: u32) -> Obj;
    fn GetMonitorInfoW(h: Obj, info: *mut Monitor) -> i32;
}

pub fn active() -> bool { unsafe { (*(&raw const SAVED)).is_some() } }
// In full screen: the windowed size and place it returns to, and whether that was maximized (saved on close, window_place.rs).
pub fn windowed() -> Option<(Rect, bool)> { unsafe { (*(&raw const SAVED)).map(|s| (s.placement.normal, s.placement.show == 3)) } }

unsafe fn monitor_bounds(h: Obj) -> Option<Rect> {
    unsafe { monitor(h).map(|m| m.bounds) }
}

pub unsafe fn work_area(h: Obj) -> Option<Rect> {
    unsafe { monitor(h).map(|m| m.work) }
}

unsafe fn monitor(h: Obj) -> Option<Monitor> {
    unsafe {
        let mut monitor: Monitor = std::mem::zeroed();
        monitor.size = std::mem::size_of::<Monitor>() as u32;
        (GetMonitorInfoW(MonitorFromWindow(h, 2), &mut monitor) != 0).then_some(monitor)
    }
}

unsafe fn move_to(h: Obj, r: Rect) {
    unsafe { crate::SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, FRAME_CHANGE); }
}

pub unsafe fn display_changed() {
    unsafe {
        let h = app().main;
        if active() && let Some(bounds) = monitor_bounds(h) { move_to(h, bounds); }
    }
}

pub unsafe fn toggle() {
    unsafe {
        if active() { leave(); return; }
        let h = app().main;
        let mut placement: Placement = std::mem::zeroed();
        placement.size = std::mem::size_of::<Placement>() as u32;
        if GetWindowPlacement(h, &mut placement) == 0 { return; }
        let Some(bounds) = monitor_bounds(h) else { return; };
        let style = GetWindowLongPtrW(h, GWL_STYLE);
        SAVED = Some(Saved { placement, style });
        crate::addressbar::hide();
        crate::downloads::hide();
        SetWindowLongPtrW(h, GWL_STYLE, (style & !WINDOWED_FRAME) | WS_POPUP);
        move_to(h, bounds);
        crate::theme::frame(h);
        crate::apply_backdrop();
        crate::layout();
    }
}

// The page entered or left its full screen. Entering makes the whole window full screen like F11 (toolbar, tabs and frame
// hidden); leaving restores the window only when the page was what made it full screen.
pub unsafe fn page(tab: u64, on: bool) {
    unsafe {
        let current = *(&raw const PAGE);
        if on {
            if current.is_some() { return; }
            let owned = !active();
            if owned { toggle(); if !active() { return; } }
            PAGE = Some((tab, owned));
        } else if let Some((t, owned)) = current && t == tab {
            PAGE = None;
            if owned { restore(false); }
        }
    }
}

// Another tab is shown, or the one whose video fills the screen closed: its full screen ends and the window gets its frame back
// (it stayed a frameless full screen without tabs or toolbar around the next page).
pub unsafe fn end_page_unless(shown: u64) {
    unsafe {
        let Some((tab, owned)) = *(&raw const PAGE) else { return; };
        if tab == shown { return; }
        exit_page();
        if owned { restore(false); }
    }
}

pub fn page_active() -> bool { unsafe { (*(&raw const PAGE)).is_some() } }

// Esc, F11 or anything else that leaves full screen also ends the page's own full screen, so the video returns to its place in the page.
unsafe fn exit_page() {
    unsafe {
        let Some((tab, _)) = (*(&raw mut PAGE)).take() else { return; };
        if let Some(i) = crate::tab_index(tab) && !app().tabs[i].core.is_null() {
            let script = crate::webview::wide("document.fullscreenElement&&document.exitFullscreen().catch(()=>{})");
            crate::webview::call!(app().tabs[i].core, 29, fn(*const u16, Obj), script.as_ptr(), null_mut()); // ExecuteScript
        }
    }
}

pub unsafe fn leave() { unsafe { exit_page(); restore(true); } }

unsafe fn restore(focus_address: bool) {
    unsafe {
        let Some(saved) = (*(&raw mut SAVED)).take() else { return; };
        let h = app().main;
        SetWindowLongPtrW(h, GWL_STYLE, saved.style);
        SetWindowPlacement(h, &saved.placement);
        crate::SetWindowPos(h, null_mut(), 0, 0, 0, 0, FRAME_CHANGE | 0x0003); // keep restored size and position
        crate::theme::frame(h);
        crate::apply_backdrop();
        crate::layout();
        if !focus_address { return; } // the page left its full screen: keep focus on the page
        crate::SetFocus(app().edit);
        crate::settings::focus_page();
        crate::library::focus_page();
        crate::extensions::focus_page();
    }
}

pub fn snapshot() -> String {
    format!("fullscreen={};page={};chromeActions={}\n", active(), page_active(), crate::accessibility::elements().len())
}
