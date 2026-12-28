// "App-link permissions" (owner-approved preview, 2026-12-06): the sites a person told WebView2 to "Always allow" for an app,
// each with "Ask again". WebView2 has no API for these choices and none of its clear-data kinds removes them (verified
// 2026-12-06); they live in the profile's Preferences as protocol_handler.allowed_origin_protocol_pairs. Raijin only reads that
// one object while the engine runs. A reset is queued, the link is refused until then (nothing opens silently), and the entry is
// removed at the next start while this window holds the profile alone and no engine process has it open. Only that object's
// bytes are rewritten; every other byte of the engine's file is left as it was.
use crate::{app, json::{self, Value}, webview::{wide, Obj}};
use std::{path::{Path, PathBuf}, ptr::null_mut};

const KEY: &str = "\"allowed_origin_protocol_pairs\":";
const QUEUE: &str = "native-app-link-resets.txt";
const FILE_LIMIT: u64 = 16 * 1024 * 1024;
const PAIR_LIMIT: usize = 500;
type Pair = (String, String); // origin, scheme

fn valid(origin: &str, scheme: &str) -> bool {
    origin.len() <= 512 && scheme.len() <= 64 && !origin.is_empty() && !scheme.is_empty()
        && origin.chars().all(|c| !c.is_control() && !c.is_whitespace())
        && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}
// The byte range of the object after KEY (braces matched outside strings).
fn span(text: &str) -> Option<(usize, usize)> {
    let start = text.find(KEY)? + KEY.len();
    if text.as_bytes().get(start) != Some(&b'{') { return None; }
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for (i, b) in text.bytes().enumerate().skip(start) {
        if quoted { if escaped { escaped = false } else if b == b'\\' { escaped = true } else if b == b'"' { quoted = false } continue; }
        match b { b'"' => quoted = true, b'{' => depth += 1, b'}' => { depth -= 1; if depth == 0 { return Some((start, i + 1)); } } _ => {} }
    }
    None
}
pub(crate) fn pairs_in(text: &str) -> Vec<Pair> {
    let Some((a, b)) = span(text) else { return Vec::new() };
    let Some(Value::Obj(origins)) = json::parse(&text[a..b]) else { return Vec::new() };
    let mut out = Vec::new();
    for (origin, schemes) in origins {
        let Value::Obj(schemes) = schemes else { continue };
        for (scheme, on) in schemes { if on.bool() == Some(true) && valid(&origin, &scheme) && out.len() < PAIR_LIMIT { out.push((origin.clone(), scheme)); } }
    }
    out
}
// The file without the chosen pairs, or None when there is nothing to change (or the object is not understood).
pub(crate) fn without(text: &str, remove: &[Pair]) -> Option<String> {
    let (a, b) = span(text)?;
    let Value::Obj(mut origins) = json::parse(&text[a..b])? else { return None };
    let mut changed = false;
    for (origin, schemes) in &mut origins {
        if let Value::Obj(s) = schemes { let n = s.len(); s.retain(|(scheme, _)| !remove.iter().any(|(o, x)| o == origin && x == scheme)); changed |= s.len() != n; }
    }
    if !changed { return None; }
    origins.retain(|(_, s)| !matches!(s, Value::Obj(s) if s.is_empty()));
    Some(format!("{}{}{}", &text[..a], json::to_string(&Value::Obj(origins)), &text[b..]))
}
fn engine_folder(data: &Path) -> PathBuf { data.join("WebView2").join("EBWebView") }
fn preference_files(data: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(engine_folder(data)).map(|d| d.flatten().map(|e| e.path().join("Preferences"))
        .filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && m.len() <= FILE_LIMIT)).collect()).unwrap_or_default()
}
// Chromium holds "lockfile" without sharing while its browser process has the folder open.
fn engine_running(data: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    let lock = engine_folder(data).join("lockfile");
    match std::fs::OpenOptions::new().read(true).share_mode(0).open(lock) { Ok(_) => false, Err(e) => e.kind() != std::io::ErrorKind::NotFound }
}
fn queued_in(data: &Path) -> Vec<Pair> {
    std::fs::read_to_string(data.join(QUEUE)).ok().filter(|t| t.len() <= 256 * 1024)
        .map(|t| t.lines().filter_map(|l| l.split_once('\t')).filter(|(o, s)| valid(o, s)).take(PAIR_LIMIT).map(|(o, s)| (o.to_string(), s.to_string())).collect()).unwrap_or_default()
}
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let draft = path.with_extension("raijin-new");
    std::fs::write(&draft, text)?;
    std::fs::rename(&draft, path).inspect_err(|_| { let _ = std::fs::remove_file(&draft); })
}
// Applies queued resets; the queue stays when the engine still has the profile or a file could not be rewritten.
fn apply_in(data: &Path) {
    let queued = queued_in(data);
    if queued.is_empty() || engine_running(data) { return; }
    for path in preference_files(data) {
        let Ok(text) = std::fs::read_to_string(&path) else { return };
        if let Some(next) = without(&text, &queued) && replace(&path, &next).is_err() { return; }
    }
    let _ = std::fs::remove_file(data.join(QUEUE));
}
/// Called while this window holds the profile alone, before its engine starts.
pub fn before_engine() { apply_in(&app().data); }
/// A queued reset: the link is not handed to the engine, which would still open it without asking.
pub fn blocked(origin: &str, uri: &str) -> bool {
    let Some((scheme, _)) = uri.split_once(':') else { return false };
    queued_in(&app().data).iter().any(|(o, s)| s.eq_ignore_ascii_case(scheme) && o.trim_end_matches('/') == origin.trim_end_matches('/'))
}

