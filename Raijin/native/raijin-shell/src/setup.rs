// Per-user installer and uninstaller (owner decision 2026-11-03; ADR 0054). The setup file is a release's own
// RaijinNative.exe with its signed package appended (zip, raijin-update.json envelope, 24-byte footer), built by
// tools/development/New-NativeSetup.ps1. Started with that payload, the program installs instead of browsing: it verifies the
// envelope with the pinned owner key and the package against the signed size and SHA-256 (the update channel's trust), checks
// the WebView2 Runtime, refuses downgrades, then unpacks with appupdate::apply_package (swap, self-check, rollback) into
// %LOCALAPPDATA%\Programs\Raijin Native and adds a Start menu shortcut and an entry in Windows' installed apps. No
// administrator rights, no default-browser registration, no network. The names differ from the WPF line's (Programs\Raijin,
// Raijin.lnk), so both can be installed side by side. `--uninstall` removes exactly what the installer listed; browsing data
// is kept unless the person asks to remove it. `--quiet` runs without dialogs (owned Sandbox tests, administrators).
use crate::appupdate;
use crate::webview::{wide, Guid, Obj};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

const MAGIC: &[u8; 8] = b"RAIJSETP";
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RaijinNative";
const NAME: &str = "Raijin Native"; // Folder names only (install and data directories); people see DISPLAY.
const DISPLAY: &str = "Raijin";
const HKCU: isize = 0x8000_0001u32 as i32 as isize;
const HKLM: isize = 0x8000_0002u32 as i32 as isize;

#[link(name = "advapi32")] unsafe extern "system" {
    fn RegCreateKeyExW(key: isize, sub: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: *const u8, out: *mut isize, disposition: *mut u32) -> i32;
    fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u32, size: *mut u32) -> i32; // As declared in dark.rs
    fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
    fn RegDeleteKeyW(key: isize, sub: *const u16) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}
#[link(name = "ole32")] unsafe extern "system" { fn CoCreateInstance(clsid: *const Guid, outer: Obj, context: u32, iid: *const Guid, out: *mut Obj) -> i32; }
// Setup's prompts use the same themed dialog as the browser (dialogs.rs).
#[allow(non_snake_case)] unsafe fn MessageBoxW(h: Obj, text: *const u16, caption: *const u16, kind: u32) -> i32 { unsafe { crate::dialogs::message_box(h, text, caption, kind) } }
#[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(name: *const u16, file: Obj, flags: u32) -> Obj; fn GetProcAddress(m: Obj, name: *const u8) -> Obj; }

// --- Payload ---------------------------------------------------------------------------------------------------------------
// (package zip, signed envelope) appended to this program, if any. Reads only the 24-byte footer unless one is present.
pub fn payload() -> Option<(Vec<u8>, Vec<u8>)> {
    let mut f = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
    let total = f.seek(SeekFrom::End(0)).ok()?;
    if total < 24 { return None; }
    let mut footer = [0u8; 24]; f.seek(SeekFrom::End(-24)).ok()?; f.read_exact(&mut footer).ok()?;
    if &footer[16..] != MAGIC { return None; }
    let (zip_len, env_len) = (u64::from_le_bytes(footer[..8].try_into().ok()?), u64::from_le_bytes(footer[8..16].try_into().ok()?));
    if zip_len == 0 || zip_len > 256 << 20 || env_len == 0 || env_len > 128 * 1024 || zip_len + env_len + 24 > total { return None; }
    f.seek(SeekFrom::Start(total - 24 - env_len - zip_len)).ok()?;
    let mut zip = vec![0u8; zip_len as usize]; f.read_exact(&mut zip).ok()?;
    let mut env = vec![0u8; env_len as usize]; f.read_exact(&mut env).ok()?;
    Some((zip, env))
}

// --- Places ---------------------------------------------------------------------------------------------------------------
fn local() -> PathBuf { PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()) }
pub fn install_dir() -> PathBuf { local().join("Programs").join(NAME) }
fn data_dir() -> PathBuf { local().join(NAME) } // main.rs's default profile folder
pub(crate) fn shortcut() -> PathBuf { PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{DISPLAY}.lnk")) }
// Earlier native builds named the Start menu entry "Raijin Native"; it is replaced by "Raijin" and removed on install and uninstall.
fn legacy_shortcut() -> PathBuf { PathBuf::from(std::env::var("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{NAME}.lnk")) }
pub(crate) fn linked(p: &Path) -> bool { std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink() || { use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }) }

