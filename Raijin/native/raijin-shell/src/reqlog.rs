// The blocked-requests log (uBlock Origin's logger, limited to what Raijin acts on): the requests this window stopped or changed, newest first, shown on raijin://blocked.
//  * Memory only: nothing is written to disk and the log ends with the window. At most 500 entries; an entry is a URL, its type and what was done (which part of the protection acted),
//    so it never costs more than a few dozen KB.
//  * A private window logs too (in memory, to itself); the page's per-host buttons write site rules (dynamic.rs) which a private window does not save.
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Clone, Debug)] pub struct Entry { pub id: u64, pub site: String, pub host: String, pub url: String, pub kind: String, pub what: &'static str }
struct Log { entries: VecDeque<Entry>, next: u64 }
static LOG: Mutex<Log> = Mutex::new(Log { entries: VecDeque::new(), next: 1 });
pub const MAX_ENTRIES: usize = 500;

// `what`: "Blocked by filter lists", "Blocked by a site rule", "Blocked (CNAME)", "Parameters removed", "Replaced by a stand-in".
pub fn push(top: &str, url: &str, kind: &str, what: &'static str) {
    let host = crate::cname::host_of(url).unwrap_or_else(|| url.split("://").nth(1).unwrap_or(url).split(['/', ':', '?']).next().unwrap_or("").to_ascii_lowercase());
    let site = crate::cname::host_of(top).unwrap_or_default();
    let url: String = url.chars().take(300).collect();
    if let Ok(mut l) = LOG.lock() {
        let id = l.next; l.next += 1;
        l.entries.push_front(Entry { id, site, host, url, kind: kind.to_string(), what });
        l.entries.truncate(MAX_ENTRIES);
    }
}
pub fn entries() -> Vec<Entry> { LOG.lock().map_or_else(|_| Vec::new(), |l| l.entries.iter().cloned().collect()) }
pub fn find(id: u64) -> Option<Entry> { LOG.lock().ok().and_then(|l| l.entries.iter().find(|e| e.id == id).cloned()) }
pub fn clear() { if let Ok(mut l) = LOG.lock() { l.entries.clear(); } }

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn the_log_is_newest_first_bounded_and_clearable() {
        clear();
        push("https://www.site.com/page", "https://ads.tracker.net/p.gif?x=1", "image", "Blocked by filter lists");
        push("https://www.site.com/page", "https://cdn.other.net/a.js", "script", "Blocked by a site rule");
        let e = entries(); assert_eq!(e.len(), 2); assert_eq!(e[0].host, "cdn.other.net"); assert_eq!(e[1].site, "www.site.com");
        assert!(find(e[0].id).is_some() && find(0).is_none());
        for i in 0..MAX_ENTRIES + 20 { push("https://a.com/", &format!("https://t.net/{i}"), "image", "Blocked by filter lists"); }
        assert_eq!(entries().len(), MAX_ENTRIES);
        clear(); assert!(entries().is_empty());
    }
}