// --- The manager sheet ------------------------------------------------------------------------------------------------
#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
}
const TITLE: &str = "App-link permissions";
const LIST_NAME: &str = "Sites that open an app without asking";
const PROMPT: i32 = 600; const LABEL: i32 = 601; const LIST: i32 = 602; const STATUS: i32 = 603; const ASK: i32 = 608; const DONE: i32 = 1;
struct State { brush: Obj, rows: Vec<(Pair, bool)> } // pair, already queued
static mut OPEN: Option<State> = None;
pub fn open() -> bool { unsafe { (*(&raw const OPEN)).is_some() } }
fn state() -> Option<&'static mut State> { unsafe { (*(&raw mut OPEN)).as_mut() } }

fn rows_for(data: &Path) -> Vec<(Pair, bool)> {
    let queued = queued_in(data);
    let mut pairs: Vec<Pair> = preference_files(data).iter().filter_map(|p| std::fs::read_to_string(p).ok()).flat_map(|t| pairs_in(&t)).collect();
    pairs.sort(); pairs.dedup();
    pairs.into_iter().map(|p| { let waiting = queued.contains(&p); (p, waiting) }).collect()
}
fn label(pair: &Pair, waiting: bool) -> String {
    format!("{}  \u{2014}  {} links{}", pair.0.trim_end_matches('/'), pair.1, if waiting { "  (asks again after restart)" } else { "" })
}
fn summary(rows: &[(Pair, bool)]) -> String {
    if rows.is_empty() { "No site can open an app without asking.".into() }
    else if rows.iter().any(|(_, waiting)| *waiting) { "Restart Raijin to be asked again. Until then those links stay blocked.".into() }
    else { "Select a site, then choose Ask again.".into() }
}
unsafe fn fill(dialog: Obj, note: Option<&str>) {
    unsafe {
        let list = GetDlgItem(dialog, LIST);
        crate::SendMessageW(list, 0x0184, 0, 0); // LB_RESETCONTENT
        let rows = rows_for(&app().data);
        for (pair, waiting) in &rows { crate::SendMessageW(list, 0x0180, 0, wide(&label(pair, *waiting)).as_ptr() as isize); } // LB_ADDSTRING
        crate::SetWindowTextW(GetDlgItem(dialog, STATUS), wide(note.unwrap_or(&summary(&rows))).as_ptr());
        if let Some(s) = state() { s.rows = rows; }
        refresh(dialog);
    }
}
unsafe fn selected(dialog: Obj) -> Option<Pair> {
    unsafe {
        let at = crate::SendMessageW(GetDlgItem(dialog, LIST), 0x0188, 0, 0); // LB_GETCURSEL
        if at < 0 { return None; }
        state()?.rows.get(at as usize).filter(|(_, waiting)| !*waiting).map(|(p, _)| p.clone())
    }
}
unsafe fn refresh(dialog: Obj) { unsafe { EnableWindow(GetDlgItem(dialog, ASK), selected(dialog).is_some() as i32); } }
unsafe fn ask_again(dialog: Obj) {
    unsafe {
        let Some(pair) = selected(dialog) else { return };
        let data = &app().data;
        let mut queued = queued_in(data);
        if !queued.contains(&pair) { queued.push(pair); }
        let text: String = queued.iter().map(|(o, s)| format!("{o}\t{s}\n")).collect();
        match replace(&data.join(QUEUE), &text) { Ok(()) => fill(dialog, None), Err(_) => fill(dialog, Some("The change could not be saved.")) }
        crate::SetFocus(GetDlgItem(dialog, LIST));
    }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => {
                crate::ui::style(dialog);
                let list = GetDlgItem(dialog, LIST);
                crate::SetWindowTextW(list, wide(LIST_NAME).as_ptr());
                crate::session_recovery::set_accessible_name(list, Some(LIST_NAME));
                fill(dialog, None); crate::theme::frame(dialog); crate::SetFocus(list);
                0
            }
            0x0002 => { crate::session_recovery::set_accessible_name(GetDlgItem(dialog, LIST), None); 0 }
            0x0136 | 0x0138 | 0x0135 | 0x0133 | 0x0134 | 0x0132 => {
                let Some(s) = state() else { return 0 };
                if s.brush.is_null() { s.brush = crate::CreateSolidBrush(crate::theme::panel()); }
                crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel());
                s.brush as isize
            }
            0x0111 => {
                match ((w & 0xFFFF) as i32, (w >> 16) as u16) {
                    (LIST, 1) => refresh(dialog),
                    (ASK, _) => ask_again(dialog),
                    (DONE, _) | (2, _) => { EndDialog(dialog, 1); }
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
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    v.extend([0, 0, 0, 320, 196, 0, 0]);
    v.extend(wide(TITLE)); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, 0x50000000, 0, [10, 8, 300, 24], PROMPT as u16, 0x82, "Sites you chose to always allow to open an app. Make a site ask before opening that app again.");
    item(&mut v, 0x50000000, 0, [10, 36, 300, 10], LABEL as u16, 0x82, LIST_NAME);
    item(&mut v, 0x50210000 | 0x0001 | 0x0100, 0x200, [10, 48, 300, 96], LIST as u16, 0x83, ""); // TABSTOP|VSCROLL|NOTIFY|NOINTEGRALHEIGHT
    item(&mut v, 0x50000000, 0, [10, 148, 300, 20], STATUS as u16, 0x82, "");
    item(&mut v, 0x50010000, 0, [10, 172, 70, 16], ASK as u16, 0x80, "Ask again");
    item(&mut v, 0x50010001, 0, [250, 172, 60, 16], DONE as u16, 0x80, "Done");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}
