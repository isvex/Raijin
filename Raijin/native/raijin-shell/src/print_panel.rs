//! Raijin's print panel (owner's design A, 2026-12-07: "make it look like it belongs to Raijin", "if it's lightweight and good
//! on performance"). Replaces the Windows/Edge-style print dialog with a Raijin panel over the page: a real preview of the printed
//! pages on the left and the print settings on the right, in the current theme with Raijin's icons and rounded controls.
//!
//! How it works, all with what Windows and the engine already ship (no new files, fonts or downloads):
//! - The engine prints the page to an in-memory PDF with the chosen settings (ICoreWebView2_16::PrintToPdfStream).
//! - Windows' own PDF reader (Windows.Data.Pdf) draws only the page being looked at, at the size it is shown, into a PNG in
//!   memory, which GDI+ paints. Changing a setting rebuilds the preview after a short pause.
//! - Print sends the job through the engine with the same settings (ICoreWebView2_16::Print), so printers, drivers and quality
//!   are unchanged; "Save as PDF" writes the engine's PDF to the file chosen in the Windows save dialog.
//! Nothing runs while the panel is closed: the PDF bytes, the reader document and the page image are freed when it closes.
//! The Windows print dialog stays one click away ("Use the Windows print dialog") for printer-specific options.
use crate::{app, px, wide, Hwnd, Rect, webview::{self, call, handler, Event, Guid, Obj}};
use std::ptr::{null, null_mut};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::Arc;

const IID_CORE16: Guid = Guid(0x0EB34DC9, 0x9F91, 0x41E1, [0x86, 0x39, 0x95, 0xCD, 0x59, 0x43, 0x90, 0x6B]);
const IID_ENV6: Guid = Guid(0xe59ee362, 0xacbd, 0x4857, [0x9a, 0x8e, 0xd3, 0x64, 0x4d, 0x94, 0x59, 0xa9]);
const IID_SETTINGS2: Guid = Guid(0xCA7F0E1F, 0x3484, 0x41D1, [0x8C, 0x1A, 0x65, 0xCD, 0x44, 0xA6, 0x3F, 0x8D]);
// Windows.Data.Pdf and Windows.Storage.Streams (WinRT; ids and method order read from the system's own metadata).
const IID_PDF_STATICS: Guid = Guid(0x433a0b5f, 0xc007, 0x4788, [0x90, 0xf2, 0x08, 0x14, 0x3d, 0x92, 0x25, 0x99]);
const IID_RENDER_OPTIONS: Guid = Guid(0x3c98056f, 0xb7cf, 0x4c29, [0x9a, 0x04, 0x52, 0xd9, 0x02, 0x67, 0xf4, 0x25]);
const IID_RANDOM_ACCESS: Guid = Guid(0x905a0fe1, 0xbc53, 0x11df, [0x8c, 0x49, 0x00, 0x1e, 0x4f, 0xc6, 0x86, 0xda]);
const IID_ASYNC_INFO: Guid = Guid(0x00000036, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

const PREVIEW_TIMER: usize = 1; const POLL_TIMER: usize = 2; const WATCH_TIMER: usize = 3;
const RANGE_EDIT: usize = 101;
const MAX_PDF: usize = 256 * 1024 * 1024;

// Paper (name, width, height in inches), pages per sheet, margins (inches; Default is the engine's 1 cm), scale (%).
const PAPERS: [(&str, f64, f64); 5] = [("Letter", 8.5, 11.0), ("Legal", 8.5, 14.0), ("A4", 8.27, 11.69), ("A5", 5.83, 8.27), ("Tabloid", 11.0, 17.0)];
const PER_SHEET: [i32; 6] = [1, 2, 4, 6, 9, 16];
const MARGINS: [(&str, f64); 3] = [("Default", 0.4), ("None", 0.0), ("Minimum", 0.25)];
const SCALES: [u32; 8] = [50, 75, 90, 100, 110, 125, 150, 200];
const TWO_SIDED: [&str; 3] = ["Off", "Long edge", "Short edge"];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key { Printer, Copies, Pages, Range, Layout, Color, More, Paper, PerSheet, Margins, Scale, TwoSided, Headers, Backgrounds, System }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit { Control(Key, i32), Prev, Next, Cancel, Go }

#[derive(Clone)]
pub struct Choices { printer: String, copies: u32, range: bool, range_text: String, landscape: bool, color: bool, paper: usize, per_sheet: usize, margins: usize, scale: usize, two_sided: usize, headers: bool, backgrounds: bool, more: bool }
// Kept for the session (not written to disk), so the next print starts where the last one ended.
static mut LAST: Option<Choices> = None;

// The page renderer runs in a short-lived helper process (this program with --print-preview) that exists only while the panel
// is open: Windows' PDF reader brings Direct3D and the graphics driver with it (about 60 MB measured), which would otherwise stay
// in the browser process after the panel closes. It also keeps the page's PDF parsing out of the browser process.
type Io = (ChildStdin, ChildStdout);
type Reply = (Option<Io>, u64, std::io::Result<(u32, u32, Vec<u8>)>);
struct Job { handle: std::thread::JoinHandle<Reply>, seq: u64 }

struct Panel {
    window: Hwnd, edit: Hwnd, tab: u64, core: Obj, title: String, url: String,
    printers: Vec<String>, c: Choices,
    pdf: Arc<Vec<u8>>, pdf_gen: u64, pages: u32, page: u32, image: Obj,
    helper: Option<Child>, io: Option<Io>, sent_gen: u64, job: Option<Job>, again: bool, busy: bool, sending: bool, status: String, error: bool, save_to: Option<std::path::PathBuf>,
    hits: Vec<(Rect, Hit)>, hot: Option<Hit>, scroll: i32, scroll_max: i32,
}
static mut PANEL: Option<Panel> = None;
static mut GEN: u64 = 0;
// The keyboard-focused control, remembered by what it is so it survives the hit list being rebuilt while painting.
static mut FOCUS_HIT: Option<Hit> = None;
// A setting changed and the preview is waiting for its short pause.
static mut WAITING: bool = false;
static mut LOG: String = String::new();
fn panel() -> Option<&'static mut Panel> { unsafe { (*(&raw mut PANEL)).as_mut() } }
pub fn is_open() -> bool { panel().is_some() }
fn generation() -> u64 { unsafe { *(&raw const GEN) } }
fn focus() -> Option<Hit> { unsafe { *(&raw const FOCUS_HIT) } }
fn set_focus(h: Option<Hit>) { unsafe { *(&raw mut FOCUS_HIT) = h; } }
fn record(s: &str) { unsafe { let l = &mut *(&raw mut LOG); l.clear(); l.push_str(s); } }

// ---- System functions, resolved once from System32 (combase, shcore, shlwapi, winspool, gdiplus) ----
#[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(n: *const u16, f: Obj, flags: u32) -> Obj; fn GetProcAddress(m: Obj, n: *const u8) -> Obj; }
struct Api {
    create_string: unsafe extern "system" fn(*const u16, u32, *mut Obj) -> i32, delete_string: unsafe extern "system" fn(Obj) -> i32,
    factory: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> i32, activate: unsafe extern "system" fn(Obj, *mut Obj) -> i32,
    over_stream: unsafe extern "system" fn(Obj, u32, *const Guid, *mut Obj) -> i32, mem_stream: unsafe extern "system" fn(*const u8, u32) -> Obj,
    enum_printers: unsafe extern "system" fn(u32, *const u16, u32, *mut u8, u32, *mut u32, *mut u32) -> i32, default_printer: unsafe extern "system" fn(*mut u16, *mut u32) -> i32,
    bitmap_from_stream: unsafe extern "system" fn(Obj, *mut Obj) -> i32, dispose_image: unsafe extern "system" fn(Obj) -> i32,
    image_width: unsafe extern "system" fn(Obj, *mut u32) -> i32, image_height: unsafe extern "system" fn(Obj, *mut u32) -> i32,
    from_hdc: unsafe extern "system" fn(Obj, *mut Obj) -> i32, delete_graphics: unsafe extern "system" fn(Obj) -> i32, interpolation: unsafe extern "system" fn(Obj, i32) -> i32,
    attributes: unsafe extern "system" fn(*mut Obj) -> i32, color_matrix: unsafe extern "system" fn(Obj, i32, i32, *const [f32; 25], *const [f32; 25], i32) -> i32, dispose_attributes: unsafe extern "system" fn(Obj) -> i32,
    draw_rect_rect: unsafe extern "system" fn(Obj, Obj, i32, i32, i32, i32, i32, i32, i32, i32, i32, Obj, Obj, Obj) -> i32,
}
static mut API: Option<Option<Api>> = None;
fn api() -> Option<&'static Api> {
    unsafe {
        if let Some(a) = &*(&raw const API) { return a.as_ref(); }
        crate::ui::initialize(); // GDI+ is started by the shell's own drawing code
        *(&raw mut API) = Some(resolve());
        (*(&raw const API)).as_ref().and_then(|a| a.as_ref())
    }
}
fn resolve() -> Option<Api> {
    unsafe {
        let f = |dll: &str, name: &[u8]| { let m = LoadLibraryExW(wide(dll).as_ptr(), null_mut(), 0x800); if m.is_null() { null_mut() } else { GetProcAddress(m, name.as_ptr()) } };
        let p = [f("combase.dll", b"WindowsCreateString\0"), f("combase.dll", b"WindowsDeleteString\0"), f("combase.dll", b"RoGetActivationFactory\0"), f("combase.dll", b"RoActivateInstance\0"),
            f("shcore.dll", b"CreateRandomAccessStreamOverStream\0"), f("shlwapi.dll", b"SHCreateMemStream\0"), f("winspool.drv", b"EnumPrintersW\0"), f("winspool.drv", b"GetDefaultPrinterW\0"),
            f("gdiplus.dll", b"GdipCreateBitmapFromStream\0"), f("gdiplus.dll", b"GdipDisposeImage\0"), f("gdiplus.dll", b"GdipGetImageWidth\0"), f("gdiplus.dll", b"GdipGetImageHeight\0"),
            f("gdiplus.dll", b"GdipCreateFromHDC\0"), f("gdiplus.dll", b"GdipDeleteGraphics\0"), f("gdiplus.dll", b"GdipSetInterpolationMode\0"),
            f("gdiplus.dll", b"GdipCreateImageAttributes\0"), f("gdiplus.dll", b"GdipSetImageAttributesColorMatrix\0"), f("gdiplus.dll", b"GdipDisposeImageAttributes\0"), f("gdiplus.dll", b"GdipDrawImageRectRectI\0")];
        let api = if p.iter().all(|x| !x.is_null()) { let t = |i: usize| p[i]; Some(Api {
            create_string: std::mem::transmute(t(0)), delete_string: std::mem::transmute(t(1)), factory: std::mem::transmute(t(2)), activate: std::mem::transmute(t(3)),
            over_stream: std::mem::transmute(t(4)), mem_stream: std::mem::transmute(t(5)), enum_printers: std::mem::transmute(t(6)), default_printer: std::mem::transmute(t(7)),
            bitmap_from_stream: std::mem::transmute(t(8)), dispose_image: std::mem::transmute(t(9)), image_width: std::mem::transmute(t(10)), image_height: std::mem::transmute(t(11)),
            from_hdc: std::mem::transmute(t(12)), delete_graphics: std::mem::transmute(t(13)), interpolation: std::mem::transmute(t(14)),
            attributes: std::mem::transmute(t(15)), color_matrix: std::mem::transmute(t(16)), dispose_attributes: std::mem::transmute(t(17)), draw_rect_rect: std::mem::transmute(t(18)) }) } else { None };
        api
    }
}
unsafe fn hstring(api: &Api, s: &str) -> Obj { unsafe { let w: Vec<u16> = s.encode_utf16().collect(); let mut h = null_mut(); (api.create_string)(w.as_ptr(), w.len() as u32, &mut h); h } }

