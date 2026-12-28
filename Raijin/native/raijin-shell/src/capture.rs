// Native Screenshot Toolkit (ADR 0075). Three captures of the active website page, all from the engine's own DevTools screenshot call (no extra process, no injected script, nothing leaves the PC):
//   * visible area, * full page (the whole scrollable document, scaled down only when it would exceed the engine's 16,384 px side or this shell's 16-megapixel limit),
//   * selected area (a dimmed native overlay over the page; drag a rectangle, Esc or right click cancels).
// The result opens in a small dialog with a preview and Copy (clipboard bitmap plus lossless PNG) or Save as PNG; nothing is written unless the person chooses. A fixture path saves straight to an owned file.
use crate::{app, call, handler, json, tab_index, webview::{self, wide, Event, Obj}, Rect};
use std::{ffi::c_void, path::PathBuf, ptr::{null, null_mut}};

#[repr(C)] struct Point { x: i32, y: i32 }
#[repr(C)] struct Size { cx: i32, cy: i32 }
#[repr(C)] struct Blend { op: u8, flags: u8, alpha: u8, format: u8 }
#[repr(C)] struct BitmapInfoHeader { size: u32, width: i32, height: i32, planes: u16, bits: u16, compression: u32, image: u32, x: i32, y: i32, used: u32, important: u32 }
#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn GetClientRect(h: Obj, r: *mut Rect) -> i32;
    fn ClientToScreen(h: Obj, p: *mut Point) -> i32;
    fn GetDC(h: Obj) -> Obj;
    fn ReleaseDC(h: Obj, dc: Obj) -> i32;
    fn UpdateLayeredWindow(h: Obj, dst: Obj, at: *const Point, size: *const Size, src: Obj, from: *const Point, key: u32, blend: *const Blend, flags: u32) -> i32;
    fn OpenClipboard(h: Obj) -> i32; fn EmptyClipboard() -> i32; fn CloseClipboard() -> i32;
    fn SetClipboardData(format: u32, h: Obj) -> Obj; fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn DrawTextW(dc: Obj, t: *const u16, n: i32, r: *mut Rect, f: u32) -> i32;
    fn ReleaseCapture() -> i32; fn SetCapture(h: Obj) -> Obj;
    fn SetForegroundWindow(h: Obj) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(dc: Obj) -> Obj; fn CreateCompatibleBitmap(dc: Obj, w: i32, h: i32) -> Obj; fn DeleteDC(dc: Obj) -> i32; fn DeleteObject(o: Obj) -> i32;
    fn SelectObject(dc: Obj, o: Obj) -> Obj; fn SetStretchBltMode(dc: Obj, m: i32) -> i32; fn StretchBlt(d: Obj, x: i32, y: i32, w: i32, h: i32, s: Obj, sx: i32, sy: i32, sw: i32, sh: i32, rop: u32) -> i32;
    fn CreateDIBSection(dc: Obj, info: *const std::ffi::c_void, usage: u32, bits: *mut *mut u32, section: Obj, offset: u32) -> Obj;
    fn SetBkMode(dc: Obj, m: i32) -> i32; fn SetTextColor(dc: Obj, c: u32) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Obj; fn GlobalLock(h: Obj) -> *mut u8; fn GlobalUnlock(h: Obj) -> i32; fn GlobalFree(h: Obj) -> Obj;
    fn LoadLibraryExW(name: *const u16, file: Obj, flags: u32) -> Obj; fn GetProcAddress(m: Obj, name: *const u8) -> Obj;
}

// The engine texture limit per side, and this shell's limit (pagetools::valid_png: 16,777,216 pixels) with a margin for rounding.
const MAX_SIDE: f64 = 16_384.0;
const MAX_PIXELS: f64 = 15_900_000.0;
const MAX_BASE64_UNITS: usize = 90_000_000;
const MIN_AREA: i32 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Visible, Full, Area }
struct Job { tab: u64, epoch: u64, kind: Kind, area: Option<[i32; 4]>, to: Option<PathBuf>, copy: bool, dpr: f64 }
static mut JOB: Option<Job> = None;
pub fn busy() -> bool { unsafe { (*(&raw const JOB)).is_some() || (*(&raw const SNIP)).is_some() || (*(&raw const RESULT)).is_some() } }

