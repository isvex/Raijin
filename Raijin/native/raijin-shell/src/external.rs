// Links Windows hands to Raijin (a link clicked in Discord, mail or any app with Raijin as the default browser) and local
// documents opened with it (WPF ExternalLaunch). Accepted: one http/https link (--open-url <link>, or the link alone) or
// one existing local .html/.htm/.xhtml/.pdf (--open-file <path>); nothing else, never with --private. When a normal window
// already uses this profile the link is handed to it (WM_COPYDATA, keyed to the profile), retried while that window is
// still starting; if no window takes it in time this process opens it itself, so a click is never lost. WPF's single-
// connection pipe could drop a link clicked while another was being handed over or the window was starting.
use crate::{app, net::Sha256, webview::{wide, Obj}};
use std::path::Path;
use std::ptr::null_mut;

const TAG: usize = 0x524A_4E31; // "RJN1"
const MAX: usize = 8192;

pub fn normalize(v: &str) -> Option<String> {
    if v.is_empty() || v.len() > MAX || v.chars().any(|c| c.is_control() || c.is_whitespace() || "\"\\<>".contains(c)) { return None; }
    let lower = v.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    (!host.is_empty() && !host.starts_with(':') && host.chars().all(|c| c.is_ascii_alphanumeric() || "-.:[]_".contains(c))).then(|| v.to_string())
}
// An existing document on a local drive, as a file: URL.
pub fn local_file(path: &str) -> Option<String> {
    if path.is_empty() || path.len() > 2048 || path.chars().any(char::is_control) || path.starts_with("\\\\") || path.starts_with("//") { return None; }
    let p = Path::new(path);
    if !p.is_absolute() || !p.is_file() { return None; }
    let ext = p.extension()?.to_str()?.to_ascii_lowercase();
    if !["html", "htm", "xhtml", "pdf"].contains(&ext.as_str()) { return None; }
    let full = std::fs::canonicalize(p).ok()?; let s = full.to_str()?.trim_start_matches(r"\\?\");
    if s.starts_with("UNC\\") || !s.as_bytes().get(1).is_some_and(|b| *b == b':') { return None; }
    if unsafe { GetDriveTypeW(wide(&s[..3]).as_ptr()) } == 4 { return None; } // DRIVE_REMOTE
    Some(format!("file:///{}", s.replace('\\', "/").chars().map(|c| match c { ' ' => "%20".into(), '%' => "%25".into(), '#' => "%23".into(), '?' => "%3F".into(), c => c.to_string() }).collect::<String>()))
}
// What the command line asks to open, or an error for a malformed request.
pub fn parse(args: &[String]) -> Result<Option<String>, String> {
    let at = |flag: &str| args.iter().position(|a| a == flag);
    let refuse = || Err("Raijin can open one web link (http or https) or one local .html, .htm, .xhtml or .pdf document.".to_string());
    // The links and documents Windows hands over are launched by the registered handler as exactly `exe --open-url <link>` or
    // `exe --open-file <path>` (defaultbrowser.rs). Anything else after the verb is refused in the normal build: a link that smuggles
    // a quote into the handler's command line could otherwise append flags (a different --data-dir, test switches). Owned test
    // builds (fault-injection) keep accepting extra flags so the harness can name a disposable profile.
    if (at("--open-url").is_some() || at("--open-file").is_some()) && !cfg!(feature = "fault-injection") && args.len() != 3 { return refuse(); }
    let found = if let Some(i) = at("--open-url") { args.get(i + 1).and_then(|v| normalize(v)) .map(Some).ok_or(())}
        else if let Some(i) = at("--open-file") { args.get(i + 1).and_then(|v| local_file(v)).map(Some).ok_or(()) }
        else if let [_, link] = args && !link.starts_with("--") && link.contains(':') { normalize(link).or_else(|| local_file(link)).map(Some).ok_or(()) }
        else { Ok(None) };
    match found { Err(()) => refuse(), Ok(Some(_)) if args.iter().any(|a| a == "--private") => refuse(), Ok(v) => Ok(v) }
}
pub fn profile_key(data: &Path) -> String {
    let path = std::path::absolute(data).unwrap_or(data.to_path_buf()).to_string_lossy().trim_end_matches('\\').to_uppercase();
    Sha256::new().and_then(|mut h| { h.update(path.as_bytes())?; h.hex() }).map(|h| h[..20].to_string()).unwrap_or_default()
}
#[repr(C)] struct CopyData { tag: usize, bytes: u32, data: *const u16 }
#[link(name = "user32")] unsafe extern "system" {
    fn FindWindowExW(parent: Obj, after: Obj, class: *const u16, title: *const u16) -> Obj;
    fn SendMessageTimeoutW(h: Obj, msg: u32, w: usize, l: isize, flags: u32, ms: u32, result: *mut usize) -> isize;
    fn GetWindowThreadProcessId(h: Obj, pid: *mut u32) -> u32;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
    fn IsIconic(h: Obj) -> i32;
    fn SetForegroundWindow(h: Obj) -> i32;
}
#[link(name = "kernel32")] unsafe extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn CreateFileW(path: *const u16, access: u32, share: u32, security: Obj, disposition: u32, flags: u32, template: Obj) -> Obj;
    fn CloseHandle(h: Obj) -> i32;
}
// No other Raijin window holds this profile (every normal window keeps native-profile.lease open while it runs).
pub fn profile_free(data: &Path) -> bool {
    unsafe {
        let h = CreateFileW(wide(&data.join("native-profile.lease").to_string_lossy()).as_ptr(), 0x80000000, 0, null_mut(), 4, 0x80, null_mut());
        if h as isize == -1 { return false; } CloseHandle(h); true
    }
}
// At start-up with a link: hand it to a running window of this profile, retrying for a while if that window is still
// starting. False when this process should open it itself.
pub fn hand_over(data: &Path, url: &str) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !profile_free(data) {
        if forward(data, url) { return true; }
        if std::time::Instant::now() > until { return false; }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    false
}
// Hands the link to a normal window of this profile; true when one took it.
pub fn forward(data: &Path, url: &str) -> bool {
    let payload: Vec<u16> = format!("{}\n{url}", profile_key(data)).encode_utf16().collect();
    let cds = CopyData { tag: TAG, bytes: (payload.len() * 2) as u32, data: payload.as_ptr() };
    let class = wide("RaijinNativeShell");
    unsafe {
        let mut h = null_mut();
        loop {
            h = FindWindowExW(null_mut(), h, class.as_ptr(), std::ptr::null()); if h.is_null() { return false; }
            let mut pid = 0; GetWindowThreadProcessId(h, &mut pid); if pid == std::process::id() { continue; }
            AllowSetForegroundWindow(pid); // The click gave this process the right to bring a window forward; pass it on.
            let mut answer = 0usize;
            if SendMessageTimeoutW(h, 0x004A, 0, &cds as *const CopyData as isize, 0x2 | 0x8, 5000, &mut answer) != 0 && answer == 1 { return true; } // WM_COPYDATA, SMTO_ABORTIFHUNG|SMTO_NOTIMEOUTIFNOTHUNG
        }
    }
}
// Another Raijin process handed over a link: a normal window of the same profile opens it in a new tab and comes forward.
pub unsafe fn received(l: isize) -> isize {
    unsafe {
        let cds = &*(l as *const CopyData);
        if cds.tag != TAG || cds.bytes as usize > (MAX + 64) * 2 || cds.bytes % 2 != 0 || cds.data.is_null() || app().preferences.private { return 0; }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(cds.data, cds.bytes as usize / 2));
        let Some((key, link)) = text.split_once('\n') else { return 0 };
        if key != profile_key(&app().data) { return 0; }
        let Some(url) = normalize(link).or_else(|| link.strip_prefix("file:///").and_then(|_| local_file_url(link))) else { return 0 };
        crate::new_tab(Some(url));
        if IsIconic(app().main) != 0 { crate::ShowWindow(app().main, 9); } // SW_RESTORE
        SetForegroundWindow(app().main);
        1
    }
}
// A file: URL another Raijin process already validated is checked again here against the disk.
pub(crate) fn local_file_url(url: &str) -> Option<String> {
    let path = url.strip_prefix("file:///")?.replace("%20", " ").replace("%23", "#").replace("%3F", "?").replace("%25", "%").replace('/', "\\");
    local_file(&path)
}

