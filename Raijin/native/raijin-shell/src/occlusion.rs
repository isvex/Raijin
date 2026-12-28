// Is the active page fully covered by other windows? A child web view is not told when other applications cover its top window, so a
// covered page kept rendering at the display rate (measured 2026-11-17: 181 fps under an opaque window; with a game in front, an animating
// page cost the game 2-15 % of its frames). This answers conservatively: only ordinary, opaque, visible top-level windows of other
// processes count as covering; layered, transparent, no-redirection (DirectComposition, possibly translucent), cloaked or minimized windows
// and Raijin's own windows never do. A wrong "covered" would freeze a page the person can see, so every doubt answers "not covered".
use std::ffi::c_void;
type Hwnd = *mut c_void;

#[repr(C)] #[derive(Clone, Copy, Debug, PartialEq)]
pub struct R { pub l: i32, pub t: i32, pub r: i32, pub b: i32 }
impl R { fn empty(&self) -> bool { self.r <= self.l || self.b <= self.t } }

// The parts of `a` outside `o` (at most four rectangles).
fn minus(a: R, o: R, out: &mut Vec<R>) {
    if o.r <= a.l || o.l >= a.r || o.b <= a.t || o.t >= a.b { out.push(a); return; }
    let top = R { l: a.l, t: a.t, r: a.r, b: o.t.max(a.t) };
    let bottom = R { l: a.l, t: o.b.min(a.b), r: a.r, b: a.b };
    let (mt, mb) = (o.t.max(a.t), o.b.min(a.b));
    let left = R { l: a.l, t: mt, r: o.l.max(a.l), b: mb };
    let right = R { l: o.r.min(a.r), t: mt, r: a.r, b: mb };
    for p in [top, bottom, left, right] { if !p.empty() { out.push(p); } }
}
// Whether the occluders together cover every pixel of `target`. Bounded: a target fragmented into too many pieces answers "not covered".
pub fn covered(target: R, occluders: impl IntoIterator<Item = R>) -> bool {
    if target.empty() { return false; }
    let mut parts = vec![target];
    for o in occluders {
        if o.empty() { continue; }
        let mut next = Vec::with_capacity(parts.len() + 4);
        for p in parts { minus(p, o, &mut next); }
        parts = next;
        if parts.is_empty() { return true; }
        if parts.len() > 256 { return false; }
    }
    false
}

#[link(name = "user32")] unsafe extern "system" {
    fn GetWindow(h: Hwnd, cmd: u32) -> Hwnd;
    fn IsWindowVisible(h: Hwnd) -> i32;
    fn IsIconic(h: Hwnd) -> i32;
    fn GetWindowLongPtrW(h: Hwnd, index: i32) -> isize;
    fn GetWindowThreadProcessId(h: Hwnd, pid: *mut u32) -> u32;
    fn GetWindowRect(h: Hwnd, r: *mut R) -> i32;
}
#[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryW(name: *const u16) -> *mut c_void; fn GetProcAddress(m: *mut c_void, name: *const u8) -> *mut c_void; }
type DwmGet = unsafe extern "system" fn(Hwnd, u32, *mut c_void, u32) -> i32;
fn dwm_get() -> Option<DwmGet> {
    static F: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let p = *F.get_or_init(|| unsafe { let name: Vec<u16> = "dwmapi.dll\0".encode_utf16().collect(); GetProcAddress(LoadLibraryW(name.as_ptr()), b"DwmGetWindowAttribute\0".as_ptr()) as usize });
    (p != 0).then(|| unsafe { std::mem::transmute::<usize, DwmGet>(p) })
}
// The window's visible bounds (DWM's extended frame bounds exclude the invisible resize border); GetWindowRect as a fallback.
unsafe fn bounds(h: Hwnd) -> Option<R> {
    unsafe {
        let mut r = R { l: 0, t: 0, r: 0, b: 0 };
        if let Some(get) = dwm_get() && get(h, 9, &mut r as *mut R as *mut c_void, 16) == 0 { return Some(r); }
        (GetWindowRect(h, &mut r) != 0).then_some(r)
    }
}
unsafe fn cloaked(h: Hwnd) -> bool { unsafe { let mut v = 0u32; dwm_get().is_some_and(|get| get(h, 14, &mut v as *mut u32 as *mut c_void, 4) == 0 && v != 0) } }
// A window that may count as covering: visible, not minimized or cloaked, another process, and none of the styles that can be see-through.
unsafe fn opaque_other(h: Hwnd, own_pid: u32) -> bool {
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 { return false; }
        let mut pid = 0u32; GetWindowThreadProcessId(h, &mut pid); if pid == own_pid { return false; }
        let ex = GetWindowLongPtrW(h, -20) as u32; // GWL_EXSTYLE
        if ex & (0x0008_0000 | 0x0000_0020 | 0x0020_0000) != 0 { return false; } // WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_NOREDIRECTIONBITMAP
        !cloaked(h)
    }
}
// Whether `target` (screen coordinates) is fully covered by windows above `main` in the z-order. Walks at most 512 windows.
pub unsafe fn page_covered(main: Hwnd, target: R) -> bool {
    unsafe {
        let own = std::process::id();
        let mut above = Vec::new(); let mut h = GetWindow(main, 3); // GW_HWNDPREV: the next window above
        let mut n = 0;
        while !h.is_null() { n += 1; if n > 512 { return false; } if opaque_other(h, own) && let Some(r) = bounds(h) { above.push(r); } h = GetWindow(h, 3); }
        covered(target, above)
    }
}

