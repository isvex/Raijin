// Task manager (Shift+Esc, or the command palette): every tab with the memory its page process uses, and Switch / Sleep / Close for
// each, plus "Sleep other tabs now" and what Raijin uses in total. It reuses the engine's process list that tab sleeping already asks for
// (GetProcessExtendedInfos, main frames matched to tabs); nothing runs until it is opened and nothing is kept after it closes.
use crate::{app, webview::{self, call, handler, Event, Obj}};
use std::ptr::null_mut;

/// The handler id that marks the task manager's process query (tab sleeping's own query uses 0).
pub const REQUEST: u64 = u64::MAX - 7;
/// Posted to the main window once the numbers are in: the menu opens from the message loop, never inside the engine's callback.
pub const MESSAGE: u32 = 0x8045;

#[repr(C)] #[derive(Default)] struct Counters { cb: u32, faults: u32, peak_ws: usize, ws: usize, qpp: usize, qp: usize, qpnp: usize, qnp: usize, pagefile: usize, peak_pagefile: usize, private: usize }
#[link(name = "kernel32")] unsafe extern "system" { fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Obj; fn CloseHandle(h: Obj) -> i32; fn GetCurrentProcess() -> Obj; }
#[link(name = "psapi")] unsafe extern "system" { fn GetProcessMemoryInfo(p: Obj, c: *mut Counters, cb: u32) -> i32; }
// Private bytes (PROCESS_MEMORY_COUNTERS_EX.PrivateUsage): the memory only this process holds, as Windows Task Manager's "Memory".
fn private_bytes(h: Obj) -> Option<u64> { let mut c = Counters { cb: size_of::<Counters>() as u32, ..Default::default() }; (unsafe { GetProcessMemoryInfo(h, &mut c, c.cb) } != 0).then_some(c.private as u64) }
fn memory_of(pid: u32) -> Option<u64> { unsafe { let h = OpenProcess(0x1000 | 0x0010, 0, pid); if h.is_null() { return None; } let m = private_bytes(h); CloseHandle(h); m } } // QUERY_LIMITED_INFORMATION|VM_READ

struct Snapshot { total: u64, tabs: Vec<(u64, Option<u64>, usize)> } // tab id, its page process's memory, how many tabs share that process
static mut SNAP: Option<Snapshot> = None;

pub unsafe fn request() {
    unsafe {
        let a = app();
        let asked = !a.env.is_null() && webview::query_interface(a.env, &webview::IID_ENVIRONMENT13).is_some_and(|env13| {
            let h = handler(Event::ProcessInfos, REQUEST);
            let hr = call!(env13, 25, fn(*mut webview::Handler), h); // GetProcessExtendedInfos
            webview::release(h as Obj); webview::release(env13); hr >= 0
        });
        if !asked { SNAP = Some(Snapshot { total: private_bytes(GetCurrentProcess()).unwrap_or(0), tabs: Vec::new() }); crate::PostMessageW(a.main, MESSAGE, 0, 0); }
    }
}

// The engine's process list: each renderer's main frames name the tabs it draws (the same matching tab sleeping uses).
pub unsafe fn collect(collection: Obj) {
    unsafe {
        let a = app();
        for tab in a.tabs.iter_mut().filter(|t| !t.core.is_null()) {
            if let Some(core20) = webview::query_interface(tab.core, &webview::IID_ICOREWEBVIEW2_20) { call!(core20, 121, fn(*mut u32), &mut tab.frame); webview::release(core20); }
        }
        let owners_of: Vec<(u32, usize)> = a.tabs.iter().enumerate().map(|(i, t)| (t.frame, i)).collect();
        let mut total = private_bytes(GetCurrentProcess()).unwrap_or(0);
        let mut per: Vec<(Option<u64>, usize)> = vec![(None, 0); a.tabs.len()];
        let mut count = 0u32; call!(collection, 3, fn(*mut u32), &mut count);
        for i in 0..count {
            let mut info: Obj = null_mut(); call!(collection, 4, fn(u32, *mut Obj), i, &mut info);
            if info.is_null() { continue; }
            let mut process: Obj = null_mut(); call!(info, 3, fn(*mut Obj), &mut process);
            let (mut pid, mut kind) = (0u32, 0i32);
            if !process.is_null() { call!(process, 3, fn(*mut u32), &mut pid); call!(process, 4, fn(*mut i32), &mut kind); webview::release(process); }
            let mem = memory_of(pid); total += mem.unwrap_or(0);
            if kind == 1 && let Some(frames) = crate::frame_ids(info) && let Some(owners) = crate::sleep::owners(&frames, &owners_of) {
                for &t in &owners { if t < per.len() { per[t] = (mem, owners.len()); } }
            }
            webview::release(info);
        }
        SNAP = Some(Snapshot { total, tabs: a.tabs.iter().zip(per).map(|(t, (m, n))| (t.id, m, n)).collect() });
        crate::PostMessageW(a.main, MESSAGE, 0, 0);
    }
}

