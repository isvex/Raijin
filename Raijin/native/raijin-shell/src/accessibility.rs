// Screen-reader access for the custom-drawn browser frame (tabs, space headers, the new-tab button and the toolbar):
// the window's client area answers WM_GETOBJECT with an MSAA IAccessible whose children are those elements, with
// names, roles, states, screen locations and default actions (select a tab, open/close a space, press a button).
// Windows exposes it to UI Automation clients (Narrator, NVDA, JAWS) through its MSAA proxy. Default actions are
// posted to the window, so a screen reader's call never runs browser code inside its own request. Selecting a tab
// raises EVENT_OBJECT_SELECTION. Real child windows (address field, pages, native pages) keep their own access.
use crate::win32::client_to_screen;
use crate::{app, webview::{wide, Guid, Obj, Rect}};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};

const IID_UNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_DISPATCH: Guid = Guid(0x00020400, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ACCESSIBLE: Guid = Guid(0x618736E0, 0x3C3D, 0x11CF, [0x81, 0x0C, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]);
const E_NOTIMPL: i32 = 0x80004001u32 as i32; const E_INVALIDARG: i32 = 0x80070057u32 as i32; const E_NOINTERFACE: i32 = 0x80004002u32 as i32; const S_FALSE: i32 = 1;

#[link(name = "user32")]
unsafe extern "system" { fn NotifyWinEvent(event: u32, h: Obj, object: i32, child: i32); }
#[link(name = "kernel32")]
unsafe extern "system" { fn LoadLibraryExW(name: *const u16, file: Obj, flags: u32) -> Obj; }

// What each child is; the list is rebuilt from the live layout on every call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Tab(usize), Space(usize), NewTab, Button(usize), Star, Menu, Reader, Translate, Caption(usize), TabScroll(usize), NewSpace, Zoom, SidebarNav(usize) }
pub fn elements() -> Vec<(Kind, Rect)> {
    if crate::fullscreen::active(){return Vec::new();}
    let a = app();
    let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; unsafe { crate::GetClientRect(a.main, &mut client); }
    let s = crate::strip(client.right, client.bottom);
    // The strip in display order (pinned tabs, each space header with its tabs, other tabs), then new tab. Tabs in a
    // collapsed space are not shown, so they are not listed; the header says how many it holds.
    let mut strip: Vec<(Kind, Rect)> = Vec::new();
    for (i, r) in s.heads.iter().enumerate() { let r=crate::clipped_top(*r,client.right);if crate::visible(&r) { strip.push((Kind::Space(i), r)); } }
    for (i, r) in s.tabs.iter().enumerate() { let r=crate::clipped_top(*r,client.right);if crate::visible(&r) { strip.push((Kind::Tab(i), r)); } }
    strip.sort_by_key(|(_, r)| if crate::vertical() { (r.top, r.left) } else { (r.left, r.top) });
    let plus=crate::clipped_top(s.plus,client.right);if crate::visible(&plus) { strip.push((Kind::NewTab, plus)); }
    if !crate::vertical(){for (i,r) in crate::top_scroll_buttons(client.right).into_iter().enumerate(){strip.push((Kind::TabScroll(i),r));}let r=crate::clipped_top(crate::space_button(),client.right);if crate::visible(&r){strip.push((Kind::NewSpace,r));}}
    if !crate::vertical(){strip.sort_by_key(|(_,r)|(r.left,r.top));}
    let mut tools: Vec<(Kind, Rect)> = crate::toolbar_buttons().iter().enumerate().filter(|(_, r)| crate::visible(r)).map(|(i, r)| (Kind::Button(i), *r)).collect(); // Buttons that are not shown in this layout are not listed
    if crate::star_page().is_some() { tools.push((Kind::Star, crate::star_rect(client.right))); }
    if crate::web_page() { tools.push((Kind::Translate, crate::translate_rect(client.right))); tools.push((Kind::Reader, crate::reader_rect(client.right))); }
    if crate::zoom_label().is_some() { tools.push((Kind::Zoom, crate::zoom_rect(client.right))); }
    tools.push((Kind::Menu, crate::menu_rect(client.right)));
    tools.sort_by_key(|(_, r)| r.left);
    let captions = crate::frame::caption_buttons(client.right).iter().enumerate().map(|(i, r)| (Kind::Caption(i), *r)).collect::<Vec<_>>(); // The window's own minimize/maximize/close
    if crate::vertical() {
        let mut items = captions;
        items.extend(tools);
        items.extend(strip);
        if crate::sidebar() { items.extend(crate::nav_buttons(client.bottom).into_iter().enumerate().map(|(i, r)| (Kind::SidebarNav(i), r))); }
        items
    } else { strip.extend(captions); strip.extend(tools); strip }
}
fn on_screen(kind: Kind, r: &Rect) -> bool {
    match kind { Kind::Tab(_) | Kind::Space(_) | Kind::NewTab => crate::visible(r) && (!crate::vertical() || r.bottom > crate::side_top()), _ => crate::visible(r) }
}
pub fn name(kind: Kind) -> String {
    let a = app();
    match kind {
        Kind::Tab(i) => a.tabs.get(i).map_or(String::new(), |t| if t.title.is_empty() { "New tab".into() } else { t.title.clone() }),
        Kind::Space(i) => a.spaces.get(i).map_or(String::new(), |s| { let n = crate::kumo::count(s.id); format!("Kumo {}, {n} tab{}", s.name, if n == 1 { "" } else { "s" }) }),
        Kind::NewTab => "New tab".into(),
        Kind::NewSpace=>"New Kumo".into(),Kind::TabScroll(i)=>if i==0{"Scroll tabs left"}else{"Scroll tabs right"}.into(),
        Kind::Button(i) => ["Back", "Forward", if a.tabs.get(a.active).is_some_and(|t| t.loading) { "Stop" } else { "Reload" }, "Raijin Bolt", "Website dark mode", "Downloads", "Extensions", "Show or hide the sidebar"][i.min(7)].into(),
        Kind::Star => "Bookmark this page".into(),
        Kind::Menu => "Raijin menu".into(),
        Kind::Zoom => format!("Page zoom, {}%", crate::zoom_label().unwrap_or(100)),
        Kind::SidebarNav(i) => ["Saved", "History", "Downloads"][i].into(),
        Kind::Reader => "Reader mode".into(),
        Kind::Translate => "Translate page".into(),
        Kind::Caption(i) => ["Minimize", if crate::frame::maximized() { "Restore" } else { "Maximize" }, "Close"][i.min(2)].into(),
    }
}
fn description(kind: Kind) -> String {
    let a = app();
    match kind {
        Kind::Tab(i) => a.tabs.get(i).map_or(String::new(), |t| {
            let mut parts = Vec::new();
            if t.pinned { parts.push("Pinned".to_string()); }
            if let Some(s) = crate::kumo::index(t.space) { parts.push(format!("In Kumo {}", a.spaces[s].name)); }
            if t.muted { parts.push("Muted".into()); } else if t.playing { parts.push("Playing audio".into()); }
            if t.sleeping { parts.push("Sleeping".into()); }
            if t.loading { parts.push("Loading".into()); }
            if !t.internal && !t.url.is_empty() { parts.push(t.url.clone()); }
            parts.join(", ")
        }),
        Kind::Button(5) if crate::downloads::active() => "Downloads in progress".into(),
        _ => String::new(),
    }
}
fn role(kind: Kind) -> i32 {
    match kind { Kind::Tab(_) => 0x25, Kind::Space(_) => 0x40, Kind::Star => 0x2C, _ => 0x2B } // PAGETAB, OUTLINEBUTTON, CHECKBUTTON, PUSHBUTTON
}
fn state(kind: Kind, r: &Rect) -> i32 {
    let a = app();
    let mut s = if on_screen(kind, r) { 0 } else { 0x8000 | 0x10000 }; // INVISIBLE|OFFSCREEN
    match kind {
        Kind::Tab(i) => { s |= 0x200000; if i == a.active { s |= 0x2; } } // SELECTABLE, SELECTED
        Kind::Space(i) => s |= if a.spaces.get(i).is_some_and(|x| x.collapsed) { 0x400 } else { 0x200 }, // COLLAPSED/EXPANDED
        Kind::Button(0) | Kind::Button(1) => { let (b, f) = unsafe { crate::can_navigate(a.tabs.get(a.active).map_or(null_mut(), |t| t.core)) }; if !(if kind == Kind::Button(0) { b } else { f }) { s |= 0x1; } } // UNAVAILABLE
        Kind::TabScroll(i)=>if (i==0&&a.top_tab_scroll==0)||(i==1&&a.top_tab_scroll>=a.top_tab_max){s|=1;},
        Kind::Star => if crate::star_page().is_some_and(|(u, _)| a.bookmarks.contains(&u)) { s |= 0x10 | 0x8; },
        _ => {}
    }
    s
}
fn action(kind: Kind) -> &'static str {
    match kind { Kind::Tab(_) => "Select", Kind::Space(i) => if app().spaces.get(i).is_some_and(|s| s.collapsed) { "Expand" } else { "Collapse" }, Kind::Star => "Toggle", _ => "Press" }
}
// Runs a default action (posted by accDoDefaultAction): `index` is the child's position in elements().
pub unsafe fn perform(index: usize) {
    unsafe {
        let Some((kind, r)) = elements().get(index).copied() else { return };
        match kind {
            Kind::Tab(i) => crate::select(i),
            Kind::Space(i) => crate::kumo::toggle(i),
            Kind::NewTab => crate::new_tab(None),
            Kind::TabScroll(i)=>crate::scroll_top(crate::px(if i==0{-200.0}else{200.0})),Kind::NewSpace=>{crate::PostMessageW(app().main,0x8004,2,0);},
            Kind::Star => crate::bookmark_star(),
            Kind::Menu => crate::pagetools::menu(r),
            Kind::Zoom => crate::popups::zoom(r),
            Kind::SidebarNav(_) => { crate::on_click(false, (r.left + r.right) / 2, (r.top + r.bottom) / 2); }
            Kind::Reader => crate::reader::request(),
            Kind::Translate => crate::translator::show(),
            Kind::Caption(0) => { crate::ShowWindow(app().main, 6); }
            Kind::Caption(1) => crate::frame::toggle_maximize(),
            Kind::Caption(_) => { crate::PostMessageW(app().main, 0x0010, 0, 0); }
            Kind::Button(_) => { crate::on_click(false, (r.left + r.right) / 2, (r.top + r.bottom) / 2); }
        }
        crate::InvalidateRect(app().main, std::ptr::null(), 0);
    }
}
pub unsafe fn selection_changed(index: usize) {
    unsafe { if let Some(pos) = elements().iter().position(|(k, _)| *k == Kind::Tab(index)) { NotifyWinEvent(0x8006, app().main, -4, pos as i32 + 1); } } // EVENT_OBJECT_SELECTION, OBJID_CLIENT
}