// ---- Printers ----
unsafe fn printers(api: &Api) -> (Vec<String>, Option<String>) {
    unsafe {
        let mut list = Vec::new(); let (mut need, mut count) = (0u32, 0u32);
        (api.enum_printers)(0x2 | 0x4, null(), 4, null_mut(), 0, &mut need, &mut count); // PRINTER_ENUM_LOCAL|CONNECTIONS, PRINTER_INFO_4
        if need > 0 && need < 4 * 1024 * 1024 {
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            if (api.enum_printers)(0x2 | 0x4, null(), 4, buf.as_mut_ptr() as *mut u8, need, &mut need, &mut count) != 0 {
                #[repr(C)] struct Info4 { name: *const u16, server: *const u16, attributes: u32 }
                let infos = std::slice::from_raw_parts(buf.as_ptr() as *const Info4, count as usize);
                for i in infos { if let Some(n) = wstr(i.name) { list.push(n); } }
            }
        }
        let mut size = 512u32; let mut name = vec![0u16; 512];
        let default = if (api.default_printer)(name.as_mut_ptr(), &mut size) != 0 { wstr(name.as_ptr()) } else { None };
        list.sort_by_key(|n| n.to_lowercase()); list.dedup(); list.truncate(60);
        (list, default)
    }
}
unsafe fn wstr(p: *const u16) -> Option<String> { unsafe { if p.is_null() { return None; } let mut n = 0; while n < 1024 && *p.add(n) != 0 { n += 1; } (n > 0).then(|| String::from_utf16_lossy(std::slice::from_raw_parts(p, n))) } }
const SAVE_PDF: &str = "Save as PDF";
fn to_pdf(c: &Choices) -> bool { c.printer == SAVE_PDF }

// ---- Open / close ----
/// Opens the panel for the active web page; false when the engine cannot print this way (the caller falls back to the system dialog).
pub unsafe fn open() -> bool {
    unsafe {
        if let Some(p) = panel() { crate::SetFocus(p.window); return true; }
        let a = app(); let Some(t) = a.tabs.get(a.active) else { return false };
        if t.core.is_null() { return false; }
        let Some(api) = api() else { return false };
        let Some(core16) = webview::query_interface(t.core, &IID_CORE16) else { return false };
        webview::release(core16);
        let (list, default) = printers(api);
        let mut all = vec![SAVE_PDF.to_string()]; all.extend(list.iter().filter(|n| !n.eq_ignore_ascii_case("Microsoft Print to PDF")).cloned());
        let c = (*(&raw const LAST)).clone().filter(|c| all.contains(&c.printer)).unwrap_or_else(|| Choices {
            printer: default.filter(|d| all.contains(d)).unwrap_or_else(|| SAVE_PDF.into()), copies: 1, range: false, range_text: String::new(), landscape: false, color: true,
            paper: if metric() { 2 } else { 0 }, per_sheet: 0, margins: 0, scale: 3, two_sided: 0, headers: false, backgrounds: false, more: false });
        webview::add_ref(t.core);
        set_focus(None);
        *(&raw mut PANEL) = Some(Panel { window: null_mut(), edit: null_mut(), tab: t.id, core: t.core, title: t.title.clone(), url: t.url.clone(), printers: all, c,
            pdf: Arc::new(Vec::new()), pdf_gen: 0, pages: 0, page: 0, image: null_mut(), helper: None, io: None, sent_gen: 0, job: None, again: false, busy: false, sending: false, status: String::new(), error: false, save_to: None,
            hits: Vec::new(), hot: None, scroll: 0, scroll_max: 0 });
        if !create_window() { close(); return false; }
        request_preview();
        true
    }
}
fn metric() -> bool {
    #[link(name = "kernel32")] unsafe extern "system" { fn GetLocaleInfoEx(name: *const u16, kind: u32, out: *mut u16, n: i32) -> i32; }
    unsafe { let mut b = [0u16; 4]; GetLocaleInfoEx(null(), 0x0D, b.as_mut_ptr(), 4) > 0 && b[0] == b'0' as u16 } // LOCALE_IMEASURE: 0 metric, 1 US
}
pub unsafe fn close() {
    unsafe {
        let Some(mut p) = (*(&raw mut PANEL)).take() else { return };
        *(&raw mut LAST) = Some(Choices { copies: 1, range: false, range_text: String::new(), ..p.c.clone() }); // pages and copies belong to the printed page, not the next one
        *(&raw mut WAITING) = false;
        if let Some(mut h) = p.helper.take() { let _ = h.kill(); let _ = h.wait(); } // the helper and its memory go back to Windows
        p.io = None; p.job = None; // a render in flight ends with its helper
        if let Some(api) = api() && !p.image.is_null() { (api.dispose_image)(p.image); }
        webview::release(p.core);
        let w = p.window; drop(p); // frees the PDF bytes
        if !w.is_null() { crate::DestroyWindow(w); }
        crate::SetFocus(app().main);
    }
}
// ---- Settings for the engine ----
unsafe fn settings(c: &Choices, title: &str, url: &str, for_printer: bool) -> Option<Obj> {
    unsafe {
        let env6 = webview::query_interface(app().env, &IID_ENV6)?;
        let mut s = null_mut(); let ok = call!(env6, 14, fn(*mut Obj), &mut s) >= 0 && !s.is_null(); webview::release(env6);
        if !ok { return None; }
        let (_, w, h) = PAPERS[c.paper.min(PAPERS.len() - 1)]; let m = MARGINS[c.margins.min(2)].1;
        call!(s, 4, fn(i32), c.landscape as i32); // Orientation
        call!(s, 6, fn(f64), SCALES[c.scale.min(SCALES.len() - 1)] as f64 / 100.0); // ScaleFactor
        call!(s, 8, fn(f64), w); call!(s, 10, fn(f64), h); // PageWidth, PageHeight (inches)
        for slot in [12, 14, 16, 18] { call!(s, slot, fn(f64), m); } // margins
        call!(s, 20, fn(i32), c.backgrounds as i32); call!(s, 24, fn(i32), c.headers as i32);
        if c.headers { call!(s, 26, fn(*const u16), wide(title).as_ptr()); call!(s, 28, fn(*const u16), wide(url).as_ptr()); }
        if let Some(s2) = webview::query_interface(s, &IID_SETTINGS2) {
            if c.range && !c.range_text.trim().is_empty() { call!(s2, 30, fn(*const u16), wide(c.range_text.trim()).as_ptr()); } // PageRanges
            call!(s2, 32, fn(i32), PER_SHEET[c.per_sheet.min(PER_SHEET.len() - 1)]); // PagesPerSide
            if for_printer {
                call!(s2, 34, fn(i32), c.copies.clamp(1, 99) as i32); // Copies
                call!(s2, 36, fn(i32), 1); // Collation: collated
                call!(s2, 38, fn(i32), if c.color { 1 } else { 2 }); // ColorMode
                call!(s2, 40, fn(i32), [1, 2, 3][c.two_sided.min(2)]); // Duplex: one-sided, long edge, short edge
                call!(s2, 42, fn(i32), 1); // MediaSize: custom (the chosen paper above)
                call!(s2, 44, fn(*const u16), wide(&c.printer).as_ptr()); // PrinterName
            }
            webview::release(s2);
        }
        Some(s)
    }
}