// --- Registry --------------------------------------------------------------------------------------------------------------
pub(crate) fn reg_string(root: isize, sub: &str, value: &str) -> Option<String> {
    let mut buf = vec![0u16; 1024]; let mut size = (buf.len() * 2) as u32;
    (unsafe { RegGetValueW(root, wide(sub).as_ptr(), wide(value).as_ptr(), 2, null_mut(), buf.as_mut_ptr() as *mut u32, &mut size) } == 0)
        .then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}
fn installed_version() -> Option<String> { reg_string(HKCU, KEY, "RaijinWireVersion").filter(|v| appupdate::version(v).is_some()) }
fn register(dir: &Path, wire: &str, label: &str) -> bool {
    unsafe {
        let mut key = 0isize;
        if RegCreateKeyExW(HKCU, wide(KEY).as_ptr(), 0, null(), 0, 0x20006, null(), &mut key, null_mut()) != 0 { return false; }
        let exe = dir.join("RaijinNative.exe").to_string_lossy().into_owned();
        let size_kb: u64 = walk_size(dir) / 1024;
        let mut ok = true;
        for (name, text) in [("DisplayName", DISPLAY.to_string()), ("DisplayVersion", label.to_string()), ("Publisher", "Raijin".into()), ("InstallLocation", dir.to_string_lossy().into_owned()),
            ("DisplayIcon", format!("{exe},0")), ("UninstallString", format!("\"{exe}\" --uninstall")), ("QuietUninstallString", format!("\"{exe}\" --uninstall --quiet")), ("RaijinWireVersion", wire.to_string())] {
            let w = wide(&text); ok &= RegSetValueExW(key, wide(name).as_ptr(), 0, 1, w.as_ptr() as *const u8, (w.len() * 2) as u32) == 0;
        }
        for (name, n) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size_kb.min(u32::MAX as u64) as u32)] { ok &= RegSetValueExW(key, wide(name).as_ptr(), 0, 4, &n as *const u32 as *const u8, 4) == 0; }
        RegCloseKey(key); ok
    }
}
// After a self-update the program files are new but setup's uninstall entry still names the old version (Installed apps shows
// the old label, and setup's downgrade check reads the stale wire version). A copy that setup installed refreshes its own entry
// at start, only when something differs; any other copy (development build, portable folder) leaves the registry alone.
fn same_folder(a: &str, b: &Path) -> bool { Path::new(a.trim_end_matches(['\\', '/'])).as_os_str().eq_ignore_ascii_case(b.as_os_str()) }
pub fn refresh_registration() {
    let dir = appupdate::program_dir();
    if !reg_string(HKCU, KEY, "InstallLocation").is_some_and(|l| same_folder(&l, &dir)) { return; }
    let (wire, label) = (appupdate::installed(), appupdate::label());
    if reg_string(HKCU, KEY, "RaijinWireVersion").as_deref() == Some(wire.as_str()) && reg_string(HKCU, KEY, "DisplayVersion").as_deref() == Some(label.as_str()) { return; }
    register(&dir, &wire, &label);
    refresh_icons(&dir);
}
// The first start after an update: the program's embedded icon may have changed, but Explorer keeps showing its cached copy on
// the Start menu, desktop and pinned taskbar shortcuts. Tell the shell the program and its own shortcuts changed so it redraws them.
fn refresh_icons(dir: &Path) {
    #[link(name = "shell32")] unsafe extern "system" { fn SHChangeNotify(event: i32, flags: u32, a: *const u8, b: *const u8); }
    let exe = dir.join("RaijinNative.exe");
    for path in [exe.clone(), shortcut(), desktop_shortcut()] { if path.exists() { unsafe { SHChangeNotify(0x2000, 0x0005 | 0x1000, wide(&path.to_string_lossy()).as_ptr().cast(), null()); } } } // SHCNE_UPDATEITEM, SHCNF_PATHW|SHCNF_FLUSHNOWAIT
    unsafe { SHChangeNotify(0x0800_0000, 0x1000, null(), null()); } // SHCNE_ASSOCCHANGED: refresh icons drawn from the program (pinned taskbar, default-app entries)
}
fn unregister() { unsafe { RegDeleteTreeW(HKCU, wide(KEY).as_ptr()); RegDeleteKeyW(HKCU, wide(KEY).as_ptr()); } }
fn walk_size(dir: &Path) -> u64 { std::fs::read_dir(dir).map(|d| d.flatten().map(|e| match e.metadata() { Ok(m) if m.is_dir() => walk_size(&e.path()), Ok(m) => m.len(), _ => 0 }).sum()).unwrap_or(0) }
// The Evergreen WebView2 Runtime (per-machine or per-user).
fn webview2_present() -> bool {
    const CLIENT: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [(HKLM, format!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{CLIENT}")), (HKLM, format!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{CLIENT}")), (HKCU, format!(r"Software\Microsoft\EdgeUpdate\Clients\{CLIENT}"))]
        .iter().any(|(root, sub)| reg_string(*root, sub, "pv").is_some_and(|v| !v.is_empty() && v != "0.0.0.0"))
}

