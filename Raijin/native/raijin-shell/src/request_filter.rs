use crate::webview::{self, Hr, Obj, call};
use std::ptr::null_mut;

pub const MESSAGE: u32 = 0x8016;
// Closing the view must wait for Stop to take effect. Stop cancels the held request asynchronously in the browser process;
// a controller Close in the same turn released it to the network in 6 of 6 owned runs, while a 1 ms gap already held it
// (0 of 6). The view closes on a one-shot timer with a wide margin; the deferral stays held until then. No steady-state timer.
pub const CLOSE_TIMER: usize = 0x5246;
pub const CLOSE_DELAY_MS: u32 = 250;
static mut CLOSING: Vec<Pending> = Vec::new();
pub fn hold_for_close(pending: Pending) { unsafe { (*(&raw mut CLOSING)).push(pending); } }
pub fn take_closing() -> Vec<Pending> { unsafe { std::mem::take(&mut *(&raw mut CLOSING)) } }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Allow,
    Blocked,
    // Answered locally by Raijin itself and not a protection action (the scriptlet script's request for its own host's rules): it never reaches
    // the network, but it is not a blocked request and is not counted for the page.
    Served,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    Create,
    Attach,
    PersistentAttach,
}

fn install(
    create: impl FnOnce(&mut Obj) -> Hr,
    attach: impl FnOnce(Obj) -> Hr,
    release: impl FnOnce(Obj),
) -> bool {
    let mut response = null_mut();
    let created = create(&mut response);
    let installed = created >= 0 && !response.is_null() && attach(response) >= 0;
    release(response);
    installed
}

pub unsafe fn respond(
    env: Obj,
    args: Obj,
    content: Obj,
    status: i32,
    reason: &str,
    headers: &str,
    fault: Option<Fault>,
) -> bool {
    unsafe {
        if args.is_null() {
            return match fault {
                Some(Fault::PersistentAttach) => false,
                Some(_) => crate::frame_filter::capture(null_mut(), 403, "Blocked by Raijin", "Content-Length: 0\r\nCache-Control: no-store\r\n"),
                None => crate::frame_filter::capture(content, status, reason, headers),
            };
        }
        if attempt(env, args, content, status, reason, headers, fault) {
            return true;
        }
        // One fresh, empty denial avoids dependence on a stream or redirect. It is
        // a confirmed block only if the fallback also passes both COM operations.
        attempt(
            env,
            args,
            null_mut(),
            403,
            "Blocked by Raijin",
            "Content-Length: 0\r\nCache-Control: no-store\r\n",
            fault.filter(|f| *f == Fault::PersistentAttach),
        )
    }
}

unsafe fn attempt(
    env: Obj,
    args: Obj,
    content: Obj,
    status: i32,
    reason: &str,
    headers: &str,
    fault: Option<Fault>,
) -> bool {
    unsafe {
        install(
            |out| {
                if fault == Some(Fault::Create) {
                    return webview::E_FAIL;
                }
                call!(
                    env,
                    4,
                    fn(Obj, i32, *const u16, *const u16, *mut Obj),
                    content,
                    status,
                    webview::wide(reason).as_ptr(),
                    webview::wide(headers).as_ptr(),
                    out
                )
            },
            |response| {
                if matches!(fault, Some(Fault::Attach | Fault::PersistentAttach)) {
                    return webview::E_FAIL;
                }
                call!(args, 5, fn(Obj), response)
            },
            |response| webview::release(response),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Tab(u64, u64),
    Popup(u64),
}

pub struct Pending {
    pub target: Target,
    deferral: Obj,
}

impl Drop for Pending {
    fn drop(&mut self) {
        unsafe {
            if !self.deferral.is_null() {
                call!(self.deferral, 3, fn()); // Complete
                webview::release(self.deferral);
            }
        }
    }
}

pub unsafe fn contain(target: Target, core: Obj, args: Obj) {
    unsafe {
        let mut pending = Pending {
            target,
            deferral: null_mut(),
        };
        // Hold a failed request until the UI thread closes its view outside the callback.
        // Stop pending fetches as a best-effort fallback, including when the deferral is unavailable.
        let full = crate::app().request_failures.len() >= 32;
        if !full && !args.is_null() {
            let hr = call!(args, 6, fn(*mut Obj), &mut pending.deferral); // GetDeferral
            if hr < 0 {
                webview::release(std::mem::replace(&mut pending.deferral, null_mut()));
            }
        }
        if !core.is_null() {
            call!(core, 43, fn());
        } // Stop
        if !pending.deferral.is_null()
            || !crate::app()
                .request_failures
                .iter()
                .any(|p| p.target == target)
        {
            crate::app().request_failures.push(pending);
        }
        crate::PostMessageW(crate::app().main, MESSAGE, 0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn response_requires_both_com_successes_and_releases_every_returned_pointer() {
        let object = std::ptr::dangling_mut::<std::ffi::c_void>();
        for (create_hr, response, attach_hr, expected) in [
            (0, object, 0, true),
            (0, object, webview::E_FAIL, false),
            (0, null_mut(), 0, false),
            (webview::E_FAIL, object, 0, false),
        ] {
            let attached = Cell::new(false);
            let released = Cell::new(null_mut());
            let result = install(
                |out| {
                    *out = response;
                    create_hr
                },
                |ptr| {
                    assert_eq!(ptr, object);
                    attached.set(true);
                    attach_hr
                },
                |ptr| released.set(ptr),
            );
            assert_eq!(result, expected);
            assert_eq!(attached.get(), create_hr >= 0 && !response.is_null());
            assert_eq!(released.get(), response);
        }
    }
}
