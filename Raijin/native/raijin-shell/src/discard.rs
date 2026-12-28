// Discarding long-idle background tabs (the part of Chrome's Memory Saver / Edge's sleeping tabs that actually frees memory).
// Freezing a hidden tab (sleep.rs) saves CPU only: the audit measured no memory saving. A discarded tab closes its web view, which
// gives back the whole renderer, and keeps its address, title, zoom and scroll position; it loads again from the HTTP cache when selected.
// A tab is discarded only after it has been hidden for 30 minutes (5 minutes while Windows memory or commit is short), never before the
// sleep delay, one tab per 10 s sweep, longest-hidden first, and never when the page looks like it holds unsent input.
use std::time::Duration;

pub const IDLE: Duration = Duration::from_secs(30 * 60);
pub const PRESSURE_IDLE: Duration = Duration::from_secs(5 * 60);
pub const PRESSURE_PERCENT: u32 = 85;

// Run in the page just before it is discarded: scroll position and whether any edited field, chosen file or editor text is present, also inside
// the page's components (shadow roots) and its own embedded frames, where many sites keep their editors.
pub const PROBE: &str = r#"(()=>{try{
const draft=(r,depth)=>{if(r.designMode==='on'&&r.body&&r.body.textContent.trim())return true;
for(const n of r.querySelectorAll('input,textarea,select')){if(n.disabled||['hidden','submit','button','reset','image'].includes(n.type))continue;
if(n.tagName==='SELECT'){if([...n.options].some(o=>o.selected!==o.defaultSelected))return true;}else if(n.type==='checkbox'||n.type==='radio'){if(n.checked!==n.defaultChecked)return true;}else if(n.type==='file'){if(n.files&&n.files.length)return true;}else if(n.value!==n.defaultValue)return true;}
for(const n of r.querySelectorAll('[contenteditable]'))if(n.isContentEditable&&n.textContent.trim())return true;
if(depth<4)for(const n of r.querySelectorAll('*')){if(n.shadowRoot&&draft(n.shadowRoot,depth+1))return true;
if(n.tagName==='IFRAME'){let f=null;try{f=n.contentDocument;}catch(e){}if(f&&draft(f,depth+1))return true;}}
return false;};
return [Math.round(scrollX),Math.round(scrollY),document.pictureInPictureElement||draft(document,0)?1:0];}catch(e){return [0,0,1];}})()"#;

// The most the restored position may be: a page this tall or wide is not scrolled back.
const MAX_SCROLL: f64 = 10_000_000.0;
pub fn parse_probe(text: &str) -> Option<(f64, f64, bool)> {
    let v = crate::json::parse(text)?; let a = v.arr()?;
    if a.len() != 3 { return None; }
    let (x, y, d) = (a[0].num()?, a[1].num()?, a[2].num()?);
    (x.is_finite() && y.is_finite() && (0.0..=MAX_SCROLL).contains(&x) && (0.0..=MAX_SCROLL).contains(&y)).then_some((x, y, d != 0.0))
}

