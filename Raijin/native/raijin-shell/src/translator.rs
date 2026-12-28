// On-device page translation (WPF MainWindow.Translation), second half: a hidden engine page runs Mozilla's Bergamot
// engine (bergamot-translator.js, MPL-2.0, vendored by the WPF shell) on the verified files in <data>\Translations. It
// is reachable only at https://raijin-translate.local/ (a virtual host mapped to that folder), cannot navigate
// elsewhere or open windows, and is the only page allowed to message Raijin. Page text goes from the tab to that page
// and back, never off the PC. Visible text nodes are collected (code, forms and translate="no" skipped, bounded),
// translated in batches and written back; Show original restores them. The engine stops after 90 idle seconds (a warm re-translate is fast; the engine holds ~275 MB while loaded).
use crate::{app, call, handler, json, translation, translation_models::Store, webview::{self, wide, Event, Obj, Rect}};
use std::ptr::{null, null_mut};

const HOST: &str = "raijin-translate.local";
pub const LANGUAGES: [&str; 60] = ["af", "ar", "az", "be", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "en", "es", "et", "eu", "fa", "fi", "fr", "gl", "gu", "he", "hi", "hr", "hu", "id", "is", "it", "ja", "kn", "ko", "lt", "lv", "ml", "mr", "ms", "mt", "nb", "nl", "nn", "pl", "pt", "ro", "ru", "sk", "sl", "sq", "sr", "sv", "ta", "te", "th", "tl", "tr", "ug", "uk", "ur", "vi", "zh-Hans", "zh-Hant"];
// WPF TranslationCollectScript, plus: text near the viewport is translated first.
const COLLECT: &str = r#"(()=>{window.__raijinTranslation?.restore();
const skip=/^(SCRIPT|STYLE|NOSCRIPT|CODE|PRE|TEXTAREA|SELECT|OPTION|SVG|MATH|KBD|SAMP|VAR|IFRAME|CANVAS|TEMPLATE|INPUT)$/;
const recs=[],texts=[];let work=[],chars=0;
const split=t=>{const o=[];while(t.length>2000){const h=t.slice(0,2000);let c=0;for(const m of h.matchAll(/[.!?\u2026]\s+|[\u3002\uff01\uff1f]/g))c=m.index+m[0].length;if(c<500)c=h.lastIndexOf(' ')+1;if(c<500)c=/[\ud800-\udbff]$/.test(h)?1999:2000;o.push(t.slice(0,c));t=t.slice(c);}o.push(t);return o;};
const walker=document.createTreeWalker(document.body||document.documentElement,NodeFilter.SHOW_TEXT,{acceptNode(n){const p=n.parentElement;if(!p||p.closest('[translate="no"],.notranslate,[contenteditable="true"],[contenteditable=""]'))return NodeFilter.FILTER_REJECT;for(let e=p;e;e=e.parentElement)if(skip.test(e.tagName))return NodeFilter.FILTER_REJECT;return /\p{L}/u.test(n.nodeValue)?NodeFilter.FILTER_ACCEPT:NodeFilter.FILTER_REJECT;}});
// A text longer than one request (2,000 characters) is translated in parts and put together again.
for(let n;(n=walker.nextNode())&&work.length<6000&&chars<400000;){const r={n,orig:n.nodeValue,now:n.nodeValue,parts:split(n.nodeValue)};recs.push(r);r.parts.forEach((p,i)=>{const m=/^(\s*)([\s\S]*?)(\s*)$/.exec(p);if(m[2]){work.push({r,i,lead:m[1],text:m[2],trail:m[3]});chars+=m[2].length;}});}
{const h=innerHeight*1.5;for(const w of work){const b=w.r.n.parentElement.getBoundingClientRect();w.far=b.bottom>=0&&b.top<=h?0:1;}work=work.map((w,i)=>[w,i]).sort((a,b)=>a[0].far-b[0].far||a[1]-b[1]).map(x=>x[0]);for(const w of work)texts.push(w.text);}
window.__raijinTranslation={apply(start,out){for(let i=0;i<out.length;i++){const w=work[start+i];if(!w||!out[i])continue;const r=w.r;if(!r.n.isConnected||r.n.nodeValue!==r.now)continue;r.parts[w.i]=w.lead+out[i]+w.trail;r.n.nodeValue=r.now=r.parts.join('');}},
restore(){for(const r of recs)if(r.now!==r.orig&&r.n.isConnected&&r.n.nodeValue===r.now)r.n.nodeValue=r.orig;delete window.__raijinTranslation;}};
return JSON.stringify({lang:(document.documentElement.lang||'').slice(0,20),texts});})()"#;

