// Website dark mode as in the WPF shell (ADR 0031, Experimental/WebViewDarkMode.cs): Chromium's own auto-dark renderer through
// Emulation.setAutoDarkModeOverride per controller, plus the profile's preferred colour scheme so sites with a native dark
// theme use it. No script is injected; an empty override restores the page's own rendering. Site exceptions affect only the
// override (as WPF's WebsiteDarkeningFor); the colour scheme follows the evaluated mode. Modes and the local-clock schedule
// follow WPF ThemeSchedule.IsDark: re-evaluated each minute while scheduled, and after a Windows theme, clock or resume change.
// Sites that are dark by their own design (Twitch, or any site honouring the dark colour scheme) keep their own look: after
// each page loads, and twice again within 6 seconds for apps that theme themselves with script, a read-only look at the page's own
// background colours (styles are unaffected by the renderer's darkening) turns darkening off for that document.
// A point with nothing painted shows the canvas (white unless the page or its scheme says otherwise) and counts as such.
use crate::{app, permissions, preferences::Values, webview::{self, call, handler, wide, Event, Guid, Obj}};
use std::{ptr::null_mut, time::{Duration, Instant}};
const CORE13: Guid = Guid(0xf75f09a8, 0x667e, 0x4983, [0x88, 0xd6, 0xc8, 0x77, 0x3f, 0x31, 0x5e, 0x84]);
pub const TIMER: usize = 6;
pub const PROBE_TIMER: usize = 8;
// The page's own background at the top, centre and lower area (first opaque layer under each point, else the canvas):
// dark when most of the four samples are dark; on a light canvas (a large black feature block on a white page) only when all are.
const PROBE: &str = r#"(()=>{const lum=c=>{const m=/rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?/.exec(c||'');if(!m||(m[4]!==undefined&&+m[4]<0.5))return null;const f=v=>{v/=255;return v<=0.03928?v/12.92:Math.pow((v+0.055)/1.055,2.4)};return 0.2126*f(+m[1])+0.7152*f(+m[2])+0.0722*f(+m[3])};
const at=(x,y)=>{for(const e of document.elementsFromPoint(x,y)){const l=lum(getComputedStyle(e).backgroundColor);if(l!==null)return l}return null};
const w=innerWidth,h=innerHeight;
const scheme=getComputedStyle(document.documentElement).colorScheme+' '+((document.querySelector('meta[name="color-scheme"]')||{}).content||'');
const own=e=>e?lum(getComputedStyle(e).backgroundColor):null;const canvas=own(document.documentElement)??own(document.body)??(/\bdark\b/.test(scheme)?0:1);
const s=[at(w/2,Math.min(60,h/4)),at(w/2,h/2),at(w/4,h*0.75),at(w*0.75,h*0.75)].map(v=>v??canvas);
const dim=s.filter(v=>v<0.2).length;if(dim*2<=s.length)return'light';return canvas<0.2?'dark':dim===s.length?'dark-blocks':'light'})()"#;
// Chromium's darkening breaks blended pictures and mask icons on a page it darkens (ADR 0096).
const REPAIR: &str = concat!(include_str!("../assets/native-dark-repair.js"), "(false)");
const UNREPAIR: &str = concat!(include_str!("../assets/native-dark-repair.js"), "(true)");
static mut NOW: bool = false;
// Fixture overrides (`--test-open-file` only): a local clock in minutes and the Windows app theme.
pub static mut TEST_CLOCK: Option<u16> = None;
pub static mut TEST_SYSTEM: Option<bool> = None;
#[repr(C)] struct SystemTime { year: u16, month: u16, weekday: u16, day: u16, hour: u16, minute: u16, second: u16, ms: u16 }
#[link(name = "kernel32")] unsafe extern "system" { fn GetLocalTime(t: *mut SystemTime); }
#[link(name = "advapi32")] unsafe extern "system" { fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u32, size: *mut u32) -> i32; }
#[link(name = "user32")] unsafe extern "system" { fn KillTimer(h: Obj, id: usize) -> i32; }

