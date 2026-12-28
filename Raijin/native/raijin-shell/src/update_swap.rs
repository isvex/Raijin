//! Same-volume program replacement. The executable is published last, in a single rename.
use std::{fs, io::{self, Write}, path::Path};

pub const EXE: &str = "RaijinNative.exe";
pub const FILES: &str = ".raijin-files";
pub const NEW: &str = ".raijin-update-new";
const OLD: &str = ".raijin-update-old";
const JOURNAL: &str = ".raijin-update-journal";
const PENDING: &str = ".raijin-update-pending";
const LIMIT: usize = 3 * 1024 * 1024;
type Handle = *mut std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(attributes: Handle, owner: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(handle: Handle, timeout: u32) -> u32;
    fn ReleaseMutex(handle: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> Handle;
}

struct Guard(Handle);
impl Drop for Guard {
    fn drop(&mut self) { unsafe { ReleaseMutex(self.0); CloseHandle(self.0); } }
}
fn lock(dir: &Path) -> io::Result<(Guard, bool)> {
    let path = dir.canonicalize()?;
    let key = crate::external::profile_key(&path);
    if key.is_empty() { return Err(io::Error::other("Could not identify Raijin's program folder.")); }
    let name = crate::webview::wide(&format!("Global\\Raijin.Update.{key}"));
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle.is_null() { return Err(io::Error::last_os_error()); }
    let first = unsafe { WaitForSingleObject(handle, 0) };
    if matches!(first, 0 | 0x80) { return Ok((Guard(handle), false)); }
    if first == 0x102 && matches!(unsafe { WaitForSingleObject(handle, 60_000) }, 0 | 0x80) {
        return Ok((Guard(handle), true));
    }
    unsafe { CloseHandle(handle); }
    Err(io::Error::other("Raijin's program folder is busy."))
}

pub fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() < 256 && !name.ends_with([' ', '.'])
        && !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control)
        && !name.to_ascii_lowercase().starts_with(".raijin-")
}

fn rename(from: &Path, to: &Path, replace: bool) -> io::Result<()> {
    let from = crate::webview::wide(&from.to_string_lossy());
    let to = crate::webview::wide(&to.to_string_lossy());
    for _ in 0..10 {
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8 | u32::from(replace)) } != 0 { return Ok(()); }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Err(io::Error::last_os_error())
}
fn remove(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
fn write_atomic(dir: &Path, name: &str, text: &str) -> io::Result<()> {
    let tmp = dir.join(PENDING);
    remove(&tmp)?;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    rename(&tmp, &dir.join(name), true)
}

#[derive(Debug, PartialEq)]
struct Entry { name: String, had_old: bool, install: bool }
#[derive(Debug, PartialEq)]
struct Journal { publish: bool, entries: Vec<Entry> }
impl Journal {
    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let publish = match lines.next()? { "swap-v1" => false, "publish-v1" => true, _ => return None };
        let mut names = std::collections::HashSet::new();
        let entries = lines.map(|line| {
            let (flags, name) = line.split_once('\t')?;
            if !plain_name(name) || !names.insert(name.to_ascii_lowercase()) { return None; }
            let (had_old, install) = match flags { "01" => (false, true), "10" => (true, false), "11" => (true, true), _ => return None };
            Some(Entry { name: name.into(), had_old, install })
        }).collect::<Option<Vec<_>>>()?;
        (entries.len() <= 20_000 && entries.iter().any(|e| e.install && e.name == EXE)).then_some(Self { publish, entries })
    }
    fn save(&self, dir: &Path) -> io::Result<()> {
        let mut text = if self.publish { "publish-v1\n" } else { "swap-v1\n" }.to_string();
        for entry in &self.entries {
            text.push_str(&format!("{}{}\t{}\n", u8::from(entry.had_old), u8::from(entry.install), entry.name));
        }
        write_atomic(dir, JOURNAL, &text)
    }
}

