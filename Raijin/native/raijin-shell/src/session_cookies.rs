// Sign-ins that last "until the browser closes" (cookies without an expiry, the usual result of signing in without "Remember me")
// are kept across restarts while Raijin restores its tabs, as Chrome and Edge do with "Continue where you left off". WebView2 has no
// switch for this and drops them when its browser process ends (measured 2026-11-15: a session cookie was gone after a full restart
// with tab restore on, a cookie with a lifetime survived). So when a normal window closes, every such cookie of the profile is given
// KEEP_DAYS of life and written back through the engine's own cookie manager, which stores it like any other cookie (encrypted by
// the engine). Never in private windows (nothing is kept there anyway) and never when tab restore is off; a site that later sets its
// cookie again as a session cookie is simply kept again at the next close. The window waits for this at most WAIT_MS, then closes.
use crate::webview::{self, call, handler, wide, Event, Guid, Obj};
use std::ptr::null_mut;

// Owner choice (2026-11-15): as long as Chrome/Edge keep such sign-ins in practice, i.e. until the site itself ends them. 400 days is
// the longest cookie lifetime Chromium accepts (longer is cut to it), so the engine never shortens what Raijin sets.
pub const KEEP_DAYS: f64 = 400.0;
pub const WAIT_MS: u32 = 1500;
pub const TIMER: usize = 0x5343;
// Posted to the main window when the pass ends and the last tab (whose page answered the pass) can be closed: wparam = tab id.
pub const CLOSE_LAST_TAB: u32 = 0x8053;
#[derive(Clone, Copy)] pub enum Then { CloseWindow, CloseTab(u64), WindowsEnding }
static mut THEN: Then = Then::CloseWindow;
const IID_CORE2: Guid = Guid(0x9E8F0CF8, 0xE670, 0x4B5E, [0xB2, 0xBC, 0x73, 0xE0, 0x61, 0xE3, 0x18, 0x4C]);

#[derive(Clone, Copy, PartialEq)] enum State { Idle, Running, Done }
static mut STATE: State = State::Idle;
static mut MANAGER: Obj = null_mut();
static mut WINDOW: Obj = null_mut();
fn state() -> State { unsafe { *(&raw const STATE) } }
fn set(s: State) { unsafe { *(&raw mut STATE) = s; } }

pub fn expiry(now_secs: f64) -> f64 { now_secs + KEEP_DAYS * 86_400.0 }
pub fn done() -> bool { state() == State::Done }
// The close it was run for did not happen (a tab was opened meanwhile): run again at the next close.
pub fn rearm() { if state() == State::Done { set(State::Idle); } }