// --- Start menu shortcut (IShellLinkW + IPersistFile) -------------------------------------------------------------------
fn make_shortcut(target: &Path) -> bool { make_shortcut_at(target, &shortcut()) && { let _ = std::fs::remove_file(legacy_shortcut()); true } }
// The desktop Windows shows, which OneDrive or a policy may have moved out of the user folder.
pub(crate) fn desktop_shortcut() -> PathBuf {
    #[link(name = "shell32")] unsafe extern "system" { fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Obj, path: *mut *mut u16) -> i32; }
    const DESKTOP: Guid = Guid(0xB4BFCC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]);
    let mut p: *mut u16 = null_mut();
    let found = unsafe { let ok = SHGetKnownFolderPath(&DESKTOP, 0, null_mut(), &mut p) >= 0 && !p.is_null(); let s = ok.then(|| { let mut n = 0; while *p.add(n) != 0 { n += 1; } PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, n))) }); crate::webview::CoTaskMemFree(p.cast()); s };
    found.map_or_else(old_desktop_shortcut, |d| d.join(format!("{DISPLAY}.lnk")))
}
// Where earlier versions always put it.
fn old_desktop_shortcut() -> PathBuf { PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("Desktop").join(format!("{DISPLAY}.lnk")) }
pub(crate) fn make_shortcut_at(target: &Path, at: &Path) -> bool {
    unsafe { crate::webview::CoInitializeEx(null_mut(), 2); }
    make_shortcut_with_arguments(target, at, "", "Browse the web with Raijin")
}