fn say(text: impl Into<String>) { crate::pagetools::trace().screenshot = text.into(); }

// ---- Starting a capture ----
// `area` is a rectangle in physical pixels relative to the page area's top-left corner (the overlay's own coordinates). `to` saves straight to that file (fixtures); `copy` copies without asking (fixtures).
pub unsafe fn request(kind: Kind, area: Option<[i32; 4]>, to: Option<PathBuf>, copy: bool) {
    unsafe {
        if busy() { return; }
        let a = app();
        let Some(t) = a.tabs.get(a.active) else { return };
        if t.core.is_null() || t.internal || t.loading || t.certificate_error || !crate::session::restorable(&t.url) {
            say("unavailable");
            if to.is_none() && !copy { crate::error("Open a loaded website page to capture a screenshot."); }
            return;
        }
        if kind == Kind::Area && area.is_none() { select(to); return; }
        let dpr = (a.scale as f64 * crate::pagetools::zoom_of(a.active)).clamp(0.25, 8.0);
        let (id, epoch, core) = (t.id, t.epoch, t.core);
        let job = Job { tab: id, epoch, kind, area, to, copy, dpr };
        let ok = if kind == Kind::Visible { cdp(core, Event::ShotData, id, "Page.captureScreenshot", &params(kind, None, None, dpr).unwrap_or_default()) }
                 else { cdp(core, Event::ShotMetrics, id, "Page.getLayoutMetrics", "{}") };
        if ok { JOB = Some(job); } else { say("failed"); }
    }
}
unsafe fn cdp(core: Obj, event: Event, tab: u64, method: &str, params: &str) -> bool {
    unsafe {
        let h = handler(event, tab);
        let ok = call!(core, 36, fn(*const u16, *const u16, *mut webview::Handler), wide(method).as_ptr(), wide(params).as_ptr(), h) >= 0; // CallDevToolsProtocolMethod
        webview::release(h as Obj); ok
    }
}
// The page the capture was asked for must still be the active one.
unsafe fn current(tab: u64) -> Option<(usize, Obj)> {
    unsafe {
        let job = (*(&raw const JOB)).as_ref()?;
        let i = tab_index(tab).filter(|i| *i == app().active && app().tabs[*i].epoch == job.epoch && job.tab == tab)?;
        Some((i, app().tabs[i].core))
    }
}
// The page went away (its tab closed or was put to sleep): the engine never answers, and the waiting capture blocked every later one.
pub unsafe fn page_gone(tab: u64) { unsafe { if (*(&raw const JOB)).as_ref().is_some_and(|j| j.tab == tab) { JOB = None; say("stale"); } } }
pub unsafe fn discard() { unsafe { JOB = None; close_overlay(); } }