pub fn within(now: u16, start: u16, end: u16) -> bool { if start < end { now >= start && now < end } else { start > end && (now >= start || now < end) } }
pub fn is_dark(value: &Values, now: u16, system_dark: bool) -> bool {
    match value.website_mode { 1 | 4 => false, 2 => true, 3 if value.dark_from != value.light_from => within(now, value.dark_from, value.light_from), _ => system_dark }
}
// The override for one tab: darkening is wanted and the page is not already dark by itself.
fn wanted_for(value: &Values, dark: bool, url: &str, native_dark: bool) -> bool { !native_dark && wanted(value, dark, url) }
pub fn wanted(value: &Values, dark: bool, url: &str) -> bool {
    dark && !permissions::origin(url).is_some_and(|o| value.dark_exceptions.iter().any(|e| *e == o))
}
// The evaluated darkness, as WPF ThemeService.WebsiteIsDark.
pub fn now() -> bool { unsafe { NOW } }
unsafe fn system_dark() -> bool {
    unsafe {
        if let Some(d) = TEST_SYSTEM { return d; }
        let (mut data, mut size) = (1u32, 4u32);
        // AppsUseLightTheme: 0 is dark. Missing or unreadable means light, as Windows' own default.
        RegGetValueW(-2147483647, wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(), wide("AppsUseLightTheme").as_ptr(), 0x10, null_mut(), &mut data, &mut size) == 0 && data == 0
    }
}
unsafe fn clock() -> (u16, u32) {
    unsafe {
        if let Some(m) = TEST_CLOCK { return (m, 60_000); }
        let mut t = SystemTime { year: 0, month: 0, weekday: 0, day: 0, hour: 0, minute: 0, second: 0, ms: 0 }; GetLocalTime(&mut t);
        (t.hour * 60 + t.minute, 60_000 - t.second as u32 * 1000 - t.ms as u32 + 30)
    }
}
// Evaluates the saved mode now and keeps the minute timer only while scheduled; true when darkness changed.
unsafe fn evaluate() -> bool {
    unsafe {
        let a = app();
        let (minutes, next) = clock();
        let dark = is_dark(&a.settings.value, minutes, system_dark());
        if a.settings.value.website_mode == 3 { crate::SetTimer(a.main, TIMER, next, null_mut()); } else { KillTimer(a.main, TIMER); }
        let changed = NOW != dark; NOW = dark; changed
    }
}
unsafe fn run(core: Obj, script: &str) { unsafe { call!(core, 29, fn(*const u16, *mut webview::Handler), wide(script).as_ptr(), null_mut()); } } // ExecuteScript
unsafe fn set_override(core: Obj, enabled: bool) {
    unsafe {
        let h = handler(Event::DevTools, 0);
        let params = if enabled { "{\"enabled\":true}" } else { "{}" };
        call!(core, 36, fn(*const u16, *const u16, *mut webview::Handler), wide("Emulation.setAutoDarkModeOverride").as_ptr(), wide(params).as_ptr(), h); // CallDevToolsProtocolMethod
        webview::release(h as Obj);
    }
}
// Follow website: Auto; otherwise the evaluated darkness (WPF ApplyProfilePreferences).
pub fn scheme() -> i32 { if app().settings.value.website_mode == 4 { 0 } else if now() { 2 } else { 1 } }
unsafe fn set_scheme(core: Obj) {
    unsafe {
        if let Some(c13) = webview::query_interface(core, &CORE13) {
            let mut profile: Obj = null_mut();
            if call!(c13, 105, fn(*mut Obj), &mut profile) >= 0 && !profile.is_null() {
                call!(profile, 9, fn(i32), scheme()); // put_PreferredColorScheme: Auto / Light / Dark
                webview::release(profile);
            }
            webview::release(c13);
        }
    }
}
// Brings one tab in line with the saved choice for the address it is showing or about to show; skips unchanged tabs.
pub unsafe fn sync(index: usize, url: &str) {
    unsafe {
        let a = app();
        let Some(tab) = a.tabs.get_mut(index) else { return };
        if tab.core.is_null() { return; }
        let want = wanted_for(&a.settings.value, now(), url, tab.native_dark);
        let was = tab.dark;
        if was != Some(want) { set_override(tab.core, want); tab.dark = Some(want); }
        // Turned off on a page already shown: take the repairs out again. Turned back on: look at it afresh.
        if was == Some(true) && !want { run(tab.core, UNREPAIR); }
        let again = was == Some(false) && want && !tab.loading;
        crate::page_background_for(index, url);
        if again { probe(index); }
    }
}
// After the mode, schedule or exception list changed: re-evaluate, then colour scheme and every tab.
pub unsafe fn refresh_all() {
    unsafe {
        evaluate();
        let a = app();
        if let Some(core) = a.tabs.iter().map(|t| t.core).find(|c| !c.is_null()) { set_scheme(core); }
        for i in 0..a.tabs.len() { let url = if a.tabs[i].top.is_empty() { a.tabs[i].url.clone() } else { a.tabs[i].top.clone() }; sync(i, &url); }
        crate::InvalidateRect(a.main, std::ptr::null(), 0); // The sun/moon button
    }
}
// The minute timer, a Windows theme change, a clock/time-zone change or resume: apply only when darkness changed.
pub unsafe fn recheck() { unsafe { if evaluate() { refresh_all(); } } }
// A new controller: scheme for its profile, then its override.
pub unsafe fn attach(index: usize) {
    unsafe {
        let a = app();
        let Some(tab) = a.tabs.get(index) else { return };
        if tab.core.is_null() { return; }
        set_scheme(tab.core);
        let url = tab.top.clone(); sync(index, &url);
    }
}
// Looks at a darkened tab's page (read-only script); a dark answer keeps that document in its own colours.
pub unsafe fn probe(index: usize) { unsafe { look(index, Event::DarkProbe) } }
unsafe fn look(index: usize, event: Event) {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get(index) else { return };
        if t.core.is_null() || t.native_dark || t.dark != Some(true) { return; }
        let h = handler(event, t.id);
        call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide(PROBE).as_ptr(), h); // ExecuteScript
        webview::release(h as Obj);
    }
}
// Apps that apply their theme from script after loading get two more looks: shortly after, and once more for a slow page or PC.
const SECOND_LOOK: Duration = Duration::from_millis(1500);
const LAST_LOOK: Duration = Duration::from_millis(4500);
pub unsafe fn probe_later(index: usize) { unsafe { if let Some(t) = app().tabs.get_mut(index) && t.dark == Some(true) && !t.native_dark { t.probe_next = Some((Instant::now() + SECOND_LOOK, false)); schedule(); } } }
// One timer for all tabs, set to the earliest look that is due.
unsafe fn schedule() {
    unsafe {
        match app().tabs.iter().filter_map(|t| t.probe_next).map(|n| n.0).min() {
            Some(at) => { crate::SetTimer(app().main, PROBE_TIMER, at.saturating_duration_since(Instant::now()).as_millis() as u32 + 10, null_mut()); }
            None => { KillTimer(app().main, PROBE_TIMER); }
        }
    }
}
// The look after the one that is due, or None after the last.
fn following(now: Instant, last: bool) -> Option<(Instant, bool)> { (!last).then(|| (now + LAST_LOOK, true)) }
pub unsafe fn probe_due() {
    unsafe {
        let now = Instant::now();
        for i in 0..app().tabs.len() {
            let Some((_, last)) = app().tabs[i].probe_next.filter(|n| n.0 <= now) else { continue };
            app().tabs[i].probe_next = following(now, last);
            look(i, if last { Event::DarkLastLook } else { Event::DarkProbe });
        }
        schedule();
    }
}
pub unsafe fn probed(tab: u64, hr: i32, result: Obj, repair: bool) {
    unsafe {
        if hr < 0 || result.is_null() { return; }
        let p = result as *const u16; let mut n = 0; while n < 16 && *p.add(n) != 0 { n += 1; }
        let answer = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let Some(i) = crate::tab_index(tab) else { return };
        if app().tabs[i].native_dark { return; }
        // A light page that is being darkened gets the repairs; the second look catches content added by script.
        if answer == "\"light\"" { if repair && app().tabs[i].dark == Some(true) && !app().tabs[i].core.is_null() { run(app().tabs[i].core, REPAIR); } return; }
        if answer != "\"dark\"" && answer != "\"dark-blocks\"" { return; }
        app().tabs[i].native_dark = true;
        app().tabs[i].light_canvas = answer == "\"dark-blocks\""; // Dark blocks over an unpainted (white) canvas
        let url = app().tabs[i].top.clone(); sync(i, &url);
    }
}
// The page view's default background as RRGGBB, for the state file (get_DefaultBackgroundColor).
unsafe fn backdrop(controller: Obj) -> u32 {
    unsafe {
        let mut color = 0u32;
        if !controller.is_null() && let Some(c2) = webview::query_interface(controller, &webview::IID_CONTROLLER2) { call!(c2, 26, fn(*mut u32), &mut color); webview::release(c2); }
        ((color >> 8 & 0xFF) << 16) | ((color >> 16 & 0xFF) << 8) | (color >> 24)
    }
}
pub fn snapshot() -> String {
    let a = app(); let v = &a.settings.value;
    let mut s = format!("mode={};dark={};scheme={};darkening={};from={};to={};system={}\n", crate::preferences::WEBSITE_MODES[v.website_mode], now(), scheme(), v.darkening(), crate::preferences::format_time(v.dark_from), crate::preferences::format_time(v.light_from), unsafe { system_dark() });
    for (i, t) in a.tabs.iter().enumerate() { s.push_str(&format!("tab={i};override={};native={};backdrop={:06X}\n", t.dark.map_or("-".into(), |d| d.to_string()), t.native_dark, unsafe { backdrop(t.controller) })); }
    s
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn a_page_gets_a_second_and_a_last_look_and_no_more() {
        let t = Instant::now(); let last = following(t, false).unwrap();
        assert_eq!(last, (t + LAST_LOOK, true)); assert_eq!(following(last.0, last.1), None);
    }
    #[test] fn exceptions_only_turn_darkening_off_for_their_exact_origin() {
        let mut v = Values::default();
        assert!(!wanted(&v, false, "https://bright.test/page"));
        v.set_dark_exception("https://bright.test", true).unwrap();
        assert!(!wanted(&v, true, "https://bright.test/page") && wanted(&v, true, "https://other.test/") && wanted(&v, true, "https://bright.test:8443/"));
        assert!(wanted(&v, true, "about:blank"));
        assert!(wanted_for(&v, true, "https://other.test/", false) && !wanted_for(&v, true, "https://other.test/", true)); // A natively dark page keeps its look
    }
    #[test] fn modes_follow_wpf_theme_schedule() {
        let mut v = Values::default();
        assert!(is_dark(&v, 600, true) && !is_dark(&v, 600, false)); // System
        v.website_mode = 1; assert!(!is_dark(&v, 600, true));
        v.website_mode = 2; assert!(is_dark(&v, 600, false));
        v.website_mode = 4; assert!(!is_dark(&v, 600, true));
        v.website_mode = 3; // 20:00 -> 07:00 overnight
        for (m, d) in [(1199, false), (1200, true), (1439, true), (0, true), (419, true), (420, false), (720, false)] { assert_eq!(is_dark(&v, m, false), d, "{m}"); }
        v.dark_from = 9 * 60; v.light_from = 17 * 60; // daytime span
        for (m, d) in [(539, false), (540, true), (1019, true), (1020, false)] { assert_eq!(is_dark(&v, m, true), d, "{m}"); }
        v.light_from = v.dark_from; assert!(is_dark(&v, 0, true) && !is_dark(&v, 0, false)); // equal times fall back to Windows
    }
}
