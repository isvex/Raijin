// Taskbar progress for downloads (ITaskbarList3): the browser's taskbar button shows the overall progress of running downloads, so it is visible
// while another window is in front. Created on first use; any failure just means no taskbar progress (nothing else depends on it).
use crate::webview::{Guid, Obj};
use std::ptr::null_mut;

const CLSID_TASKBAR_LIST: Guid = Guid(0x56FDF344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
const IID_TASKBAR_LIST3: Guid = Guid(0xEA1AFB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);
#[link(name = "ole32")] unsafe extern "system" { fn CoCreateInstance(clsid: *const Guid, outer: Obj, context: u32, iid: *const Guid, out: *mut Obj) -> i32; }

#[derive(Clone, Copy, PartialEq, Debug)] pub enum State { None, Indeterminate, Normal, Paused }
impl State { fn flag(self) -> i32 { match self { State::None => 0, State::Indeterminate => 1, State::Normal => 2, State::Paused => 8 } } }
static mut LIST: Obj = null_mut();
static mut TRIED: bool = false;
static mut LAST: (State, u64) = (State::None, 0);

// Sets the progress shown on `window`'s taskbar button; repeated identical calls do nothing.
pub unsafe fn set(window: Obj, state: State, permille: u64) {
    unsafe {
        let permille = permille.min(1000);
        if (*(&raw const LAST)) == (state, permille) { return; }
        if LIST.is_null() && !TRIED {
            TRIED = true;
            let mut o: Obj = null_mut();
            if CoCreateInstance(&CLSID_TASKBAR_LIST, null_mut(), 1, &IID_TASKBAR_LIST3, &mut o) >= 0 && !o.is_null() {
                if crate::webview::call!(o, 3, fn()) >= 0 { LIST = o; } else { crate::webview::release(o); } // HrInit
            }
        }
        *(&raw mut LAST) = (state, permille);
        if LIST.is_null() || window.is_null() { return; }
        if state == State::Normal || state == State::Paused { crate::webview::call!(LIST, 9, fn(Obj, u64, u64), window, permille, 1000); } // SetProgressValue
        crate::webview::call!(LIST, 10, fn(Obj, i32), window, state.flag()); // SetProgressState
    }
}
// What the last call set (owned test channel).
pub fn last() -> (State, u64) { unsafe { *(&raw const LAST) } }