// How long a tab must have been hidden before it may be discarded.
pub fn threshold(pressure: bool, sleep_after_minutes: u32) -> Duration {
    (if pressure { PRESSURE_IDLE } else { IDLE }).max(Duration::from_secs(sleep_after_minutes as u64 * 60))
}
// Tabs of a parked (collapsed) space: the person put them aside on purpose, so they sleep after a minute and are discarded after five, never later
// than the ordinary delays (a shorter setting still wins) and never before the sleep step.
pub const COLLAPSED_SLEEP: Duration = Duration::from_secs(60);
pub const COLLAPSED_IDLE: Duration = Duration::from_secs(5 * 60);
fn collapsed_test_override() -> Option<Duration> {
    if !cfg!(feature = "fault-injection") { return None; }
    std::env::var("RAIJIN_TEST_COLLAPSED_SECS").ok()?.parse::<u64>().ok().filter(|s| (1..=3600).contains(s)).map(Duration::from_secs) // Owned test builds only
}
// How long a tab of a collapsed space is hidden before it sleeps (`ordinary`: the sleep delay everyone else gets).
pub fn sleep_delay(ordinary: Duration, collapsed: bool) -> Duration { if collapsed { ordinary.min(collapsed_test_override().unwrap_or(COLLAPSED_SLEEP)) } else { ordinary } }
// How long a tab is hidden before it may be discarded (`ordinary`: `threshold`).
pub fn tab_threshold(ordinary: Duration, collapsed: bool) -> Duration {
    if !collapsed { return ordinary; }
    let idle = collapsed_test_override().unwrap_or(COLLAPSED_IDLE);
    ordinary.min(idle).max(sleep_delay(ordinary, true))
}
// Like `choose`, with each candidate's own threshold: (tab, hidden for, its threshold).
pub fn choose_each(candidates: &[(usize, Duration, Duration)]) -> Option<usize> {
    candidates.iter().filter(|(_, hidden, threshold)| hidden >= threshold).max_by_key(|(_, hidden, _)| *hidden).map(|(i, _, _)| *i)
}
// The candidate to discard now: the one hidden longest among those hidden for at least `threshold`.
#[cfg(test)] pub fn choose(candidates: &[(usize, Duration)], threshold: Duration) -> Option<usize> {
    candidates.iter().filter(|(_, h)| *h >= threshold).max_by_key(|(_, h)| *h).map(|(i, _)| *i)
}

