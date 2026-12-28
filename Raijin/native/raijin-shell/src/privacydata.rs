// Clear browsing data and Passwords & autofill, as in the WPF shell (ShowClearBrowsingData, ShowPasswords): modal
// dialogs of standard controls. Clearing uses the engine's own profile data removal (ICoreWebView2Profile2
// ClearBrowsingData) for the chosen kinds, for all time, after a question; clearing history also clears Raijin's own
// history. The passwords dialog sets the save/autofill choices (applied at once), opens Windows passkey settings and
// can delete every saved password after a question. Raijin never reads or lists saved passwords.
use crate::win32::ShellExecuteW;
use crate::{app, call, handler, webview::{self, wide, Event, Guid, Obj}};
use std::ptr::{null, null_mut};

const IID_CORE13: Guid = Guid(0xf75f09a8, 0x667e, 0x4983, [0x88, 0xd6, 0xc8, 0x77, 0x3f, 0x31, 0x5e, 0x84]);
const IID_PROFILE2: Guid = Guid(0xfa740d4b, 0x5eae, 0x4344, [0xa8, 0xad, 0x74, 0xbe, 0x31, 0x92, 0x53, 0x97]);
pub const HISTORY: u32 = 0x1000; pub const PASSWORDS: u32 = 0x800;
// As WPF: label, engine data kinds, checked by default.
pub const CHOICES: [(&str, u32, bool); 5] = [("Cached images and files", 0x100, true), ("Cookies and site storage (signs you out)", 0x80, false),
    ("Browsing history", HISTORY, false), ("Saved passwords", PASSWORDS, false), ("Saved form details", 0x400, false)];

#[link(name = "user32")]
unsafe extern "system" {
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn CheckDlgButton(dialog: Obj, id: i32, checked: u32) -> i32;
    fn IsDlgButtonChecked(dialog: Obj, id: i32) -> u32;
    fn EnableWindow(h: Obj, enable: i32) -> i32;
}

// Last results, for the fixture state file.
pub static mut LAST: String = String::new();
static mut OPEN: bool = false; static mut BRUSH: Obj = null_mut(); static mut PENDING: u32 = 0;
pub fn open() -> bool { unsafe { OPEN } }

// Caller releases the returned interface. The startup path uses this only after actual-profile validation.
pub unsafe fn profile2(core:Obj)->Option<Obj>{unsafe{
    let c13=webview::query_interface(core,&IID_CORE13)?;let mut profile=null_mut();
    let hr=call!(c13,105,fn(*mut Obj),&mut profile);webview::release(c13);
    if hr<0||profile.is_null(){webview::release(profile);return None;}
    let result=webview::query_interface(profile,&IID_PROFILE2);webview::release(profile);result
}}

static mut HELPER: Option<(Obj, Obj)> = None; static mut WAITING: u32 = 0; // controller and core (null while it is being created); kinds to clear
fn helper_core() -> Option<Obj> { unsafe { (*(&raw const HELPER)).map(|h| h.1).filter(|c| !c.is_null()) } }
unsafe fn open_helper() -> bool {
    unsafe {
        if (*(&raw const HELPER)).is_some() { return true; }
        *(&raw mut HELPER) = Some((null_mut(), null_mut()));
        if crate::profiles::create_for(app().env, app().main, 0, app().preferences, Event::ClearController) { return true; }
        release(); WAITING = 0; false
    }
}
pub unsafe fn environment_ready() { unsafe { if WAITING != 0 && !open_helper() { not_cleared(); } } }
pub unsafe fn helper_ready(hr: i32, controller: Obj) {
    unsafe {
        let wanted = (*(&raw const HELPER)).is_some_and(|h| h.0.is_null()); let kinds = WAITING; WAITING = 0;
        if hr < 0 || controller.is_null() { release(); not_cleared(); return; }
        if !wanted || kinds == 0 { webview::close_view(controller); return; }
        webview::add_ref(controller); let mut core: Obj = null_mut(); call!(controller, 25, fn(*mut Obj), &mut core);
        *(&raw mut HELPER) = Some((controller, core));
        call!(controller, 4, fn(i32), 0); // hidden
        if core.is_null() || crate::profiles::configure(core, app().preferences).is_none() || !clear(kinds) { release(); not_cleared(); } // the actual profile is checked first
    }
}
// Closes the hidden view, if one was needed (also when the window closes or the engine ends).
pub unsafe fn release() { unsafe { if let Some((controller, core)) = (*(&raw mut HELPER)).take() { webview::close_controller(controller, core); } } }
unsafe fn not_cleared() { unsafe { LAST = "failed:no-engine".into(); if !app().test_open_file { crate::error("The selected data could not be cleared."); } } }