#[cfg(test)] mod tests {
    use super::*;
    const T: R = R { l: 0, t: 0, r: 100, b: 100 };
    #[test] fn one_window_over_the_whole_page_covers_it() { assert!(covered(T, [R { l: -10, t: -10, r: 200, b: 200 }])); assert!(covered(T, [T])); }
    #[test] fn any_uncovered_pixel_keeps_the_page_visible() {
        assert!(!covered(T, [R { l: 0, t: 0, r: 100, b: 99 }]));
        assert!(!covered(T, [R { l: 1, t: 0, r: 100, b: 100 }]));
        assert!(!covered(T, [R { l: 10, t: 10, r: 90, b: 90 }]), "a window inside the page leaves the frame visible");
        assert!(!covered(T, []));
        assert!(!covered(R { l: 5, t: 5, r: 5, b: 50 }, [T]), "an empty page is never 'covered'");
    }
    #[test] fn several_windows_together_can_cover_it() {
        assert!(covered(T, [R { l: 0, t: 0, r: 50, b: 100 }, R { l: 50, t: 0, r: 100, b: 100 }]));
        assert!(covered(T, [R { l: 0, t: 0, r: 100, b: 40 }, R { l: 0, t: 30, r: 60, b: 100 }, R { l: 55, t: 35, r: 100, b: 100 }]));
        assert!(!covered(T, [R { l: 0, t: 0, r: 100, b: 40 }, R { l: 0, t: 41, r: 100, b: 100 }]), "a one-pixel gap stays visible");
        assert!(!covered(T, [R { l: 0, t: 0, r: 0, b: 0 }, R { l: 200, t: 200, r: 300, b: 300 }]));
    }
    #[test] fn a_page_on_two_monitors_needs_both_parts_covered() {
        let page = R { l: -500, t: 100, r: 500, b: 800 };
        assert!(!covered(page, [R { l: 0, t: 0, r: 2560, b: 1440 }]), "only the right half is covered");
        assert!(covered(page, [R { l: 0, t: 0, r: 2560, b: 1440 }, R { l: -2560, t: 0, r: 0, b: 1440 }]));
    }
    #[test] fn fragmentation_is_bounded() {
        let many = (0..400).map(|i| R { l: (i % 20) * 5, t: (i / 20) * 5, r: (i % 20) * 5 + 2, b: (i / 20) * 5 + 2 });
        assert!(!covered(T, many));
    }
}
