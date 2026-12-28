// Page tools and the main menu, as in the WPF shell (HandleActionAsync): zoom (30-300% in 10% steps, per tab, saved
// with the session), find on page (the engine's own find bar), print, developer tools, a page screenshot saved as PNG
// (visible area of a loaded web page; never into the browser profile), mute and keep-awake per tab, and reopening up
// to 50 closed tabs. The main menu (toolbar button at the right) lists these with their shortcuts.
use crate::{app, call, handler, tab_index, webview::{self, wide, Event, Guid, Obj}, Rect};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

const IID_CORE16: Guid = Guid(0x0EB34DC9, 0x9F91, 0x41E1, [0x86, 0x39, 0x95, 0xCD, 0x59, 0x43, 0x90, 0x6B]);
const IID_CORE28: Guid = Guid(0x62e50381, 0x5bf5, 0x51a8, [0xaa, 0xe0, 0xf2, 0x0a, 0x3a, 0x9c, 0x8a, 0x90]);
const IID_ENV15: Guid = Guid(0x2ac5ebfb, 0xe654, 0x5961, [0xa6, 0x67, 0x79, 0x71, 0x88, 0x5c, 0x7b, 0x27]);
pub const MAX_CLOSED: usize = 50;
// The browser print preview, as WPF. Observed 0.9.41: while it is pending in a background (never foreground) test window,
// new pages are not created; foreground use is not yet verified.
const SYSTEM_PRINT_DIALOG: i32 = 1;
const MAX_PNG: usize = 64 * 1024 * 1024;

// Results of the last tool calls, for the fixture state file.
#[derive(Default)]
pub struct Trace { pub find: Option<i32>, pub print: Option<i32>, pub devtools: Option<i32>, pub screenshot: String, pub controller_error: Option<i32> }
static mut TRACE: Option<Trace> = None;
pub fn trace() -> &'static mut Trace { unsafe { (*(&raw mut TRACE)).get_or_insert_with(Trace::default) } }

fn active_core() -> Obj { app().tabs.get(app().active).map_or(null_mut(), |t| t.core) }

// Zoom: the controller holds the live factor (Ctrl+wheel changes it there too); a tab without a page keeps its own.
pub unsafe fn zoom_of(index: usize) -> f64 {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return 1.0 };
        if t.controller.is_null() { return t.zoom; }
        let mut z = 1.0f64; if call!(t.controller, 7, fn(*mut f64), &mut z) >= 0 { z } else { t.zoom }
    }
}
pub fn clamp_zoom(z: f64) -> f64 { ((z * 10.0).round() / 10.0).clamp(0.3, 3.0) }
// step: +1 in, -1 out, 0 reset.
pub unsafe fn zoom(step: i32) {
    unsafe {
        let i = app().active;
        let Some(t) = app().tabs.get(i) else { return };
        let z = if step == 0 { 1.0 } else { clamp_zoom(zoom_of(i) + 0.1 * step as f64) };
        let controller = t.controller;
        app().tabs[i].zoom = z;
        if !controller.is_null() { call!(controller, 8, fn(f64), z); }
        crate::refresh_address_layout();
        remember_zoom(i); // zoom per site (the engine's own zoom event also records Ctrl+wheel)
    }
}

