// Bookmarks bar (owner request, 2026-11-16): the saved bookmarks as one-click buttons under the address bar, in both tab layouts.
// Bookmarks without a folder are buttons in their saved order; each top-level folder is one folder button whose dropdown shows its
// subfolders as nested menus and then its bookmarks, as Edge's (folders: owner request 2026-11-28). What does not fit goes into a »
// dropdown at the end. A click opens in this tab, a middle- or Ctrl-click in a new tab; right-click offers Open in new tab, Edit
// (name and folder), Remove, and on a folder Open all, Rename and Delete; New folder and Hide the bar everywhere.
// Shown from Settings > Layout (on by default); hidden in full screen. Drawn with the rest of the frame; nothing runs while idle.
use crate::{app, px, webview::wide, Rect};
use crate::menu_style::ListItem;

pub const BAR_H: f32 = 34.0;
const ITEM_H: f32 = 28.0;
const MAX_TEXT: f32 = 112.0; // minimal buttons; the full name is in the right-click Rename box
const MORE_W: f32 = 30.0;
const PAGE_ICON: &str = "\u{E774}"; const FOLDER_ICON: &str = "\u{E8B7}";

#[derive(Clone, PartialEq, Debug)]
enum Item { Page(String, String), Folder(String) } // (url, title) or the folder's top-level name

