// Media controls, as in the WPF shell (ShowMediaPopupAsync + MediaScripts): a dialog listing tabs whose page has audio
// or video, with title, position and play state refreshed every second, and Back 10 s, Play/Pause, Forward 10 s, Mute
// and Go to tab for the selected one. Fixed, unprivileged page scripts (WPF MediaScripts) read and control the media;
// no host bridge or permanent listener is added to pages.
use crate::{app, call, handler, json, webview::{self, wide, Event, Obj}};
use std::ptr::null_mut;

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
    fn MapDialogRect(dialog: Obj, rect: *mut crate::Rect) -> i32;
}

const LOCATE: &str = "const all = [];let documents = 0;function visit(doc, depth) {if (!doc || depth > 4 || all.length >= 100 || ++documents > 32) return;for (const e of doc.querySelectorAll('video,audio')) { if (all.length < 100) all.push(e); }for (const frame of doc.querySelectorAll('iframe,frame')) {try { visit(frame.contentDocument, depth + 1); } catch {}}}visit(document, 0);const media = all.find(e => !e.paused && !e.ended) || all.find(e => e.readyState > 0) || all[0];";
pub fn snapshot_script() -> String { format!("(() => {{{LOCATE}if (!media) return null;const meta = navigator.mediaSession?.metadata;const bounded = v => typeof v === 'string' ? v.slice(0, 256) : '';const duration = Number.isFinite(media.duration) ? Math.max(0, media.duration) : 0;return {{ title: bounded(meta?.title || document.title), artist: bounded(meta?.artist), paused: media.paused, ended: media.ended, duration, position: Number.isFinite(media.currentTime) ? Math.max(0, media.currentTime) : 0, seekable: duration > 0 && media.seekable.length > 0 }};}})()") }
pub fn command_script(command: &str) -> Option<String> {
    let action = match command {
        "toggle" => "if (media.paused || media.ended) { const p = media.play(); if (p) p.catch(() => {}); } else media.pause();",
        "back" => "if (media.seekable.length) media.currentTime = Math.max(media.seekable.start(0), media.currentTime - 10);",
        "forward" => "if (media.seekable.length) media.currentTime = Math.min(media.seekable.end(media.seekable.length - 1), media.currentTime + 10);",
        _ => return None,
    };
    Some(format!("(() => {{{LOCATE}if (!media) return false;{action}return true;}})()"))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot { pub title: String, pub artist: String, pub paused: bool, pub ended: bool, pub duration: f64, pub position: f64, pub seekable: bool }
pub fn parse(text: &str) -> Option<Snapshot> {
    if text.len() > 8192 { return None; }
    let v = json::parse(text)?;
    let s = |k: &str| v.get(k).and_then(|x| x.str()).map(|x| x.chars().filter(|c| !c.is_control()).take(256).collect()).unwrap_or_default();
    let (duration, position) = (v.get("duration")?.num()?, v.get("position")?.num()?);
    Some(Snapshot { title: s("title"), artist: s("artist"), paused: v.get("paused")?.bool()?, ended: v.get("ended")?.bool()?, duration, position, seekable: v.get("seekable")?.bool()? })
}
pub fn time(seconds: f64) -> String {
    let s = seconds.clamp(0.0, 604_800.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

// Tabs that had media (tab id, epoch, latest snapshot); kept while the window lives.
pub static mut SEEN: Vec<(u64, u64, Option<Snapshot>)> = Vec::new();
fn seen() -> &'static mut Vec<(u64, u64, Option<Snapshot>)> { unsafe { &mut *(&raw mut SEEN) } }
static mut DIALOG: Obj = null_mut(); static mut BRUSH: Obj = null_mut(); static mut ROWS: Vec<u64> = Vec::new();
static mut COMPACT: Option<bool> = None;
pub fn open() -> bool { unsafe { !DIALOG.is_null() } }

// Asks every eligible page (or only those already known) for its media state.
pub unsafe fn scan(all: bool) {
    unsafe {
        let script = wide(&snapshot_script());
        for t in app().tabs.iter() {
            if t.core.is_null() || t.internal || t.sleeping || t.loading || !crate::valid_document(&t.url) { continue; }
            if !all && !seen().iter().any(|s| s.0 == t.id) && app().tabs.get(app().active).is_none_or(|a| a.id != t.id) { continue; }
            let h = handler(Event::Media, t.id); call!(t.core, 29, fn(*const u16, *mut webview::Handler), script.as_ptr(), h); webview::release(h as Obj);
        }
    }
}
pub unsafe fn answered(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let Some(i) = crate::tab_index(tab) else { return };
        let text = if hr >= 0 && !result.is_null() { let p = result as *const u16; let mut n = 0; while *p.add(n) != 0 && n <= 8192 { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } else { String::new() };
        let snap = parse(&text);
        let epoch = app().tabs[i].epoch;
        match seen().iter_mut().find(|s| s.0 == tab) { Some(s) => { s.1 = epoch; s.2 = snap; } None => if snap.is_some() { seen().push((tab, epoch, snap)); } }
        if open() { fill(); }
    }
}
pub unsafe fn command(tab: u64, what: &str) {
    unsafe {
        let Some(i) = crate::tab_index(tab) else { return };
        let t = &app().tabs[i];
        if t.core.is_null() || t.loading { return; }
        if what == "mute" { crate::pagetools::toggle_mute(i); } else if let Some(s) = command_script(what) { call!(t.core, 29, fn(*const u16, Obj), wide(&s).as_ptr(), null_mut()); }
        scan(false);
    }
}
pub fn label(tab: u64, s: &Option<Snapshot>) -> String {
    let Some(t) = crate::tab_index(tab).map(|i| &app().tabs[i]) else { return String::new() };
    let site = crate::origin(&t.url).split("://").nth(1).unwrap_or("Media").to_string();
    match s {
        Some(s) => format!("{site} \u{2014} {}{}  \u{b7}  {}  \u{b7}  {}{}", if s.title.is_empty() { &t.title } else { &s.title }, if s.artist.is_empty() { String::new() } else { format!(" ({})", s.artist) },
            if s.paused || s.ended { "Paused" } else { "Playing" }, if s.duration > 0.0 { format!("{} / {}", time(s.position), time(s.duration)) } else { "Live stream".into() }, if t.muted { "  \u{b7}  Muted" } else { "" }),
        None => format!("{site} \u{2014} {}  \u{b7}  This player uses an embedded or custom media surface. Use its tab for playback controls.", t.title),
    }
}
unsafe fn selected() -> Option<u64> { unsafe { let i = crate::SendMessageW(GetDlgItem(DIALOG, 701), 0x0188, 0, 0); let rows = &*(&raw const ROWS); rows.get(i.max(0) as usize).copied().filter(|_| i >= 0) } }
unsafe fn format_dialog(compact: bool) {
    unsafe {
        if COMPACT == Some(compact) { return; }
        COMPACT = Some(compact);
        let dialog = DIALOG;
        let mut window = crate::NONE;
        let mut client = crate::NONE;
        crate::GetWindowRect(dialog, &mut window);
        crate::GetClientRect(dialog, &mut client);
        let (width, height) = if compact { (250, 100) } else { (330, 182) };
        let mut size = crate::Rect { left: 0, top: 0, right: width, bottom: height };
        MapDialogRect(dialog, &mut size);
        let place = |id, x, y, w, h| {
            let mut r = crate::Rect { left: x, top: y, right: x + w, bottom: y + h };
            MapDialogRect(dialog, &mut r);
            crate::MoveWindow(GetDlgItem(dialog, id), r.left, r.top, r.right - r.left, r.bottom - r.top, 1);
        };
        let close = GetDlgItem(dialog, 2);
        let focus = crate::GetFocus();
        if compact && (701..=706).any(|id| GetDlgItem(dialog, id) == focus) { crate::SetFocus(close); }
        for id in 701..=706 { crate::ShowWindow(GetDlgItem(dialog, id), if compact { 0 } else { 5 }); }
        crate::ShowWindow(GetDlgItem(dialog, 707), if compact { 5 } else { 0 });
        if compact { place(707, 12, 36, width - 24, 34); }
        place(2, width - 70, height - 24, 60, 16);
        crate::SetWindowPos(dialog, null_mut(), 0, 0, size.right + window.right - window.left - client.right,
            size.bottom + window.bottom - window.top - client.bottom, 0x16); // NOMOVE | NOZORDER | NOACTIVATE
        crate::dialogs::place(dialog, crate::dialogs::Placement::Toolbar);
    }
}
unsafe fn fill() {
    unsafe {
        if DIALOG.is_null() { return; }
        let keep = selected();
        let list = GetDlgItem(DIALOG, 701);
        let rows: Vec<(u64, String, Option<Snapshot>)> = seen().iter().filter(|s| crate::tab_index(s.0).is_some()).map(|s| (s.0, label(s.0, &s.2), s.2.clone())).collect();
        crate::SendMessageW(list, 0x0184, 0, 0);
        for (_, l, _) in &rows { crate::SendMessageW(list, 0x0180, 0, wide(l).as_ptr() as isize); }
        *(&raw mut ROWS) = rows.iter().map(|r| r.0).collect();
        let at = keep.and_then(|k| rows.iter().position(|r| r.0 == k)).unwrap_or(0);
        if !rows.is_empty() { crate::SendMessageW(list, 0x0186, at, 0); }
        let pick = rows.get(at);
        format_dialog(rows.is_empty());
        let snap = pick.and_then(|r| r.2.clone());
        crate::SetWindowTextW(GetDlgItem(DIALOG, 703), wide(if snap.as_ref().is_some_and(|s| s.paused || s.ended) { "Play" } else { "Pause" }).as_ptr());
        crate::SetWindowTextW(GetDlgItem(DIALOG, 705), wide(if pick.and_then(|r| crate::tab_index(r.0)).is_some_and(|i| app().tabs[i].muted) { "Unmute" } else { "Mute" }).as_ptr());
        for (id, on) in [(702, snap.as_ref().is_some_and(|s| s.seekable)), (703, snap.is_some()), (704, snap.as_ref().is_some_and(|s| s.seekable)), (705, pick.is_some()), (706, pick.is_some())] { EnableWindow(GetDlgItem(DIALOG, id), on as i32); }
    }
}
pub unsafe fn show() {
    unsafe {
        if open() || crate::palette::open() || crate::kumo::editing() || crate::privacydata::open() { return; }
        let template = template();
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Toolbar);
        DIALOG = null_mut(); COMPACT = None; if !BRUSH.is_null() { crate::DeleteObject(BRUSH); BRUSH = null_mut(); }
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog); DIALOG = dialog; crate::theme::frame(dialog); fill(); scan(true); crate::SetTimer(dialog, 1, 1000, null_mut()); 1 }
            0x0113 => { scan(false); 1 } // WM_TIMER: refresh every second, as WPF
            0x0136 | 0x0138 | 0x0135 | 0x0134 => { if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); } crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel()); BRUSH as isize }
            0x0111 => {
                let (id, code) = ((w & 0xFFFF) as i32, (w >> 16) as u16);
                match (id, code) {
                    (701, 1) => fill(), // LBN_SELCHANGE
                    (702, 0) | (703, 0) | (704, 0) | (705, 0) => if let Some(t) = selected() { command(t, match id { 702 => "back", 703 => "toggle", 704 => "forward", _ => "mute" }); },
                    (706, 0) | (701, 2) | (1, _) => if let Some(t) = selected() { crate::KillTimer(dialog, 1); EndDialog(dialog, 1); if let Some(i) = crate::tab_index(t) { crate::select(i); } },
                    (2, _) => { crate::KillTimer(dialog, 1); EndDialog(dialog, 2); }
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
    fn item(v: &mut Vec<u16>, style: u32, ex: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, ex); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    const BUTTON: u32 = 0x50010000;
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 330, 158, 0, 0]); v.extend(wide("Media controls")); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50210001 | 0x0100, 0x200, [10, 10, 310, 72], 701, 0x83, ""); // TABSTOP|VSCROLL|LBS_NOTIFY|NOINTEGRALHEIGHT
    item(&mut v, 0x50000001, 0, [10, 88, 310, 18], 707, 0x82, "Nothing playing\n\nStart a video or song, then reopen Media controls."); // SS_CENTER: the empty state
    for (i, (id, text)) in [(702u16, "\u{2212}10 s"), (703, "Pause"), (704, "+10 s"), (705, "Mute"), (706, "Go to tab")].iter().enumerate() { item(&mut v, BUTTON, 0, [10 + 62 * i as u16, 110, 58, 16], *id, 0x80, text); }
    item(&mut v, 0x50010001, 0, [260, 134, 60, 16], 2, 0x80, "Close");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn snapshots_parse_bounded_and_scripts_are_fixed() {
        let s = parse(r#"{"title":"Song","artist":"Band","paused":false,"ended":false,"duration":245.5,"position":61.2,"seekable":true}"#).unwrap();
        assert_eq!((s.title.as_str(), s.paused, s.seekable), ("Song", false, true)); assert_eq!(time(s.position), "1:01"); assert_eq!(time(3725.0), "1:02:05");
        assert!(parse("null").is_none()); assert!(parse(r#"{"title":"x"}"#).is_none()); assert!(parse(&"x".repeat(9000)).is_none());
        assert!(command_script("seek").is_none() && command_script("toggle").unwrap().contains("media.play()"));
        let words: Vec<u16> = template().iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect(); assert_eq!(words[4], 8);
    }
}
