// Shared Win32 message-loop and coordinate declarations from winuser.h and shellapi.h.
use crate::webview::Obj;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
pub struct Msg {
    pub hwnd: Obj,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: Point,
    pub private: u32,
}

// The native shell ships on x64. lPrivate occupies what would otherwise be trailing padding.
#[cfg(target_arch = "x86_64")]
const _: () = {
    assert!(std::mem::size_of::<Point>() == 8);
    assert!(std::mem::size_of::<Msg>() == 48);
    assert!(std::mem::offset_of!(Msg, wparam) == 16);
    assert!(std::mem::offset_of!(Msg, pt) == 36);
    assert!(std::mem::offset_of!(Msg, private) == 44);
};

#[link(name = "user32")]
unsafe extern "system" {
    pub fn GetMessageW(msg: *mut Msg, window: Obj, first: u32, last: u32) -> i32;
    pub fn TranslateMessage(msg: *const Msg) -> i32;
    pub fn DispatchMessageW(msg: *const Msg) -> isize;
    pub fn IsDialogMessageW(dialog: Obj, msg: *mut Msg) -> i32;
    pub fn PeekMessageW(msg: *mut Msg, window: Obj, first: u32, last: u32, remove: u32) -> i32;
    pub fn MsgWaitForMultipleObjects(count: u32, handles: *const Obj, all: i32, ms: u32, wake: u32) -> u32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn ScreenToClient(window: Obj, point: *mut Point) -> i32;
    fn ClientToScreen(window: Obj, point: *mut Point) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    pub fn ShellExecuteW(window: Obj, operation: *const u16, file: *const u16,
        parameters: *const u16, directory: *const u16, show: i32) -> Obj;
}

// Point has the same size and alignment as the shell's coordinate pair.
const _: () = {
    assert!(std::mem::size_of::<Point>() == std::mem::size_of::<[i32; 2]>());
    assert!(std::mem::align_of::<Point>() == std::mem::align_of::<[i32; 2]>());
};

pub unsafe fn cursor_pos(point: &mut [i32; 2]) -> i32 {
    unsafe { GetCursorPos((point as *mut [i32; 2]).cast()) }
}
pub unsafe fn screen_to_client(window: Obj, point: &mut [i32; 2]) -> i32 {
    unsafe { ScreenToClient(window, (point as *mut [i32; 2]).cast()) }
}
pub unsafe fn client_to_screen(window: Obj, point: &mut [i32; 2]) -> i32 {
    unsafe { ClientToScreen(window, (point as *mut [i32; 2]).cast()) }
}