#[cfg(test)] mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> { v.iter().map(|x| x.to_string()).collect() }
    #[test] fn only_one_web_link_or_local_document_is_accepted() {
        assert_eq!(normalize("https://example.com/a?b=1#c").as_deref(), Some("https://example.com/a?b=1#c"));
        for bad in ["javascript:alert(1)", "file:///C:/x.exe", "https://", "https:// example.com", "https://exa mple.com", "ftp://example.com", "https://a\"b", "http://:80/", "https://exa\\mple.com"] { assert!(normalize(bad).is_none(), "{bad}"); }
        assert_eq!(parse(&s(&["raijin.exe", "https://discord.com/x"])).unwrap().as_deref(), Some("https://discord.com/x"));
        assert_eq!(parse(&s(&["raijin.exe", "--open-url", "https://a.test/"])).unwrap().as_deref(), Some("https://a.test/"));
        // Extra arguments after the verb: accepted only by owned test builds; the normal build refuses them (argument injection).
        let extra = parse(&s(&["raijin.exe", "--data-dir", "d", "--open-url", "https://a.test/"]));
        if cfg!(feature = "fault-injection") { assert_eq!(extra.unwrap().as_deref(), Some("https://a.test/")); } else { assert!(extra.is_err()); }
        assert_eq!(parse(&s(&["raijin.exe", "--data-dir", "d"])).unwrap(), None);
        #[cfg(not(feature = "fault-injection"))] for injected in [s(&["r", "--open-url", "https://a.test/", "--test-open-file"]), s(&["r", "--open-url", "https://a.test/", "--data-dir", "C:\\Users\\x\\Downloads"]), s(&["r", "--open-file", "C:\\Users\\x\\a.html", "--private"]), s(&["r", "--open-url", "https://a.test/", "extra"])] { assert!(parse(&injected).is_err(), "{injected:?}"); }
        for bad in [s(&["r", "--open-url", "javascript:x"]), s(&["r", "--open-url"]), s(&["r", "--private", "--open-url", "https://a.test/"]), s(&["r", "--open-file", "C:\\Windows\\notepad.exe"])] { assert!(parse(&bad).is_err(), "{bad:?}"); }
        assert_eq!(profile_key(Path::new("C:\\Data\\")), profile_key(Path::new("c:\\data")));
    }
}
