//! Shared motion helpers (the motion WPF 0.9.29.2 had): short entrance fades for popups and pages, and the easing functions the Welcome
//! animations use. Everything is off when Windows "Show animations" is off (SPI_GETCLIENTAREAANIMATION), like WPF's
//! `SystemParameters.ClientAreaAnimation`, and in the owned test channel unless a test turns it on (`motion:on`), like WPF's smoke tests.
//! Only opacity and position change, frames come from the display (vsync.rs) only while something moves (140 ms for an entrance), nothing loops.
use crate::{app, webview::wide, Hwnd, Rect};
use std::ptr::{null, null_mut};

#[link(name = "user32")] unsafe extern "system" {
    fn SystemParametersInfoW(a: u32, b: u32, c: *mut std::ffi::c_void, d: u32) -> i32;
    fn GetWindowLongPtrW(h: Hwnd, i: i32) -> isize; fn SetWindowLongPtrW(h: Hwnd, i: i32, v: isize) -> isize;
    fn SetLayeredWindowAttributes(h: Hwnd, key: u32, alpha: u8, flags: u32) -> i32; fn IsWindow(h: Hwnd) -> i32;
    fn RedrawWindow(h: Hwnd, r: *const Rect, rgn: Hwnd, flags: u32) -> i32; fn FillRect(dc: Hwnd, r: *const Rect, b: Hwnd) -> i32;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: *mut std::ffi::c_void, inst: *mut std::ffi::c_void, p: *mut std::ffi::c_void) -> Hwnd;
    fn DestroyWindow(h: Hwnd) -> i32; fn ShowWindow(h: Hwnd, c: i32) -> i32;
    fn RegisterClassExW(c: *const crate::WndClassEx) -> u16; fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn LoadCursorW(inst: Hwnd, name: usize) -> Hwnd; fn GetModuleHandleW(n: *const u16) -> *mut std::ffi::c_void;
}

const GWL_EXSTYLE: i32 = -20; const WS_EX_LAYERED: isize = 0x0008_0000;
const POPUP_MS: u64 = 140;
static mut FORCED: bool = false;
static mut FADES: Vec<(Hwnd, u64)> = Vec::new();
static mut OVERLAYS: Vec<(Hwnd, u64)> = Vec::new();
static mut STARTED: u32 = 0; static mut FRAMES: u32 = 0;
static mut LAST_SURFACE: u8 = 0;

/// The animation clock, in microseconds. GetTickCount64 moves only once per system tick (15.6 ms): on a 180 Hz display two of every three
/// frames repeated the previous position. This one is the performance counter. It starts well above zero, which means "never" in the animation state.
pub fn now_us() -> u64 { static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new(); 1_000_000_000 + START.get_or_init(std::time::Instant::now).elapsed().as_micros() as u64 }
pub fn now() -> u64 { #[cfg(feature = "fault-injection")] if let Some(t) = unsafe { HELD } { return t; } now_us() / 1000 }
// Owned tests hold the animation clock to look at, and click in, the middle of a movement.
#[cfg(feature = "fault-injection")] static mut HELD: Option<u64> = None;
#[cfg(feature = "fault-injection")] pub fn hold(step: Option<u64>) { unsafe { HELD = step.map(|n| HELD.unwrap_or(now_us() / 1000) + n); } }
/// Windows "Show animations" (and the owned test channel only when a test asked for motion).
pub fn enabled() -> bool {
    unsafe {
        // Owned tests turn motion on with the `motion:on` command, or (owned fault builds only) RAIJIN_TEST_MOTION, which also reaches the Welcome window.
        let forced = FORCED || (cfg!(feature = "fault-injection") && std::env::var_os("RAIJIN_TEST_MOTION").is_some());
        // The Welcome window opens before the app state exists, so fall back to the launch arguments there.
        let test = match (*(&raw const crate::APP)).as_ref() { Some(a) => a.test_open_file, None => std::env::args().any(|a| a == "--test-open-file") };
        if test && !forced { return false; }
        let mut on = 1i32; SystemParametersInfoW(0x1042, 0, &mut on as *mut i32 as *mut std::ffi::c_void, 0); on != 0
    }
}
pub fn force(on: bool) { unsafe { FORCED = on; } }
pub fn stats() -> (u32, u32) { unsafe { (STARTED, FRAMES) } }
pub fn count_start() { unsafe { STARTED += 1; } }
pub fn count_frame() { unsafe { FRAMES += 1; } }

// Easing, like WPF: QuadraticEase/CubicEase EaseOut, CubicEase EaseInOut, BackEase EaseOut (overshoots, amplitude as WPF).
pub fn clamp01(t: f32) -> f32 { t.clamp(0.0, 1.0) }
pub fn progress(start: u64, now: u64, ms: u64) -> f32 { if ms == 0 { 1.0 } else { clamp01(now.saturating_sub(start) as f32 / ms as f32) } }
pub fn ease_out_quad(t: f32) -> f32 { 1.0 - (1.0 - t) * (1.0 - t) }
pub fn ease_out_cubic(t: f32) -> f32 { 1.0 - (1.0 - t).powi(3) }
pub fn ease_in_out_cubic(t: f32) -> f32 { if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 } }
pub fn back_out(t: f32, amplitude: f32) -> f32 { let u = 1.0 - t; 1.0 - (u * u * u - amplitude * u * (std::f32::consts::PI * u).sin()) }
pub fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }

/// Entrance fade (WPF AnimateShellEntrance: opacity 0 to 1, 140 ms, ease-out) for a popup top-level window. Call before it is shown.
pub unsafe fn fade_in(h: Hwnd) {
    unsafe {
        if h.is_null() || !enabled() { return; }
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_LAYERED);
        SetLayeredWindowAttributes(h, 0, 0, 2);
        let fades = &mut *(&raw mut FADES); fades.retain(|f| f.0 != h); fades.push((h, 0)); STARTED += 1; // The clock starts with the first frame, so a slow first paint does not eat the fade
        crate::vsync::run(crate::vsync::FADES, fade_step);
    }
}
unsafe fn fade_step() -> bool {
    unsafe {
        for h in (*(&raw const FADES)).iter().map(|f| f.0).collect::<Vec<_>>() { fade_tick(h); }
        for h in (*(&raw const OVERLAYS)).iter().map(|f| f.0).collect::<Vec<_>>() { veil_tick(h); }
        !(*(&raw const FADES)).is_empty() || !(*(&raw const OVERLAYS)).is_empty()
    }
}
unsafe fn fade_tick(h: Hwnd) {
    unsafe {
        let fades = &mut *(&raw mut FADES);
        let Some(i) = fades.iter().position(|f| f.0 == h) else { return };
        if IsWindow(h) == 0 { fades.remove(i); return; }
        if fades[i].1 == 0 { fades[i].1 = now(); }
        let p = progress(fades[i].1, now(), POPUP_MS); FRAMES += 1;
        if p >= 1.0 {
            fades.remove(i);
            SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !WS_EX_LAYERED);
            RedrawWindow(h, null(), null_mut(), 0x0185); // INVALIDATE | ERASE | ALLCHILDREN | UPDATENOW
        } else { SetLayeredWindowAttributes(h, 0, (ease_out_quad(p) * 255.0) as u8, 2); }
    }
}

