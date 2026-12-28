// Translation preparation (WPF TranslatePageAsync, first half): makes the engine and the language files for one
// direction available on this PC. A direction already installed is used with no network at all; otherwise, once the
// person has agreed, Mozilla's file list is read and the missing files are downloaded and verified on a worker thread.
// Progress and the outcome are kept for the UI (and the fixture state file); the UI thread is never blocked.
use crate::translation_models::{Catalog, File, Pair, Store};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub enum Status { Idle, Working(String), Ready { pairs: Vec<Pair>, engine: File, local: bool }, Failed(String) }
pub static STATUS: Mutex<Status> = Mutex::new(Status::Idle);
pub fn status() -> Status { STATUS.lock().map(|s| s.clone()).unwrap_or(Status::Idle) }
// The direction the current status is about: a job that was stopped while its files were downloading can still finish, and must not answer for the next one.
static DIRECTION: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));
pub fn is_for(from: &str, to: &str) -> bool { DIRECTION.lock().is_ok_and(|d| d.0 == from && d.1 == to) }
fn set(s: Status) { if let Ok(mut g) = STATUS.lock() { *g = s; } }

// Rough size for the consent question, as WPF: ~35 MB per direction through English, twice when pivoting, plus ~5 MB
// for the engine the first time.
pub fn estimate_mb(from: &str, to: &str, data: &std::path::Path) -> u64 { (if from == "en" || to == "en" { 35 } else { 70 }) + if Store::new(data).stored_bytes() == 0 { 5 } else { 0 } }

// Uses an installed direction, or (consented) downloads it, always on a worker thread: checking the fingerprints of an installed language reads
// some 60 MB, and doing that on the UI thread stopped the window for a moment on every page in that language. `notify` runs on the worker when done.
pub fn prepare(data: PathBuf, from: String, to: String, consented: bool, notify: impl FnOnce() + Send + 'static) {
    if matches!(status(), Status::Working(_)) { return; }
    let store = Store::new(&data);
    if let Ok(mut d) = DIRECTION.lock() { *d = (from.clone(), to.clone()); }
    set(Status::Working("Checking the language files\u{2026}".into()));
    std::thread::spawn(move || {
        if let Some((pairs, engine)) = store.try_local(&from, &to) { set(Status::Ready { pairs, engine, local: true }); notify(); return; }
        if !consented { set(Status::Failed(if store.installed(&from, &to) { "The downloaded language files are damaged. Remove them, then translate again." } else { "Nothing was downloaded." }.into())); notify(); return; }
        set(Status::Working("Reading Mozilla's language list\u{2026}".into()));
        let result = (|| -> Result<(Vec<Pair>, File), String> {
            let catalog = Catalog::fetch()?;
            let pairs = catalog.pairs(&from, &to)?; let engine = catalog.engine()?;
            let files: Vec<File> = pairs.iter().flat_map(|p| p.files.clone()).chain(Some(engine.clone())).collect();
            store.ensure(&files, &mut |done, total| if total > 0 { set(Status::Working(format!("Downloading language files from Mozilla (one time)\u{2026} {}% of {} MB", done * 100 / total, (total / 1_048_576).max(1)))); })?;
            store.remember(&from, &to, &pairs, &engine)?;
            Ok((pairs, engine))
        })();
        set(match result { Ok((pairs, engine)) => Status::Ready { pairs, engine, local: false }, Err(e) => Status::Failed(e) });
        notify();
    });
}
pub fn describe() -> String {
    match status() { Status::Idle => "idle".into(), Status::Working(s) => format!("working:{s}"), Status::Ready { pairs, local, .. } => format!("ready:{}:{}", if local { "local" } else { "downloaded" }, pairs.iter().map(|p| format!("{}>{}", p.from, p.to)).collect::<Vec<_>>().join(",")), Status::Failed(e) => format!("failed:{e}") }
}