pub(crate) fn make_shortcut_with_arguments(target: &Path, at: &Path, arguments: &str, description: &str) -> bool {
    const CLSID_SHELL_LINK: Guid = Guid(0x00021401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_SHELL_LINK_W: Guid = Guid(0x000214F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    const IID_PERSIST_FILE: Guid = Guid(0x0000010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    unsafe {
        let mut link: Obj = null_mut();
        if CoCreateInstance(&CLSID_SHELL_LINK, null_mut(), 1, &IID_SHELL_LINK_W, &mut link) < 0 || link.is_null() { return false; }
        let (exe, dir) = (wide(&target.to_string_lossy()), wide(&target.parent().unwrap_or(target).to_string_lossy()));
        if crate::webview::call!(link, 20, fn(*const u16), exe.as_ptr()) < 0 // SetPath
            || crate::webview::call!(link, 9, fn(*const u16), dir.as_ptr()) < 0 // SetWorkingDirectory
            || crate::webview::call!(link, 11, fn(*const u16), wide(arguments).as_ptr()) < 0 // SetArguments
            || crate::webview::call!(link, 7, fn(*const u16), wide(description).as_ptr()) < 0 // SetDescription
            || crate::webview::call!(link, 17, fn(*const u16, i32), exe.as_ptr(), 0) < 0 // SetIconLocation
        {
            crate::webview::release(link);
            return false;
        }
        let saved = match crate::webview::query_interface(link, &IID_PERSIST_FILE) {
            Some(file) => { let _ = std::fs::create_dir_all(at.parent().unwrap()); let ok = crate::webview::call!(file, 6, fn(*const u16, i32), wide(&at.to_string_lossy()).as_ptr(), 1) >= 0; crate::webview::release(file); ok }
            None => false,
        };
        crate::webview::release(link); saved
    }
}


// --- Dialogs (Task Dialog from Common Controls 6, message box fallback) -------------------------------------------------
#[repr(C, packed(1))] struct Button { id: i32, text: *const u16 }
#[repr(C, packed(1))] struct Config {
    size: u32, parent: Obj, instance: Obj, flags: u32, common: u32, title: *const u16, icon: *const u16, main: *const u16, content: *const u16,
    buttons: u32, button_list: *const Button, default_button: i32, radios: u32, radio_list: *const Button, default_radio: i32,
    verification: *const u16, expanded: *const u16, expanded_control: *const u16, collapsed_control: *const u16, footer_icon: *const u16, footer: *const u16,
    callback: usize, data: isize, width: u32,
}
// Returns (pressed id, verification checked). `buttons`: (id, label); id 2 is Cancel. icon: -3 information, -2 error.
fn dialog(main: &str, content: &str, buttons: &[(i32, &str)], verification: Option<&str>, icon: isize) -> (i32, bool) {
    let (t, m, c) = (wide(&format!("{DISPLAY} setup")), wide(main), wide(content));
    let labels: Vec<Vec<u16>> = buttons.iter().map(|b| wide(b.1)).collect();
    let list: Vec<Button> = buttons.iter().zip(&labels).map(|(b, l)| Button { id: b.0, text: l.as_ptr() }).collect();
    let v = verification.map(wide);
    unsafe {
        let module = LoadLibraryExW(wide("comctl32.dll").as_ptr(), null_mut(), 0x800);
        let f = if module.is_null() { null_mut() } else { GetProcAddress(module, b"TaskDialogIndirect\0".as_ptr()) };
        if !f.is_null() {
            let td: unsafe extern "system" fn(*const Config, *mut i32, *mut i32, *mut i32) -> i32 = std::mem::transmute(f);
            let cfg = Config { size: std::mem::size_of::<Config>() as u32, parent: null_mut(), instance: null_mut(), flags: 0x8 | 0x0100_0000, common: 0, title: t.as_ptr(), icon: icon as u16 as usize as *const u16, // MAKEINTRESOURCE(TD_*_ICON)
                main: m.as_ptr(), content: c.as_ptr(), buttons: list.len() as u32, button_list: list.as_ptr(), default_button: buttons.first().map_or(0, |b| b.0), radios: 0, radio_list: null(), default_radio: 0,
                verification: v.as_ref().map_or(null(), |v| v.as_ptr()), expanded: null(), expanded_control: null(), collapsed_control: null(), footer_icon: null(), footer: null(), callback: 0, data: 0, width: 0 };
            let (mut pressed, mut checked) = (0i32, 0i32);
            if td(&cfg, &mut pressed, null_mut(), &mut checked) >= 0 { return (pressed, checked != 0); } // TDF_ALLOW_DIALOG_CANCELLATION|TDF_SIZE_TO_CONTENT
        }
        let ask = buttons.len() > 1;
        let r = MessageBoxW(null_mut(), wide(&format!("{main}\n\n{content}")).as_ptr(), t.as_ptr(), if ask { 0x1 } else { 0 } | if icon == -2 { 0x10 } else { 0x40 });
        (if ask && r != 1 { 2 } else { buttons.first().map_or(1, |b| b.0) }, false)
    }
}

// --- Install ---------------------------------------------------------------------------------------------------------------
// Exit codes: 0 installed or already installed, 2 cancelled, 3 not genuine, 4 no WebView2 Runtime, 5 newer installed,
// 6 Raijin still open, 7 could not install, 8 setup file and package differ.
pub fn install_main(zip: Vec<u8>, envelope: Vec<u8>, args: &[String]) -> i32 {
    let quiet = args.iter().any(|a| a == "--quiet");
    crate::net::LOOPBACK_TESTS.store(crate::net::test_hooks(args.iter().any(|a| a == "--test-open-file")), std::sync::atomic::Ordering::Relaxed);
    let fail = |code: i32, main: &str, detail: &str| { if !quiet { dialog(main, detail, &[(1, "Close")], None, -2); } code };
    let (repository, spki) = appupdate::trust();
    let m = match appupdate::verify(&envelope, &repository, &spki, appupdate::now()).and_then(|m| appupdate::check_package(&m, &zip).map(|_| m)) {
        Ok(m) => m, Err(e) => return fail(3, "This Raijin setup file can't be trusted.", &format!("{e} Download Raijin again from its official release page.")),
    };
    if m.version != appupdate::installed() { return fail(8, "This Raijin setup file is damaged.", "The installer and the package inside it are different versions. Download Raijin again."); }
    if !webview2_present() { return fail(4, "Raijin needs the WebView2 Runtime.", "It is part of current Windows versions. Install the Evergreen WebView2 Runtime, then run this setup again."); }
    let (dir, label) = (install_dir(), appupdate::label());
    let current = installed_version().filter(|_| dir.join("RaijinNative.exe").is_file());
    match current.as_deref().map(|v| appupdate::version(v).cmp(&appupdate::version(&m.version))) {
        Some(std::cmp::Ordering::Greater) => return fail(5, "A newer Raijin is already installed.", "Nothing was changed."),
        Some(std::cmp::Ordering::Equal) => {
            // Running setup again repairs the entries a first install could not create.
            if !shortcut().is_file() || reg_string(HKCU, KEY, "UninstallString").is_none() { let exe = dir.join("RaijinNative.exe"); register(&dir, &m.version, &label); make_shortcut(&exe); }
            if !quiet && dialog(&format!("Raijin {label} is already installed."), "Open it from the Start menu, or here.", &[(1, "Open Raijin"), (2, "Close")], None, -3).0 == 1 { let _ = std::process::Command::new(dir.join("RaijinNative.exe")).spawn(); }
            return 0;
        }
        _ => {}
    }
    // Raijin must be closed: its files are replaced. Set up by hand it closes Raijin itself (no "close it, then retry" questions).
    // Interactive setup, and `--progress` (the update bridge), show a progress window so nobody is left guessing; `--quiet` alone is silent.
    let progress = !quiet || args.iter().any(|a| a == "--progress");
    let launch = !quiet || args.iter().any(|a| a == "--launch");
    let first_install = current.is_none();
    let exe = dir.join("RaijinNative.exe");
    let (dir2, exe2, version, sequence, label2) = (dir.clone(), exe.clone(), m.version.clone(), m.sequence, label.clone());
    let work = move || -> Result<(), (i32, String)> {
        let dir = dir2;
        if !quiet { appupdate::stop_processes_in(&dir); }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(if quiet { 60 } else { 5 });
        while !appupdate::processes_in(&dir).is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(250)); }
        if !appupdate::processes_in(&dir).is_empty() { return Err((6, "Raijin is still running and could not be closed. Nothing was changed.".into())); }
        if linked(&dir) || std::fs::create_dir_all(&dir).is_err() { return Err((7, "Its program folder could not be created.".into())); }
        // Nothing tries a setup run again later, unlike a background update.
        if let Err((e, retry)) = appupdate::apply_package(&dir, zip) { return Err((7, if retry { "Some of Raijin's files are in use, so nothing was changed. Restart the PC, then run this setup again.".into() } else { e })); }
        appupdate::record_sequence(&{ let d = data_dir(); let _ = std::fs::create_dir_all(&d); d }, sequence); // An older update can never be offered afterwards
        if !register(&dir, &version, &label2) || !make_shortcut(&exe2) { return Err((7, "Raijin was installed, but the Start menu entry or the uninstall entry could not be created. Run setup again to repair it.".into())); }
        let _ = crate::defaultbrowser::register(&exe2); // Lists Raijin under Windows' Default apps; never replaces another program's keys
        let _ = create_update_task(&exe2); // Best effort: without it Raijin still checks while it is open, and re-creates it at start-up
        // Like the WPF setup: the desktop link is made once, on a first interactive install (a person who deletes it is not given it back).
        if first_install && !quiet { let link = desktop_shortcut(); if !link.exists() && !old_desktop_shortcut().exists() { let _ = make_shortcut_at(&exe2, &link); } }
        if launch { let _ = std::process::Command::new(&exe2).spawn(); } // Raijin opens the moment the install is done
        Ok(())
    };
    let result = if progress {
        let outcome = std::sync::Arc::new(std::sync::Mutex::new(None));
        let sink = outcome.clone();
        let code = unsafe { crate::uninstall_ui::run_install(!first_install, !quiet, move || match work() {
            Ok(()) => 0,
            Err((code, detail)) => { if let Ok(mut d) = crate::uninstall_ui::DETAIL.lock() { *d = detail.clone(); } *sink.lock().unwrap() = Some((code, detail)); code }
        }) };
        let failed = outcome.lock().unwrap().take();
        match failed { Some(f) => Err(f), None if code == 0 => Ok(()), None => Err((code, String::new())) }
    } else { work() };
    match result { Ok(()) => 0, Err((code, _)) => code }
}