// Zoom per site (as in Edge and Chrome): a site zoomed once opens at that zoom on every visit; other sites open at 100%. Normal
// windows keep the list in native-site-zoom.v1 (host<TAB>percent, at most 500 sites, 64 KB); private windows use it but keep their
// own changes in memory. Clearing browsing history removes entries.
const ZOOM_FILE: &str = "native-site-zoom.v1"; const ZOOM_SITES: usize = 500;
static mut SITE_ZOOM: Option<Vec<(String, u16)>> = None; // oldest first
static mut TAB_SITE: Vec<(u64, String)> = Vec::new();    // the site each tab last showed
pub fn site_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    (!host.is_empty() && host.len() <= 260).then_some(host)
}
pub fn parse_site_zooms(text: &str) -> Vec<(String, u16)> {
    let mut out: Vec<(String, u16)> = Vec::new();
    for l in text.lines() {
        let Some((h, p)) = l.split_once('\t') else { continue };
        let Ok(p) = p.trim().parse::<u16>() else { continue };
        if h.is_empty() || h.len() > 260 || h.contains(char::is_whitespace) || !(30..=300).contains(&p) || p == 100 || out.iter().any(|(x, _)| x == h) { continue; }
        out.push((h.to_string(), p)); if out.len() >= ZOOM_SITES { break; }
    }
    out
}
unsafe fn zooms() -> &'static mut Vec<(String, u16)> {
    unsafe { (*(&raw mut SITE_ZOOM)).get_or_insert_with(|| {
        let path = app().data.join(ZOOM_FILE);
        if std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 65_536) { std::fs::read_to_string(&path).map(|t| parse_site_zooms(&t)).unwrap_or_default() } else { Vec::new() }
    }) }
}
unsafe fn save_zooms() {
    unsafe {
        if app().preferences.private { return; }
        let text: String = zooms().iter().map(|(h, p)| format!("{h}\t{p}\n")).collect();
        let path = app().data.join(ZOOM_FILE); let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, text).is_ok() { let _ = std::fs::rename(&tmp, &path); }
    }
}
/// The page's zoom changed (Ctrl+wheel, the menu, the zoom panel or Raijin itself): remembered for its site.
pub unsafe fn remember_zoom(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return };
        if t.internal { return; }
        let Some(site) = site_of(&t.url) else { return };
        let p = (clamp_zoom(zoom_of(index)) * 100.0).round() as u16;
        let z = zooms(); let old = z.iter().position(|(h, _)| *h == site);
        let changed = match (old, p == 100) {
            (Some(i), true) => { z.remove(i); true }
            (Some(i), false) => if z[i].1 != p { z.remove(i); z.push((site, p)); true } else { false },
            (None, true) => false,
            (None, false) => { z.push((site, p)); if z.len() > ZOOM_SITES { z.remove(0); } true }
        };
        if changed { save_zooms(); }
    }
}
unsafe fn set_tab_zoom(index: usize, z: f64) {
    unsafe {
        let t = &mut app().tabs[index]; t.zoom = z;
        if !t.controller.is_null() { call!(t.controller, 8, fn(f64), z); }
        if index == app().active { crate::refresh_address_layout(); }
    }
}
/// A tab's page changed: on another site it takes that site's zoom (or 100%). A tab's first site keeps a zoom it already has
/// (a restored tab), which then becomes that site's zoom.
pub unsafe fn site_changed(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return };
        let id = t.id;
        let Some(site) = (if t.internal { None } else { site_of(&t.url) }) else { return };
        let seen = &mut *(&raw mut TAB_SITE);
        seen.retain(|(i, _)| app().tabs.iter().any(|t| t.id == *i));
        let prev = seen.iter().position(|(i, _)| *i == id);
        if prev.is_some_and(|p| seen[p].1 == site) { return; }
        match prev { Some(p) => seen[p].1 = site.clone(), None => seen.push((id, site.clone())) }
        let current = zoom_of(index);
        match zooms().iter().find(|(h, _)| *h == site).map(|(_, p)| *p as f64 / 100.0) {
            Some(want) => if (current - want).abs() > 0.001 { set_tab_zoom(index, want); },
            None if prev.is_none() => if (current - 1.0).abs() > 0.001 { remember_zoom(index); },
            None => if (current - 1.0).abs() > 0.001 { set_tab_zoom(index, 1.0); },
        }
    }
}
pub unsafe fn forget_site_zooms() { unsafe { zooms().clear(); let _ = std::fs::remove_file(app().data.join(ZOOM_FILE)); } }

pub unsafe fn apply_zoom(index: usize) {
    unsafe { let t = &app().tabs[index]; if !t.controller.is_null() && (t.zoom - 1.0).abs() > 0.001 { call!(t.controller, 8, fn(f64), t.zoom); } }
}