#[link(name = "kernel32")]
unsafe extern "system" { fn GetLocaleInfoEx(name: *const u16, kind: u32, out: *mut u16, n: i32) -> i32; fn GetUserDefaultLocaleName(out: *mut u16, n: i32) -> i32; }
#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
    fn GetWindowRect(h: Obj, rect: *mut Rect) -> i32;
}

pub fn language_name(code: &str) -> String {
    unsafe { let mut b = [0u16; 128]; let n = GetLocaleInfoEx(wide(code).as_ptr(), 0x2, b.as_mut_ptr(), 128); if n > 1 { String::from_utf16_lossy(&b[..n as usize - 1]) } else { code.into() } } // LOCALE_SLOCALIZEDDISPLAYNAME
}
// WPF TranslationLanguage: a page or Windows language tag to a supported code.
pub fn language_of(tag: &str) -> Option<&'static str> {
    let lower = tag.trim().to_lowercase(); if lower.is_empty() { return None; }
    if lower.starts_with("zh") { return Some(if lower.contains("tw") || lower.contains("hk") || lower.contains("hant") { "zh-Hant" } else { "zh-Hans" }); }
    let primary = lower.split(['-', '_']).next().unwrap_or(""); let primary = if primary == "no" { "nb" } else { primary };
    LANGUAGES.iter().find(|l| **l == primary).copied()
}
fn windows_language() -> &'static str { unsafe { let mut b = [0u16; 85]; let n = GetUserDefaultLocaleName(b.as_mut_ptr(), 85); language_of(&String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize])).unwrap_or("en") } }

struct Engine { controller: Obj, core: Obj, ready: bool }
#[derive(Clone, Copy, PartialEq, Debug)] enum Stage { Preparing, Starting, Loading, Collecting, Translating }
struct Job { tab: u64, epoch: u64, from: String, to: String, stage: Stage, texts: Vec<String>, next: usize, count: usize, call: u32, consented: bool }
static mut ENGINE: Option<Engine> = None; static mut JOB: Option<Job> = None; static mut CALL: u32 = 0;
pub static mut STATUS: String = String::new();
fn engine() -> Option<&'static mut Engine> { unsafe { (*(&raw mut ENGINE)).as_mut() } }
fn job() -> Option<&'static mut Job> { unsafe { (*(&raw mut JOB)).as_mut() } }
pub fn busy() -> bool { job().is_some() }
fn status(s: impl Into<String>) { unsafe { STATUS = s.into(); } }
fn label(from: &str, to: &str) -> String { format!("{} \u{2192} {}", language_name(from), language_name(to)) }
fn end(message: impl Into<String>) { unsafe { *(&raw mut JOB) = None; } status(message); idle_timer(); }
fn idle_timer() { unsafe { crate::SetTimer(app().main, 5, 90_000, null_mut()); } } // Give the engine's memory back after 90 quiet seconds.
pub unsafe fn idle() { unsafe { crate::KillTimer(app().main, 5); if !busy() { stop_engine(); } } }
pub fn engine_running() -> bool { engine().is_some() }

