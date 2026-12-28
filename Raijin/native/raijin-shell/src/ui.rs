// Shared drawing for Raijin's own surfaces, matching the WPF shell's look (App.xaml styles): antialiased rounded shapes
// through GDI+ (Windows' own gdiplus.dll, loaded from System32 at run time, no new dependency), and one routine that gives
// every dialog's standard controls the same modern style. Controls keep their window classes, IDs, keyboard behaviour and
// accessibility roles: only their painting is replaced (subclassed WM_PAINT). Colours come from the dialog's own
// WM_CTLCOLORBTN answer, so cards and pages keep their backgrounds.
use crate::webview::{wide, Obj};
use std::ffi::c_void;
use std::ptr::{null, null_mut};

#[repr(C)] pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
#[repr(C)] struct PaintStruct { dc: Obj, erase: i32, rc: Rect, restore: i32, incupdate: i32, reserved: [u8; 32] }
#[repr(C)] struct TrackMouse { size: u32, flags: u32, hwnd: Obj, hover: u32 }
#[link(name = "user32")] unsafe extern "system" {
    fn BeginPaint(h: Obj, ps: *mut PaintStruct) -> Obj; fn EndPaint(h: Obj, ps: *const PaintStruct) -> i32;
    fn GetClientRect(h: Obj, r: *mut Rect) -> i32; fn GetParent(h: Obj) -> Obj;
    fn SendMessageW(h: Obj, m: u32, w: usize, l: isize) -> isize; fn CallWindowProcW(prev: isize, h: Obj, m: u32, w: usize, l: isize) -> isize;
    fn SetWindowLongPtrW(h: Obj, i: i32, v: isize) -> isize; fn GetWindowLongPtrW(h: Obj, i: i32) -> isize;
    fn SetPropW(h: Obj, name: *const u16, v: Obj) -> i32; fn GetPropW(h: Obj, name: *const u16) -> Obj; fn RemovePropW(h: Obj, name: *const u16) -> Obj;
    fn EnumChildWindows(parent: Obj, f: unsafe extern "system" fn(Obj, isize) -> i32, l: isize) -> i32;
    fn GetClassNameW(h: Obj, out: *mut u16, n: i32) -> i32; fn GetWindowTextW(h: Obj, out: *mut u16, n: i32) -> i32;
    fn InvalidateRect(h: Obj, r: *const Rect, erase: i32) -> i32; fn IsWindowEnabled(h: Obj) -> i32; fn GetFocus() -> Obj;
    fn DrawTextW(dc: Obj, t: *const u16, n: i32, r: *mut Rect, f: u32) -> i32; fn FillRect(dc: Obj, r: *const Rect, b: Obj) -> i32;
    fn TrackMouseEvent(t: *mut TrackMouse) -> i32; fn SetWindowRgn(h: Obj, rgn: Obj, redraw: i32) -> i32;
    fn GetWindowDC(h: Obj) -> Obj; fn ReleaseDC(h: Obj, dc: Obj) -> i32; fn GetWindowRect(h: Obj, r: *mut Rect) -> i32;
    fn GetDpiForWindow(h: Obj) -> u32; #[cfg(feature = "fault-injection")] fn GetAncestor(h: Obj, f: u32) -> Obj; fn GetDC(h: Obj) -> Obj;
    fn SetWindowPos(h: Obj, after: Obj, x: i32, y: i32, w: i32, ht: i32, flags: u32) -> i32; fn RedrawWindow(h: Obj, r: *const Rect, rgn: Obj, flags: u32) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" {
    fn SetBkMode(dc: Obj, m: i32) -> i32; fn SetTextColor(dc: Obj, c: u32) -> u32; fn GetTextColor(dc: Obj) -> u32;
    fn SelectObject(dc: Obj, o: Obj) -> Obj;
    fn CreateCompatibleDC(dc: Obj) -> Obj; fn CreateCompatibleBitmap(dc: Obj, w: i32, h: i32) -> Obj; fn DeleteDC(dc: Obj) -> i32;
    fn DeleteObject(o: Obj) -> i32; fn BitBlt(d: Obj, x: i32, y: i32, w: i32, h: i32, s: Obj, sx: i32, sy: i32, rop: u32) -> i32;
    fn GetObjectW(o: Obj, n: i32, out: *mut c_void) -> i32; fn GetStockObject(i: i32) -> Obj;
    fn CreateSolidBrush(c: u32) -> Obj; fn SaveDC(dc: Obj) -> i32; fn RestoreDC(dc: Obj, n: i32) -> i32; fn ExcludeClipRect(dc: Obj, l: i32, t: i32, r: i32, b: i32) -> i32;
}
#[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(n: *const u16, f: Obj, flags: u32) -> Obj; fn GetProcAddress(m: Obj, n: *const u8) -> Obj; }

