// Per-user default-browser registration (WPF Raijin.Updater Shell.RegisterBrowser / DefaultBrowser; ADR 0060): written by the
// installer next to its Start menu entry so Windows lists "Raijin Native" under Default apps, and removed by the uninstaller.
// Keys carry an owner marker (the install folder); another program's keys are never replaced. UserChoice is never written:
// making Raijin the default stays the person's choice in Windows Settings, which Raijin only opens.
use crate::win32::ShellExecuteW;
use crate::webview::wide;
use std::path::Path;
use std::ptr::{null, null_mut};

const NAME: &str = "Raijin Native"; // Registry value name only
const DISPLAY: &str = "Raijin"; // What Windows shows under Default apps
const CLIENT: &str = r"Software\Clients\StartMenuInternet\Raijin Native";
const CAPABILITIES: &str = r"Software\Clients\StartMenuInternet\Raijin Native\Capabilities";
const URL_PROG: &str = "RaijinNative.URL";
const FILE_PROG: &str = "RaijinNative.File";
const REGISTERED: &str = r"Software\RegisteredApplications";
const USER_CHOICE: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice";
const OWNER: &str = "RaijinOwner";
const FILE_TYPES: [&str; 4] = [".htm", ".html", ".xhtml", ".pdf"];
const HKCU: isize = 0x8000_0001u32 as i32 as isize;

#[link(name = "advapi32")] unsafe extern "system" {
    fn RegCreateKeyExW(key: isize, sub: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: *const u8, out: *mut isize, disposition: *mut u32) -> i32;
    fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut u32, size: *mut u32) -> i32;
    fn RegDeleteTreeW(key: isize, sub: *const u16) -> i32;
    fn RegDeleteKeyValueW(key: isize, sub: *const u16, value: *const u16) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}
#[link(name = "shell32")] unsafe extern "system" {
    fn SHChangeNotify(event: i32, flags: u32, a: *const u8, b: *const u8);
}

fn get(sub: &str, value: &str) -> Option<String> {
    unsafe {
        let mut buf = vec![0u16; 1024]; let mut size = (buf.len() * 2) as u32;
        (RegGetValueW(HKCU, wide(sub).as_ptr(), if value.is_empty() { null() } else { wide(value).as_ptr() }, 2, null_mut(), buf.as_mut_ptr() as *mut u32, &mut size) == 0)
            .then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
    }
}
fn set(sub: &str, value: &str, text: &str) -> bool {
    unsafe {
        let mut key = 0isize;
        if RegCreateKeyExW(HKCU, wide(sub).as_ptr(), 0, null(), 0, 0x20006, null(), &mut key, null_mut()) != 0 { return false; }
        let w = wide(text); let ok = RegSetValueExW(key, if value.is_empty() { null() } else { wide(value).as_ptr() }, 0, 1, w.as_ptr() as *const u8, (w.len() * 2) as u32) == 0;
        RegCloseKey(key); ok
    }
}

