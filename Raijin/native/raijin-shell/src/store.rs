// Chrome Web Store and Edge Add-ons installs (WPF ChromeStorePackage, MainWindow.StoreInstall): on a store listing page
// Raijin offers "Add to Raijin" (the store's own button calls a Chrome/Edge-only API). The store receives only the
// extension ID and the engine version, no cookies or accounts. Chrome: Google's update endpoint, following at most three
// redirects, each re-checked against the exact HTTPS delivery hosts. Edge: Microsoft's update feed (XML), the documented
// HTTP delivery hosts mapped to their HTTPS twins, the advertised SHA-256 and size enforced. The package must be a CRX3
// whose signatures verify and whose developer key is the listing's ID; its key is pinned into the manifest so the
// engine keeps that identity. The permission review then decides; installs record their store for updates.
use crate::{app, crx, extensions, json, net::{self, Fetched}};
use std::path::PathBuf;
use std::sync::Mutex;

pub const CHROME: &str = "https://clients2.google.com/service/update2/crx";
pub const EDGE: &str = "https://edge.microsoft.com/extensionwebstorebase/v1/crx";
const CHROME_HOSTS: [&str; 2] = ["clients2.google.com", "clients2.googleusercontent.com"];
// Firefox Add-ons: themes only (static themes are colours and images, no code). The add-on API and its downloads, HTTPS only.
const FIREFOX_HOSTS: [&str; 2] = ["addons.mozilla.org", "addons.cdn.mozilla.net"];
const EDGE_HOSTS: [&str; 5] = ["edge.microsoft.com", "msedgeextensions.sf.tlu.dl.delivery.mp.microsoft.com", "msedgeextensions.sf.dl.delivery.mp.microsoft.com", "msedgeextensions.sb.tlu.dl.delivery.mp.microsoft.com", "msedgeextensions.sb.dl.delivery.mp.microsoft.com"];