// --- GDI+ ---------------------------------------------------------------------------------------------------------------
type G = *mut c_void;
struct Gdip {
    from_hdc: unsafe extern "system" fn(Obj, *mut G) -> i32, smoothing: unsafe extern "system" fn(G, i32) -> i32, del_graphics: unsafe extern "system" fn(G) -> i32,
    path: unsafe extern "system" fn(i32, *mut G) -> i32, arc: unsafe extern "system" fn(G, f32, f32, f32, f32, f32, f32) -> i32, close: unsafe extern "system" fn(G) -> i32, del_path: unsafe extern "system" fn(G) -> i32,
    fill_brush: unsafe extern "system" fn(u32, *mut G) -> i32, del_brush: unsafe extern "system" fn(G) -> i32, fill_path: unsafe extern "system" fn(G, G, G) -> i32,
    pen: unsafe extern "system" fn(u32, f32, i32, *mut G) -> i32, del_pen: unsafe extern "system" fn(G) -> i32, draw_path: unsafe extern "system" fn(G, G, G) -> i32,
    line: unsafe extern "system" fn(G, G, f32, f32, f32, f32) -> i32, ellipse: unsafe extern "system" fn(G, G, f32, f32, f32, f32) -> i32,
    caps: unsafe extern "system" fn(G, i32, i32, i32) -> i32,
    polygon: unsafe extern "system" fn(G, *const [f32; 2], i32) -> i32, line_brush: unsafe extern "system" fn(*const [f32; 2], *const [f32; 2], u32, u32, i32, *mut G) -> i32,
    path_line: unsafe extern "system" fn(G, f32, f32, f32, f32) -> i32, path_bezier: unsafe extern "system" fn(G, f32, f32, f32, f32, f32, f32, f32, f32) -> i32,
    start_figure: unsafe extern "system" fn(G) -> i32, join: unsafe extern "system" fn(G, i32) -> i32,
}
static mut GDIP: Option<Gdip> = None;
pub fn initialize() { let _ = gdip(); }
/// CLEARTYPE_QUALITY for text; plain antialiasing for icon fonts, whose thin strokes otherwise pick up orange and blue edges.
pub fn font_quality(face: &str) -> u32 { if face.ends_with("Icons") { icon_quality() } else { 5 } }
pub fn icon_quality() -> u32 { if crate::theme::dark() { 4 } else { 5 } } // Light themes keep ClearType: greyscale made thin icons pale there
/// A font kept for reuse, by pixel height, weight and face: painting code asks for it on every paint instead of creating and deleting a
/// GDI font each time. Bounded (the few sizes the pages use, per display scale); never selected out of a DC by the cache itself.
pub fn cached_font(height: i32, weight: i32, face: &'static str) -> Obj {
    static mut CACHE: Vec<(i32, i32, &'static str, Obj, u32)> = Vec::new();
    unsafe {
        let cache = &mut *(&raw mut CACHE);
        if let Some(f) = cache.iter().find(|c| c.0 == height && c.1 == weight && c.2 == face && c.4 == font_quality(face)) { return f.3; }
        if cache.len() >= 48 { let old = cache.remove(0); crate::DeleteObject(old.3); } // a scale change leaves old sizes behind; keep the cache small
        let f = crate::CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, font_quality(face), 0, wide(face).as_ptr()); cache.push((height, weight, face, f, font_quality(face))); f
    }
}
fn gdip() -> Option<&'static Gdip> {
    unsafe {
        if (*(&raw const GDIP)).is_none() {
            let m = LoadLibraryExW(wide("gdiplus.dll").as_ptr(), null_mut(), 0x800); // System32 only
            if m.is_null() { return None; }
            let f = |n: &[u8]| GetProcAddress(m, n.as_ptr());
            let start = f(b"GdiplusStartup\0"); if start.is_null() { return None; }
            #[repr(C)] struct Input { version: u32, callback: *const c_void, no_thread: i32, no_codecs: i32 }
            let startup: unsafe extern "system" fn(*mut usize, *const Input, *mut c_void) -> i32 = std::mem::transmute(start);
            let mut token = 0usize; if startup(&mut token, &Input { version: 1, callback: null(), no_thread: 0, no_codecs: 1 }, null_mut()) != 0 { return None; }
            let names: [&[u8]; 22] = [b"GdipCreateFromHDC\0", b"GdipSetSmoothingMode\0", b"GdipDeleteGraphics\0", b"GdipCreatePath\0", b"GdipAddPathArc\0", b"GdipClosePathFigure\0", b"GdipDeletePath\0", b"GdipCreateSolidFill\0", b"GdipDeleteBrush\0", b"GdipFillPath\0", b"GdipCreatePen1\0", b"GdipDeletePen\0", b"GdipDrawPath\0", b"GdipDrawLine\0", b"GdipFillEllipse\0", b"GdipSetPenLineCap197819\0", b"GdipAddPathPolygon\0", b"GdipCreateLineBrush\0", b"GdipAddPathLine\0", b"GdipAddPathBezier\0", b"GdipStartPathFigure\0", b"GdipSetPenLineJoin\0"];
            let p: Vec<Obj> = names.iter().map(|n| f(n)).collect();
            if p.iter().any(|x| x.is_null()) { return None; }
            let t = |i: usize| p[i];
            *(&raw mut GDIP) = Some(Gdip { from_hdc: std::mem::transmute(t(0)), smoothing: std::mem::transmute(t(1)), del_graphics: std::mem::transmute(t(2)), path: std::mem::transmute(t(3)), arc: std::mem::transmute(t(4)), close: std::mem::transmute(t(5)), del_path: std::mem::transmute(t(6)), fill_brush: std::mem::transmute(t(7)), del_brush: std::mem::transmute(t(8)), fill_path: std::mem::transmute(t(9)), pen: std::mem::transmute(t(10)), del_pen: std::mem::transmute(t(11)), draw_path: std::mem::transmute(t(12)), line: std::mem::transmute(t(13)), ellipse: std::mem::transmute(t(14)), caps: std::mem::transmute(t(15)), polygon: std::mem::transmute(t(16)), line_brush: std::mem::transmute(t(17)), path_line: std::mem::transmute(t(18)), path_bezier: std::mem::transmute(t(19)), start_figure: std::mem::transmute(t(20)), join: std::mem::transmute(t(21)) });
        }
        (*(&raw const GDIP)).as_ref()
    }
}
fn argb(colorref: u32, alpha: u8) -> u32 { (alpha as u32) << 24 | (colorref & 0xFF) << 16 | (colorref & 0xFF00) | (colorref >> 16 & 0xFF) }
// A rounded rectangle filled and/or outlined (COLORREFs), antialiased. Falls back to GDI if GDI+ is unavailable.
// GDI+ anti-aliasing samples an eighth of a pixel off-centre, so rounded ends sagged about a pixel at the bottom. This shift makes a
// shape's top and bottom mirror each other (measured at 100, 125 and 150 % scaling).
pub const AA_CENTRE: f32 = -0.125;
pub unsafe fn round_rect(dc: Obj, r: &Rect, radius: f32, fill: Option<u32>, stroke: Option<(u32, f32)>) {
    unsafe {
        let Some(g) = gdip() else { if let Some(c) = fill { let b = CreateSolidBrush(c); FillRect(dc, r, b); DeleteObject(b); } return };
        let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let inset = stroke.map_or(0.0, |s| s.1 / 2.0);
        let (x, y, w, h) = (r.left as f32 + inset + AA_CENTRE, r.top as f32 + inset + AA_CENTRE, (r.right - r.left) as f32 - inset * 2.0 - 0.01, (r.bottom - r.top) as f32 - inset * 2.0 - 0.01);
        let d = (radius * 2.0).min(w).min(h).max(0.1);
        let mut path: G = null_mut(); (g.path)(0, &mut path);
        (g.arc)(path, x, y, d, d, 180.0, 90.0); (g.arc)(path, x + w - d, y, d, d, 270.0, 90.0); (g.arc)(path, x + w - d, y + h - d, d, d, 0.0, 90.0); (g.arc)(path, x, y + h - d, d, d, 90.0, 90.0); (g.close)(path);
        if let Some(c) = fill { let mut b: G = null_mut(); (g.fill_brush)(argb(c, 255), &mut b); (g.fill_path)(gr, b, path); (g.del_brush)(b); }
        if let Some((c, wd)) = stroke { let mut p: G = null_mut(); (g.pen)(argb(c, 255), wd, 2, &mut p); (g.draw_path)(gr, p, path); (g.del_pen)(p); }
        (g.del_path)(path); (g.del_graphics)(gr);
    }
}
/// Keeps drawing inside `r` with rounded corners, until the caller restores the DC.
pub unsafe fn clip_round(dc: Obj, r: &crate::Rect, radius: f32) {
    #[link(name = "gdi32")] unsafe extern "system" { fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> Obj; fn ExtSelectClipRgn(dc: Obj, rgn: Obj, mode: i32) -> i32; }
    unsafe { let d = (radius * 2.0).round() as i32; let region = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, d, d); if !region.is_null() { ExtSelectClipRgn(dc, region, 1); DeleteObject(region); } } // RGN_AND
}
pub unsafe fn ellipse(dc: Obj, x: f32, y: f32, w: f32, h: f32, fill: u32) {
    unsafe { let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4); let mut b: G = null_mut(); (g.fill_brush)(argb(fill, 255), &mut b); (g.ellipse)(gr, b, x, y, w, h); (g.del_brush)(b); (g.del_graphics)(gr); }
}
// Raijin's own icons (icons.rs): a faint round badge (centre, radius) in `color`, then each shape stroked in round caps and joins, or
// filled. False when GDI+ is unavailable, so the caller draws the font glyph instead.
pub unsafe fn vector(dc: Obj, badge: (f32, f32, f32, u32, u8), shapes: &[(bool, Vec<crate::icons::Seg>)], width: f32, color: u32) -> bool {
    unsafe {
        use crate::icons::Seg;
        let Some(g) = gdip() else { return false }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return false; } (g.smoothing)(gr, 4);
        let mut b: G = null_mut(); (g.fill_brush)(argb(badge.3, badge.4), &mut b); (g.ellipse)(gr, b, badge.0 - badge.2, badge.1 - badge.2, badge.2 * 2.0, badge.2 * 2.0); (g.del_brush)(b);
        let mut fill: G = null_mut(); (g.fill_brush)(argb(color, 255), &mut fill);
        let mut pen: G = null_mut(); (g.pen)(argb(color, 255), width, 2, &mut pen); (g.caps)(pen, 2, 2, 2); (g.join)(pen, 2);
        for (filled, segs) in shapes {
            let mut path: G = null_mut(); (g.path)(0, &mut path); let mut at = (0.0f32, 0.0f32);
            for s in segs { match *s {
                Seg::Move(x, y) => { (g.start_figure)(path); at = (x, y); }
                Seg::Line(x, y) => { (g.path_line)(path, at.0, at.1, x, y); at = (x, y); }
                Seg::Cubic(a, b2, c, d, x, y) => { (g.path_bezier)(path, at.0, at.1, a, b2, c, d, x, y); at = (x, y); }
                Seg::Close => { (g.close)(path); }
            } }
            if *filled { (g.fill_path)(gr, fill, path); } else { (g.draw_path)(gr, pen, path); }
            (g.del_path)(path);
        }
        (g.del_pen)(pen); (g.del_brush)(fill); (g.del_graphics)(gr); true
    }
}
// A polyline in round caps (check marks, chevrons).
pub unsafe fn lines(dc: Obj, points: &[(f32, f32)], color: u32, width: f32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let mut p: G = null_mut(); (g.pen)(argb(color, 255), width, 2, &mut p); (g.caps)(p, 2, 2, 2);
        for w in points.windows(2) { (g.line)(gr, p, w[0].0, w[0].1, w[1].0, w[1].1); }
        (g.del_pen)(p); (g.del_graphics)(gr);
    }
}
// A soft radial glow (CSS radial-gradient to transparent): concentric translucent discs, strongest in the middle.
pub unsafe fn glow(dc: Obj, cx: f32, cy: f32, radius: f32, color: u32, peak_alpha: f32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        const STEPS: usize = 24;
        let alpha = ((peak_alpha * 255.0) / STEPS as f32).round().clamp(1.0, 255.0) as u8;
        let mut b: G = null_mut(); (g.fill_brush)(argb(color, alpha), &mut b);
        for k in 0..STEPS { let r = radius * (1.0 - k as f32 / STEPS as f32); (g.ellipse)(gr, b, cx - r, cy - r, r * 2.0, r * 2.0); }
        (g.del_brush)(b); (g.del_graphics)(gr);
    }
}
// The same glow with exact accumulation: one translucent disc per 1/255 of peak alpha, so the centre reaches exactly `peak_alpha` (a CSS radial-gradient from rgba(c, peak) to transparent).
/// An oval glow (rx wide, ry tall) fading from its centre: the Raijin lightning glow behind wide shapes such as the new-tab search field.
pub unsafe fn glow_oval(dc: Obj, cx: f32, cy: f32, rx: f32, ry: f32, color: u32, peak_alpha: f32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        const STEPS: usize = 24;
        let alpha = ((peak_alpha * 255.0) / STEPS as f32).round().clamp(1.0, 255.0) as u8;
        let mut b: G = null_mut(); (g.fill_brush)(argb(color, alpha), &mut b);
        for k in 0..STEPS { let f = 1.0 - k as f32 / STEPS as f32; (g.ellipse)(gr, b, cx - rx * f, cy - ry * f, rx * f * 2.0, ry * f * 2.0); }
        (g.del_brush)(b); (g.del_graphics)(gr);
    }
}
pub unsafe fn glow_exact(dc: Obj, cx: f32, cy: f32, radius: f32, color: u32, peak_alpha: f32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let steps = ((peak_alpha * 255.0).round() as usize).clamp(1, 255);
        let mut b: G = null_mut(); (g.fill_brush)(argb(color, 1), &mut b);
        for k in 0..steps { let r = radius * (1.0 - k as f32 / steps as f32); (g.ellipse)(gr, b, cx - r, cy - r, r * 2.0, r * 2.0); }
        (g.del_brush)(b); (g.del_graphics)(gr);
    }
}
pub unsafe fn page_panel(dc: Obj, rect: &Rect, fill: u32) {
    unsafe { round_rect(dc, rect, 12.0 * crate::app().scale, Some(fill), Some((crate::theme::line(), 1.0))); }
}