// ---- Preview ----
unsafe fn request_preview() {
    unsafe {
        let Some(p) = panel() else { return };
        if !p.window.is_null() { crate::KillTimer(p.window, PREVIEW_TIMER); }
        *(&raw mut WAITING) = false;
        *(&raw mut GEN) += 1; let seq = generation();
        p.busy = true; p.error = false; p.status.clear();
        let Some(s) = settings(&p.c, &p.title, &p.url, false) else { fail(p, "Preview unavailable"); return };
        let Some(core16) = webview::query_interface(p.core, &IID_CORE16) else { webview::release(s); fail(p, "Preview unavailable"); return };
        let h = handler(Event::PrintPdf, seq);
        let hr = call!(core16, 115, fn(Obj, Obj), s, h as Obj); // PrintToPdfStream
        webview::release(h as Obj); webview::release(core16); webview::release(s);
        if hr < 0 { fail(p, if hr == 0x80070057u32 as i32 { "Check the page range" } else { "Preview unavailable" }); }
        invalidate();
    }
}
fn fail(p: &mut Panel, text: &str) { p.busy = false; p.error = true; p.status = text.into(); p.save_to = None; unsafe { invalidate(); } }

/// The engine's PDF (ICoreWebView2PrintToPdfStreamCompletedHandler).
pub unsafe fn pdf_ready(seq: u64, hr: i32, stream: Obj) {
    unsafe {
        let Some(p) = panel() else { return };
        if seq != generation() { return; }
        if hr < 0 || stream.is_null() { fail(p, if hr == 0x80070057u32 as i32 { "Check the page range" } else { "Preview unavailable" }); return; }
        let mut bytes = Vec::new(); let mut chunk = vec![0u8; 256 * 1024];
        call!(stream, 5, fn(i64, u32, *mut u64), 0, 0, null_mut()); // Seek to the start
        loop { let mut n = 0u32; let r = call!(stream, 3, fn(*mut u8, u32, *mut u32), chunk.as_mut_ptr(), chunk.len() as u32, &mut n);
            if r < 0 || n == 0 { break; } bytes.extend_from_slice(&chunk[..n as usize]); if bytes.len() > MAX_PDF { fail(p, "This page is too large to preview"); return; } }
        if !bytes.starts_with(b"%PDF") { fail(p, "Preview unavailable"); return; }
        p.pdf = Arc::new(bytes); p.pdf_gen = seq;
        if let Some(path) = p.save_to.take() { finish_save(&path); return; }
        render_page();
    }
}
// Asks the helper for the current page at the size the preview shows it (only that page; the arrows ask for the next one).
unsafe fn render_page() {
    unsafe {
        let Some(p) = panel() else { return };
        if p.pdf.is_empty() { return; }
        if p.job.is_some() { p.again = true; return; }
        if p.io.is_none() {
            if let Some(mut h) = p.helper.take() { let _ = h.kill(); let _ = h.wait(); }
            let Ok(exe) = std::env::current_exe() else { fail(p, "Preview unavailable"); return };
            use std::os::windows::process::CommandExt;
            let child = std::process::Command::new(exe).arg("--print-preview").creation_flags(0x0800_0000)
                .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn();
            let Ok(mut child) = child else { fail(p, "Preview unavailable"); return };
            match (child.stdin.take(), child.stdout.take()) { (Some(i), Some(o)) => p.io = Some((i, o)), _ => { let _ = child.kill(); fail(p, "Preview unavailable"); return; } }
            p.helper = Some(child); p.sent_gen = 0;
        }
        let Some((mut input, mut output)) = p.io.take() else { return };
        let pdf = (p.sent_gen != p.pdf_gen).then(|| p.pdf.clone());
        let area = preview_area(); let (bw, bh) = ((area.right - area.left - px(48.0)).max(40) as u32, (area.bottom - area.top - px(96.0)).max(40) as u32);
        let (page, seq, pdf_gen) = (p.page, generation(), p.pdf_gen);
        let handle = std::thread::spawn(move || {
            let result = (|| {
                let pdf_len = pdf.as_ref().map_or(0, |b| b.len() as u32);
                let mut head = Vec::with_capacity(16); for v in [pdf_len] { head.extend_from_slice(&v.to_le_bytes()); }
                input.write_all(&head)?; if let Some(b) = &pdf { input.write_all(b)?; }
                let mut tail = Vec::with_capacity(12); for v in [page, bw, bh] { tail.extend_from_slice(&v.to_le_bytes()); }
                input.write_all(&tail)?; input.flush()?;
                let pages = read_u32(&mut output)?; let index = read_u32(&mut output)?; let n = read_u32(&mut output)? as usize;
                if n > 64 * 1024 * 1024 { return Err(std::io::Error::other("image too large")); }
                let mut png = vec![0u8; n]; output.read_exact(&mut png)?;
                Ok((pages, index, png))
            })();
            (Some((input, output)), pdf_gen, result)
        });
        p.job = Some(Job { handle, seq }); p.busy = true;
        crate::SetTimer(p.window, POLL_TIMER, 25, null_mut());
    }
}
fn read_u32(r: &mut impl Read) -> std::io::Result<u32> { let mut b = [0u8; 4]; r.read_exact(&mut b)?; Ok(u32::from_le_bytes(b)) }
unsafe fn poll() {
    unsafe {
        let Some(p) = panel() else { return };
        if !p.job.as_ref().is_some_and(|j| j.handle.is_finished()) { if p.job.is_none() { crate::KillTimer(p.window, POLL_TIMER); } return; }
        crate::KillTimer(p.window, POLL_TIMER);
        let Some(job) = p.job.take() else { return };
        let Ok((io, sent, result)) = job.handle.join() else { p.io = None; fail(p, "Preview unavailable"); return };
        match result {
            Err(_) => { p.io = None; if let Some(mut h) = p.helper.take() { let _ = h.kill(); let _ = h.wait(); } fail(p, "Preview unavailable"); return; }
            Ok((pages, index, png)) => {
                p.io = io; p.sent_gen = sent;
                if job.seq == generation() && !p.again {
                    if pages == 0 || png.is_empty() { fail(p, if pages == 0 { "Nothing to print" } else { "Preview unavailable" }); return; }
                    p.pages = pages; p.page = index.min(pages - 1);
                    if let Some(api) = api() {
                        let stream = (api.mem_stream)(png.as_ptr(), png.len() as u32);
                        let mut bmp = null_mut();
                        if !stream.is_null() && (api.bitmap_from_stream)(stream, &mut bmp) == 0 && !bmp.is_null() { if !p.image.is_null() { (api.dispose_image)(p.image); } p.image = bmp; p.busy = false; }
                        else { webview::release(stream); fail(p, "Preview unavailable"); return; }
                        webview::release(stream);
                    }
                    invalidate();
                    return;
                }
            }
        }
        // A newer page or setting is waiting.
        p.again = false;
        if p.pdf_gen == generation() { render_page(); }
    }
}