// Find: Raijin's find bar (find_bar.rs); the search and highlights are the engine's.
pub unsafe fn find() {
    unsafe {
        if active_core().is_null() { trace().find = Some(-1); return; }
        trace().find = Some(crate::find_bar::open());
        if trace().find == Some(0) { return; }
        let core = active_core();
        let (Some(core28), Some(env15)) = (webview::query_interface(core, &IID_CORE28), webview::query_interface(app().env, &IID_ENV15)) else { trace().find = Some(-1); return };
        let (mut finder, mut options): (Obj, Obj) = (null_mut(), null_mut());
        let mut hr = call!(core28, 135, fn(*mut Obj), &mut finder);
        if hr >= 0 { hr = call!(env15, 29, fn(*mut Obj), &mut options); }
        if hr >= 0 && !finder.is_null() && !options.is_null() {
            call!(options, 4, fn(*const u16), wide("").as_ptr()); call!(options, 12, fn(i32), 0); // FindTerm, SuppressDefaultFindDialog
            let h = handler(Event::FindStarted, 0); hr = call!(finder, 9, fn(Obj, *mut webview::Handler), options, h); webview::release(h as Obj); // Start
        }
        trace().find = Some(hr);
        webview::release(options); webview::release(finder); webview::release(env15); webview::release(core28);
    }
}
pub unsafe fn print() {
    unsafe {
        // Raijin's own print panel; the Windows print dialog only when the panel cannot open for this page.
        if crate::print_panel::open() { trace().print = Some(0); return; }
        let Some(core16) = webview::query_interface(active_core(), &IID_CORE16) else { trace().print = Some(-1); return };
        trace().print = Some(call!(core16, 114, fn(i32), SYSTEM_PRINT_DIALOG)); webview::release(core16); // ShowPrintUI
    }
}
pub unsafe fn devtools() {
    unsafe { let core = active_core(); trace().devtools = Some(if core.is_null() { -1 } else { call!(core, 51, fn()) }); } // OpenDevToolsWindow
}

// Mute and keep-awake (tab menu).
pub unsafe fn toggle_mute(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get_mut(index) else { return };
        let Some(core8) = webview::query_interface(t.core, &webview::IID_ICOREWEBVIEW2_8) else { return };
        if call!(core8, 84, fn(i32), (!t.muted) as i32) >= 0 { t.muted = !t.muted; } // put_IsMuted
        webview::release(core8);
    }
}
// A tab muted by the person stays muted when its page gets a new web view (put away and brought back, reopened after a crash).
pub unsafe fn apply_mute(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get(index).filter(|t| t.muted) else { return };
        if let Some(core8) = webview::query_interface(t.core, &webview::IID_ICOREWEBVIEW2_8) { call!(core8, 84, fn(i32), 1); webview::release(core8); }
    }
}
pub unsafe fn toggle_awake(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get_mut(index) else { return };
        t.awake = !t.awake;
        if t.awake && t.sleeping { // Wake it now, as WPF does.
            if let Some(core3) = webview::query_interface(t.core, &webview::IID_ICOREWEBVIEW2_3) { call!(core3, 69, fn()); webview::release(core3); }
            t.sleeping = false;
        }
    }
}

// Reopen closed tab: a bounded in-memory stack (private windows too; never written to disk).
pub struct Closed { url: String, title: String, pinned: bool, space: u64, zoom: f64, awake: bool }
static mut CLOSED: Vec<Closed> = Vec::new();
// Clearing browsing history also forgets the closed tabs: their addresses are history.
pub unsafe fn forget_closed() { unsafe { (*(&raw mut CLOSED)).clear(); } }
pub fn closed_count() -> usize { unsafe { (*(&raw const CLOSED)).len() } }
pub unsafe fn remember(index: usize) {
    unsafe {
        let zoom = zoom_of(index);
        let t = &app().tabs[index];
        if t.internal { return; }
        let stack = &mut *(&raw mut CLOSED);
        stack.push(Closed { url: t.url.clone(), title: t.title.clone(), pinned: t.pinned, space: t.space, zoom, awake: t.awake });
        if stack.len() > MAX_CLOSED { stack.remove(0); }
    }
}
// Recently closed (the History flyout): the newest closed tabs, newest first; choosing one reopens exactly that tab.
pub const CLOSED_LINKS: usize = 60; pub const CLOSED_SHOWN: usize = 8;
pub fn recently_closed() -> Vec<String> {
    unsafe { (*(&raw const CLOSED)).iter().rev().take(CLOSED_SHOWN).map(|c| { let l = link_label(&c.url, &c.title); if l.is_empty() { "New tab".to_string() } else { l } }).collect() }
}
pub unsafe fn reopen_at(newest_first: usize) {
    unsafe { let s = &mut *(&raw mut CLOSED); if newest_first >= s.len() { return; } let c = s.remove(s.len() - 1 - newest_first); s.push(c); reopen(); }
}
pub unsafe fn reopen() {
    unsafe {
        let Some(c) = (*(&raw mut CLOSED)).pop() else { return };
        let web = crate::session::restorable(&c.url);
        crate::new_tab(web.then(|| c.url.clone()));
        let i = app().active; let id = app().tabs[i].id;
        { let t = &mut app().tabs[i]; t.zoom = c.zoom; t.awake = c.awake; if web { t.title = c.title; } }
        apply_zoom(i);
        if c.pinned { crate::tabs::set_pinned(i, true); } else if crate::kumo::index(c.space).is_some() { crate::kumo::assign(id, c.space); }
        if let Some(i) = tab_index(id) { crate::select(i); }
    }
}

