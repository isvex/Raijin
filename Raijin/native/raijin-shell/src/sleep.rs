// Background tabs, as the WPF shell treats them (TabSleepPolicy, ADR 0035): a hidden tab asks Chromium for its low memory
// target; any hidden tab sleeps after five minutes; and a hidden tab whose renderer keeps 60 % or more of a core busy for
// three consecutive 10 s samples sleeps once it has been hidden for 30 s. Tabs that are loading or playing audio never sleep.
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

pub const SAMPLE_MS: u32 = 10_000;
pub const BUSY_HIDDEN: Duration = Duration::from_secs(30);
const BUSY_PERCENT: f64 = 60.0;
const BUSY_SAMPLES: i32 = 3;

// One process-information request at a time. The flag is cleared by the completion handler, so it must be cleared here when the
// runtime rejects the request: otherwise it never runs again and the busy-tab rule silently stops.
pub fn request_sampling(sampling: &mut bool, request: impl FnOnce() -> i32) -> bool {
    *sampling = true;
    if request() < 0 { *sampling = false; }
    *sampling
}

pub const RECENTLY_AUDIBLE: std::time::Duration = std::time::Duration::from_secs(60);
pub fn media_allows_sleep(capture:bool,review:bool,audio:Option<bool>,fullscreen:Option<bool>)->bool{
    !capture && !review && audio==Some(false) && fullscreen==Some(false)
}
pub fn suspension_is_current(requested:Option<u64>,epoch:u64,eligible:bool)->bool{requested==Some(epoch) && eligible}

// All renderer frames must resolve to this window. An unknown frame vetoes the
// whole renderer, just as MainWindow.BusyTabs.OwnersIfAllEligible does in WPF.
pub fn owners(roots: &[u32], tabs: &[(u32, usize)]) -> Option<Vec<usize>> {
    if roots.is_empty() { return None; }
    let mut result = Vec::new();
    for root in roots {
        let (_, owner) = tabs.iter().find(|(id, _)| *id != 0 && id == root)?;
        if !result.contains(owner) { result.push(*owner); }
    }
    Some(result)
}

#[cfg(test)] mod tests {
    use super::*;
    #[test]fn a_rejected_process_info_request_does_not_latch_sampling(){
        let mut sampling = false;
        assert!(!request_sampling(&mut sampling, || webview_failure()) && !sampling);
        assert!(request_sampling(&mut sampling, || 0) && sampling); // accepted: stays set until the completion handler runs
        let mut calls = 0;
        assert!(!request_sampling(&mut sampling, || { calls += 1; -1 }) && !sampling && calls == 1);
    }
    fn webview_failure() -> i32 { 0x80004005u32 as i32 }
    #[test]fn media_and_capture_veto_both_idle_and_busy_suspension(){
        assert!(media_allows_sleep(false,false,Some(false),Some(false)));
        for (capture,review,audio,fullscreen) in [(true,false,Some(false),Some(false)),(false,true,Some(false),Some(false)),(false,false,Some(true),Some(false)),(false,false,Some(false),Some(true)),(false,false,None,Some(false)),(false,false,Some(false),None)]{
            assert!(!media_allows_sleep(capture,review,audio,fullscreen));
        }
        // A late successful TrySuspend must resume after navigation or a newly active capture.
        assert!(!suspension_is_current(Some(5),6,true));
        assert!(!suspension_is_current(Some(5),5,media_allows_sleep(true,false,Some(false),Some(false))));
        assert!(!suspension_is_current(None,5,true));assert!(suspension_is_current(Some(5),5,true));
    }
    #[test] fn renderer_ownership_is_all_or_nothing() {
        assert_eq!(owners(&[42, 42, 77], &[(42, 0), (77, 1)]), Some(vec![0, 1]));
        assert_eq!(owners(&[42, 999], &[(42, 0)]), None);
        assert_eq!(owners(&[], &[(42, 0)]), None);
        assert_eq!(owners(&[0], &[(0, 0)]), None);
    }
    #[test] fn busy_threshold_requires_three_consecutive_samples() {
        let start = Instant::now(); let mut samples = Samples::default();
        assert!(!samples.runaway(10, 0, start));
        for i in 1..=2 { assert!(!samples.runaway(10, i * 100_000_000, start + Duration::from_secs(i * 10))); }
        assert!(samples.runaway(10, 300_000_000, start + Duration::from_secs(30)));
        assert!(!samples.runaway(10, 300_000_000, start + Duration::from_secs(40)));
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn GetProcessTimes(h: *mut c_void, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

// CPU time of a process in 100 ns units (PROCESS_QUERY_LIMITED_INFORMATION is enough).
pub fn process_cpu(pid: u32) -> Option<u64> {
    unsafe {
        let h = OpenProcess(0x1000, 0, pid);
        if h.is_null() { return None; }
        let (mut c, mut e, mut k, mut u) = (0u64, 0u64, 0u64, 0u64);
        let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0;
        CloseHandle(h);
        ok.then_some(k + u)
    }
}

#[derive(Default)]
pub struct Samples(HashMap<u32, (u64, Instant, i32)>);
impl Samples {
    // Records a renderer's CPU and returns whether it has now been busy for three samples in a row.
    pub fn runaway(&mut self, pid: u32, cpu: u64, now: Instant) -> bool {
        let busy = match self.0.get(&pid) {
            Some(&(last, at, count)) => {
                let elapsed_ms = now.duration_since(at).as_millis().max(1) as f64;
                let percent = (cpu.saturating_sub(last) as f64 / 10_000.0) * 100.0 / elapsed_ms;
                if percent >= BUSY_PERCENT { (count + 1).min(BUSY_SAMPLES) } else { 0 }
            }
            None => 0,
        };
        self.0.insert(pid, (cpu, now, busy));
        busy >= BUSY_SAMPLES
    }
    pub fn reset(&mut self, pid: u32) { if let Some(s) = self.0.get_mut(&pid) { s.2 = 0; } }
    pub fn keep(&mut self, live: &[u32]) { self.0.retain(|pid, _| live.contains(pid)); }
    pub fn clear(&mut self) { self.0.clear(); }
}