pub struct Metrics { pub content: (f64, f64), pub scroll: (f64, f64) }
pub fn parse_metrics(text: &str) -> Option<Metrics> {
    let v = json::parse(text)?;
    let n = |o: &str, k: &str| v.get(o).and_then(|x| x.get(k)).and_then(|x| x.num());
    Some(Metrics { content: (n("cssContentSize", "width")?, n("cssContentSize", "height")?), scroll: (n("cssVisualViewport", "pageX").unwrap_or(0.0), n("cssVisualViewport", "pageY").unwrap_or(0.0)) })
}
// The captureScreenshot parameters. Full page: the whole document, at the screen's pixel density unless that would pass the size limits (then smaller, same proportions).
// Area: the rectangle's physical pixels turned into page coordinates at the same density. Visible: the engine's own viewport capture.
pub fn params(kind: Kind, area: Option<[i32; 4]>, m: Option<&Metrics>, dpr: f64) -> Option<String> {
    match kind {
        Kind::Visible => Some("{\"format\":\"png\",\"fromSurface\":true}".to_string()),
        Kind::Full => {
            let (w, h) = (m?.content.0.ceil(), m?.content.1.ceil());
            if !(w >= 1.0 && h >= 1.0) { return None; }
            let s = dpr.min(MAX_SIDE / w).min(MAX_SIDE / h).min((MAX_PIXELS / (w * h)).sqrt());
            if s < 0.02 { return None; }
            Some(format!("{{\"format\":\"png\",\"fromSurface\":true,\"captureBeyondViewport\":true,\"clip\":{{\"x\":0,\"y\":0,\"width\":{w},\"height\":{h},\"scale\":{s:.5}}}}}"))
        }
        Kind::Area => {
            let [x, y, w, h] = area?; let m = m?;
            if w < 1 || h < 1 || dpr <= 0.0 { return None; }
            let (px, py, pw, ph) = (m.scroll.0 + x as f64 / dpr, m.scroll.1 + y as f64 / dpr, w as f64 / dpr, h as f64 / dpr);
            let s = dpr.min((MAX_PIXELS / (pw * ph)).sqrt());
            Some(format!("{{\"format\":\"png\",\"fromSurface\":true,\"clip\":{{\"x\":{px:.4},\"y\":{py:.4},\"width\":{pw:.4},\"height\":{ph:.4},\"scale\":{s:.5}}}}}"))
        }
    }
}
// Page.getLayoutMetrics answered: ask for the picture.
pub unsafe fn metrics(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let Some((_, core)) = current(tab) else { JOB = None; say("stale"); return };
        let job = (*(&raw const JOB)).as_ref().unwrap();
        let text = if hr >= 0 && !result.is_null() { units(result as *const u16, 1 << 20).map(String::from_utf16_lossy).unwrap_or_default() } else { String::new() };
        let p = parse_metrics(&text).and_then(|m| params(job.kind, job.area, Some(&m), job.dpr));
        match p { Some(p) if cdp(core, Event::ShotData, tab, "Page.captureScreenshot", &p) => {} _ => { JOB = None; say("failed"); } }
    }
}
unsafe fn units<'a>(p: *const u16, limit: usize) -> Option<&'a [u16]> {
    unsafe { let mut n = 0; while n <= limit && *p.add(n) != 0 { n += 1; } if n > limit { None } else { Some(std::slice::from_raw_parts(p, n)) } }
}
// The `data` field of the screenshot answer (base64 of the PNG), without turning the whole answer into a string.
pub fn data_field(s: &[u16]) -> Option<&[u16]> {
    let key: Vec<u16> = "\"data\":\"".encode_utf16().collect();
    let at = s.windows(key.len()).position(|w| w == key.as_slice())? + key.len();
    let end = s[at..].iter().position(|c| *c == b'"' as u16)?;
    Some(&s[at..at + end])
}
pub fn b64_decode(s: &[u16]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3 + 3); let (mut acc, mut bits) = (0u32, 0u32);
    for &u in s {
        let v = match u { 65..=90 => u - 65, 97..=122 => u - 71, 48..=57 => u + 4, 43 => 62, 47 => 63, 61 => break, _ => return None } as u32;
        acc = acc << 6 | v; bits += 6;
        if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); acc &= (1 << bits) - 1; }
    }
    Some(out)
}
fn png_size(png: &[u8]) -> (u32, u32) { if png.len() < 24 { (0, 0) } else { (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap())) } }

// Page.captureScreenshot answered.
pub unsafe fn captured(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let ok = current(tab).is_some();
        let Some(job) = (*(&raw mut JOB)).take() else { return };
        if !ok { say("stale"); return; }
        let png = (hr >= 0 && !result.is_null()).then(|| units(result as *const u16, MAX_BASE64_UNITS)).flatten().and_then(data_field).and_then(b64_decode);
        let Some(png) = png.filter(|b| crate::pagetools::valid_png(b)) else { say("failed"); return };
        let (w, h) = png_size(&png);
        if let Some(path) = job.to {
            match crate::pagetools::save_png(&path, &png, &app().data) { Ok(()) => say(format!("saved:{}:{w}x{h}", png.len())), Err(e) => { say(format!("refused:{e}")); } }
            return;
        }
        if job.copy { match Shot::new(png) { Some(mut s) => { let ok = s.copy(); say(if ok { format!("copied:{w}x{h}") } else { "failed".to_string() }); } None => say("failed") } return; }
        RESULT = Shot::new(png);
        if (*(&raw const RESULT)).is_some() { crate::PostMessageW(app().main, 0x8022, 0, 0); } else { say("failed"); } // Opened from the message loop, not from inside the engine's callback
    }
}

