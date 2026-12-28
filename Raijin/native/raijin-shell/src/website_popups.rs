//! Website popup policy and the explicit browser link command.
use crate::{app, tab_index, webview::{self, Guid, Obj, Event, call, handler, wide}};
use std::ptr::null_mut;

const ARGS3: Guid = Guid(0x842bed3c, 0x6ad6, 0x4dd9, [0xb9, 0x38, 0x28, 0xc9, 0x66, 0x67, 0xad, 0x66]);
const CORE11: Guid = Guid(0x0be78e56, 0xc193, 0x4051, [0xb9, 0x43, 0x23, 0xb4, 0x60, 0xc0, 0x8b, 0xdb]);
const ENV9: Guid = Guid(0xf06f41bf, 0x4b5a, 0x49d8, [0xb9, 0xf6, 0xfa, 0x16, 0xcd, 0x29, 0xf2, 0x74]);
const GMAIL_ORIGIN: &str = "https://mail.google.com";

// This only preserves ordinary link clicks. The native NewWindowRequested callback enforces the policy.
pub const SAME_TAB_LINKS: &str = r#"
;(() => {
    'use strict';
    if (!/^https?:$/.test(location.protocol)) return;
    document.addEventListener('click', event => {
        if (!event.isTrusted || event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        const anchor = event.composedPath().find(node => node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement);
        if (!anchor || anchor.hasAttribute('download')) return;
        const target = anchor.getAttribute('target') ?? document.querySelector('base[target]')?.getAttribute('target');
        if (target?.toLowerCase() !== '_blank') return;
        let url;
        try { url = new URL(anchor.href, document.baseURI); } catch { return; }
        // Keep the renderer's original user activation and origin for external app links.
        // The host still requires the WebView2 external-scheme callback and checks eligibility there.
        if (/^(about|blob|chrome(?:-.*)?|data|devtools|edge(?:-.*)?|file|filesystem|ftp|javascript|view-source|wss?):$/.test(url.protocol)) return;
        // Gmail's Google account menu needs the top-level tab. Keep unrelated embeds and opaque sandboxed frames in their own frame.
        const ancestors = location.ancestorOrigins;
        const google = url => url.protocol === 'https:' && (url.hostname === 'google.com' || url.hostname.endsWith('.google.com'));
        let sameSite = false;
        if (window.top !== window && self.origin !== 'null') {
            try { sameSite = window.top.location.origin === location.origin; } catch {}
            if (!sameSite && google(location) && ancestors?.length) {
                sameSite = Array.from(ancestors).every(origin => origin !== 'null' && google(new URL(origin)));
            }
        }
        const embedded = window.frameElement;
        const same = sameSite && !embedded?.hasAttribute('sandbox') ? '_top' : '_self';
        const previous = anchor.getAttribute('target');
        anchor.setAttribute('target', same);
        setTimeout(() => {
            if (anchor.getAttribute('target') !== same) return;
            if (previous === null) anchor.removeAttribute('target');
            else anchor.setAttribute('target', previous);
        }, 0);
    }, true);
})();
"#;

// Middle-click (or Ctrl+click) on a link opens it in a new background tab (owner request 2026-11-17). Chromium reports such a click as a
// new-window request, which the popup policy below rightly refuses for scripts; to tell the two apart, the page script turns a trusted
// middle/Ctrl click on a real http(s) link into window.open(link, <token>), and only a request carrying this process's random token (kept in
// the script's closure, captured before any page script runs) and a user gesture opens a tab. A page cannot use it without the person's click.
const NEW_TAB_LINKS: &str = r#"
;(() => {
    'use strict';
    if (!/^https?:$/.test(location.protocol)) return;
    // Bound now, before any page script: calling through `.call` later would look it up on a prototype the page can replace and read the token.
    const open = window.open.bind(window), token = '@TOKEN@';
    const link = event => {
        const anchor = event.composedPath().find(node => node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement);
        if (!anchor || !anchor.hasAttribute('href') || anchor.hasAttribute('download')) return null;
        let url;
        try { url = new URL(anchor.href, document.baseURI); } catch { return null; }
        return /^https?:$/.test(url.protocol) ? url.href : null;
    };
    const take = event => {
        if (!event.isTrusted) return;
        const url = link(event);
        if (!url) return;
        event.preventDefault();
        event.stopImmediatePropagation();
        open(url, token);
    };
    document.addEventListener('mousedown', event => { if (event.isTrusted && event.button === 1 && link(event)) event.preventDefault(); }, true); // no autoscroll on links
    document.addEventListener('auxclick', event => { if (event.button === 1) take(event); }, true);
    document.addEventListener('click', event => { if (event.button === 0 && (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey) take(event); }, true);
})();
"#;
fn token() -> &'static str {
    static TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TOKEN.get_or_init(|| {
        use std::hash::BuildHasher;
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let (a, b) = (std::collections::hash_map::RandomState::new().hash_one(seed), std::collections::hash_map::RandomState::new().hash_one(std::process::id()));
        format!("raijin-tab-{a:016x}{b:016x}")
    })
}
/// The document-start link handling: same-tab target=_blank links, then middle/Ctrl+click to a new tab.
pub fn page_links() -> &'static str {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    // The last statement removes the engine's host bridge object, unused by Raijin (web messages are off), so pages see `window.chrome` exactly as in Edge (ADR 0093).
    SCRIPT.get_or_init(|| format!(";(()=>{{const links=()=>{{{SAME_TAB_LINKS}{}\n}};links();\
        // A frame that only got this on its temporary blank document (see native-scriptlets.js): attach again to the real page.\n\
        if(window.parent!==window&&window.location.protocol==='about:'){{const late=()=>{{if(window.location.protocol==='about:')return;removeEventListener('DOMContentLoaded',late);links();}};addEventListener('DOMContentLoaded',late);}}}})();\
        try{{delete window.chrome.webview}}catch(e){{}}", NEW_TAB_LINKS.replace("@TOKEN@", token())))
}