// Windows lists the browser under Default apps when its capabilities are registered.
pub fn registered() -> bool { get(REGISTERED, NAME).as_deref() == Some(CAPABILITIES) }
pub fn is_default() -> bool { get(USER_CHOICE, "ProgId").as_deref() == Some(URL_PROG) }
// File types Raijin handles whose Windows choice belongs to another program (WPF DefaultBrowser.FileTypesElsewhere).
// A type with no recorded choice is not "elsewhere".
fn file_types_elsewhere() -> Vec<&'static str> {
    FILE_TYPES.iter().copied().filter(|t| get(&format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{t}\UserChoice"), "ProgId").is_some_and(|p| p != FILE_PROG)).collect()
}
// Settings tile text for the current state, matching WPF: (title, help).
pub fn tile_text() -> (String, &'static str) {
    if !is_default() { return ("Make Raijin default".into(), "Use Raijin for links and files"); }
    let elsewhere = if registered() { file_types_elsewhere() } else { Vec::new() };
    if elsewhere.is_empty() { ("Default browser".into(), "Raijin opens your links") }
    // A short menu name (a list of every type was cut off: "Open HTM and HTML and ..."); the subtitle says how Windows asks.
    else if elsewhere.len() == 1 { (format!("Open .{} files here", elsewhere[0].trim_start_matches('.').to_lowercase()), "Windows asks once per file type") }
    else { ("Open web files here".into(), "Windows asks once per file type") }
}

fn owned_by(sub: &str, dir: &str) -> bool { match get(sub, OWNER) { Some(o) => o.eq_ignore_ascii_case(dir), None => get(sub, "").is_none() } } // absent keys are free to create
// Best effort; returns false (and changes nothing) when keys of another program are in the way.
pub fn register(exe: &Path) -> bool {
    let dir = exe.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let (exe_s, icon) = (exe.to_string_lossy().into_owned(), format!("\"{}\",0", exe.display()));
    for path in [CLIENT, &format!(r"Software\Classes\{URL_PROG}"), &format!(r"Software\Classes\{FILE_PROG}")] { if !owned_by(path, &dir) { return false; } }
    if let Some(v) = get(REGISTERED, NAME) { if v != CAPABILITIES { return false; } }
    let mut ok = true;
    ok &= set(CLIENT, "", DISPLAY); ok &= set(CLIENT, OWNER, &dir);
    ok &= set(CAPABILITIES, "ApplicationName", DISPLAY); ok &= set(CAPABILITIES, "ApplicationDescription", "Fast, private web browser with built-in ad blocking"); ok &= set(CAPABILITIES, "ApplicationIcon", &icon);
    ok &= set(&format!(r"{CAPABILITIES}\URLAssociations"), "http", URL_PROG); ok &= set(&format!(r"{CAPABILITIES}\URLAssociations"), "https", URL_PROG);
    for t in FILE_TYPES { ok &= set(&format!(r"{CAPABILITIES}\FileAssociations"), t, FILE_PROG); }
    ok &= set(&format!(r"{CAPABILITIES}\StartMenu"), "StartMenuInternet", NAME);
    ok &= set(&format!(r"{CLIENT}\DefaultIcon"), "", &icon); ok &= set(&format!(r"{CLIENT}\shell\open\command"), "", &format!("\"{exe_s}\""));
    for (prog, label, verb) in [(URL_PROG, "Raijin URL", "--open-url"), (FILE_PROG, "Raijin Document", "--open-file")] {
        let key = format!(r"Software\Classes\{prog}");
        ok &= set(&key, "", label); if prog == URL_PROG { ok &= set(&key, "URL Protocol", ""); } ok &= set(&key, OWNER, &dir);
        ok &= set(&format!(r"{key}\Application"), "ApplicationName", DISPLAY); ok &= set(&format!(r"{key}\Application"), "ApplicationIcon", &icon);
        ok &= set(&format!(r"{key}\DefaultIcon"), "", &icon); ok &= set(&format!(r"{key}\shell\open\command"), "", &format!("\"{exe_s}\" {verb} \"%1\""));
    }
    ok &= set(REGISTERED, NAME, CAPABILITIES);
    unsafe { SHChangeNotify(0x0800_0000, 0, null(), null()); } // SHCNE_ASSOCCHANGED: let Windows refresh its app lists
    ok
}
// Removes exactly what `register` wrote, and only when this install folder owns it.
pub fn unregister(dir: &Path) {
    let dir = dir.to_string_lossy().into_owned();
    unsafe {
        if get(REGISTERED, NAME).as_deref() == Some(CAPABILITIES) && get(CLIENT, OWNER).is_some_and(|o| o.eq_ignore_ascii_case(&dir)) { RegDeleteKeyValueW(HKCU, wide(REGISTERED).as_ptr(), wide(NAME).as_ptr()); }
        for path in [CLIENT.to_string(), format!(r"Software\Classes\{URL_PROG}"), format!(r"Software\Classes\{FILE_PROG}")] { if get(&path, OWNER).is_some_and(|o| o.eq_ignore_ascii_case(&dir)) { RegDeleteTreeW(HKCU, wide(&path).as_ptr()); } }
        SHChangeNotify(0x0800_0000, 0, null(), null());
    }
}
// Opens Windows' Default apps page for Raijin Native; the person confirms there.
pub fn request() { unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("ms-settings:defaultapps?registeredAppUser=Raijin%20Native").as_ptr(), null(), null(), 1); } }

#[cfg(test)] mod tests {
    #[test] fn registration_names_are_distinct_from_wpf() { assert!(super::CLIENT.ends_with("Raijin Native") && super::URL_PROG != "Raijin.URL" && super::FILE_PROG != "Raijin.File"); }
}