// Starts clearing `kinds` in this window's profile. Completion arrives as Event::ClearData.
pub unsafe fn clear(kinds: u32) -> bool {
    unsafe {
        if crate::browser_failed() || app().environment_failed { LAST = "no-engine".into(); return false; }
        // No tab has a page (a fresh window with only a new tab or Settings): the engine is asked through a hidden view of the same
        // profile, closed when it is done. Before, nothing was cleared and nothing said so.
        let Some(core) = app().tabs.iter().map(|t| t.core).find(|c| !c.is_null()).or_else(helper_core) else {
            WAITING |= kinds; LAST = format!("waiting:{kinds}");
            return app().env.is_null() || open_helper(); // the engine is still starting: environment_ready continues
        };
        let Some(core13) = webview::query_interface(core, &IID_CORE13) else { LAST = "unsupported".into(); return false };
        let mut profile: Obj = null_mut(); call!(core13, 105, fn(*mut Obj), &mut profile); webview::release(core13);
        let Some(profile2) = webview::query_interface(profile, &IID_PROFILE2) else { webview::release(profile); LAST = "unsupported".into(); return false };
        let h = handler(Event::ClearData, kinds as u64);
        let hr = call!(profile2, 10, fn(u32, *mut webview::Handler), kinds, h); // ClearBrowsingData
        webview::release(h as Obj); webview::release(profile2); webview::release(profile);
        PENDING = kinds; LAST = format!("started:{kinds}:{hr}");
        hr >= 0
    }
}
pub unsafe fn cleared(kinds: u64, hr: i32) {
    unsafe {
        PENDING = 0; release();
        if hr >= 0 && kinds as u32 & HISTORY != 0 { app().history.clear(); let _ = app().history.save(); crate::library::history_changed(); crate::pagetools::forget_site_zooms(); crate::pagetools::forget_closed(); }
        LAST = format!("{}:{kinds}:{hr}", if hr >= 0 { "cleared" } else { "failed" });
        if hr < 0 && !app().test_open_file { crate::error("The selected data could not be cleared."); }
    }
}
fn confirm(text: &str, caption: &str) -> bool { unsafe { crate::MessageBoxW(app().main, wide(text).as_ptr(), wide(caption).as_ptr(), 0x34 | 0x100) == 6 } } // YESNO|WARNING

