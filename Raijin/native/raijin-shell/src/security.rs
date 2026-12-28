// WPF content-controller boundaries (MainWindow.xaml.cs / MainWindow.Security.cs).
// Host bridge and certificate click-through stay disabled; external launches require browser-owned authorization.
// COM slots/GUIDs: the same pinned WebView2 SDK 1.0.4258.31 header as webview.rs.
use crate::webview::{self, call, handler, Event, Guid, Obj};
use std::ptr::null_mut;

const CORE14: Guid = Guid(0x6daa4f10, 0x4a90, 0x4753, [0x88, 0x98, 0x77, 0xc5, 0xdf, 0x53, 0x41, 0x65]);
const CORE18: Guid = Guid(0x7a626017, 0x28be, 0x49b2, [0xb8, 0x65, 0x3b, 0xa2, 0xb3, 0x52, 0x2d, 0x90]);
const CORE27: Guid = Guid(0x00fbe33b,0x8c07,0x517c,[0xaa,0x23,0x0d,0xdd,0x4b,0x5f,0x6f,0xa0]);

pub unsafe fn configure(core: Obj, tab: u64) -> bool {
    unsafe {
        let mut settings: Obj = null_mut();
        if call!(core, 3, fn(*mut Obj), &mut settings) < 0 || settings.is_null() { return false; }
        let mut ok = true;
        // ICoreWebView2Settings: get/put_IsWebMessageEnabled, AreHostObjectsAllowed.
        for (get, put) in [(5, 6), (15, 16)] {
            let set = call!(settings, put, fn(i32), 0);
            let mut enabled = 1i32;
            let read = call!(settings, get, fn(*mut i32), &mut enabled);
            ok &= set >= 0 && read >= 0 && enabled == 0;
        }
        webview::release(settings);
        crate::identity::configure(core, tab); // identify exactly as Microsoft Edge on this engine (identity.rs)
        for (iid, slot, event) in [(&CORE14, 106, Event::CertificateError), (&CORE18, 117, Event::ExternalScheme), (&CORE27,133,Event::ScreenCapture)] {
            let Some(interface) = webview::query_interface(core, iid) else { return false; };
            let h = handler(event, tab); let mut token = 0i64;
            let hr = call!(interface, slot, fn(*mut webview::Handler, *mut i64), h, &mut token);
            webview::release(h as Obj); webview::release(interface);
            ok &= hr >= 0;
        }
        for(slot,event)in [(9,Event::ContentLoading),(23,Event::Permission)]{
            let h=handler(event,tab);let mut token=0;
            ok &= call!(core,slot,fn(*mut webview::Handler,*mut i64),h,&mut token)>=0;
            webview::release(h as Obj);
        }
        ok
    }
}

pub unsafe fn cancel_certificate(args: Obj) -> bool {
    // ICoreWebView2ServerCertificateErrorDetectedEventArgs.put_Action(Cancel=1).
    unsafe { !args.is_null() && call!(args, 7, fn(i32), 1) >= 0 }
}
pub unsafe fn cancel_external_scheme(args: Obj) -> bool {
    // ICoreWebView2LaunchingExternalUriSchemeEventArgs.put_Cancel(TRUE).
    unsafe { !args.is_null() && call!(args, 7, fn(i32), 1) >= 0 }
}

pub unsafe fn external_scheme(tab: u64, sender: Obj, args: Obj) -> bool {
    unsafe {
        if args.is_null() { return false; }
        if let Some(handoff) = crate::external_app::handoff(tab, sender, args) {
            crate::security_check("external-scheme-eligible", true);
            // In production, leave WebView2's safety checks, prompt and remembered choice in control.
            // The owned fixture records the eligible decision and cancels before any dispatch.
            if matches!(handoff, crate::external_app::Handoff::WebView) { return true; }
        }
        let canceled = cancel_external_scheme(args);
        crate::security_check("external-scheme-cancel", canceled);
        canceled
    }
}