// A page that becomes visible (the home page, a Settings or management page): a click-through layer in the page colour over the page rect
// fades out in 140 ms, which reads as the page fading in over the same colour (WPF animates the page's opacity).
unsafe extern "system" fn overlay_proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if m != 0x0014 { return DefWindowProcW(h, m, w, l); }
        // WM_ERASEBKGND: the page colour of the theme in use now (a class brush would keep the first theme's colour for good)
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(h, &mut c); let b = crate::CreateSolidBrush(crate::theme::app_bg()); FillRect(w as Hwnd, &c, b); crate::DeleteObject(b); 1
    }
}
pub unsafe fn reveal(client: Rect) {
    unsafe {
        let a = app(); if a.main.is_null() || !enabled() || client.right <= client.left || client.bottom <= client.top { return; }
        let inst = GetModuleHandleW(null()); let class = wide("RaijinMotionVeil");
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: overlay_proc, cls: 0, wnd: 0, instance: inst, icon: null_mut(), cursor: LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() };
        RegisterClassExW(&wc);
        let mut origin = [client.left, client.top]; crate::win32::client_to_screen(a.main, &mut origin);
        // WS_EX_LAYERED | TRANSPARENT | NOACTIVATE | TOOLWINDOW; owned by the browser window, so it stays above it and never takes focus or clicks.
        let v = CreateWindowExW(0x0008_00A8, class.as_ptr(), wide("").as_ptr(), 0x8000_0000, origin[0], origin[1], client.right - client.left, client.bottom - client.top, a.main, null_mut(), inst, null_mut());
        if v.is_null() { return; }
        SetLayeredWindowAttributes(v, 0, 255, 2); ShowWindow(v, 4); RedrawWindow(v, null(), null_mut(), 0x0105); // INVALIDATE | ERASE | UPDATENOW: never shown unpainted
        let o = &mut *(&raw mut OVERLAYS); o.push((v, 0)); STARTED += 1;
        crate::vsync::run(crate::vsync::FADES, fade_step);
    }
}
unsafe fn veil_tick(h: Hwnd) {
    unsafe {
        let o = &mut *(&raw mut OVERLAYS);
        let Some(i) = o.iter().position(|f| f.0 == h) else { return };
        if o[i].1 == 0 { o[i].1 = now(); }
        let p = progress(o[i].1, now(), POPUP_MS); FRAMES += 1;
        if p >= 1.0 || IsWindow(app().main) == 0 { o.remove(i); DestroyWindow(h); }
        else { SetLayeredWindowAttributes(h, 0, ((1.0 - ease_out_quad(p)) * 255.0) as u8, 2); }
    }
}
// Wheel scrolling of Raijin's own pages and tab strips: a notch glides to its place in 130 ms instead of jumping; more notches extend the
// glide. `apply` puts the content at an offset. Touchpads and fine wheels already send small steps, so those apply at once.
const GLIDE_MS: u64 = 130;
pub const SCROLL_PAGE: u8 = 1; pub const SCROLL_SIDE: u8 = 2; pub const SCROLL_TOP: u8 = 3; pub const SCROLL_EXTENSIONS: u8 = 4; pub const SCROLL_PRINT: u8 = 5;
struct Glide { id: u8, from: i32, to: i32, at: i32, t0: u64, apply: unsafe fn(i32) }
static mut GLIDES: Vec<Glide> = Vec::new();
pub unsafe fn glide(id: u8, at: i32, delta: i32, max: i32, notch: bool, apply: unsafe fn(i32)) {
    unsafe {
        let glides = &mut *(&raw mut GLIDES); let old = glides.iter().position(|g| g.id == id).map(|i| glides.remove(i));
        // A turn the other way starts from here, not from where the last one was going.
        let base = old.map_or(at, |g| if (g.to - at).signum() == -delta.signum() { at } else { g.to });
        let to = (base + delta).clamp(0, max.max(0));
        if !notch || !enabled() { apply(to); return; }
        if to == at { return; }
        glides.push(Glide { id, from: at, to, at, t0: now(), apply }); STARTED += 1; crate::vsync::run(crate::vsync::GLIDE, glide_step);
    }
}
pub fn gliding(id: u8) -> bool { unsafe { (*(&raw const GLIDES)).iter().any(|g| g.id == id) } }
/// Something else placed the content (a scroll-bar drag, a key, another page): the glide ends where it is.
pub fn glide_stop(id: u8) { unsafe { (*(&raw mut GLIDES)).retain(|g| g.id != id); if (*(&raw const GLIDES)).is_empty() { crate::ui::keep_pictures(false); } } }
unsafe fn glide_step() -> bool {
    unsafe {
        let mut due = Vec::new();
        (*(&raw mut GLIDES)).retain_mut(|g| { let p = progress(g.t0, now(), GLIDE_MS); let at = lerp(g.from as f32, g.to as f32, ease_out_cubic(p)).round() as i32; if at != g.at { g.at = at; due.push((g.apply, at)); } p < 1.0 });
        for (apply, at) in due { FRAMES += 1; apply(at); }
        let busy = !(*(&raw const GLIDES)).is_empty(); if !busy { crate::ui::keep_pictures(false); } busy
    }
}
// Crossfade for a whole-window layout change (tab layout, sidebar): a snapshot of the window as it was, in a click-through layer above it,
// fades out over 220 ms while the new layout is already in place underneath, so the steps in between (page moving, sidebar appearing,
// toolbar repainting) are never seen. One window-sized bitmap for a quarter second; nothing when Windows animations are off.
#[link(name = "user32")] unsafe extern "system" {
    fn PrintWindow(h: Hwnd, dc: Hwnd, flags: u32) -> i32; fn GetDC(h: Hwnd) -> Hwnd; fn ReleaseDC(h: Hwnd, dc: Hwnd) -> i32;
    fn BeginPaint(h: Hwnd, p: *mut crate::Paint) -> Hwnd; fn EndPaint(h: Hwnd, p: *const crate::Paint) -> i32;
}
const CROSSFADE_MS: u64 = 220;
struct Snapshot { window: Hwnd, dc: Hwnd, bitmap: Hwnd, old: Hwnd, w: i32, h: i32, t0: u64 }
static mut SNAPSHOT: Option<Snapshot> = None;
unsafe extern "system" fn snapshot_proc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => { let mut ps: crate::Paint = std::mem::zeroed(); let dc = BeginPaint(h, &mut ps);
                if let Some(s) = (*(&raw const SNAPSHOT)).as_ref().filter(|s| s.window == h) { crate::BitBlt(dc, 0, 0, s.w, s.h, s.dc, 0, 0, 0x00CC0020); }
                EndPaint(h, &ps); 0 }
            0x0014 => 1, // WM_ERASEBKGND: the snapshot covers everything
            _ => DefWindowProcW(h, m, w, l),
        }
    }
}
unsafe fn end_crossfade() {
    unsafe {
        crate::vsync::want(crate::vsync::CROSSFADE, false);
        if let Some(s) = (*(&raw mut SNAPSHOT)).take() { DestroyWindow(s.window); crate::SelectObject(s.dc, s.old); crate::DeleteObject(s.bitmap); crate::DeleteDC(s.dc); }
    }
}
/// Call just before a whole-window layout change; the caller then lays out and paints the new state as usual.
pub unsafe fn crossfade() {
    unsafe {
        end_crossfade();
        let a = app(); if a.main.is_null() || !enabled() || crate::IsIconic(a.main) != 0 { return; }
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut c);
        let (w, h) = (c.right - c.left, c.bottom - c.top); if w <= 0 || h <= 0 { return; }
        let screen = GetDC(null_mut()); let dc = crate::CreateCompatibleDC(screen); let bitmap = crate::CreateCompatibleBitmap(screen, w, h); ReleaseDC(null_mut(), screen);
        if dc.is_null() || bitmap.is_null() { if !bitmap.is_null() { crate::DeleteObject(bitmap); } if !dc.is_null() { crate::DeleteDC(dc); } return; }
        let old = crate::SelectObject(dc, bitmap);
        if PrintWindow(a.main, dc, 3) == 0 { crate::SelectObject(dc, old); crate::DeleteObject(bitmap); crate::DeleteDC(dc); return; } // PW_CLIENTONLY|PW_RENDERFULLCONTENT (includes the page)
        let inst = GetModuleHandleW(null()); let class = wide("RaijinMotionSnapshot");
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: snapshot_proc, cls: 0, wnd: 0, instance: inst, icon: null_mut(), cursor: LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() };
        RegisterClassExW(&wc);
        let mut origin = [0, 0]; crate::win32::client_to_screen(a.main, &mut origin);
        // WS_EX_LAYERED | TRANSPARENT | NOACTIVATE | TOOLWINDOW, owned by the browser window: above it, never focused, clicks pass through.
        let v = CreateWindowExW(0x0808_00A8, class.as_ptr(), wide("").as_ptr(), 0x8000_0000, origin[0], origin[1], w, h, a.main, null_mut(), inst, null_mut());
        if v.is_null() { crate::SelectObject(dc, old); crate::DeleteObject(bitmap); crate::DeleteDC(dc); return; }
        *(&raw mut SNAPSHOT) = Some(Snapshot { window: v, dc, bitmap, old, w, h, t0: now() });
        SetLayeredWindowAttributes(v, 0, 255, 2); ShowWindow(v, 4); RedrawWindow(v, null(), null_mut(), 0x0101); // SW_SHOWNOACTIVATE; paint now
        STARTED += 1;
        crate::vsync::want(crate::vsync::CROSSFADE, true); // One step per display refresh (vsync.rs)
    }
}
/// Paints a window and its children now (the new layout under the snapshot).
pub unsafe fn repaint_now(h: Hwnd) { unsafe { RedrawWindow(h, null(), null_mut(), 0x0185); } }
/// Starts the fade once the new layout has been painted underneath (the snapshot holds full strength until then).
pub unsafe fn crossfade_go() { unsafe { if let Some(s) = (*(&raw mut SNAPSHOT)).as_mut() { s.t0 = now(); } } }
/// One display refresh while the crossfade runs.
pub unsafe fn crossfade_step() {
    unsafe {
        let Some(s) = (*(&raw const SNAPSHOT)).as_ref() else { crate::vsync::want(crate::vsync::CROSSFADE, false); return };
        let p = progress(s.t0, now(), CROSSFADE_MS); FRAMES += 1;
        if p >= 1.0 || IsWindow(app().main) == 0 { end_crossfade(); } else { SetLayeredWindowAttributes(s.window, 0, ((1.0 - ease_out_quad(p)) * 255.0) as u8, 2); }
    }
}
/// Called after each relayout with what the page area now shows (0 web page, 1 home, 2 internal page). Fades only on a change to home or an
/// internal page, like WPF (HomePanel went from hidden to visible, ManagementHost got a different panel).
pub unsafe fn surface(kind: u8, client: Rect) {
    unsafe { let last = LAST_SURFACE; LAST_SURFACE = kind; if kind != 0 && kind != last { reveal(client); } }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn easings_start_and_end_where_wpf_does() {
        for f in [ease_out_quad, ease_out_cubic, ease_in_out_cubic] { assert!(f(0.0).abs() < 1e-6 && (f(1.0) - 1.0).abs() < 1e-6); assert!(f(0.5) > 0.0 && f(0.5) < 1.0); }
        assert!(ease_out_cubic(0.5) > 0.5 && ease_in_out_cubic(0.25) < 0.25); // out is front-loaded, in-out starts slowly
        assert!(back_out(0.0, 0.5).abs() < 1e-5 && (back_out(1.0, 0.5) - 1.0).abs() < 1e-5);
        assert!((0..100).any(|i| back_out(i as f32 / 100.0, 0.5) > 1.0)); // BackEase overshoots before settling
    }
    #[test] fn progress_is_bounded() { assert_eq!(progress(100, 90, 140), 0.0); assert_eq!(progress(100, 170, 140), 0.5); assert_eq!(progress(100, 10_000, 140), 1.0); assert_eq!(progress(0, 5, 0), 1.0); }
    #[test] fn lerp_hits_ends() { assert_eq!(lerp(2.0, 6.0, 0.0), 2.0); assert_eq!(lerp(2.0, 6.0, 1.0), 6.0); assert_eq!(lerp(2.0, 6.0, 0.5), 4.0); }
}