// Starts the pass for this closing window. false: nothing to wait for (close at once).
pub unsafe fn start(core: Obj, window: Obj, then: Then) -> bool {
    unsafe {
        if state() != State::Idle || core.is_null() { return false; }
        set(State::Done); // Any failure below closes normally; it never blocks the window.
        let Some(core2) = webview::query_interface(core, &IID_CORE2) else { return false };
        let mut manager: Obj = null_mut(); let ok = call!(core2, 66, fn(*mut Obj), &mut manager) >= 0; webview::release(core2); // get_CookieManager
        if !ok || manager.is_null() { return false; }
        let h = handler(Event::SessionCookies, 0);
        let hr = call!(manager, 5, fn(*const u16, *mut webview::Handler), wide("").as_ptr(), h); // GetCookies: empty URI = every cookie of the profile
        webview::release(h as Obj);
        if hr < 0 { webview::release(manager); return false; }
        *(&raw mut MANAGER) = manager; *(&raw mut WINDOW) = window; *(&raw mut THEN) = then; set(State::Running);
        crate::SetTimer(window, TIMER, WAIT_MS, null_mut());
        true
    }
}
// GetCookies completed: give every session cookie its lifetime, then let the window close.
pub unsafe fn finished(hr: i32, list: Obj) {
    unsafe {
        if state() != State::Running { return; }
        let manager = *(&raw const MANAGER);
        if hr >= 0 && !list.is_null() && !manager.is_null() {
            let until = expiry(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0));
            let mut count = 0u32; call!(list, 3, fn(*mut u32), &mut count); // get_Count
            for i in 0..count.min(10_000) {
                let mut cookie: Obj = null_mut(); if call!(list, 4, fn(u32, *mut Obj), i, &mut cookie) < 0 || cookie.is_null() { continue; } // GetValueAtIndex
                let mut session = 0i32;
                if call!(cookie, 16, fn(*mut i32), &mut session) >= 0 && session != 0 // get_IsSession
                    && call!(cookie, 9, fn(f64), until) >= 0 { call!(manager, 6, fn(Obj), cookie); } // put_Expires (seconds since 1970), AddOrUpdateCookie
                webview::release(cookie);
            }
        }
        finish();
    }
}
// Windows is shutting down, restarting or signing out: it ends the program after WM_ENDSESSION returns, without a normal close.
// The pass started at WM_QUERYENDSESSION (while the engine still runs); here the window keeps handling its messages until the pass
// has finished or WAIT_MS has passed since it started (the WM_TIMER safety net ends it), well inside the time Windows allows.
pub unsafe fn finish_before_windows_ends() {
    unsafe {
        let started = std::time::Instant::now();
        let mut msg: crate::win32::Msg = std::mem::zeroed();
        while state() == State::Running && started.elapsed() < std::time::Duration::from_millis(WAIT_MS as u64 + 250) {
            crate::win32::MsgWaitForMultipleObjects(0, null_mut(), 0, 50, 0x04FF); // QS_ALLINPUT
            if !pump(&mut msg) { break; }
        }
        if state() == State::Running { finish(); }
    }
}
// Handles waiting messages; false once the program was asked to quit (WM_QUIT is posted again for the main loop to see).
unsafe fn pump(msg: &mut crate::win32::Msg) -> bool {
    unsafe {
        while crate::win32::PeekMessageW(msg, null_mut(), 0, 0, 1) != 0 {
            if msg.message == 0x0012 { crate::PostQuitMessage(msg.wparam as i32); return false; } // WM_QUIT
            crate::win32::TranslateMessage(msg); crate::win32::DispatchMessageW(msg);
        }
        true
    }
}
#[link(name = "kernel32")] unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Obj;
    fn CloseHandle(h: Obj) -> i32;
}
pub const ENGINE_EXIT_MS: u64 = 2000;
// The engine writes cookies to disk in batches and on a clean exit. Windows may end it soon after this window, so once this window
// has closed its pages the normal way, give the engine up to ENGINE_EXIT_MS to exit cleanly (it stays running if another window of
// the profile still uses it; that window does the same). Messages keep being handled while waiting.
pub unsafe fn wait_for_engine_exit(pid: u32) {
    unsafe {
        if pid == 0 { return; }
        let h = OpenProcess(0x0010_0000, 0, pid); // SYNCHRONIZE
        if h.is_null() { return; }
        let started = std::time::Instant::now();
        let mut msg: crate::win32::Msg = std::mem::zeroed();
        // Destroying the window has already queued WM_QUIT. It is set aside until the wait is over: ending the wait on it (as this did
        // until 0.10.236) let Windows end the engine before the sign-ins were on disk.
        let mut quit = None;
        while started.elapsed() < std::time::Duration::from_millis(ENGINE_EXIT_MS) {
            let left = (ENGINE_EXIT_MS as u128).saturating_sub(started.elapsed().as_millis()).min(100) as u32;
            if crate::win32::MsgWaitForMultipleObjects(1, &h, 0, left, 0x04FF) == 0 { break; } // WAIT_OBJECT_0: the engine has exited
            while crate::win32::PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
                if msg.message == 0x0012 { quit = Some(msg.wparam as i32); continue; }
                crate::win32::TranslateMessage(&msg); crate::win32::DispatchMessageW(&msg);
            }
        }
        CloseHandle(h);
        if let Some(code) = quit { crate::PostQuitMessage(code); }
    }
}
// Safety net: the engine did not answer in time; close without waiting longer.
pub unsafe fn timed_out() { unsafe { if state() == State::Running { finish(); } } }
unsafe fn finish() {
    unsafe {
        set(State::Done);
        let window = *(&raw const WINDOW);
        let manager = std::mem::replace(&mut *(&raw mut MANAGER), null_mut()); if !manager.is_null() { webview::release(manager); }
        if window.is_null() { return; }
        crate::KillTimer(window, TIMER);
        match *(&raw const THEN) { // Repeat what the person asked for, now without the pass.
            Then::CloseWindow => { crate::PostMessageW(window, 0x0010, 0, 0); } // WM_CLOSE
            Then::CloseTab(id) => { crate::PostMessageW(window, CLOSE_LAST_TAB, id as usize, 0); }
            Then::WindowsEnding => {} // Windows ends the program itself after WM_ENDSESSION.
        }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn kept_sign_ins_last_400_days_from_closing_the_chromium_maximum() {
        assert_eq!(expiry(1_000.0), 1_000.0 + 400.0 * 86_400.0);
        assert!(expiry(1_763_200_000.0) > 1_763_200_000.0 + 399.0 * 86_400.0);
    }
}
