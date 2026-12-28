//! Website dialogs (alert, confirm, prompt, "Leave site?") and the website sign-in box (HTTP authentication), drawn as Raijin
//! flyouts under the address bar where the asking site is named, like the site-permission flyout (owner, 2026-12-07: "Redesign
//! all 1-4"). The engine's Edge-style boxes are turned off for the browser's tabs (AreDefaultScriptDialogsEnabled = false) or
//! replaced through its sign-in event; the engine waits on a deferral until the owner answers.
//! - One flyout at a time, for the shown tab; another tab's dialog waits until that tab is shown again.
//! - A site that keeps opening dialogs gets "Block more" from the second one on; blocked dialogs are dismissed until the site
//!   (origin) in that tab changes. "Leave site?" is never held back by blocking: a blocked one lets the page go.
//! - Sign-in: the user name and password go straight to the engine for this one request; Raijin keeps no copy, clears the boxes
//!   and its own buffers, and warns when the connection is not HTTPS.
use crate::{app, wide, webview::{self, call, handler, take_string, Event, Guid, Obj}};
use std::ptr::null_mut;
#[link(name = "user32")] unsafe extern "system" {
    fn CreateDialogIndirectParamW(instance:Obj,template:*const u32,owner:Obj,proc_:unsafe extern "system" fn(Obj,u32,usize,isize)->isize,param:isize)->Obj;
}

const IID_CORE10: Guid = Guid(0xb1690564, 0x6f5a, 0x4983, [0x8e, 0x48, 0x31, 0xd1, 0x14, 0x3f, 0xec, 0xdb]);
const FIELD: i32 = 200; const PASSWORD: i32 = 201; const BLOCK: i32 = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind { Alert, Confirm, Prompt, Leave, SignIn }
struct Pending { tab: u64, kind: Kind, args: Obj, deferral: Obj, site: String, secure: bool, message: String, default: String, offer_block: bool }
// (tab, site, dialogs so far, blocked)
struct Count { tab: u64, site: String, shown: u32, blocked: bool }
static mut QUEUE: Vec<Pending> = Vec::new();
static mut COUNTS: Vec<Count> = Vec::new();
static mut SHOWN: Obj = null_mut();
// The tab whose dialog is on screen. Its answer goes to that tab only, whichever tab is active by then.
static mut SHOWN_TAB: u64 = 0;
static mut LAST: String = String::new();
fn queue() -> &'static mut Vec<Pending> { unsafe { &mut *(&raw mut QUEUE) } }
fn counts() -> &'static mut Vec<Count> { unsafe { &mut *(&raw mut COUNTS) } }
fn shown() -> Obj { unsafe { *(&raw const SHOWN) } }
fn shown_tab() -> u64 { unsafe { *(&raw const SHOWN_TAB) } }
fn record(s: String) { unsafe { *(&raw mut LAST) = s; } }