#[repr(C)] struct MemoryStatus { length: u32, load: u32, total_phys: u64, avail_phys: u64, total_page: u64, avail_page: u64, total_virtual: u64, avail_virtual: u64, avail_extended: u64 }
#[link(name = "kernel32")] unsafe extern "system" { fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32; }
// Windows' own "memory in use" percentage and the share of the commit limit (RAM plus page file) still free; one cheap call per 10 s sweep.
// Low-memory PCs run out of commit before physical "memory in use" looks high when the page file is small, so both count.
pub fn memory_status() -> (u32, u32) {
    if cfg!(feature = "fault-injection") && let Some(v) = std::env::var("RAIJIN_TEST_MEMORY_LOAD").ok().and_then(|v| v.parse::<u32>().ok()).filter(|v| *v <= 100) { // Owned test builds only: pretend Windows memory use, with the real thresholds
        let commit = std::env::var("RAIJIN_TEST_COMMIT_FREE").ok().and_then(|v| v.parse::<u32>().ok()).filter(|v| *v <= 100).unwrap_or(100);
        return (v, commit);
    }
    unsafe {
        let mut s = MemoryStatus { length: size_of::<MemoryStatus>() as u32, load: 0, total_phys: 0, avail_phys: 0, total_page: 0, avail_page: 0, total_virtual: 0, avail_virtual: 0, avail_extended: 0 };
        if GlobalMemoryStatusEx(&mut s) == 0 { return (0, 100); }
        (s.load, if s.total_page == 0 { 100 } else { (s.avail_page.saturating_mul(100) / s.total_page).min(100) as u32 })
    }
}
#[cfg(test)] pub fn memory_load() -> u32 { memory_status().0 }
// Pressure starts at 85 % memory in use or under 10 % of the commit limit free, and ends only at 80 % / 15 %: a load hovering
// around one line does not flip the discard delay between 5 and 30 minutes on every sweep.
pub const RELIEF_PERCENT: u32 = 80;
pub const COMMIT_LOW_PERCENT: u32 = 10;
pub const COMMIT_OK_PERCENT: u32 = 15;
pub fn next_pressure(was: bool, load: u32, commit_free: u32) -> bool {
    if was { load > RELIEF_PERCENT || commit_free < COMMIT_OK_PERCENT } else { load >= PRESSURE_PERCENT || commit_free < COMMIT_LOW_PERCENT }
}
static PRESSURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn under_pressure() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let (load, commit) = memory_status(); let now = next_pressure(PRESSURE.load(Relaxed), load, commit); PRESSURE.store(now, Relaxed); now
}
// Owned test builds only: a short threshold so the real sweep path can be exercised without waiting half an hour.
pub fn test_threshold() -> Option<Duration> {
    if !cfg!(feature = "fault-injection") { return None; }
    std::env::var("RAIJIN_TEST_DISCARD_SECS").ok()?.parse::<u64>().ok().filter(|s| (1..=3600).contains(s)).map(Duration::from_secs)
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn probe_is_parsed_strictly() {
        assert_eq!(parse_probe("[0,1200,0]"), Some((0.0, 1200.0, false)));
        assert_eq!(parse_probe("[10,20,1]"), Some((10.0, 20.0, true)));
        for bad in ["[1,2]", "[1,2,3,4]", "[-1,2,0]", "[1,1e12,0]", "{\"a\":1}", "x", "[\"a\",2,0]"] { assert_eq!(parse_probe(bad), None, "{bad}"); }
    }
    #[test] fn parked_space_tabs_sleep_and_discard_sooner_but_never_later_than_the_ordinary_delays() {
        let five = Duration::from_secs(300); let thirty = Duration::from_secs(1800);
        assert_eq!(sleep_delay(five, false), five); assert_eq!(sleep_delay(five, true), Duration::from_secs(60));
        assert_eq!(sleep_delay(Duration::from_secs(30), true), Duration::from_secs(30), "a shorter setting still wins");
        assert_eq!(tab_threshold(thirty, false), thirty); assert_eq!(tab_threshold(thirty, true), COLLAPSED_IDLE);
        assert_eq!(tab_threshold(Duration::from_secs(120), true), Duration::from_secs(120), "never later than the ordinary threshold");
        assert!(tab_threshold(thirty, true) >= sleep_delay(five, true), "discard never precedes the sleep step");
        let hidden = Duration::from_secs(400);
        // 400 s hidden: the parked tab is due (threshold 300 s), the ordinary tab (1800 s) is not; the longest hidden of the due ones is chosen.
        assert_eq!(choose_each(&[(0, hidden, thirty), (1, hidden, COLLAPSED_IDLE)]), Some(1));
        assert_eq!(choose_each(&[(0, Duration::from_secs(900), COLLAPSED_IDLE), (1, Duration::from_secs(2000), thirty), (2, Duration::from_secs(100), COLLAPSED_IDLE)]), Some(1));
        assert_eq!(choose_each(&[(0, Duration::from_secs(100), COLLAPSED_IDLE)]), None);
    }
    #[test] fn threshold_never_precedes_the_sleep_delay_and_shrinks_under_pressure() {
        assert_eq!(threshold(false, 5), IDLE); assert_eq!(threshold(true, 5), PRESSURE_IDLE);
        assert_eq!(threshold(true, 60), Duration::from_secs(3600)); assert_eq!(threshold(false, 120), Duration::from_secs(7200));
    }
    #[test] fn longest_hidden_tab_goes_first_and_recent_tabs_stay() {
        let m = |s: u64| Duration::from_secs(s * 60);
        assert_eq!(choose(&[(1, m(40)), (2, m(90)), (3, m(10))], IDLE), Some(2));
        assert_eq!(choose(&[(1, m(29)), (2, m(3))], IDLE), None);
        assert_eq!(choose(&[(1, m(29)), (2, m(6))], PRESSURE_IDLE), Some(1));
        assert_eq!(choose(&[], IDLE), None);
    }
    #[test] fn memory_load_is_a_percentage() { assert!(memory_load() <= 100); }
    #[test] fn pressure_has_hysteresis_and_counts_commit() {
        assert!(!next_pressure(false, 84, 50)); assert!(next_pressure(false, 85, 50));
        assert!(next_pressure(true, 82, 50), "stays until relief"); assert!(!next_pressure(true, 80, 50));
        assert!(next_pressure(false, 40, 9), "commit nearly exhausted"); assert!(next_pressure(true, 40, 12)); assert!(!next_pressure(true, 40, 15));
        assert!(memory_status().1 <= 100);
    }
}
