// Minimal WebView2 COM access without crates. Method indexes come from WebView2.h (SDK 1.0.4258.31, the version the WPF
// shell uses); every call goes through `call` with the vtable slot written next to the interface method name.
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

pub type Hr = i32;
pub type Obj = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

#[link(name = "ole32")]
unsafe extern "system" {
    pub fn CoInitializeEx(reserved: *mut c_void, mode: u32) -> Hr;
    pub fn CoUninitialize();
    pub fn CoTaskMemFree(p: *mut c_void);
}

pub unsafe fn slot(obj: Obj, index: usize) -> *const c_void {
    unsafe { *(*(obj as *const *const *const c_void)).add(index) }
}
macro_rules! call {
    ($obj:expr, $index:expr, fn($($t:ty),*) $(, $arg:expr)*) => {{
        let f: unsafe extern "system" fn(crate::webview::Obj $(, $t)*) -> crate::webview::Hr = std::mem::transmute(crate::webview::slot($obj, $index));
        f($obj $(, $arg)*)
    }};
}
pub(crate) use call;

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

// Reads a COM-allocated string out-parameter and frees it.
pub unsafe fn take_string(p: *mut u16) -> String {
    if p.is_null() { return String::new(); }
    unsafe {
        let mut n = 0; while *p.add(n) != 0 { n += 1; }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        CoTaskMemFree(p as *mut c_void);
        s
    }
}
pub unsafe fn add_ref(obj: Obj) { unsafe { let f: unsafe extern "system" fn(Obj) -> u32 = std::mem::transmute(slot(obj, 1)); f(obj); } }
pub unsafe fn release(obj: Obj) { unsafe { if !obj.is_null() { let f: unsafe extern "system" fn(Obj) -> u32 = std::mem::transmute(slot(obj, 2)); f(obj); } } }

// Close does not consume the caller's reference. Some late completion arguments are borrowed.
pub unsafe fn close_view(controller: Obj) {
    unsafe { if !controller.is_null() { call!(controller, 24, fn()); } }
}
pub unsafe fn close_controller(controller: Obj, core: Obj) {
    unsafe {
        close_view(controller);
        release(core);
        release(controller);
    }
}

// What a handler object is for; the tab id routes events to their tab.
#[derive(Clone, Copy)]
pub enum Event { Environment, Controller, NavigationStarting, NavigationCompleted, SourceChanged, TitleChanged, Resource, NewWindow, LinkContextMenu, LinkMenuSelected, SetupController, SetupScripts, SetupNavigation, SetupSource, SetupPopup, SetupClose, SetupResource, ZoomChanged, Accelerator, History, ProcessInfos, ProcessFailed, TranslatorProcessFailed, SetupProcessFailed, BrowserExited, Suspended, ScriptsReady, DomLoaded, FrameCreated, ChildFrameCreated, FrameDomLoaded, FrameUrl, FrameDestroyed, CertificateError, ExternalScheme, ContentLoading, Permission, FramePermission, ScreenCapture, DevTools, SaveCheck, ShotMetrics, ShotData, FindStarted, DownloadStarting, DownloadState, DownloadBytes, ClearData, ClearController, StartupPrivacy, Reader, Media, TranslatorController, TranslatorNavigation, TranslatorNewWindow, TranslatorMessage, TranslateCollect, TranslateLang, ExtList, ExtAdded, ExtFind, ExtEnabled, ExtRemoved, WsShieldList, WsShieldAdded, WsShieldRemoved, DarkProbe, DarkLastLook, DiscardProbe, FrameDiscardProbe, ErrorPage, AudioChanged, CspPaused, CspBody, FrameFilterCommand, FrameFilterEnabled, FrameTargetAttached, FrameTargetEnabled, FrameRequestOrigin, SessionCookies, PageFullscreen, PopupSize, FaviconChanged, Favicon, PrintPdf, PrintDone, ScriptDialog, SignIn, StatusText, PdfProbe, PdfSaved, EngineUpdate, IdentityProbe, IdentityFrame, IdentityWorld }

