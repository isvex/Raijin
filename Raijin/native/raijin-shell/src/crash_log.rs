// What ended the browser, and a clean end (ADR 0106). The shell is built with `panic = "abort"`, so a panic closes every tab at once.
// Windows Error Reporting then holds the dead process, for minutes on some PCs, and with it the names that say "this profile is
// open": reopening Raijin at once gave one empty tab instead of the saved ones. So a crash is recorded here and the process ends
// itself at once. One line per crash goes to `crash-log.txt` in the profile: time, version, and the source line (a panic) or the
// exception code and offset (a fault). Never the panic's message: it can quote page text or an address. Nothing is sent anywhere.
// The crash path allocates nothing and takes no lock: the heap may be what broke.
use crate::webview::Obj;
use std::{ffi::c_void, io::Write, path::Path, ptr::{null, null_mut}, sync::{OnceLock, atomic::{AtomicBool, Ordering}}};

const NAME: &str = "crash-log.txt";
const KEEP: usize = 20;
const EXIT_CODE: u32 = 0xC000_0409; // What Windows reports for an abort

#[repr(C)] struct ExceptionRecord { code: u32, flags: u32, next: *mut c_void, address: usize }
#[repr(C)] struct ExceptionPointers { record: *const ExceptionRecord, context: *mut c_void }
#[link(name = "kernel32")] unsafe extern "system" {
    fn SetUnhandledExceptionFilter(filter: unsafe extern "system" fn(*const ExceptionPointers) -> i32) -> *mut c_void;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: Obj, disposition: u32, flags: u32, template: Obj) -> Obj;
    fn WriteFile(file: Obj, bytes: *const u8, count: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    fn GetCurrentProcess() -> Obj;
    fn TerminateProcess(process: Obj, code: u32) -> i32;
    fn Sleep(ms: u32);
    fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut Obj) -> i32;
}

static FILE: OnceLock<Vec<u16>> = OnceLock::new();
static ENDING: AtomicBool = AtomicBool::new(false);

pub fn install(data: &Path) {
    let path = data.join(NAME);
    trim(&path);
    let _ = FILE.set(crate::wide(&path.to_string_lossy()));
    std::panic::set_hook(Box::new(|info| {
        end(|line| match info.location() { Some(l) => { let _ = write!(line, "{}:{}", l.file(), l.line()); } None => { let _ = write!(line, "unknown"); } });
    }));
    unsafe { SetUnhandledExceptionFilter(fault); }
}
unsafe extern "system" fn fault(info: *const ExceptionPointers) -> i32 {
    unsafe {
        let record = &*(*info).record;
        let mut module: Obj = null_mut();
        GetModuleHandleExW(0x4 | 0x2, record.address as *const u16, &mut module); // From an address, without counting a reference
        let own = module == crate::GetModuleHandleW(null());
        end(|line| { let _ = write!(line, "{} {:08x} at {:x}", if own { "Raijin" } else { "library" }, record.code, record.address.wrapping_sub(module as usize)); });
        1
    }
}
// Records the first crash and ends the process; a second thread that crashes meanwhile waits for that.
fn end(describe: impl FnOnce(&mut &mut [u8])) {
    unsafe {
        if ENDING.swap(true, Ordering::SeqCst) { Sleep(5000); }
        let mut text = [0u8; 256];
        let used = compose(&mut text, crate::maintenance::now(), describe);
        if let Some(path) = FILE.get() {
            let file = CreateFileW(path.as_ptr(), 0x4, 7, null_mut(), 4, 0x80, null_mut()); // FILE_APPEND_DATA, shared, OPEN_ALWAYS
            if file as isize != -1 { let mut n = 0; WriteFile(file, text.as_ptr(), used as u32, &mut n, null_mut()); }
        }
        TerminateProcess(GetCurrentProcess(), EXIT_CODE);
    }
}
fn compose(text: &mut [u8; 256], time: u64, describe: impl FnOnce(&mut &mut [u8])) -> usize {
    let room = text.len() - 1;
    let mut rest = &mut text[..room];
    let _ = write!(rest, "{time}\t{}\t", env!("CARGO_PKG_VERSION"));
    describe(&mut rest);
    let used = room - rest.len();
    text[used] = b'\n';
    used + 1
}
// At start, never while crashing: keeps the newest entries; an oversized or unreadable file is started again.
fn trim(path: &Path) {
    let Ok(size) = std::fs::metadata(path).map(|m| m.len()) else { return };
    let text = (size <= 64 * 1024).then(|| std::fs::read_to_string(path).ok()).flatten();
    let Some(text) = text else { let _ = std::fs::remove_file(path); return };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() > KEEP { let _ = std::fs::write(path, lines[lines.len() - KEEP..].join("\n") + "\n"); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn an_entry_is_one_bounded_line() {
        let mut text = [0u8; 256];
        let n = compose(&mut text, 29, |l| { let _ = write!(l, "src\\main.rs:7"); });
        assert_eq!(std::str::from_utf8(&text[..n]).unwrap(), format!("29\t{}\tsrc\\main.rs:7\n", env!("CARGO_PKG_VERSION")));
        let n = compose(&mut text, 29, |l| { let _ = write!(l, "{}", "x".repeat(1000)); });
        assert!(n == 256 && text[255] == b'\n');
    }
    #[test] fn only_the_newest_entries_are_kept() {
        let path = std::env::temp_dir().join(format!("raijin-crash-log-{}-{}", std::process::id(), crate::motion::now_us()));
        trim(&path); assert!(!path.exists());
        std::fs::write(&path, (0..30).map(|n| format!("{n}\n")).collect::<String>()).unwrap(); trim(&path);
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.lines().count() == KEEP && kept.starts_with("10\n") && kept.ends_with("29\n"));
        std::fs::write(&path, vec![b'x'; 70_000]).unwrap(); trim(&path); assert!(!path.exists());
    }
}