#[derive(Clone, PartialEq)]
pub struct Site { tab: u64, epoch: u64, origin: String }

#[derive(Default)]
pub struct State {
    menu_serial: u64,
    menu: Option<MenuLink>,
}

struct MenuLink { tab: u64, epoch: u64, core: Obj, actions: Vec<Action> }
// Raijin's own right-click items (owner request 2026-11-17), added above Chromium's (Save link as, Copy link, Save/Copy image, Back, Reload,
// Print...): what fits everyday browsing in Raijin. Each is bound to the page and tab it was offered for.
#[derive(Clone)]
enum Action { BackgroundTab(String), PrivateWindow(String), Favorite(String, String), Copy(String), Search(String), Separator }

pub(crate) unsafe fn string(obj: Obj, slot: usize) -> Option<String> {
    let mut value = null_mut();
    let hr = unsafe { call!(obj, slot, fn(*mut *mut u16), &mut value) };
    let value = unsafe { webview::take_string(value) };
    (hr >= 0 && !value.is_empty()).then_some(value)
}

pub(crate) fn sign_in_site() -> Option<Site> {
    let a = app();
    let tab = a.tabs.get(a.active)?;
    if tab.internal || tab.home || tab.core.is_null() || !crate::permissions::current(tab.id, tab.core) {
        return None;
    }
    let source = unsafe { string(tab.core, 4) }?; // ICoreWebView2::get_Source
    Some(Site { tab: tab.id, epoch: tab.epoch, origin: crate::permissions::web_origin(&source)? })
}

// A sign-in request by its address alone: an OAuth 2.0 / OpenID Connect authorization request (client_id with redirect_uri,
// response_type or Google's ux_mode; every major provider and Auth0/Okta-style services), Firebase's sign-in handler, or Supabase's
// provider sign-in. The shape alone proves nothing (any page or ad frame can add client_id=1&redirect_uri=1 to its own address), so
// is_sign_in also requires a known identity provider and a redirect back to the opener's site.
pub fn sign_in_shape(url: &str) -> bool {
    if crate::permissions::web_origin(url).is_none() { return false; }
    let url = url.split('#').next().unwrap_or("");
    let (address, query) = url.split_once('?').unwrap_or((url, ""));
    let path = address.splitn(4, '/').nth(3).map_or("", |p| p);
    let keys: Vec<&str> = query.split('&').map(|p| p.split('=').next().unwrap_or("")).collect();
    let has = |k: &str| keys.contains(&k);
    (has("client_id") && (has("redirect_uri") || has("response_type") || has("ux_mode")))
        || path.ends_with("__/auth/handler")
        || (path.ends_with("auth/v1/authorize") && has("provider"))
}
// Identity providers whose sign-in pages get a sign-in window: one that may open while the page is still loading and is brought
// forward rather than replaced (ADR 0093 addendum, ADR 0098). Exact hosts, then hosted-tenant suffixes.
const SIGN_IN_HOSTS: [&str; 18] = ["accounts.google.com", "appleid.apple.com", "login.microsoftonline.com", "login.live.com", "login.microsoft.com",
    "github.com", "www.facebook.com", "facebook.com", "m.facebook.com", "discord.com", "id.twitch.tv", "x.com", "twitter.com", "api.twitter.com",
    "www.linkedin.com", "gitlab.com", "slack.com", "login.yahoo.com"];
const SIGN_IN_SUFFIXES: [&str; 9] = [".auth0.com", ".okta.com", ".oktapreview.com", ".onelogin.com", ".b2clogin.com", ".firebaseapp.com", ".web.app",
    ".supabase.co", ".amazoncognito.com"];
