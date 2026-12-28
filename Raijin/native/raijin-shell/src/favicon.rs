//! Website icons on tabs. WebView2 tells a tab when its page's icon changes (FaviconChanged) and hands over that icon as a PNG
//! it encoded itself (GetFavicon): nothing is fetched again and nothing is stored on disk. The PNG is kept in memory per tab
//! (bounded) and decoded once by Windows' own GDI+ into a small premultiplied bitmap at the tab icon's exact size.
use crate::webview::{self, call, handler, Event, Guid, Obj};
use std::ffi::c_void;
use std::ptr::null_mut;

const CORE15: Guid = Guid(0x517b2d1d, 0x7dae, 0x4a66, [0xa4, 0xf4, 0x10, 0x35, 0x2f, 0xfb, 0x95, 0x18]); // ICoreWebView2_15
const MAX_PNG: usize = 256 * 1024;
const MAX_TABS: usize = 512;

struct Icon { tab: u64, png: Vec<u8>, bitmap: Obj, size: i32 }
static mut ICONS: Vec<Icon> = Vec::new();
fn icons() -> &'static mut Vec<Icon> { unsafe { &mut *(&raw mut ICONS) } }

/// Subscribes a tab's web view to icon changes (silently does nothing on a runtime without ICoreWebView2_15).
pub unsafe fn attach(core: Obj, tab: u64) {
    unsafe {
        let Some(c15) = webview::query_interface(core, &CORE15) else { return; };
        let h = handler(Event::FaviconChanged, tab); let mut token = 0i64;
        call!(c15, 109, fn(*mut webview::Handler, *mut i64), h, &mut token); // add_FaviconChanged
        webview::release(h as Obj); webview::release(c15);
    }
}
/// FaviconChanged: ask for the new icon as PNG.
pub unsafe fn changed(tab: u64, core: Obj) {
    unsafe {
        if core.is_null() { return; }
        let Some(c15) = webview::query_interface(core, &CORE15) else { return; };
        let h = handler(Event::Favicon, tab);
        call!(c15, 112, fn(i32, *mut webview::Handler), 0, h); // GetFavicon(PNG)
        webview::release(h as Obj); webview::release(c15);
    }
}
/// GetFavicon completed: keep the PNG (an empty stream means the page has no icon: the tab shows its glyph again).
pub unsafe fn received(tab: u64, hr: i32, stream: Obj) -> bool {
    unsafe {
        let png = if hr >= 0 && !stream.is_null() { read(stream) } else { None };
        let list = icons();
        let old = list.iter().position(|i| i.tab == tab);
        let same = match (&old, &png) { (Some(i), Some(p)) => list[*i].png == *p, (None, None) => true, _ => false };
        if same { return false; }
        if let Some(i) = old { forget_at(i); }
        if let Some(png) = png.filter(|p| looks_like_png(p)) {
            if list.len() >= MAX_TABS { forget_at(0); }
            list.push(Icon { tab, png, bitmap: null_mut(), size: 0 });
        }
        true
    }
}
/// The tab's icon as a bitmap `size` pixels square (32-bit, premultiplied alpha), decoded on first use at that size.
pub unsafe fn bitmap(tab: u64, size: i32) -> Option<Obj> {
    unsafe {
        let icon = icons().iter_mut().find(|i| i.tab == tab)?;
        if icon.bitmap.is_null() || icon.size != size {
            if !icon.bitmap.is_null() { crate::DeleteObject(icon.bitmap); icon.bitmap = null_mut(); }
            icon.bitmap = decode(&icon.png, size).unwrap_or(null_mut()); icon.size = size;
        }
        (!icon.bitmap.is_null()).then_some(icon.bitmap)
    }
}
/// The tab's icon as the engine's PNG (bookmark_icons keeps it for a bookmarked site).
pub fn png(tab: u64) -> Option<Vec<u8>> { icons().iter().find(|i| i.tab == tab).map(|i| i.png.clone()) }
/// Draws the tab's icon centred in `r`; false when it has none (the caller draws its glyph).
pub unsafe fn draw(dc: Obj, tab: u64, r: &crate::Rect, size: i32) -> bool {
    unsafe {
        let Some(b) = bitmap(tab, size) else { return false; };
        blit(dc, b, r, size); true
    }
}
/// Draws a decoded icon bitmap centred in `r`.
pub unsafe fn blit(dc: Obj, b: Obj, r: &crate::Rect, size: i32) {
    unsafe {
        let mem = crate::CreateCompatibleDC(dc); let old = crate::SelectObject(mem, b);
        let (x, y) = ((r.left + r.right - size) / 2, (r.top + r.bottom - size) / 2);
        GdiAlphaBlend(dc, x, y, size, size, mem, 0, 0, size, size, 0x01FF_0000); // AC_SRC_OVER, 255, AC_SRC_ALPHA
        crate::SelectObject(mem, old); crate::DeleteDC(mem);
    }
}
/// A closed tab's icon goes with it.
pub fn forget(tab: u64) { if let Some(i) = icons().iter().position(|i| i.tab == tab) { forget_at(i); } }
fn forget_at(i: usize) { let icon = icons().remove(i); if !icon.bitmap.is_null() { unsafe { crate::DeleteObject(icon.bitmap); } } }

