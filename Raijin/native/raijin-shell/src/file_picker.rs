//! Windows Common Item Dialog for browser-selected files and folders.
use crate::{app, call, webview::{self, Guid, Obj, wide}};
use std::{path::{Path, PathBuf}, ptr::null_mut};

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(class: *const Guid, outer: Obj, context: u32, interface: *const Guid, out: *mut Obj) -> i32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(path: *const u16, bind: Obj, interface: *const Guid, out: *mut Obj) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" { fn IsWindowEnabled(window: Obj) -> i32; }
const OPEN: Guid = Guid(0xdc1c5a9c, 0xe88a, 0x4dde, [0xa5,0xa1,0x60,0xf8,0x2a,0x20,0xae,0xf7]);
const FILE_OPEN: Guid = Guid(0xd57c7288, 0xd4ad, 0x4768, [0xbe,0x02,0x9d,0x96,0x95,0x32,0xd9,0x60]);
const SAVE: Guid = Guid(0xc0b4e2f3, 0xba21, 0x4773, [0x8d,0xba,0x33,0x5e,0xc9,0x46,0xeb,0x8b]);
const FILE_SAVE: Guid = Guid(0x84bccd23, 0x5fde, 0x4cdb, [0xae,0xa4,0xaf,0x64,0xb8,0x3d,0x78,0xab]);
const SHELL_ITEM: Guid = Guid(0x43826d1e, 0xe718, 0x42ee, [0xbc,0x55,0xa1,0xe2,0x61,0xc3,0x7b,0xfe]);
const CANCELED: i32 = 0x800704c7u32 as i32;
static mut DOWNLOAD: Obj = null_mut();

struct Com(Obj);
impl Drop for Com {
    fn drop(&mut self) { unsafe { webview::release(self.0); } }
}
#[repr(C)]
struct Filter { label: *const u16, pattern: *const u16 }

#[derive(PartialEq, Eq)]
pub enum Kind { Open, Save, Folder, Download }
pub struct Request<'a> {
    pub kind: Kind,
    pub title: &'a str,
    pub name: &'a str,
    pub filters: &'a [(&'a str, &'a str)],
    pub extension: &'a str,
    pub initial: Option<&'a Path>,
}

pub unsafe fn cancel_download() {
    unsafe {
        let picker = *(&raw const DOWNLOAD);
        if !picker.is_null() { call!(picker, 23, fn(i32), CANCELED); }
    }
}

pub unsafe fn choose(request: Request<'_>) -> Result<Option<PathBuf>, ()> {
    unsafe {
        let (class, interface, flags) = match request.kind {
            Kind::Open => (&OPEN, &FILE_OPEN, 0x1000), // FILEMUSTEXIST
            Kind::Folder => (&OPEN, &FILE_OPEN, 0x20), // PICKFOLDERS
            Kind::Save | Kind::Download => (&SAVE, &FILE_SAVE, 0x2), // OVERWRITEPROMPT
        };
        let mut object = null_mut();
        if CoCreateInstance(class, null_mut(), 1, interface, &mut object) < 0 || object.is_null() { return Err(()); }
        let dialog = Com(object);
        let mut options = 0;
        if call!(dialog.0, 10, fn(*mut u32), &mut options) < 0 { return Err(()); }
        options |= flags | 0x8 | 0x40 | 0x800; // NOCHANGEDIR | FORCEFILESYSTEM | PATHMUSTEXIST
        if app().preferences.private || app().test_open_file { options |= 0x02000000; } // DONTADDTORECENT
        if call!(dialog.0, 9, fn(u32), options) < 0
            || call!(dialog.0, 17, fn(*const u16), wide(request.title).as_ptr()) < 0
        { return Err(()); }
        if !request.name.is_empty() && call!(dialog.0, 15, fn(*const u16), wide(request.name).as_ptr()) < 0 { return Err(()); }
        let patterns: Vec<_> = request.filters.iter().map(|(label, pattern)| (wide(label), wide(pattern))).collect();
        let filters: Vec<_> = patterns.iter().map(|(label, pattern)| Filter { label:label.as_ptr(), pattern:pattern.as_ptr() }).collect();
        if !filters.is_empty() && call!(dialog.0, 4, fn(u32,*const Filter), filters.len() as u32, filters.as_ptr()) < 0 { return Err(()); }
        if !request.extension.is_empty() && call!(dialog.0, 22, fn(*const u16), wide(request.extension).as_ptr()) < 0 { return Err(()); }
        if let Some(initial) = request.initial {
            let mut item = null_mut();
            if SHCreateItemFromParsingName(wide(&initial.to_string_lossy()).as_ptr(),null_mut(),&SHELL_ITEM,&mut item) >= 0 && !item.is_null() {
                let folder = Com(item);
                if call!(dialog.0, 12, fn(Obj), folder.0) < 0 { return Err(()); }
            }
        }
        let main = app().main;
        let focus = crate::GetFocus();
        let root = crate::GetAncestor(focus, 2); // GA_ROOT: the initiating browser window or its native sheet
        let owned_focus = !focus.is_null() && !root.is_null() && crate::GetAncestor(root, 3) == main
            && crate::GetForegroundWindow() == root;
        let owner = if owned_focus { root } else { main };
        let tab = app().tabs.get(app().active).map(|tab| tab.id);
        if request.kind == Kind::Download { DOWNLOAD = dialog.0; }
        let result = call!(dialog.0, 3, fn(Obj), owner);
        if request.kind == Kind::Download { DOWNLOAD = null_mut(); }
        if owned_focus && !app().closing && crate::GetForegroundWindow() == owner
            && app().tabs.get(app().active).map(|tab| tab.id) == tab && crate::GetFocus() != focus
            && crate::GetAncestor(focus, 2) == owner && crate::IsWindowVisible(focus) != 0
            && IsWindowEnabled(focus) != 0 && IsWindowEnabled(owner) != 0
        {
            crate::SetFocus(focus);
        }
        if result == CANCELED { return Ok(None); }
        if result < 0 { return Err(()); }
        let mut item = null_mut();
        if call!(dialog.0, 20, fn(*mut Obj), &mut item) < 0 || item.is_null() { return Err(()); }
        let item = Com(item);
        let mut name = null_mut();
        if call!(item.0, 5, fn(u32,*mut *mut u16), 0x80058000, &mut name) < 0 { return Err(()); } // SIGDN_FILESYSPATH
        let path = PathBuf::from(webview::take_string(name));
        if !path.is_absolute() { return Err(()); }
        Ok(Some(path))
    }
}