#[derive(Clone, Debug, PartialEq)]
pub struct Listing { pub id: String, pub provider: &'static str }
pub fn provider_name(p: &str) -> &'static str { match p { "edge" => "Edge Add-ons", "firefox" => "Firefox Add-ons", _ => "Chrome Web Store" } }
// https://chromewebstore.google.com/detail/<slug>/<id> or https://microsoftedge.microsoft.com/addons/detail/<slug>/<id>
pub fn listing(url: &str) -> Option<Listing> {
    if url.len() > 2048 { return None; }
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}")))?;
    let path = path.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    // https://addons.mozilla.org/<locale>/firefox/addon/<slug>/ (the slug or numeric id names the add-on)
    if host == "addons.mozilla.org" {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        let slug = match parts.as_slice() { [_, "firefox", "addon", slug] | ["firefox", "addon", slug] => *slug, _ => return None };
        return (slug.len() <= 100 && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then(|| Listing { id: slug.into(), provider: "firefox" });
    }
    let provider = match host { "chromewebstore.google.com" if path.starts_with("/detail/") => "chrome", "microsoftedge.microsoft.com" if path.starts_with("/addons/detail/") => "edge", _ => return None };
    let id = path.rsplit('/').next()?;
    extensions::valid_id(id).then(|| Listing { id: id.into(), provider })
}
// Owned test runs never reach a real store: without a loopback stand-in the address is refused by the fetcher.
fn endpoint(provider: &str) -> String {
    if net::loopback_tests() { return match std::env::var("RAIJIN_TEST_STORE_BASE") { Ok(b) if b.starts_with("http://127.0.0.1:") => format!("{b}/{provider}"), _ => "about:no-store-in-tests".into() }; }
    match provider { "edge" => EDGE.into(), "firefox" => "https://addons.mozilla.org".into(), _ => CHROME.into() }
}
fn hosts(provider: &str) -> &'static [&'static str] { match provider { "edge" => &EDGE_HOSTS, "firefox" => &FIREFOX_HOSTS, _ => &CHROME_HOSTS } }
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
// Microsoft's feed may advertise http://msedgeextensions.f… / .b… hosts: only those exact pairs become https://…sf/sb….
fn secure(url: &str, provider: &str) -> String {
    if provider == "edge" && let Some(rest) = url.strip_prefix("http://") {
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        if let Some(h) = EDGE_HOSTS.iter().find(|h| h.replace("msedgeextensions.s", "msedgeextensions.") == host) { return format!("https://{h}/{path}"); }
    }
    url.into()
}
// Absolute or root-relative Location values only.
fn resolve(base: &str, location: &str) -> String {
    if location.starts_with("https://") || location.starts_with("http://") { return location.into(); }
    if location.starts_with('/') { let scheme_end = base.find("://").map_or(0, |i| i + 3); let host_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i); return format!("{}{location}", &base[..host_end]); }
    String::new()
}
fn download(mut url: String, provider: &str, expected: Option<(String, u64)>) -> Result<Vec<u8>, String> {
    for _ in 0..=3 {
        url = secure(&url, provider);
        let mut body = Vec::new();
        match net::fetch(&url, hosts(provider), crx::MAX_BYTES as u64, expected.as_ref().map(|e| e.1).filter(|s| *s > 0), &mut |c| { body.extend_from_slice(c); Ok(()) })? {
            Fetched::Body(0) => return Err("The store returned an empty package.".into()),
            Fetched::Body(_) => {
                if let Some((digest, _)) = &expected { let mut h = net::Sha256::new()?; h.update(&body)?; if &h.hex()? != digest { return Err("The package does not match the store's published fingerprint.".into()); } }
                return Ok(body);
            }
            Fetched::Redirect(next) => { url = resolve(&url, &next); if url.is_empty() { return Err("The store gave an unusable redirect.".into()); } }
        }
    }
    Err("The store redirected too many times.".into())
}
fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\""); if tag.match_indices(&key).count()!=1 { return None; } let at = tag.find(&key)? + key.len(); let end = tag[at..].find('"')?;
    Some(tag[at..at + end].replace("&amp;", "&").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&#39;", "'"))
}
// The Edge feed's single <app appid=… status="ok"><updatecheck codebase=… hash_sha256=… size=… version=… status="ok"/>.
pub fn parse_update(xml: &str, id: &str) -> Result<(String, String, u64, String), String> { parse_check(xml, id, "edge")?.ok_or_else(|| "The store package is unavailable.".into()) }
// An update answer for one installed extension: None for noupdate. Chrome may omit the size; the digest is required.
pub fn parse_check(xml: &str, id: &str, provider: &str) -> Result<Option<(String, String, u64, String)>, String> {
    let bad = || "Unexpected store metadata.".to_string();
    if xml.len() > 131_072 || xml.contains("<!DOCTYPE") || xml.contains("<!ENTITY") || !xml.contains("<gupdate") { return Err(bad()); }
    let apps: Vec<&str> = xml.match_indices("<app ").map(|(i, _)| &xml[i..]).collect();
    if apps.len() != 1 { return Err(bad()); }
    let app_tag = &apps[0][..apps[0].find('>').ok_or_else(bad)?];
    if attr(app_tag, "appid").as_deref() != Some(id) || attr(app_tag, "status").as_deref() != Some("ok") { return Err("Store metadata identity/status mismatch.".into()); }
    let checks: Vec<&str> = xml.match_indices("<updatecheck").map(|(i, _)| &xml[i..]).collect();
    if checks.len() != 1 { return Err("Ambiguous store update metadata.".into()); }
    let tag = &checks[0][..checks[0].find('>').ok_or_else(bad)?];
    match attr(tag, "status").as_deref() { Some("ok") => {}, Some("noupdate") => return Ok(None), _ => return Err("The store package is unavailable.".into()) }
    let (codebase, digest, version) = (attr(tag, "codebase").ok_or_else(bad)?, attr(tag, "hash_sha256").unwrap_or_default().to_lowercase(), attr(tag, "version").unwrap_or_default());
    let size = attr(tag, "size").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    // The SHA-256 is required (it proves the bytes); a size is checked when given. Microsoft's feed stopped sending sizes (2026-11), like
    // Google's: a missing size is fine, a zero or oversized one is refused, and the download stays capped at crx::MAX_BYTES either way.
    let _ = provider;
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) || size == 0 && tag.contains(" size=\"") || size > crx::MAX_BYTES as u64 { return Err("Invalid store package digest/size.".into()); }
    if crate::extupdates::version(&version).is_none() { return Err("Invalid store package version.".into()); }
    Ok(Some((codebase, digest, size, version)))
}
pub fn fetch_package(id: &str, provider: &str, engine_version: &str) -> Result<Vec<u8>, String> {
    if !matches!(provider, "chrome" | "edge") { return Err("Unknown extension store.".into()); }
    if !extensions::valid_id(id) || engine_version.is_empty() || !engine_version.chars().all(|c| c.is_ascii_digit() || c == '.') { return Err("A valid extension ID and engine version are required.".into()); }
    if provider == "edge" {
        let url = format!("{}?prodversion={engine_version}&acceptformat=crx3&x={}", endpoint("edge"), enc(&format!("id={id}&v=0.0.0.0&uc")));
        let mut body = Vec::new();
        net::get(&url, hosts("edge"), 131_072, None, &mut |c| { body.extend_from_slice(c); Ok(()) })?;
        let (codebase, digest, size, _) = parse_update(&String::from_utf8(body).map_err(|_| "Unexpected store metadata.")?, id)?;
        return download(codebase, "edge", Some((digest, size)));
    }
    download(format!("{}?response=redirect&prodversion={engine_version}&acceptformat=crx3&x={}", endpoint("chrome"), enc(&format!("id={id}&uc"))), "chrome", None)
}