fn host(url: &str) -> Option<String> {
    let origin = crate::permissions::web_origin(url)?;
    let authority = origin.split_once("://")?.1;
    let host = if authority.starts_with('[') { authority.split_inclusive(']').next()? } else { authority.split(':').next()? };
    Some(host.trim_end_matches('.').to_string())
}
fn provider(host: &str) -> bool {
    SIGN_IN_HOSTS.contains(&host) || SIGN_IN_SUFFIXES.iter().any(|s| host.ends_with(s) && host.len() > s.len())
}
fn same_site(a: &str, b: &str) -> bool { crate::cname::site(a) == crate::cname::site(b) }
pub(crate) fn percent_decoded(s: &str) -> Option<String> {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        match b[i] {
            b'%' => { out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?); i += 3; }
            b'+' => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8(out).ok()
}
// Where the provider sends its answer must be the opener's own site (or Google's storagerelay to it, a postMessage answer, or
// Firebase's own sign-in handler, which Firebase reserves). An advertiser can register an OAuth client whose redirect is its ad page
// (an error answer, such as prompt=none, goes there at once); this refuses it.
pub(crate) fn redirect_allowed(redirect: &str, opener_host: &str) -> bool {
    if redirect == "postmessage" { return true; }
    if let Some(rest) = redirect.strip_prefix("storagerelay://") {
        let target = rest.split_once('/').map(|(_, h)| h).unwrap_or("");
        let target = target.split(['?', '/', '#']).next().unwrap_or("").split(':').next().unwrap_or("");
        return !target.is_empty() && same_site(&target.to_ascii_lowercase(), opener_host);
    }
    let Some(h) = host(redirect) else { return false };
    let path = redirect.split(['?', '#']).next().unwrap_or("").splitn(4, '/').nth(3).unwrap_or("");
    same_site(&h, opener_host) || ((h.ends_with(".firebaseapp.com") || h.ends_with(".web.app")) && path == "__/auth/handler")
}
// A sign-in window: a sign-in request (sign_in_shape) to a known identity provider.
// Hosting services where anyone can publish (Firebase, Supabase) count only on the provider's own sign-in path. An OAuth request must
// name its redirect (a provider that falls back to a registered one could send the window anywhere), except Google's GSI popup, and
// every redirect must go back to the opener's site.
pub fn is_sign_in(url: &str, opener: &str) -> bool {
    if !sign_in_shape(url) { return false; }
    let (Some(target), Some(opener_host)) = (host(url), host(opener)) else { return false };
    let clean = url.split('#').next().unwrap_or("");
    let (address, query) = clean.split_once('?').unwrap_or((clean, ""));
    let path = address.splitn(4, '/').nth(3).unwrap_or("");
    let redirects: Vec<&str> = query.split('&').filter_map(|p| p.strip_prefix("redirect_uri=")).collect();
    let kind = if target.ends_with(".firebaseapp.com") || target.ends_with(".web.app") { path == "__/auth/handler" }
        else if target.ends_with(".supabase.co") { path == "auth/v1/authorize" }
        else if provider(&target) { !redirects.is_empty() || (target == "accounts.google.com" && query.split('&').any(|p| p.starts_with("ux_mode="))) }
        else { false };
    kind && redirects.iter().all(|r| percent_decoded(r).is_some_and(|r| redirect_allowed(&r, &opener_host)))
}
// The website-popups test suite runs against a loopback server, which no real provider is: there (fault-injection builds started with
// the test flag only; constant false in the normal build, net::loopback_tests) the shape is enough on a loopback address.
fn test_sign_in(url: &str) -> bool {
    crate::net::loopback_tests() && sign_in_shape(url) && host(url).is_some_and(|h| matches!(h.as_str(), "localhost" | "127.0.0.1" | "[::1]"))
}

pub(crate) fn is_gmail_link(opener_origin: &str, own_frame: bool, uri: &str) -> bool {
    if opener_origin != GMAIL_ORIGIN || !own_frame { return false; }
    let Some(query) = uri.strip_prefix("https://www.google.com/url?") else { return false; };
    if crate::permissions::web_origin(uri).is_none() { return false; }
    let mut from_gmail = false;
    let mut has_destination = false;
    for field in query.split('#').next().unwrap_or("").split('&') {
        from_gmail |= field == "source=gmail";
        has_destination |= field.strip_prefix("q=").is_some_and(|value| !value.is_empty());
    }
    from_gmail && has_destination
}
// uBO `$popup`: the filter lists name this window an advert (the opener's address is the source), so it is refused. Off where the
// person paused Shield for the opener's site, like every other list decision.
pub fn listed(url: &str, opener: &str) -> bool {
    crate::permissions::web_origin(url).is_some() && !crate::paused(opener)
        && app().engine.as_ref().is_some_and(|e| e.blocks(url, opener, "popup", "GET"))
}
fn active_sender(tab: u64, sender: Obj) -> bool {
    let a = app();
    tab_index(tab) == Some(a.active) && !sender.is_null()
        && a.tabs.get(a.active).is_some_and(|t| t.core == sender && !t.internal && !t.home)
        && a.permission.is_none() && a.http_review.is_none() && !crate::popups::is_open()
}

pub(crate) unsafe fn frame_source(args: Obj) -> Option<String> {
    unsafe {
        let args3 = webview::query_interface(args, &ARGS3)?;
        let mut frame = null_mut();
        let hr = call!(args3, 12, fn(*mut Obj), &mut frame);
        webview::release(args3);
        let source = if hr >= 0 && !frame.is_null() { string(frame, 4) } else { None };
        webview::release(frame);
        source
    }
}