// ---- Helper process (--print-preview) ----
// Reads requests on stdin: u32 PDF length (0 keeps the last PDF), the PDF, then u32 page, box width, box height. Answers on stdout
// with u32 page count, u32 page shown, u32 PNG length and the PNG. Ends when the browser closes the pipe or exits.
#[link(name = "kernel32")] unsafe extern "system" { fn Sleep(ms: u32); }
pub fn helper_main() -> i32 {
    unsafe {
        let Some(api) = resolve() else { return 2 };
        let ro = LoadLibraryExW(wide("combase.dll").as_ptr(), null_mut(), 0x800);
        let init = if ro.is_null() { null_mut() } else { GetProcAddress(ro, b"RoInitialize\0".as_ptr()) };
        if init.is_null() { return 2; }
        let init: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(init); init(1); // multithreaded
        let (mut input, mut output) = (std::io::stdin().lock(), std::io::stdout().lock());
        let mut doc: Obj = null_mut();
        loop {
            let Ok(len) = read_u32(&mut input) else { return 0 };
            if len > 0 {
                if len as usize > MAX_PDF { return 3; }
                let mut pdf = vec![0u8; len as usize]; if input.read_exact(&mut pdf).is_err() { return 0; }
                webview::release(doc); doc = load(&api, &pdf);
            }
            let (Ok(page), Ok(bw), Ok(bh)) = (read_u32(&mut input), read_u32(&mut input), read_u32(&mut input)) else { return 0 };
            let (pages, index, png) = if doc.is_null() { (0, 0, Vec::new()) } else { render(&api, doc, page, bw.clamp(40, 4096), bh.clamp(40, 4096)) };
            let mut reply = Vec::with_capacity(12 + png.len());
            for v in [pages, index, png.len() as u32] { reply.extend_from_slice(&v.to_le_bytes()); } reply.extend_from_slice(&png);
            if output.write_all(&reply).and_then(|_| output.flush()).is_err() { return 0; }
        }
    }
}
// Waits for a WinRT async call (0 running, 1 done, 2 canceled, 3 failed); gives up after 20 seconds.
unsafe fn wait(op: Obj) -> bool {
    unsafe {
        let Some(info) = webview::query_interface(op, &IID_ASYNC_INFO) else { return false };
        let mut s; let mut waited = 0;
        loop { s = 3; call!(info, 7, fn(*mut i32), &mut s); if s != 0 || waited > 20_000 { break; } Sleep(3); waited += 3; }
        if s == 0 { call!(info, 9, fn()); } // Cancel
        webview::release(info); s == 1
    }
}
unsafe fn load(api: &Api, pdf: &[u8]) -> Obj {
    unsafe {
        let mem = (api.mem_stream)(pdf.as_ptr(), pdf.len() as u32); if mem.is_null() { return null_mut(); }
        let mut input = null_mut(); (api.over_stream)(mem, 0, &IID_RANDOM_ACCESS, &mut input); webview::release(mem);
        let name = hstring(api, "Windows.Data.Pdf.PdfDocument"); let mut statics = null_mut(); (api.factory)(name, &IID_PDF_STATICS, &mut statics); (api.delete_string)(name);
        let mut op = null_mut(); let mut doc = null_mut();
        if !input.is_null() && !statics.is_null() && call!(statics, 8, fn(Obj, *mut Obj), input, &mut op) >= 0 && !op.is_null() && wait(op) { call!(op, 8, fn(*mut Obj), &mut doc); } // LoadFromStreamAsync, GetResults
        webview::release(op); webview::release(statics); webview::release(input);
        doc
    }
}
unsafe fn render(api: &Api, doc: Obj, page: u32, bw: u32, bh: u32) -> (u32, u32, Vec<u8>) {
    unsafe {
        let mut pages = 0u32; call!(doc, 7, fn(*mut u32), &mut pages); // PageCount
        if pages == 0 { return (0, 0, Vec::new()); }
        let index = page.min(pages - 1);
        let mut pg = null_mut(); if call!(doc, 6, fn(u32, *mut Obj), index, &mut pg) < 0 || pg.is_null() { return (pages, index, Vec::new()); }
        let mut size = [0f32; 2]; call!(pg, 10, fn(*mut [f32; 2]), &mut size); // Size (DIPs)
        let aspect = if size[1] > 0.0 { size[0] / size[1] } else { 0.77 };
        let width = (bw as f32).min(bh as f32 * aspect).max(40.0) as u32;
        let name = hstring(api, "Windows.Data.Pdf.PdfPageRenderOptions"); let mut inspectable = null_mut(); (api.activate)(name, &mut inspectable); (api.delete_string)(name);
        let options = if inspectable.is_null() { None } else { webview::query_interface(inspectable, &IID_RENDER_OPTIONS) }; webview::release(inspectable);
        let out = (api.mem_stream)(null(), 0); let mut stream = null_mut(); if !out.is_null() { (api.over_stream)(out, 0, &IID_RANDOM_ACCESS, &mut stream); }
        let mut png = Vec::new();
        if let Some(o) = options {
            let mut op = null_mut();
            if !stream.is_null() { call!(o, 9, fn(u32), width); } // DestinationWidth
            if !stream.is_null() && call!(pg, 7, fn(Obj, Obj, *mut Obj), stream, o, &mut op) >= 0 && !op.is_null() && wait(op) && call!(op, 8, fn()) >= 0 { // RenderToStreamAsync(stream, options)
                call!(out, 5, fn(i64, u32, *mut u64), 0, 0, null_mut());
                let mut chunk = vec![0u8; 64 * 1024];
                loop { let mut n = 0u32; if call!(out, 3, fn(*mut u8, u32, *mut u32), chunk.as_mut_ptr(), chunk.len() as u32, &mut n) < 0 || n == 0 { break; } png.extend_from_slice(&chunk[..n as usize]); if png.len() > 48 * 1024 * 1024 { png.clear(); break; } }
            }
            webview::release(op); webview::release(o);
        }
        webview::release(stream); webview::release(out); webview::release(pg);
        (pages, index, png)
    }
}

// ---- Print and save ----
unsafe fn go() {
    unsafe {
        let Some(p) = panel() else { return };
        if p.sending { return; } // Enter pressed again while the job is on its way: one print, not two
        read_range(p);
        if to_pdf(&p.c) {
            let name = format!("{}.pdf", safe_name(&p.title));
            let Some(path) = crate::pagetools::file_dialog(true, &name, ("PDF document", "*.pdf"), "pdf", "Save as PDF") else { return };
            save_to(path);
        } else {
            let Some(s) = settings(&p.c, &p.title, &p.url, true) else { fail(p, "Printing isn't available"); return };
            let Some(core16) = webview::query_interface(p.core, &IID_CORE16) else { webview::release(s); return };
            let h = handler(Event::PrintDone, 0);
            let hr = call!(core16, 113, fn(Obj, Obj), s, h as Obj); // Print
            webview::release(h as Obj); webview::release(core16); webview::release(s);
            if hr < 0 { fail(p, if hr == 0x80070057u32 as i32 { "Check the page range" } else { "Printing didn't start" }); } else { p.busy = true; p.sending = true; p.status = "Sending to the printer\u{2026}".into(); p.error = false; invalidate(); }
        }
    }
}
// The preview's PDF matches the current settings unless a change is still waiting; then a fresh one is made and saved.
unsafe fn save_to(path: std::path::PathBuf) {
    unsafe {
        let Some(p) = panel() else { return };
        let fresh = !p.pdf.is_empty() && p.pdf_gen == generation() && !p.error && !*(&raw const WAITING);
        if fresh { finish_save(&path); } else { p.save_to = Some(path.clone()); request_preview(); if let Some(p) = panel() && p.error { record("saved=0"); } }
    }
}
unsafe fn finish_save(path: &std::path::Path) {
    unsafe {
        let Some(p) = panel() else { return };
        match std::fs::write(path, p.pdf.as_slice()) {
            Ok(()) => { record(&format!("saved={}", p.pdf.len())); close(); }
            Err(_) => fail(p, "Couldn't save the PDF there"),
        }
    }
}
fn safe_name(title: &str) -> String {
    let t: String = title.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c }).collect::<String>().trim().trim_end_matches('.').trim_end().chars().take(80).collect();
    if t.trim().is_empty() { "Page".into() } else { t }
}
/// The engine's print result (ICoreWebView2PrintCompletedHandler): 0 printed, 1 printer unavailable, 2 other error.
pub unsafe fn printed(hr: i32, result: i32) {
    unsafe {
        record(&format!("printed={hr:#x}:{result}"));
        let Some(p) = panel().filter(|p| p.sending) else { return }; // a panel opened after the printing one was closed is not touched
        p.sending = false;
        if hr >= 0 && result == 0 { close(); return; }
        fail(p, if result == 1 { "That printer isn't available" } else { "Printing didn't work" });
    }
}

// ---- Window ----
unsafe fn create_window() -> bool {
    unsafe {
        let Some(p) = panel() else { return false };
        let cls = wide("RaijinPrintPanel");
        let instance = crate::GetModuleHandleW(null());
        let wc = crate::WndClassEx { size: std::mem::size_of::<crate::WndClassEx>() as u32, style: 0, proc_: proc_, cls: 0, wnd: 0,
            instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512 as _), background: null_mut(), menu: null(), name: cls.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        // WS_POPUP owned by the main window (always above it and its page), WS_EX_TOOLWINDOW (no taskbar button). It takes focus like a dialog.
        p.window = crate::CreateWindowExW(0x80, cls.as_ptr(), wide("Print").as_ptr(), 0x8000_0000 | 0x0200_0000, 0, 0, 1, 1, app().main, null_mut(), instance, null_mut());
        if p.window.is_null() { return false; }
        p.edit = crate::CreateWindowExW(0, wide("EDIT").as_ptr(), wide(&p.c.range_text).as_ptr(), 0x4000_0000 | 0x0001_0000 | 0x0080, 0, 0, 1, 1, p.window, RANGE_EDIT as _, instance, null_mut()); // child, tabstop, autohscroll
        if !p.edit.is_null() { crate::SendMessageW(p.edit, 0x30, app().font as usize, 0); crate::SendMessageW(p.edit, 0x1501, 1, wide("e.g. 1-3, 5").as_ptr() as isize); } // WM_SETFONT, EM_SETCUEBANNER
        place();
        crate::ShowWindow(p.window, 5); crate::SetFocus(p.window);
        crate::SetTimer(p.window, WATCH_TIMER, 400, null_mut());
        true
    }
}
unsafe fn place() {
    unsafe {
        let Some(p) = panel() else { return };
        let a = crate::page_cover(); let mut pt = crate::win32::Point { x: a.left, y: a.top }; crate::ClientToScreen(app().main, &mut pt);
        let mut old = crate::NONE; crate::GetClientRect(p.window, &mut old);
        crate::SetWindowPos(p.window, null_mut(), pt.x, pt.y, (a.right - a.left).max(1), (a.bottom - a.top).max(1), 0x0010 | 0x0004);
        layout_edit();
        let mut now = crate::NONE; crate::GetClientRect(p.window, &mut now);
        if (old.right, old.bottom) != (now.right, now.bottom) && p.pages > 0 { crate::SetTimer(p.window, PREVIEW_TIMER + 10, 200, null_mut()); } // redraw the page at the new size
    }
}
/// The main window moved, resized or changed layout: follow the page area; close when the tab changed or went away.
pub unsafe fn relayout() { unsafe { if is_open() { if !still_valid() { close(); } else { if let Some(p) = panel() && !p.edit.is_null() { crate::SendMessageW(p.edit, 0x30, app().font as usize, 0); } place(); invalidate(); } } } }
unsafe fn still_valid() -> bool {
    unsafe {
        let Some(p) = panel() else { return false }; let a = app();
        a.tabs.get(a.active).is_some_and(|t| t.id == p.tab && t.core == p.core) && crate::IsIconic(a.main) == 0
    }
}
unsafe fn invalidate() { unsafe { if let Some(p) = panel() && !p.window.is_null() { crate::InvalidateRect(p.window, null(), 0); } } }