// Screenshot: see capture.rs (visible area, full page, selected area; a preview with Copy and Save as). `to` is the fixture's owned path; otherwise the result dialog asks.
pub unsafe fn screenshot(to: Option<PathBuf>) { unsafe { crate::capture::request(crate::capture::Kind::Visible, None, to, false); } }
pub unsafe fn discard_capture() { unsafe { crate::capture::discard(); } }
pub unsafe fn ask_png_path() -> Option<PathBuf> { unsafe { ask_path() } }
// As WPF PageScreenshot.Validate: a PNG signature, an IHDR chunk and at most 16 megapixels.
pub fn valid_png(png: &[u8]) -> bool {
    if png.len() < 33 || png.len() > MAX_PNG || png[..8] != [137, 80, 78, 71, 13, 10, 26, 10] || &png[12..16] != b"IHDR" { return false; }
    let (w, h) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
    w != 0 && h != 0 && (w as u64) * (h as u64) <= 16_777_216
}
// As WPF PageScreenshot.Save: a .png outside the browser profile, no links on the way, written through a temporary file.
pub fn save_png(path: &Path, png: &[u8], profile: &Path) -> Result<(), String> {
    if !valid_png(png) { return Err("The screenshot was not a valid image.".into()); }
    write_file(path, png, "png", profile)
}
// A user-chosen file (screenshot, bookmarks export): the given extension, outside the browser profile, no links.
pub fn write_file(path: &Path, bytes: &[u8], ext: &str, profile: &Path) -> Result<(), String> {
    let refuse = || format!("Choose a .{ext} file outside the browser profile.");
    let full = std::path::absolute(path).map_err(|_| refuse())?;
    let profile = std::path::absolute(profile).unwrap_or(profile.to_path_buf());
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    if !full.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) || lower(&full).starts_with(&(lower(&profile).trim_end_matches('\\').to_string() + "\\")) {
        return Err(refuse());
    }
    for p in full.ancestors() {
        if std::fs::symlink_metadata(p).is_ok_and(|m| { use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }) { return Err("Choose a destination without symbolic links.".into()); }
    }
    let temp = full.with_file_name(format!(".raijin-shot-{}.tmp", std::process::id()));
    let result = (|| { use std::io::Write; let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?; f.write_all(bytes)?; f.sync_all()?; drop(f); std::fs::rename(&temp, &full) })();
    if result.is_err() { let _ = std::fs::remove_file(&temp); }
    result.map_err(|_| "The file could not be saved.".into())
}
unsafe fn ask_path() -> Option<PathBuf> {
    unsafe {
        let name = format!("Raijin-screenshot-{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
        file_dialog(true, &name, ("PNG image", "*.png"), "png", if app().preferences.private { "Save private-page screenshot (the file remains on disk)" } else { "Save page screenshot" })
    }
}
pub unsafe fn file_dialog(save: bool, name: &str, filter: (&str, &str), extension: &str, title: &str) -> Option<PathBuf> {
    unsafe {
        use crate::file_picker::{Kind, Request};
        crate::file_picker::choose(Request {
            kind: if save { Kind::Save } else { Kind::Open }, title, name,
            filters: &[filter], extension, initial: None,
        }).ok().flatten()
    }
}

// The main menu: one list used to build the popup and, for tests, to describe it.
pub struct Item { pub id: usize, pub label: String, pub enabled: bool, pub checked: bool }
pub unsafe fn items() -> Vec<Vec<Item>> {
    unsafe {
        let a = app(); let v = &a.settings.value;
        let web = a.tabs.get(a.active).is_some_and(|t| !t.core.is_null() && !t.internal);
        let it = |id, label: &str, enabled, checked| Item { id, label: label.into(), enabled, checked };
        vec![
            vec![it(1, "New tab\tCtrl+T", true, false), it(2, "New window\tCtrl+N", true, false), it(3, "New private window\tCtrl+Shift+N", true, false), it(4, "Reopen closed tab\tCtrl+Shift+T", closed_count() > 0, false), it(28, "Reopen previous tabs\u{2026}", a.session.has_archive(), false)],
            vec![it(17, "Bookmark this page\tCtrl+D", crate::star_page().is_some(), crate::star_page().is_some_and(|(u, _)| a.bookmarks.contains(&u))), it(18, "Bookmarks\tCtrl+Shift+O", true, false), it(19, "History\tCtrl+H", true, false)],
            vec![it(5, "Downloads\tCtrl+J", true, false), it(6, "Website dark mode\tCtrl+Shift+D", true, v.darkening()), it(7, "Vertical tabs", true, v.vertical_tabs), it(8, "Show sidebar\tCtrl+Shift+B", v.vertical_tabs, v.sidebar_visible)],
            vec![it(9, "Zoom in\tCtrl++", web, false), it(10, "Zoom out\tCtrl+-", web, false), it(11, &format!("Reset zoom ({}%)\tCtrl+0", (zoom_of(a.active) * 100.0).round()), web, false),it(33,"Full screen\tF11",true,crate::fullscreen::active())],
            vec![it(22, "Reader mode", web, false), it(24, "Translate page\u{2026}", web, false), it(23, "Media controls", true, false)],
            vec![it(12, "Find on page\tCtrl+F", web, false), it(13, "Print\u{2026}\tCtrl+P", web, false), it(14, "Screenshot: selected area\u{2026}\tCtrl+Shift+S", web, false), it(34, "Screenshot: full page", web, false), it(35, "Screenshot: visible area", web, false), it(15, "Developer tools\tF12", web, false)],
            vec![it(26, "Extensions\u{2026}", true, false), it(27, "Add to Raijin", crate::store::listing_for_active().is_some(), false), it(25, "Import browser data\u{2026}", !a.preferences.private, false), it(16, "Settings\tCtrl+,", true, false), it(20, "Clear browsing data\u{2026}\tCtrl+Shift+Del", true, false), it(21, "Passwords & autofill\u{2026}", true, false)],
        ]
    }
}
// The newest pages listed in the menu's Bookmarks and History flyouts: (address, label), command ids from the bases below.
pub const RECENT: usize = 6; pub const BOOKMARK_LINKS: usize = 40; pub const HISTORY_LINKS: usize = 50;
fn link_label(url: &str, title: &str) -> String { let t = title.trim(); if t.is_empty() { url.split("://").nth(1).unwrap_or(url).trim_end_matches('/').to_string() } else { t.to_string() } }
pub fn recent_bookmarks() -> Vec<(String, String)> { app().bookmarks.entries.iter().rev().take(RECENT).map(|e| (e.url.clone(), link_label(&e.url, &e.title))).collect() }
pub fn recent_history() -> Vec<(String, String)> { if app().preferences.private { return Vec::new(); } app().history.entries.iter().take(RECENT).map(|(u, t, _)| (u.clone(), link_label(u, t))).collect() }
pub unsafe fn menu(anchor: Rect) {
    unsafe {
        // The flyout's pages are read before the menu opens, so a page recorded while it was open cannot shift the choice.
        let links = [recent_bookmarks(), recent_history()];
        let closed = recently_closed().len();
        let cmd=crate::menu_style::show(anchor);
        choose(cmd, &links, closed);
    }
}
/// A command chosen in the main menu: a recently closed tab, a bookmark or history link, or a command for `run`.
pub unsafe fn choose(cmd: usize, links: &[Vec<(String, String)>; 2], closed: usize) {
    unsafe {
        if (CLOSED_LINKS..CLOSED_LINKS + closed).contains(&cmd) { reopen_at(cmd - CLOSED_LINKS); crate::InvalidateRect(app().main, null(), 0); return; }
        let page = match cmd { c if (BOOKMARK_LINKS..BOOKMARK_LINKS + RECENT).contains(&c) => links[0].get(c - BOOKMARK_LINKS), c if (HISTORY_LINKS..HISTORY_LINKS + RECENT).contains(&c) => links[1].get(c - HISTORY_LINKS), _ => None };
        if let Some((url, _)) = page { let a = app(); if a.tabs.get(a.active).is_some_and(|t| !t.internal) { crate::navigate(a.active, url); } else { crate::new_tab(Some(url.clone())); } crate::InvalidateRect(a.main, null(), 0); return; }
        run(cmd);
    }
}
pub unsafe fn run(cmd: usize) {
    unsafe {
        let a = app();
        match cmd {
            30 => crate::popups::dark(crate::toolbar_buttons()[4]),
            31 => crate::set_layout(|v|v.vertical_tabs=false),
            32 => crate::set_layout(|v|v.vertical_tabs=true),
            28 => { crate::PostMessageW(a.main, 0x8021, 0, 0); }
            1 => crate::new_tab(None), 2 => crate::open_window(false), 3 => crate::open_window(true), 4 => reopen(),
            5 => crate::downloads::toggle(), 6 => crate::toggle_website_dark(),
            7 => crate::set_layout(|v| v.vertical_tabs = !v.vertical_tabs), 8 => crate::set_layout(|v| v.sidebar_visible = !v.sidebar_visible),
            9 => zoom(1), 10 => zoom(-1), 11 => zoom(0),
            33=>crate::fullscreen::toggle(),
            36 => crate::taskmgr::request(), 37 => crate::sleep_others(), 38 => crate::tabs::close_duplicates(),
            12 => find(), 13 => print(), 14 => crate::capture::request(crate::capture::Kind::Area, None, None, false), 34 => crate::capture::request(crate::capture::Kind::Full, None, None, false), 35 => crate::capture::request(crate::capture::Kind::Visible, None, None, false), 15 => devtools(),
            16 => crate::settings::show(),
            crate::engine_update::MENU_RESTART => crate::engine_update::restart(),
            17 => crate::bookmark_star(), 18 => crate::library::show(true), 19 => crate::library::show(false),
            20 => crate::privacydata::show(false), 21 => crate::privacydata::show(true),
            22 => crate::reader::request(), 23 => crate::media::show(), 24 => crate::translator::show(), 25 => crate::importer::show(), 26 => crate::extensions::show(), 27 => { if let Some(l) = crate::store::listing_for_active() { crate::store::install(l, false); } },
            _ => return,
        }
        crate::InvalidateRect(a.main, null(), 0);
    }
}

#[cfg(test)] mod tests {
    use super::*;
    fn png(w: u32, h: u32) -> Vec<u8> { let mut p = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13]; p.extend(b"IHDR"); p.extend(w.to_be_bytes()); p.extend(h.to_be_bytes()); p.extend([0u8; 13]); p }
    #[test] fn site_zoom_files_and_sites_are_read_strictly() {
        assert_eq!(parse_site_zooms("a.test\t125\nb.test\t100\nc.test\t999\nbad host\t110\nd.test\tx\na.test\t90\ne.test\t30\n"), vec![("a.test".to_string(), 125), ("e.test".to_string(), 30)]);
        assert_eq!(parse_site_zooms(&(0..600).map(|i| format!("s{i}.test\t150\n")).collect::<String>()).len(), ZOOM_SITES);
        assert_eq!(site_of("https://User@WWW.Example.com:8443/a?b#c").as_deref(), Some("www.example.com:8443"));
        assert_eq!(site_of("http://a.test").as_deref(), Some("a.test")); assert!(site_of("file:///c:/x").is_none() && site_of("https://").is_none());
    }
    #[test] fn zoom_steps_are_bounded() {
        assert_eq!(clamp_zoom(1.0 + 0.1), 1.1); assert_eq!(clamp_zoom(3.05), 3.0); assert_eq!(clamp_zoom(0.25), 0.3); assert_eq!(clamp_zoom(0.99999), 1.0);
    }
    #[test] fn screenshots_are_valid_png_and_never_land_in_the_profile() {
        assert!(valid_png(&png(800, 600))); assert!(!valid_png(&png(0, 600))); assert!(!valid_png(&png(5000, 5000))); assert!(!valid_png(b"GIF89a................................"));
        let root = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-shot-unit-{}", std::process::id()));
        let (profile, out) = (root.join("profile"), root.join("out")); std::fs::create_dir_all(&profile).unwrap(); std::fs::create_dir_all(&out).unwrap();
        assert!(save_png(&profile.join("x.png"), &png(10, 10), &profile).is_err());
        assert!(save_png(&out.join("x.txt"), &png(10, 10), &profile).is_err());
        save_png(&out.join("x.png"), &png(10, 10), &profile).unwrap(); assert_eq!(std::fs::read(out.join("x.png")).unwrap(), png(10, 10));
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod menu_ids {
    use super::*;
    #[test]
    fn fixed_commands_stay_outside_the_link_ranges() {
        let ranges = [BOOKMARK_LINKS..BOOKMARK_LINKS + RECENT, HISTORY_LINKS..HISTORY_LINKS + RECENT, CLOSED_LINKS..CLOSED_LINKS + CLOSED_SHOWN];
        for w in ranges.windows(2) { assert!(w[0].end <= w[1].start, "link ranges overlap"); }
        let fixed = [crate::engine_update::MENU_RESTART];
        for id in fixed.into_iter().chain(1..=39) {
            assert!(!ranges.iter().any(|r| r.contains(&id)), "menu command {id} collides with a bookmark, history or closed-tab link");
        }
    }
}