/// Opens the manager inside the Settings page, like "Manage all site permissions". Private windows never allow app links.
pub unsafe fn show() {
    unsafe {
        if app().preferences.private || open() || crate::kumo::editing() || crate::session_recovery::open() || crate::permission_manager::open() { return; }
        crate::permissions::finish(false);
        *(&raw mut OPEN) = Some(State { brush: null_mut(), rows: Vec::new() });
        let template = template();
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Page);
        if let Some(s) = (*(&raw mut OPEN)).take() && !s.brush.is_null() { crate::DeleteObject(s.brush); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PREFS: &str = r#"{"a":{"big":13300000000000000,"half":1.0},"protocol_handler":{"allowed_origin_protocol_pairs":{"https://a.test":{"spotify":true,"steam":true},"https://b.test/":{"msteams":true}}},"z":"}{\""}"#;

    #[test]
    fn lists_remembered_pairs_and_removes_only_the_chosen_one() {
        assert_eq!(pairs_in(PREFS), vec![("https://a.test".into(), "spotify".into()), ("https://a.test".into(), "steam".into()), ("https://b.test/".into(), "msteams".into())]);
        let next = without(PREFS, &[("https://a.test".into(), "spotify".into())]).unwrap();
        // Everything outside the one object keeps its exact bytes, including numbers a rewrite would reformat.
        let (a, b) = span(PREFS).unwrap(); let (c, d) = span(&next).unwrap();
        assert_eq!((&PREFS[..a], &PREFS[b..]), (&next[..c], &next[d..]));
        assert_eq!(&next[c..d], r#"{"https://a.test":{"steam":true},"https://b.test/":{"msteams":true}}"#);
        let last = without(&next, &[("https://a.test".into(), "steam".into())]).unwrap();
        assert_eq!(pairs_in(&last), vec![("https://b.test/".into(), "msteams".into())]);
        assert!(without(PREFS, &[("https://c.test".into(), "spotify".into())]).is_none());
        assert!(without(r#"{"protocol_handler":{}}"#, &[("https://a.test".into(), "spotify".into())]).is_none());
    }

    #[test]
    fn queued_resets_apply_only_while_no_engine_holds_the_profile() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("raijin-applinks-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir);
        let profile = engine_folder(&dir).join("WV2Profile_default"); std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Preferences"), PREFS).unwrap();
        std::fs::write(dir.join(QUEUE), "https://a.test\tspotify\nbad line\n").unwrap();
        assert_eq!(rows_for(&dir).iter().filter(|(_, waiting)| *waiting).count(), 1);
        let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(engine_folder(&dir).join("lockfile")).unwrap();
        apply_in(&dir);
        assert_eq!(pairs_in(&std::fs::read_to_string(profile.join("Preferences")).unwrap()).len(), 3);
        assert!(dir.join(QUEUE).exists());
        drop(lock);
        apply_in(&dir);
        assert_eq!(pairs_in(&std::fs::read_to_string(profile.join("Preferences")).unwrap()).len(), 2);
        assert!(!dir.join(QUEUE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