// No favorites, no bar: the page moves up instead of leaving an empty strip (owner request 2026-11-17); it returns with the first favorite
// or folder.
pub fn shown() -> bool { !crate::fullscreen::active() && app().settings.value.bookmarks_bar && !app().bookmarks.is_empty() }
/// After favorites were added, removed or imported: the bar may have appeared or gone, so lay the window out again.
pub unsafe fn changed() { unsafe { crate::layout(); crate::InvalidateRect(app().main, std::ptr::null(), 0); } }
pub fn height() -> i32 { if shown() { px(BAR_H) } else { 0 } }
fn bar(width: i32) -> Rect {
    let top = crate::toolbar_top() + px(crate::TOOL_H);
    Rect { left: if crate::sidebar() { crate::content_left() } else { px(12.0) }, top, right: (width - px(12.0)).max(0), bottom: top + px(BAR_H) }
}
// Buttons in the bar's saved order; a new folder, empty or not, moves like any other.
fn items() -> Vec<Item> {
    let book = &app().bookmarks;
    let pages: std::collections::HashMap<&str, &crate::bookmarks::Entry> = book.entries.iter().filter(|e| e.folder.trim().is_empty()).map(|e| (e.url.as_str(), e)).collect();
    book.bar().iter().filter_map(|key| match key.split_once(':')? { ("p", url) => pages.get(url).map(|e| Item::Page(e.url.clone(), title_of(e))), (_, name) => Some(Item::Folder(name.to_string())) }).collect()
}
fn title_of(e: &crate::bookmarks::Entry) -> String { if e.title.trim().is_empty() { e.url.clone() } else { e.title.clone() } }
// A folder's dropdown, as Edge's: its subfolders as nested menus, then its bookmarks; `pages` collects the addresses by command id.
fn tree(path: &str, pages: &mut Vec<String>) -> Vec<ListItem> {
    let mut rows = Vec::new();
    for f in app().bookmarks.folders().iter().filter(|f| crate::bookmarks::parent(f) == path) { let children = tree(f, pages); rows.push(ListItem::folder(crate::bookmarks::leaf(f), FOLDER_ICON, children)); }
    for e in app().bookmarks.entries.iter().filter(|e| e.folder == path) { pages.push(e.url.clone()); rows.push(ListItem::new(pages.len(), title_of(e), true, PAGE_ICON)); }
    if rows.is_empty() { rows.push(ListItem::new(0, "(empty)", false, "")); }
    rows
}
fn label(item: &Item) -> &str { match item { Item::Page(_, t) => t, Item::Folder(f) => f } }
unsafe fn text_width(text: &str) -> i32 {
    unsafe {
        let dc = crate::CreateCompatibleDC(std::ptr::null_mut()); let old = crate::SelectObject(dc, app().font);
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; let t = wide(text); crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x400 | 0x20 | 0x800); // CALCRECT|SINGLELINE|NOPREFIX
        crate::SelectObject(dc, old); crate::DeleteDC(dc); r.right - r.left
    }
}
// The buttons that fit (item, rect) and, when some do not, the » button with the items it holds.
type Layout = (Vec<(Item, Rect)>, Option<(Rect, Vec<Item>)>);
// Kept until the bookmarks, the bar's place or the text size change: every repaint and every mouse move over the bar asks for it, and
// working it out reads all bookmarks and measures each label.
unsafe fn layout(width: i32) -> std::rc::Rc<Layout> {
    static mut KEPT: Option<((u64, [i32; 4], u32, usize), std::rc::Rc<Layout>)> = None;
    unsafe {
        let b = bar(width); let key = (app().bookmarks.version(), [b.left, b.top, b.right, b.bottom], app().scale.to_bits(), app().font as usize);
        if let Some((k, l)) = (*(&raw const KEPT)).as_ref() && *k == key { return l.clone(); }
        let l = std::rc::Rc::new(work_out(b)); *(&raw mut KEPT) = Some((key, l.clone())); l
    }
}
unsafe fn work_out(b: Rect) -> Layout {
    unsafe {
        let all = items(); let mut placed = Vec::new();
        let (top, bottom) = (b.top + (px(BAR_H) - px(ITEM_H)) / 2, b.top + (px(BAR_H) + px(ITEM_H)) / 2);
        let mut x = b.left + px(2.0);
        for (n, item) in all.iter().enumerate() {
            let w = px(12.0) + px(16.0) + px(6.0) + text_width(label(item)).min(px(MAX_TEXT)) + px(10.0);
            let room = if n + 1 < all.len() { b.right - px(MORE_W) - px(4.0) } else { b.right };
            if x + w > room { let more = Rect { left: b.right - px(MORE_W), top, right: b.right, bottom }; return (placed, Some((more, all[n..].to_vec()))); }
            placed.push((item.clone(), Rect { left: x, top, right: x + w, bottom })); x += w + px(2.0);
        }
        (placed, None)
    }
}
/// Hover target: the index of a button, or the number of buttons for the » button.
pub fn under(x: i32, y: i32) -> Option<usize> {
    unsafe {
        if !shown() { return None; }
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if !inside(&bar(c.right)) { return None; }
        let l = layout(c.right); let (placed, more) = &*l;
        placed.iter().position(|(_, r)| inside(r)).or_else(|| more.as_ref().filter(|(r, _)| inside(r)).map(|_| placed.len()))
    }
}
/// The bar's strip is never a window-drag area.
pub fn in_bar(x: i32, y: i32, width: i32) -> bool { shown() && { let b = bar(width); x >= 0 && y >= b.top && y < b.bottom } }
pub unsafe fn paint(dc: crate::Hdc, width: i32) {
    unsafe {
        if !shown() { return; }
        let a = app(); let s = a.scale;
        let icon = |g: &str, color: u32, mut r: Rect| { let f = crate::CreateFontW(-px(14.0), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, crate::ui::icon_quality(), 0, wide("Segoe Fluent Icons").as_ptr()); let o = crate::SelectObject(dc, f); crate::SetTextColor(dc, color); crate::DrawTextW(dc, wide(g).as_ptr(), -1, &mut r, 0x25); crate::SelectObject(dc, o); crate::DeleteObject(f); };
        let l = layout(width); let (placed, more) = &*l;
        crate::SetBkMode(dc, 1);
        if placed.is_empty() && more.is_none() { return; } // An empty bar stays blank: no hint text (owner, 2026-11-16)
        let hot = crate::frame::hot().filter(|h| h.0 == 8).map(|h| h.1); let held = held();
        for (n, (item, r)) in placed.iter().enumerate() {
            if hot == Some(n) || held.as_deref() == Some(item_key(item).as_str()) { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 7.0 * s, Some(crate::theme::hover()), None); }
            let folder = matches!(item, Item::Folder(_));
            let glyph = Rect { left: r.left + px(10.0), top: r.top, right: r.left + px(28.0), bottom: r.bottom };
            let site = match item { Item::Page(url, _) => crate::bookmark_icons::draw(dc as crate::webview::Obj, url, &glyph, px(16.0)), Item::Folder(_) => false }; // the site's own icon once visited
            let tile = !site && match item { Item::Page(url, _) => crate::icons::letter_tile(dc as crate::Hdc, url, &glyph, px(16.0)), Item::Folder(_) => false };
            if !site && !tile { icon(if folder { FOLDER_ICON } else { PAGE_ICON }, if folder { crate::theme::muted() } else { crate::theme::accent() }, glyph); }
            let old = crate::SelectObject(dc, a.font); crate::SetTextColor(dc, crate::theme::text());
            let mut t = Rect { left: r.left + px(34.0), top: r.top, right: r.right - px(8.0), bottom: r.bottom }; crate::DrawTextW(dc, wide(label(item)).as_ptr(), -1, &mut t, 0x24 | 0x8000 | 0x800);
            crate::SelectObject(dc, old);
        }
        if let Some((r, _)) = more {
            let r = *r; if hot == Some(placed.len()) { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 7.0 * s, Some(crate::theme::hover()), None); }
            icon("\u{E76C}", crate::theme::muted(), r);
        }
    }
}
// Drag to rearrange (owner request 2026-11-17), as tabs are: pressing a button holds it; once the pointer moves a few pixels the button
// is dragged and the others make room as it passes them; releasing saves the order. A press released without moving is a normal click.
#[link(name = "user32")] unsafe extern "system" { fn GetCapture() -> crate::Hwnd; }
struct Drag { key: String, x: i32, y: i32, moving: bool }
static mut DRAG: Option<Drag> = None;
fn item_key(item: &Item) -> String { match item { Item::Page(u, _) => format!("p:{u}"), Item::Folder(f) => format!("f:{f}") } }
pub fn dragging() -> bool { unsafe { (*(&raw const DRAG)).is_some() } }
pub fn held() -> Option<String> { unsafe { (*(&raw const DRAG)).as_ref().filter(|d| d.moving).map(|d| d.key.clone()) } }
/// Left button down: holds a bookmark or folder button (true), or leaves the press to `click` (the » button, gaps).
pub unsafe fn press(x: i32, y: i32) -> bool {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        if !in_bar(x, y, c.right) { return false; }
        let l = layout(c.right); let placed = &l.0;
        let Some((item, _)) = placed.iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom) else { return false };
        *(&raw mut DRAG) = Some(Drag { key: item_key(item), x, y, moving: false });
        crate::SetCapture(app().main);
        true
    }
}
pub unsafe fn drag_to(x: i32, _y: i32) {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).as_mut() else { return };
        if !d.moving && (x - d.x).abs() < px(6.0) { return; }
        d.moving = true;
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        let l = layout(c.right); let placed = &l.0;
        let mut keys: Vec<String> = items().iter().map(item_key).collect();
        if let (Some(from), Some(to)) = (keys.iter().position(|k| *k == d.key), placed.iter().position(|(_, r)| x >= r.left && x < r.right))
            && from != to { let k = keys.remove(from); keys.insert(to, k); app().bookmarks.preview(&keys); }
        crate::InvalidateRect(app().main, std::ptr::null(), 0);
    }
}
/// Left button up: saves a rearranged bar, or performs the click a press without movement was.
pub unsafe fn release(x: i32, y: i32) {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).take() else { return };
        if GetCapture() == app().main { crate::ReleaseCapture(); }
        if d.moving {
            let keys: Vec<String> = items().iter().map(item_key).collect();
            if let Err(e) = app().bookmarks.arrange(&keys) { crate::error(&e); }
            crate::library::bookmarks_changed(); changed();
        } else { let _ = (x, y); click(d.x, d.y, false); }
    }
}
pub fn cancel() { unsafe { *(&raw mut DRAG) = None; } }
unsafe fn open(url: &str, new_tab: bool) { unsafe { if new_tab { crate::new_tab_from_page(url.to_string()); } else { crate::navigate(app().active, url); } } }
unsafe fn dropdown(items: Vec<ListItem>, pages: Vec<String>, anchor: Rect) {
    unsafe {
        if items.is_empty() { return; }
        let at = crate::menu_style::screen_point([anchor.left, anchor.bottom + px(4.0)]);
        let cmd = crate::menu_style::show_list(items, at, 260.0);
        if let Some(url) = cmd.checked_sub(1).and_then(|i| pages.get(i)) { open(url, crate::GetKeyState(0x11) < 0); }
    }
}
unsafe fn folder_dropdown(path: &str, anchor: Rect) { unsafe { let mut pages = Vec::new(); let items = tree(path, &mut pages); dropdown(items, pages, anchor); } }
/// A left (or middle) click on the bar; returns whether it was on the bar.
pub unsafe fn click(x: i32, y: i32, middle: bool) -> bool {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        if !in_bar(x, y, c.right) { return false; }
        let l = layout(c.right); let (placed, more) = &*l; let inside = |r: &Rect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if let Some((item, r)) = placed.iter().find(|(_, r)| inside(r)) {
            match item { Item::Page(url, _) => open(url, middle || crate::GetKeyState(0x11) < 0), Item::Folder(f) => if !middle { folder_dropdown(f, *r) } }
        } else if let Some((r, rest)) = more.as_ref().filter(|(r, _)| inside(r)) {
            if !middle { // The overflow lists the loose bookmarks and the folders that did not fit, folders as nested menus.
                let mut pages = Vec::new();
                let items = rest.iter().map(|i| match i { Item::Page(u, t) => { pages.push(u.clone()); ListItem::new(pages.len(), t.clone(), true, PAGE_ICON) } Item::Folder(f) => { let children = tree(f, &mut pages); ListItem::folder(f.clone(), FOLDER_ICON, children) } }).collect();
                dropdown(items, pages, *r);
            }
        }
        true
    }
}
/// Right-click on the bar; returns whether it was on the bar.
pub unsafe fn context(x: i32, y: i32) -> bool {
    unsafe {
        let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut c);
        if !in_bar(x, y, c.right) { return false; }
        let l = layout(c.right); let placed = &l.0;
        let hit = placed.iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(i, _)| i.clone());
        let page = match &hit { Some(Item::Page(u, _)) => Some(u.clone()), _ => None };
        let folder = match &hit { Some(Item::Folder(f)) => Some(f.clone()), _ => None };
        let mut items = Vec::new();
        if page.is_some() { items.push(ListItem::new(1, "Open in new tab", true, "\u{E8A7}")); items.push(ListItem::new(4, "Edit\u{2026}", true, "\u{E70F}")); items.push(ListItem::new(2, "Remove bookmark", true, "\u{E74D}")); items.push(ListItem::separator()); }
        if let Some(f) = &folder {
            let n = app().bookmarks.in_folder(f).len();
            items.push(ListItem::new(6, format!("Open all ({n})"), n > 0, "\u{E8A7}")); items.push(ListItem::new(7, "Rename folder\u{2026}", true, "\u{E8AC}")); items.push(ListItem::new(8, "Delete folder", true, "\u{E74D}")); items.push(ListItem::separator());
        }
        items.push(ListItem::new(5, "New folder\u{2026}", true, "\u{E8F4}"));
        items.push(ListItem::new(3, "Hide bookmarks bar", true, "\u{E8A0}"));
        let at = crate::menu_style::screen_point([x, y]);
        match crate::menu_style::show_list(items, at, 220.0) {
            1 => if let Some(u) = &page { open(u, true); },
            2 => if let Some(u) = &page { let _ = app().bookmarks.remove(u); crate::library::bookmarks_changed(); changed(); },
            3 => crate::set_layout(|v| v.bookmarks_bar = false),
            4 => if let Some(u) = &page { crate::bookmark_box::show(u, false); },
            5 => new_folder(""),
            6 => if let Some(f) = &folder { open_all(f); },
            7 => if let Some(f) = &folder { rename_folder(f); },
            8 => if let Some(f) = &folder { delete_folder(f); },
            _ => {}
        }
        true
    }
}
// Bar > New folder...: a folder on the bar (the bookmark box makes one inside another folder).
pub unsafe fn new_folder(parent: &str) {
    unsafe {
        let Some(name) = crate::dialogs::ask_text(app().main, "New folder", "Folder name", "", crate::bookmarks::MAX_FOLDER_NAME) else { return };
        if let Err(e) = app().bookmarks.add_folder(parent, &name) { crate::error(&e); }
        crate::library::bookmarks_changed(); changed();
    }
}
unsafe fn rename_folder(path: &str) {
    unsafe {
        let Some(name) = crate::dialogs::ask_text(app().main, "Rename folder", "Folder name", crate::bookmarks::leaf(path), crate::bookmarks::MAX_FOLDER_NAME) else { return };
        if let Err(e) = app().bookmarks.rename_folder(path, &name) { crate::error(&e); }
        crate::library::bookmarks_changed(); changed();
    }
}
// Deletes a folder and what it holds, after a question naming how many bookmarks go with it (Edge deletes the contents too).
unsafe fn delete_folder(path: &str) {
    unsafe {
        let n = app().bookmarks.in_folder(path).len();
        let text = if n == 0 { format!("Delete the folder \u{201C}{}\u{201D}?", crate::bookmarks::leaf(path)) } else { format!("Delete the folder \u{201C}{}\u{201D} and the {n} bookmark{} in it?", crate::bookmarks::leaf(path), if n == 1 { "" } else { "s" }) };
        if crate::MessageBoxW(app().main, wide(&text).as_ptr(), wide("Delete folder").as_ptr(), 0x34 | 0x100) != 6 { return; } // YESNO|WARNING|DEFBUTTON2
        if let Err(e) = app().bookmarks.delete_folder(path) { crate::error(&e); }
        crate::library::bookmarks_changed(); changed();
    }
}
// Open all: each bookmark of the folder in a new tab; many at once asks first.
unsafe fn open_all(path: &str) {
    unsafe {
        let urls = app().bookmarks.in_folder(path);
        if urls.len() > 15 && crate::MessageBoxW(app().main, wide(&format!("Open {} tabs?", urls.len())).as_ptr(), wide("Open all").as_ptr(), 0x24) != 6 { return; } // YESNO|QUESTION
        for u in urls { crate::new_tab_from_page(u); }
    }
}