// A rounded rectangle filled with a left-to-right gradient between two ARGB colours (the new-tab search ring).
pub unsafe fn round_rect_gradient(dc: Obj, r: &Rect, radius: f32, from: u32, to: u32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32 - 0.01, (r.bottom - r.top) as f32 - 0.01);
        let d = (radius * 2.0).min(w).min(h).max(0.1);
        let mut path: G = null_mut(); (g.path)(0, &mut path);
        (g.arc)(path, x, y, d, d, 180.0, 90.0); (g.arc)(path, x + w - d, y, d, d, 270.0, 90.0); (g.arc)(path, x + w - d, y + h - d, d, d, 0.0, 90.0); (g.arc)(path, x, y + h - d, d, d, 90.0, 90.0); (g.close)(path);
        let mut b: G = null_mut(); (g.line_brush)(&[x, y], &[x + w, y], from, to, 0, &mut b); (g.fill_path)(gr, b, path); (g.del_brush)(b);
        (g.del_path)(path); (g.del_graphics)(gr);
    }
}
// --- Extra GDI+ calls for the welcome (ADR 0060): ring outline and the embedded brand mark (PNG), loaded on first use ----------
struct Extra { draw_ellipse: unsafe extern "system" fn(G, G, f32, f32, f32, f32) -> i32, from_stream: unsafe extern "system" fn(Obj, *mut G) -> i32, draw_image: unsafe extern "system" fn(G, G, f32, f32, f32, f32) -> i32, interpolation: unsafe extern "system" fn(G, i32) -> i32, draw_arc: unsafe extern "system" fn(G, G, f32, f32, f32, f32, f32, f32) -> i32 }
static mut EXTRA: Option<Extra> = None;
fn extra() -> Option<&'static Extra> {
    unsafe {
        gdip()?;
        if (*(&raw const EXTRA)).is_none() {
            let m = LoadLibraryExW(wide("gdiplus.dll").as_ptr(), null_mut(), 0x800); if m.is_null() { return None; }
            let p: Vec<Obj> = [&b"GdipDrawEllipse\0"[..], b"GdipCreateBitmapFromStream\0", b"GdipDrawImageRect\0", b"GdipSetInterpolationMode\0", b"GdipDrawArc\0"].iter().map(|n| GetProcAddress(m, n.as_ptr())).collect();
            if p.iter().any(|x| x.is_null()) { return None; }
            *(&raw mut EXTRA) = Some(Extra { draw_ellipse: std::mem::transmute(p[0]), from_stream: std::mem::transmute(p[1]), draw_image: std::mem::transmute(p[2]), interpolation: std::mem::transmute(p[3]), draw_arc: std::mem::transmute(p[4]) });
        }
        (*(&raw const EXTRA)).as_ref()
    }
}
// A circle outline (the welcome's done ring).
pub unsafe fn ring(dc: Obj, x: f32, y: f32, d: f32, color: u32, width: f32) {
    unsafe {
        let (Some(g), Some(e)) = (gdip(), extra()) else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let mut p: G = null_mut(); (g.pen)(argb(color, 255), width, 2, &mut p); (e.draw_ellipse)(gr, p, x + width / 2.0, y + width / 2.0, d - width, d - width); (g.del_pen)(p); (g.del_graphics)(gr);
    }
}
// The first `fraction` (0 to 1) of the ring, clockwise from the top, like WPF's animated stroke dash offset on the final Welcome page.
pub unsafe fn ring_sweep(dc: Obj, x: f32, y: f32, d: f32, color: u32, width: f32, fraction: f32) {
    unsafe {
        if fraction >= 1.0 { ring(dc, x, y, d, color, width); return; } if fraction <= 0.0 { return; }
        let (Some(g), Some(e)) = (gdip(), extra()) else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let mut p: G = null_mut(); (g.pen)(argb(color, 255), width, 2, &mut p); (e.draw_arc)(gr, p, x + width / 2.0, y + width / 2.0, d - width, d - width, -90.0, 360.0 * fraction); (g.del_pen)(p); (g.del_graphics)(gr);
    }
}
// A PNG drawn at (x, y, w, h), high-quality scaling, decoded once and kept for the process.
pub unsafe fn png(dc: Obj, data: &'static [u8], x: f32, y: f32, w: f32, h: f32) {
    unsafe {
        static mut IMAGE: G = null_mut();
        let (Some(g), Some(e)) = (gdip(), extra()) else { return };
        if IMAGE.is_null() {
            #[link(name = "kernel32")] unsafe extern "system" { fn GlobalAlloc(flags: u32, n: usize) -> Obj; fn GlobalLock(h: Obj) -> *mut u8; fn GlobalUnlock(h: Obj) -> i32; }
            #[link(name = "ole32")] unsafe extern "system" { fn CreateStreamOnHGlobal(h: Obj, delete: i32, out: *mut Obj) -> i32; }
            let global = GlobalAlloc(2, data.len()); if global.is_null() { return; } // GMEM_MOVEABLE
            let p = GlobalLock(global); if p.is_null() { return; } std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len()); GlobalUnlock(global);
            let mut stream: Obj = null_mut(); if CreateStreamOnHGlobal(global, 1, &mut stream) != 0 { return; }
            let mut img: G = null_mut(); if (e.from_stream)(stream, &mut img) != 0 { return; } IMAGE = img; // The image keeps reading its stream: both live with the process
        }
        let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4); (e.interpolation)(gr, 7); // HighQualityBicubic
        (e.draw_image)(gr, IMAGE, x, y, w, h); (g.del_graphics)(gr);
    }
}
// The WPF toggle switch (dark mode popup): a 40x22 pill, accent when on, with a white knob.
pub unsafe fn toggle(dc: Obj, x: i32, y: i32, scale: f32, on: bool, enabled: bool) {
    unsafe {
        let (w, h) = ((40.0 * scale) as i32, (22.0 * scale) as i32);
        let r = Rect { left: x, top: y, right: x + w, bottom: y + h };
        let accent = if enabled { crate::theme::fill() } else { crate::theme::disabled() };
        if on { round_rect(dc, &r, h as f32 / 2.0, Some(accent), None); } else { round_rect(dc, &r, h as f32 / 2.0, Some(crate::theme::input()), Some((crate::theme::muted(), 1.2 * scale))); }
        let k = h as f32 - 8.0 * scale; let kx = if on { (x + w) as f32 - 4.0 * scale - k } else { x as f32 + 4.0 * scale };
        ellipse(dc, kx, y as f32 + 4.0 * scale, k, k, if on { 0xFFFFFF } else { crate::theme::muted() });
    }
}