// --- Uninstall -------------------------------------------------------------------------------------------------------------
// `--uninstall [--quiet] [--remove-data]` from Windows' installed apps: confirms, then hands over to a copy of this program in
// %TEMP% (a running program can't delete its own folder), which waits for Raijin to close and removes only listed files.
// Exit codes: 0 removed (or handed over), 2 cancelled, 6 Raijin still open, 7 not an installed copy.
pub fn uninstall_main(args: &[String]) -> i32 {
    let quiet = args.iter().any(|a| a == "--quiet");
    let dir = install_dir();
    if args.iter().any(|a| a == "--uninstall-worker") {
        if let Some(pid) = args.iter().position(|a| a == "--wait-pid").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok()) { appupdate::wait_for(pid, 30_000); }
        if args.iter().any(|a| a == "--ui") { // The WPF-style window: ask, remove with progress, show the result
            let dir2 = dir.clone();
            // No dialogs from the worker (the window reports the result); a short wait, then the failed page offers Force close.
            let _ = unsafe { crate::uninstall_ui::run(move |data, force| remove_with(&dir2, data, true, force, 10)) };
            return 0;
        }
        return remove(&dir, args.iter().any(|a| a == "--remove-data"), quiet);
    }
    if !dir.join("RaijinNative.exe").is_file() || installed_version().is_none() { if !quiet { dialog("Raijin isn't installed for this Windows user.", "Nothing was changed.", &[(1, "Close")], None, -3); } return 7; }
    let remove_data = args.iter().any(|a| a == "--remove-data");
    let ui = !quiet && !args.iter().any(|a| a == "--remove-data");
    // The copy cannot delete itself: each uninstall clears the ones earlier runs left (one still running stays).
    for old in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() { let n = old.file_name(); let n = n.to_string_lossy(); if n.strip_prefix("raijin-native-uninstall-").and_then(|n| n.strip_suffix(".exe")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) { let _ = std::fs::remove_file(old.path()); } }
    let worker = std::env::temp_dir().join(format!("raijin-native-uninstall-{}.exe", std::process::id()));
    if std::env::current_exe().ok().and_then(|e| std::fs::copy(e, &worker).ok()).is_none() { return remove(&dir, remove_data, quiet); }
    let mut c = std::process::Command::new(&worker);
    c.args(["--uninstall", "--uninstall-worker", "--wait-pid", &std::process::id().to_string()]);
    if quiet { c.arg("--quiet"); } if remove_data { c.arg("--remove-data"); }
    if ui { c.arg("--ui"); }
    if c.spawn().is_err() { return remove(&dir, remove_data, quiet); }
    0
}
// --- Background update checks (ADR 0057) -------------------------------------------------------------------------------------
// Like Chrome's and Edge's updaters, but with no service and no resident process: one per-user Task Scheduler entry (no
// administrator rights; the current user, least privilege, hidden) starts `RaijinNative.exe --background-update` at sign-in and
// every five hours, and runs a missed start as soon as the PC is available, so Raijin stays current even when it is closed.
const TASK: &str = "Raijin Native Update";
fn schtasks(args: &[&std::ffi::OsStr]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(std::env::var("SystemRoot").map(|r| PathBuf::from(r).join(r"System32\schtasks.exe")).unwrap_or_else(|_| "schtasks.exe".into()))
        .args(args).creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}