pub unsafe fn show(passwords: bool) {
    unsafe {
        if OPEN || crate::palette::open() || crate::kumo::editing() { return; }
        OPEN = true;
        let template = template(passwords, app().preferences.private);
        crate::dialogs::present(app().main, &template, if passwords { passwords_proc } else { clear_proc }, crate::dialogs::Placement::Page);
        if !BRUSH.is_null() { crate::DeleteObject(BRUSH); BRUSH = null_mut(); }
        OPEN = false;
    }
}
unsafe fn colors(msg: u32, w: usize) -> isize {
    unsafe {
        if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); }
        crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::panel());
        let _ = msg; BRUSH as isize
    }
}
unsafe extern "system" fn clear_proc(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog);
                for (i, (_, _, on)) in CHOICES.iter().enumerate() { CheckDlgButton(dialog, 601 + i as i32, *on as u32); crate::settings::classic_checkbox(GetDlgItem(dialog, 601 + i as i32)); }
                crate::theme::frame(dialog); 1
            }
            0x0136 | 0x0138 | 0x0135 => colors(msg, w),
            0x0111 => match w & 0xFFFF {
                1 => {
                    let picked: Vec<&(&str, u32, bool)> = CHOICES.iter().enumerate().filter(|(i, _)| IsDlgButtonChecked(dialog, 601 + *i as i32) == 1).map(|(_, c)| c).collect();
                    if picked.is_empty() { crate::SetWindowTextW(GetDlgItem(dialog, 609), wide("Select at least one category.").as_ptr()); return 1; }
                    let list: String = picked.iter().map(|c| format!("\u{2022} {}\n", c.0)).collect();
                    if !confirm(&format!("Delete these categories for all time?\n\n{list}\nThis cannot be undone."), "Clear selected data") { return 1; }
                    let kinds = picked.iter().fold(0, |k, c| k | c.1);
                    EndDialog(dialog, 1); if !clear(kinds) { not_cleared(); } 1
                }
                2 => { EndDialog(dialog, 2); 1 }
                _ => 0,
            },
            _ => 0,
        }
    }
}
unsafe extern "system" fn passwords_proc(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { crate::ui::style(dialog);
                let (p, private) = (app().preferences, app().preferences.private);
                CheckDlgButton(dialog, 611, (p.save_passwords && !private) as u32); CheckDlgButton(dialog, 612, (p.autofill && !private) as u32);
                for id in [611, 612] { crate::settings::classic_checkbox(GetDlgItem(dialog, id)); if private { EnableWindow(GetDlgItem(dialog, id), 0); } }
                crate::theme::frame(dialog); 1
            }
            0x0136 | 0x0138 | 0x0135 => colors(msg, w),
            0x0111 => match w & 0xFFFF {
                611 | 612 => { // Applied at once, as WPF
                    let (save, fill) = (IsDlgButtonChecked(dialog, 611) == 1, IsDlgButtonChecked(dialog, 612) == 1);
                    crate::apply_profile_choice(|v| { v.profile.save_passwords = save; v.profile.autofill = fill; });
                    1
                }
                613 => { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide("ms-settings:passkeys").as_ptr(), null(), null(), 1); 1 }
                614 => {
                    if confirm("Permanently delete all passwords saved in your Raijin profile? This cannot be undone. Website accounts and cookies are not deleted.", "Delete saved passwords") { EndDialog(dialog, 1); if !clear(PASSWORDS) { not_cleared(); } }
                    1
                }
                2 | 1 => { EndDialog(dialog, 2); 1 }
                _ => 0,
            },
            _ => 0,
        }
    }
}
fn template(passwords: bool, private: bool) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    const STATIC: u32 = 0x50000000; const CHECK: u32 = 0x50010003; const BUTTON: u32 = 0x50010000;
    let mut v = Vec::new();
    long(&mut v, 0x80C808C0); long(&mut v, 0);
    if passwords {
        v.extend([0, 0, 0, 300, 238, 0, 0]); v.extend(wide("Passwords & autofill")); v.push(9); v.extend(wide("Segoe UI"));
        item(&mut v, STATIC, [10, 8, 280, 18], 620, 0x82, "Saved passwords stay in your Raijin browser profile. Passkeys use your device or chosen provider.");
        item(&mut v, CHECK, [10, 30, 280, 12], 611, 0x80, "Offer to save new passwords");
        item(&mut v, CHECK, [10, 44, 280, 12], 612, 0x80, "Autofill addresses and other form details");
        item(&mut v, STATIC, [10, 60, 280, 36], 621, 0x82, if private { "Saving and general autofill are disabled in this separate private profile." } else { "Turning off password saving stops new save prompts. Previously saved passwords can still autofill; the runtime has no separate password autofill switch. Raijin does not copy, list or reveal saved passwords." });
        item(&mut v, STATIC, [10, 100, 280, 64], 622, 0x82, if private { "Passkeys: windows/provider passkeys are separate from private browsing. A passkey you choose to create can persist on that device or provider after the private window closes." } else { "Passkeys: use a website's sign-in or create-passkey option. Raijin uses Windows' authentication picker and needs no online or sync account. Choices can include Windows Hello on this device, a FIDO2 security key or a supported phone. Deleting saved passwords does not delete passkeys." });
        item(&mut v, BUTTON, [10, 170, 170, 16], 613, 0x80, "Manage device passkeys in Windows\u{2026}");
        item(&mut v, if private { 0x48010000 } else { BUTTON }, [10, 192, 170, 16], 614, 0x80, "Delete all saved passwords\u{2026}"); // hidden in private windows
        item(&mut v, 0x50010001, [230, 214, 60, 16], 2, 0x80, "Close");
    } else {
        v.extend([0, 0, 0, 300, 196, 0, 0]); v.extend(wide("Clear browsing data")); v.push(9); v.extend(wide("Segoe UI"));
        item(&mut v, STATIC, [10, 8, 280, 18], 600, 0x82, "Choose what to remove from this Raijin profile, for all time. Bookmarks and Kumos stay.");
        for (i, (label, _, _)) in CHOICES.iter().enumerate() { item(&mut v, CHECK, [10, 30 + 14 * i as u16, 280, 12], 601 + i as u16, 0x80, label); }
        item(&mut v, STATIC, [10, 104, 280, 30], 608, 0x82, if private { "This private window's data ends when it closes; this clears it now." } else { "Clearing history also clears Raijin's address-bar history. Downloaded files stay on disk." });
        item(&mut v, STATIC, [10, 140, 280, 12], 609, 0x82, "");
        item(&mut v, BUTTON, [150, 172, 54, 16], 2, 0x80, "Cancel"); // owner, 2026-12-08: Cancel, then the action last
        item(&mut v, 0x50010001, [208, 172, 82, 16], 1, 0x80, "Clear selected data\u{2026}");
    }
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    #[test] fn dialogs_declare_every_control() {
        let count = |p| { let w: Vec<u16> = super::template(p, false).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect(); w[4] };
        assert_eq!(count(false), 10); assert_eq!(count(true), 8);
        assert_eq!(super::CHOICES.iter().fold(0, |k, c| k | c.1), 0x1D80);
    }
}
