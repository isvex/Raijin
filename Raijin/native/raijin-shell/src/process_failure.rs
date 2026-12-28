use crate::webview::{self, Event, Guid, Obj, call, handler};

pub const MESSAGE: u32 = 0x8017;
const ENVIRONMENT5: Guid = Guid(
    0x319e423d,
    0xe0d7,
    0x4b8d,
    [0x92, 0x54, 0xae, 0x94, 0x75, 0xde, 0x9b, 0x17],
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum PageFailure {
    #[default]
    None,
    Frame,
    Unresponsive,
    Renderer,
}

impl PageFailure {
    pub fn report(&mut self, failure: Self) -> bool {
        if failure <= *self {
            return false;
        }
        *self = failure;
        true
    }

    pub fn notice(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Frame => {
                Some("An embedded frame stopped. Press F5 to reload if the page is incomplete.")
            }
            Self::Unresponsive => Some("This page stopped responding. Wait or press F5 to reload."),
            Self::Renderer => Some("This page crashed. Press F5 or Reload to try again."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Browser,
    Page(PageFailure),
    RuntimeManaged,
}

pub fn classify(kind: i32) -> Failure {
    match kind {
        0 => Failure::Browser,
        1 => Failure::Page(PageFailure::Renderer),
        2 => Failure::Page(PageFailure::Unresponsive),
        3 => Failure::Page(PageFailure::Frame),
        _ => Failure::RuntimeManaged, // GPU, utility and other subprocesses.
    }
}

pub unsafe fn read(args: Obj) -> Option<Failure> {
    unsafe {
        let mut kind = -1;
        if args.is_null() || call!(args, 3, fn(*mut i32), &mut kind) < 0 {
            return None;
        }
        Some(classify(kind))
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum BrowserFailure {
    #[default]
    Healthy,
    Pending,
    Handled,
}

impl BrowserFailure {
    pub fn mark(&mut self) -> bool {
        if *self != Self::Healthy {
            return false;
        }
        *self = Self::Pending;
        true
    }
}

pub struct ExitObserver {
    environment: Obj,
    token: i64,
}

impl ExitObserver {
    pub unsafe fn attach(environment: Obj) -> Option<Self> {
        unsafe {
            let environment = webview::query_interface(environment, &ENVIRONMENT5)?;
            let h = handler(Event::BrowserExited, 0);
            let mut token = 0;
            let hr = call!(
                environment,
                12,
                fn(*mut webview::Handler, *mut i64),
                h,
                &mut token
            );
            webview::release(h.cast());
            if hr < 0 {
                webview::release(environment);
                return None;
            }
            Some(Self { environment, token })
        }
    }
}

impl Drop for ExitObserver {
    fn drop(&mut self) {
        unsafe {
            call!(self.environment, 13, fn(i64), self.token); // remove_BrowserProcessExited
            webview::release(self.environment);
        }
    }
}

pub unsafe fn unexpected_exit(args: Obj, browser_pid: u32) -> bool {
    unsafe {
        let (mut kind, mut pid) = (-1, 0);
        !args.is_null()
            && call!(args, 3, fn(*mut i32), &mut kind) >= 0
            && kind == 1
            && call!(args, 4, fn(*mut u32), &mut pid) >= 0
            && pid != 0
            && (browser_pid == 0 || browser_pid == pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_kinds_are_distinct_and_runtime_managed_subprocesses_do_not_recover_the_page() {
        assert_eq!(classify(0), Failure::Browser);
        assert_eq!(classify(1), Failure::Page(PageFailure::Renderer));
        assert_eq!(classify(2), Failure::Page(PageFailure::Unresponsive));
        assert_eq!(classify(3), Failure::Page(PageFailure::Frame));
        assert_eq!(classify(4), Failure::RuntimeManaged);
        assert_eq!(classify(6), Failure::RuntimeManaged);
    }

    #[test]
    fn duplicate_or_weaker_notices_do_not_replace_a_crash() {
        let mut state = PageFailure::default();
        assert!(state.report(PageFailure::Unresponsive));
        assert!(!state.report(PageFailure::Unresponsive));
        assert!(state.report(PageFailure::Renderer));
        assert!(!state.report(PageFailure::Frame));
        assert_eq!(state, PageFailure::Renderer);

        let mut browser = BrowserFailure::default();
        assert!(browser.mark());
        assert!(!browser.mark());
        browser = BrowserFailure::Handled;
        assert!(!browser.mark());
    }
}
