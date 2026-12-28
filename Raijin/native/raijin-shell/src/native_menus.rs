// No menu in the browser's windows is drawn by Windows itself: each one Windows would show is replaced by Raijin's menu style
// (owner, 2026-12-10: "make sure there's no more windows menu at all and they all replaced by raijin style").
// One WH_GETMESSAGE hook on the UI thread sees the input of every window and every modal loop (dialogs included) before it is dispatched:
//  * a text box's right-click, Menu key or Shift+F10 -> Raijin's edit menu (the address bar keeps its own menu, with Paste and go);
//  * the window menu (right-click on a title bar or on the tab strip's empty space, Alt+Space) -> Raijin's window menu;
//  * the menu of a Windows-drawn scrollbar ("Scroll here") and Windows' keyboard menu mode (Alt or F10 alone) -> nothing, as in Edge.
// The hook only turns the message into WM_NULL and posts the work to the main window, so no menu ever runs inside the hook.
use crate::{app, menu_style::ListItem, webview::Obj, win32::Msg, Rect};
use std::ptr::null_mut;

pub const TEXT_MSG: u32 = 0x8024;
pub const WINDOW_MSG: u32 = 0x8025;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetWindowsHookExW(kind: i32, proc_: unsafe extern "system" fn(i32, usize, isize) -> isize, module: Obj, thread: u32) -> Obj;
    fn CallNextHookEx(hook: Obj, code: i32, w: usize, l: isize) -> isize;
    fn GetClassNameW(h: Obj, out: *mut u16, n: i32) -> i32;
    fn GetAncestor(h: Obj, flags: u32) -> Obj;
    fn GetWindowLongPtrW(h: Obj, i: i32) -> isize;
    fn IsZoomed(h: Obj) -> i32;
    fn IsIconic(h: Obj) -> i32;
    fn GetWindowRect(h: Obj, r: *mut Rect) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn IsWindowEnabled(h: Obj) -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetWindowTextLengthW(h: Obj) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" { fn GetCurrentThreadId() -> u32; }

static mut HOOK: Obj = null_mut();
static mut COUNT: (usize, usize) = (0, 0); // text menus, window menus shown (test state)

pub unsafe fn install() {
    unsafe { if HOOK.is_null() { HOOK = SetWindowsHookExW(3, hook, null_mut(), GetCurrentThreadId()); } } // WH_GETMESSAGE, this thread only
}
pub fn snapshot() -> String { unsafe { format!("text-menus={};window-menus={};hook={}\n", (*(&raw const COUNT)).0, (*(&raw const COUNT)).1, !(*(&raw const HOOK)).is_null()) } }

fn class(h: Obj) -> String {
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(h, b.as_mut_ptr(), b.len() as i32) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n]).to_ascii_lowercase()
}
fn is_text_box(h: Obj) -> bool { let c = class(h); c == "edit" || c.starts_with("richedit") }
fn pack(p: [i32; 2]) -> isize { ((p[0] as i16 as u16 as u32) | ((p[1] as i16 as u16 as u32) << 16)) as i32 as isize }
fn unpack(l: isize) -> [i32; 2] { [(l as u32 & 0xffff) as u16 as i16 as i32, ((l as u32 >> 16) & 0xffff) as u16 as i16 as i32] }

unsafe extern "system" fn hook(code: i32, w: usize, l: isize) -> isize {
    unsafe {
        if code >= 0 && w == 1 && l != 0 { // HC_ACTION, PM_REMOVE: the message is about to be dispatched
            let m = &mut *(l as *mut Msg);
            if let Some(post) = route(m) {
                m.message = 0; // WM_NULL
                if let Some((message, target, at)) = post { crate::PostMessageW(app().main, message, target as usize, pack(at)); }
            }
        }
        CallNextHookEx(null_mut(), code, w, l)
    }
}
// None: leave the message alone. Some(None): drop it. Some(Some(..)): drop it and show a Raijin menu.
unsafe fn route(m: &Msg) -> Option<Option<(u32, Obj, [i32; 2])>> {
    unsafe {
        let a = app();
        if m.hwnd.is_null() || a.main.is_null() { return None; }
        let shift = GetKeyState(0x10) < 0;
        let menu_key = matches!(m.message, 0x0100 | 0x0104 | 0x0101 | 0x0105) && (m.wparam == 0x5D || (m.wparam == 0x79 && shift)); // VK_APPS, Shift+F10
        let pt = [m.pt.x, m.pt.y];
        match m.message {
            // Text boxes (the address bar keeps its own menu: main.rs routes it before dispatch).
            0x0205 | 0x0100 | 0x0104 | 0x0101 | 0x0105 if m.hwnd != a.edit && is_text_box(m.hwnd) && (m.message == 0x0205 || menu_key) => {
                if matches!(m.message, 0x0101 | 0x0105) { return Some(None); } // the key's release would open Windows' menu too
                let at = if m.message == 0x0205 { pt } else { let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetWindowRect(m.hwnd, &mut r); [r.left + crate::px(12.0), r.bottom] };
                Some(Some((TEXT_MSG, m.hwnd, at)))
            }
            // Non-client right-click: a title bar or the system icon opens the window menu; a scrollbar's menu is dropped.
            0x00A4 | 0x00A5 => match m.wparam {
                2 | 3 => if m.message == 0x00A5 { Some(Some((WINDOW_MSG, GetAncestor(m.hwnd, 2), pt))) } else { Some(None) }, // HTCAPTION, HTSYSMENU
                6 | 7 => Some(None), // HTHSCROLL, HTVSCROLL
                _ => None,
            },
            // Alt+Space opens the window menu at the window's corner; Alt or F10 alone would enter Windows' menu mode.
            0x0104 if m.wparam == 0x20 => {
                let root = GetAncestor(m.hwnd, 2); let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; GetWindowRect(root, &mut r);
                Some(Some((WINDOW_MSG, root, [r.left + crate::px(8.0), r.top + crate::px(8.0)])))
            }
            0x0106 if m.wparam == 0x20 => Some(None), // WM_SYSCHAR space
            0x0105 if m.wparam == 0x12 || m.wparam == 0x79 => Some(None), // WM_SYSKEYUP Alt / F10
            _ => None,
        }
    }
}