/// A Chrome/Edge package that is a theme (its CRX3 signature and identity verified first): the theme and its header image.
fn theme_in_crx(bytes: &[u8], l: &Listing) -> Option<(crate::themes::Theme, Option<Vec<u8>>)> {
    let v = crx::verify_crx(bytes).ok().filter(|v| v.id == l.id)?;
    crate::themes::from_package(&bytes[v.zip_at..], &format!("{}:{}", l.provider, l.id), provider_name(l.provider), false).ok()
}
/// A Firefox Add-ons theme: the add-on API says what the slug is (a static theme, its GUID and current file with SHA-256 and size);
/// the file comes from Mozilla's HTTPS hosts only and must match that digest and size. Firefox extensions are refused (they do not run here).
fn fetch_firefox_theme(slug: &str) -> Result<(crate::themes::Theme, Option<Vec<u8>>), String> {
    let mut body = Vec::new();
    net::get(&format!("{}/api/v5/addons/addon/{}/", endpoint("firefox"), enc(slug)), hosts("firefox"), 1_048_576, None, &mut |c| { body.extend_from_slice(c); Ok(()) })?;
    let v = json::parse(&String::from_utf8(body).map_err(|_| "Unexpected add-on details.")?).ok_or("Unexpected add-on details.")?;
    if v.get("type").and_then(json::Value::str) != Some("statictheme") { return Err("Raijin can add Firefox themes. Firefox extensions don't run in Raijin; look for this extension in the Chrome Web Store or Edge Add-ons.".into()); }
    let guid = v.get("guid").and_then(json::Value::str).filter(|g| !g.is_empty() && g.len() <= 200).ok_or("Unexpected add-on details.")?;
    let file = v.get("current_version").and_then(|c| c.get("file")).ok_or("This theme has no downloadable file.")?;
    let url = file.get("url").and_then(json::Value::str).ok_or("This theme has no downloadable file.")?;
    let digest = file.get("hash").and_then(json::Value::str).and_then(|h| h.strip_prefix("sha256:")).map(str::to_ascii_lowercase).filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("The theme's published fingerprint is missing.")?;
    let size = file.get("size").and_then(json::Value::num).filter(|n| *n > 0.0 && *n <= crx::MAX_BYTES as f64).map(|n| n as u64).ok_or("The theme's published size is invalid.")?;
    if !url.starts_with("https://") { return Err("The theme's download is not secure.".into()); }
    let bytes = download(url.into(), "firefox", Some((digest, size)))?;
    let (mut theme, image) = crate::themes::from_package(&bytes, &format!("firefox:{guid}"), "Firefox Add-ons", true)?;
    if theme.name == "Theme" { // A localised manifest name: the listing's own name (default locale first).
        let n = v.get("name"); let s = n.and_then(json::Value::str).map(str::to_string).or_else(|| { let d = v.get("default_locale").and_then(json::Value::str).unwrap_or("en-US"); n.and_then(|n| n.get(d).or_else(|| n.get("en-US"))).and_then(json::Value::str).map(str::to_string) });
        if let Some(s) = s { let c: String = s.chars().filter(|c| !c.is_control()).take(60).collect(); if !c.trim().is_empty() { theme.name = c.trim().into(); } }
    }
    Ok((theme, image))
}
// Asks the extension's own store whether a newer version exists (ID, installed version and engine version only).
pub fn check_update(id: &str, provider: &str, engine_version: &str, current: &str) -> Result<Option<(String, String, u64, String)>, String> {
    if !matches!(provider, "chrome" | "edge") || !extensions::valid_id(id) || engine_version.is_empty() || !engine_version.chars().all(|c| c.is_ascii_digit() || c == '.') { return Err("A valid extension, store and engine version are required.".into()); }
    let installed = crate::extupdates::version(current).ok_or("Invalid installed version.")?;
    let url = format!("{}?prodversion={engine_version}&acceptformat=crx3&x={}", endpoint(provider), enc(&format!("id={id}&v={current}&uc")));
    let mut body = Vec::new();
    net::get(&url, hosts(provider), 131_072, None, &mut |c| { body.extend_from_slice(c); Ok(()) })?;
    let found = parse_check(&String::from_utf8(body).map_err(|_| "Unexpected store metadata.")?, id, provider)?;
    Ok(found.filter(|(_, _, _, v)| crate::extupdates::version(v).is_some_and(|v| v > installed)))
}
// The advertised package, held to the advertised SHA-256 (and size when given).
pub fn download_update(codebase: &str, provider: &str, digest: &str, size: u64) -> Result<Vec<u8>, String> { download(codebase.into(), provider, Some((digest.to_lowercase(), size))) }
pub fn stopped() -> bool { STOPPED.load(std::sync::atomic::Ordering::Acquire) }
// Verifies, extracts into a staging folder and pins the developer key. Returns (folder, manifest).
pub fn prepare(bytes: &[u8], expected_id: &str, storage: &std::path::Path) -> Result<(PathBuf, json::Value), String> {
    let v = crx::verify_crx(bytes)?;
    if v.id != expected_id { return Err("The package's signed identity is not the selected extension.".into()); }
    let stage = extensions::fresh_folder_in(storage,"stage")?;
    let result = (|| {
        crate::zip::extract(&bytes[v.zip_at..], &stage)?;
        let folder = crate::zip::manifest_folder(&stage)?;
        let mut m = extensions::read_manifest(&folder)?; extensions::validate(&m)?;
        let b64 = base64(&v.developer_key);
        if let Some(k) = m.get("key") && k.str() != Some(b64.as_str()) && k.str().map(|s| s.replace(['\n', '\r', ' '], "")) != Some(b64.clone()) { return Err("Manifest identity does not match the CRX signing key.".to_string()); }
        if let json::Value::Obj(o) = &mut m { o.retain(|(k, _)| k != "key"); o.push(("key".into(), json::Value::Str(b64))); }
        std::fs::write(folder.join("manifest.json"), json::to_string(&m)).map_err(|_| "The extension could not be prepared.")?;
        Ok((folder, m))
    })();
    if result.is_err() { let _ = std::fs::remove_dir_all(&stage); }
    result
}
use crate::csp::base64;

