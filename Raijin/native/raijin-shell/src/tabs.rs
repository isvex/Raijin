// Tab order and the tab menu, as in the WPF shell: pinned tabs stay first (compact in the horizontal strip, no close
// button), tabs reorder by dragging within their group (dropping on another space's tab or header moves it into that
// space), and a right-click menu offers Pin/Unpin, Duplicate, Move to space, Close and Close other tabs (pinned tabs
// are kept). The vertical sidebar scrolls with the wheel and follows the selected tab.
use crate::win32::client_to_screen;
use crate::{app, px, kumo, tab_index, Hwnd, Rect};
use std::ptr::null;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetCapture(h: Hwnd) -> Hwnd;
    fn ReleaseCapture() -> i32;
    fn GetCapture() -> Hwnd;
}

pub fn pinned_count() -> usize { app().tabs.iter().take_while(|t| t.pinned).count() }

// The active tab follows its id through any reordering.
fn keep_active(active: Option<u64>) { if let Some(i) = active.and_then(tab_index) { app().active = i; } }

// Moves a tab within its own group (pinned, one space, or no space); returns whether anything moved.
pub fn move_tab(from: usize, to: usize) -> bool {
    let a = app();
    if from >= a.tabs.len() { return false; }
    let group = |t: &crate::Tab| if t.pinned { (true, 0) } else { (false, t.space) };
    let g = group(&a.tabs[from]);
    let (Some(lo), Some(hi)) = (a.tabs.iter().position(|t| group(t) == g), a.tabs.iter().rposition(|t| group(t) == g)) else { return false };
    let to = to.clamp(lo, hi);
    if to == from { return false; }
    let active = a.tabs.get(a.active).map(|t| t.id);
    let tab = a.tabs.remove(from); a.tabs.insert(to, tab);
    keep_active(active);
    true
}

// Pinning moves the tab to the end of the pinned group; unpinning to the start of the others.
pub fn set_pinned(index: usize, pinned: bool) {
    let a = app();
    if a.tabs.get(index).is_none_or(|t| t.pinned == pinned) { return; }
    let p = pinned_count();
    let active = a.tabs.get(a.active).map(|t| t.id);
    let mut tab = a.tabs.remove(index); tab.pinned = pinned; tab.space = 0; // A pinned tab leaves its space
    a.tabs.insert(if pinned { p } else { p - 1 }, tab);
    keep_active(active);
    kumo::normalize(); // An unpinned tab goes first among tabs in no space
}

// Vertical sidebar: the scroll offset is clamped whenever rows are laid out (crate::tab_rects).
pub fn scroll_by(delta: i32) { crate::motion::glide_stop(crate::motion::SCROLL_SIDE); let a = app(); a.tab_scroll = (a.tab_scroll + delta).max(0); }
/// The same from the wheel: glides there (crate::motion::glide).
pub unsafe fn wheel_by(delta: i32, notch: bool) { unsafe { crate::motion::glide(crate::motion::SCROLL_SIDE, app().tab_scroll, delta, app().tab_scroll_max, notch, scrolled_to); } }
unsafe fn scrolled_to(at: i32) { unsafe { let a = app(); a.tab_scroll = at; let mut c = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut c); c.right = crate::content_left(); crate::InvalidateRect(a.main, &c, 0); } }
pub unsafe fn reveal(index: usize) {
    unsafe {
        if !crate::vertical(){
            let mut client=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(app().main,&mut client);let s=crate::strip(client.right,client.bottom);let Some(r)=s.tabs.get(index)else{return;};let view=crate::top_view(client.right);
            let last=s.tabs.iter().chain(s.heads.iter()).filter(|r|crate::visible(r)).map(|r|r.right).max().unwrap_or(0);let right=if r.right==last{s.plus.right}else{r.right};
            if r.left<view.left{crate::scroll_top(r.left-view.left-crate::px(if index==0{50.0+crate::space_w()}else{0.0}));}else if right>view.right{crate::scroll_top(right-view.right);}return;
        }
        let a = app();
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let (rects, _) = crate::tab_rects(client.right, client.bottom);
        let Some(r) = rects.get(index) else { return };
        let (pane_top, bottom) = crate::side_view(client.bottom); let top = pane_top + px(8.0);
        // Revealing upward also brings the Spaces and Tabs headings back when the first rows are shown
        if r.top < top { scroll_by(r.top - top - px(75.0)); } else if r.bottom > bottom { scroll_by(r.bottom - bottom); }
    }
}