fn recover(dir: &Path) -> io::Result<()> {
    let (old, new, journal) = (dir.join(OLD), dir.join(NEW), dir.join(JOURNAL));
    if !journal.exists() {
        // A release prior to the journal could leave the executable solely in its backup.
        if !dir.join(EXE).is_file() && old.join(EXE).is_file() {
            let mut entries = fs::read_dir(&old)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(|entry| entry.file_name() == EXE); // Restore the executable last.
            for item in entries {
                let name = item.file_name();
                let name = name.to_str().filter(|n| plain_name(n)).ok_or_else(|| io::Error::other("Invalid update backup entry."))?;
                let target = dir.join(name);
                remove(&target)?;
                rename(&item.path(), &target, false)?;
            }
        }
        return Ok(());
    }
    let text = crate::maintenance::read_bounded(&journal, LIMIT).map_err(io::Error::other)?;
    let plan = Journal::decode(std::str::from_utf8(&text).map_err(io::Error::other)?)
        .ok_or_else(|| io::Error::other("Invalid program update journal."))?;
    if plan.publish && !new.join(EXE).exists() && dir.join(EXE).is_file() {
        // The checked executable made it into place. Finish recording the installed files.
        let installed = plan.entries.iter().filter(|e| e.install).map(|e| e.name.as_str()).collect::<Vec<_>>().join("\n");
        write_atomic(dir, FILES, &(installed + "\n"))?;
        remove(&old)?;
        remove(&new)?;
        return remove(&journal);
    }
    for entry in plan.entries.iter().filter(|e| e.name != EXE) {
        let (saved, current) = (old.join(&entry.name), dir.join(&entry.name));
        if saved.exists() {
            remove(&current)?;
            rename(&saved, &current, false)?;
        } else if !entry.had_old {
            remove(&current)?;
        }
    }
    // Once rollback completes, the backups are empty and the original executable is still in place.
    remove(&journal)?;
    remove(&old)?;
    remove(&new)
}