impl Event {
    // SaveCheck is deliberately absent: it belongs to a download, which keeps running after its tab or window closes.
    fn tab_scoped(self) -> bool {
        use Event::*;
        matches!(self, NavigationStarting | NavigationCompleted | SourceChanged | TitleChanged | Resource
            | NewWindow | LinkContextMenu | ZoomChanged | AudioChanged | Accelerator | History | Suspended | ScriptsReady
            | DomLoaded | FrameCreated | ChildFrameCreated | CertificateError | ExternalScheme
            | ContentLoading | Permission | FramePermission | ScreenCapture | DownloadStarting
            | ShotMetrics | ShotData | Reader | Media | TranslateCollect | TranslateLang | DarkProbe | DarkLastLook | DiscardProbe | FrameDiscardProbe | ErrorPage | PopupSize | FaviconChanged | Favicon | ScriptDialog | SignIn | StatusText | PdfProbe | PdfSaved | ProcessFailed | CspPaused | FrameTargetAttached | FrameRequestOrigin)
    }
}

// The COM object and IUnknown prefix are shared. Slot 3 uses the SDK's
// invocation shape for this registration. Interface pointers are opaque Obj
// values at this boundary, and callback arguments remain borrowed during dispatch.
#[repr(C)]
pub struct Handler {
    vtbl: *const UnknownVtbl,
    refs: AtomicU32,
    iid: Guid,
    event: Event,
    tab: u64,
    generation: Option<u64>,
}

#[repr(C)]
struct UnknownVtbl {
    query: unsafe extern "system" fn(*mut Handler, *const Guid, *mut Obj) -> Hr,
    add: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
}
#[repr(C)]
struct HandlerVtbl<Invoke> {
    base: UnknownVtbl,
    invoke: Invoke,
}

const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const E_POINTER: Hr = 0x80004003u32 as Hr;
const E_NOINTERFACE: Hr = 0x80004002u32 as Hr;
pub const E_FAIL: Hr = 0x80004005u32 as Hr;

unsafe extern "system" fn query(this: *mut Handler, iid: *const Guid, out: *mut Obj) -> Hr {
    unsafe {
        if out.is_null() { return E_POINTER; }
        *out = std::ptr::null_mut();
        let Some(iid) = iid.as_ref() else { return E_POINTER; };
        if *iid != IID_IUNKNOWN && *iid != (*this).iid { return E_NOINTERFACE; }
        add(this);
        *out = this.cast();
        0
    }
}
unsafe extern "system" fn add(this: *mut Handler) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
unsafe extern "system" fn release_handler(this: *mut Handler) -> u32 {
    unsafe {
        let left = (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
        if left == 0 { drop(Box::from_raw(this)); }
        left
    }
}
unsafe fn dispatch(this: *mut Handler, first: usize, second: Obj) -> Hr {
    #[cfg(test)]
    if TEST_DISPATCH.with(|probe| {
        if let Some(result) = probe.borrow_mut().as_mut() {
            *result = (first, second);
            true
        } else { false }
    }) { return 0; }
    unsafe {
        let h = &*this;
        let current = match h.generation {
            Some(g) => crate::tab_controller_generation(h.tab) == Some(g),
            None => !h.event.tab_scoped() || crate::owned_popup::callback_live(h.tab),
        };
        if current && !(h.event.tab_scoped() && crate::browser_failed()) {
            crate::on_event(h.event, h.tab, first, second);
        }
    }
    0
}
unsafe extern "system" fn event(this: *mut Handler, sender: Obj, args: Obj) -> Hr {
    unsafe { dispatch(this, sender as usize, args) }
}
unsafe extern "system" fn status(this: *mut Handler, hr: Hr) -> Hr {
    unsafe { dispatch(this, hr as usize, std::ptr::null_mut()) }
}
unsafe extern "system" fn object_result(this: *mut Handler, hr: Hr, result: Obj) -> Hr {
    unsafe { dispatch(this, hr as usize, result) }
}
unsafe extern "system" fn string_result(this: *mut Handler, hr: Hr, result: *const u16) -> Hr {
    unsafe { dispatch(this, hr as usize, result.cast_mut().cast()) }
}
unsafe extern "system" fn bool_result(this: *mut Handler, hr: Hr, result: i32) -> Hr {
    unsafe { dispatch(this, hr as usize, (result != 0) as usize as Obj) }
}
// Keeps an enum/integer result (print status) as its own value.
unsafe extern "system" fn int_result(this: *mut Handler, hr: Hr, result: i32) -> Hr {
    unsafe { dispatch(this, hr as usize, result as isize as usize as Obj) }
}
const UNKNOWN: UnknownVtbl = UnknownVtbl { query, add, release: release_handler };
static EVENT: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Obj, Obj) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: event };
static STATUS: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Hr) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: status };
static OBJECT_RESULT: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Hr, Obj) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: object_result };
static STRING_RESULT: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Hr, *const u16) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: string_result };
static INT_RESULT: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Hr, i32) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: int_result };
static BOOL_RESULT: HandlerVtbl<unsafe extern "system" fn(*mut Handler, Hr, i32) -> Hr> =
    HandlerVtbl { base: UNKNOWN, invoke: bool_result };