// Layout in the panel window's client coordinates.
unsafe fn client() -> Rect { unsafe { let mut r = crate::NONE; if let Some(p) = panel() { crate::GetClientRect(p.window, &mut r); } r } }
unsafe fn card() -> Rect {
    unsafe {
        let c = client(); let (w, h) = ((c.right - px(48.0)).min(px(1060.0)).max(px(560.0)), (c.bottom - px(40.0)).min(px(600.0)).max(px(360.0)));
        Rect { left: (c.right - w) / 2, top: (c.bottom - h) / 2, right: (c.right - w) / 2 + w, bottom: (c.bottom - h) / 2 + h }
    }
}
const SIDE_W: f32 = 380.0;
unsafe fn preview_area() -> Rect { unsafe { let k = card(); Rect { right: k.right - px(SIDE_W), ..k } } }
unsafe fn side() -> Rect { unsafe { let k = card(); Rect { left: k.right - px(SIDE_W), ..k } } }
unsafe fn rows_area() -> Rect { unsafe { let s = side(); Rect { left: s.left + px(22.0), top: s.top + px(78.0), right: s.right - px(22.0), bottom: s.bottom - px(84.0) } } }

// The rows shown for the current choices, top to bottom.
fn rows(c: &Choices) -> Vec<(Key, &'static str)> {
    let pdf = to_pdf(c);
    let mut v = vec![(Key::Printer, "Printer")];
    if !pdf { v.push((Key::Copies, "Copies")); }
    v.push((Key::Pages, "Pages"));
    if c.range { v.push((Key::Range, "")); }
    v.push((Key::Layout, "Layout"));
    if !pdf { v.push((Key::Color, "Color")); }
    v.push((Key::More, ""));
    if c.more {
        v.extend([(Key::Paper, "Paper size"), (Key::PerSheet, "Pages per sheet"), (Key::Margins, "Margins"), (Key::Scale, "Scale")]);
        if !pdf { v.push((Key::TwoSided, "Two-sided")); }
        v.extend([(Key::Headers, "Headers and footers"), (Key::Backgrounds, "Background graphics"), (Key::System, "")]);
    }
    v
}
const ROW_H: f32 = 44.0;
fn value_text(c: &Choices, k: Key) -> String {
    match k {
        Key::Printer => c.printer.clone(), Key::Paper => PAPERS[c.paper].0.into(), Key::PerSheet => PER_SHEET[c.per_sheet].to_string(),
        Key::Margins => MARGINS[c.margins].0.into(), Key::Scale => format!("{}%", SCALES[c.scale]), Key::TwoSided => TWO_SIDED[c.two_sided].into(), _ => String::new(),
    }
}
fn segments(k: Key) -> &'static [&'static str] { match k { Key::Pages => &["All", "Range"], Key::Layout => &["Portrait", "Landscape"], Key::Color => &["Color", "Black & white"], _ => &[] } }
fn seg_index(c: &Choices, k: Key) -> i32 { match k { Key::Pages => c.range as i32, Key::Layout => c.landscape as i32, Key::Color => (!c.color) as i32, _ => 0 } }

unsafe fn layout_edit() {
    unsafe {
        let Some(p) = panel() else { return }; if p.edit.is_null() { return; }
        let ra = rows_area(); let list = rows(&p.c);
        match list.iter().position(|(k, _)| *k == Key::Range) {
            Some(i) => { let y = ra.top + px(ROW_H) * i as i32 - p.scroll; let visible = y >= ra.top && y + px(ROW_H) <= ra.bottom;
                crate::SetWindowPos(p.edit, null_mut(), ra.right - px(196.0) + px(14.0), y + px(ROW_H) / 2 - px(10.0), px(196.0) - px(28.0), px(20.0), 0x0004 | 0x0010 | if visible { 0x0040 } else { 0x0080 }); }
            None => { crate::ShowWindow(p.edit, 0); }
        }
    }
}
unsafe fn read_range(p: &mut Panel) {
    unsafe {
        if p.edit.is_null() { return; }
        let mut b = [0u16; 128]; let n = crate::GetWindowTextW(p.edit, b.as_mut_ptr(), 128);
        p.c.range_text = String::from_utf16_lossy(&b[..n.max(0) as usize]).chars().filter(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | ' ')).collect();
    }
}

// ---- Painting ----
unsafe fn text(dc: Obj, s: &str, r: Rect, color: u32, flags: u32) { unsafe { crate::SetTextColor(dc, color); let mut r = r; crate::DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, flags | 0x0800 | 0x20); } }
fn ui_rect(r: &Rect) -> crate::ui::Rect { crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom } }
unsafe fn text_width(dc: Obj, s: &str) -> i32 { unsafe { let mut r = Rect { left: 0, top: 0, right: 2000, bottom: 100 }; crate::DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, 0x400 | 0x20 | 0x800); r.right } }
fn blend(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let x = ((a >> s) & 0xFF) as f32; let y = ((b >> s) & 0xFF) as f32; ((x + (y - x) * t).round() as u32) << s };
    ch(0) | ch(8) | ch(16)
}