// Starts translating the active tab. `consented`: the person agreed to any download (asked by the dialog).
pub unsafe fn start(from: &str, to: &str, consented: bool) {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get(a.active) else { return };
        if busy() || t.core.is_null() || t.internal || t.loading || !crate::valid_document(&t.url) { status("Open a loaded web page to translate it."); return; }
        if from == to || !LANGUAGES.contains(&from) || !LANGUAGES.contains(&to) { status("Choose two different languages."); return; }
        *(&raw mut JOB) = Some(Job { tab: t.id, epoch: t.epoch, from: from.into(), to: to.into(), stage: Stage::Preparing, texts: Vec::new(), next: 0, count: 0, call: 0, consented });
        status(format!("Preparing {}\u{2026}", label(from, to)));
        let main = a.main as usize;
        translation::prepare(a.data.clone(), from.into(), to.into(), consented, move || { crate::PostMessageW(main as crate::Hwnd, 0x8009, 0, 0); });
    }
}
pub fn stop() { if busy() { end("Translation stopped."); } }
pub unsafe fn show_original() {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(a.active) else { return };
        if !t.core.is_null() { call!(t.core, 29, fn(*const u16, Obj), wide("window.__raijinTranslation?.restore()").as_ptr(), null_mut()); }
        if job().is_some_and(|j| j.tab == t.id) { end("Showing the original page."); } else { status("Showing the original page."); }
    }
}
// The job's tab must still show the page it started on.
fn job_tab() -> Option<usize> { let j = job()?; let i = crate::tab_index(j.tab)?; (app().tabs[i].epoch == j.epoch && !app().tabs[i].core.is_null()).then_some(i) }

// Files are ready (or failed): called on the UI thread after the worker posts 0x8009.
pub unsafe fn prepared() {
    unsafe {
        let Some(j) = job() else { return };
        if j.stage != Stage::Preparing { return; }
        if !matches!(translation::status(), translation::Status::Working(_)) && !translation::is_for(&j.from, &j.to) { // a direction stopped earlier finished: now this one
            let main = app().main as usize;
            translation::prepare(app().data.clone(), j.from.clone(), j.to.clone(), j.consented, move || { crate::PostMessageW(main as crate::Hwnd, 0x8009, 0, 0); });
            return;
        }
        match translation::status() {
            translation::Status::Ready { .. } => { if job_tab().is_none() { end("The page changed; translation stopped."); return; } j.stage = Stage::Starting; status("Starting the translation engine\u{2026}"); ensure_engine(); }
            translation::Status::Failed(e) => end(e),
            translation::Status::Working(s) => status(s),
            translation::Status::Idle => {}
        }
    }
}
pub fn progress() { if job().is_some_and(|j| j.stage == Stage::Preparing) && let translation::Status::Working(s) = translation::status() { status(s); } }