fn xml_escape(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }
fn task_xml(exe: &Path, user: &str) -> String {
    let (exe, user) = (xml_escape(&exe.to_string_lossy()), xml_escape(user));
    format!("<?xml version=\"1.0\" encoding=\"UTF-16\"?>\n<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\n <Triggers>\n  <LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId><Delay>PT2M</Delay></LogonTrigger>\n  <TimeTrigger><StartBoundary>2026-01-01T00:00:00</StartBoundary><Enabled>true</Enabled><Repetition><Interval>PT5H</Interval></Repetition></TimeTrigger>\n </Triggers>\n <Principals><Principal id=\"Author\"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\n <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><StartWhenAvailable>true</StartWhenAvailable><ExecutionTimeLimit>PT15M</ExecutionTimeLimit><Hidden>true</Hidden></Settings>\n <Actions Context=\"Author\"><Exec><Command>{exe}</Command><Arguments>--background-update</Arguments></Exec></Actions>\n</Task>\n")
}
pub fn create_update_task(exe: &Path) -> bool {
    let user = format!("{}\\{}", std::env::var("USERDOMAIN").unwrap_or_default(), std::env::var("USERNAME").unwrap_or_default());
    if user.len() < 3 { return false; }
    let file = std::env::temp_dir().join(format!("raijin-update-task-{}.xml", std::process::id()));
    let mut bytes: Vec<u8> = vec![0xFF, 0xFE]; for u in task_xml(exe, &user).encode_utf16() { bytes.extend_from_slice(&u.to_le_bytes()); }
    let ok = std::fs::write(&file, bytes).is_ok() && schtasks(&["/Create".as_ref(), "/F".as_ref(), "/TN".as_ref(), TASK.as_ref(), "/XML".as_ref(), file.as_os_str()]);
    let _ = std::fs::remove_file(&file); ok
}
fn delete_update_task() { let _ = schtasks(&["/Delete".as_ref(), "/F".as_ref(), "/TN".as_ref(), TASK.as_ref()]); }
// A copy installed by an older setup, or whose task was removed, gets it back once per start-up (installed copies only).
pub fn ensure_update_task() {
    if installed_version().is_none() || std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).as_deref() != Some(install_dir().as_path()) { return; }
    if schtasks(&["/Query".as_ref(), "/TN".as_ref(), TASK.as_ref()]) { return; }
    let _ = create_update_task(&install_dir().join("RaijinNative.exe"));
}
// Browsing data the person asked to delete could not all be deleted: the last page says so instead of claiming it is gone.
pub(crate) static DATA_LEFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) const DATA_LEFT_TEXT: &str = "Some of your browsing data is still in use and couldn't be deleted. Restart the PC, then delete the folder %LOCALAPPDATA%\\Raijin\u{A0}Native.";
fn remove(dir: &Path, remove_data: bool, quiet: bool) -> i32 { remove_with(dir, remove_data, quiet, false, if quiet { 60 } else { 10 }) }
// `force`: the person chose Force close after Raijin could not be closed normally; every process of the folder is ended at once.
fn remove_with(dir: &Path, remove_data: bool, quiet: bool, force: bool, wait_secs: u64) -> i32 {
    if force { appupdate::force_stop_processes_in(dir); } else { appupdate::stop_processes_in(dir); } // Closes Raijin by itself
    let mut deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_secs);
    loop {
        while !appupdate::processes_in(dir).is_empty() && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(250)); }
        if appupdate::processes_in(dir).is_empty() { break; }
        if quiet { return 6; }
        match dialog("Close Raijin to continue.", "Raijin is still running. Close its windows and choose Try again, or choose Force close to end Raijin now (tabs that weren't saved may be lost).", &[(1, "Try again"), (3, "Force close"), (2, "Cancel")], None, -3).0 {
            1 => { appupdate::stop_processes_in(dir); }
            3 => { appupdate::force_stop_processes_in(dir); }
            _ => return 6,
        }
        deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    }
    if linked(dir) { return 7; }
    // Only what the installer listed, the list itself and update work folders; anything else someone put there stays.
    let listed: Vec<String> = std::fs::read_to_string(dir.join(".raijin-files")).unwrap_or_default().lines().map(str::trim).filter(|n| !n.is_empty() && !n.contains(['/', '\\', ':']) && *n != "." && *n != "..").map(String::from).collect();
    for n in listed.iter().map(String::as_str).chain([".raijin-files", ".raijin-update-new", ".raijin-update-old", ".raijin-update-journal", ".raijin-update-pending"]) {
        let p = dir.join(n);
        let _ = if linked(&p) { std::fs::remove_file(&p).or_else(|_| std::fs::remove_dir(&p)) } else if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
    }
    let _ = std::fs::remove_dir(dir); // Only when empty
    let _ = std::fs::remove_file(shortcut()); let _ = std::fs::remove_file(legacy_shortcut()); let _ = std::fs::remove_file(desktop_shortcut()); let _ = std::fs::remove_file(old_desktop_shortcut());
    if let Some(start) = shortcut().parent() { remove_site_app_shortcuts(&start.join("Raijin Site Apps")); }
    delete_update_task();
    crate::defaultbrowser::unregister(dir);
    unregister();
    let data = data_dir();
    if remove_data && data.is_dir() && !linked(&data) {
        // The engine's last processes can hold a file for a moment after Raijin closed.
        for _ in 0..20 { if std::fs::remove_dir_all(&data).is_ok() || !data.exists() { break; } std::thread::sleep(std::time::Duration::from_millis(250)); }
    }
    let left = remove_data && data.exists(); DATA_LEFT.store(left, std::sync::atomic::Ordering::Relaxed);
    if !quiet { dialog("Raijin was removed.", if left { DATA_LEFT_TEXT } else if remove_data { "Its browsing data was deleted too." } else { "Your browsing data was kept." }, &[(1, "Close")], None, -3); }
    0
}