/// True when an update replaced the program while this launch waited, so it must start again from the new file. Launches that only
/// met another starting window (several windows restored at once) go on: each used to start a second process and quit.
pub fn startup(dir: &Path) -> io::Result<bool> {
    let (_guard, waited) = lock(dir)?;
    recover(dir)?;
    Ok(waited && file_version(&dir.join(EXE)) != running_version()) // read under the guard; an unreadable version counts as replaced
}
fn running_version() -> Option<[u16; 3]> {
    let mut parts = env!("CARGO_PKG_VERSION").split('.').map(|p| p.parse().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}
// The version resource of a program file; every published change has a higher one.
fn file_version(path: &Path) -> Option<[u16; 3]> {
    type Size = unsafe extern "system" fn(*const u16, *mut u32) -> u32;
    type Read = unsafe extern "system" fn(*const u16, u32, u32, *mut u8) -> i32;
    type Query = unsafe extern "system" fn(*const u8, *const u16, *mut *const u32, *mut u32) -> i32;
    unsafe {
        let module = LoadLibraryExW(crate::webview::wide("version.dll").as_ptr(), std::ptr::null_mut(), 0x800); // System32 only
        if module.is_null() { return None; }
        let find = |name: &[u8]| { let f = GetProcAddress(module, name.as_ptr()); (!f.is_null()).then_some(f) };
        let size: Size = std::mem::transmute(find(b"GetFileVersionInfoSizeW\0")?);
        let read: Read = std::mem::transmute(find(b"GetFileVersionInfoW\0")?);
        let query: Query = std::mem::transmute(find(b"VerQueryValueW\0")?);
        let path = crate::webview::wide(&path.to_string_lossy()); let mut unused = 0;
        let n = size(path.as_ptr(), &mut unused); if n == 0 { return None; }
        let mut data = vec![0u8; n as usize]; if read(path.as_ptr(), 0, n, data.as_mut_ptr()) == 0 { return None; }
        let (mut info, mut len) = (std::ptr::null::<u32>(), 0u32);
        if query(data.as_ptr(), crate::webview::wide("\\").as_ptr(), &mut info, &mut len) == 0 || info.is_null() || len < 16 { return None; }
        let word = |i: usize| info.add(i).read_unaligned(); // VS_FIXEDFILEINFO: signature, structure version, file version high and low
        (word(0) == 0xFEEF_04BD).then(|| [(word(2) >> 16) as u16, word(2) as u16, (word(3) >> 16) as u16])
    }
}

pub fn apply(dir: &Path, zip: &[u8], top: &[String], check: impl FnOnce(&Path) -> bool) -> Result<(), (String, bool)> {
    let fail = |message: &str, retry| (message.to_string(), retry);
    let (_guard, _) = lock(dir).map_err(|_| fail("Raijin's program folder is busy.", true))?;
    recover(dir).map_err(|_| fail("An interrupted update could not be recovered.", true))?;
    let (new, old) = (dir.join(NEW), dir.join(OLD));
    for folder in [&new, &old] {
        remove(folder).map_err(|_| fail("Raijin's program folder could not be prepared.", true))?;
    }
    crate::zip::extract(zip, &new).map_err(|_| fail("The update could not be unpacked; Raijin was left unchanged.", true))?;
    if !crate::appupdate::processes_in(dir).is_empty() {
        let _ = remove(&new);
        return Err(fail("Raijin launched during the update. The update will be tried again.", true));
    }
    if !check(&new) {
        let _ = remove(&new);
        return Err(fail("The new version did not start correctly, so Raijin was left unchanged.", false));
    }
    let mut entries: Vec<_> = top.iter().map(|name| Entry { name: name.clone(), had_old: dir.join(name).exists(), install: true }).collect();
    if let Ok(files) = crate::maintenance::read_bounded(&dir.join(FILES), LIMIT) && let Ok(text) = std::str::from_utf8(&files) {
        for name in text.lines().take(10_000).map(str::trim).filter(|n| plain_name(n)) {
            if dir.join(name).exists() && !entries.iter().any(|e| e.name.eq_ignore_ascii_case(name)) {
                entries.push(Entry { name: name.into(), had_old: true, install: false });
            }
        }
    }
    let mut journal = Journal { publish: false, entries };
    fs::create_dir(&old).and_then(|()| journal.save(dir)).map_err(|_| fail("The update journal could not be prepared.", true))?;
    let swapped = (|| -> io::Result<()> {
        for entry in journal.entries.iter().filter(|e| e.name != EXE) {
            let current = dir.join(&entry.name);
            if entry.had_old { rename(&current, &old.join(&entry.name), false)?; }
            if entry.install { rename(&new.join(&entry.name), &current, false)?; }
        }
        if !crate::appupdate::processes_in(dir).is_empty() {
            return Err(io::Error::other("Raijin launched during the update."));
        }
        journal.publish = true;
        journal.save(dir)?;
        rename(&new.join(EXE), &dir.join(EXE), true)
    })();
    if swapped.is_err() {
        recover(dir).map_err(|_| fail("The update stopped part-way and will recover on the next start.", true))?;
        return Err(fail("Raijin's files were in use; the update will be tried again.", true));
    }
    // Publication succeeded. Recovery can finish inventory cleanup if interrupted here.
    let _ = recover(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_swap_restores_the_prior_files_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("raijin-update-swap-{}", std::process::id()));
        fs::create_dir_all(dir.join(OLD)).unwrap();
        fs::create_dir(dir.join(NEW)).unwrap();
        fs::write(dir.join(EXE), "old exe").unwrap();
        fs::write(dir.join(NEW).join(EXE), "new exe").unwrap();
        fs::write(dir.join(OLD).join("asset.txt"), "old asset").unwrap();
        fs::write(dir.join("asset.txt"), "new asset").unwrap();
        fs::write(dir.join("added.txt"), "new entry").unwrap();
        let journal = Journal::decode("publish-v1\n11\tRaijinNative.exe\n11\tasset.txt\n01\tadded.txt\n").unwrap();
        assert!(Journal::decode("swap-v1\n11\t..\\junk\n").is_none());
        journal.save(&dir).unwrap();
        recover(&dir).unwrap();
        recover(&dir).unwrap();
        assert_eq!(fs::read_to_string(dir.join(EXE)).unwrap(), "old exe");
        assert_eq!(fs::read_to_string(dir.join("asset.txt")).unwrap(), "old asset");
        assert!(!dir.join("added.txt").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_program_file_s_version_is_read_and_a_missing_one_counts_as_replaced() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(file_version(&Path::new(&windows).join("System32").join("kernel32.dll")).is_some_and(|v| v[0] >= 6)); // Windows tells programs without its newest manifest 6.2
        assert!(running_version().is_some());
        assert_eq!(file_version(&std::env::temp_dir().join("raijin-no-such-program.exe")), None);
    }

    #[test]
    fn launch_waits_for_another_threads_program_folder_guard() {
        let dir = std::env::temp_dir().join(format!("raijin-update-guard-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (guard, _) = lock(&dir).unwrap();
        let (ready, received) = std::sync::mpsc::channel();
        let launch = std::thread::spawn({
            let dir = dir.clone();
            move || { ready.send(startup(&dir)).unwrap(); }
        });
        assert!(received.recv_timeout(std::time::Duration::from_millis(150)).is_err());
        drop(guard);
        assert!(received.recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap());
        launch.join().unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