/// Ask for WM_MOUSELEAVE once the pointer leaves `h`, so a hover highlight never stays behind.
pub unsafe fn track_leave(h: Obj) { unsafe { let mut t = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32, flags: 2, hwnd: h, hover: 0 }; TrackMouseEvent(&mut t); } }
// Windows 11 rounds a top-level window (popups, panels) and draws its thin border and shadow; the theme sets its dark frame.
// Returns whether Windows accepted the rounding (Windows 11); Windows 10 has no such attribute.
pub unsafe fn round_window(h: Obj) -> bool {
    unsafe {
        let dwm = GetProcAddress(LoadLibraryExW(wide("dwmapi.dll").as_ptr(), null_mut(), 0x800), b"DwmSetWindowAttribute\0".as_ptr());
        if dwm.is_null() { return false; }
        let set: unsafe extern "system" fn(Obj, u32, *const c_void, u32) -> i32 = std::mem::transmute(dwm);
        let round = 2i32; let rounded = set(h, 33, &round as *const i32 as *const c_void, 4) == 0; // DWMWA_WINDOW_CORNER_PREFERENCE: round
        let dark = crate::theme::dark() as i32; set(h, 20, &dark as *const i32 as *const c_void, 4);
        let border = crate::theme::line(); set(h, 34, &border as *const u32 as *const c_void, 4); // DWMWA_BORDER_COLOR
        rounded
    }
}
// --- Styled standard controls -------------------------------------------------------------------------------------------
const PROP: &str = "RaijinUiProc";
static mut HOT: Obj = null_mut();
fn class_of(h: Obj) -> String { let mut b = [0u16; 32]; let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), 32) }; String::from_utf16_lossy(&b[..n.max(0) as usize]) }
fn text_of(h: Obj) -> Vec<u16> { let mut b = vec![0u16; 1024]; let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), 1024) }; b.truncate(n.max(0) as usize); b }
#[cfg(feature = "fault-injection")] pub static mut TEST_SCALE: f32 = 0.0; // Test builds only: the scale set by test-dpi, for the controls inside the main window
fn scale_of(h: Obj) -> f32 {
    #[cfg(feature = "fault-injection")] unsafe { if TEST_SCALE > 0.0 && GetAncestor(h, 2) == crate::app().main { return TEST_SCALE; } } // GA_ROOT
    unsafe { GetDpiForWindow(h) as f32 / 96.0 }.max(1.0)
}
#[derive(Clone, Copy, PartialEq)] enum Kind { Push, Default, Check, Radio, Combo, Edit, List, Other }
fn kind(h: Obj) -> Kind {
    let style = unsafe { GetWindowLongPtrW(h, -16) } as u32;
    match class_of(h).to_ascii_lowercase().as_str() {
        "button" => match style & 0xF { 0 => Kind::Push, 1 => Kind::Default, 2 | 3 | 5 | 6 => Kind::Check, 4 | 9 => Kind::Radio, _ => Kind::Other },
        "combobox" if style & 3 == 3 => Kind::Combo,
        // A flyout's body (dialogs::flyout_template: control 101 of a dialog without a title bar) reads as plain text, as Edge's prompts do.
        "edit" if unsafe { GetWindowLongPtrW(h, -12) } == crate::dialogs::FLYOUT_BODY as isize && unsafe { GetWindowLongPtrW(GetParent(h), -16) } as u32 & 0x00C0_0000 != 0x00C0_0000 => Kind::Other, // WS_CAPTION is WS_BORDER|WS_DLGFRAME; flyouts have only the border
        "edit" => Kind::Edit,
        "listbox" if style & 0x30 == 0 => Kind::List, // Owner-drawn lists (LBS_OWNERDRAWFIXED/VARIABLE, the Extensions cards) paint their own rows
        _ => Kind::Other,
    }
}
// Gives every standard control of a dialog (and nested windows) the modern style. Safe to call more than once.
pub unsafe fn style(parent: Obj) {
    unsafe {
        unsafe extern "system" fn each(h: Obj, _: isize) -> i32 { unsafe { style_one(h); } 1 }
        EnumChildWindows(parent, each, 0);
    }
}
// Read back the actual standard edit cue for the opt-in fixture state channel.
pub unsafe fn cue_banner(edit: Obj) -> String {
    unsafe {
        let mut text = [0u16; 256];
        if SendMessageW(edit, 0x1502, text.as_mut_ptr() as usize, text.len() as isize) == 0 { return String::new(); }
        String::from_utf16_lossy(&text[..text.iter().position(|c| *c == 0).unwrap_or(text.len())])
    }
}
const SWITCH:&str="RaijinSwitch";
// Keep the system checkbox state, keyboard behavior and accessibility provider.
pub unsafe fn style_switch(h:Obj){unsafe{SetPropW(h,wide(SWITCH).as_ptr(),1usize as Obj);style_one(h);InvalidateRect(h,null(),0);}}
pub unsafe fn style_switch_with_state(h: Obj) {
    unsafe { SetPropW(h, wide(SWITCH).as_ptr(), 2usize as Obj); style_one(h); InvalidateRect(h, null(), 0); }
}
const PAGE_LINK: &str = "RaijinPageLink";
pub unsafe fn style_page_link(h: Obj, glyph: u16) {
    unsafe {
        SetPropW(h, wide(PAGE_LINK).as_ptr(), usize::from(glyph) as Obj);
        style_one(h);
    }
}
const SWATCH:&str="RaijinSwatch";
// A colour choice (the Kumo editor): the radio button is drawn as a large dot in `colour` (a COLORREF); its name stays the accessible name.
pub unsafe fn set_swatch(h:Obj,colour:u32){unsafe{SetPropW(h,wide(SWATCH).as_ptr(),(colour as usize|1<<32) as Obj);InvalidateRect(h,null(),0);}}
unsafe fn swatch(h:Obj)->Option<u32>{unsafe{let v=GetPropW(h,wide(SWATCH).as_ptr()) as usize;(v!=0).then_some(v as u32)}}
const ROW:&str="RaijinChoiceRow";
// A choice drawn as a full-width rounded row (Import's sources): a radio dot, the name and "Selected" on the chosen row.
pub unsafe fn style_choice_row(h:Obj){unsafe{SetPropW(h,wide(ROW).as_ptr(),1usize as Obj);style_one(h);InvalidateRect(h,null(),0);}}
const CARD:&str="RaijinThemeCard";
// A theme radio button drawn as a preview card (Settings > Appearance); it stays a radio button for keys, focus and screen readers.
pub unsafe fn style_theme_card(h:Obj,theme:usize){unsafe{SetPropW(h,wide(CARD).as_ptr(),(theme+1) as Obj);style_one(h);InvalidateRect(h,null(),0);}}
const BARE: &str = "RaijinBareEdit";
// An input that sits inside a frame its page paints (the Settings search): no outline of its own.
pub unsafe fn bare_edit(h: Obj) { unsafe { SetPropW(h, wide(BARE).as_ptr(), 1usize as Obj); } }
pub unsafe fn style_one(h: Obj) {
    unsafe {
        let k = kind(h); if k == Kind::Other || !GetPropW(h, wide(BARE).as_ptr()).is_null() { return; }
        // Scroll bars follow the theme (Windows' own dark style; light themes keep the normal one). Before the once-only guard,
        // so restyling after a theme switch updates them too.
        let scroll_theme = if crate::theme::dark() { "DarkMode_Explorer" } else { "Explorer" };
        if k == Kind::List || (k == Kind::Edit && GetWindowLongPtrW(h, -16) as u32 & 0x0004 != 0) { crate::settings::set_theme(h, scroll_theme); } // ES_MULTILINE
        if !GetPropW(h, wide(PROP).as_ptr()).is_null() { return; }
        let old = SetWindowLongPtrW(h, -4, proc_ as *const () as usize as isize);
        SetPropW(h, wide(PROP).as_ptr(), old as Obj);
        // No window regions: a region is all-or-nothing per pixel, so it cut the antialiased outline and left stubs of the system
        // border at every corner (the jagged "20:00" boxes). Inputs and lists draw their own smooth frame instead (see frame()).
        SetWindowRgn(h, null_mut(), 1);
        if k == Kind::Edit { let m = (6.0 * scale_of(h)) as isize; SendMessageW(h, 0x00D3, 3, m | m << 16); } // EM_SETMARGINS: breathing room inside inputs
        if k == Kind::List { let row = (28.0 * scale_of(h)).round() as isize; if SendMessageW(h, 0x01A1, 0, 0) < row { SendMessageW(h, 0x01A0, 0, row); } } // LB_GETITEMHEIGHT / LB_SETITEMHEIGHT: WPF-like row height
        if matches!(k, Kind::Edit | Kind::List) { SetWindowPos(h, null_mut(), 0, 0, 0, 0, 0x0037); }
        if k == Kind::Combo { // The open list of a drop-down is its own top-level window: Windows 11 rounds it and draws a clean border.
            #[repr(C)] struct ComboInfo { size: u32, item: Rect, button: Rect, state: u32, combo: Obj, edit: Obj, list: Obj }
            #[link(name = "user32")] unsafe extern "system" { fn GetComboBoxInfo(h: Obj, i: *mut ComboInfo) -> i32; }
            let mut info: ComboInfo = std::mem::zeroed(); info.size = std::mem::size_of::<ComboInfo>() as u32;
            if GetComboBoxInfo(h, &mut info) != 0 && !info.list.is_null() { round_window(info.list); crate::settings::set_theme(info.list, scroll_theme); }
        } // SWP_FRAMECHANGED|NOMOVE|NOSIZE|NOZORDER|NOACTIVATE: take the new frame now
        InvalidateRect(h, null(), 1);
    }
}
// An empty input's placeholder, drawn where the input puts its text, in the theme's secondary text colour (readable on every
// theme; Windows draws cue banners in a fixed grey that was faint on the dark fields). Only while the input is empty, so typing,
// selection and the caret stay the input's own; BeginPaint/EndPaint hide and restore the caret.
unsafe fn paint_cue(h: Obj, dc: Obj, cue: &str) {
    unsafe {
        let (_, field) = colors(h, dc, Kind::Edit);
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c);
        let brush = CreateSolidBrush(field); FillRect(dc, &c, brush); DeleteObject(brush);
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; SendMessageW(h, 0x00B2, 0, &mut r as *mut Rect as isize); // EM_GETRECT: the text area
        let font = SendMessageW(h, 0x0031, 0, 0) as Obj; let old = if font.is_null() { null_mut() } else { SelectObject(dc, font) }; // WM_GETFONT
        SetBkMode(dc, 1); SetTextColor(dc, crate::theme::muted());
        let style = GetWindowLongPtrW(h, -16) as u32;
        let align = match style & 3 { 1 => 0x1, 2 => 0x2, _ => 0 }; // ES_CENTER/ES_RIGHT -> DT_CENTER/DT_RIGHT
        let lines = if style & 0x0004 != 0 { 0x10 } else { 0x20 | 0x8000 }; // multi-line: DT_WORDBREAK; else DT_SINGLELINE|DT_END_ELLIPSIS
        DrawTextW(dc, wide(cue).as_ptr(), -1, &mut r, align | lines | 0x800); // DT_NOPREFIX
        if !old.is_null() { SelectObject(dc, old); }
    }
}
// Inputs that draw their own frame (the page search boxes, the new tab search) keep their own handling and get only the readable
// placeholder: a small subclass that paints it while the input is empty and passes everything else through.
const CUE: &str = "RaijinCue";
pub unsafe fn readable_cue(h: Obj) {
    unsafe {
        if h.is_null() || !GetPropW(h, wide(CUE).as_ptr()).is_null() || !GetPropW(h, wide(PROP).as_ptr()).is_null() { return; }
        let old = SetWindowLongPtrW(h, -4, cue_proc as *const () as usize as isize);
        if old == 0 { return; }
        SetPropW(h, wide(CUE).as_ptr(), old as Obj); InvalidateRect(h, null(), 1);
    }
}
unsafe extern "system" fn cue_proc(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        let old = GetPropW(h, wide(CUE).as_ptr()) as isize;
        if old == 0 { return 0; }
        if m == 0x0082 { RemovePropW(h, wide(CUE).as_ptr()); RemovePropW(h, wide(BARE).as_ptr()); SetWindowLongPtrW(h, -4, old); return CallWindowProcW(old, h, m, w, l); } // WM_NCDESTROY
        if matches!(m, 0x000F | 0x0318) && SendMessageW(h, 0x000E, 0, 0) == 0 {
            let cue = cue_banner(h);
            if !cue.is_empty() {
                let mut ps: PaintStruct = std::mem::zeroed();
                let dc = if m == 0x000F { BeginPaint(h, &mut ps) } else { w as Obj };
                paint_cue(h, dc, &cue);
                if m == 0x000F { EndPaint(h, &ps); }
                return 0;
            }
        }
        CallWindowProcW(old, h, m, w, l)
    }
}
// Window-space rectangle of the client area (inside the frame we draw).
unsafe fn client_in_window(h: Obj) -> (Rect, Rect) {
    unsafe {
        let mut w = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetWindowRect(h, &mut w);
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c);
        let mut o = [0, 0]; crate::win32::client_to_screen(h, &mut o);
        let (x, y) = (o[0] - w.left, o[1] - w.top);
        (Rect { left: 0, top: 0, right: w.right - w.left, bottom: w.bottom - w.top }, Rect { left: x, top: y, right: x + c.right, bottom: y + c.bottom })
    }
}
// The colour the parent paints behind the control, and the control's own field colour.
unsafe fn colors(h: Obj, dc: Obj, k: Kind) -> (u32, u32) {
    unsafe {
        #[repr(C)] struct LogBrush { style: u32, color: u32, hatch: usize }
        let solid = |b: Obj, fallback: u32| { let mut lb = LogBrush { style: 1, color: fallback, hatch: 0 }; if b.is_null() || GetObjectW(b, std::mem::size_of::<LogBrush>() as i32, &mut lb as *mut LogBrush as *mut c_void) == 0 || lb.style != 0 { fallback } else { lb.color } };
        let parent = GetParent(h);
        let outside = solid(SendMessageW(parent, 0x0135, dc as usize, h as isize) as Obj, crate::theme::surface()); // WM_CTLCOLORBTN: the card/page behind
        let style = GetWindowLongPtrW(h, -16) as u32;
        let message = if k == Kind::List { 0x0134 } else if style & 0x0800 != 0 || IsWindowEnabled(h) == 0 { 0x0138 } else { 0x0133 }; // LISTBOX / STATIC (read-only, disabled) / EDIT
        let field = solid(SendMessageW(parent, message, dc as usize, h as isize) as Obj, crate::theme::input());
        (outside, field)
    }
}
// Paints the area outside a rounded rectangle (its four corners) in one colour, antialiased, so a square window reads as rounded.
unsafe fn fill_corners(dc: Obj, w: f32, h: f32, radius: f32, color: u32) {
    unsafe {
        let Some(g) = gdip() else { return }; let mut gr: G = null_mut(); if (g.from_hdc)(dc, &mut gr) != 0 { return; } (g.smoothing)(gr, 4);
        let mut path: G = null_mut(); (g.path)(0, &mut path); // FillModeAlternate: the rectangle minus the rounded shape
        let pts = [[-1.0, -1.0], [w + 1.0, -1.0], [w + 1.0, h + 1.0], [-1.0, h + 1.0]]; (g.polygon)(path, pts.as_ptr(), 4);
        let (x, y, ww, hh) = (0.0, 0.0, w - 0.01, h - 0.01); let d = (radius * 2.0).min(ww).min(hh).max(0.1);
        (g.arc)(path, x, y, d, d, 180.0, 90.0); (g.arc)(path, x + ww - d, y, d, d, 270.0, 90.0); (g.arc)(path, x + ww - d, y + hh - d, d, d, 0.0, 90.0); (g.arc)(path, x, y + hh - d, d, d, 90.0, 90.0); (g.close)(path);
        let mut b: G = null_mut(); (g.fill_brush)(argb(color, 255), &mut b); (g.fill_path)(gr, b, path); (g.del_brush)(b);
        (g.del_path)(path); (g.del_graphics)(gr);
    }
}
// WM_NCCALCSIZE for inputs: an even frame all round, and single-line text centred vertically (as WPF's TextBox).
unsafe fn edit_frame_size(h: Obj, r: &mut Rect) {
    unsafe {
        let s = scale_of(h); let pad = (3.0 * s).round() as i32;
        let single = GetWindowLongPtrW(h, -16) as u32 & 0x4 == 0; // not ES_MULTILINE
        let mut v = pad;
        if single {
            let dc = GetDC(h); let font = SendMessageW(h, 0x0031, 0, 0) as Obj; let old = if font.is_null() { null_mut() } else { SelectObject(dc, font) };
            let mut m = Rect { left: 0, top: 0, right: 100, bottom: 0 }; DrawTextW(dc, wide("Ag").as_ptr(), 2, &mut m, 0x400 | 0x20); // CALCRECT|SINGLELINE
            if !old.is_null() { SelectObject(dc, old); } ReleaseDC(h, dc);
            v = (((r.bottom - r.top) - (m.bottom - m.top)) / 2).max(pad);
        }
        r.left += pad; r.right -= pad; r.top += v; r.bottom -= v;
        if r.right < r.left { r.right = r.left; } if r.bottom < r.top { r.bottom = r.top; }
    }
}
// The frame of an input or list: field colour inside a smooth 6 px rounded outline, the card colour outside it.
unsafe fn frame(h: Obj, k: Kind) {
    unsafe {
        let wdc = GetWindowDC(h); if wdc.is_null() { return; }
        let (whole, client) = client_in_window(h); let (w, ht) = (whole.right.max(1), whole.bottom.max(1));
        let s = scale_of(h); let focus = GetFocus() == h; let hot = HOT == h;
        let border = if focus { crate::theme::fill() } else if hot { crate::theme::muted() } else { crate::theme::line() };
        let dc = CreateCompatibleDC(wdc); let bmp = CreateCompatibleBitmap(wdc, w, ht); let old = SelectObject(dc, bmp);
        let (outside, field) = colors(h, dc, k);
        if k == Kind::List { BitBlt(dc, 0, 0, w, ht, wdc, 0, 0, 0x00CC0020); } // Keep the scroll bar the default frame just drew
        let fb = CreateSolidBrush(field);
        if k == Kind::Edit { FillRect(dc, &Rect { left: 0, top: 0, right: w, bottom: ht }, fb); }
        else { // Lists: only the thin border ring around client + scroll bar takes the field colour
            let ring = (2.0 * s).ceil() as i32;
            for r in [Rect { left: 0, top: 0, right: w, bottom: ring }, Rect { left: 0, top: ht - ring, right: w, bottom: ht }, Rect { left: 0, top: 0, right: ring, bottom: ht }, Rect { left: w - ring, top: 0, right: w, bottom: ht }] { FillRect(dc, &r, fb); }
        }
        DeleteObject(fb);
        let radius = 6.0 * s;
        fill_corners(dc, w as f32, ht as f32, radius, outside);
        round_rect(dc, &Rect { left: 0, top: 0, right: w, bottom: ht }, radius, None, Some((border, 1.0 * s)));
        let saved = SaveDC(wdc); ExcludeClipRect(wdc, client.left, client.top, client.right, client.bottom);
        BitBlt(wdc, 0, 0, w, ht, dc, 0, 0, 0x00CC0020); RestoreDC(wdc, saved);
        SelectObject(dc, old); DeleteObject(bmp); DeleteDC(dc); ReleaseDC(h, wdc);
    }
}
unsafe extern "system" fn proc_(h: Obj, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        let old = GetPropW(h, wide(PROP).as_ptr()) as isize;
        if old == 0 { return 0; }
        let k = kind(h);
        match m {
            0x0082 => { RemovePropW(h, wide(SWITCH).as_ptr()); RemovePropW(h, wide(BARE).as_ptr()); RemovePropW(h, wide(PAGE_LINK).as_ptr()); RemovePropW(h, wide(PROP).as_ptr()); SetWindowLongPtrW(h, -4, old); return CallWindowProcW(old, h, m, w, l); } // WM_NCDESTROY
            // WM_CTLCOLORLISTBOX: the open list of every drop-down in the theme's input colours, as in Settings. Windows asks the drop-down
            // first; a window that forgot to answer left the list white (Translate, the bookmark box).
            0x0134 if k == Kind::Combo => { crate::SetTextColor(w as Obj, crate::theme::input_text()); crate::SetBkColor(w as Obj, crate::theme::input()); return crate::theme::edit_brush() as isize; }
            0x000F | 0x0318 if k == Kind::List => { // Lists draw their rows (WPF ListBox look); the list keeps selection, scrolling and keys
                let mut ps: PaintStruct = std::mem::zeroed();
                let dc = if m == 0x000F { BeginPaint(h, &mut ps) } else { w as Obj };
                paint_list(h, dc);
                if m == 0x000F { EndPaint(h, &ps); }
                return 0;
            }
            0x0014 if k == Kind::List => return 1,
            0x0083 if k == Kind::Edit => { edit_frame_size(h, &mut *(l as *mut Rect)); return 0; } // WM_NCCALCSIZE: our own even frame
            0x0085 if k == Kind::Edit => { frame(h, k); return 0; } // WM_NCPAINT: the whole frame is ours
            0x0085 if k == Kind::List => { let r = CallWindowProcW(old, h, m, w, l); frame(h, k); return r; } // scroll bar by Windows, frame over it
            0x0007 | 0x0008 if matches!(k, Kind::Edit | Kind::List) => { let r = CallWindowProcW(old, h, m, w, l); RedrawWindow(h, null(), null_mut(), 0x0401); return r; } // Focus colour on the outline (RDW_INVALIDATE|RDW_FRAME)
            0x000F | 0x0318 if matches!(k, Kind::Push | Kind::Default | Kind::Check | Kind::Radio | Kind::Combo) => { // WM_PAINT / WM_PRINTCLIENT
                let mut ps: PaintStruct = std::mem::zeroed();
                let dc = if m == 0x000F { BeginPaint(h, &mut ps) } else { w as Obj };
                paint(h, dc, k);
                if m == 0x000F { EndPaint(h, &ps); }
                return 0;
            }
            0x0014 if matches!(k, Kind::Push | Kind::Default | Kind::Check | Kind::Radio | Kind::Combo) => return 1, // WM_ERASEBKGND: painted with the control
            0x000F | 0x0318 if k == Kind::Edit && SendMessageW(h, 0x000E, 0, 0) == 0 => { let cue = cue_banner(h); if !cue.is_empty() { // WM_PAINT / WM_PRINTCLIENT of an empty input with a placeholder
                let mut ps: PaintStruct = std::mem::zeroed();
                let dc = if m == 0x000F { BeginPaint(h, &mut ps) } else { w as Obj };
                paint_cue(h, dc, &cue);
                if m == 0x000F { EndPaint(h, &ps); }
                return 0;
            } }
            0x0200 => { if HOT != h { let old_hot = HOT; HOT = h; if !old_hot.is_null() { repaint_state(old_hot); } let mut t = TrackMouse { size: std::mem::size_of::<TrackMouse>() as u32, flags: 2, hwnd: h, hover: 0 }; TrackMouseEvent(&mut t); repaint_state(h); } } // WM_MOUSEMOVE: hover
            0x02A3 => { if HOT == h { HOT = null_mut(); } repaint_state(h); } // WM_MOUSELEAVE
            _ => {}
        }
        // Enabling, retitling or checking a classic button paints it straight to the screen in the system (white) style, which
        // flashed before our paint replaced it (owner, 2026-11-16: Extensions page). Hide those direct paints: redraw is off for the
        // call (only for a visible button, as turning redraw back on also shows the window), then ours is drawn.
        let quiet = matches!(k, Kind::Push | Kind::Default | Kind::Check | Kind::Radio) && matches!(m, 0x000A | 0x000C | 0x00F1 | 0x00F3) && GetWindowLongPtrW(h, -16) as u32 & 0x1000_0000 != 0;
        if quiet { CallWindowProcW(old, h, 0x000B, 0, 0); }
        let r = CallWindowProcW(old, h, m, w, l);
        if quiet { CallWindowProcW(old, h, 0x000B, 1, 0); }
        // Classic controls draw some state changes straight to the screen: repaint ours over them.
        if matches!(k, Kind::Push | Kind::Default | Kind::Check | Kind::Radio | Kind::Combo) && matches!(m, 0x00F1 | 0x00F3 | 0x0007 | 0x0008 | 0x000A | 0x0201 | 0x0202 | 0x0203 | 0x0100 | 0x0101 | 0x000C | 0x014E | 0x0111 | 0x0128) { InvalidateRect(h, null(), 0); }
        // A list also draws selection changes straight to the screen in places: repaint ours after anything that can move it.
        if k == Kind::List && (matches!(m, 0x0007 | 0x0008 | 0x0201 | 0x0202 | 0x0203 | 0x0100 | 0x0115 | 0x020A | 0x0180 | 0x0181 | 0x0182 | 0x0184 | 0x0185 | 0x0186 | 0x0197 | 0x019E) || (m == 0x0200 && w & 1 != 0)) { InvalidateRect(h, null(), 0); }
        r
    }
}
// A list's rows: comfortable height, the selection as a rounded theme-coloured pill, text in the theme colour (no system blue).
unsafe fn paint_list(h: Obj, target: Obj) {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c);
        let (cw, ch) = (c.right.max(1), c.bottom.max(1));
        let dc = CreateCompatibleDC(target); let bmp = CreateCompatibleBitmap(target, cw, ch); let old_bmp = SelectObject(dc, bmp);
        let (_, field) = colors(h, dc, Kind::List);
        let b = CreateSolidBrush(field); FillRect(dc, &c, b); DeleteObject(b);
        let font = SendMessageW(h, 0x0031, 0, 0) as Obj; let old_font = if font.is_null() { null_mut() } else { SelectObject(dc, font) };
        SetBkMode(dc, 1);
        let s = scale_of(h); let enabled = IsWindowEnabled(h) != 0; let focus = GetFocus() == h;
        let style = GetWindowLongPtrW(h, -16) as u32; let multi = style & (0x0008 | 0x0800) != 0; // LBS_MULTIPLESEL | LBS_EXTENDEDSEL
        let count = SendMessageW(h, 0x018B, 0, 0).max(0); let top = SendMessageW(h, 0x018E, 0, 0).max(0); // LB_GETCOUNT, LB_GETTOPINDEX
        let current = SendMessageW(h, 0x0188, 0, 0); let caret = SendMessageW(h, 0x019F, 0, 0); // LB_GETCURSEL, LB_GETCARETINDEX
        let mut i = top;
        while i < count {
            let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 };
            if SendMessageW(h, 0x0198, i as usize, &mut r as *mut Rect as isize) == -1 || r.top >= ch { break; } // LB_GETITEMRECT
            let selected = if multi { SendMessageW(h, 0x0187, i as usize, 0) > 0 } else { i == current }; // LB_GETSEL
            let pill = Rect { left: r.left + (4.0 * s) as i32, top: r.top + (1.0 * s) as i32, right: r.right - (4.0 * s) as i32, bottom: r.bottom - (1.0 * s) as i32 };
            if selected { round_rect(dc, &pill, 6.0 * s, Some(if enabled { crate::theme::selected() } else { crate::theme::input() }), None); }
            if focus && multi && i == caret { round_rect(dc, &pill, 6.0 * s, None, Some((crate::theme::accent(), 1.0 * s))); }
            let n = SendMessageW(h, 0x018A, i as usize, 0); // LB_GETTEXTLEN
            if n > 0 {
                let mut text = vec![0u16; n as usize + 1]; let got = SendMessageW(h, 0x0189, i as usize, text.as_mut_ptr() as isize).max(0) as usize; text.truncate(got); // LB_GETTEXT
                SetTextColor(dc, if enabled { crate::theme::text() } else { crate::theme::muted() });
                let mut tr = Rect { left: r.left + (12.0 * s) as i32, top: r.top, right: r.right - (10.0 * s) as i32, bottom: r.bottom };
                DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut tr, 0x4 | 0x20 | 0x8000 | 0x0800); // VCENTER|SINGLELINE|END_ELLIPSIS|NOPREFIX
            }
            i += 1;
        }
        if !old_font.is_null() { SelectObject(dc, old_font); }
        BitBlt(target, 0, 0, cw, ch, dc, 0, 0, 0x00CC0020);
        SelectObject(dc, old_bmp); DeleteObject(bmp); DeleteDC(dc);
    }
}
// Hover/leave: inputs and lists change only their outline (the frame), buttons repaint themselves.
unsafe fn repaint_state(h: Obj) { unsafe { if matches!(kind(h), Kind::Edit | Kind::List) { RedrawWindow(h, null(), null_mut(), 0x0401); } else { InvalidateRect(h, null(), 0); } } }
// Paints one control off-screen, then copies it in one step (no flicker).
// While a page scrolls, its window (WS_EX_COMPOSITED: flicker-free) repaints every control at every step although only their place changes.
// For that time each control's finished picture is kept and copied while everything it shows is the same; `keep_pictures(false)` frees them.
#[derive(PartialEq)] struct Look { size: (i32, i32), state: isize, pick: isize, flags: (bool, bool, bool), label: Vec<u16>, colors: [u32; 4] }
static mut PICTURES: Option<std::collections::HashMap<usize, (Look, Obj)>> = None;
pub fn keep_pictures(on: bool) {
    unsafe {
        let kept = &mut *(&raw mut PICTURES);
        if on { if kept.is_none() { *kept = Some(Default::default()); } } else if let Some(all) = kept.take() { for (_, (_, bmp)) in all { DeleteObject(bmp); } }
    }
}
unsafe fn look(h: Obj, k: Kind, size: (i32, i32)) -> Look {
    unsafe { Look { size, state: if k == Kind::Combo { 0 } else { SendMessageW(h, 0x00F2, 0, 0) }, pick: if k == Kind::Combo { SendMessageW(h, 0x0147, 0, 0) } else { 0 }, flags: (IsWindowEnabled(h) != 0, GetFocus() == h, HOT == h), label: text_of(h),
        colors: [crate::theme::app_bg(), crate::theme::surface(), crate::theme::accent(), crate::theme::text()] } }
}
unsafe fn paint(h: Obj, target: Obj, k: Kind) {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(h, &mut c);
        if c.right <= 0 || c.bottom <= 0 { return; } let (cw, ch) = (c.right, c.bottom); // A zero-size control (the protection cards' hidden switch) left one dark pixel on the page
        let keep = (*(&raw const PICTURES)).is_some().then(|| look(h, k, (cw, ch)));
        if let (Some(now), Some(all)) = (&keep, (*(&raw const PICTURES)).as_ref()) && let Some((then, bmp)) = all.get(&(h as usize)) && then == now {
            let dc = CreateCompatibleDC(target); let old = SelectObject(dc, *bmp); BitBlt(target, 0, 0, cw, ch, dc, 0, 0, 0x00CC0020); SelectObject(dc, old); DeleteDC(dc); return;
        }
        let dc = CreateCompatibleDC(target); let bmp = CreateCompatibleBitmap(target, cw, ch); let old_bmp = SelectObject(dc, bmp);
        // The parent's colours for this control (its card or page background and text).
        let brush = SendMessageW(GetParent(h), 0x0135, dc as usize, h as isize) as Obj; // WM_CTLCOLORBTN
        FillRect(dc, &c, if brush.is_null() { GetStockObject(0) } else { brush });
        let text = { let t = GetTextColor(dc); if t == 0 && crate::theme::dark() { crate::theme::text() } else { t } };
        let font = SendMessageW(h, 0x0031, 0, 0) as Obj; let old_font = if font.is_null() { null_mut() } else { SelectObject(dc, font) }; // WM_GETFONT
        SetBkMode(dc, 1);
        let s = scale_of(h); let enabled = IsWindowEnabled(h) != 0; let focus = GetFocus() == h; let hot = HOT == h;
        let state = SendMessageW(h, 0x00F2, 0, 0) as u32; // BM_GETSTATE
        let checked = state & 3 == 1; let pushed = state & 4 != 0;
        let label = text_of(h);
        let muted = crate::theme::muted();
        match k {
            Kind::Check if !GetPropW(h, wide(PAGE_LINK).as_ptr()).is_null() => {
                let fill = if checked { crate::theme::selected() }
                    else if hot { crate::theme::hover() } else { crate::theme::app_bg() };
                let border = focus.then(|| (crate::theme::accent(), s));
                round_rect(dc, &c, 9.0 * s, Some(fill), border);
                SetTextColor(dc, if checked { crate::theme::accent() } else { text });
                let pad = (12.0*s) as i32;
                let mut label_rect = Rect { left: pad, top: 0, right: cw - pad, bottom: ch };
                if cw >= (150.0*s) as i32 {
                    // The glyph sits on a small rounded tile, like the rows of the list pages (approved design, 2026-12-07).
                    let glyph = GetPropW(h, wide(PAGE_LINK).as_ptr()) as usize as u16;
                    let tile = ((28.0*s) as i32).min(ch - (4.0*s) as i32);
                    let tile_rect = Rect { left: pad-(4.0*s) as i32, top: (ch-tile)/2, right: pad-(4.0*s) as i32+tile, bottom: (ch-tile)/2+tile };
                    round_rect(dc, &tile_rect, 7.0 * s, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0)));
                    let old = crate::SelectObject(dc, cached_font((14.0*s) as i32, 400, "Segoe Fluent Icons"));
                    let mut icon_rect = Rect { ..tile_rect };
                    DrawTextW(dc, &glyph, 1, &mut icon_rect, 0x25);
                    crate::SelectObject(dc, old);
                    label_rect.left = tile_rect.right + (10.0*s) as i32;
                }
                // "Name\tcount": the count sits on the right in the muted colour (the Library menu).
                let tab = label.iter().position(|c| *c == 9);
                let name = tab.map_or(&label[..], |i| &label[..i]);
                if let Some(i) = tab {
                    let count = &label[i + 1..];
                    let old_color = crate::SetTextColor(dc, muted);
                    let mut count_rect = Rect { left: label_rect.left, top: 0, right: cw - pad, bottom: ch };
                    DrawTextW(dc, count.as_ptr(), count.len() as i32, &mut count_rect, 0x26);
                    crate::SetTextColor(dc, old_color);
                    label_rect.right -= (44.0*s) as i32;
                }
                DrawTextW(dc, name.as_ptr(), name.len() as i32, &mut label_rect, 0x8824);
            }
            Kind::Radio if !GetPropW(h, wide(CARD).as_ptr()).is_null() => {
                let theme = GetPropW(h, wide(CARD).as_ptr()) as usize - 1;
                if theme >= 100 { crate::settings::paint_added_card(dc, cw, ch, theme - 100, checked, hot, focus, s); } // An added store theme's card
                else { crate::settings::paint_theme_card(dc, cw, ch, theme, checked, hot, focus, s); }
            }
            Kind::Push | Kind::Default => {
                let primary = k == Kind::Default;
                let fill = if !enabled { crate::theme::input() } else if primary { if pushed { crate::theme::accent_pressed() } else if hot { crate::theme::accent_hover() } else { crate::theme::fill() } } else if pushed { crate::theme::pressed() } else if hot { crate::theme::hover() } else { crate::theme::surface() };
                // Focus reached with the keyboard (Windows shows focus cues: WM_QUERYUISTATE without UISF_HIDEFOCUS) gets the theme's
                // bright accent ring so it is easy to follow; focus left by a click keeps the quiet outline (2026-12-05 polish pass).
                let keyboard = focus && SendMessageW(h, 0x0129, 0, 0) & 1 == 0;
                round_rect(dc, &Rect { left: 0, top: 0, right: cw, bottom: ch }, ch as f32 / 2.0, Some(fill), if primary { None } else { Some((if keyboard { crate::theme::accent() } else if focus { crate::theme::fill() } else { crate::theme::line() }, 1.0 * s)) });
                if focus && primary { round_rect(dc, &Rect { left: 1, top: 1, right: cw - 1, bottom: ch - 1 }, (ch - 2) as f32 / 2.0, None, Some((0xFFFFFF, 1.0 * s))); }
                SetTextColor(dc, if !enabled { muted } else if primary { 0xFFFFFF } else { text });
                let mut r = Rect { left: 6, top: 0, right: cw - 6, bottom: ch }; DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut r, 0x1 | 0x4 | 0x20 | 0x8000); // CENTER|VCENTER|SINGLELINE|END_ELLIPSIS
            }
            Kind::Check if !GetPropW(h,wide(SWITCH).as_ptr()).is_null()=>{
                let show_state = GetPropW(h, wide(SWITCH).as_ptr()) as usize == 2;
                let width = if show_state { 66.0 } else { 40.0 };
                let left = ((cw as f32 - width * s) / 2.0).max(0.0) as i32;
                toggle(dc,left,((ch as f32-22.0*s)/2.0).max(0.0) as i32,s,checked,enabled);
                if show_state {
                    let state = if checked { [b'O' as u16, b'n' as u16, 0] } else { [b'O' as u16, b'f' as u16, b'f' as u16] };
                    let mut r = Rect { left: left + (46.0 * s).round() as i32, top: 0, right: cw, bottom: ch };
                    SetTextColor(dc, if enabled { text } else { muted });
                    DrawTextW(dc, state.as_ptr(), if checked { 2 } else { 3 }, &mut r, 0x24);
                }
                if focus{round_rect(dc,&Rect{left:0,top:0,right:cw,bottom:ch},11.0*s,None,Some((crate::theme::accent(),1.0*s)));}
            }
            Kind::Radio if !GetPropW(h, wide(ROW).as_ptr()).is_null() => {
                let accent = crate::theme::accent();
                let fill = if checked { crate::mix_color(crate::theme::panel(), accent, 0.14) } else if hot { crate::theme::hover() } else { crate::theme::input() };
                round_rect(dc, &Rect { left: 0, top: 0, right: cw, bottom: ch }, 9.0 * s, Some(fill), Some((if checked || (focus && SendMessageW(h, 0x0129, 0, 0) & 1 == 0) { accent } else { crate::theme::line() }, 1.0 * s)));
                let b = 16.0 * s; let (x, y) = (12.0 * s, (ch as f32 - b) / 2.0);
                round_rect(dc, &Rect { left: x as i32, top: y as i32, right: (x + b) as i32, bottom: (y + b) as i32 }, b / 2.0, Some(crate::theme::input()), Some((if checked { accent } else { muted }, 1.5 * s)));
                if checked { let d = 8.0 * s; ellipse(dc, x + (b - d) / 2.0, y + (b - d) / 2.0, d, d, accent); }
                SetTextColor(dc, if enabled { text } else { muted });
                let mut r = Rect { left: (x + b + 10.0 * s) as i32, top: 0, right: cw - (12.0 * s) as i32, bottom: ch };
                DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut r, 0x24 | 0x0800);
                if checked { let sel = wide("Selected"); SetTextColor(dc, muted); DrawTextW(dc, sel.as_ptr(), sel.len() as i32 - 1, &mut r, 0x26 | 0x0800); } // RIGHT|VCENTER|SINGLELINE
            }
            Kind::Radio if swatch(h).is_some() => { // A colour dot: the chosen one gets a ring in its colour and a check; hover a quiet ring
                let c = swatch(h).unwrap_or(0); let d = (cw.min(ch) as f32 - 11.0 * s).max(8.0); let (x, y) = ((cw as f32 - d) / 2.0, (ch as f32 - d) / 2.0);
                let ring = |pad: f32, color: u32, width: f32| round_rect(dc, &Rect { left: (x - pad) as i32, top: (y - pad) as i32, right: (x + d + pad).ceil() as i32, bottom: (y + d + pad).ceil() as i32 }, d / 2.0 + pad, None, Some((color, width)));
                if checked { ring(3.0 * s, c, 2.0 * s); } else if hot { ring(3.0 * s, muted, 1.5 * s); }
                ellipse(dc, x, y, d, d, c);
                if checked {
                    let lum = (0.2126 * (c & 255) as f32 + 0.7152 * ((c >> 8) & 255) as f32 + 0.0722 * ((c >> 16) & 255) as f32) / 255.0;
                    lines(dc, &[(x + 0.28 * d, y + 0.52 * d), (x + 0.44 * d, y + 0.68 * d), (x + 0.74 * d, y + 0.34 * d)], if lum > 0.55 { 0x18110D } else { 0xFFFFFF }, 2.2 * s);
                }
                if focus && SendMessageW(h, 0x0129, 0, 0) & 1 == 0 { ring(5.0 * s, crate::theme::accent(), 1.0 * s); } // keyboard focus
            }
            Kind::Check | Kind::Radio => {
                let b = (18.0 * s) as i32; let top = (ch - b) / 2;
                let r = Rect { left: 0, top, right: b, bottom: top + b };
                if k == Kind::Check {
                    if checked { round_rect(dc, &r, 5.0 * s, Some(if enabled { crate::theme::fill() } else { crate::theme::disabled() }), None); lines(dc, &[(4.5 * s, top as f32 + 9.5 * s), (7.8 * s, top as f32 + 12.8 * s), (13.8 * s, top as f32 + 6.0 * s)], 0xFFFFFF, 2.0 * s); }
                    else { round_rect(dc, &r, 5.0 * s, Some(crate::theme::input()), Some((if hot { text } else { muted }, 1.5 * s))); }
                } else {
                    round_rect(dc, &r, b as f32 / 2.0, Some(crate::theme::input()), Some((if checked { crate::theme::fill() } else if hot { text } else { muted }, 1.5 * s)));
                    if checked { let d = 8.0 * s; ellipse(dc, (b as f32 - d) / 2.0, top as f32 + (b as f32 - d) / 2.0, d, d, if enabled { crate::theme::fill() } else { crate::theme::disabled() }); }
                }
                if focus { round_rect(dc, &r, if k == Kind::Check { 5.0 * s } else { b as f32 / 2.0 }, None, Some((crate::theme::accent(), 2.0 * s))); } // on the box itself: a ring around it lost its left side at the control's edge
                SetTextColor(dc, if enabled { text } else { muted });
                let mut tr = Rect { left: b + (10.0 * s) as i32, top: 0, right: cw, bottom: ch };
                let mut measure = Rect { left: tr.left, top: 0, right: cw, bottom: 0 };
                DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut measure, 0x10 | 0x400 | 0x0800); // WORDBREAK|CALCRECT|NOPREFIX
                tr.top = ((ch - (measure.bottom - measure.top)) / 2).max(0);
                DrawTextW(dc, label.as_ptr(), label.len() as i32, &mut tr, 0x10 | 0x0800);
            }
            Kind::Combo => {
                round_rect(dc, &Rect { left: 0, top: 0, right: cw, bottom: ch }, 6.0 * s, Some(if hot { crate::theme::hover() } else { crate::theme::input() }), Some((if focus { crate::theme::fill() } else { crate::theme::line() }, 1.0 * s)));
                let sel = SendMessageW(h, 0x0147, 0, 0); // CB_GETCURSEL
                let mut item = vec![0u16; 512];
                let n = if sel >= 0 { SendMessageW(h, 0x0148, sel as usize, item.as_mut_ptr() as isize) } else { 0 }; item.truncate(n.max(0) as usize);
                SetTextColor(dc, if enabled { text } else { muted });
                let mut r = Rect { left: (12.0 * s) as i32, top: 0, right: cw - (34.0 * s) as i32, bottom: ch }; DrawTextW(dc, item.as_ptr(), item.len() as i32, &mut r, 0x4 | 0x20 | 0x8000 | 0x0800);
                let (cx, cy) = (cw as f32 - 18.0 * s, ch as f32 / 2.0);
                lines(dc, &[(cx - 4.0 * s, cy - 2.0 * s), (cx, cy + 2.0 * s), (cx + 4.0 * s, cy - 2.0 * s)], text, 1.4 * s);
            }
            _ => {}
        }
        if !old_font.is_null() { SelectObject(dc, old_font); }
        BitBlt(target, 0, 0, cw, ch, dc, 0, 0, 0x00CC0020);
        SelectObject(dc, old_bmp); DeleteDC(dc);
        if let (Some(now), Some(all)) = (keep, (*(&raw mut PICTURES)).as_mut()) { if let Some((_, old)) = all.insert(h as usize, (now, bmp)) { DeleteObject(old); } } else { DeleteObject(bmp); }
        let _ = GetObjectW;
    }
}