pub fn megabytes(bytes: u64) -> String { format!("{} MB", (bytes + 524_288) / 1_048_576) }
// The memory column for one tab: asleep, its process's memory (marked when other tabs share it) or a dash when it has no page process.
pub fn memory_text(sleeping: bool, memory: Option<u64>, sharing: usize) -> String {
    if sleeping { return "Asleep".into(); }
    match memory { Some(m) if sharing > 1 => format!("{} \u{b7} shared", megabytes(m)), Some(m) => megabytes(m), None => "\u{2014}".into() }
}

pub unsafe fn show() {
    unsafe {
        let Some(snap) = (*(&raw mut SNAP)).take() else { return };
        let a = app();
        use crate::menu_style::ListItem;
        let mut items = vec![ListItem::new(0, format!("Raijin is using {}", megabytes(snap.total)), false, "\u{E9D9}"), ListItem::separator()];
        let ids: Vec<u64> = a.tabs.iter().map(|t| t.id).collect();
        for (n, t) in a.tabs.iter().enumerate() {
            let (memory, sharing) = snap.tabs.iter().find(|e| e.0 == t.id).map_or((None, 0), |e| (e.1, e.2));
            let title: String = { let t = if t.title.trim().is_empty() { "New tab" } else { t.title.trim() }; if t.chars().count() > 38 { format!("{}\u{2026}", t.chars().take(37).collect::<String>()) } else { t.to_string() } };
            let base = 100 + n * 4;
            let mut item = ListItem::new(0, format!("{title}\t{}", memory_text(t.sleeping, memory, sharing)), true, if n == a.active { "\u{E73E}" } else { "" });
            item.children = vec![
                ListItem::new(base, "Switch to this tab", n != a.active, "\u{E8A7}"),
                ListItem::new(base + 1, "Sleep this tab", crate::can_sleep(n, std::time::Duration::ZERO), "\u{E708}"),
                ListItem::new(base + 2, "Close this tab", true, "\u{E711}"),
            ];
            items.push(item);
        }
        items.push(ListItem::separator());
        items.push(ListItem::new(2, "Sleep other tabs now", (0..a.tabs.len()).any(|i| i != a.active && crate::can_sleep(i, std::time::Duration::ZERO)), "\u{E708}"));
        let mut client = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let at = crate::menu_style::screen_point([client.right / 2 - crate::px(180.0), crate::px(80.0)]);
        let cmd = crate::menu_style::show_list(items, at, 360.0);
        match cmd {
            2 => crate::sleep_others(),
            c if c >= 100 => {
                let (n, act) = ((c - 100) / 4, (c - 100) % 4);
                if let Some(i) = ids.get(n).and_then(|id| crate::tab_index(*id)) {
                    match act { 0 => crate::select(i), 1 => if crate::can_sleep(i, std::time::Duration::ZERO) { crate::try_sleep(i); }, 2 => crate::close_tab(i), _ => {} }
                }
            }
            _ => return,
        }
        crate::InvalidateRect(app().main, std::ptr::null(), 0);
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn memory_reads_plainly() {
        assert_eq!(megabytes(0), "0 MB"); assert_eq!(megabytes(1_048_576 * 120 + 600_000), "121 MB");
        assert_eq!(memory_text(true, Some(5), 1), "Asleep");
        assert_eq!(memory_text(false, Some(1_048_576 * 80), 1), "80 MB");
        assert_eq!(memory_text(false, Some(1_048_576 * 80), 3), "80 MB \u{b7} shared");
        assert_eq!(memory_text(false, None, 0), "\u{2014}");
    }
}