unsafe fn paint(dc: Obj) {
    unsafe {
        let Some(p) = panel() else { return }; let s = app().scale;
        let (panel_c, surface, text_c, muted, accent) = (crate::theme::panel(), crate::theme::surface(), crate::theme::text(), crate::theme::muted(), crate::theme::accent());
        let c = client(); let k = card();
        let b = crate::CreateSolidBrush(blend(crate::theme::app_bg(), 0, 0.35)); crate::FillRect(dc, &c, b); crate::DeleteObject(b);
        crate::ui::round_rect(dc, &ui_rect(&k), 20.0 * s, Some(panel_c), Some((blend(panel_c, accent, 0.28), s)));
        crate::SetBkMode(dc, 1);
        p.hits.clear();
        let old = crate::SelectObject(dc, app().font);
        // Preview
        let pa = preview_area();
        let well = blend(panel_c, 0, 0.22);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: pa.left + 1, top: pa.top + 1, right: pa.right, bottom: pa.bottom - 1 }, 19.0 * s, Some(well), None);
        if let Some(api) = api() && !p.image.is_null() {
            let (mut w, mut h) = (0u32, 0u32); (api.image_width)(p.image, &mut w); (api.image_height)(p.image, &mut h);
            let (aw, ah) = ((pa.right - pa.left - px(48.0)) as f32, (pa.bottom - pa.top - px(96.0)) as f32);
            let f = (aw / w.max(1) as f32).min(ah / h.max(1) as f32).min(1.5);
            let (dw, dh) = ((w as f32 * f) as i32, (h as f32 * f) as i32);
            let (x, y) = ((pa.left + pa.right - dw) / 2, pa.top + px(32.0) + ((ah as i32) - dh) / 2);
            crate::ui::round_rect(dc, &crate::ui::Rect { left: x - px(2.0), top: y + px(2.0), right: x + dw + px(2.0), bottom: y + dh + px(5.0) }, 6.0 * s, Some(blend(well, 0, 0.45)), None); // soft shadow
            let mut g = null_mut();
            if (api.from_hdc)(dc, &mut g) == 0 {
                (api.interpolation)(g, 7);
                let mut attr = null_mut();
                if !p.c.color && !to_pdf(&p.c) && (api.attributes)(&mut attr) == 0 { let l = [0.299f32, 0.587, 0.114]; let mut m = [0f32; 25]; for row in 0..3 { for col in 0..3 { m[row * 5 + col] = l[row]; } } m[18] = 1.0; m[24] = 1.0; (api.color_matrix)(attr, 0, 1, &m, null(), 0); }
                (api.draw_rect_rect)(g, p.image, x, y, dw, dh, 0, 0, w as i32, h as i32, 2, attr, null_mut(), null_mut());
                if !attr.is_null() { (api.dispose_attributes)(attr); }
                (api.delete_graphics)(g);
            }
            if p.busy { let mid = (pa.left + pa.right) / 2; let r = Rect { left: mid - px(64.0), top: y + dh / 2 - px(16.0), right: mid + px(64.0), bottom: y + dh / 2 + px(16.0) };
                crate::ui::round_rect(dc, &ui_rect(&r), 16.0 * s, Some(surface), Some((blend(surface, accent, 0.3), s)));
                text(dc, "Updating\u{2026}", r, text_c, 0x1 | 0x4); }
        } else {
            let msg = if p.error && !p.status.is_empty() { p.status.as_str() } else { "Preparing preview\u{2026}" };
            text(dc, msg, pa, muted, 0x1 | 0x4);
        }
        // Pager
        if p.pages > 0 {
            let cy = pa.bottom - px(34.0); let mid = (pa.left + pa.right) / 2;
            let label = format!("Page {} of {}", p.page + 1, p.pages);
            text(dc, &label, Rect { left: mid - px(70.0), top: cy - px(14.0), right: mid + px(70.0), bottom: cy + px(14.0) }, muted, 0x1 | 0x4);
            for (i, hit) in [(0, Hit::Prev), (1, Hit::Next)] {
                let x = if i == 0 { mid - px(92.0) } else { mid + px(92.0) }; let r = Rect { left: x - px(15.0), top: cy - px(15.0), right: x + px(15.0), bottom: cy + px(15.0) };
                let on = if i == 0 { p.page > 0 } else { p.page + 1 < p.pages };
                chip(dc, p, &r, if i == 0 { "\u{2039}" } else { "\u{203A}" }, on, hit);
            }
        }
        // Side: header
        let sd = side();
        crate::SetTextColor(dc, accent);
        let badge = Rect { left: sd.left + px(22.0), top: sd.top + px(22.0), right: sd.left + px(56.0), bottom: sd.top + px(56.0) };
        crate::icons::draw_styled(dc, "\u{E749}", &badge, accent, 36);
        crate::SelectObject(dc, crate::ui::cached_font(px(20.0), 600, "Segoe UI Variable Display"));
        text(dc, "Print", Rect { left: badge.right + px(12.0), top: badge.top - px(3.0), right: sd.right - px(22.0), bottom: badge.top + px(22.0) }, text_c, 0x4 | 0x8000);
        crate::SelectObject(dc, crate::ui::cached_font(px(12.0), 400, "Segoe UI"));
        text(dc, &subtitle(p), Rect { left: badge.right + px(12.0), top: badge.top + px(20.0), right: sd.right - px(22.0), bottom: badge.bottom + px(4.0) }, muted, 0x4 | 0x8000);
        crate::SelectObject(dc, app().font);
        // Rows (scrolled when More settings does not fit)
        let ra = rows_area(); let list = rows(&p.c);
        p.scroll_max = (px(ROW_H) * list.len() as i32 - (ra.bottom - ra.top)).max(0); p.scroll = p.scroll.clamp(0, p.scroll_max);
        let saved = crate::SaveDC(dc); crate::IntersectClipRect(dc, ra.left - px(6.0), ra.top, ra.right + px(6.0), ra.bottom);
        let line = blend(panel_c, crate::theme::line(), 0.7);
        for (i, (key, label)) in list.iter().enumerate() {
            let top = ra.top + px(ROW_H) * i as i32 - p.scroll; let r = Rect { left: ra.left, top, right: ra.right, bottom: top + px(ROW_H) };
            if r.bottom <= ra.top || r.top >= ra.bottom { continue; }
            let line_next = list.get(i + 1).is_some_and(|(k, _)| *k != Key::Range) && !matches!(key, Key::More | Key::System);
            if line_next { let lb = crate::CreateSolidBrush(line); crate::FillRect(dc, &Rect { top: r.bottom - 1, ..r }, lb); crate::DeleteObject(lb); }
            if !label.is_empty() { text(dc, label, Rect { right: r.right - px(200.0), ..r }, text_c, 0x4 | 0x8000); }
            let mid = (r.top + r.bottom) / 2;
            match key {
                Key::Printer | Key::Paper | Key::PerSheet | Key::Margins | Key::Scale | Key::TwoSided => {
                    let b = Rect { left: r.right - px(196.0), top: mid - px(16.0), right: r.right, bottom: mid + px(16.0) };
                    pill(dc, p, &b, *key, false);
                    text(dc, &value_text(&p.c, *key), Rect { left: b.left + px(14.0), right: b.right - px(30.0), ..b }, text_c, 0x4 | 0x8000);
                    text(dc, "\u{25BE}", Rect { left: b.right - px(28.0), right: b.right - px(10.0), ..b }, muted, 0x1 | 0x4);
                }
                Key::Copies => {
                    let n = p.c.copies; let x = r.right - px(15.0);
                    chip(dc, p, &Rect { left: x - px(14.0), top: mid - px(14.0), right: x + px(14.0), bottom: mid + px(14.0) }, "+", n < 99, Hit::Control(Key::Copies, 1));
                    text(dc, &n.to_string(), Rect { left: x - px(58.0), top: r.top, right: x - px(18.0), bottom: r.bottom }, text_c, 0x1 | 0x4);
                    chip(dc, p, &Rect { left: x - px(90.0), top: mid - px(14.0), right: x - px(62.0), bottom: mid + px(14.0) }, "\u{2212}", n > 1, Hit::Control(Key::Copies, -1));
                }
                Key::Pages | Key::Layout | Key::Color => segmented(dc, p, &r, *key),
                Key::Range => { let b = Rect { left: r.right - px(196.0), top: mid - px(16.0), right: r.right, bottom: mid + px(16.0) }; pill(dc, p, &b, Key::Range, true);
                    text(dc, "Pages to print", Rect { right: b.left - px(8.0), ..r }, muted, 0x4 | 0x8000); }
                Key::Headers | Key::Backgrounds => toggle(dc, p, &r, *key, if *key == Key::Headers { p.c.headers } else { p.c.backgrounds }),
                Key::More | Key::System => {
                    let s2 = if *key == Key::More { if p.c.more { "Fewer settings \u{25B4}" } else { "More settings \u{25BE}" } } else { "Use the Windows print dialog" };
                    let w = text_width(dc, s2); let b = Rect { left: r.left, top: mid - px(14.0), right: r.left + w + px(8.0), bottom: mid + px(14.0) };
                    let hit = Hit::Control(*key, 0);
                    focus_ring(dc, &b, hit);
                    text(dc, s2, Rect { left: b.left, right: b.right + px(4.0), ..b }, if p.hot == Some(hit) { blend(accent, text_c, 0.35) } else { accent }, 0x4);
                    p.hits.push((b, hit));
                }
            }
        }
        crate::RestoreDC(dc, saved);
        // Footer: status, Cancel, Print/Save
        let by = sd.bottom - px(58.0);
        let go_label = if to_pdf(&p.c) { "Save" } else { "Print" };
        let go = Rect { left: sd.right - px(22.0) - px(96.0), top: by, right: sd.right - px(22.0), bottom: by + px(36.0) };
        let cancel = Rect { left: go.left - px(106.0), top: by, right: go.left - px(10.0), bottom: by + px(36.0) };
        button(dc, p, &cancel, "Cancel", false, Hit::Cancel);
        button(dc, p, &go, go_label, true, Hit::Go);
        if !p.status.is_empty() && (p.error || !p.image.is_null()) {
            crate::SelectObject(dc, crate::ui::cached_font(px(12.0), 400, "Segoe UI"));
            text(dc, &p.status, Rect { left: sd.left + px(22.0), top: by - px(24.0), right: sd.right - px(22.0), bottom: by - px(4.0) }, if p.error { 0x7A70F0 } else { muted }, 0x4 | 0x8000 | 0x2);
        }
        crate::SelectObject(dc, old);
    }
}
fn subtitle(p: &Panel) -> String {
    if p.pages == 0 { return if p.error { "No preview".into() } else { "Preparing\u{2026}".into() }; }
    if to_pdf(&p.c) { return format!("{} page{}", p.pages, if p.pages == 1 { "" } else { "s" }); }
    let per_copy = if p.c.two_sided > 0 { p.pages.div_ceil(2) } else { p.pages };
    let sheets = per_copy * p.c.copies.max(1);
    format!("{} sheet{} of paper", sheets, if sheets == 1 { "" } else { "s" })
}
unsafe fn focus_ring(dc: Obj, r: &Rect, hit: Hit) {
    unsafe { if focus() == Some(hit) { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left - px(3.0), top: r.top - px(3.0), right: r.right + px(3.0), bottom: r.bottom + px(3.0) }, ((r.bottom - r.top) / 2 + px(3.0)) as f32, None, Some((crate::theme::accent(), 2.0 * app().scale))); } }
}
unsafe fn pill(dc: Obj, p: &mut Panel, r: &Rect, key: Key, edit: bool) {
    unsafe {
        let (surface, accent) = (crate::theme::surface(), crate::theme::accent());
        let hit = Hit::Control(key, 0); let hot = !edit && p.hot == Some(hit);
        let fill = if edit { crate::theme::input() } else if hot { blend(surface, accent, 0.10) } else { surface };
        crate::ui::round_rect(dc, &ui_rect(r), (r.bottom - r.top) as f32 / 2.0, Some(fill), Some((blend(surface, accent, if hot { 0.45 } else { 0.22 }), app().scale)));
        focus_ring(dc, r, hit);
        if !edit { p.hits.push((*r, hit)); }
    }
}
unsafe fn chip(dc: Obj, p: &mut Panel, r: &Rect, glyph: &str, enabled: bool, hit: Hit) {
    unsafe {
        let surface = crate::theme::surface();
        let hot = enabled && p.hot == Some(hit);
        crate::ui::round_rect(dc, &ui_rect(r), (r.bottom - r.top) as f32 / 2.0, Some(if hot { blend(surface, crate::theme::accent(), 0.25) } else { surface }), None);
        focus_ring(dc, r, hit);
        crate::SelectObject(dc, crate::ui::cached_font(px(15.0), 600, "Segoe UI"));
        text(dc, glyph, Rect { top: r.top - px(1.0), ..*r }, if enabled { crate::theme::text() } else { blend(surface, crate::theme::muted(), 0.5) }, 0x1 | 0x4);
        crate::SelectObject(dc, app().font);
        if enabled { p.hits.push((*r, hit)); }
    }
}
unsafe fn segmented(dc: Obj, p: &mut Panel, row: &Rect, key: Key) {
    unsafe {
        let (surface, accent) = (crate::theme::surface(), crate::theme::accent());
        let opts = segments(key); let on = seg_index(&p.c, key);
        let widths: Vec<i32> = opts.iter().map(|o| text_width(dc, o) + px(24.0)).collect();
        let total: i32 = widths.iter().sum::<i32>() + px(4.0); let mid = (row.top + row.bottom) / 2;
        let outer = Rect { left: row.right - total, top: mid - px(16.0), right: row.right, bottom: mid + px(16.0) };
        crate::ui::round_rect(dc, &ui_rect(&outer), px(16.0) as f32, Some(surface), Some((blend(surface, accent, 0.22), app().scale)));
        let mut x = outer.left + px(2.0);
        for (i, (o, w)) in opts.iter().zip(&widths).enumerate() {
            let r = Rect { left: x, top: outer.top + px(2.0), right: x + w, bottom: outer.bottom - px(2.0) }; let hit = Hit::Control(key, i as i32);
            if i as i32 == on { crate::ui::round_rect(dc, &ui_rect(&r), (r.bottom - r.top) as f32 / 2.0, Some(blend(surface, accent, 0.22)), Some((blend(surface, accent, 0.55), app().scale))); }
            else if p.hot == Some(hit) { crate::ui::round_rect(dc, &ui_rect(&r), (r.bottom - r.top) as f32 / 2.0, Some(blend(surface, crate::theme::text(), 0.06)), None); }
            focus_ring(dc, &r, hit);
            text(dc, o, r, if i as i32 == on { accent } else { crate::theme::muted() }, 0x1 | 0x4);
            p.hits.push((r, hit)); x += w;
        }
    }
}
unsafe fn toggle(dc: Obj, p: &mut Panel, row: &Rect, key: Key, on: bool) {
    unsafe {
        let (surface, accent) = (crate::theme::surface(), crate::theme::accent());
        let mid = (row.top + row.bottom) / 2; let r = Rect { left: row.right - px(42.0), top: mid - px(11.0), right: row.right, bottom: mid + px(11.0) };
        crate::ui::round_rect(dc, &ui_rect(&r), px(11.0) as f32, Some(if on { accent } else { surface }), Some((if on { accent } else { blend(surface, crate::theme::muted(), 0.6) }, app().scale)));
        let k = if on { r.right - px(11.0) } else { r.left + px(11.0) };
        crate::ui::round_rect(dc, &crate::ui::Rect { left: k - px(7.0), top: mid - px(7.0), right: k + px(7.0), bottom: mid + px(7.0) }, px(7.0) as f32, Some(if on { crate::theme::panel() } else { crate::theme::muted() }), None);
        let hit = Hit::Control(key, 0); focus_ring(dc, &r, hit); p.hits.push((*row, hit));
    }
}
unsafe fn button(dc: Obj, p: &mut Panel, r: &Rect, label: &str, main: bool, hit: Hit) {
    unsafe {
        let (panel_c, acc) = (crate::theme::panel(), crate::theme::accent());
        let hot = p.hot == Some(hit); let dim = p.busy && main;
        let fill = if main { if dim { blend(panel_c, acc, 0.45) } else if hot { blend(acc, 0xFFFFFF, 0.15) } else { acc } } else if hot { blend(panel_c, acc, 0.12) } else { panel_c };
        crate::ui::round_rect(dc, &ui_rect(r), (r.bottom - r.top) as f32 / 2.0, Some(fill), Some((acc, app().scale)));
        focus_ring(dc, r, hit);
        crate::SelectObject(dc, crate::ui::cached_font(px(14.0), 600, "Segoe UI"));
        text(dc, label, *r, if main { blend(acc, 0, 0.82) } else { acc }, 0x1 | 0x4);
        crate::SelectObject(dc, app().font);
        if !dim { p.hits.push((*r, hit)); }
    }
}