fn contract(event: Event) -> (Guid, *const UnknownVtbl) {
    use Event::*;
    // Callback identities and Invoke signatures come from the pinned SDK's WebView2.h.
    // Keep the raw pointer to the whole vtable so COM can reach Invoke after the prefix.
    match event {
        // ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler
        Environment => (Guid(0x4e8a3389, 0xc9d8, 0x4bd2, [0xb6, 0xb5, 0x12, 0x4f, 0xee, 0x6c, 0xc1, 0x4d]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2CreateCoreWebView2ControllerCompletedHandler
        Controller | SetupController | TranslatorController | ClearController => (Guid(0x6c4819f3, 0xc9b7, 0x4260, [0x81, 0x27, 0xc9, 0xf5, 0xbd, 0xe7, 0xf6, 0x8c]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2NavigationStartingEventHandler
        NavigationStarting | SetupNavigation | TranslatorNavigation => (Guid(0x9adbe429, 0xf36d, 0x432b, [0x9d, 0xdc, 0xf8, 0x88, 0x1f, 0xbd, 0x76, 0xe3]), (&raw const EVENT).cast()),
        // ICoreWebView2NavigationCompletedEventHandler
        NavigationCompleted => (Guid(0xd33a35bf, 0x1c49, 0x4f98, [0x93, 0xab, 0x00, 0x6e, 0x05, 0x33, 0xfe, 0x1c]), (&raw const EVENT).cast()),
        // ICoreWebView2SourceChangedEventHandler
        SourceChanged | SetupSource => (Guid(0x3c067f9f, 0x5388, 0x4772, [0x8b, 0x48, 0x79, 0xf7, 0xef, 0x1a, 0xb3, 0x7c]), (&raw const EVENT).cast()),
        // ICoreWebView2DocumentTitleChangedEventHandler
        TitleChanged => (Guid(0xf5f2b923, 0x953e, 0x4042, [0x9f, 0x95, 0xf3, 0xa1, 0x18, 0xe1, 0xaf, 0xd4]), (&raw const EVENT).cast()),
        // ICoreWebView2WebResourceRequestedEventHandler
        Resource | SetupResource => (Guid(0xab00b74c, 0x15f1, 0x4646, [0x80, 0xe8, 0xe7, 0x63, 0x41, 0xd2, 0x5d, 0x71]), (&raw const EVENT).cast()),
        // ICoreWebView2NewWindowRequestedEventHandler
        NewWindow | SetupPopup | TranslatorNewWindow => (Guid(0xd4c185fe, 0xc81c, 0x4989, [0x97, 0xaf, 0x2d, 0x3f, 0xa7, 0xab, 0x56, 0x51]), (&raw const EVENT).cast()),
        // ICoreWebView2ContextMenuRequestedEventHandler
        // ICoreWebView2SaveFileSecurityCheckStartingEventHandler
        SaveCheck => (Guid(0x7899576c, 0x19e3, 0x57c8, [0xb7, 0xd1, 0x55, 0x80, 0x82, 0x92, 0xde, 0x57]), (&raw const EVENT).cast()),
        LinkContextMenu => (Guid(0x04d3fe1d, 0xab87, 0x42fb, [0xa8, 0x98, 0xda, 0x24, 0x1d, 0x35, 0xb6, 0x3c]), (&raw const EVENT).cast()),
        // ICoreWebView2CustomItemSelectedEventHandler
        LinkMenuSelected => (Guid(0x49e1d0bc, 0xfe9e, 0x4481, [0xb7, 0xc2, 0x32, 0x32, 0x4a, 0xa2, 0x19, 0x98]), (&raw const EVENT).cast()),
        // ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler
        SetupScripts | ScriptsReady => (Guid(0xb99369f3, 0x9b11, 0x47b5, [0xbc, 0x6f, 0x8e, 0x78, 0x95, 0xfc, 0xea, 0x17]), (&raw const STRING_RESULT).cast()),
        // ICoreWebView2WindowCloseRequestedEventHandler
        SetupClose => (Guid(0x5c19e9e0, 0x092f, 0x486b, [0xaf, 0xfa, 0xca, 0x82, 0x31, 0x91, 0x30, 0x39]), (&raw const EVENT).cast()),
        // ICoreWebView2ZoomFactorChangedEventHandler
        // ICoreWebView2IsDocumentPlayingAudioChangedEventHandler
        // ICoreWebView2ContainsFullScreenElementChangedEventHandler
        PageFullscreen => (Guid(0xe45d98b1, 0xafef, 0x45be, [0x8b, 0xaf, 0x6c, 0x77, 0x28, 0x86, 0x7f, 0x73]), (&raw const EVENT).cast()),
        AudioChanged => (Guid(0x5def109a, 0x2f4b, 0x49fa, [0xb7, 0xf6, 0x11, 0xc3, 0x9e, 0x51, 0x33, 0x28]), (&raw const EVENT).cast()),
        ZoomChanged => (Guid(0xb52d71d6, 0xc4df, 0x4543, [0xa9, 0x0c, 0x64, 0xa3, 0xe6, 0x0f, 0x38, 0xcb]), (&raw const EVENT).cast()),
        // ICoreWebView2AcceleratorKeyPressedEventHandler
        Accelerator => (Guid(0xb29c7e28, 0xfa79, 0x41a8, [0x8e, 0x44, 0x65, 0x81, 0x1c, 0x76, 0xdc, 0xb2]), (&raw const EVENT).cast()),
        // ICoreWebView2HistoryChangedEventHandler
        History => (Guid(0xc79a420c, 0xefd9, 0x4058, [0x92, 0x95, 0x3e, 0x8b, 0x4b, 0xca, 0xb6, 0x45]), (&raw const EVENT).cast()),
        // ICoreWebView2GetProcessExtendedInfosCompletedHandler
        ProcessInfos => (Guid(0xf45e55aa, 0x3bc2, 0x11ee, [0xbe, 0x56, 0x02, 0x42, 0xac, 0x12, 0x00, 0x02]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2ProcessFailedEventHandler
        ProcessFailed | SetupProcessFailed | TranslatorProcessFailed => (Guid(0x79e0aea4, 0x990b, 0x42d9, [0xaa, 0x1d, 0x0f, 0xcc, 0x2e, 0x5b, 0xc7, 0xf1]), (&raw const EVENT).cast()),
        // ICoreWebView2NewBrowserVersionAvailableEventHandler
        EngineUpdate => (Guid(0xf9a2976e, 0xd34e, 0x44fc, [0xad, 0xee, 0x81, 0xb6, 0xb5, 0x7c, 0xa9, 0x14]), (&raw const EVENT).cast()),
        // ICoreWebView2BrowserProcessExitedEventHandler
        BrowserExited => (Guid(0xfa504257, 0xa216, 0x4911, [0xa8, 0x60, 0xfe, 0x88, 0x25, 0x71, 0x28, 0x61]), (&raw const EVENT).cast()),
        // ICoreWebView2GetCookiesCompletedHandler
        SessionCookies => (Guid(0x5a4f5069, 0x5c15, 0x47c3, [0x86, 0x46, 0xf4, 0xde, 0x1c, 0x11, 0x66, 0x70]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2TrySuspendCompletedHandler
        Suspended => (Guid(0x00f206a7, 0x9d17, 0x4605, [0x91, 0xf6, 0x4e, 0x8e, 0x4d, 0xe1, 0x92, 0xe3]), (&raw const BOOL_RESULT).cast()),
        // ICoreWebView2DOMContentLoadedEventHandler
        DomLoaded => (Guid(0x4bac7e9c, 0x199e, 0x49ed, [0x87, 0xed, 0x24, 0x93, 0x03, 0xac, 0xf0, 0x19]), (&raw const EVENT).cast()),
        // ICoreWebView2FrameCreatedEventHandler
        FrameCreated => (Guid(0x38059770, 0x9baa, 0x11eb, [0xa8, 0xb3, 0x02, 0x42, 0xac, 0x13, 0x00, 0x03]), (&raw const EVENT).cast()),
        // ICoreWebView2FrameChildFrameCreatedEventHandler
        ChildFrameCreated => (Guid(0x569e40e7, 0x46b7, 0x563d, [0x83, 0xae, 0x10, 0x73, 0x15, 0x56, 0x64, 0xd7]), (&raw const EVENT).cast()),
        // ICoreWebView2FrameDOMContentLoadedEventHandler
        FrameDomLoaded => (Guid(0x38d9520d, 0x340f, 0x4d1e, [0xa7, 0x75, 0x43, 0xfc, 0xe9, 0x75, 0x36, 0x83]), (&raw const EVENT).cast()),
        // ICoreWebView2ExecuteScriptCompletedHandler
        FrameUrl | Reader | Media | TranslateCollect | TranslateLang | DarkProbe | DarkLastLook | DiscardProbe | FrameDiscardProbe | ErrorPage | PopupSize | PdfProbe => (Guid(0x49511172, 0xcc67, 0x4bca, [0x99, 0x23, 0x13, 0x71, 0x12, 0xf4, 0xc4, 0xcc]), (&raw const STRING_RESULT).cast()),
        // ICoreWebView2FaviconChangedEventHandler
        FaviconChanged => (Guid(0x2913da94, 0x833d, 0x4de0, [0x8d, 0xca, 0x90, 0x0f, 0xc5, 0x24, 0xa1, 0xa4]), (&raw const EVENT).cast()),
        // ICoreWebView2GetFaviconCompletedHandler (HRESULT, IStream*): the same shape as a string result
        Favicon => (Guid(0xa2508329, 0x7da8, 0x49d7, [0x8c, 0x05, 0xfa, 0x12, 0x5e, 0x4a, 0xee, 0x8d]), (&raw const STRING_RESULT).cast()),
        // ICoreWebView2ScriptDialogOpeningEventHandler
        ScriptDialog => (Guid(0xef381bf9, 0xafa8, 0x4e37, [0x91, 0xc4, 0x8a, 0xc4, 0x85, 0x24, 0xbd, 0xfb]), (&raw const EVENT).cast()),
        // ICoreWebView2BasicAuthenticationRequestedEventHandler
        SignIn => (Guid(0x58b4d6c2, 0x18d4, 0x497e, [0xb3, 0x9b, 0x9a, 0x96, 0x53, 0x3f, 0xa2, 0x78]), (&raw const EVENT).cast()),
        // ICoreWebView2StatusBarTextChangedEventHandler
        StatusText => (Guid(0xa5e3b0d0, 0x10df, 0x4156, [0xbf, 0xad, 0x3b, 0x43, 0x86, 0x7a, 0xca, 0xc6]), (&raw const EVENT).cast()),
        // ICoreWebView2PrintToPdfStreamCompletedHandler (HRESULT, IStream*)
        PrintPdf => (Guid(0x4c9f8229, 0x8f93, 0x444f, [0xa7, 0x11, 0x2c, 0x0d, 0xfd, 0x63, 0x59, 0xd5]), (&raw const STRING_RESULT).cast()),
        // ICoreWebView2PrintCompletedHandler (HRESULT, COREWEBVIEW2_PRINT_STATUS)
        PrintDone => (Guid(0x8fd80075, 0xed08, 0x42db, [0x85, 0x70, 0xf5, 0xd1, 0x49, 0x77, 0x46, 0x1e]), (&raw const INT_RESULT).cast()),
        // ICoreWebView2ShowSaveAsUICompletedHandler (HRESULT, COREWEBVIEW2_SAVE_AS_UI_RESULT)
        PdfSaved => (Guid(0xe24b07e3, 0x8169, 0x5c34, [0x99, 0x4a, 0x7f, 0x64, 0x78, 0x94, 0x6a, 0x3c]), (&raw const INT_RESULT).cast()),
        // ICoreWebView2FrameDestroyedEventHandler
        FrameDestroyed => (Guid(0x59dd7b4c, 0x9baa, 0x11eb, [0xa8, 0xb3, 0x02, 0x42, 0xac, 0x13, 0x00, 0x03]), (&raw const EVENT).cast()),
        // ICoreWebView2ServerCertificateErrorDetectedEventHandler
        CertificateError => (Guid(0x969b3a26, 0xd85e, 0x4795, [0x81, 0x99, 0xfe, 0xf5, 0x73, 0x44, 0xda, 0x22]), (&raw const EVENT).cast()),
        // ICoreWebView2LaunchingExternalUriSchemeEventHandler
        ExternalScheme => (Guid(0x74f712e0, 0x8165, 0x43a9, [0xa1, 0x3f, 0x0c, 0xce, 0x59, 0x7e, 0x75, 0xdf]), (&raw const EVENT).cast()),
        // ICoreWebView2ContentLoadingEventHandler
        ContentLoading => (Guid(0x364471e7, 0xf2be, 0x4910, [0xbd, 0xba, 0xd7, 0x20, 0x77, 0xd5, 0x1c, 0x4b]), (&raw const EVENT).cast()),
        // ICoreWebView2PermissionRequestedEventHandler
        Permission => (Guid(0x15e1c6a3, 0xc72a, 0x4df3, [0x91, 0xd7, 0xd0, 0x97, 0xfb, 0xec, 0x6b, 0xfd]), (&raw const EVENT).cast()),
        // ICoreWebView2FramePermissionRequestedEventHandler
        FramePermission => (Guid(0x845d0edd, 0x8bd8, 0x429b, [0x99, 0x15, 0x48, 0x21, 0x78, 0x9f, 0x23, 0xe9]), (&raw const EVENT).cast()),
        // ICoreWebView2ScreenCaptureStartingEventHandler
        ScreenCapture => (Guid(0xe24ff05a, 0x1db5, 0x59d9, [0x89, 0xf3, 0x3c, 0x86, 0x42, 0x68, 0xdb, 0x4a]), (&raw const EVENT).cast()),
        // ICoreWebView2DevToolsProtocolEventReceivedEventHandler
        CspPaused | FrameTargetAttached | FrameRequestOrigin => (Guid(0xe2fda4be, 0x5456, 0x406c, [0xa2, 0x61, 0x3d, 0x45, 0x21, 0x38, 0x36, 0x2c]), (&raw const EVENT).cast()),
        // ICoreWebView2CallDevToolsProtocolMethodCompletedHandler
        DevTools | IdentityProbe | IdentityFrame | IdentityWorld | CspBody | FrameFilterCommand | FrameFilterEnabled | FrameTargetEnabled | ShotMetrics | ShotData => (Guid(0x5c4889f0, 0x5ef6, 0x4c5a, [0x95, 0x2c, 0xd8, 0xf1, 0xb9, 0x2d, 0x05, 0x74]), (&raw const STRING_RESULT).cast()),
        // ICoreWebView2FindStartCompletedHandler
        FindStarted => (Guid(0x6a90ecaf, 0x44b0, 0x5bd9, [0x8f, 0x07, 0x19, 0x67, 0xe1, 0x7b, 0xe9, 0xfb]), (&raw const STATUS).cast()),
        // ICoreWebView2DownloadStartingEventHandler
        DownloadStarting => (Guid(0xefedc989, 0xc396, 0x41ca, [0x83, 0xf7, 0x07, 0xf8, 0x45, 0xa5, 0x57, 0x24]), (&raw const EVENT).cast()),
        // ICoreWebView2StateChangedEventHandler
        DownloadState => (Guid(0x81336594, 0x7ede, 0x4ba9, [0xbf, 0x71, 0xac, 0xf0, 0xa9, 0x5b, 0x58, 0xdd]), (&raw const EVENT).cast()),
        // ICoreWebView2BytesReceivedChangedEventHandler
        DownloadBytes => (Guid(0x828e8ab6, 0xd94c, 0x4264, [0x9c, 0xef, 0x52, 0x17, 0x17, 0x0d, 0x62, 0x51]), (&raw const EVENT).cast()),
        // ICoreWebView2ClearBrowsingDataCompletedHandler
        ClearData | StartupPrivacy => (Guid(0xe9710a06, 0x1d1d, 0x49b2, [0x82, 0x34, 0x22, 0x6f, 0x35, 0x84, 0x6a, 0xe5]), (&raw const STATUS).cast()),
        // ICoreWebView2WebMessageReceivedEventHandler
        TranslatorMessage => (Guid(0x57213f19, 0x00e6, 0x49fa, [0x8e, 0x07, 0x89, 0x8e, 0xa0, 0x1e, 0xcb, 0xd2]), (&raw const EVENT).cast()),
        // ICoreWebView2ProfileGetBrowserExtensionsCompletedHandler
        ExtList | ExtFind | WsShieldList => (Guid(0xfce16a1c, 0xf107, 0x4601, [0x8b, 0x75, 0xfc, 0x49, 0x40, 0xae, 0x25, 0xd0]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2ProfileAddBrowserExtensionCompletedHandler
        ExtAdded | WsShieldAdded => (Guid(0xdf1aab27, 0x82b9, 0x4ab6, [0xaa, 0xe8, 0x01, 0x7a, 0x49, 0x39, 0x8c, 0x14]), (&raw const OBJECT_RESULT).cast()),
        // ICoreWebView2BrowserExtensionEnableCompletedHandler
        ExtEnabled => (Guid(0x30c186ce, 0x7fad, 0x421f, [0xa3, 0xbc, 0xa8, 0xea, 0xf0, 0x71, 0xdd, 0xb8]), (&raw const STATUS).cast()),
        // ICoreWebView2BrowserExtensionRemoveCompletedHandler
        ExtRemoved | WsShieldRemoved => (Guid(0x8e41909a, 0x9b18, 0x4bb1, [0x8c, 0xdf, 0x93, 0x0f, 0x46, 0x7a, 0x50, 0xbe]), (&raw const STATUS).cast()),
    }
}

// The caller owns the initial reference; WebView2 retains registrations as needed.
pub fn handler(event: Event, tab: u64) -> *mut Handler {
    let (iid, vtbl) = contract(event);
    let generation = if event.tab_scoped() { crate::tab_controller_generation(tab) } else { None };
    Box::into_raw(Box::new(Handler { vtbl, refs: AtomicU32::new(1), iid, event, tab, generation }))
}

#[cfg(test)]
thread_local! {
    static TEST_DISPATCH: std::cell::RefCell<Option<(usize, Obj)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
mod callback_tests {
    use super::*;
    use std::ptr::{dangling_mut, null, null_mut};

    #[test]
    fn query_returns_only_the_registered_interface_and_iunknown() {
        let handler = handler(Event::FindStarted, 0);
        let obj = handler.cast();
        unsafe {
            let iid = (*handler).iid;
            for supported in [iid, IID_IUNKNOWN] {
                assert_eq!(query_interface(obj, &supported), Some(obj));
                assert_eq!((*handler).refs.load(Ordering::SeqCst), 2);
                release(obj);
            }
            for unsupported in [contract(Event::DevTools).0, Guid(0x00020400, 0, 0, IID_IUNKNOWN.3)] {
                let mut out = obj;
                assert_eq!(query(handler, &unsupported, &mut out), E_NOINTERFACE);
                assert!(out.is_null());
            }
            let mut out = obj;
            assert_eq!(query(handler, null(), &mut out), E_POINTER);
            assert!(out.is_null());
            assert_eq!(query(handler, &iid, null_mut()), E_POINTER);
            assert_eq!((*handler).refs.load(Ordering::SeqCst), 1);
            assert_eq!(release_handler(handler), 0);
        }
        assert!(contract(Event::FrameCreated).0 != contract(Event::ChildFrameCreated).0);
    }

    #[test]
    fn invoke_dispatches_with_the_sdks_five_argument_shapes() {
        let marker = dangling_mut::<u16>();
        let error = 0x80004005u32 as Hr;
        let assert_dispatch = |first, second| TEST_DISPATCH.with(|probe| assert_eq!(*probe.borrow(), Some((first, second))));
        TEST_DISPATCH.with(|probe| *probe.borrow_mut() = Some((0, null_mut())));
        unsafe {
            let frame = handler(Event::ChildFrameCreated, 7);
            let invoke: unsafe extern "system" fn(*mut Handler, Obj, Obj) -> Hr = std::mem::transmute(slot(frame.cast(), 3));
            assert_eq!(invoke(frame, marker.cast(), null_mut()), 0);
            assert_dispatch(marker as usize, null_mut());
            release(frame.cast());

            for event in [Event::FindStarted, Event::ClearData, Event::StartupPrivacy, Event::ExtEnabled, Event::ExtRemoved] {
                let completion = handler(event, 0);
                let invoke: unsafe extern "system" fn(*mut Handler, Hr) -> Hr = std::mem::transmute(slot(completion.cast(), 3));
                assert_eq!(invoke(completion, error), 0);
                assert_dispatch(error as usize, null_mut());
                release(completion.cast());
            }

            let completion = handler(Event::Controller, 0);
            let invoke: unsafe extern "system" fn(*mut Handler, Hr, Obj) -> Hr = std::mem::transmute(slot(completion.cast(), 3));
            assert_eq!(invoke(completion, error, marker.cast()), 0);
            assert_dispatch(error as usize, marker.cast());
            release(completion.cast());

            let completion = handler(Event::ScriptsReady, 0);
            let invoke: unsafe extern "system" fn(*mut Handler, Hr, *const u16) -> Hr = std::mem::transmute(slot(completion.cast(), 3));
            assert_eq!(invoke(completion, error, marker), 0);
            assert_dispatch(error as usize, marker.cast());
            release(completion.cast());

            let completion = handler(Event::Suspended, 0);
            let invoke: unsafe extern "system" fn(*mut Handler, Hr, i32) -> Hr = std::mem::transmute(slot(completion.cast(), 3));
            for result in [0, -1] {
                assert_eq!(invoke(completion, error, result), 0);
                assert_dispatch(error as usize, (result != 0) as usize as Obj);
            }
            release(completion.cast());
        }
        TEST_DISPATCH.with(|probe| *probe.borrow_mut() = None);
    }
}

pub const IID_ICOREWEBVIEW2_22: Guid = Guid(0xdb75dfc7, 0xa857, 0x4632, [0xa3, 0x98, 0x69, 0x69, 0xdd, 0xe2, 0x6c, 0x0a]);
pub const IID_CONTROLLER2: Guid = Guid(0xc979903e, 0xd4ca, 0x4228, [0x92, 0xeb, 0x47, 0xee, 0x3f, 0xa9, 0x6e, 0xab]);
pub const IID_ICOREWEBVIEW2_3: Guid = Guid(0xA0D6DF20, 0x3B92, 0x416D, [0xAA, 0x0C, 0x43, 0x7A, 0x9C, 0x72, 0x78, 0x57]);
pub const IID_ICOREWEBVIEW2_8: Guid = Guid(0xE9632730, 0x6E1E, 0x43AB, [0xB7, 0xB8, 0x7B, 0x2C, 0x9E, 0x62, 0xE0, 0x94]);
pub const IID_ICOREWEBVIEW2_19: Guid = Guid(0x6921f954, 0x79b0, 0x437f, [0xa9, 0x97, 0xc8, 0x58, 0x11, 0x89, 0x7c, 0x68]);
pub const IID_ICOREWEBVIEW2_20: Guid = Guid(0xb4bc1926, 0x7305, 0x11ee, [0xb9, 0x62, 0x02, 0x42, 0xac, 0x12, 0x00, 0x02]);
pub const IID_ENVIRONMENT13: Guid = Guid(0xaf641f58, 0x72b2, 0x11ee, [0xb9, 0x62, 0x02, 0x42, 0xac, 0x12, 0x00, 0x02]);
pub const IID_CORE2: Guid = Guid(0x9e8f0cf8, 0xe670, 0x4b5e, [0xb2, 0xbc, 0x73, 0xe0, 0x61, 0xe3, 0x18, 0x4c]);
pub const IID_CORE4: Guid = Guid(0x20d02d59, 0x6df2, 0x42dc, [0xbd, 0x06, 0xf9, 0x8a, 0x69, 0x4b, 0x13, 0x02]);
pub const IID_FRAME2: Guid = Guid(0x7a6a5834, 0xd185, 0x4dbf, [0xb6, 0x3f, 0x4a, 0x9b, 0xc4, 0x31, 0x07, 0xd4]);
pub const IID_FRAME3: Guid = Guid(0xb50d82cc, 0xcc28, 0x481d, [0x96, 0x14, 0xcb, 0x04, 0x88, 0x95, 0xe6, 0xa0]);
pub const IID_FRAME7: Guid = Guid(0x3598cfa2, 0xd85d, 0x5a9f, [0x92, 0x28, 0x4d, 0xde, 0x1f, 0x59, 0xec, 0x64]);
pub const IID_FRAMEINFO2: Guid = Guid(0x56f85cfa, 0x72c4, 0x11ee, [0xb9, 0x62, 0x02, 0x42, 0xac, 0x12, 0x00, 0x02]);

// QueryInterface for a newer interface version; the caller releases the result.
pub unsafe fn query_interface(obj: Obj, iid: &Guid) -> Option<Obj> {
    if obj.is_null() { return None; }
    unsafe {
        let mut out: Obj = std::ptr::null_mut();
        let f: unsafe extern "system" fn(Obj, *const Guid, *mut Obj) -> Hr = std::mem::transmute(slot(obj, 0));
        if f(obj, iid, &mut out) >= 0 && !out.is_null() { Some(out) } else { None }
    }
}