fn looks_like_png(p: &[u8]) -> bool { p.len() > 8 && p.starts_with(b"\x89PNG\r\n\x1a\n") }
// IStream::Read (ISequentialStream slot 3), bounded.
unsafe fn read(stream: Obj) -> Option<Vec<u8>> {
    unsafe {
        let mut out = Vec::new(); let mut buf = [0u8; 8192];
        loop {
            let mut got = 0u32;
            let hr = call!(stream, 3, fn(*mut c_void, u32, *mut u32), buf.as_mut_ptr().cast(), buf.len() as u32, &mut got);
            if hr < 0 { return None; }
            if got == 0 { break; }
            out.extend_from_slice(&buf[..got as usize]);
            if out.len() > MAX_PNG { return None; }
            if hr == 1 { break; } // S_FALSE: end of stream
        }
        (!out.is_empty()).then_some(out)
    }
}

#[link(name = "gdi32")] unsafe extern "system" {
    fn GdiAlphaBlend(dst: Obj, x: i32, y: i32, w: i32, h: i32, src: Obj, sx: i32, sy: i32, sw: i32, sh: i32, blend: u32) -> i32;
    fn CreateDIBSection(dc: Obj, info: *const c_void, usage: u32, bits: *mut *mut u32, section: Obj, offset: u32) -> Obj;
}
#[link(name = "kernel32")] unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Obj, flags: u32) -> Obj;
    fn GetProcAddress(module: Obj, name: *const u8) -> Obj;
}
#[repr(C)] struct BitmapInfo { size: u32, width: i32, height: i32, planes: u16, bits: u16, compression: u32, image: u32, xppm: i32, yppm: i32, used: u32, important: u32, colors: u32 }