// ---- Input ----
unsafe fn changed(rebuild: bool) {
    unsafe {
        let Some(p) = panel() else { return };
        layout_edit(); invalidate();
        if rebuild { crate::SetTimer(p.window, PREVIEW_TIMER, 250, null_mut()); *(&raw mut WAITING) = true; p.busy = true; }
    }
}
unsafe fn activate(hit: Hit) {
    unsafe {
        let Some(p) = panel() else { return };
        match hit {
            Hit::Cancel => close(),
            Hit::Go => go(),
            Hit::Prev => if p.page > 0 { p.page -= 1; render_page(); invalidate(); },
            Hit::Next => if p.page + 1 < p.pages { p.page += 1; render_page(); invalidate(); },
            Hit::Control(key, sub) => match key {
                Key::Copies => { p.c.copies = (p.c.copies as i32 + sub).clamp(1, 99) as u32; changed(false); }
                Key::Pages => { if p.c.range != (sub == 1) { p.c.range = sub == 1; changed(true); } if p.c.range && !p.edit.is_null() { crate::SetFocus(p.edit); } }
                Key::Layout => if p.c.landscape != (sub == 1) { p.c.landscape = sub == 1; changed(true); },
                Key::Color => { p.c.color = sub == 0; changed(false); }
                Key::Headers => { p.c.headers = !p.c.headers; changed(true); }
                Key::Backgrounds => { p.c.backgrounds = !p.c.backgrounds; changed(true); }
                Key::More => { p.c.more = !p.c.more; if !p.c.more { crate::motion::glide_stop(crate::motion::SCROLL_PRINT); p.scroll = 0; } changed(false); }
                Key::System => { let core = p.core; webview::add_ref(core); close(); if let Some(c16) = webview::query_interface(core, &IID_CORE16) { call!(c16, 114, fn(i32), 1); webview::release(c16); } webview::release(core); } // ShowPrintUI(system)
                Key::Printer | Key::Paper | Key::PerSheet | Key::Margins | Key::Scale | Key::TwoSided => choose(key),
                Key::Range => {}
            },
        }
    }
}
// A drop-down: Raijin's menu under the control; the choice applies at once.
unsafe fn choose(key: Key) {
    unsafe {
        let Some(p) = panel() else { return };
        let options: Vec<String> = match key {
            Key::Printer => p.printers.clone(), Key::Paper => PAPERS.iter().map(|x| x.0.to_string()).collect(), Key::PerSheet => PER_SHEET.iter().map(|n| n.to_string()).collect(),
            Key::Margins => MARGINS.iter().map(|x| x.0.to_string()).collect(), Key::Scale => SCALES.iter().map(|n| format!("{n}%")).collect(), Key::TwoSided => TWO_SIDED.iter().map(|x| x.to_string()).collect(), _ => return,
        };
        let Some((r, _)) = p.hits.iter().find(|(_, h)| *h == Hit::Control(key, 0)).copied() else { return };
        let current = value_text(&p.c, key);
        let items = options.iter().enumerate().map(|(i, o)| { let mut it = crate::menu_style::ListItem::new(i + 1, o.clone(), true, if key == Key::Printer { if i == 0 { "\u{E74E}" } else { "\u{E749}" } } else { "" }); it.checked = *o == current; it }).collect();
        let mut pt = crate::win32::Point { x: r.left, y: r.bottom + px(4.0) }; crate::ClientToScreen(p.window, &mut pt);
        let chosen = crate::menu_style::show_list(items, [pt.x, pt.y], 220.0);
        let Some(p) = panel() else { return };
        if chosen == 0 || chosen > options.len() { return; }
        let i = chosen - 1;
        let was_pdf = to_pdf(&p.c);
        match key { Key::Printer => p.c.printer = options[i].clone(), Key::Paper => p.c.paper = i, Key::PerSheet => p.c.per_sheet = i, Key::Margins => p.c.margins = i, Key::Scale => p.c.scale = i, Key::TwoSided => p.c.two_sided = i, _ => {} }
        changed(matches!(key, Key::Paper | Key::PerSheet | Key::Margins | Key::Scale) || was_pdf != to_pdf(&p.c));
    }
}
unsafe fn hit_at(x: i32, y: i32) -> Option<Hit> { let ra = unsafe { rows_area() }; panel().and_then(|p| p.hits.iter().rev().find(|(r, h)| x >= r.left && x < r.right && y >= r.top && y < r.bottom && (!matches!(h, Hit::Control(..)) || (y >= ra.top && y < ra.bottom))).map(|(_, h)| *h)) }
// Every control the keyboard reaches: the page arrows, the rows from top to bottom (also those scrolled out of sight), then the two buttons.
fn order(p: &Panel) -> Vec<Hit> {
    let mut v = Vec::new();
    if p.pages > 0 { if p.page > 0 { v.push(Hit::Prev); } if p.page + 1 < p.pages { v.push(Hit::Next); } }
    for (key, _) in rows(&p.c) {
        match key {
            Key::Copies => { if p.c.copies > 1 { v.push(Hit::Control(key, -1)); } if p.c.copies < 99 { v.push(Hit::Control(key, 1)); } }
            Key::Pages | Key::Layout | Key::Color => v.extend((0..segments(key).len() as i32).map(|i| Hit::Control(key, i))),
            Key::Range if p.edit.is_null() => {}
            _ => v.push(Hit::Control(key, 0)),
        }
    }
    v.push(Hit::Cancel); if !p.busy { v.push(Hit::Go); }
    v
}
/// Tab, Enter and Esc while the page-range box has the focus: the panel's keys, as everywhere else in it.
pub unsafe fn key_message(m: &crate::Msg) -> bool {
    unsafe {
        if m.message != 0x0100 || !matches!(m.wparam, 0x09 | 0x0D | 0x1B) || panel().is_none_or(|p| p.edit.is_null() || m.hwnd != p.edit) { return false; }
        key(m.wparam)
    }
}
unsafe fn key(vk: usize) -> bool {
    unsafe {
        let Some(p) = panel() else { return false };
        let shift = crate::GetKeyState(0x10) < 0;
        match vk {
            0x1B => { close(); true }
            0x09 => { // Tab: the next control, in the order they are shown; a row scrolled out of sight is scrolled in
                let list = order(p); let n = list.len(); if n == 0 { return true; }
                const RANGE: Hit = Hit::Control(Key::Range, 0);
                let at = if !p.edit.is_null() && crate::GetFocus() == p.edit { Some(RANGE) } else { focus() };
                let next = list[match at.and_then(|h| list.iter().position(|x| *x == h)) { Some(i) => if shift { (i + n - 1) % n } else { (i + 1) % n }, None => if shift { n - 1 } else { 0 } }];
                if let Hit::Control(k, _) = next && let Some(i) = rows(&p.c).iter().position(|(x, _)| *x == k) {
                    let ra = rows_area(); let top = px(ROW_H) * i as i32; let max = (px(ROW_H) * rows(&p.c).len() as i32 - (ra.bottom - ra.top)).max(0);
                    crate::motion::glide_stop(crate::motion::SCROLL_PRINT); p.scroll = p.scroll.min(top).max(top + px(ROW_H) - (ra.bottom - ra.top)).clamp(0, max); layout_edit();
                }
                if next == RANGE { set_focus(None); crate::SetFocus(p.edit); crate::SendMessageW(p.edit, 0xB1, 0, -1); } else { set_focus(Some(next)); crate::SetFocus(p.window); }
                invalidate(); true
            }
            0x0D | 0x20 => { match focus() { Some(h) => activate(h), None if vk == 0x0D => activate(Hit::Go), None => {} } true }
            0x25 | 0x27 => { // Left/Right: the focused segment or copies, else the page arrows
                match focus() {
                    Some(Hit::Control(k @ (Key::Pages | Key::Layout | Key::Color), _)) => { let n = segments(k).len() as i32; let i = (seg_index(&p.c, k) + if vk == 0x27 { 1 } else { -1 }).clamp(0, n - 1); activate(Hit::Control(k, i)); set_focus(Some(Hit::Control(k, i))); }
                    Some(Hit::Control(Key::Copies, _)) => activate(Hit::Control(Key::Copies, if vk == 0x27 { 1 } else { -1 })),
                    _ => activate(if vk == 0x27 { Hit::Next } else { Hit::Prev }),
                }
                true
            }
            0x21 | 0x22 => { activate(if vk == 0x22 { Hit::Next } else { Hit::Prev }); true }
            _ => false,
        }
    }
}
unsafe fn scrolled_to(at: i32) { unsafe { if let Some(p) = panel() { p.scroll = at.clamp(0, p.scroll_max); layout_edit(); invalidate(); } } }
unsafe extern "system" fn proc_(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        match m {
            0x000F => { // WM_PAINT, double-buffered
                let mut ps: crate::Paint = std::mem::zeroed(); let dc = crate::BeginPaint(h, &mut ps);
                let c = client(); let mem = crate::CreateCompatibleDC(dc); let bmp = crate::CreateCompatibleBitmap(dc, c.right.max(1), c.bottom.max(1)); let old = crate::SelectObject(mem, bmp);
                paint(mem); crate::BitBlt(dc, 0, 0, c.right, c.bottom, mem, 0, 0, 0x00CC0020);
                crate::SelectObject(mem, old); crate::DeleteObject(bmp); crate::DeleteDC(mem); crate::EndPaint(h, &ps); 0
            }
            0x0014 => 1,
            0x0113 => { match w {
                PREVIEW_TIMER => { crate::KillTimer(h, PREVIEW_TIMER); if let Some(p) = panel() { read_range(p); } request_preview(); }
                11 => { crate::KillTimer(h, 11); render_page(); }
                POLL_TIMER => poll(),
                WATCH_TIMER => if !still_valid() { close(); },
                _ => {} } 0 }
            0x0200 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); let hit = hit_at(x, y); crate::ui::track_leave(h);
                if let Some(p) = panel() && p.hot != hit { p.hot = hit; invalidate(); } 0 }
            0x02A3 => { if let Some(p) = panel() && p.hot.is_some() { p.hot = None; invalidate(); } 0 } // WM_MOUSELEAVE
            0x0201 => { let (x, y) = ((l & 0xFFFF) as i16 as i32, ((l >> 16) & 0xFFFF) as i16 as i32); crate::SetFocus(h);
                if let Some(hit) = hit_at(x, y) { set_focus(None); activate(hit); }
                else { let k = card(); if !(x >= k.left && x < k.right && y >= k.top && y < k.bottom) { close(); } } // a click on the dimmed page closes the panel
                0 }
            0x020A => { if let Some(p) = panel() { let d = (w >> 16) as u16 as i16 as i32; crate::motion::glide(crate::motion::SCROLL_PRINT, p.scroll, -d * px(ROW_H) / 120, p.scroll_max, d % 120 == 0, scrolled_to); } 0 }
            0x0100 | 0x0104 => { if key(w) { 0 } else { crate::DefWindowProcW(h, m, w, l) } }
            0x0133 => { crate::SetTextColor(w as Obj, crate::theme::input_text()); crate::SetBkColor(w as Obj, crate::theme::input()); crate::theme::edit_brush() as isize } // WM_CTLCOLOREDIT: the range box in the theme
            0x0087 => 0x0004 | 0x0001, // WM_GETDLGCODE: arrows and Tab come here
            0x0111 => { if (w & 0xFFFF) == RANGE_EDIT && (w >> 16) == 0x0300 { if let Some(p) = panel() { read_range(p); } changed(true); } 0 } // EN_CHANGE
            _ => crate::DefWindowProcW(h, m, w, l),
        }
    }
}