/// For the browser's own tabs: Raijin's dialogs instead of the engine's, and its own sign-in box.
pub unsafe fn configure(core: Obj, tab: u64) -> bool {
    unsafe {
        let mut settings: Obj = null_mut();
        if call!(core, 3, fn(*mut Obj), &mut settings) < 0 || settings.is_null() { return false; }
        let off = call!(settings, 8, fn(i32), 0) >= 0; // put_AreDefaultScriptDialogsEnabled
        webview::release(settings);
        let mut ok = off;
        let h = handler(Event::ScriptDialog, tab); let mut token = 0i64;
        ok &= call!(core, 21, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0; // add_ScriptDialogOpening
        webview::release(h as Obj);
        if let Some(core10) = webview::query_interface(core, &IID_CORE10) {
            let h = handler(Event::SignIn, tab); let mut token = 0i64;
            ok &= call!(core10, 97, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0; // add_BasicAuthenticationRequested
            webview::release(h as Obj); webview::release(core10);
        }
        ok
    }
}

/// The site as people read it: the host for web pages, "This page" otherwise.
pub(crate) fn site_of(uri: &str) -> (String, bool) {
    match crate::permissions::web_origin(uri) {
        Some(o) => { let secure = o.starts_with("https://"); (o.trim_start_matches("https://").trim_start_matches("http://").to_string(), secure) }
        None => ("This page".into(), uri.starts_with("file:") || uri.starts_with("about:")),
    }
}
fn clip(s: &str, n: usize) -> String { if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "\u{2026}" } }

/// ICoreWebView2ScriptDialogOpeningEventArgs: 0 alert, 1 confirm, 2 prompt, 3 before unload.
pub unsafe fn script_dialog(tab: u64, args: Obj) {
    unsafe {
        if args.is_null() { return; }
        let (mut uri, mut message, mut default) = (null_mut(), null_mut(), null_mut()); let mut kind = 0i32;
        call!(args, 3, fn(*mut *mut u16), &mut uri); call!(args, 4, fn(*mut i32), &mut kind);
        call!(args, 5, fn(*mut *mut u16), &mut message); call!(args, 7, fn(*mut *mut u16), &mut default);
        let (uri, message, default) = (take_string(uri), take_string(message), take_string(default));
        let kind = match kind { 1 => Kind::Confirm, 2 => Kind::Prompt, 3 => Kind::Leave, _ => Kind::Alert };
        let (site, secure) = site_of(&uri);
        let list = counts();
        let entry = match list.iter().position(|c| c.tab == tab) { Some(i) => &mut list[i], None => { list.push(Count { tab, site: site.clone(), shown: 0, blocked: false }); list.last_mut().unwrap() } };
        if entry.site != site { *entry = Count { tab, site: site.clone(), shown: 0, blocked: false }; }
        if entry.blocked {
            if kind == Kind::Leave { call!(args, 6, fn()); } // Accept: a blocked site can always be left
            record(format!("blocked={kind:?}"));
            return; // the engine dismisses the rest (alert closed, confirm false, prompt null)
        }
        entry.shown += 1;
        let offer_block = entry.shown >= 2 && kind != Kind::Leave;
        let mut deferral = null_mut();
        if call!(args, 10, fn(*mut Obj), &mut deferral) < 0 || deferral.is_null() { return; }
        webview::add_ref(args);
        queue().push(Pending { tab, kind, args, deferral, site, secure, message: clip(&message, 4000), default: clip(&default, 2000), offer_block });
        show_next();
    }
}
/// ICoreWebView2BasicAuthenticationRequestedEventArgs: the website sign-in box.
pub unsafe fn sign_in(tab: u64, args: Obj) {
    unsafe {
        if args.is_null() { return; }
        let mut uri = null_mut(); call!(args, 3, fn(*mut *mut u16), &mut uri); let uri = take_string(uri);
        let (site, secure) = site_of(&uri);
        let mut deferral = null_mut();
        if call!(args, 8, fn(*mut Obj), &mut deferral) < 0 || deferral.is_null() { call!(args, 7, fn(i32), 1); return; } // put_Cancel
        webview::add_ref(args);
        queue().push(Pending { tab, kind: Kind::SignIn, args, deferral, site, secure, message: String::new(), default: String::new(), offer_block: false });
        show_next();
    }
}

// The flyout's words and buttons.
fn text(p: &Pending) -> (String, String, &'static str, Vec<(u16, &'static str)>) {
    match p.kind {
        Kind::Alert => (format!("{} says", p.site), p.message.clone(), "\u{E946}", vec![(1, "OK")]),
        Kind::Confirm => (format!("{} says", p.site), p.message.clone(), "\u{E946}", vec![(1, "OK"), (2, "Cancel")]),
        Kind::Prompt => (format!("{} says", p.site), p.message.clone(), "\u{E946}", vec![(1, "OK"), (2, "Cancel")]),
        Kind::Leave => ("Leave this site?".into(), "Changes you made may not be saved.".into(), "\u{E7BA}", vec![(1, "Leave"), (2, "Stay")]),
        Kind::SignIn => (format!("Sign in to {}", p.site),
            if p.secure { "This site is asking for your user name and password.".into() } else { "Your connection to this site isn't private. The user name and password are sent unprotected.".into() },
            "\u{E72E}", vec![(1, "Sign in"), (2, "Cancel")]),
    }
}

