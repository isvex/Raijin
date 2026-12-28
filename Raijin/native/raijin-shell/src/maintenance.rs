// On-demand WPF maintenance worker. No resident CLR, arbitrary publisher URLs,
// private-mode worker, or parsing/list compilation on the UI/request hot path.
use std::path::{Path, PathBuf};
use std::io::Read;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::process::{Child, Command, Stdio};
use std::os::windows::{fs::MetadataExt, process::CommandExt};

const LIMIT: usize = 16 * 1024 * 1024;
const HEADER: usize = 108;
pub fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }
fn effective_next(next: u64, snapshot_next: u64, checked: u64, time: u64) -> u64 {
    let candidate = next.max(snapshot_next);
    if checked > time || candidate > time.saturating_add(6 * 3600) { time } else { candidate }
}
pub fn read_bounded(path: &Path, maximum: usize) -> Result<Vec<u8>, String> {
    for parent in path.ancestors() {
        if let Ok(meta) = std::fs::symlink_metadata(parent) {
            if meta.file_attributes() & 0x400 != 0 { return Err("Reparse point refused".into()); }
        }
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    // Sized from the file, so a 7 MB list is not copied again and again while the buffer grows.
    let mut bytes = Vec::with_capacity(file.metadata().map_or(0, |m| m.len() as usize).min(maximum) + 1);
    file.take(maximum as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > maximum { return Err("File bound".into()); } Ok(bytes)
}
#[derive(Clone)]
pub struct Snapshot { pub rules: Vec<u8>, pub easy: u64, pub privacy: u64, pub checked: u64, pub next: u64 }
impl Snapshot {
    pub fn parse(bytes: Vec<u8>, floors: (u64,u64), time: u64) -> Option<Self> {
        if bytes.len() < HEADER || &bytes[..8] != b"RAIJIN02" { return None; }
        let number = |i| u64::from_le_bytes(bytes[i..i+8].try_into().unwrap());
        let (easy, privacy, checked, next) = (number(8),number(16),number(24),number(32));
        let count = u32::from_le_bytes(bytes[40..44].try_into().ok()?) as usize;
        if count == 0 || count > LIMIT || bytes.len() != HEADER + count || easy < floors.0 || privacy < floors.1 ||
            easy < 202001010000 || privacy < 202001010000 { return None; }
        let expected = std::str::from_utf8(&bytes[44..108]).ok()?;
        if !crate::protection::sha256_hex_joined(&bytes[..44], &bytes[HEADER..]).eq_ignore_ascii_case(expected) { return None; }
        std::str::from_utf8(&bytes[HEADER..]).ok()?;
        let next = if checked > time { time.saturating_add(next.saturating_sub(checked).min(6 * 3600)) }
            else { next.min(time.saturating_add(6 * 3600)) };
        let mut rules = bytes; rules.drain(..HEADER); rules.shrink_to_fit();
        Some(Self { rules, easy, privacy, checked: checked.min(time), next })
    }
}
pub fn snapshot(data: &Path, floors: (u64,u64), allow_backup: bool) -> Option<Snapshot> {
    let names=if allow_backup { &(["native-rules.snapshot", "native-rules.snapshot.bak"])[..] } else { &(["native-rules.snapshot"])[..] };
    for name in names {
        let path = data.join("NativeFilters").join(name);
        if let Ok(bytes) = read_bounded(&path, LIMIT + HEADER) {
            if let Some(s) = Snapshot::parse(bytes, floors, now()) { return Some(s); }
        }
    } None
}
pub fn number(json: &str, key: &str) -> Option<u64> {
    let (_, tail) = json.split_once(&format!("\"{key}\""))?;
    let digits = tail.trim_start().strip_prefix(':')?.trim_start();
    let count = digits.bytes().take_while(|b| b.is_ascii_digit()).count();
    if count == 0 { return None; } digits[..count].parse().ok()
}
pub fn floors(provenance: &str) -> (u64,u64) {
    let seed = provenance.split("\"version\"").skip(1).filter_map(|tail| {
        number(&format!("{{\"version\"{tail}"), "version")
    }).min().unwrap_or(202610140052);
    (number(provenance,"easyList").unwrap_or(seed), number(provenance,"easyPrivacy").unwrap_or(seed))
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn GetProcessTimes(p: *mut std::ffi::c_void, creation: *mut u64, exit: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}
// The worker is this very program started with --maintenance (ADR 0056): it needs no separate helper, runtime or manifest, and
// verifies on start that its parent is this executable (same path, same creation time) and exits when the parent does.
fn worker(_dir: &Path, data: &Path) -> Result<Child,String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let (mut creation,mut exit,mut kernel,mut user) = (0u64,0u64,0u64,0u64);
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation,&mut exit,&mut kernel,&mut user) } == 0 { return Err("Parent identity".into()); }
    let mut c = Command::new(exe);
    c.arg("--maintenance").arg("--normal-data-dir").arg(data).arg("--parent").arg(std::process::id().to_string()).arg("--parent-start").arg(creation.to_string());
    if crate::net::loopback_tests() { c.arg("--test-open-file"); } // Owned tests: the loopback publisher stand-in
    // No window, and below-normal priority: rebuilding the filters never competes with pages, typing or a game for the processor.
    c.creation_flags(0x0800_0000 | 0x0000_4000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map_err(|e| e.to_string())
}

// What a rewritten snapshot brought: a new engine, or only new versions and times for the rules already in use (most hourly checks), which need no
// second engine, however briefly.
enum Loaded { Engine(crate::SendEngine), Same(u64, u64, u64, u64) }
fn load(dir: &Path, data: &Path, floors: (u64, u64), write_cache: bool, active: &str) -> Option<Loaded> {
    if let Some(s) = snapshot(data, floors, false) { if crate::protection::sha256_hex(&s.rules).eq_ignore_ascii_case(active) { return Some(Loaded::Same(s.easy, s.privacy, s.checked, s.next)); } }
    crate::protection::Engine::load(dir, data, Some(floors), write_cache).ok().map(|e| Loaded::Engine(crate::SendEngine(e)))
}
// The same lists with an earlier check time (another profile copy, a restored file) never replace what is in use.
pub fn older(current: &crate::protection::Engine, easy: u64, privacy: u64, checked: u64) -> bool {
    easy == current.easy.get() && privacy == current.privacy.get() && current.checked_at.get() <= now() && checked < current.checked_at.get()
}

pub struct State {
    private: bool, dir: PathBuf, data: PathBuf, next: u64, after: Instant,
    job: Option<std::thread::JoinHandle<Result<Child,String>>>, child: Option<(Child,Instant)>,
    loading: Option<std::thread::JoinHandle<Option<Loaded>>>,
    observed: Option<(SystemTime,u64)>, pub deferred: bool, pub outdated: bool,
}
impl State {
    pub fn new(private: bool, dir: PathBuf, data: PathBuf) -> Self {
        let observed=std::fs::metadata(data.join("NativeFilters/native-rules.snapshot")).ok().and_then(|m|m.modified().ok().map(|t|(t,m.len())));
        Self { private,dir,data,next:0,after:Instant::now()+Duration::from_secs(10),job:None,child:None,loading:None,observed,deferred:false,outdated:false }
    }
    pub fn tick(&mut self, current: &crate::protection::Engine) -> Option<crate::protection::Engine> {
        let time = now();
        self.next = effective_next(self.next, current.next_check.get(), current.checked_at.get(), time);
        if let Some(loading)=self.loading.take() {
            if loading.is_finished() {
                let late=|checked:u64|checked==0 || now().saturating_sub(checked)>6*3600;
                match loading.join().ok().flatten() {
                    Some(Loaded::Engine(e))=>{ self.next=e.0.next_check.get();self.deferred|=late(e.0.checked_at.get());return Some(e.0); }
                    Some(Loaded::Same(easy,privacy,checked,next))=>{
                        self.next=next;self.deferred|=late(checked);
                        if older(current,easy,privacy,checked) { crate::maintenance_trace("older-cache-refused"); }
                        else { current.easy.set(easy);current.privacy.set(privacy);current.checked_at.set(checked);current.next_check.set(next);crate::maintenance_trace(&format!("active-rules={}",current.rules_hash)); }
                    }
                    None=>{}
                }
            } else { self.loading=Some(loading); }
        }
        if let Some(job)=self.job.take() {
            if job.is_finished() {
                match job.join().ok().and_then(Result::ok) {
                    Some(child)=>{crate::maintenance_trace(&format!("worker-started={}",child.id()));self.child=Some((child,Instant::now()));},
                    None=>{crate::maintenance_trace("worker-refused");self.deferred=true;}
                }
            } else { self.job=Some(job); }
        }
        if let Some((mut child,started))=self.child.take() {
            match child.try_wait() {
                Ok(Some(status))=>{ crate::maintenance_trace(&format!("worker-exit={}",status.code().unwrap_or(-1)));self.deferred=!status.success();self.outdated=status.code()==Some(6); },
                _ if started.elapsed()>crate::filtermaint::WORKER_TIMEOUT+Duration::from_secs(10)=>{ let _=child.kill();let _=child.wait();self.deferred=true; },
                _=>self.child=Some((child,started)),
            }
        }
        let path=self.data.join("NativeFilters/native-rules.snapshot");
        if let Ok(m)=std::fs::metadata(path) {
            if let Ok(time)=m.modified() {
                let fingerprint=(time,m.len());
                if self.observed!=Some(fingerprint) && self.loading.is_none() {
                    self.observed=Some(fingerprint);
                    let dir=self.dir.clone();let data=self.data.clone();let floors=(current.easy.get(),current.privacy.get());let write_cache=!self.private;let active=current.rules_hash.clone();
                    self.loading=Some(std::thread::spawn(move || load(&dir,&data,floors,write_cache,&active)));
                }
            }
        }
        // A private host may read shared public rules, but never starts a worker
        // or writes attempt/cadence/cache state.
        if !self.private && Instant::now()>=self.after && time>=self.next && self.job.is_none() && self.child.is_none() && self.loading.is_none() {
            self.after=Instant::now()+Duration::from_secs(3600);
            let dir=self.dir.clone();let data=self.data.clone();
            self.job=Some(std::thread::spawn(move || worker(&dir,&data)));
        }
        None
    }
    pub fn stop(&mut self) {
        if let Some(job)=self.job.take() { if let Ok(Ok(child))=job.join(){self.child=Some((child,Instant::now()));} }
        if let Some((mut child,_))=self.child.take(){let _=child.kill();let _=child.wait();}
        if let Some(loading)=self.loading.take(){let _=loading.join();}
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn a_running_browser_reschedules_after_the_wall_clock_moves_back() {
        assert_eq!(effective_next(100_000, 100_000, 60_000, 1_000), 1_000);
        assert_eq!(effective_next(1500, 1700, 900, 1000), 1700);
    }
    fn envelope(rules: &[u8]) -> Vec<u8> {
        let mut b=b"RAIJIN02".to_vec();for n in [202611010000u64,202611010000,100,200]{b.extend(n.to_le_bytes());}
        b.extend((rules.len() as u32).to_le_bytes());let mut signed=b.clone();signed.extend(rules);
        b.extend(crate::protection::sha256_hex(&signed).as_bytes());b.extend(rules);b
    }
    #[test] fn snapshot_integrity_versions_and_bounds() {
        let b=envelope(b"||ads.test^\n");assert!(Snapshot::parse(b.clone(),(202611010000,202611010000),200).is_some());
        let mut bad=b.clone();bad[24]^=1;assert!(Snapshot::parse(bad,(0,0),200).is_none());
        assert!(Snapshot::parse(b.clone(),(202611020000,0),200).is_none());
        assert!(Snapshot::parse(b[..b.len()-1].to_vec(),(0,0),200).is_none());
        let mut tail=b.clone();tail.push(0);assert!(Snapshot::parse(tail,(0,0),200).is_none());
        assert!(Snapshot::parse(envelope(&[]),(0,0),200).is_none());
    }
    #[test] fn provenance_floors_are_not_guessed_from_hashes() {
        assert_eq!(floors("{\"sources\":[{\"version\":202610140052},{\"version\":202610150000}]}"),(202610140052,202610140052));
        assert_eq!(floors("{\"easyList\":202611010001,\"easyPrivacy\":202611010002}"),(202611010001,202611010002));
    }
}