// ---- Test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        match arg {
            "open" => crate::pagetools::print(),
            "close" => close(),
            "print" => go(),
            "next" => activate(Hit::Next),
            _ => if let Some(path) = arg.strip_prefix("save:") { if let Some(p) = panel() { read_range(p); } save_to(std::path::PathBuf::from(path)); }
                else if let Some((k, v)) = arg.strip_prefix("set:").and_then(|s| s.split_once('=')) && let Some(p) = panel() {
                    match k {
                        "printer" => { let was = to_pdf(&p.c); if p.printers.iter().any(|n| n == v) { p.c.printer = v.into(); } let now = to_pdf(&p.c); changed(was != now); }
                        "copies" => { p.c.copies = v.parse().unwrap_or(1).clamp(1, 99); changed(false); }
                        "range" => { p.c.range = !v.is_empty(); if !p.edit.is_null() { crate::SetWindowTextW(p.edit, wide(v).as_ptr()); } p.c.range_text = v.into(); changed(true); }
                        "landscape" => { p.c.landscape = v == "1"; changed(true); }
                        "color" => { p.c.color = v == "1"; changed(false); }
                        "per-sheet" => { p.c.per_sheet = PER_SHEET.iter().position(|n| n.to_string() == v).unwrap_or(0); changed(true); }
                        "more" => { p.c.more = v == "1"; changed(false); }
                        _ => {}
                    }
                },
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        let log = (*(&raw const LOG)).clone();
        match panel() {
            None => format!("open=false;last={log}\n"),
            Some(p) => {
                let (mut w, mut h) = (0u32, 0u32); if let Some(api) = api() && !p.image.is_null() { (api.image_width)(p.image, &mut w); (api.image_height)(p.image, &mut h); }
                format!("open=true;pages={};page={};image={}x{};busy={};error={};status={};printer={};printers={};pdfBytes={};landscape={};copies={};range={};rows={};last={log}\n",
                    p.pages, p.page + 1, w, h, p.busy, p.error, p.status, p.c.printer, p.printers.len(), p.pdf.len(), p.c.landscape, p.c.copies, p.c.range_text, rows(&p.c).len())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn base() -> Choices { Choices { printer: "Office".into(), copies: 2, range: false, range_text: String::new(), landscape: false, color: true, paper: 0, per_sheet: 0, margins: 0, scale: 3, two_sided: 0, headers: false, backgrounds: false, more: false } }
    #[test]
    fn rows_follow_the_choices() {
        let mut c = base(); assert_eq!(rows(&c).len(), 6);
        c.more = true; assert_eq!(rows(&c).len(), 14);
        c.printer = SAVE_PDF.into(); let r = rows(&c); assert!(!r.iter().any(|(k, _)| matches!(k, Key::Copies | Key::Color | Key::TwoSided)));
        c.range = true; assert!(rows(&c).iter().any(|(k, _)| *k == Key::Range));
    }
    #[test]
    fn file_names_are_safe_and_sheets_count() {
        assert_eq!(safe_name("a<b>:c/d?."), "a b  c d");
        assert_eq!(safe_name("   "), "Page");
        let mut p = Panel { window: null_mut(), edit: null_mut(), tab: 0, core: null_mut(), title: String::new(), url: String::new(), printers: Vec::new(), c: base(), pdf: Arc::new(Vec::new()), pdf_gen: 0, pages: 3, page: 0, image: null_mut(), helper: None, io: None, sent_gen: 0, job: None, again: false, busy: false, sending: false, status: String::new(), error: false, save_to: None, hits: Vec::new(), hot: None, scroll: 0, scroll_max: 0 };
        assert_eq!(subtitle(&p), "6 sheets of paper");
        p.c.two_sided = 1; assert_eq!(subtitle(&p), "4 sheets of paper");
        p.c.printer = SAVE_PDF.into(); assert_eq!(subtitle(&p), "3 pages");
        assert_eq!(blend(0x000000, 0xFFFFFF, 0.5), 0x808080);
    }
}