type G = *mut c_void;
struct Gdip {
    mem_stream: unsafe extern "system" fn(*const u8, u32) -> Obj, // shlwapi SHCreateMemStream
    from_stream: unsafe extern "system" fn(Obj, *mut G) -> i32,
    from_scan0: unsafe extern "system" fn(i32, i32, i32, i32, *mut u8, *mut G) -> i32,
    context: unsafe extern "system" fn(G, *mut G) -> i32,
    interpolation: unsafe extern "system" fn(G, i32) -> i32,
    draw: unsafe extern "system" fn(G, G, i32, i32, i32, i32) -> i32,
    dispose: unsafe extern "system" fn(G) -> i32,
    del_graphics: unsafe extern "system" fn(G) -> i32,
}
static mut GDIP: Option<Option<Gdip>> = None;
fn gdip() -> Option<&'static Gdip> {
    unsafe {
        if (*(&raw const GDIP)).is_none() {
            crate::ui::initialize(); // GdiplusStartup (shared with the rounded shapes)
            let m = LoadLibraryExW(webview::wide("gdiplus.dll").as_ptr(), null_mut(), 0x800); // System32 only
            let found = (!m.is_null()).then(|| {
                let names: [&[u8]; 7] = [b"GdipCreateBitmapFromStream\0", b"GdipCreateBitmapFromScan0\0", b"GdipGetImageGraphicsContext\0", b"GdipSetInterpolationMode\0", b"GdipDrawImageRectI\0", b"GdipDisposeImage\0", b"GdipDeleteGraphics\0"];
                let p: Vec<Obj> = names.iter().map(|n| GetProcAddress(m, n.as_ptr())).collect();
                if p.iter().any(|x| x.is_null()) { return None; }
                let shlwapi = LoadLibraryExW(webview::wide("shlwapi.dll").as_ptr(), null_mut(), 0x800);
                let mem = if shlwapi.is_null() { null_mut() } else { GetProcAddress(shlwapi, b"SHCreateMemStream\0".as_ptr()) };
                if mem.is_null() { return None; }
                Some(Gdip { mem_stream: std::mem::transmute(mem), from_stream: std::mem::transmute(p[0]), from_scan0: std::mem::transmute(p[1]), context: std::mem::transmute(p[2]), interpolation: std::mem::transmute(p[3]), draw: std::mem::transmute(p[4]), dispose: std::mem::transmute(p[5]), del_graphics: std::mem::transmute(p[6]) })
            }).flatten();
            *(&raw mut GDIP) = Some(found);
        }
        (*(&raw const GDIP)).as_ref().and_then(|g| g.as_ref())
    }
}
// PNG -> size x size 32-bit top-down DIB with premultiplied alpha (GDI+ PixelFormat32bppPARGB writes straight into it).
pub unsafe fn decode(png: &[u8], size: i32) -> Option<Obj> {
    unsafe {
        if size <= 0 || size > 256 { return None; }
        let g = gdip()?;
        let stream = (g.mem_stream)(png.as_ptr(), png.len() as u32); if stream.is_null() { return None; }
        let mut image: G = null_mut(); let ok = (g.from_stream)(stream, &mut image) == 0 && !image.is_null();
        webview::release(stream);
        if !ok { return None; }
        let info = BitmapInfo { size: 40, width: size, height: -size, planes: 1, bits: 32, compression: 0, image: 0, xppm: 0, yppm: 0, used: 0, important: 0, colors: 0 };
        let mut bits: *mut u32 = null_mut();
        let dib = CreateDIBSection(null_mut(), (&raw const info).cast(), 0, &mut bits, null_mut(), 0);
        let mut drawn = false;
        if !dib.is_null() && !bits.is_null() {
            let mut target: G = null_mut();
            if (g.from_scan0)(size, size, size * 4, 0x000E200B, bits.cast(), &mut target) == 0 && !target.is_null() { // PixelFormat32bppPARGB
                let mut graphics: G = null_mut();
                if (g.context)(target, &mut graphics) == 0 && !graphics.is_null() {
                    (g.interpolation)(graphics, 7); // high-quality bicubic
                    drawn = (g.draw)(graphics, image, 0, 0, size, size) == 0;
                    (g.del_graphics)(graphics);
                }
                (g.dispose)(target);
            }
        }
        (g.dispose)(image);
        if !drawn { if !dib.is_null() { crate::DeleteObject(dib); } return None; }
        Some(dib)
    }
}

#[cfg(test)] mod tests {
    #[test] fn only_png_bytes_are_kept() {
        assert!(super::looks_like_png(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"));
        assert!(!super::looks_like_png(b"GIF89a......"));
        assert!(!super::looks_like_png(b"\x89PNG"));
    }
}