unsafe fn show_next() {
    unsafe {
        if !shown().is_null() { return; }
        let a = app(); let Some(active) = a.tabs.get(a.active).map(|t| t.id) else { return };
        if crate::settings::visible() || a.permission.is_some() { return; }
        let Some(p) = queue().iter().find(|p| p.tab == active) else { return };
        let (heading, body, icon, right) = text(p);
        let fields: Vec<(u16, bool)> = match p.kind { Kind::Prompt => vec![(FIELD as u16, false)], Kind::SignIn => vec![(FIELD as u16, false), (PASSWORD as u16, true)], _ => vec![] };
        let left: Vec<(u16, &str)> = if p.offer_block { vec![(BLOCK as u16, "Block more")] } else { vec![] };
        let width = 240;
        let rows = if body.is_empty() { 1 } else { crate::dialogs::flyout_rows(&body, width).clamp(1, 8) };
        let t = crate::dialogs::flyout_form_template("Raijin \u{2014} Website", &heading, &body, rows, icon, false, &fields, &left, &right, 1, width);
        let d = CreateDialogIndirectParamW(crate::GetModuleHandleW(std::ptr::null()), t.as_ptr(), a.main, proc_, 0);
        if d.is_null() { let tab = p.tab; finish_tab(tab, false); return; }
        *(&raw mut SHOWN) = d;
        *(&raw mut SHOWN_TAB) = p.tab;
        match p.kind {
            Kind::Prompt => { let f = crate::dialogs::item(d, FIELD); crate::SetWindowTextW(f, wide(&p.default).as_ptr()); crate::SendMessageW(f, 0xB1, 0, -1); crate::SetFocus(f); }
            Kind::SignIn => { crate::SendMessageW(crate::dialogs::item(d, FIELD), 0x1501, 1, wide("User name").as_ptr() as isize); crate::SendMessageW(crate::dialogs::item(d, PASSWORD), 0x1501, 1, wide("Password").as_ptr() as isize); crate::SetFocus(crate::dialogs::item(d, FIELD)); }
            _ => { crate::SetFocus(crate::dialogs::item(d, 1)); }
        }
        crate::SetTimer(d, 1, 300, null_mut());
        crate::ShowWindow(d, 5);
        record(format!("shown={:?};site={}", p.kind, p.site));
    }
}
unsafe fn field(d: Obj, id: i32) -> Vec<u16> {
    unsafe { let f = crate::dialogs::item(d, id); let n = crate::GetWindowTextLengthW(f).clamp(0, 4096); let mut b = vec![0u16; n as usize + 1]; crate::GetWindowTextW(f, b.as_mut_ptr(), n + 1); b }
}
/// Answers the shown flyout: OK/Leave/Sign in (true) or Cancel/Stay/close (false).
unsafe fn answer(ok: bool) {
    unsafe {
        let d = shown(); if d.is_null() { return; }
        let Some(i) = queue().iter().position(|p| p.tab == shown_tab()) else { close_shown(); return };
        let p = queue().remove(i);
        match p.kind {
            Kind::Prompt if ok => { let text = field(d, FIELD); call!(p.args, 9, fn(*const u16), text.as_ptr()); call!(p.args, 6, fn()); }
            Kind::SignIn => {
                if ok {
                    let mut response = null_mut();
                    if call!(p.args, 5, fn(*mut Obj), &mut response) >= 0 && !response.is_null() {
                        let (mut user, mut pass) = (field(d, FIELD), field(d, PASSWORD));
                        call!(response, 4, fn(*const u16), user.as_ptr()); call!(response, 6, fn(*const u16), pass.as_ptr());
                        user.iter_mut().chain(pass.iter_mut()).for_each(|c| std::ptr::write_volatile(c, 0));
                        webview::release(response);
                    } else { call!(p.args, 7, fn(i32), 1); }
                } else { call!(p.args, 7, fn(i32), 1); } // put_Cancel
                for id in [FIELD, PASSWORD] { crate::SetWindowTextW(crate::dialogs::item(d, id), wide("").as_ptr()); }
            }
            _ if ok => { call!(p.args, 6, fn()); } // Accept
            _ => {}
        }
        record(format!("answered={:?}:{}", p.kind, ok));
        complete(p);
        close_shown();
        show_next();
    }
}
unsafe fn complete(p: Pending) { unsafe { call!(p.deferral, 3, fn()); webview::release(p.deferral); webview::release(p.args); } }
unsafe fn close_shown() { unsafe { let d = shown(); *(&raw mut SHOWN) = null_mut(); if !d.is_null() { crate::DestroyWindow(d); } } }
// Every waiting dialog of a tab ends (the tab closed): dismissed, and a sign-in canceled.
unsafe fn finish_tab(tab: u64, _ok: bool) {
    unsafe {
        let mut i = 0;
        while i < queue().len() { if queue()[i].tab == tab { let p = queue().remove(i); if p.kind == Kind::SignIn { call!(p.args, 7, fn(i32), 1); } complete(p); } else { i += 1; } }
        counts().retain(|c| c.tab != tab);
    }
}
/// The window moved, a tab changed or closed: follow the address bar, show the shown tab's dialog, end closed tabs' dialogs.
pub unsafe fn relayout() {
    unsafe {
        if queue().is_empty() && shown().is_null() { return; }
        let a = app();
        let gone: Vec<u64> = queue().iter().map(|p| p.tab).filter(|t| !a.tabs.iter().any(|x| x.id == *t)).collect();
        for t in gone { finish_tab(t, false); }
        let active = a.tabs.get(a.active).map(|t| t.id);
        if !shown().is_null() && (active != Some(shown_tab()) || !queue().iter().any(|p| p.tab == shown_tab())) { close_shown(); } // its tab is in the background now, or gone
        if shown().is_null() { show_next(); } else { crate::dialogs::place(shown(), crate::dialogs::Placement::Address); }
    }
}
pub unsafe fn dialog_message(msg: &mut crate::win32::Msg) -> bool { unsafe { let d = shown(); !d.is_null() && crate::win32::IsDialogMessageW(d, msg) != 0 } }

