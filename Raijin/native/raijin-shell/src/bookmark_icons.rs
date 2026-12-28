//! Site icons on the bookmarks bar (owner request, 2026-12-09). Nothing is fetched: when a normal-window tab on a bookmarked site
//! shows its icon, the PNG the engine already made for that tab (favicon.rs) is kept as `native-bookmark-icons/<site key>.png`.
//! One small file per bookmarked site (http/https host and port), bounded in size and count; a site's file goes with its last
//! bookmark (prune). Private windows draw saved icons but never write. A site not visited since keeps the page glyph.
use crate::webview::Obj;
use std::{collections::HashMap, fs, io::Write, path::{Path, PathBuf}, ptr::null_mut};

const DIR: &str = "native-bookmark-icons";
const MAX_PNG: usize = 256 * 1024;
const MAX_FILES: usize = 512;

struct Cached { png: Vec<u8>, bitmap: Obj, size: i32 }
// site -> icon (None: looked on disk, nothing there).
static mut CACHE: Option<HashMap<String, Option<Cached>>> = None;
fn cache() -> &'static mut HashMap<String, Option<Cached>> { unsafe { (*(&raw mut CACHE)).get_or_insert_with(HashMap::new) } }
fn drop_entry(c: Option<Cached>) { if let Some(c) = c && !c.bitmap.is_null() { unsafe { crate::DeleteObject(c.bitmap); } } }

/// The site a URL belongs to: lowercase host with any port, for http and https only.
pub fn site(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") { return None; }
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?.to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}
// FNV-1a 64: a stable, inert file name (the site name itself never becomes a path).
fn key(site: &str) -> String { let mut h: u64 = 0xcbf2_9ce4_8422_2325; for b in site.bytes() { h ^= b as u64; h = h.wrapping_mul(0x100_0000_01b3); } format!("{h:016x}") }
fn file(root: &Path, site: &str) -> PathBuf { root.join(DIR).join(format!("{}.png", key(site))) }
fn bookmarked(site: &str) -> bool { crate::app().bookmarks.entries.iter().any(|e| self::site(&e.url).as_deref() == Some(site)) }

/// A tab's icon arrived or changed: keep it when the tab's site is on the bookmarks (normal windows only).
pub unsafe fn tab_icon(tab: u64) {
    unsafe {
        let a = crate::app();
        if a.preferences.private { return; }
        let Some(url) = crate::tab_index(tab).map(|i| a.tabs[i].url.clone()) else { return };
        let Some(site) = site(&url).filter(|s| bookmarked(s)) else { return };
        if let Some(png) = crate::favicon::png(tab) { remember(&a.data, &site, &png); }
    }
}
unsafe fn remember(root: &Path, site: &str, png: &[u8]) {
    if png.len() > MAX_PNG { return; }
    if let Some(Some(c)) = cache().get(site) && c.png == png { return; }
    let dir = root.join(DIR); let path = file(root, site);
    if fs::read(&path).is_ok_and(|old| old == png) { drop_entry(cache().remove(site).flatten()); return; }
    if fs::create_dir_all(&dir).is_err() || fs::read_dir(&dir).map_or(0, |d| d.count()) >= MAX_FILES && !path.exists() { return; }
    let temp = dir.join(format!("{}-{}.tmp", key(site), std::process::id()));
    let ok = fs::File::create(&temp).and_then(|mut f| { f.write_all(png)?; f.sync_all() }).is_ok() && fs::rename(&temp, &path).is_ok();
    if !ok { let _ = fs::remove_file(&temp); return; }
    drop_entry(cache().remove(site).flatten()); // the next paint loads the new icon
}

/// Draws the saved icon for `url`'s site centred in `r`; false when there is none (the caller draws the page glyph).
pub unsafe fn draw(dc: Obj, url: &str, r: &crate::Rect, size: i32) -> bool {
    unsafe {
        let Some(site) = site(url) else { return false };
        if !cache().contains_key(&site) {
            // Not loaded yet: the saved file, else an open normal tab of that site that already shows its icon (a bookmark added after
            // the page loaded), saved now.
            let a = crate::app();
            let mut png = fs::read(file(&a.data, &site)).ok().filter(|p| p.len() <= MAX_PNG && p.starts_with(b"\x89PNG\r\n\x1a\n"));
            if png.is_none() && !a.preferences.private {
                if let Some(p) = a.tabs.iter().filter(|t| self::site(&t.url).as_deref() == Some(site.as_str())).find_map(|t| crate::favicon::png(t.id)) { remember(&a.data, &site, &p); png = Some(p); }
            }
            cache().insert(site.clone(), png.map(|png| Cached { png, bitmap: null_mut(), size: 0 }));
        }
        let Some(Some(c)) = cache().get_mut(&site) else { return false };
        if c.bitmap.is_null() || c.size != size {
            if !c.bitmap.is_null() { crate::DeleteObject(c.bitmap); }
            c.bitmap = crate::favicon::decode(&c.png, size).unwrap_or(null_mut()); c.size = size;
        }
        if c.bitmap.is_null() { return false; }
        crate::favicon::blit(dc, c.bitmap, r, size);
        true
    }
}

/// After the bookmarks change: icons of sites no longer bookmarked are deleted, and the bar looks again for the rest.
pub fn prune(root: &Path, urls: &[&str]) {
    let keep: std::collections::HashSet<String> = urls.iter().filter_map(|u| site(u)).map(|s| format!("{}.png", key(&s))).collect();
    if let Ok(dir) = fs::read_dir(root.join(DIR)) {
        for f in dir.flatten() { let name = f.file_name().to_string_lossy().into_owned(); if !keep.contains(&name) { let _ = fs::remove_file(f.path()); } }
    }
    for (_, c) in cache().drain() { drop_entry(c); }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn sites_are_web_hosts_only() {
        assert_eq!(site("https://www.YouTube.com/watch?v=1").as_deref(), Some("www.youtube.com"));
        assert_eq!(site("http://127.0.0.1:8080/a#b").as_deref(), Some("127.0.0.1:8080"));
        assert_eq!(site("https://user@example.com/").as_deref(), Some("example.com"));
        assert_eq!(site("file:///C:/x.html"), None); assert_eq!(site("raijin://settings"), None); assert_eq!(site("https://"), None);
        assert_eq!(key("example.com").len(), 16); assert_ne!(key("example.com"), key("example.org"));
    }
    #[test] fn prune_keeps_only_bookmarked_sites() {
        let root = std::env::temp_dir().join(format!("raijin-bmicons-{}", std::process::id())); let dir = root.join(DIR); fs::create_dir_all(&dir).unwrap();
        fs::write(file(&root, "a.com"), b"x").unwrap(); fs::write(file(&root, "b.com"), b"x").unwrap();
        prune(&root, &["https://a.com/page"]);
        assert!(file(&root, "a.com").exists() && !file(&root, "b.com").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