pub unsafe fn requested(tab: u64, sender: Obj, args: Obj) {
    unsafe {
        if args.is_null() { return; }
        // The renderer's gesture flag also covers scripted windows opened from a click.
        if call!(args, 6, fn(i32), 1) < 0 || !active_sender(tab, sender) { return; }
        let mut gesture = 0;
        if call!(args, 8, fn(*mut i32), &mut gesture) < 0 || gesture == 0 { return; }
        // A middle/Ctrl click on a link (the page script's token as the window name): a new background tab with that link.
        if let Some(args3) = webview::query_interface(args, &ARGS3) {
            let name = string(args3, 11); // get_Name
            webview::release(args3);
            if name.as_deref() == Some(token()) {
                if let Some(uri) = string(args, 3).filter(|u| crate::permissions::web_origin(u).is_some()) { crate::new_background_tab(uri); }
                return;
            }
        }
        let frame = frame_source(args);
        if app().test_open_file && !app().preferences.private && crate::permissions::source(sender).starts_with("chrome-extension://") {
            crate::security_check("setup-source-frame-read", frame.is_some());
        }
        let Some(frame) = frame else { return; };
        let Some(uri) = string(args, 3) else { return; };
        // An installed extension's own frame inside a web page (iCloud Passwords' "Enable Password AutoFill" box) opening a page
        // of that same extension after a click: Chrome shows the extension's popup (chrome.action.openPopup); so does Raijin,
        // under the extensions button. Never in private windows; any other target or extension is ignored as before.
        let frame_origin = crate::origin(&frame);
        if !app().preferences.private && crate::origin(&uri) == frame_origin
            && string(sender, 4).is_some_and(|top| crate::permissions::web_origin(&top).is_some())
            && let Some(id) = frame_origin.strip_prefix("chrome-extension://")
            && crate::extensions::load_index().iter().any(|entry| entry.id == id && entry.enabled && crate::extensions::owned(&entry.folder).is_some()) {
            crate::owned_popup::show_toolbar(&uri, crate::toolbar_buttons()[6]);
            return;
        }
        if let Some(site) = sign_in_site() {
            let Some(source) = string(sender, 4).filter(|s| crate::permissions::web_origin(s).as_ref() == Some(&site.origin)) else { return; };
            let own_frame = crate::permissions::web_origin(&frame).as_ref() == Some(&site.origin);
            if listed(&uri, &source) { let a = app(); let t = &mut a.tabs[a.active]; t.blocked = t.blocked.saturating_add(1); return; } // the lists name it an advert
            if !app().tabs[app().active].loading && is_gmail_link(&site.origin, own_frame, &uri) {
                // Gmail can cancel the anchor click and open its safe redirect with window.open.
                // Keep the full redirect and open a browser tab without a script-visible opener.
                crate::new_tab_from_page(uri);
            } else if is_sign_in(&uri, &source) || test_sign_in(&uri) {
                // A sign-in window ("Sign in with Google", Apple, Microsoft, GitHub...), with its opener so the sign-in answer goes back
                // to the page. A sign-in button is often another site's frame (Google's), so the frame may be any origin.
                crate::owned_popup::open(tab, source, crate::owned_popup::Opener::SignIn(site), &uri, args);
            } else {
                // A real click may open a window, from any frame, as in other browsers (owner, 2026-12-17; ADR 0098).
                // Ad windows are the filter lists' job: listed() above, and again wherever the window is sent.
                crate::owned_popup::open(tab, source, crate::owned_popup::Opener::Click(site), &uri, args);
            }
        } else if !app().preferences.private && let Some(source) = string(sender, 4) {
            let origin = crate::origin(&source);
            if let Some(id) = origin.strip_prefix("chrome-extension://") {
                let trusted = crate::origin(&frame) == origin
                    && crate::extensions::load_index().iter().any(|entry| entry.id == id && entry.enabled && crate::extensions::owned(&entry.folder).is_some());
                crate::security_check("setup-source-trusted", trusted);
                if trusted {
                    let policy = crate::owned_popup::Opener::Extension(origin.to_owned());
                    crate::owned_popup::open(tab, source, policy, &uri, args);
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn only_gmails_own_safe_link_requests_match() {
    const LINK: &str = "https://www.google.com/url?q=https%3A%2F%2Fexample.com&source=gmail&ust=123&usg=fixture";
    assert!(is_gmail_link(GMAIL_ORIGIN, true, LINK));
    assert!(!is_gmail_link(GMAIL_ORIGIN, false, LINK));
    assert!(!is_gmail_link("https://mail.google.com.example.com", true, LINK));
    for other in [
        "about:blank",
        "https://www.google.com.example.com/url?q=x&source=gmail",
        "https://www.google.com/url/other?q=x&source=gmail",
        "https://www.google.com/url?q=x&source=other#&source=gmail",
        "https://www.google.com/url?q=&source=gmail",
        "https://example.com/url?q=x&source=gmail",
    ] {
        assert!(!is_gmail_link(GMAIL_ORIGIN, true, other), "{other}");
    }
}

pub unsafe fn attach_context_menu(core: Obj, tab: u64) {
    unsafe {
        let Some(core11) = webview::query_interface(core, &CORE11) else { return; };
        let h = handler(Event::LinkContextMenu, tab);
        let mut token = 0i64;
        call!(core11, 100, fn(*mut webview::Handler, *mut i64), h, &mut token);
        webview::release(h as Obj);
        webview::release(core11);
    }
}

pub unsafe fn context_menu(tab: u64, sender: Obj, args: Obj) {
    unsafe {
        if args.is_null() || !active_sender(tab, sender) { return; }
        let a = app();
        let epoch = a.tabs[a.active].epoch;
        let state = &mut a.website_popups;
        state.menu = None;
        let mut target = null_mut();
        if call!(args, 4, fn(*mut Obj), &mut target) < 0 || target.is_null() { webview::release(target); return; }
        // ICoreWebView2ContextMenuTarget (WebView2.h order): Kind 3, PageUri 6, HasLinkUri 8, LinkUri 9, HasLinkText 10, LinkText 11,
        // HasSourceUri 12, SourceUri 13, HasSelection 14, SelectionText 15.
        let flag = |slot: usize| { let mut v = 0i32; call!(target, slot, fn(*mut i32), &mut v) >= 0 && v != 0 };
        let web = |u: Option<String>| u.filter(|url| crate::permissions::web_origin(url).is_some());
        let mut kind = 0i32; call!(target, 3, fn(*mut i32), &mut kind);
        let link = if flag(8) { web(string(target, 9)) } else { None };
        let link_text = if flag(10) { string(target, 11) } else { None };
        let image = if kind == 1 { web(string(target, 13)) } else { None }; // HasSourceUri reads false for images on this runtime; the address itself is there
        let selection = if flag(14) { string(target, 15).map(|t| t.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|t| !t.is_empty()) } else { None };
        let page = if kind == 0 && link.is_none() { web(string(target, 6)) } else { None };
        if a.test_open_file { let _ = std::fs::write(a.data.join("native-contextmenu-state.txt"), format!("kind={kind};link={};image={};selection={};page={}\n", link.is_some(), image.is_some(), selection.is_some(), page.is_some())); }
        webview::release(target);
        let mut actions: Vec<(String, Action)> = Vec::new();
        if let Some(url) = &link {
            actions.push(("Open link in new tab".into(), Action::BackgroundTab(url.clone())));
            actions.push(("Open link in private window".into(), Action::PrivateWindow(url.clone())));
            let saved = a.bookmarks.contains(url);
            actions.push((if saved { "Remove link from bookmarks" } else { "Add link to bookmarks" }.into(), Action::Favorite(url.clone(), link_text.clone().unwrap_or_default())));
            // Copy clean link: the address without the tracking parameters Raijin's filters remove ($removeparam), when it has any.
            if let Some(clean) = a.engine.as_ref().and_then(|e| e.rewrite_url(url)).filter(|c| c != url) { actions.push(("Copy clean link".into(), Action::Copy(clean))); }
        }
        if let Some(src) = &image { actions.push(("Open image in new tab".into(), Action::BackgroundTab(src.clone()))); }
        if let Some(text) = &selection {
            let short: String = if text.chars().count() > 24 { format!("{}\u{2026}", text.chars().take(24).collect::<String>().trim_end()) } else { text.clone() };
            actions.push((format!("Search {} for \u{201C}{short}\u{201D}", crate::preferences::SEARCH_ENGINES[a.settings.value.search_engine.min(crate::preferences::SEARCH_ENGINES.len() - 1)]), Action::Search(text.chars().take(1000).collect())));
        }
        if let Some(url) = &page {
            let title = a.tabs.get(a.active).map(|t| t.title.clone()).unwrap_or_default();
            actions.push((if a.bookmarks.contains(url) { "Remove page from bookmarks" } else { "Add page to bookmarks" }.into(), Action::Favorite(url.clone(), title)));
        }
        if actions.is_empty() { take_over(args); return; }
        actions.push((String::new(), Action::Separator));
        let Some(env9) = webview::query_interface(a.env, &ENV9) else { return; };
        let mut items = null_mut();
        if call!(args, 3, fn(*mut Obj), &mut items) < 0 || items.is_null() { webview::release(items); webview::release(env9); return; }
        state.menu_serial += 1;
        let serial = state.menu_serial;
        let mut placed = 0u32;
        for (n, (label, action)) in actions.iter().enumerate() {
            let separator = matches!(action, Action::Separator);
            let mut item = null_mut();
            // CreateContextMenuItem(label, icon, kind): kind 0 command, 3 separator.
            if call!(env9, 19, fn(*const u16, Obj, i32, *mut Obj), wide(label).as_ptr(), null_mut(), if separator { 3 } else { 0 }, &mut item) < 0 || item.is_null() { webview::release(item); continue; }
            let mut ok = true;
            if !separator {
                let h = handler(Event::LinkMenuSelected, serial * 16 + n as u64);
                let mut token = 0i64;
                ok = call!(item, 14, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0;
                webview::release(h as Obj);
            }
            if ok && call!(items, 6, fn(u32, Obj), placed, item) >= 0 { placed += 1; }
            webview::release(item);
        }
        webview::release(env9);
        remove_chromium_link_items(items, placed);
        webview::release(items);
        if placed > 0 { state.menu = Some(MenuLink { tab, epoch, core: sender, actions: actions.into_iter().map(|(_, a)| a).collect() }); }
        take_over(args);
    }
}

// Raijin's own page menu (owner, 2026-12-07: "make Raijin its own"): the runtime's menu items, with Raijin's additions and
// removals above, are shown in Raijin's menu style instead of Edge's menu. Same items, order, shortcuts, states and submenus;
// the chosen item's command id goes back to the runtime, which runs it exactly as from its own menu (custom Raijin items
// raise their CustomItemSelected event as before). The menu opens after the event returns (posted), holding a deferral.
pub const PAGE_MENU_MESSAGE: u32 = 0x8058;
static mut PAGE_MENU: Option<(Obj, Obj)> = None; // (event args, deferral)

unsafe fn take_over(args: Obj) {
    unsafe {
        // ICoreWebView2ContextMenuRequestedEventArgs: put_Handled 8, GetDeferral 10.
        let mut deferral = null_mut();
        if call!(args, 10, fn(*mut Obj), &mut deferral) < 0 || deferral.is_null() { return; }
        if call!(args, 8, fn(i32), 1) < 0 { call!(deferral, 3, fn()); webview::release(deferral); return; }
        finish_page_menu(-1);
        webview::add_ref(args);
        *(&raw mut PAGE_MENU) = Some((args, deferral));
        crate::PostMessageW(app().main, PAGE_MENU_MESSAGE, 0, 0);
    }
}

// Completes a pending menu: `command` is the runtime command id to run, or -1 for none.
unsafe fn finish_page_menu(command: i32) {
    unsafe {
        let Some((args, deferral)) = (*(&raw mut PAGE_MENU)).take() else { return };
        if command >= 0 { call!(args, 6, fn(i32), command); } // put_SelectedCommandId
        call!(deferral, 3, fn()); // Complete
        webview::release(deferral); webview::release(args);
    }
}

pub unsafe fn show_page_menu() {
    unsafe {
        let Some((args, _)) = *(&raw const PAGE_MENU) else { return };
        let mut items = null_mut();
        let mut commands: Vec<i32> = Vec::new();
        let list = if call!(args, 3, fn(*mut Obj), &mut items) >= 0 && !items.is_null() { read_items(items, &mut commands, 0) } else { Vec::new() };
        webview::release(items);
        if list.is_empty() { finish_page_menu(-1); return; }
        // Where the menu opens: the pointer for a mouse click inside the page, else the runtime's location (keyboard menu key).
        let mut client = crate::NONE; crate::GetClientRect(app().main, &mut client);
        let view = crate::web_view_rect(client);
        let mut cursor = [0i32; 2]; crate::win32::cursor_pos(&mut cursor);
        let corner = crate::menu_style::screen_point([view.left, view.top]);
        let inside = cursor[0] >= corner[0] && cursor[1] >= corner[1] && cursor[0] < corner[0] + (view.right - view.left) && cursor[1] < corner[1] + (view.bottom - view.top);
        let at = if inside { cursor } else { let mut p = [0i32; 2]; call!(args, 5, fn(*mut [i32; 2]), &mut p); [corner[0] + p[0], corner[1] + p[1]] };
        if app().test_open_file { let _ = std::fs::write(app().data.join("native-pagemenu-state.txt"), format!("rows={};commands={}\n", list.len(), commands.len())); }
        let chosen = crate::menu_style::show_list(list, at, 230.0);
        let command = if chosen >= 1 && chosen <= commands.len() { commands[chosen - 1] } else { -1 };
        // A "Save ... as" item opens the engine's own Save As window; its download must not ask again (owner, 2026-12-09: a picture
        // saved into Downloads opened two save windows).
        if command >= 0 && (*(&raw const SAVE_COMMANDS)).contains(&command) { if let Some(t) = app().tabs.get(app().active) { crate::downloads::engine_save_chosen(t.id); } }
        finish_page_menu(command);
    }
}

// The runtime's items as menu rows; each command row's id is its index in `commands` plus one. Separators never lead, trail or repeat.
// Command ids of the runtime's "Save ... as" items in the open menu (they show the engine's own Save As window).
static mut SAVE_COMMANDS: Vec<i32> = Vec::new();
unsafe fn read_items(items: Obj, commands: &mut Vec<i32>, depth: usize) -> Vec<crate::menu_style::ListItem> {
    unsafe {
        use crate::menu_style::ListItem;
        if depth == 0 { (*(&raw mut SAVE_COMMANDS)).clear(); }
        let mut rows: Vec<ListItem> = Vec::new();
        let mut count = 0u32; if call!(items, 3, fn(*mut u32), &mut count) < 0 { return rows; }
        for index in 0..count.min(64) {
            let mut item = null_mut();
            if call!(items, 4, fn(u32, *mut Obj), index, &mut item) < 0 || item.is_null() { webview::release(item); continue; }
            // ICoreWebView2ContextMenuItem: Name 3, Label 4, CommandId 5, ShortcutKeyDescription 6, Kind 8, IsEnabled 10, IsChecked 12, Children 13.
            let mut kind = 0i32; call!(item, 8, fn(*mut i32), &mut kind);
            let flag = |slot: usize| { let mut v = 0i32; call!(item, slot, fn(*mut i32), &mut v) >= 0 && v != 0 };
            let label = plain_label(&string(item, 4).unwrap_or_default());
            let name = string(item, 3).unwrap_or_default();
            match kind {
                3 => if rows.last().is_some_and(|r| !(r.id == 0 && r.label.is_empty() && r.children.is_empty())) { rows.push(ListItem::separator()); },
                4 => if depth < 3 {
                    let mut children = null_mut();
                    if call!(item, 13, fn(*mut Obj), &mut children) >= 0 && !children.is_null() {
                        let sub = read_items(children, commands, depth + 1);
                        if !sub.is_empty() { rows.push(ListItem::folder(label, page_icon(&name, ""), sub)); }
                    }
                    webview::release(children);
                },
                _ => {
                    let mut command = -1i32; call!(item, 5, fn(*mut i32), &mut command);
                    if command >= 0 && !label.is_empty() {
                        commands.push(command);
                        if matches!(name.as_str(), "saveAs" | "saveLinkAs" | "saveImageAs" | "saveMediaAs") { (*(&raw mut SAVE_COMMANDS)).push(command); }
                        let key = string(item, 6).unwrap_or_default();
                        let icon = page_icon(&name, &label);
                        let mut row = ListItem::new(commands.len(), if key.is_empty() { label } else { format!("{label}\t{key}") }, flag(10), icon);
                        row.checked = kind != 0 && flag(12);
                        rows.push(row);
                    }
                }
            }
            webview::release(item);
        }
        while rows.last().is_some_and(|r| r.id == 0 && r.label.is_empty() && r.children.is_empty()) { rows.pop(); }
        rows
    }
}

// Menu labels carry Windows mnemonics ("&Copy"); the rows show plain text ("&&" is a literal ampersand).
fn plain_label(label: &str) -> String {
    let mut out = String::new(); let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() { if c == '&' { if chars.peek() == Some(&'&') { out.push('&'); chars.next(); } } else { out.push(c); } }
    out
}

// Raijin icons for the runtime's named commands and Raijin's own rows (by label); anything else has no icon.
fn page_icon(name: &str, label: &str) -> &'static str {
    match name {
        "back" => "\u{E72B}", "forward" => "\u{E72A}", "reload" => "\u{E72C}",
        "saveAs" | "saveLinkAs" | "saveImageAs" | "saveMediaAs" => "\u{E74E}", "print" => "\u{E749}",
        "copy" | "copyLinkLocation" | "copyImage" | "copyImageLocation" | "copyAsHtml" | "copyVideoFrame" => "\u{E8C8}",
        "paste" | "pasteAndMatchStyle" => "\u{E77F}", "cut" => "\u{E8C6}", "selectAll" => "\u{E8B3}",
        "undo" => "\u{E7A7}", "redo" => "\u{E7A6}", "inspectElement" => "\u{E943}", "emoji" => "\u{E76E}",
        "createQrCode" => "\u{ED14}", "copyLinkToHighlight" => "\u{E71B}", "openImageInNewWindow" | "openLinkInNewTab" => "\u{E8A7}",
        _ => match label {
            "Open link in new tab" | "Open image in new tab" => "\u{E8A7}",
            "Open link in private window" => "\u{E727}",
            "Add link to bookmarks" | "Add page to bookmarks" => "\u{E734}",
            "Remove link from bookmarks" | "Remove page from bookmarks" => "\u{E735}",
            "Copy clean link" => "\u{E71B}",
            l if l.starts_with("Search ") => "\u{E721}",
            _ => "",
        },
    }
}

// Chromium's own "open link in new window/tab/InPrivate" items would bypass the tab model; Raijin's own item replaces them.
unsafe fn remove_chromium_link_items(items: Obj, from: u32) {
    unsafe {
        let mut count = 0u32;
        if call!(items, 3, fn(*mut u32), &mut count) >= 0 {
            for index in (from.max(1)..count).rev() {
                let mut existing = null_mut();
                let hr = call!(items, 4, fn(u32, *mut Obj), index, &mut existing);
                if hr >= 0 && !existing.is_null()
                    && string(existing, 3).is_some_and(|name| matches!(name.as_str(), "openLinkInNewWindow" | "openLinkInNewTab" | "openLinkInNewInPrivateWindow")) {
                    call!(items, 5, fn(u32), index);
                }
                webview::release(existing);
            }
        }
    }
}

pub unsafe fn link_selected(param: u64) {
    unsafe {
        let a = app();
        let state = &mut a.website_popups;
        let (serial, index) = (param / 16, (param % 16) as usize);
        if serial != state.menu_serial { return; }
        let Some(menu) = state.menu.take() else { return; };
        if !active_sender(menu.tab, menu.core) || a.tabs[a.active].epoch != menu.epoch { return; }
        match menu.actions.get(index).cloned() {
            Some(Action::BackgroundTab(url)) => crate::new_background_tab(url),
            Some(Action::PrivateWindow(url)) => crate::open_private_link(&url),
            Some(Action::Favorite(url, title)) => {
                let title = if title.trim().is_empty() { url.clone() } else { title };
                if let Err(e) = a.bookmarks.toggle(&url, &title) { crate::error(&e); }
                crate::library::bookmarks_changed(); crate::bookmark_bar::changed();
            }
            Some(Action::Copy(text)) => { copy_text(&text); }
            Some(Action::Search(text)) => crate::new_tab_from_page(format!("{}{}", crate::preferences::search_url(a.settings.value.search_engine), crate::encode(&text))),
            _ => {}
        }
    }
}

#[link(name = "user32")] unsafe extern "system" { fn OpenClipboard(owner: Obj) -> i32; fn EmptyClipboard() -> i32; fn SetClipboardData(format: u32, h: Obj) -> Obj; fn CloseClipboard() -> i32; }
#[link(name = "kernel32")] unsafe extern "system" { fn GlobalAlloc(flags: u32, bytes: usize) -> Obj; fn GlobalLock(h: Obj) -> *mut u8; fn GlobalUnlock(h: Obj) -> i32; fn GlobalFree(h: Obj) -> Obj; }
// Plain text on the clipboard (CF_UNICODETEXT); the clipboard owns the memory once SetClipboardData succeeds.
pub(crate) unsafe fn copy_text(text: &str) -> bool {
    unsafe {
        let w = wide(text);
        if OpenClipboard(app().main) == 0 { return false; }
        EmptyClipboard();
        let g = GlobalAlloc(0x0002, w.len() * 2); // GMEM_MOVEABLE
        let ok = !g.is_null() && { let p = GlobalLock(g) as *mut u16; !p.is_null() && { std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()); GlobalUnlock(g); true } } && !SetClipboardData(13, g).is_null();
        if !ok && !g.is_null() { GlobalFree(g); }
        CloseClipboard();
        ok
    }
}

#[cfg(test)]
mod token_tests {
    // The token may only reach the function captured at document start, never a lookup the page can intercept.
    #[test]
    fn the_new_tab_token_is_never_passed_through_a_replaceable_method() {
        let script = super::NEW_TAB_LINKS;
        assert!(script.contains("window.open.bind(window)") && script.contains("open(url, token);"));
        assert!(!script.contains(".call(") && !script.contains(".apply(") && script.matches("token)").count() == 1);
    }
}

#[cfg(test)]
mod page_menu_tests {
    #[test]
    fn labels_lose_mnemonics_and_named_commands_get_icons() {
        assert_eq!(super::plain_label("&Copy"), "Copy");
        assert_eq!(super::plain_label("Save && exit"), "Save & exit");
        assert_eq!(super::page_icon("copy", "Copy"), "\u{E8C8}");
        assert_eq!(super::page_icon("other", "Search Brave for \u{201C}x\u{201D}"), "\u{E721}");
        assert_eq!(super::page_icon("other", "Something"), "");
    }
}

#[cfg(test)] mod sign_in_tests {
    use super::{is_sign_in, sign_in_shape};
    const OPENER: &str = "https://example.com/login";
    #[test] fn sign_in_requests_are_recognised_and_ads_are_not() {
        crate::cname::use_test_engine();
        for yes in ["https://accounts.google.com/o/oauth2/v2/auth?gsiwebsdk=3&client_id=1.apps.googleusercontent.com&scope=openid&redirect_uri=storagerelay%3A%2F%2Fhttps%2Fexample.com%3Fid%3Dauth1&response_type=permission",
            "https://accounts.google.com/gsi/select?client_id=1.apps.googleusercontent.com&ux_mode=popup",
            "https://appleid.apple.com/auth/authorize?client_id=com.example&redirect_uri=https%3A%2F%2Fexample.com&response_type=code&response_mode=web_message",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x&scope=openid&redirect_uri=https%3A%2F%2Fwww.example.com%2Fauth&response_type=code",
            "https://github.com/login/oauth/authorize?client_id=abc&redirect_uri=https%3A%2F%2Fexample.com",
            "https://www.facebook.com/v19.0/dialog/oauth?client_id=1&redirect_uri=https%3A%2F%2Fexample.com",
            "https://tenant.auth0.com/authorize?client_id=x&response_type=code&redirect_uri=https%3A%2F%2Fexample.com",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&redirect_uri=https%3A%2F%2Fproject.firebaseapp.com%2F__%2Fauth%2Fhandler&response_type=code",
            "https://project.firebaseapp.com/__/auth/handler?apiKey=k&appName=%5BDEFAULT%5D&authType=signInViaPopup&providerId=google.com",
            "https://abc.supabase.co/auth/v1/authorize?provider=google&redirect_to=https%3A%2F%2Fexample.com"] { assert!(is_sign_in(yes, OPENER), "{yes}"); }
        for no in ["https://ads.example/click?id=1&redirect=https%3A%2F%2Fshop.example", "about:blank", "https://example.com/?client_id=1",
            "javascript:alert(1)", "https://example.com/oauth?redirect_uri=x", "https://example.com/#client_id=1&redirect_uri=2"] { assert!(!is_sign_in(no, OPENER), "{no}"); }
    }
    // 2026-12-12 audit: the sign-in shape on an advertiser's own host, or a real provider sending its answer to another site, needs consent.
    #[test] fn a_sign_in_shape_alone_does_not_skip_popup_consent() {
        crate::cname::use_test_engine();
        for no in ["https://ads.example/x?client_id=1&redirect_uri=1",
            "https://ads.example/landing?client_id=1&response_type=code",
            "https://ads.example/__/auth/handler",
            "https://ads.example/auth/v1/authorize?provider=google",
            "https://accounts.google.com.ads.example/o/oauth2/auth?client_id=1&redirect_uri=https%3A%2F%2Fexample.com",
            "https://auth0.com.ads.example/authorize?client_id=x&response_type=code",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&prompt=none&redirect_uri=https%3A%2F%2Fads.example%2Flanding",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&redirect_uri=storagerelay%3A%2F%2Fhttps%2Fads.example",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&redirect_uri=https%3A%2F%2Fexample.com&redirect_uri=https%3A%2F%2Fads.example",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&redirect_uri=%ZZ",
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id=x&response_type=code&prompt=none",
            "https://ads.web.app/?client_id=1&response_type=code",
            "https://accounts.google.com/o/oauth2/auth?client_id=1&prompt=none&redirect_uri=https%3A%2F%2Fads.web.app%2Flanding",
            "https://ads.supabase.co/functions/v1/x?client_id=1&redirect_uri=https%3A%2F%2Fexample.com"] {
            assert!(sign_in_shape(no), "{no}");
            assert!(!is_sign_in(no, OPENER), "{no}");
        }
    }
}