// --- MSAA plumbing -----------------------------------------------------------------------------------------------
#[repr(C)] struct Variant { vt: u16, r: [u16; 3], val: i64, extra: i64 }
type Bstr = *mut u16;
struct Ole { alloc: unsafe extern "system" fn(*const u16) -> Bstr, lresult: unsafe extern "system" fn(*const Guid, usize, Obj) -> isize, standard: unsafe extern "system" fn(Obj, i32, *const Guid, *mut Obj) -> i32 }
fn ole() -> Option<&'static Ole> {
    static mut OLE: Option<Ole> = None;
    unsafe {
        if (*(&raw const OLE)).is_none() {
            let (aut, acc) = (LoadLibraryExW(wide("oleaut32.dll").as_ptr(), null_mut(), 0x800), LoadLibraryExW(wide("oleacc.dll").as_ptr(), null_mut(), 0x800)); // System32 only
            if aut.is_null() || acc.is_null() { return None; }
            let (a, l, s) = (crate::GetProcAddress(aut, b"SysAllocString\0".as_ptr()), crate::GetProcAddress(acc, b"LresultFromObject\0".as_ptr()), crate::GetProcAddress(acc, b"CreateStdAccessibleObject\0".as_ptr()));
            if a.is_null() || l.is_null() || s.is_null() { return None; }
            *(&raw mut OLE) = Some(Ole { alloc: std::mem::transmute(a), lresult: std::mem::transmute(l), standard: std::mem::transmute(s) });
        }
        (*(&raw const OLE)).as_ref()
    }
}
fn bstr(out: *mut Bstr, s: &str) -> i32 {
    unsafe { if out.is_null() { return E_INVALIDARG; } if s.is_empty() { *out = null_mut(); return S_FALSE; } let Some(o) = ole() else { return E_NOTIMPL }; *out = (o.alloc)(wide(s).as_ptr()); 0 }
}
// CHILDID_SELF (0) or a 1-based element.
fn child(v: *const Variant) -> Option<Option<(usize, Kind, Rect)>> {
    let v = unsafe { &*v };
    if v.vt != 3 { return None; } // VT_I4
    if v.val as i32 == 0 { return Some(None); }
    let i = (v.val as i32 - 1) as usize;
    elements().get(i).map(|(k, r)| Some((i, *k, *r)))
}