// Site app shortcuts made by 0.9.9.29 and earlier no longer have a program to start, so uninstall takes them away too: only files named the way Raijin
// names them, "<name> (Raijin <8 + 16 hex>).lnk"; the folder goes only when nothing else is left in it.
fn is_site_app_shortcut(name: &str) -> bool {
    name.strip_suffix(").lnk").and_then(|n| n.rsplit_once(" (Raijin ")).is_some_and(|(label, key)| !label.is_empty() && key.len() == 24 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn remove_site_app_shortcuts(folder: &Path) {
    if linked(folder) { return; }
    let Ok(files) = std::fs::read_dir(folder) else { return; };
    for file in files.flatten() {
        if file.file_type().is_ok_and(|t| t.is_file()) && file.file_name().to_str().is_some_and(is_site_app_shortcut) { let _ = std::fs::remove_file(file.path()); }
    }
    let _ = std::fs::remove_dir(folder); // Only when empty
}

#[cfg(test)] mod tests {
    #[test] fn uninstall_removes_only_raijin_site_app_shortcuts() {
        assert!(super::is_site_app_shortcut("Mail (Raijin 0123abcd0123456789abcdef).lnk"));
        for other in ["Mail.lnk", "Mail (Raijin 0123abcd).lnk", " (Raijin 0123abcd0123456789abcdef).lnk", "Mail (Raijin 0123abcd0123456789abcdeg).lnk", "Mail (Raijin 0123abcd0123456789abcdef).txt"] { assert!(!super::is_site_app_shortcut(other), "{other}"); }
        let dir = std::env::temp_dir().join(format!("raijin-site-app-uninstall-{}", std::process::id())).join("Raijin Site Apps");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Mail (Raijin 0123abcd0123456789abcdef).lnk"), b"x").unwrap();
        std::fs::write(dir.join("Notes.lnk"), b"x").unwrap();
        super::remove_site_app_shortcuts(&dir);
        assert!(dir.join("Notes.lnk").is_file() && !dir.join("Mail (Raijin 0123abcd0123456789abcdef).lnk").exists(), "someone else's file stays, so does the folder");
        std::fs::remove_file(dir.join("Notes.lnk")).unwrap();
        std::fs::write(dir.join("Docs (Raijin 89abcdef0123456789abcdef).lnk"), b"x").unwrap();
        super::remove_site_app_shortcuts(&dir);
        assert!(!dir.exists(), "an emptied folder is removed");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
    #[test] fn only_the_installed_folder_refreshes_its_uninstall_entry() {
        let dir = std::path::Path::new(r"C:\Users\A\AppData\Local\Programs\Raijin Native");
        assert!(super::same_folder(r"c:\users\a\appdata\local\programs\raijin native\", dir) && super::same_folder(r"C:\Users\A\AppData\Local\Programs\Raijin Native", dir));
        assert!(!super::same_folder(r"C:\Users\A\Downloads\Raijin Native", dir) && !super::same_folder("", dir));
    }
    #[test] fn the_update_task_runs_the_installed_program_per_user_at_sign_in_and_every_five_hours() {
        let x = super::task_xml(std::path::Path::new(r"C:\Users\A&B\Programs\Raijin Native\RaijinNative.exe"), r"PC\A&B");
        for part in ["<LogonTrigger>", "<Interval>PT5H</Interval>", "<StartWhenAvailable>true", "<RunLevel>LeastPrivilege</RunLevel>", "A&amp;B\\Programs\\Raijin Native\\RaijinNative.exe", "<Arguments>--background-update</Arguments>", "<UserId>PC\\A&amp;B</UserId>"] { assert!(x.contains(part), "{part}"); }
        assert!(!x.contains("HighestAvailable") && !x.contains("S4U") && !x.contains("Password"));
    }
    #[test] fn task_dialog_config_has_the_windows_size() { assert_eq!(std::mem::size_of::<super::Config>(), 160); assert_eq!(std::mem::size_of::<super::Button>(), 12); }
}