unsafe extern "system" fn proc_(d: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::dialogs::flyout_init(d, false); 0 } // WM_INITDIALOG
            m if crate::dialogs::is_color_message(m) => crate::dialogs::flyout_paint(w, l),
            0x0111 => { match (w & 0xFFFF) as i32 { 1 => answer(true), 2 | 103 => answer(false), BLOCK => { block_shown(); answer(false); } _ => return 0 } 1 }
            0x0010 => { answer(false); 1 }
            0x0113 => { relayout(); 1 }
            _ => 0,
        }
    }
}
unsafe fn block_shown() {
    {
        if let Some(c) = counts().iter_mut().find(|c| c.tab == shown_tab()) { c.blocked = true; }
    }
}

// ---- Test channel ----
pub unsafe fn command(arg: &str) {
    unsafe {
        match arg {
            "ok" => answer(true), "cancel" => answer(false),
            "block" => { block_shown(); answer(false); }
            _ => if let Some(v) = arg.strip_prefix("text=") { if !shown().is_null() { crate::SetWindowTextW(crate::dialogs::item(shown(), FIELD), wide(v).as_ptr()); } }
                else if let Some(v) = arg.strip_prefix("password=") { if !shown().is_null() { crate::SetWindowTextW(crate::dialogs::item(shown(), PASSWORD), wide(v).as_ptr()); } },
        }
    }
}
pub fn snapshot() -> String {
    unsafe {
        let d = shown();
        let (mut heading, mut fields, mut block) = (String::new(), 0, false);
        if !d.is_null() {
            let h = crate::dialogs::item(d, crate::dialogs::FLYOUT_HEADING); let mut b = [0u16; 256]; let n = crate::GetWindowTextW(h, b.as_mut_ptr(), 256); heading = String::from_utf16_lossy(&b[..n.max(0) as usize]);
            fields = [FIELD, PASSWORD].iter().filter(|id| !crate::dialogs::item(d, **id).is_null()).count();
            block = !crate::dialogs::item(d, BLOCK).is_null();
        }
        format!("shown={};heading={};fields={};block={};waiting={};last={}\n", !d.is_null(), heading, fields, block, queue().len(), *(&raw const LAST))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sites_are_named_plainly() {
        assert_eq!(site_of("https://www.example.com/a?b"), ("www.example.com".into(), true));
        assert_eq!(site_of("http://router.local:8080/x"), ("router.local:8080".into(), false));
        assert_eq!(site_of("file:///C:/a.html").0, "This page");
        assert_eq!(clip("abcdef", 3), "abc\u{2026}");
    }
}