#[repr(C)] struct Accessible { vtbl: *const Vtbl, refs: AtomicU32, delegate:Obj, list:Obj, tab:u64 }
#[derive(Clone, Copy)]
#[repr(C)] struct Vtbl {
    query: unsafe extern "system" fn(*mut Accessible, *const Guid, *mut Obj) -> i32,
    add: unsafe extern "system" fn(*mut Accessible) -> u32,
    release: unsafe extern "system" fn(*mut Accessible) -> u32,
    type_count: unsafe extern "system" fn(*mut Accessible, *mut u32) -> i32,
    type_info: unsafe extern "system" fn(*mut Accessible, u32, u32, *mut Obj) -> i32,
    ids: unsafe extern "system" fn(*mut Accessible, *const Guid, *const *const u16, u32, u32, *mut i32) -> i32,
    invoke: unsafe extern "system" fn(*mut Accessible, i32, *const Guid, u32, u16, Obj, Obj, Obj, *mut u32) -> i32,
    parent: unsafe extern "system" fn(*mut Accessible, *mut Obj) -> i32,
    child_count: unsafe extern "system" fn(*mut Accessible, *mut i32) -> i32,
    child: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Obj) -> i32,
    name: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    value: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    description: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    role: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Variant) -> i32,
    state: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Variant) -> i32,
    help: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    help_topic: unsafe extern "system" fn(*mut Accessible, *mut Bstr, *const Variant, *mut i32) -> i32,
    shortcut: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    focus: unsafe extern "system" fn(*mut Accessible, *mut Variant) -> i32,
    selection: unsafe extern "system" fn(*mut Accessible, *mut Variant) -> i32,
    default_action: unsafe extern "system" fn(*mut Accessible, *const Variant, *mut Bstr) -> i32,
    select: unsafe extern "system" fn(*mut Accessible, i32, *const Variant) -> i32,
    location: unsafe extern "system" fn(*mut Accessible, *mut i32, *mut i32, *mut i32, *mut i32, *const Variant) -> i32,
    navigate: unsafe extern "system" fn(*mut Accessible, i32, *const Variant, *mut Variant) -> i32,
    hit_test: unsafe extern "system" fn(*mut Accessible, i32, i32, *mut Variant) -> i32,
    do_default: unsafe extern "system" fn(*mut Accessible, *const Variant) -> i32,
    put_name: unsafe extern "system" fn(*mut Accessible, *const Variant, Bstr) -> i32,
    put_value: unsafe extern "system" fn(*mut Accessible, *const Variant, Bstr) -> i32,
}
unsafe extern "system" fn query(this: *mut Accessible, iid: *const Guid, out: *mut Obj) -> i32 {
    unsafe {
        let g = &*iid; let same = |x: &Guid| g.0 == x.0 && g.1 == x.1 && g.2 == x.2 && g.3 == x.3;
        if same(&IID_UNKNOWN) || same(&IID_DISPATCH) || same(&IID_ACCESSIBLE) { *out = this as Obj; add(this); 0 } else { *out = null_mut(); E_NOINTERFACE }
    }
}
unsafe extern "system" fn add(this: *mut Accessible) -> u32 { unsafe { (*this).refs.fetch_add(1, Ordering::SeqCst) + 1 } }
unsafe extern "system" fn release(this: *mut Accessible) -> u32 { unsafe { let n = (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1; if n == 0 { let object=Box::from_raw(this);if !object.delegate.is_null(){crate::webview::release(object.delegate);}drop(object); } n } }
unsafe extern "system" fn type_count(_: *mut Accessible, n: *mut u32) -> i32 { unsafe { *n = 0; } 0 }
unsafe extern "system" fn type_info(_: *mut Accessible, _: u32, _: u32, _: *mut Obj) -> i32 { E_NOTIMPL }
unsafe extern "system" fn ids(_: *mut Accessible, _: *const Guid, _: *const *const u16, _: u32, _: u32, _: *mut i32) -> i32 { E_NOTIMPL }
unsafe extern "system" fn invoke(_: *mut Accessible, _: i32, _: *const Guid, _: u32, _: u16, _: Obj, _: Obj, _: Obj, _: *mut u32) -> i32 { E_NOTIMPL }
unsafe extern "system" fn parent(_: *mut Accessible, out: *mut Obj) -> i32 { unsafe { match ole() { Some(o) => (o.standard)(app().main, 0, &IID_DISPATCH, out), None => E_NOTIMPL } } } // OBJID_WINDOW
unsafe extern "system" fn child_count(_: *mut Accessible, n: *mut i32) -> i32 { unsafe { *n = elements().len() as i32; } 0 }
unsafe extern "system" fn child_obj(_: *mut Accessible, v: *const Variant, out: *mut Obj) -> i32 { unsafe { *out = null_mut(); } if child(v).is_some() { S_FALSE } else { E_INVALIDARG } } // Simple elements
unsafe extern "system" fn get_name(_: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 { match child(v) { Some(Some((_, k, _))) => bstr(out, &name(k)), Some(None) => bstr(out, "Browser controls"), None => E_INVALIDARG } }
unsafe extern "system" fn get_value(_: *mut Accessible, _: *const Variant, out: *mut Bstr) -> i32 { unsafe { *out = null_mut(); } S_FALSE }
unsafe extern "system" fn get_description(_: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 { match child(v) { Some(Some((_, k, _))) => bstr(out, &description(k)), Some(None) => bstr(out, ""), None => E_INVALIDARG } }
unsafe extern "system" fn get_role(_: *mut Accessible, v: *const Variant, out: *mut Variant) -> i32 {
    unsafe { let r = match child(v) { Some(Some((_, k, _))) => role(k), Some(None) => 0x0A, None => return E_INVALIDARG }; *out = Variant { vt: 3, r: [0; 3], val: r as i64, extra: 0 }; 0 } // ROLE_SYSTEM_CLIENT
}
unsafe extern "system" fn get_state(_: *mut Accessible, v: *const Variant, out: *mut Variant) -> i32 {
    unsafe { let s = match child(v) { Some(Some((_, k, r))) => state(k, &r), Some(None) => 0, None => return E_INVALIDARG }; *out = Variant { vt: 3, r: [0; 3], val: s as i64, extra: 0 }; 0 }
}
unsafe extern "system" fn get_help(_: *mut Accessible, _: *const Variant, out: *mut Bstr) -> i32 { unsafe { *out = null_mut(); } S_FALSE }
unsafe extern "system" fn get_help_topic(_: *mut Accessible, _: *mut Bstr, _: *const Variant, _: *mut i32) -> i32 { E_NOTIMPL }
unsafe extern "system" fn get_shortcut(_: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 {
    let keys = match child(v) { Some(Some((_, k, _))) => match k { Kind::NewTab => "Ctrl+T", Kind::Button(0) => "Alt+Left", Kind::Button(1) => "Alt+Right", Kind::Button(2) => "F5", Kind::Button(4) => "Ctrl+Shift+D", Kind::Button(5) => "Ctrl+J", Kind::Star => "Ctrl+D", Kind::Tab(_) => "Ctrl+Tab", _ => "" }, Some(None) => "", None => return E_INVALIDARG };
    bstr(out, keys)
}
unsafe extern "system" fn get_focus(_: *mut Accessible, out: *mut Variant) -> i32 { unsafe { *out = Variant { vt: 0, r: [0; 3], val: 0, extra: 0 }; } S_FALSE }
unsafe extern "system" fn get_selection(_: *mut Accessible, out: *mut Variant) -> i32 {
    unsafe {
        match elements().iter().position(|(k, _)| *k == Kind::Tab(app().active)) { Some(p) => { *out = Variant { vt: 3, r: [0; 3], val: p as i64 + 1, extra: 0 }; 0 } None => { *out = Variant { vt: 0, r: [0; 3], val: 0, extra: 0 }; S_FALSE } }
    }
}
unsafe extern "system" fn get_default_action(_: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 { match child(v) { Some(Some((_, k, _))) => bstr(out, action(k)), Some(None) => bstr(out, ""), None => E_INVALIDARG } }
unsafe extern "system" fn select(_: *mut Accessible, flags: i32, v: *const Variant) -> i32 {
    unsafe { match child(v) { Some(Some((i, Kind::Tab(_), _))) if flags & 0x2 != 0 => { crate::PostMessageW(app().main, 0x8006, i, 0); 0 } Some(_) => S_FALSE, None => E_INVALIDARG } } // SELFLAG_TAKESELECTION
}
unsafe extern "system" fn location(_: *mut Accessible, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32, v: *const Variant) -> i32 {
    unsafe {
        let r = match child(v) { Some(Some((_, _, r))) => r, Some(None) => { let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c); Rect { bottom: crate::content_top(), ..c } } None => return E_INVALIDARG };
        let mut p = [r.left, r.top]; client_to_screen(app().main, &mut p);
        *x = p[0]; *y = p[1]; *w = r.right - r.left; *h = r.bottom - r.top; 0
    }
}
unsafe extern "system" fn navigate(_: *mut Accessible, dir: i32, v: *const Variant, out: *mut Variant) -> i32 {
    unsafe {
        let n = elements().len() as i64;
        let from = match child(v) { Some(Some((i, _, _))) => i as i64 + 1, Some(None) => 0, None => return E_INVALIDARG };
        let to = match dir { 7 => 1, 8 => n, 5 | 4 | 2 if from > 0 => from + 1, 6 | 3 | 1 if from > 0 => from - 1, _ => 0 }; // FIRSTCHILD, LASTCHILD, NEXT/RIGHT/DOWN, PREVIOUS/LEFT/UP
        if to < 1 || to > n { *out = Variant { vt: 0, r: [0; 3], val: 0, extra: 0 }; return S_FALSE; }
        *out = Variant { vt: 3, r: [0; 3], val: to, extra: 0 }; 0
    }
}
unsafe extern "system" fn hit_test(_: *mut Accessible, x: i32, y: i32, out: *mut Variant) -> i32 {
    unsafe {
        let mut p = [x, y]; crate::win32::screen_to_client(app().main, &mut p);
        let hit = elements().iter().position(|(k, r)| on_screen(*k, r) && p[0] >= r.left && p[0] < r.right && p[1] >= r.top && p[1] < r.bottom);
        *out = Variant { vt: 3, r: [0; 3], val: hit.map_or(0, |i| i as i64 + 1), extra: 0 }; 0
    }
}
unsafe extern "system" fn do_default(_: *mut Accessible, v: *const Variant) -> i32 {
    unsafe { match child(v) { Some(Some((i, _, _))) => { crate::PostMessageW(app().main, 0x8006, i, 0); 0 } Some(None) => S_FALSE, None => E_INVALIDARG } }
}
unsafe extern "system" fn put_name(_: *mut Accessible, _: *const Variant, _: Bstr) -> i32 { E_NOTIMPL }
unsafe extern "system" fn put_value(_: *mut Accessible, _: *const Variant, _: Bstr) -> i32 { E_NOTIMPL }
static VTBL: Vtbl = Vtbl { query, add, release, type_count, type_info, ids, invoke, parent, child_count, child: child_obj, name: get_name, value: get_value, description: get_description, role: get_role, state: get_state, help: get_help, help_topic: get_help_topic, shortcut: get_shortcut, focus: get_focus, selection: get_selection, default_action: get_default_action, select, location, navigate, hit_test, do_default, put_name, put_value };

// Popup providers store the original HWND and serial. A retained COM reference or
// a queued action cannot resolve against a replacement popup, even if Windows reuses its HWND.
fn popup_target(this: *mut Accessible) -> (Obj, usize) {
    unsafe { ((*this).list, (*this).tab as usize) }
}
fn popup_controls(this: *mut Accessible) -> Vec<crate::popups::AccessibleControl> {
    let (window, serial) = popup_target(this);
    if is_suggestion_list(this) { crate::addressbar::accessible_controls(window, serial) }
    else { crate::popups::accessible_controls(window, serial) }
}
fn is_suggestion_list(this: *mut Accessible) -> bool {
    unsafe { std::ptr::eq((*this).vtbl, &SUGGESTIONS_VTBL) }
}
fn popup_serial(this: *mut Accessible, window: Obj) -> Option<usize> {
    if is_suggestion_list(this) { crate::addressbar::accessible_serial(window) }
    else { crate::popups::serial(window) }
}
fn simple_id(v: *const Variant) -> Option<i32> {
    unsafe { ((*v).vt == 3).then_some((*v).val as i32).filter(|id| *id >= 0) }
}
fn popup_control(this: *mut Accessible, v: *const Variant) -> Option<crate::popups::AccessibleControl> {
    popup_controls(this).into_iter().nth(simple_id(v)?.checked_sub(1)? as usize)
}
unsafe fn integer_result(out: *mut Variant, value: Option<i32>) -> i32 {
    unsafe { *out = Variant { vt: if value.is_some() { 3 } else { 0 }, r: [0; 3], val: value.unwrap_or(0) as i64, extra: 0 }; }
    if value.is_some() { 0 } else { S_FALSE }
}
unsafe extern "system" fn popup_parent(this: *mut Accessible, out: *mut Obj) -> i32 {
    unsafe {
        let (window, serial) = popup_target(this);
        let Some(o) = ole() else { return E_NOTIMPL; };
        if popup_serial(this, window) != Some(serial) { *out = null_mut(); return S_FALSE; }
        (o.standard)(window, 0, &IID_DISPATCH, out)
    }
}
unsafe extern "system" fn popup_count(this: *mut Accessible, out: *mut i32) -> i32 {
    unsafe { *out = popup_controls(this).len() as i32; } 0
}
unsafe extern "system" fn popup_child(this: *mut Accessible, v: *const Variant, out: *mut Obj) -> i32 {
    unsafe { *out = null_mut(); }
    if simple_id(v) == Some(0) || popup_control(this, v).is_some() { S_FALSE } else { E_INVALIDARG }
}
unsafe extern "system" fn popup_name(this: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 {
    if simple_id(v) == Some(0) {
        let (window, serial) = popup_target(this);
        let name = if is_suggestion_list(this) { if popup_serial(this, window) == Some(serial) { "Address suggestions" } else { "" } }
            else { crate::popups::accessible_name(window, serial).unwrap_or("") };
        return bstr(out, name);
    }
    popup_control(this, v).map_or(E_INVALIDARG, |control| bstr(out, &control.name))
}
unsafe extern "system" fn popup_description(this: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 {
    if simple_id(v) == Some(0) { return bstr(out, ""); }
    popup_control(this, v).map_or(E_INVALIDARG, |control| bstr(out, &control.description))
}
unsafe extern "system" fn popup_role(this: *mut Accessible, v: *const Variant, out: *mut Variant) -> i32 {
    unsafe {
        if simple_id(v) == Some(0) { return integer_result(out, Some(if is_suggestion_list(this) { 0x21 } else { 0x0A })); } // LIST or CLIENT
        popup_control(this, v).map_or(E_INVALIDARG, |control| integer_result(out, Some(control.role)))
    }
}
unsafe extern "system" fn popup_state(this: *mut Accessible, v: *const Variant, out: *mut Variant) -> i32 {
    unsafe {
        if simple_id(v) == Some(0) {
            let (window, serial) = popup_target(this);
            let state = if popup_serial(this, window) == Some(serial) { 0 } else { 0x8001 }; // INVISIBLE | UNAVAILABLE
            return integer_result(out, Some(state));
        }
        popup_control(this, v).map_or(E_INVALIDARG, |control| integer_result(out, Some(control.state)))
    }
}
unsafe extern "system" fn popup_focus(this: *mut Accessible, out: *mut Variant) -> i32 {
    let child = popup_controls(this).iter().position(|control| control.state & 4 != 0);
    unsafe { integer_result(out, child.map(|i| i as i32 + 1)) }
}
unsafe extern "system" fn popup_empty(_: *mut Accessible, out: *mut Variant) -> i32 {
    unsafe { integer_result(out, None) }
}
unsafe extern "system" fn popup_action_name(this: *mut Accessible, v: *const Variant, out: *mut Bstr) -> i32 {
    if simple_id(v) == Some(0) { return bstr(out, ""); }
    popup_control(this, v).map_or(E_INVALIDARG, |control| bstr(out, control.action))
}
unsafe fn post_popup_input(this: *mut Accessible, v: *const Variant, message: u32) -> i32 {
    unsafe {
        if simple_id(v) == Some(0) { return S_FALSE; }
        let Some(control) = popup_control(this, v) else { return E_INVALIDARG; };
        if control.action.is_empty() { return S_FALSE; }
        let (window, serial) = popup_target(this);
        if crate::PostMessageW(window, message, simple_id(v).unwrap_or_default() as usize, serial as isize) == 0 { S_FALSE } else { 0 }
    }
}
unsafe extern "system" fn popup_select(this: *mut Accessible, flags: i32, v: *const Variant) -> i32 {
    if flags != 1 && !(is_suggestion_list(this) && matches!(flags, 2 | 3)) { return S_FALSE; }
    unsafe { post_popup_input(this, v, crate::popups::ACCESSIBLE_FOCUS) }
}
unsafe extern "system" fn popup_invoke(this: *mut Accessible, v: *const Variant) -> i32 {
    unsafe { post_popup_input(this, v, crate::popups::ACCESSIBLE_ACTION) }
}
unsafe extern "system" fn popup_location(this: *mut Accessible, x: *mut i32, y: *mut i32, w: *mut i32, h: *mut i32, v: *const Variant) -> i32 {
    unsafe {
        let (window, serial) = popup_target(this);
        let r = if simple_id(v) == Some(0) && popup_serial(this, window) == Some(serial) {
            let mut r = crate::NONE;
            crate::GetClientRect(window, &mut r);
            r
        } else if let Some(control) = popup_control(this, v) { control.rect } else { return E_INVALIDARG; };
        let mut p = [r.left, r.top];
        client_to_screen(window, &mut p);
        (*x, *y, *w, *h) = (p[0], p[1], r.right - r.left, r.bottom - r.top);
        0
    }
}
unsafe extern "system" fn popup_navigate(this: *mut Accessible, direction: i32, v: *const Variant, out: *mut Variant) -> i32 {
    let n = popup_controls(this).len() as i32;
    let Some(from) = simple_id(v).filter(|id| *id <= n) else { return E_INVALIDARG; };
    let to = match direction {
        7 if from == 0 => 1, 8 if from == 0 => n, // FIRSTCHILD, LASTCHILD
        5 if from > 0 => from + 1, 6 if from > 0 => from - 1, // NEXT, PREVIOUS
        _ => 0,
    };
    unsafe { integer_result(out, (1..=n).contains(&to).then_some(to)) }
}
unsafe extern "system" fn popup_hit_test(this: *mut Accessible, x: i32, y: i32, out: *mut Variant) -> i32 {
    unsafe {
        let (window, serial) = popup_target(this);
        let mut p = [x, y];
        let mut r = crate::NONE;
        if popup_serial(this, window) != Some(serial) || crate::win32::screen_to_client(window, &mut p) == 0
            || crate::GetClientRect(window, &mut r) == 0 { return integer_result(out, None); }
        let inside = |r: Rect| p[0] >= r.left && p[0] < r.right && p[1] >= r.top && p[1] < r.bottom;
        let child = inside(r).then(|| popup_controls(this).iter().position(|c| inside(c.rect)).map_or(0, |i| i as i32 + 1));
        integer_result(out, child)
    }
}
static POPUP_VTBL: Vtbl = Vtbl {
    parent: popup_parent, child_count: popup_count, child: popup_child, name: popup_name, description: popup_description,
    role: popup_role, state: popup_state, focus: popup_focus, selection: popup_empty, shortcut: get_help,
    default_action: popup_action_name, select: popup_select, location: popup_location, navigate: popup_navigate,
    hit_test: popup_hit_test, do_default: popup_invoke, ..VTBL
};
static SUGGESTIONS_VTBL: Vtbl = Vtbl { selection: popup_focus, ..POPUP_VTBL };
pub unsafe fn get_suggestions_object(window: Obj, w: usize, l: isize) -> Option<isize> {
    if l as i32 != -4 { return None; }
    let serial = crate::addressbar::accessible_serial(window)?;
    unsafe { marshal_client(w, &SUGGESTIONS_VTBL, window, serial) }
}
pub unsafe fn get_popup_object(window: Obj, w: usize, l: isize) -> Option<isize> {
    if l as i32 != -4 { return None; }
    let serial = crate::popups::serial(window)?;
    unsafe { marshal_client(w, &POPUP_VTBL, window, serial) }
}
pub unsafe fn popup_event(event: u32, window: Obj, child: i32) {
    unsafe { NotifyWinEvent(event, window, -4, child); } // OBJID_CLIENT
}

// WM_GETOBJECT for OBJID_CLIENT; anything else goes to the default handling.
pub unsafe fn get_object(w: usize, l: isize) -> Option<isize> {
    if l as i32 != -4 { return None; }
    unsafe { marshal_client(w, &VTBL, null_mut(), 0) }
}
unsafe fn marshal_client(w: usize, vtbl: &'static Vtbl, window: Obj, serial: usize) -> Option<isize> {
    unsafe {
        let o = ole()?;
        let obj = Box::into_raw(Box::new(Accessible { vtbl, refs: AtomicU32::new(1), delegate: null_mut(), list: window, tab: serial as u64 }));
        let result = (o.lresult)(&IID_ACCESSIBLE, w, obj as Obj); // Takes its own reference
        release(obj);
        Some(result)
    }
}

// Keep the standard list provider's names, states, selection, geometry and type information.
// Its advertised item action is routed to our guarded page queue instead of relying on a
// synthetic stock double-click. UIA's own WM_GETOBJECT path remains handled by the control.
macro_rules! list_forward {
    ($name:ident,$field:ident $(,$arg:ident:$ty:ty)*) => {
        unsafe extern "system" fn $name(this:*mut Accessible $(,$arg:$ty)*)->i32{unsafe{
            let object=(*this).delegate as *mut Accessible;
            let table=*(object as *mut *const Vtbl);
            ((*table).$field)(object $(,$arg)*)
        }}
    };
}
list_forward!(list_type_count,type_count,n:*mut u32);
list_forward!(list_type_info,type_info,index:u32,locale:u32,out:*mut Obj);
list_forward!(list_ids,ids,iid:*const Guid,names:*const *const u16,count:u32,locale:u32,out:*mut i32);
list_forward!(list_parent,parent,out:*mut Obj);
list_forward!(list_child_count,child_count,out:*mut i32);
list_forward!(list_child,child,child:*const Variant,out:*mut Obj);
list_forward!(list_name,name,child:*const Variant,out:*mut Bstr);
list_forward!(list_value,value,child:*const Variant,out:*mut Bstr);
list_forward!(list_description,description,child:*const Variant,out:*mut Bstr);
list_forward!(list_role,role,child:*const Variant,out:*mut Variant);
list_forward!(list_state,state,child:*const Variant,out:*mut Variant);
list_forward!(list_help,help,child:*const Variant,out:*mut Bstr);
list_forward!(list_help_topic,help_topic,file:*mut Bstr,child:*const Variant,out:*mut i32);
list_forward!(list_shortcut,shortcut,child:*const Variant,out:*mut Bstr);
list_forward!(list_focus,focus,out:*mut Variant);
list_forward!(list_selection,selection,out:*mut Variant);
list_forward!(list_default_action,default_action,child:*const Variant,out:*mut Bstr);
list_forward!(list_select,select,flags:i32,child:*const Variant);
list_forward!(list_location,location,x:*mut i32,y:*mut i32,width:*mut i32,height:*mut i32,child:*const Variant);
list_forward!(list_navigate,navigate,direction:i32,child:*const Variant,out:*mut Variant);
list_forward!(list_hit_test,hit_test,x:i32,y:i32,out:*mut Variant);
list_forward!(list_put_name,put_name,child:*const Variant,value:Bstr);
list_forward!(list_put_value,put_value,child:*const Variant,value:Bstr);
unsafe extern "system" fn list_do_default(this:*mut Accessible,child:*const Variant)->i32{unsafe{
    if child.is_null()||(*child).vt!=3{return E_INVALIDARG;}
    let id=(*child).val as i32;if id==0{return S_FALSE;}if id<0{return E_INVALIDARG;}
    if crate::library::accessible_open((*this).list,(*this).tab,(id-1) as usize){0}else{E_INVALIDARG}
}}
#[repr(C)]struct DispatchArgs{values:*const Variant,named:*const i32,count:u32,named_count:u32}
unsafe extern "system" fn list_invoke(this:*mut Accessible,id:i32,iid:*const Guid,locale:u32,flags:u16,args:Obj,result:Obj,exception:Obj,arg_error:*mut u32)->i32{unsafe{
    if id == -5018 && !args.is_null(){ // DISPID_ACC_DODEFAULTACTION
        let args=&*(args as *const DispatchArgs);
        if args.count!=1||args.values.is_null(){return E_INVALIDARG;}
        if !result.is_null(){*(result as *mut Variant)=Variant{vt:0,r:[0;3],val:0,extra:0};}
        return list_do_default(this,args.values);
    }
    let object=(*this).delegate as *mut Accessible;let table=*(object as *mut *const Vtbl);
    ((*table).invoke)(object,id,iid,locale,flags,args,result,exception,arg_error)
}}
static LIST_VTBL:Vtbl=Vtbl{query,add,release,type_count:list_type_count,type_info:list_type_info,ids:list_ids,invoke:list_invoke,parent:list_parent,child_count:list_child_count,child:list_child,name:list_name,value:list_value,description:list_description,role:list_role,state:list_state,help:list_help,help_topic:list_help_topic,shortcut:list_shortcut,focus:list_focus,selection:list_selection,default_action:list_default_action,select:list_select,location:list_location,navigate:list_navigate,hit_test:list_hit_test,do_default:list_do_default,put_name:list_put_name,put_value:list_put_value};
pub unsafe fn list_object(list:Obj,tab:u64,w:usize)->Option<isize>{unsafe{
    let o=ole()?;let mut delegate=null_mut();
    if (o.standard)(list,-4,&IID_ACCESSIBLE,&mut delegate)<0||delegate.is_null(){return None;}
    let object=Box::into_raw(Box::new(Accessible{vtbl:&LIST_VTBL,refs:AtomicU32::new(1),delegate,list,tab}));
    let result=(o.lresult)(&IID_ACCESSIBLE,w,object as Obj);release(object);Some(result)
}}