unsafe fn ensure_engine() {
    unsafe {
        if engine().is_some_and(|e| e.ready) { load(); return; }
        if engine().is_some() { return; } // Starting; the ready message continues.
        let a = app(); let store = Store::new(&a.data);
        if std::fs::create_dir_all(&store.folder).is_err() { end("The translation folder could not be prepared."); return; }
        // Engine scripts from the package (owned test fixtures may supply stand-ins in test mode only).
        let assets = match if cfg!(feature = "fault-injection") { std::env::var("RAIJIN_TEST_TRANSLATION_ASSETS").ok() } else { None } { Some(d) if a.test_open_file && crate::net::loopback_tests() => std::path::PathBuf::from(d), _ => std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("Assets").join("Translation"))).unwrap_or_default() };
        for name in ["bergamot-translator.js", "raijin-translate.js"] {
            if std::fs::copy(assets.join(name), store.folder.join(name)).is_err() { end("The translation engine files are missing. Repair Raijin."); return; }
        }
        let _ = std::fs::write(store.folder.join("engine.html"), "<!doctype html><meta charset=\"utf-8\"><title>Raijin translation engine</title><script src=\"bergamot-translator.js\"></script><script src=\"raijin-translate.js\"></script>");
        *(&raw mut ENGINE) = Some(Engine { controller: null_mut(), core: null_mut(), ready: false });
        if !crate::profiles::create_for(a.env, a.main, 0, a.preferences, Event::TranslatorController) { stop_engine(); end("The translation engine could not start."); }
    }
}
pub unsafe fn controller(hr: i32, controller: Obj) {
    unsafe {
        let Some(e) = engine() else { if !controller.is_null() { call!(controller, 24, fn()); } return };
        if hr < 0 || controller.is_null() { stop_engine(); end("The translation engine could not start."); return; }
        webview::add_ref(controller); let mut core: Obj = null_mut(); call!(controller, 25, fn(*mut Obj), &mut core);
        e.controller = controller; e.core = core;
        call!(controller, 4, fn(i32), 0); call!(controller, 6, fn(Rect), Rect { left: 0, top: 0, right: 1, bottom: 1 }); // Hidden
        let mut settings: Obj = null_mut(); call!(core, 3, fn(*mut Obj), &mut settings);
        if !settings.is_null() { call!(settings, 6, fn(i32), 1); call!(settings, 8, fn(i32), 0); call!(settings, 12, fn(i32), 0); call!(settings, 14, fn(i32), 0); webview::release(settings); } // web messages on; dialogs, devtools, menus off
        let mut ok = false;
        if let Some(c3) = webview::query_interface(core, &webview::IID_ICOREWEBVIEW2_3) {
            ok = call!(c3, 71, fn(*const u16, *const u16, i32), wide(HOST).as_ptr(), wide(&Store::new(&app().data).folder.to_string_lossy()).as_ptr(), 0) >= 0; // DENY cross-origin access
            webview::release(c3);
        }
        let mut token = 0i64;
        for (slot, ev) in [(7, Event::TranslatorNavigation), (44, Event::TranslatorNewWindow), (34, Event::TranslatorMessage), (25, Event::TranslatorProcessFailed)] { let h = handler(ev, 0); ok &= call!(core, slot, fn(*mut webview::Handler, *mut i64), h, &mut token) >= 0; webview::release(h as Obj); }
        if !ok { stop_engine(); end("The translation engine could not start."); return; }
        call!(core, 5, fn(*const u16), wide(&format!("https://{HOST}/engine.html")).as_ptr());
    }
}
pub unsafe fn navigation(args: Obj) {
    unsafe { let mut u: *mut u16 = null_mut(); call!(args, 3, fn(*mut *mut u16), &mut u); let url = webview::take_string(u); if !url.starts_with(&format!("https://{HOST}/")) { call!(args, 8, fn(i32), 1); } }
}
pub unsafe fn new_window(args: Obj) { unsafe { call!(args, 6, fn(i32), 1); } } // Handled: no window
pub unsafe fn message(args: Obj) {
    unsafe {
        let Some(e) = engine() else { return };
        let mut src: *mut u16 = null_mut(); call!(args, 3, fn(*mut *mut u16), &mut src);
        if !webview::take_string(src).starts_with(&format!("https://{HOST}/")) { return; } // Only the engine page
        let mut m: *mut u16 = null_mut(); call!(args, 4, fn(*mut *mut u16), &mut m);
        let Some(v) = json::parse(&webview::take_string(m)) else { return };
        if v.get("ready").is_some() { e.ready = true; if job().is_some_and(|j| j.stage == Stage::Starting) { load(); } return; }
        let Some(j) = job() else { return };
        if v.get("id").and_then(|i| i.num()) != Some(j.call as f64) { return; }
        if v.get("ok").and_then(|o| o.bool()) != Some(true) { let err = v.get("error").and_then(|x| x.str()).unwrap_or("Translation failed.").chars().take(300).collect::<String>(); end(err); return; }
        match j.stage {
            Stage::Loading => collect(),
            Stage::Translating => {
                let Some(i) = job_tab() else { end("The page changed; translation stopped."); return };
                let out: Vec<String> = v.get("texts").and_then(|t| t.arr()).map(|a| a.iter().map(|x| x.str().unwrap_or("").to_string()).collect()).unwrap_or_default();
                let script = format!("window.__raijinTranslation?.apply({},{})", j.next, json::array(&out));
                call!(app().tabs[i].core, 29, fn(*const u16, Obj), wide(&script).as_ptr(), null_mut());
                j.next += j.count;
                if j.next >= j.texts.len() { let l = label(&j.from, &j.to); let _ = l; end(format!("Translated from {} to {} on this PC.", language_name(&j.from), language_name(&j.to))); } else { status(format!("Translating {}\u{2026} {}%", label(&j.from, &j.to), j.next * 100 / j.texts.len())); batch(); }
            }
            _ => {}
        }
    }
}
unsafe fn engine_call(function: &str, argument: &str) {
    unsafe {
        let (Some(e), Some(j)) = (engine(), job()) else { return };
        CALL += 1; j.call = CALL;
        call!(e.core, 29, fn(*const u16, Obj), wide(&format!("window.{function}({},{argument})", j.call)).as_ptr(), null_mut());
    }
}
unsafe fn load() {
    unsafe {
        let Some(j) = job() else { return };
        let translation::Status::Ready { pairs, engine: file, .. } = translation::status() else { end("Translation files are not ready."); return };
        let store = Store::new(&app().data); let name = |f: &crate::translation_models::File| store.local_path(f).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let key = pairs.iter().map(|p| format!("{}>{}@{}", p.from, p.to, p.version)).collect::<Vec<_>>().join("|");
        let pairs_json = pairs.iter().map(|p| format!("{{\"from\":{},\"to\":{},\"files\":{{{}}}}}", json::quote(&p.from), json::quote(&p.to),
            p.files.iter().map(|f| format!("{}:{{\"path\":{},\"name\":{}}}", json::quote(&f.kind), json::quote(&name(f)), json::quote(&f.name))).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(",");
        j.stage = Stage::Loading;
        engine_call("raijinLoad", &format!("{{\"engine\":{},\"key\":{},\"pairs\":[{pairs_json}]}}", json::quote(&name(&file)), json::quote(&key)));
    }
}
unsafe fn collect() {
    unsafe {
        let Some(i) = job_tab() else { end("The page changed; translation stopped."); return };
        if let Some(j) = job() { j.stage = Stage::Collecting; }
        let h = handler(Event::TranslateCollect, app().tabs[i].id); call!(app().tabs[i].core, 29, fn(*const u16, *mut webview::Handler), wide(COLLECT).as_ptr(), h); webview::release(h as Obj);
    }
}
pub unsafe fn collected(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let Some(j) = job() else { return };
        if j.stage != Stage::Collecting || j.tab != tab { return; }
        if job_tab().is_none() { end("The page changed; translation stopped."); return; }
        let text = if hr >= 0 && !result.is_null() { let p = result as *const u16; let mut n = 0; while *p.add(n) != 0 && n <= 2 * json::MAX_BYTES { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } else { String::new() };
        // The script returns a JSON string that holds the collected JSON.
        let inner = json::parse_limited(&text, 2 * json::MAX_BYTES, 10).and_then(|v| v.str().map(str::to_string)).and_then(|s| json::parse_limited(&s, 2 * json::MAX_BYTES, 20_000));
        let texts: Vec<String> = inner.as_ref().and_then(|v| v.get("texts")).and_then(|t| t.arr()).map(|a| a.iter().map(|x| x.str().unwrap_or("").to_string()).collect()).unwrap_or_default();
        if texts.is_empty() { end("No text to translate on this page."); return; }
        j.texts = texts; j.next = 0; j.stage = Stage::Translating;
        status(format!("Translating {}\u{2026} 0%", label(&j.from, &j.to)));
        batch();
    }
}
// Up to 40 texts or 3,000 characters per call, as WPF.
unsafe fn batch() {
    unsafe {
        let Some(j) = job() else { return };
        let (mut count, mut chars) = (0, 0);
        while j.next + count < j.texts.len() && count < 40 && (count == 0 || chars + j.texts[j.next + count].chars().count() <= 3000) { chars += j.texts[j.next + count].chars().count(); count += 1; }
        j.count = count;
        let arg = json::array(&j.texts[j.next..j.next + count]);
        engine_call("raijinTranslate", &arg);
    }
}
// The engine's hidden page crashed (its memory ran out, for example): it will never answer, so the job ends and the next one starts a fresh engine.
pub unsafe fn process_failed(args: Obj) { unsafe { if let Some(crate::process_failure::Failure::Page(crate::process_failure::PageFailure::Renderer)) = crate::process_failure::read(args) { crate::PostMessageW(app().main, 0x8042, 0, 0); } } }
pub unsafe fn crashed() { unsafe { stop_engine(); if job().is_some_and(|j| j.stage != Stage::Preparing) { end("The translation engine stopped unexpectedly. Try again."); } } }
pub unsafe fn stop_engine() {
    unsafe {
        if let Some(e) = (*(&raw mut ENGINE)).take() { if !e.controller.is_null() { call!(e.controller, 24, fn()); } webview::release(e.core); webview::release(e.controller); }
    }
}

// --- Translate dialog (WPF toolbar panel) ---------------------------------------------------------------------------
static mut DIALOG: Obj = null_mut(); static mut BRUSH: Obj = null_mut();
pub fn dialog_open() -> bool { unsafe { !DIALOG.is_null() } }
fn sorted() -> Vec<(&'static str, String)> { let mut v: Vec<(&str, String)> = LANGUAGES.iter().map(|c| (*c, language_name(c))).collect(); v.sort_by_key(|(_, n)| n.to_lowercase()); v }
pub unsafe fn show() {
    unsafe {
        if dialog_open() || crate::palette::open() || crate::kumo::editing() || crate::privacydata::open() || crate::media::open() { return; }
        let template = template();
        crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Toolbar);
        DIALOG = null_mut(); if !BRUSH.is_null() { crate::DeleteObject(BRUSH); BRUSH = null_mut(); }
    }
}
unsafe fn pick(dialog: Obj, id: i32) -> Option<&'static str> { unsafe { let i = crate::SendMessageW(GetDlgItem(dialog, id), 0x0147, 0, 0); sorted().get(i.max(0) as usize).filter(|_| i >= 0).map(|x| x.0) } } // CB_GETCURSEL
unsafe fn select(dialog: Obj, id: i32, code: &str) { unsafe { if let Some(i) = sorted().iter().position(|x| x.0 == code) { crate::SendMessageW(GetDlgItem(dialog, id), 0x014E, i, 0); } } } // CB_SETCURSEL
// Space used by downloaded languages, cached: re-read only on open, after a translation ends and after removal.
static mut STORED: u64 = 0; static mut STORED_VALID: bool = false; static mut WAS_BUSY: bool = false;
unsafe fn refresh(dialog: Obj) {
    unsafe {
        progress();
        if WAS_BUSY && !busy() { STORED_VALID = false; } WAS_BUSY = busy();
        if !STORED_VALID && !busy() {
            let used = Store::new(&app().data).stored_bytes(); STORED = used; STORED_VALID = true;
            let mb = (used + 524_288) / 1_048_576;
            crate::SetWindowTextW(GetDlgItem(dialog, 809), wide(&if used > 0 { format!("Remove downloaded languages ({} MB)", mb.max(1)) } else { "No downloaded languages".to_string() }).as_ptr());
        }
        EnableWindow(GetDlgItem(dialog, 809), (!busy() && STORED_VALID && STORED > 0) as i32);
        // Four times a second while the dialog is open: the text is set only when it changed, so it does not repaint for nothing.
        let mut shown = [0u16; 512]; let n = crate::GetWindowTextW(GetDlgItem(dialog, 803), shown.as_mut_ptr(), 512).max(0) as usize;
        if String::from_utf16_lossy(&shown[..n]) != *(&raw const STATUS) { crate::SetWindowTextW(GetDlgItem(dialog, 803), wide(&(*(&raw const STATUS)).clone()).as_ptr()); }
        EnableWindow(GetDlgItem(dialog, 1), (!busy()) as i32); EnableWindow(GetDlgItem(dialog, 804), busy() as i32);
    }
}
// The page's declared language (document lang attribute) for tab `id`: fills the dialog's From box when it is open,
// otherwise decides whether to offer translation. The offer is passive and local: the Translate icon takes the accent
// color while the page is in a supported language other than the person's Windows language. Nothing is downloaded,
// shown over the page or sent anywhere; clicking the icon opens the dialog as usual.
static mut OFFER: (u64, u64) = (0, 0); // (tab id, tab epoch) the offer is for; epoch changes on every navigation
static mut AUTO: (u64, u64) = (0, 0); // The page load that was already translated automatically
static mut OFFER_LANG: &str = ""; // The language the offered page declares
fn offer_lang() -> &'static str { unsafe { *(&raw const OFFER_LANG) } }
// A language the person already agreed to download is translated by itself: the files are on this PC, so no network and no question.
// Once per page load (Show original is not undone), only on the tab being looked at, and only while the switch in the Translate dialog is on.
unsafe fn maybe_auto(i: usize) {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(i) else { return };
        let key = (t.id, t.epoch);
        if OFFER != key || AUTO == key || i != a.active || busy() || offer_lang().is_empty() || !auto_enabled() { return; }
        let to = windows_language();
        if Store::new(&a.data).installed(offer_lang(), to) { AUTO = key; start(offer_lang(), to, false); }
    }
}
// Called when a tab becomes the active one: a page that was offered while it was in the background is translated now.
pub unsafe fn activated(index: usize) { unsafe { maybe_auto(index); } }
// The switch in the Translate dialog (default on): a marker file in the data folder says automatic translation is off.
static mut AUTO_ON: Option<bool> = None;
fn marker() -> std::path::PathBuf { app().data.join("translation-auto-off") }
pub fn auto_enabled() -> bool { unsafe { let v = *(&raw const AUTO_ON); if v.is_none() { AUTO_ON = Some(!marker().exists()); } *(&raw const AUTO_ON) == Some(true) } }
pub fn set_auto_enabled(on: bool) { unsafe { AUTO_ON = Some(on); } let _ = if on { std::fs::remove_file(marker()) } else { std::fs::write(marker(), b"off") }; }
pub unsafe fn page_language(id: u64, hr: i32, result: Obj) {
    unsafe {
        if hr < 0 || result.is_null() { return; }
        let p = result as *const u16; let mut n = 0; while *p.add(n) != 0 && n < 64 { n += 1; }
        let code = json::parse(&String::from_utf16_lossy(std::slice::from_raw_parts(p, n))).and_then(|v| v.str().and_then(language_of));
        if !DIALOG.is_null() {
            if let Some(code) = code { select(DIALOG, 801, code); crate::SetWindowTextW(GetDlgItem(DIALOG, 806), wide("From (detected)").as_ptr()); }
            return;
        }
        let a = app();
        match (code, crate::tab_index(id)) {
            (Some(c), Some(i)) if c != windows_language() => {
                let key = (a.tabs[i].id, a.tabs[i].epoch);
                if OFFER != key { OFFER = key; crate::InvalidateRect(a.main, null(), 0); }
                OFFER_LANG = c;
                maybe_auto(i);
            }
            _ => {}
        }
    }
}
// Looks at a freshly loaded tab's declared language (one tiny script; nothing for internal pages).
pub unsafe fn offer_probe(index: usize) {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get(index) else { return };
        if t.core.is_null() || t.internal || !crate::valid_document(&t.url) { return; }
        let h = handler(Event::TranslateLang, t.id);
        call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide("(document.documentElement.lang||'').slice(0,20)").as_ptr(), h); webview::release(h as Obj);
    }
}
// True while the active tab's current page was found to be in another supported language and is not translated.
pub fn offer_active() -> bool {
    unsafe { let a = app(); a.tabs.get(a.active).is_some_and(|t| OFFER == (t.id, t.epoch)) && !busy() }
}
unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog);
                DIALOG = dialog; STORED_VALID = false; crate::theme::frame(dialog);
                let (mut client, mut window) = (crate::NONE, crate::NONE);
                if crate::GetClientRect(app().main, &mut client) != 0 && GetWindowRect(dialog, &mut window) != 0 {
                    crate::popups::place_window(dialog, crate::translate_rect(client.right),
                        window.right - window.left, window.bottom - window.top);
                }
                for id in [801, 802] { for (_, name) in sorted() { crate::SendMessageW(GetDlgItem(dialog, id), 0x0143, 0, wide(&name).as_ptr() as isize); } } // CB_ADDSTRING
                select(dialog, 802, windows_language()); select(dialog, 801, if windows_language() == "en" { "de" } else { "en" });
                if let Some(t) = app().tabs.get(app().active).filter(|t| !t.core.is_null() && !t.internal) { let h = handler(Event::TranslateLang, t.id); call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide("(document.documentElement.lang||'').slice(0,20)").as_ptr(), h); webview::release(h as Obj); }
                if !busy() { status(""); }
                crate::SendMessageW(GetDlgItem(dialog, 810), 0x00F1, auto_enabled() as usize, 0); crate::ui::style_switch(GetDlgItem(dialog, 810)); // BM_SETCHECK
                refresh(dialog); crate::SetTimer(dialog, 1, 250, null_mut()); 1
            }
            0x0113 => { refresh(dialog); 1 }
            0x0136 | 0x0138 | 0x0135 => { if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); } crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel()); BRUSH as isize }
            0x0111 => {
                match (w & 0xFFFF) as i32 {
                    1 => if let (Some(from), Some(to)) = (pick(dialog, 801), pick(dialog, 802)) {
                        // Nothing, not even Mozilla's file list, is fetched until the person agrees.
                        let local = Store::new(&app().data).installed(from, to);
                        let ok = local || from == to || crate::MessageBoxW(dialog, wide(&format!("Download the {} language files from Mozilla (about {} MB, one time)?\n\nPages are translated on this PC with Firefox's translation engine; nothing you read leaves it. The files are checked against Mozilla's published fingerprints.", label(from, to), translation::estimate_mb(from, to, &app().data))).as_ptr(), wide("Translate").as_ptr(), 0x24 | 0x100) == 6; // YESNO|QUESTION
                        if ok { start(from, to, !local); } else { status("Nothing was downloaded."); }
                        refresh(dialog);
                    },
                    810 => { set_auto_enabled(crate::SendMessageW(GetDlgItem(dialog, 810), 0x00F0, 0, 0) == 1); } // BM_GETCHECK
                    804 => { stop(); refresh(dialog); }
                    805 => { show_original(); refresh(dialog); }
                    809 => if !busy() {
                        stop_engine(); // The engine holds the files open
                        let freed = Store::new(&app().data).remove_all(); STORED_VALID = false;
                        status(format!("Removed {} MB of language files. They download again only if you translate and agree.", ((freed + 524_288) / 1_048_576).max(1)));
                        refresh(dialog);
                    },
                    2 => { crate::KillTimer(dialog, 1); EndDialog(dialog, 2); } // Translation continues after closing.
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
    v.extend([0, 0, 0, 190, 166, 0, 0]); v.extend(wide("Translate page")); v.push(9); v.extend(wide("Segoe UI"));
    // Owner, 2026-12-08 (Raijin pop-up style): From/To, then the auto-translate switch, the status and language files, and the
    // actions in one row with Translate last; the header's round button closes (Esc too), so there is no footer Close.
    item(&mut v, 0x50000000, [10, 6, 170, 26], 807, 0x82, "On this PC with Firefox's engine. Raijin asks before downloading language files.");
    item(&mut v, 0x50000000, [10, 36, 82, 10], 806, 0x82, "From");
    item(&mut v, 0x50210003, [10, 48, 82, 144], 801, 0x85, ""); // CBS_DROPDOWNLIST|TABSTOP|VSCROLL
    item(&mut v, 0x50000000, [98, 36, 82, 10], 808, 0x82, "To");
    item(&mut v, 0x50210003, [98, 48, 82, 144], 802, 0x85, "");
    item(&mut v, 0x50000000, [10, 72, 130, 12], 811, 0x82, "Translate pages automatically");
    item(&mut v, 0x50010003, [154, 68, 30, 15], 810, 0x80, "Translate pages automatically"); // BS_AUTOCHECKBOX|TABSTOP, drawn as a switch
    item(&mut v, 0x50000000, [10, 90, 170, 26], 803, 0x82, "");
    item(&mut v, 0x50010000, [10, 118, 170, 16], 809, 0x80, "Remove downloaded languages");
    item(&mut v, 0x50010000, [10, 140, 63, 16], 805, 0x80, "Show original");
    item(&mut v, 0x50010000, [77, 140, 42, 16], 804, 0x80, "Stop");
    item(&mut v, 0x50010001, [123, 140, 57, 16], 1, 0x80, "Translate");
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn languages_map_like_wpf() {
        assert_eq!(language_of("de-AT"), Some("de")); assert_eq!(language_of("no"), Some("nb")); assert_eq!(language_of("zh-TW"), Some("zh-Hant")); assert_eq!(language_of("zh"), Some("zh-Hans"));
        assert_eq!(language_of("xx"), None); assert_eq!(language_of(""), None);
        let words: Vec<u16> = template().iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect(); assert_eq!(words[4], 12);
    }
}
