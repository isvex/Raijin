// WPF's actual-profile and host credential guards, using the same pinned SDK.
// Environment tracking prevention is enabled by default (SDK EnvironmentOptions).
use crate::webview::{self, call, handler, wide, take_string, Event, Guid, Obj};
use std::ptr::null_mut;

const ENV10: Guid = Guid(0xee0eb9df,0x6f12,0x46ce,[0xb5,0x3f,0x3f,0x47,0xb9,0xc9,0x28,0xe0]);
const CORE13: Guid = Guid(0xf75f09a8,0x667e,0x4983,[0x88,0xd6,0xc8,0x77,0x3f,0x31,0x5e,0x84]);
const PROFILE3: Guid = Guid(0xb188e659,0x5685,0x4e05,[0xbd,0xba,0xfc,0x64,0x0e,0x0f,0x19,0x92]);
const SETTINGS8: Guid = Guid(0x9e6b0e8f,0x86ad,0x4e81,[0x81,0x47,0xa9,0xb5,0xed,0xb6,0x86,0x50]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub private: bool, pub save_passwords: bool, pub autofill: bool,
    pub strict: bool, pub online_reputation: bool,
}
impl Preferences {
    pub fn from_args(args: &[String]) -> Self {
        let has = |s: &str| args.iter().any(|a| a == s);
        Self { private: has("--private") || has("--inprivate"), save_passwords: !has("--disable-password-saving"),
            autofill: !has("--disable-autofill"), strict: has("--strict-tracking"), online_reputation: has("--online-reputation") }
    }
    pub fn name(self) -> &'static str { if self.private { "RaijinPrivate" } else { "Default" } }
    pub fn title(self, title: &str) -> String {
        format!("{title} - Raijin{}", if self.private { " — Private" } else { "" })
    }
    fn credentials(self, actual_private: bool) -> (bool, bool) {
        let normal = !self.private && !actual_private;
        (normal && self.save_passwords, normal && self.autofill)
    }
}

pub unsafe fn create(env: Obj, hwnd: Obj, id: u64, prefs: Preferences) -> bool { unsafe { create_for(env, hwnd, id, prefs, Event::Controller) } }
// The same profile for another kind of controller (the hidden translation engine page), completing as `event`.
pub unsafe fn create_for(env: Obj, hwnd: Obj, id: u64, prefs: Preferences, event: Event) -> bool {
    unsafe {
        let Some(e10) = webview::query_interface(env, &ENV10) else { return false; };
        let mut options: Obj = null_mut();
        let hr = call!(e10, 20, fn(*mut Obj), &mut options);
        let mut ok = hr >= 0 && !options.is_null();
        if ok {
            let name = call!(options, 4, fn(*const u16), wide(prefs.name()).as_ptr());
            let mode = call!(options, 6, fn(i32), prefs.private as i32);
            ok = name >= 0 && mode >= 0;
            if ok {
                let h = handler(event, id);
                ok = call!(e10, 21, fn(Obj, Obj, *mut webview::Handler), hwnd, options, h) >= 0;
                webview::release(h as Obj);
            }
        }
        webview::release(options); webview::release(e10); ok
    }
}

// Returns a QA summary only after every requested setting has been read back.
// Profile mode is checked before credential preferences; no normal-mode fallback.
pub unsafe fn configure(core: Obj, prefs: Preferences) -> Option<String> {
    unsafe {
        let c13 = webview::query_interface(core, &CORE13)?;
        let mut profile: Obj = null_mut();
        let hr = call!(c13, 105, fn(*mut Obj), &mut profile); webview::release(c13);
        if hr < 0 || profile.is_null() { webview::release(profile); return None; }
        let mut private = -1i32; let mut name: *mut u16 = null_mut();
        let mode_hr = call!(profile, 4, fn(*mut i32), &mut private);
        let name_hr = call!(profile, 3, fn(*mut *mut u16), &mut name);
        let actual_name = take_string(name);
        let p3 = webview::query_interface(profile, &PROFILE3); webview::release(profile);
        if mode_hr < 0 || name_hr < 0 || private != prefs.private as i32 || actual_name != prefs.name() {
            if let Some(p) = p3 { webview::release(p); } return None;
        }
        let p3 = p3?;
        let tracking = if prefs.private || prefs.strict { 3i32 } else { 2i32 };
        let set = call!(p3, 14, fn(i32), tracking); let mut read = -1i32;
        let get = call!(p3, 13, fn(*mut i32), &mut read); webview::release(p3);
        if set < 0 || get < 0 || read != tracking { return None; }
        let mut settings: Obj = null_mut();
        let hr = call!(core, 3, fn(*mut Obj), &mut settings);
        if hr < 0 || settings.is_null() { webview::release(settings); return None; }
        let s8 = webview::query_interface(settings, &SETTINGS8); webview::release(settings);
        let s8 = s8?;
        let (passwords, autofill) = prefs.credentials(private != 0);
        let mut ok = true;
        for (get, put, expected) in [(25,26,passwords),(27,28,autofill),(35,36,prefs.online_reputation)] {
            let set = call!(s8, put, fn(i32), expected as i32); let mut read = -1i32;
            let get = call!(s8, get, fn(*mut i32), &mut read);
            ok &= set >= 0 && get >= 0 && read == expected as i32;
        }
        webview::release(s8);
        ok.then(|| format!("private={};profile={actual_name};passwords={passwords};autofill={autofill};tracking={tracking};reputation={}", private != 0, prefs.online_reputation))
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn credentials_require_both_normal_guards() {
        let mut p = Preferences::from_args(&[]);
        assert_eq!(p.credentials(false), (true,true));
        assert_eq!(p.credentials(true), (false,false));
        p.private = true;
        assert_eq!(p.credentials(false), (false,false));
        assert_eq!(p.credentials(true), (false,false));
        p.private = false; p.save_passwords = false;
        assert_eq!(p.credentials(false), (false,true));
    }
    #[test] fn both_private_launch_spellings_force_private_preferences() {
        for flag in ["--private", "--inprivate"] {
            let p = Preferences::from_args(&[flag.to_string()]);
            assert!(p.private); assert_eq!(p.name(), "RaijinPrivate");
            assert_eq!(p.credentials(false), (false, false));
            assert!(p.title("New tab").ends_with("Raijin — Private"));
        }
    }
}