// ---- The decoded picture (Windows' own image decoder, loaded on first use) ----
type G = *mut c_void;
struct Gdip { token: usize, from_stream: unsafe extern "system" fn(Obj, *mut G) -> i32, width: unsafe extern "system" fn(G, *mut u32) -> i32, height: unsafe extern "system" fn(G, *mut u32) -> i32,
    hbitmap: unsafe extern "system" fn(G, *mut Obj, u32) -> i32, dispose: unsafe extern "system" fn(G) -> i32 }
fn gdip() -> Option<&'static Gdip> {
    static mut G: Option<Option<Gdip>> = None;
    unsafe {
        if (*(&raw const G)).is_none() {
            *(&raw mut G) = Some((|| {
                let m = LoadLibraryExW(wide("gdiplus.dll").as_ptr(), null_mut(), 0x800); if m.is_null() { return None; }
                let f = |n: &[u8]| { let p = GetProcAddress(m, n.as_ptr()); if p.is_null() { None } else { Some(p) } };
                let start: unsafe extern "system" fn(*mut usize, *const u32, *mut c_void) -> i32 = std::mem::transmute(f(b"GdiplusStartup\0")?);
                let input = [1u32, 0, 0, 0, 0, 0]; // version 1, no callback, background thread allowed
                let mut token = 0usize; if start(&mut token, input.as_ptr(), null_mut()) != 0 { return None; }
                Some(Gdip { token, from_stream: std::mem::transmute(f(b"GdipCreateBitmapFromStream\0")?), width: std::mem::transmute(f(b"GdipGetImageWidth\0")?), height: std::mem::transmute(f(b"GdipGetImageHeight\0")?),
                    hbitmap: std::mem::transmute(f(b"GdipCreateHBITMAPFromBitmap\0")?), dispose: std::mem::transmute(f(b"GdipDisposeImage\0")?) })
            })());
        }
        (*(&raw const G)).as_ref().and_then(|g| g.as_ref())
    }
}
struct Shot { png: Vec<u8>, bitmap: Obj, thumb: Obj, w: u32, h: u32, clipboard_owns: bool }
impl Shot {
    fn new(png: Vec<u8>) -> Option<Shot> {
        unsafe {
            let g = gdip()?; let _ = g.token;
            let stream = crate::memory_stream(&png)?;
            let mut image: G = null_mut();
            let ok = (g.from_stream)(stream, &mut image) == 0 && !image.is_null();
            webview::release(stream);
            if !ok { return None; }
            let (mut w, mut h) = (0u32, 0u32); (g.width)(image, &mut w); (g.height)(image, &mut h);
            let mut bitmap: Obj = null_mut();
            let made = (g.hbitmap)(image, &mut bitmap, 0xFFFF_FFFF) == 0 && !bitmap.is_null(); // transparent parts on white
            (g.dispose)(image);
            made.then_some(Shot { png, bitmap, thumb: null_mut(), w, h, clipboard_owns: false })
        }
    }
    // The clipboard gets the bitmap (every app) and the PNG bytes (apps that keep transparency); a second Copy needs a second bitmap, so it hands over this one only once.
    fn copy(&mut self) -> bool {
        unsafe {
            if self.clipboard_owns { return true; }
            if OpenClipboard(app().main) == 0 { return false; }
            EmptyClipboard();
            let ok = !SetClipboardData(2, self.bitmap).is_null(); // CF_BITMAP
            if ok { self.clipboard_owns = true; }
            let format = RegisterClipboardFormatW(wide("PNG").as_ptr());
            let global = GlobalAlloc(0x2, self.png.len()); // GMEM_MOVEABLE
            if !global.is_null() {
                let p = GlobalLock(global);
                if p.is_null() { GlobalFree(global); } else { std::ptr::copy_nonoverlapping(self.png.as_ptr(), p, self.png.len()); GlobalUnlock(global); if SetClipboardData(format, global).is_null() { GlobalFree(global); } }
            }
            CloseClipboard(); ok
        }
    }
}
impl Drop for Shot { fn drop(&mut self) { unsafe { if !self.clipboard_owns && !self.bitmap.is_null() { DeleteObject(self.bitmap); } if !self.thumb.is_null() { DeleteObject(self.thumb); } } } }
static mut RESULT: Option<Shot> = None;