// --- Install flow (worker thread, then the UI thread) ----------------------------------------------------------------
enum Outcome { Extension(PathBuf, extensions::AddReview), Theme(crate::themes::Theme, Option<Vec<u8>>) }
static RESULT: Mutex<Option<(Listing, Result<Outcome, String>)>> = Mutex::new(None);
static STOPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn cleanup(folder: &std::path::Path, storage: &std::path::Path) {
    if let Some(stage)=folder.ancestors().find(|p|p.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("stage-"))) {
        if stage.parent()==Some(storage) { let _=std::fs::remove_dir_all(stage); }
    }
}
pub fn shutdown() {
    STOPPED.store(true,std::sync::atomic::Ordering::Release);
    let storage=app().data.join("Extensions");
    if let Ok(mut result)=RESULT.lock() { if let Some((_,Ok(Outcome::Extension(folder,_))))=result.take() { cleanup(&folder,&storage); } }
}
pub static mut BUSY: bool = false;
pub static mut REVIEWED: bool = false; // Fixture channel: the review question is skipped
struct ReviewBusy;
impl Drop for ReviewBusy { fn drop(&mut self) { unsafe { BUSY = false; crate::InvalidateRect(app().main, std::ptr::null(), 0); } } }
pub unsafe fn engine_version() -> String { unsafe { let mut s: *mut u16 = std::ptr::null_mut(); if app().env.is_null() { return String::new(); } crate::call!(app().env, 5, fn(*mut *mut u16), &mut s); crate::webview::take_string(s) } } // get_BrowserVersionString
static mut CONTEXT: Option<(u64, u64, usize)> = None;
fn same_context(saved: (u64,u64,usize), current: (u64,u64,usize)) -> bool { saved == current }
unsafe fn current_context() -> Option<(u64,u64,usize)> { app().tabs.get(app().active).filter(|t| !t.internal && !t.loading && !t.core.is_null() && !t.certificate_error).map(|t| (t.id,t.epoch,t.core as usize)) }
unsafe fn eligible(l: &Listing, reviewed: bool, saved: (u64,u64,usize)) -> bool { unsafe { !app().preferences.private && current_context().is_some_and(|c| same_context(saved,c)) && (reviewed && app().test_open_file || crate::GetForegroundWindow()==app().main && listing(&crate::permissions::source(app().tabs[app().active].core)).as_ref()==Some(l)) } }
pub unsafe fn install(l: Listing, reviewed: bool) {
    unsafe {
        if BUSY || app().preferences.private { if app().preferences.private { extensions::set_status("Extensions are available only in a normal Raijin window."); } return; }
        let Some(context) = current_context() else { return }; let reviewed = reviewed && app().test_open_file; if !eligible(&l, reviewed, context) || l.provider != "firefox" && !extensions::can_add() { return; } CONTEXT = Some(context); BUSY = true; REVIEWED = reviewed; extensions::set_status(format!("Downloading from {}\u{2026}", provider_name(l.provider)));
        crate::InvalidateRect(app().main, std::ptr::null(), 0);
        let (version, main) = (engine_version(), app().main as usize);
        let storage=app().data.join("Extensions"); // immutable snapshot: worker must not access mutable UI App state
        std::thread::spawn(move || {
            let r = if l.provider == "firefox" { fetch_firefox_theme(&l.id).map(|(t, i)| Outcome::Theme(t, i)) } else { fetch_package(&l.id, l.provider, &version).and_then(|b| {
                if STOPPED.load(std::sync::atomic::Ordering::Acquire) { return Err("Store window closed.".into()); }
                if let Some((t, i)) = theme_in_crx(&b, &l) { return Ok(Outcome::Theme(t, i)); } // A theme listing: no extension is installed
                prepare(&b, &l.id, &storage).map(|(f, m)| { let r = extensions::add_review_at(&m, &f); Outcome::Extension(f, r) })
            }) };
            if let Ok(mut g) = RESULT.lock() {
                if STOPPED.load(std::sync::atomic::Ordering::Acquire) { if let Ok(Outcome::Extension(folder,_))=r { cleanup(&folder,&storage); } }
                else { *g = Some((l, r)); crate::PostMessageW(main as crate::Hwnd, 0x800E, 0, 0); }
            } else if let Ok(Outcome::Extension(folder,_))=r { cleanup(&folder,&storage); }
        });
    }
}
pub unsafe fn downloaded() {
    unsafe {
        BUSY = false; crate::InvalidateRect(app().main, std::ptr::null(), 0);
        let Some((l, r)) = RESULT.lock().ok().and_then(|mut g| g.take()) else { return };
        BUSY = true;
        let _review_busy = ReviewBusy; // MessageBox pumps messages: a second install must not overwrite pending state.
        let context = (*(&raw mut CONTEXT)).take();
        let reviewed = REVIEWED;
        match r {
            Err(e) => { extensions::set_status(format!("Store install unavailable: {e} You can retry or use a publisher package.")); if !app().test_open_file { crate::error(&format!("{}\n\n{e}", if l.provider == "firefox" { "The theme was not added." } else { "The extension was not installed." })); } }
            Ok(Outcome::Theme(theme, image)) => {
                if !context.is_some_and(|c| eligible(&l, reviewed, c)) { extensions::set_status("Theme not added: the originating page is no longer current."); return; }
                if !reviewed && !extensions::confirm_install("Add theme to Raijin", &format!("Add \u{201C}{}\u{201D} to Raijin?", theme.name), &format!("Theme from {}. It only changes Raijin's colors and header image; it contains no code. You can switch back or remove it in Settings > Appearance.", provider_name(l.provider)), "&Add theme", "\u{E790}") { extensions::set_status("No theme was added."); return; }
                match crate::themes::save(&app().data, &theme, image.as_deref()) {
                    Ok(()) => { crate::use_imported_theme(Some(&theme.id)); extensions::set_status(format!("Added the theme \u{201C}{}\u{201D}.", theme.name)); }
                    Err(e) => { extensions::set_status(format!("The theme was not added: {e}")); if !app().test_open_file { crate::error(&format!("The theme was not added.\n\n{e}")); } }
                }
            }
            Ok(Outcome::Extension(folder, review)) => {
                let stage = folder.ancestors().find(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("stage-"))).map(|p| p.to_path_buf());
                if !context.is_some_and(|c| eligible(&l, reviewed, c)) || !extensions::can_add() { if let Some(s) = stage { let _ = std::fs::remove_dir_all(s); } extensions::set_status("Store install canceled: the originating page is no longer current."); return; }
                if !reviewed && !extensions::confirm_add(&review, &format!("Verified publisher package from {}.", provider_name(l.provider))) {
                    if let Some(s) = stage { let _ = std::fs::remove_dir_all(s); } extensions::set_status("Nothing was installed."); return;
                }
                if context.is_some_and(|c| eligible(&l, reviewed, c)) && extensions::can_add() { extensions::install_prepared(&folder, &l.id, l.provider); } else { extensions::set_status("Store install canceled: page or extension registration changed during review."); }
                if let Some(s) = stage { let _ = std::fs::remove_dir_all(s); }
            }
        }
    }
}
// The store's own button (owner, 2026-12-06): on Chrome Web Store and Edge Add-ons listing pages the page's main install button
// ("Add to Chrome" / Edge's "Get", found by the listing's own ID) reads "Add to Raijin" and works. Tabs keep web messaging and
// host objects off (security.rs), so the click only marks the address with #raijin-add; Raijin then runs the same install as
// before from the tab's actual loaded address (listing ID, provider), with the foreground, same-page and permission-review
// gates. The page cannot name another extension and nothing is installed without the native review. Stores can change their
// markup: the button then keeps the store's text and the "Add to Raijin" menu item still works.
pub const ADD_MARK: &str = "#raijin-add";
const PAGE_BUTTON: &str = r#"(()=>{const h=location.hostname,chrome=h==='chromewebstore.google.com';if(!chrome&&h!=='microsoftedge.microsoft.com')return;if(window.__raijinStoreButton)return;window.__raijinStoreButton=1;
const T='Add to Raijin',NOTE='Incompatible with your browser';
const id=()=>{const p=location.pathname.replace(/\/+$/,'').split('/');const ok=chrome?p[1]==='detail':p[1]==='addons'&&p[2]==='detail';const x=p[p.length-1];return ok&&/^[a-p]{32}$/.test(x)?x:''};
const main=()=>{const x=id();if(!x)return null;if(!chrome)return document.getElementById('installButton-'+x);for(const s of document.querySelectorAll('button span')){const v=s.textContent.trim();if(v==='Add to Chrome'||v===T)return s.closest('button')}return null};
const label=()=>{const b=main();if(!b)return;const x=id();
if(!(b.dataset.raijinAdd===x&&b.textContent.trim()===T)){let n=null;const w=document.createTreeWalker(b,NodeFilter.SHOW_TEXT);while(w.nextNode()){if(w.currentNode.nodeValue.trim()){n=w.currentNode;break}}if(!n)return;if(n.nodeValue!==T)n.nodeValue=T;b.dataset.raijinAdd=x;b.setAttribute('aria-label',T)}
if(b.disabled)b.disabled=false;if(b.hasAttribute('aria-disabled'))b.removeAttribute('aria-disabled');
if(!chrome&&!b.dataset.raijinStyled){b.dataset.raijinStyled='1';const s=b.style;s.setProperty('background','#0F6CBD','important');s.setProperty('color','#FFFFFF','important');s.setProperty('border-color','transparent','important');s.setProperty('cursor','pointer','important');s.setProperty('pointer-events','auto','important');for(const e of b.querySelectorAll('*'))e.style.setProperty('color','#FFFFFF','important')}
for(let p=b.parentElement,i=0;p&&i<4;p=p.parentElement,i++){for(const e of p.querySelectorAll('p.incompatible,p,div')){if(e!==b&&!e.contains(b)&&e.style.display!=='none'&&e.textContent.length<200&&e.textContent.includes(NOTE)){e.style.display='none';break}}}};
document.addEventListener('click',e=>{const b=e.target&&e.target.closest&&e.target.closest('button[data-raijin-add]');if(!b||b.dataset.raijinAdd!==id())return;e.preventDefault();e.stopImmediatePropagation();
const u=location.href.split('#')[0];history.replaceState(history.state,'',u+'#raijin-add');setTimeout(()=>{if(location.hash==='#raijin-add')history.replaceState(history.state,'',u)},500)},true);
let q=0;new MutationObserver(()=>{if(!q){q=1;requestAnimationFrame(()=>{q=0;label()})}}).observe(document.documentElement,{subtree:true,childList:true,characterData:true,attributes:true,attributeFilter:['disabled','aria-disabled']});label()})()"#;
fn store_host(url: &str) -> bool { url.strip_prefix("https://").and_then(|r| r.split(['/', '?', '#']).next()).is_some_and(|h| h == "chromewebstore.google.com" || h == "microsoftedge.microsoft.com") }
// Runs the button script in a normal-window store page (it checks the page itself and runs once per document).
pub unsafe fn page_button(index: usize) {
    unsafe {
        let a = app(); let Some(t) = a.tabs.get(index) else { return };
        if a.preferences.private || t.internal || t.core.is_null() || !store_host(&t.url) { return; }
        crate::webview::call!(t.core, 29, fn(*const u16, crate::webview::Obj), crate::webview::wide(PAGE_BUTTON).as_ptr(), std::ptr::null_mut()); // ExecuteScript
    }
}
// The page's button was pressed: the address carries the mark; install what the tab's real address lists.
pub unsafe fn page_button_pressed(index: usize, url: &str) {
    unsafe { if index == app().active && url.ends_with(ADD_MARK) && let Some(l) = listing(url).filter(|l| l.provider != "firefox") { install(l, false); } }
}
pub fn listing_for_active() -> Option<Listing> { let a = app(); a.tabs.get(a.active).filter(|t| !t.internal && !t.loading && !a.preferences.private).and_then(|t| listing(&t.url)) }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn install_context_excludes_changed_tab_document_and_controller() {
        let saved = (7, 12, 99);
        assert!(same_context(saved, saved));
        for changed in [(8,12,99),(7,13,99),(7,12,100)] { assert!(!same_context(saved, changed)); }
        assert!(fetch_package("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "unknown", "156.0").is_err());
    }
    #[test] fn listings_feeds_and_hosts_are_strict() {
        let id = "cjpalhdlnbpafiamejdnhcphjbkeiagm";
        assert_eq!(listing(&format!("https://chromewebstore.google.com/detail/ublock-origin/{id}")), Some(Listing { id: id.into(), provider: "chrome" }));
        assert_eq!(listing(&format!("https://microsoftedge.microsoft.com/addons/detail/x/{id}?hl=en")).map(|l| l.provider), Some("edge"));
        for bad in [format!("http://chromewebstore.google.com/detail/x/{id}"), format!("https://chromewebstore.google.com.evil.test/detail/x/{id}"), "https://chromewebstore.google.com/detail/x/notanid".to_string(), format!("https://chromewebstore.google.com:444/detail/x/{id}")] { assert!(listing(&bad).is_none(), "{bad}"); }
        assert_eq!(secure("http://msedgeextensions.f.tlu.dl.delivery.mp.microsoft.com/a/b.crx", "edge"), "https://msedgeextensions.sf.tlu.dl.delivery.mp.microsoft.com/a/b.crx");
        assert_eq!(secure("http://evil.test/a.crx", "edge"), "http://evil.test/a.crx"); // then refused by the host allowlist
        let feed = format!(r#"<?xml version="1.0"?><gupdate xmlns="http://www.google.com/update2/response" protocol="2.0"><app appid="{id}" status="ok"><updatecheck codebase="http://msedgeextensions.f.tlu.dl.delivery.mp.microsoft.com/x.crx" hash_sha256="{}" size="1234" status="ok" version="1.2.3"/></app></gupdate>"#, "ab".repeat(32));
        let (code, digest, size, version) = parse_update(&feed, id).unwrap(); assert!(code.ends_with("x.crx") && digest.len() == 64 && size == 1234 && version == "1.2.3");
        assert!(parse_update(&feed.replace(id, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), id).is_err());
        assert!(parse_update(&format!("<!DOCTYPE x>{feed}"), id).is_err());
        let chrome = feed.replace(" size=\"1234\"", ""); assert!(parse_check(&chrome, id, "chrome").unwrap().is_some_and(|u| u.2 == 0)); assert!(parse_check(&chrome, id, "edge").unwrap().is_some_and(|u| u.2 == 0)); // Edge's feed has no size since 2026-11
        assert_eq!(parse_check(&feed.replace("<updatecheck codebase", "<updatecheck status=\"noupdate\" x").replace(" status=\"ok\" version", " version"), id, "chrome").unwrap(), None);
        assert!(parse_check(&feed.replace("version=\"1.2.3\"", "version=\"1.x\""), id, "edge").is_err());
        for bad in [feed.replace("size=\"1234\"", "size=\"0\""), feed.replace("size=\"1234\"", "size=\"67108865\""), feed.replace("size=\"1234\"", "size=\"1234\" size=\"1234\""), feed.replace("hash_sha256=", "missing_digest="), feed.replace("<updatecheck", "<updatecheck/><updatecheck")] { assert!(parse_update(&bad,id).is_err()); }
        assert_eq!(resolve("https://clients2.google.com/a/b", "/c?d"), "https://clients2.google.com/c?d"); assert_eq!(resolve("https://x/a", "relative"), "");
        assert_eq!(base64(b"Man"), "TWFu"); assert_eq!(base64(b"Ma"), "TWE=");
    }
}
