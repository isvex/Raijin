// The main window's size and position. Raijin reopens where it was closed (size, place, maximized), like other browsers; the
// first start sizes the window for the display's scaling, and opens maximized when even that would be small (a 4K TV at 100 %:
// owner report, 2026-12-10). One small file in the normal profile's data folder; private windows neither read nor write it.
use crate::webview::{Obj, Rect};
use std::path::Path;

const FILE: &str = "native-window.txt";
// The preferred first-start size in device-independent pixels (the size the window always had at 100 % scaling).
const START: (i32, i32, i32, i32) = (120, 80, 1360, 900);

#[repr(C)]
struct Placement { size: u32, flags: u32, show: u32, min: [i32; 2], max: [i32; 2], normal: Rect }

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowPlacement(h: Obj, p: *mut Placement) -> i32;
    fn SetWindowPlacement(h: Obj, p: *const Placement) -> i32;
    fn GetDpiForWindow(h: Obj) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Saved { pub normal: Rect, pub maximized: bool }

pub fn parse(text: &str) -> Option<Saved> {
    let n: Vec<i32> = text.trim().split(',').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
    let [l, t, r, b, m] = n[..] else { return None };
    let sane = |v: i32| (-100_000..=100_000).contains(&v);
    (r - l >= 200 && b - t >= 150 && [l, t, r, b].into_iter().all(sane) && (m == 0 || m == 1))
        .then_some(Saved { normal: Rect { left: l, top: t, right: r, bottom: b }, maximized: m == 1 })
}

pub fn format(s: Saved) -> String {
    format!("{},{},{},{},{}\n", s.normal.left, s.normal.top, s.normal.right, s.normal.bottom, s.maximized as i32)
}

// First start: the preferred size at the display's scaling; maximized when it would cover under 45 % of the usable width.
pub fn first_start(dpi: u32, work: Rect) -> (Rect, bool) {
    let s = dpi.max(96) as f32 / 96.0;
    let px = |v: i32| (v as f32 * s).round() as i32;
    let (x, y, w, h) = (work.left + px(START.0), work.top + px(START.1), px(START.2), px(START.3));
    (Rect { left: x, top: y, right: x + w, bottom: y + h }, (w as f32) < (work.right - work.left) as f32 * 0.45)
}

// Before the window is first shown: returns whether to show it maximized. The caller still fits the window into the monitor.
pub unsafe fn apply(h: Obj, data: Option<&Path>, work: Option<Rect>) -> bool {
    unsafe {
        let saved = data.and_then(|d| std::fs::read_to_string(d.join(FILE)).ok()).and_then(|t| parse(&t));
        let (normal, maximized) = match (saved, work) {
            (Some(s), _) => (s.normal, s.maximized),
            (None, Some(work)) => first_start(GetDpiForWindow(h), work),
            (None, None) => return false,
        };
        let mut p: Placement = std::mem::zeroed();
        p.size = std::mem::size_of::<Placement>() as u32;
        if GetWindowPlacement(h, &mut p) == 0 { return maximized; }
        p.normal = normal; p.show = 0; // SW_HIDE: the window is shown later, once its tabs exist
        SetWindowPlacement(h, &p); // Windows moves a rectangle that would be off every screen back onto one
        maximized
    }
}

// On close (normal windows only). From full screen, the windowed placement it will return to is kept.
pub unsafe fn save(h: Obj, data: &Path, windowed: Option<(Rect, bool)>) {
    unsafe {
        let s = match windowed {
            Some((normal, maximized)) => Saved { normal, maximized },
            None => {
                let mut p: Placement = std::mem::zeroed();
                p.size = std::mem::size_of::<Placement>() as u32;
                if GetWindowPlacement(h, &mut p) == 0 { return; }
                // SW_SHOWMAXIMIZED, or minimized from maximized (WPF_RESTORETOMAXIMIZED)
                Saved { normal: p.normal, maximized: p.show == 3 || (p.show == 2 && p.flags & 2 != 0) }
            }
        };
        let text = format(s);
        if parse(&text).is_none() { return; }
        let (path, tmp) = (data.join(FILE), data.join("native-window.tmp"));
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, &path).is_err() { let _ = std::fs::remove_file(&tmp); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn r(l: i32, t: i32, rr: i32, b: i32) -> Rect { Rect { left: l, top: t, right: rr, bottom: b } }
    #[test]
    fn first_start_scales_and_maximizes_large_screens() {
        // 2560x1440 at 100 %: unchanged from before (1360x900 at 120,80), windowed.
        assert_eq!(first_start(96, r(0, 0, 2560, 1370)), (r(120, 80, 1480, 980), false));
        // 4K at 200 %: twice the size, windowed.
        assert_eq!(first_start(192, r(0, 0, 3840, 2080)), (r(240, 160, 2960, 1960), false));
        // 4K TV at 100 %: the preferred size would be a third of the screen, so it opens maximized.
        assert!(first_start(96, r(0, 0, 3840, 2110)).1);
        // 1920x1080 at 100 %: windowed (fit into the screen by the caller).
        assert!(!first_start(96, r(0, 0, 1920, 1040)).1);
    }
    #[test]
    fn saved_placement_round_trips_and_rejects_damage() {
        let s = Saved { normal: r(-1800, 40, -200, 1000), maximized: true };
        assert_eq!(parse(&format(s)), Some(s));
        for bad in ["", "1,2,3,4", "0,0,100,100,0", "0,0,1000,800,2", "0,0,1000,800,1,9", "a,0,1000,800,1", "0,0,9999999,800,0"] { assert_eq!(parse(bad), None, "{bad}"); }
    }
}