// Drag: the pressed tab follows the pointer once it has moved a few pixels (drawn where it is held, crate::tabmotion), and the others
// make room as it passes them; on release it settles into its slot.
struct Drag { id: u64, x: i32, y: i32, moving: bool, grab: (i32, i32), at: (i32, i32) }
static mut DRAG: Option<Drag> = None;
pub unsafe fn press(index: usize, drawn: &Rect, x: i32, y: i32) {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return };
        let grab = (x - drawn.left, y - drawn.top);
        *(&raw mut DRAG) = Some(Drag { id: t.id, x, y, moving: false, grab, at: (x, y) });
        SetCapture(app().main);
    }
}
/// The dragged tab and where it is drawn: its laid-out rect moved along the strip so the point it was grabbed at stays under the pointer.
pub fn held(id: u64, slot: &Rect, vertical: bool, bounds: (i32, i32)) -> Option<Rect> {
    let d = unsafe { (*(&raw const DRAG)).as_ref() }?;
    if !d.moving || d.id != id { return None; }
    if vertical { let h = slot.bottom - slot.top; let top = (d.at.1 - d.grab.1).clamp(bounds.0, (bounds.1 - h).max(bounds.0)); Some(Rect { top, bottom: top + h, ..*slot }) }
    else { let w = slot.right - slot.left; let left = (d.at.0 - d.grab.0).clamp(bounds.0, (bounds.1 - w).max(bounds.0)); Some(Rect { left, right: left + w, ..*slot }) }
}
pub fn dragged_id() -> Option<u64> { unsafe { (*(&raw const DRAG)).as_ref().filter(|d| d.moving).map(|d| d.id) } }
pub unsafe fn drag_to(x: i32, y: i32) -> bool {
    unsafe {
        let Some(d) = (*(&raw mut DRAG)).as_mut() else { return false };
        d.at = (x, y);
        if !d.moving && (x - d.x).abs().max((y - d.y).abs()) < px(6.0) { return true; }
        d.moving = true;
        let a = app();
        crate::InvalidateRect(a.main, null(), 0); // The held tab follows the pointer on every move
        let mut client = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(a.main, &mut client);
        let s = crate::strip(client.right, client.bottom);
        if !crate::vertical(){let view=crate::top_view(client.right);if x<view.left||x>=view.right{return true;}}
        let over = |r: &Rect| crate::visible(r) && if crate::vertical() { y >= r.top && y < r.bottom } else { x >= r.left && x < r.right };
        let Some(from) = tab_index(d.id) else { return true };
        let source = &a.tabs[from];
        // Over a space header: an unpinned tab joins that space.
        if let Some(h) = s.heads.iter().position(over) {
            let id = a.spaces[h].id;
            if !source.pinned && source.space != id { kumo::assign(d.id, id); crate::InvalidateRect(a.main, null(), 0); }
            return true;
        }
        let Some(to) = s.tabs.iter().position(over) else { return true };
        // Over another space's tab: join it there.
        let target = &a.tabs[to];
        if !source.pinned && !target.pinned && source.space != target.space {
            let (target_id, space) = (target.id, target.space);
            kumo::assign(d.id, space);
            if let (Some(f), Some(t)) = (tab_index(d.id), tab_index(target_id)) { move_tab(f, t); }
            crate::InvalidateRect(a.main, null(), 0);
            return true;
        }
        if move_tab(from, to) { crate::InvalidateRect(a.main, null(), 0); }
        true
    }
}
pub unsafe fn release() {
    unsafe {
        if let Some(d) = (*(&raw mut DRAG)).take() { if d.moving { crate::tabmotion::settle(d.id); crate::InvalidateRect(app().main, null(), 0); } }
        if GetCapture() == app().main { ReleaseCapture(); }
    }
}
pub fn dragging() -> bool { unsafe { (*(&raw const DRAG)).is_some() } }
pub fn cancel() { unsafe { *(&raw mut DRAG) = None; } }