// Raijin's edit menu for any text box: the box's own commands, disabled where they cannot apply (read-only, password, empty).
pub unsafe fn text_menu(h: Obj, at: isize) {
    unsafe {
        if h.is_null() || !is_text_box(h) || IsWindowEnabled(h) == 0 { return; }
        if crate::GetFocus() != h { crate::SetFocus(h); }
        let style = GetWindowLongPtrW(h, -16) as u32; // GWL_STYLE
        let read_only = style & 0x0800 != 0; let password = style & 0x0020 != 0 && class(h) == "edit";
        let (mut start, mut end) = (0u32, 0u32);
        crate::SendMessageW(h, 0xB0, &mut start as *mut u32 as usize, &mut end as *mut u32 as isize); // EM_GETSEL
        let selected = start != end; let text = GetWindowTextLengthW(h) > 0;
        let paste = !read_only && IsClipboardFormatAvailable(13) != 0; // CF_UNICODETEXT
        let items = vec![
            ListItem::new(1, "Undo", !read_only && crate::SendMessageW(h, 0xC6, 0, 0) != 0, "\u{E7A7}"), ListItem::separator(),
            ListItem::new(2, "Cut", selected && !read_only && !password, "\u{E8C6}"), ListItem::new(3, "Copy", selected && !password, "\u{E8C8}"),
            ListItem::new(4, "Paste", paste, "\u{E77F}"), ListItem::new(6, "Delete", selected && !read_only, "\u{E74D}"),
            ListItem::separator(), ListItem::new(7, "Select all", text, "\u{E8B3}"),
        ];
        (*(&raw mut COUNT)).0 += 1;
        match crate::menu_style::show_list(items, unpack(at), 200.0) {
            1 => { crate::SendMessageW(h, 0xC7, 0, 0); } // EM_UNDO
            2 => { crate::SendMessageW(h, 0x0300, 0, 0); } // WM_CUT
            3 => { crate::SendMessageW(h, 0x0301, 0, 0); } // WM_COPY
            4 => { crate::SendMessageW(h, 0x0302, 0, 0); } // WM_PASTE
            6 => { crate::SendMessageW(h, 0x0303, 0, 0); } // WM_CLEAR
            7 => { crate::SendMessageW(h, 0xB1, 0, -1); } // EM_SETSEL all
            _ => {}
        }
    }
}
// Raijin's window menu: the commands the window's own buttons offer (its style decides which), then Close.
pub unsafe fn window_menu(h: Obj, at: isize) {
    unsafe {
        if h.is_null() { return; }
        let style = GetWindowLongPtrW(h, -16) as u32;
        if style & 0x0008_0000 == 0 { return; } // no WS_SYSMENU: Windows would show no window menu either
        let (zoomed, iconic) = (IsZoomed(h) != 0, IsIconic(h) != 0);
        let mut items = Vec::new();
        let boxes = style & 0x0003_0000 != 0; // WS_MINIMIZEBOX | WS_MAXIMIZEBOX
        if boxes { items.push(ListItem::new(1, "Restore", zoomed || iconic, "\u{E923}")); }
        // Move and Size stay: with the arrow keys they are how a keyboard user moves or resizes a window.
        items.push(ListItem::new(5, "Move", !zoomed && !iconic, "\u{E7C2}"));
        if style & 0x0004_0000 != 0 { items.push(ListItem::new(6, "Size", !zoomed && !iconic, "\u{E740}")); } // WS_THICKFRAME
        if style & 0x0002_0000 != 0 { items.push(ListItem::new(2, "Minimize", !iconic, "\u{E921}")); }
        if style & 0x0001_0000 != 0 { items.push(ListItem::new(3, "Maximize", !zoomed, "\u{E922}")); }
        items.push(ListItem::separator());
        items.push(ListItem::new(4, "Close", true, "\u{E8BB}"));
        (*(&raw mut COUNT)).1 += 1;
        let command = match crate::menu_style::show_list(items, unpack(at), 200.0) { 1 => 0xF120, 2 => 0xF020, 3 => 0xF030, 4 => 0xF060, 5 => 0xF010, 6 => 0xF000, _ => return }; // SC_RESTORE, MINIMIZE, MAXIMIZE, CLOSE, MOVE, SIZE
        crate::PostMessageW(h, 0x0112, command, 0); // WM_SYSCOMMAND
    }
}

#[cfg(test)] mod tests {
    use super::{pack, unpack};
    #[test] fn screen_points_survive_the_posted_message_including_negative_monitors() {
        for p in [[0, 0], [1919, 1079], [-1280, 40], [3840, -200], [-32768, 32767]] { assert_eq!(unpack(pack(p)), p); }
    }
}