// ---- The result dialog: preview, Copy, Save as ----
static mut BRUSH: Obj = null_mut();
pub unsafe fn present() {
    unsafe {
        if (*(&raw const RESULT)).is_none() { return; }
        let template = template();
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Page);
        if !BRUSH.is_null() { DeleteObject(BRUSH); BRUSH = null_mut(); }
        RESULT = None;
    }
}
unsafe fn thumbnail(dialog: Obj) {
    unsafe {
        let Some(shot) = (*(&raw mut RESULT)).as_mut() else { return };
        let frame = GetDlgItem(dialog, 902); let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(frame, &mut r);
        let (fw, fh) = ((r.right - 4).max(8) as f64, (r.bottom - 4).max(8) as f64);
        let s = (fw / shot.w as f64).min(fh / shot.h as f64).min(1.0);
        let (tw, th) = (((shot.w as f64 * s).round() as i32).max(1), ((shot.h as f64 * s).round() as i32).max(1));
        let screen = GetDC(null_mut()); let (src, dst) = (CreateCompatibleDC(screen), CreateCompatibleDC(screen));
        let thumb = CreateCompatibleBitmap(screen, tw, th);
        let (old_src, old_dst) = (SelectObject(src, shot.bitmap), SelectObject(dst, thumb));
        SetStretchBltMode(dst, 4); // HALFTONE
        StretchBlt(dst, 0, 0, tw, th, src, 0, 0, shot.w as i32, shot.h as i32, 0x00CC0020);
        SelectObject(src, old_src); SelectObject(dst, old_dst); DeleteDC(src); DeleteDC(dst); ReleaseDC(null_mut(), screen);
        shot.thumb = thumb;
        crate::SendMessageW(frame, 0x0172, 0, thumb as isize); // STM_SETIMAGE, IMAGE_BITMAP
    }
}
fn kilobytes(n: usize) -> String { if n >= 1 << 20 { format!("{:.1} MB", n as f64 / 1048576.0) } else { format!("{} KB", (n + 1023) / 1024) } }
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog); crate::theme::frame(dialog);
                if let Some(s) = (*(&raw const RESULT)).as_ref() { crate::SetWindowTextW(GetDlgItem(dialog, 901), wide(&format!("{} \u{d7} {} px \u{b7} {}", s.w, s.h, kilobytes(s.png.len()))).as_ptr()); }
                thumbnail(dialog); crate::SetFocus(GetDlgItem(dialog, 1)); 0 }
            0x0136 | 0x0138 | 0x0135 => { if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); } crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel()); BRUSH as isize }
            0x0111 => {
                match (w & 0xFFFF) as i32 {
                    1 => if let Some(s) = (*(&raw mut RESULT)).as_mut() { if s.copy() { say(format!("copied:{}x{}", s.w, s.h)); EndDialog(dialog, 1); } else { crate::SetWindowTextW(GetDlgItem(dialog, 904), wide("The clipboard is busy. Try again.").as_ptr()); } },
                    903 => if let Some(s) = (*(&raw const RESULT)).as_ref() {
                        if let Some(path) = crate::pagetools::ask_png_path() {
                            match crate::pagetools::save_png(&path, &s.png, &app().data) { Ok(()) => { say(format!("saved:{}:{}x{}", s.png.len(), s.w, s.h)); EndDialog(dialog, 3); } Err(e) => { say(format!("refused:{e}")); crate::SetWindowTextW(GetDlgItem(dialog, 904), wide(&e).as_ptr()); } }
                        }
                    },
                    2 => { say("canceled"); EndDialog(dialog, 2); }
                    _ => {}
                }
                1
            }
            _ => 0,
        }
    }
}
fn template() -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 250, 196, 0, 0]); v.extend(wide("Screenshot")); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, [10, 8, 230, 10], 901, 0x82, "");
    item(&mut v, 0x5000120E, [10, 22, 230, 128], 902, 0x82, ""); // SS_BITMAP|SS_CENTERIMAGE|SS_SUNKEN
    item(&mut v, 0x50000000, [10, 154, 230, 10], 904, 0x82, "Nothing is saved or sent unless you choose Copy or Save.");
    item(&mut v, 0x50010001, [10, 172, 70, 16], 1, 0x80, "Copy");
    item(&mut v, 0x50010000, [85, 172, 70, 16], 903, 0x80, "Save as\u{2026}");
    item(&mut v, 0x50010000, [170, 172, 70, 16], 2, 0x80, "Close");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