// Right-click menu for one tab.
pub unsafe fn menu(index: usize, x: i32, y: i32) {
    unsafe {
        let a = app();
        let Some(tab) = a.tabs.get(index) else { return };
        let (id, pinned, space, muted, awake, page) = (tab.id, tab.pinned, tab.space, tab.muted, tab.awake, !tab.core.is_null() && !tab.internal);
        let web = !tab.internal && (tab.url.starts_with("https://") || tab.url.starts_with("http://"));
        let url = tab.url.clone();
        // WPF tab menu: the same rows as the main menu, in WPF's order (the submenu is destroyed with the menu)
        let internal = tab.internal;
        let move_to = kumo::submenu(10, space, pinned);
        use crate::menu_style::ListItem;
        let mut items = vec![ListItem::new(1, if pinned { "Unpin tab" } else { "Pin tab" }, true, if pinned { "\u{E77A}" } else { "\u{E718}" }), ListItem::new(2, "Duplicate tab", web, "\u{E8C8}"), ListItem::new(6, if awake { "Allow this tab to sleep" } else { "Keep this tab awake" }, !internal, if awake { "\u{E708}" } else { "\u{E7E8}" })];
        if !move_to.is_null() { items.push(ListItem { id: 0, label: "Move to Kumo".into(), enabled: true, sub: move_to, icon: "\u{E8B7}", children: Vec::new(), checked: false }); }
        items.push(ListItem::new(5, if muted { "Unmute tab" } else { "Mute tab" }, page, if muted { "\u{E767}" } else { "\u{E74F}" }));
        items.push(ListItem::separator());
        items.push(ListItem::new(3, "Close tab", true, "\u{E711}"));
        items.push(ListItem::new(8, "Close tabs to the right", a.tabs.iter().skip(index + 1).any(|t| !t.pinned), "\u{E8A0}"));
        items.push(ListItem::new(9, "Close duplicate tabs", !duplicates().is_empty(), "\u{E8C8}"));
        items.push(ListItem::new(4, "Close other unpinned tabs", a.tabs.iter().any(|t| t.id != id && !t.pinned), "\u{E74D}"));
        let mut p = [x, y]; client_to_screen(a.main, &mut p);
        let cmd = crate::menu_style::show_list(items, p, 228.0);
        let Some(i) = tab_index(id) else { return };
        match cmd {
            1 => set_pinned(i, !pinned),
            2 => { // The copy opens beside the original, in its space
                crate::new_tab(Some(url)); let copy = app().tabs[app().active].id;
                kumo::assign(copy, space);
                if let (Some(c), Some(s)) = (tab_index(copy), tab_index(id)) { move_tab(c, s + 1); }
            }
            3 => crate::close_tab(i),
            4 => close_others(id),
            8 => close_right(id),
            9 => close_duplicates(),
            5 => crate::pagetools::toggle_mute(i),
            6 => crate::pagetools::toggle_awake(i),
            7 => crate::toggle_pause(i),
            c if c >= 10 && kumo::submenu_command(10, c, id) => {}
            _ => return,
        }
        crate::InvalidateRect(app().main, null(), 0);
    }
}
// Every unpinned tab after this one in the strip (Chrome/Edge); pinned tabs stay, as with "Close other unpinned tabs".
pub unsafe fn close_right(of: u64) {
    unsafe {
        let Some(from) = tab_index(of) else { return };
        let ids: Vec<u64> = app().tabs.iter().skip(from + 1).filter(|t| !t.pinned).map(|t| t.id).collect();
        close_around(of, ids);
    }
}
// Tabs showing the same web address as an earlier one (the active tab always counts as the one kept); pinned tabs are never closed.
pub fn duplicates() -> Vec<u64> {
    let a = app(); let mut kept: Vec<&str> = Vec::new(); let mut extra = Vec::new();
    let web = |t: &crate::Tab| !t.internal && (t.url.starts_with("https://") || t.url.starts_with("http://"));
    if let Some(t) = a.tabs.get(a.active).filter(|t| web(t)) { kept.push(t.url.as_str()); }
    for (i, t) in a.tabs.iter().enumerate() {
        if !web(t) || i == a.active { continue; }
        if kept.contains(&t.url.as_str()) { if !t.pinned { extra.push(t.id); } } else { kept.push(t.url.as_str()); }
    }
    extra
}
pub unsafe fn close_duplicates() { unsafe { for id in duplicates() { if let Some(i) = tab_index(id) { crate::close_tab(i); } } } }
pub unsafe fn close_others(keep: u64) {
    unsafe {
        let ids: Vec<u64> = app().tabs.iter().filter(|t| t.id != keep && !t.pinned).map(|t| t.id).collect();
        close_around(keep, ids);
    }
}
// Closes `ids`. When the shown tab is among them, `kept` is shown first, so the neighbours about to close are not each loaded and
// woken on the way; otherwise the shown tab stays shown.
unsafe fn close_around(kept: u64, ids: Vec<u64>) {
    unsafe {
        if app().tabs.get(app().active).is_some_and(|t| ids.contains(&t.id)) && let Some(i) = tab_index(kept) { crate::select(i); }
        for id in ids { if let Some(i) = tab_index(id) { crate::close_tab(i); } }
    }
}

// The tab's audio glyph: the crossed speaker while muted (even if the page keeps playing), the speaker while its document plays audio, nothing otherwise.
pub fn audio_glyph(muted: bool, playing: bool) -> Option<&'static str> { if muted { Some("\u{E74F}") } else if playing { Some("\u{E767}") } else { None } }

#[cfg(test)] mod audio_tests {
    use super::audio_glyph;
    #[test] fn muted_wins_over_playing_and_silence_shows_nothing() {
        assert_eq!(audio_glyph(false, false), None);
        assert_eq!(audio_glyph(false, true), Some("\u{E767}"));
        assert_eq!(audio_glyph(true, true), Some("\u{E74F}"));
        assert_eq!(audio_glyph(true, false), Some("\u{E74F}"));
    }
}