// ---- Area selection: a dimmed layer over the page; the chosen rectangle stays clear ----
struct Snip { window: Obj, dc: Obj, dib: Obj, old: Obj, bits: *mut u32, w: i32, h: i32, start: Option<(i32, i32)>, cur: (i32, i32), font: Obj, ready: bool, to: Option<PathBuf> }
static mut SNIP: Option<Snip> = None;
const DIM: u32 = 0x7000_0000; // premultiplied: black at 44% opacity
const CLEAR: u32 = 0x0100_0000; // almost transparent but still catches the mouse
const EDGE: u32 = 0xFF4D_9FFF;
pub unsafe fn select(to: Option<PathBuf>) {
    unsafe {
        if busy() { return; }
        let a = app();
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetClientRect(a.main, &mut r);
        let (l, t) = (crate::content_left(), crate::content_top()); let (w, h) = (r.right - l, r.bottom - t);
        if w < 40 || h < 40 { return; }
        let mut at = Point { x: l, y: t }; ClientToScreen(a.main, &mut at);
        let instance = crate::GetModuleHandleW(null()); let class = wide("RaijinSnip");
        let wc = crate::WndClassEx { size: size_of::<crate::WndClassEx>() as u32, style: 0, proc_: snip_proc, cls: 0, wnd: 0, instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32515), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        let window = crate::CreateWindowExW(0x0008_0080, class.as_ptr(), wide("Select an area").as_ptr(), 0x8000_0000, at.x, at.y, w, h, a.main, null_mut(), instance, null_mut()); // LAYERED|TOOLWINDOW, POPUP
        if window.is_null() { return; }
        let screen = GetDC(null_mut()); let dc = CreateCompatibleDC(screen);
        let info = BitmapInfoHeader { size: 40, width: w, height: -h, planes: 1, bits: 32, compression: 0, image: 0, x: 0, y: 0, used: 0, important: 0 };
        let mut bits: *mut u32 = null_mut(); let dib = CreateDIBSection(screen, &info as *const BitmapInfoHeader as *const std::ffi::c_void, 0, &mut bits, null_mut(), 0); ReleaseDC(null_mut(), screen);
        if dib.is_null() || bits.is_null() { DeleteDC(dc); crate::DestroyWindow(window); return; }
        let old = SelectObject(dc, dib);
        let s = a.scale.max(0.5);
        let font = crate::CreateFontW(-(14.0 * s) as i32, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
        SNIP = Some(Snip { window, dc, dib, old, bits, w, h, start: None, cur: (0, 0), font, ready: false, to });
        draw();
        crate::ShowWindow(window, 5); SetForegroundWindow(window); crate::SetFocus(window);
        (*(&raw mut SNIP)).as_mut().unwrap().ready = true;
    }
}
unsafe fn close_overlay() {
    unsafe {
        let Some(s) = (*(&raw mut SNIP)).take() else { return };
        ReleaseCapture();
        SelectObject(s.dc, s.old); DeleteObject(s.dib); DeleteDC(s.dc); if !s.font.is_null() { DeleteObject(s.font); }
        crate::DestroyWindow(s.window);
        if !app().main.is_null() { SetForegroundWindow(app().main); }
    }
}
fn normalized(a: (i32, i32), b: (i32, i32), w: i32, h: i32) -> [i32; 4] {
    let (x0, x1) = (a.0.min(b.0).clamp(0, w), a.0.max(b.0).clamp(0, w)); let (y0, y1) = (a.1.min(b.1).clamp(0, h), a.1.max(b.1).clamp(0, h));
    [x0, y0, x1 - x0, y1 - y0]
}
// A label on an opaque box (GDI leaves the alpha byte alone, so the box is made opaque first and re-opaqued after the text).
unsafe fn label(s: &Snip, text: &str, left: Option<i32>, top: i32) {
    unsafe {
        let pad = (6.0 * app().scale) as i32;
        let t = wide(text); let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        let old = SelectObject(s.dc, s.font); DrawTextW(s.dc, t.as_ptr(), -1, &mut r, 0x400 | 0x20 | 0x800); // CALCRECT|SINGLELINE|NOPREFIX (only the width is used)
        let line = (14.0 * app().scale * 1.5) as i32; let (bw, bh) = (r.right - r.left + 3 * pad, line + 2 * pad);
        let x = left.unwrap_or((s.w - bw) / 2).clamp(0, (s.w - bw).max(0)); let y = top.clamp(0, (s.h - bh).max(0));
        for row in y..(y + bh).min(s.h) { for col in x..(x + bw).min(s.w) { *s.bits.add((row * s.w + col) as usize) = 0xFF20_2428; } }
        SetBkMode(s.dc, 1); SetTextColor(s.dc, 0x00FF_FFFF);
        let mut box_ = Rect { left: x, top: y + pad, right: x + bw, bottom: y + bh - pad };
        DrawTextW(s.dc, t.as_ptr(), -1, &mut box_, 0x1 | 0x4 | 0x20 | 0x100 | 0x800); // CENTER|VCENTER|SINGLELINE|NOCLIP|NOPREFIX
        for row in y..(y + bh).min(s.h) { for col in x..(x + bw).min(s.w) { *s.bits.add((row * s.w + col) as usize) |= 0xFF00_0000; } }
        SelectObject(s.dc, old);
    }
}
unsafe fn draw() {
    unsafe {
        let Some(s) = (*(&raw const SNIP)).as_ref() else { return };
        let (w, h) = (s.w, s.h); let px = std::slice::from_raw_parts_mut(s.bits, (w * h) as usize);
        px.fill(DIM);
        if let Some(start) = s.start {
            let [x, y, rw, rh] = normalized(start, s.cur, w, h);
            for row in y..y + rh { px[(row * w + x) as usize..(row * w + x + rw) as usize].fill(CLEAR); }
            let t = ((2.0 * app().scale) as i32).max(1);
            for row in (y - t).max(0)..(y + rh + t).min(h) { for col in (x - t).max(0)..(x + rw + t).min(w) { if row < y || row >= y + rh || col < x || col >= x + rw { px[(row * w + col) as usize] = EDGE; } } }
            label(s, &format!("{} \u{d7} {}", rw, rh), Some(x), if y > (36.0 * app().scale) as i32 { y - (34.0 * app().scale) as i32 } else { y + rh + t + 4 });
        } else { label(s, "Drag to capture an area \u{b7} Esc to cancel", None, (20.0 * app().scale) as i32); }
        let at = { let mut p = Point { x: 0, y: 0 }; ClientToScreen(s.window, &mut p); p };
        let blend = Blend { op: 0, flags: 0, alpha: 255, format: 1 }; let size = Size { cx: w, cy: h }; let from = Point { x: 0, y: 0 };
        UpdateLayeredWindow(s.window, null_mut(), &at, &size, s.dc, &from, 0, &blend, 2); // ULW_ALPHA
    }
}
unsafe extern "system" fn snip_proc(h: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        let xy = || ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32);
        match msg {
            0x0201 => { let p = xy(); if let Some(s) = (*(&raw mut SNIP)).as_mut() { s.start = Some(p); s.cur = p; SetCapture(h); } draw(); 0 }
            0x0200 => { let p = xy(); if let Some(s) = (*(&raw mut SNIP)).as_mut() { if s.start.is_some() { s.cur = p; draw(); } } 0 }
            0x0202 => {
                let Some(s) = (*(&raw const SNIP)).as_ref() else { return 0 };
                let Some(start) = s.start else { return 0 };
                let rect = normalized(start, xy(), s.w, s.h); let to = (*(&raw const SNIP)).as_ref().and_then(|s| s.to.clone());
                close_overlay();
                if rect[2] >= MIN_AREA && rect[3] >= MIN_AREA { request(Kind::Area, Some(rect), to, false); } else { say("canceled"); }
                0
            }
            0x0100 if w == 0x1B => { close_overlay(); say("canceled"); 0 }
            0x0204 => { close_overlay(); say("canceled"); 0 }
            0x0008 => { if (*(&raw const SNIP)).as_ref().is_some_and(|s| s.ready && s.start.is_none()) { close_overlay(); say("canceled"); } 0 } // WM_KILLFOCUS
            0x0014 => 1,
            _ => crate::DefWindowProcW(h, msg, w, l),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn u(s: &str) -> Vec<u16> { s.encode_utf16().collect() }
    #[test] fn base64_decodes_with_and_without_padding_and_rejects_junk() {
        assert_eq!(b64_decode(&u("Zm9vYmFy")).unwrap(), b"foobar"); assert_eq!(b64_decode(&u("Zm9vYg==")).unwrap(), b"foob"); assert_eq!(b64_decode(&u("Zm9vYg")).unwrap(), b"foob");
        assert_eq!(b64_decode(&u("+/8=")).unwrap(), vec![0xFB, 0xFF]); assert!(b64_decode(&u("Zm9v!")).is_none()); assert_eq!(b64_decode(&u("")).unwrap(), Vec::<u8>::new());
    }
    #[test] fn the_data_field_is_found_without_parsing_the_whole_answer() {
        let s = u("{\"data\":\"QUJD\"}"); assert_eq!(String::from_utf16_lossy(data_field(&s).unwrap()), "QUJD");
        assert!(data_field(&u("{\"x\":1}")).is_none()); assert!(data_field(&u("{\"data\":\"QUJD")).is_none());
    }
    #[test] fn visible_capture_needs_no_metrics() { assert!(params(Kind::Visible, None, None, 1.5).unwrap().contains("\"format\":\"png\"")); }
    #[test] fn full_page_keeps_the_screen_density_until_the_limits() {
        let m = Metrics { content: (1280.0, 3000.0), scroll: (0.0, 0.0) };
        let p = params(Kind::Full, None, Some(&m), 1.5).unwrap(); assert!(p.contains("\"captureBeyondViewport\":true") && p.contains("\"width\":1280") && p.contains("\"height\":3000") && p.contains("\"scale\":1.5"));
        // 1280 x 30,000 css px: the side limit and the pixel limit both bite; the picture must stay inside both.
        let big = Metrics { content: (1280.0, 30000.0), scroll: (0.0, 0.0) };
        let p = params(Kind::Full, None, Some(&big), 2.0).unwrap(); let v = json::parse(&p).unwrap(); let c = v.get("clip").unwrap();
        let s = c.get("scale").unwrap().num().unwrap(); let (w, h) = (c.get("width").unwrap().num().unwrap() * s, c.get("height").unwrap().num().unwrap() * s);
        assert!(w <= MAX_SIDE && h <= MAX_SIDE && w * h <= 16_777_216.0, "{w} x {h}");
        assert!(params(Kind::Full, None, Some(&Metrics { content: (0.0, 100.0), scroll: (0.0, 0.0) }), 1.0).is_none() && params(Kind::Full, None, None, 1.0).is_none());
    }
    #[test] fn a_selected_area_maps_physical_pixels_to_page_coordinates() {
        let m = Metrics { content: (1000.0, 5000.0), scroll: (0.0, 400.0) };
        let p = params(Kind::Area, Some([150, 300, 600, 450]), Some(&m), 1.5).unwrap(); let v = json::parse(&p).unwrap(); let c = v.get("clip").unwrap();
        assert_eq!(c.get("x").unwrap().num().unwrap(), 100.0); assert_eq!(c.get("y").unwrap().num().unwrap(), 600.0); assert_eq!(c.get("width").unwrap().num().unwrap(), 400.0); assert_eq!(c.get("height").unwrap().num().unwrap(), 300.0);
        assert_eq!(c.get("scale").unwrap().num().unwrap(), 1.5); assert!(!p.contains("captureBeyondViewport"));
        assert!(params(Kind::Area, Some([0, 0, 0, 10]), Some(&m), 1.0).is_none() && params(Kind::Area, None, Some(&m), 1.0).is_none());
    }
    #[test] fn metrics_are_read_from_the_layout_answer() {
        let m = parse_metrics("{\"cssContentSize\":{\"x\":0,\"y\":0,\"width\":1200.5,\"height\":4800},\"cssVisualViewport\":{\"pageX\":3,\"pageY\":250,\"clientWidth\":1200}}").unwrap();
        assert_eq!(m.content, (1200.5, 4800.0)); assert_eq!(m.scroll, (3.0, 250.0)); assert!(parse_metrics("{}").is_none());
    }
    #[test] fn a_dragged_rectangle_is_normalised_and_clamped_to_the_page_area() {
        assert_eq!(normalized((50, 80), (10, 20), 200, 100), [10, 20, 40, 60]); assert_eq!(normalized((-30, -5), (500, 400), 200, 100), [0, 0, 200, 100]); assert_eq!(normalized((7, 7), (7, 7), 10, 10), [7, 7, 0, 0]);
    }
}
