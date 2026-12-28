// Kumos (called Spaces in code: a.spaces, Tab::space, the session's "space" lines and the test commands keep that
// word so saved sessions and suites stay compatible; owner, 2026-12-10). Originally the WPF shell's tab folders: named, coloured groups of tabs that collapse to a header. The tab list keeps
// pinned tabs first, then each space's tabs together in space order, then tabs in no space. A tab joins a space from
// its menu ("Move to space"), by being dragged onto a space's tab or header, or as a new tab from the header menu.
// Removing a space keeps its tabs. Spaces are saved with the session (session.rs) by the first normal window.
use crate::win32::client_to_screen;
use crate::{app, tab_index, webview::{wide, Obj}};
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" {
    fn CreatePopupMenu() -> Obj;
    fn AppendMenuW(menu: Obj, flags: u32, id: usize, text: *const u16) -> i32;
    fn EndDialog(dialog: Obj, result: isize) -> i32;
    fn CheckRadioButton(dialog: Obj, first: i32, last: i32, id: i32) -> i32;
    fn IsDlgButtonChecked(dialog: Obj, id: i32) -> u32;
    fn GetDlgItem(dialog: Obj, id: i32) -> Obj;
    fn GetDlgCtrlID(h: Obj) -> i32;
}
#[repr(C)] struct DrawItem { kind: u32, id: u32, item: u32, action: u32, state: u32, window: Obj, dc: Obj, rect: crate::Rect, data: usize }
// The Kumo editor's "live island": the island exactly as the tab strip will show it, with the name typed right on it.
// The name field (401) is a real, borderless edit placed over the island; the panel (403) draws the rest around it.
// Positions are the dialog's client pixels: (island, cloud, name field, sample tab).
unsafe fn layout(dialog: Obj) -> (crate::Rect, crate::Rect, crate::Rect, crate::Rect) {
    unsafe {
        let s = app().scale; let px = |v: f32| (v * s).round() as i32;
        let mut p = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetWindowRect(GetDlgItem(dialog, 403), &mut p);
        let mut o = [0, 0]; client_to_screen(dialog, &mut o);
        let (pl, pt, pr, pb) = (p.left - o[0], p.top - o[1], p.right - o[0], p.bottom - o[1]);
        let (pad, icon, gap, name_w, chip_w, h) = (px(12.0), px(18.0), px(8.0), px(130.0), px(76.0), px(34.0));
        let w = pad + icon + gap + name_w + gap + chip_w + px(5.0);
        let (left, top) = ((pl + pr - w) / 2, (pt + pb - h) / 2);
        let island = crate::Rect { left, top, right: left + w, bottom: top + h };
        let cloud = crate::Rect { left: left + pad, top: top + (h - icon) / 2, right: left + pad + icon, bottom: top + (h - icon) / 2 + icon };
        let name = crate::Rect { left: cloud.right + gap, top: top + px(7.0), right: cloud.right + gap + name_w, bottom: top + h - px(9.0) };
        let chip = crate::Rect { left: name.right + gap, top: top + px(5.0), right: name.right + gap + chip_w, bottom: top + h - px(5.0) };
        (island, cloud, name, chip)
    }
}
unsafe fn chosen(dialog: Obj) -> usize { unsafe { (0..COLORS.len()).find(|i| IsDlgButtonChecked(dialog, 410 + *i as i32) == 1).unwrap_or(0) } }
fn island_fill(c: u32) -> u32 { crate::mix_color(crate::theme::surface(), c, 0.10) }
unsafe fn panel(dialog: Obj, d: *const DrawItem) {
    unsafe {
        let Some(d) = d.as_ref() else { return };
        let (dc, r) = (d.dc, d.rect); let s = app().scale; let px = |v: f32| (v * s).round() as i32;
        let bg = crate::CreateSolidBrush(crate::theme::panel()); crate::FillRect(dc, &r, bg); crate::DeleteObject(bg);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 10.0 * s, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0 * s)));
        let c = shown(chosen(dialog));
        let mut p = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetWindowRect(d.window, &mut p);
        let mut o = [0, 0]; client_to_screen(dialog, &mut o);
        let (dx, dy) = (p.left - o[0], p.top - o[1]);
        let at = |q: crate::Rect| crate::Rect { left: q.left - dx, top: q.top - dy, right: q.right - dx, bottom: q.bottom - dy };
        let (island, cloud, name, chip) = layout(dialog); let (island, cloud, name, chip) = (at(island), at(cloud), at(name), at(chip));
        crate::ui::round_rect(dc, &crate::ui::Rect { left: island.left, top: island.top, right: island.right, bottom: island.bottom }, (island.bottom - island.top) as f32 / 2.0, Some(island_fill(c)), Some((c, 2.0 * s)));
        crate::SetBkMode(dc, 1);
        let old = crate::SetTextColor(dc, c); crate::icons::draw_styled(dc, "\u{E753}", &cloud, c, 0); crate::SetTextColor(dc, old);
        let line = crate::CreateSolidBrush(c); crate::FillRect(dc, &crate::Rect { left: name.left, top: name.bottom + px(1.0), right: name.right, bottom: name.bottom + px(3.0) }, line); crate::DeleteObject(line);
        crate::ui::round_rect(dc, &crate::ui::Rect { left: chip.left, top: chip.top, right: chip.right, bottom: chip.bottom }, (chip.bottom - chip.top) as f32 / 2.0, Some(crate::theme::input()), None);
        let f = crate::SelectObject(dc, crate::app().font); crate::SetTextColor(dc, crate::theme::text());
        let mut t = chip; let w = wide("New tab"); crate::DrawTextW(dc, w.as_ptr(), -1, &mut t, 0x8825); crate::SelectObject(dc, f);
    }
}

// Eight common colours, each clearly its own at a glance (owner's choice, 2026-12-08: option A of the "no orange, yellow or green"
// set). Stored by position, so the order here never changes: old Kumos keep their slot (Blue stays Blue; Green, Yellow and Orange
// slots now hold Cyan, Sand and Lavender). The editor shows them in ORDER; the names say which is which.
pub const COLORS: [(&str, u32); 8] = [("Blue", 0x4C88F0), ("Cyan", 0x00C1D6), ("Sand", 0xD8C29A), ("Lavender", 0xC8A8FF), ("Red", 0xE6001F), ("Pink", 0xFF5CA8), ("Purple", 0x9C1AFF), ("White", 0xEEF1F5)];
pub const ORDER: [usize; 8] = [4, 2, 1, 0, 6, 3, 5, 7]; // Red, Sand, Cyan, Blue, Purple, Lavender, Pink, White
// A Kumo's colour as drawn: as chosen on dark themes; the light ones (White, Sand, Lavender) deepened on light themes so they stay visible.
pub fn shown(i: usize) -> u32 {
    let c = crate::rgb(COLORS[i.min(COLORS.len() - 1)].1);
    let lum = (0.2126 * (c & 255) as f32 + 0.7152 * ((c >> 8) & 255) as f32 + 0.0722 * ((c >> 16) & 255) as f32) / 255.0;
    if crate::theme::dark() || lum < 0.6 { c } else { crate::mix_color(c, crate::theme::text(), 0.45) }
}
pub const MAX: usize = 100;
pub const MAX_NAME: usize = 60;

pub struct Space { pub id: u64, pub name: String, pub color: usize, pub collapsed: bool, pub last_tab: u64 /* runtime only: the tab last shown in this space */ }

pub fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let n = n.trim(); if n.is_empty() { "Untitled".into() } else { n.into() }
}
pub fn index(id: u64) -> Option<usize> { if id == 0 { None } else { app().spaces.iter().position(|s| s.id == id) } }
// A tab is hidden while its space is collapsed (pinned tabs never belong to a space).
pub fn hidden(space: u64) -> bool { index(space).is_some_and(|i| app().spaces[i].collapsed) }
pub fn count(id: u64) -> usize { app().tabs.iter().filter(|t| !t.pinned && t.space == id).count() }

pub fn add(name: &str, color: usize) -> Option<u64> {
    let a = app();
    if a.spaces.len() >= MAX { return None; }
    a.next_space += 1;
    a.spaces.push(Space { id: a.next_space, name: clean_name(name), color: color.min(COLORS.len() - 1), collapsed: false, last_tab: 0 });
    Some(a.next_space)
}

// Restores the order invariant (pinned, each space in order, then no space); the selected tab follows its id.
pub fn normalize() {
    let a = app();
    let active = a.tabs.get(a.active).map(|t| t.id);
    let spaces = &a.spaces;
    for t in a.tabs.iter_mut() { if t.pinned || !spaces.iter().any(|s| s.id == t.space) { t.space = 0; } }
    a.tabs.sort_by_key(|t| if t.pinned { 0 } else { spaces.iter().position(|s| s.id == t.space).map_or(spaces.len() + 1, |p| p + 1) });
    if let Some(i) = active.and_then(tab_index) { a.active = i; }
}

// Moves a tab into a space (0: none), last in that space; a pinned tab is unpinned first.
pub fn assign(tab: u64, space: u64) {
    let a = app();
    let Some(i) = tab_index(tab) else { return };
    if space != 0 && index(space).is_none() { return; }
    let active = a.tabs.get(a.active).map(|t| t.id);
    let mut t = a.tabs.remove(i); t.pinned = false; t.space = space;
    a.tabs.push(t);
    if let Some(i) = active.and_then(tab_index) { a.active = i; }
    if space != 0 { a.spaces[index(space).unwrap()].collapsed = false; }
    normalize();
}

// Workspace behaviour on top of the folders: focusing a space parks every other one (collapsed spaces free memory sooner, see discard.rs) and shows
// the tab last used in it; "show all" opens them again. Pinned tabs are in every view.
pub fn note_active(tab: u64) { let a = app(); if let Some(t) = tab_index(tab).and_then(|i| a.tabs.get(i)) { if let Some(i) = index(t.space) { a.spaces[i].last_tab = tab; } } }
pub unsafe fn focus(i: usize) {
    unsafe {
        let a = app(); let Some(id) = a.spaces.get(i).map(|s| s.id) else { return };
        for (k, s) in a.spaces.iter_mut().enumerate() { s.collapsed = k != i; }
        let last = a.spaces[i].last_tab;
        let target = tab_index(last).filter(|&t| a.tabs[t].space == id).or_else(|| a.tabs.iter().position(|t| !t.pinned && t.space == id));
        match target { Some(t) => crate::select(t), None => new_tab_in(i) }
        crate::tabs::reveal(app().active);
    }
}
pub fn show_all() { for s in app().spaces.iter_mut() { s.collapsed = false; } }
pub fn toggle(i: usize) { if let Some(s) = app().spaces.get_mut(i) { s.collapsed = !s.collapsed; } }
// Showing a tab opens its space.
pub fn expand_for(tab: usize) { let space = app().tabs.get(tab).map_or(0, |t| t.space); if let Some(i) = index(space) { app().spaces[i].collapsed = false; } }

pub fn remove(i: usize) {
    let a = app();
    if i >= a.spaces.len() { return; }
    let id = a.spaces.remove(i).id;
    for t in a.tabs.iter_mut() { if t.space == id { t.space = 0; } }
    normalize();
}

pub unsafe fn new_tab_in(i: usize) {
    unsafe {
        let Some(id) = app().spaces.get(i).map(|s| s.id) else { return };
        crate::new_tab(None);
        let tab = app().tabs[app().active].id; assign(tab, id);
        crate::tabs::reveal(app().active);
    }
}

// Right-click menu on a space header.
pub unsafe fn menu(i: usize, x: i32, y: i32) {
    unsafe {
        let a = app();
        let Some(id) = a.spaces.get(i).map(|s| s.id) else { return };
        // The same themed, owner-drawn menu as the tab and bookmark menus (a plain system menu showed white on a dark theme; owner report, 2026-12-10).
        use crate::menu_style::ListItem;
        let items = vec![ListItem::new(4, "Focus this Kumo", true, "\u{E8B7}"), ListItem::new(5, "Show all Kumos", true, "\u{E8A9}"), ListItem::separator(),
            ListItem::new(1, "New tab in Kumo", true, "\u{E710}"), ListItem::new(2, "Edit name and color\u{2026}", true, "\u{E70F}"), ListItem::separator(),
            ListItem::new(3, "Remove Kumo (keep tabs)", true, "\u{E74D}")];
        let mut p = [x, y]; client_to_screen(a.main, &mut p);
        let cmd = crate::menu_style::show_list(items, p, 228.0) as i32;
        let Some(i) = index(id) else { return };
        match cmd { 1 => new_tab_in(i), 2 => edit(Some(id), None), 3 => remove(i), 4 => focus(i), 5 => show_all(), _ => return }
        crate::InvalidateRect(app().main, null(), 0);
    }
}

// "Move to space" submenu for the tab menu: commands base.. (base: new space, base+1: none, base+2+i: space i).
pub unsafe fn submenu(base: usize, current: u64, pinned: bool) -> Obj {
    unsafe {
        let m = CreatePopupMenu(); if m.is_null() { return m; }
        AppendMenuW(m, 0, base, wide("New Kumo\u{2026}").as_ptr());
        AppendMenuW(m, 0x800, 0, null());
        AppendMenuW(m, if current == 0 && !pinned { 8 } else { 0 }, base + 1, wide("No Kumo").as_ptr()); // MF_CHECKED
        for (i, s) in app().spaces.iter().enumerate() { AppendMenuW(m, if s.id == current && !pinned { 8 } else { 0 }, base + 2 + i, wide(&s.name).as_ptr()); }
        m
    }
}
pub unsafe fn submenu_command(base: usize, cmd: usize, tab: u64) -> bool {
    unsafe {
        if cmd == base { edit(None, Some(tab)); return true; }
        if cmd == base + 1 { assign(tab, 0); return true; }
        if let Some(s) = cmd.checked_sub(base + 2).and_then(|i| app().spaces.get(i)) { let id = s.id; assign(tab, id); return true; }
        false
    }
}

// Name and colour dialog, modal to the browser window. New: creates the space (and moves `tab` into it).
static mut EDITING: Option<(Option<u64>, Option<u64>, String, usize)> = None;
static mut BRUSH: Obj = null_mut(); static mut INPUT: Obj = null_mut(); static mut ISLAND: (Obj, u32) = (null_mut(), 0);
pub fn editing() -> bool { unsafe { (*(&raw const EDITING)).is_some() } }
pub unsafe fn edit(space: Option<u64>, tab: Option<u64>) {
    unsafe {
        if editing() { return; }
        let (name, color) = space.and_then(index).map(|i| (app().spaces[i].name.clone(), app().spaces[i].color)).unwrap_or((String::new(), app().spaces.len() % COLORS.len()));
        if space.is_none() && app().spaces.len() >= MAX { crate::error("A window can have up to 100 Kumos."); return; }
        *(&raw mut EDITING) = Some((space, tab, name, color));
        let template = template(space.is_none());
        let saved = crate::dialogs::present(app().main, &template, proc_, crate::dialogs::Placement::Page) == 1;
        if !BRUSH.is_null() { crate::DeleteObject(BRUSH); BRUSH = null_mut(); } if !INPUT.is_null() { crate::DeleteObject(INPUT); INPUT = null_mut(); } if !ISLAND.0.is_null() { crate::DeleteObject(ISLAND.0); ISLAND = (null_mut(), 0); }
        let Some((space, tab, name, color)) = (*(&raw mut EDITING)).take() else { return };
        if !saved { return; }
        match space {
            Some(id) => if let Some(i) = index(id) { let s = &mut app().spaces[i]; s.name = clean_name(&name); s.color = color; },
            None => if let Some(id) = add(&name, color) { if let Some(t) = tab { assign(t, id); } },
        }
        crate::InvalidateRect(app().main, null(), 0);
    }
}

unsafe extern "system" fn proc_(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { // WM_INITDIALOG
                let field = GetDlgItem(dialog, 401);
                crate::ui::bare_edit(field); crate::ui::style(dialog); // the name field sits on the island, without a box of its own
                let Some((_, _, name, color)) = (*(&raw const EDITING)).as_ref() else { return 1 };
                crate::SendMessageW(field, 0xC5, MAX_NAME, 0); // EM_LIMITTEXT
                crate::SetWindowTextW(field, wide(name).as_ptr());
                crate::SendMessageW(field, 0x1501, 1, wide("Name").as_ptr() as isize); crate::ui::readable_cue(field); // EM_SETCUEBANNER
                crate::SendMessageW(field, 0x0030, crate::ui::cached_font(crate::px(15.0), 700, "Segoe UI") as usize, 0);
                let (_, _, at, _) = layout(dialog); crate::MoveWindow(field, at.left, at.top, at.right - at.left, at.bottom - at.top, 0);
                CheckRadioButton(dialog, 410, 410 + COLORS.len() as i32 - 1, 410 + *color as i32);
                for i in 0..COLORS.len() { let b = GetDlgItem(dialog, 410 + i as i32); crate::settings::classic_checkbox(b); crate::ui::set_swatch(b, shown(i)); } // a colour dot; its name stays its accessible name
                crate::SetWindowTextW(GetDlgItem(dialog, 406), wide(COLORS[*color].0).as_ptr());
                crate::SendMessageW(GetDlgItem(dialog, 404), 0x0030, crate::ui::cached_font(crate::px(20.0), 600, "Segoe UI") as usize, 0); // the heading
                crate::theme::frame(dialog); crate::ui::round_window(dialog); // rounded, with the theme's thin edge so it stands off the page
                crate::SetFocus(field); crate::SendMessageW(field, 0xB1, 0, -1);
                0 // Focus was set here.
            }
            0x002B if w == 403 => { panel(dialog, l as *const DrawItem); 1 } // WM_DRAWITEM: the island
            0x0111 if (410..410 + COLORS.len()).contains(&(w & 0xFFFF)) && (w >> 16) == 0 => { // a colour chosen: the island and its name follow
                crate::SetWindowTextW(GetDlgItem(dialog, 406), wide(COLORS[chosen(dialog)].0).as_ptr());
                crate::InvalidateRect(GetDlgItem(dialog, 403), null(), 0); crate::InvalidateRect(GetDlgItem(dialog, 401), null(), 1); 0
            }
            0x0133 if l as Obj == GetDlgItem(dialog, 401) => { // WM_CTLCOLOREDIT: the name in the Kumo's colour, on the island's fill
                let c = shown(chosen(dialog)); let fill = island_fill(c);
                if ISLAND.0.is_null() || ISLAND.1 != fill { if !ISLAND.0.is_null() { crate::DeleteObject(ISLAND.0); } ISLAND = (crate::CreateSolidBrush(fill), fill); }
                crate::SetTextColor(w as Obj, c); crate::SetBkColor(w as Obj, fill);
                ISLAND.0 as isize
            }
            0x0133 => { // WM_CTLCOLOREDIT: any other input in the theme's input colours
                if INPUT.is_null() { INPUT = crate::CreateSolidBrush(crate::theme::input()); }
                crate::SetTextColor(w as Obj, crate::theme::text()); crate::SetBkColor(w as Obj, crate::theme::input());
                INPUT as isize
            }
            0x0136 | 0x0138 | 0x0135 => { // WM_CTLCOLORDLG / STATIC / BTN: the panel colour (lifted off the page); the help line and colour name are secondary text
                if BRUSH.is_null() { BRUSH = crate::CreateSolidBrush(crate::theme::panel()); }
                crate::SetTextColor(w as Obj, if msg != 0x0136 && matches!(GetDlgCtrlID(l as Obj), 405 | 406) { crate::theme::muted() } else { crate::theme::text() });
                crate::SetBkColor(w as Obj, crate::theme::panel());
                BRUSH as isize
            }
            0x0111 if (w & 0xFFFF) == 1 => { // Create/Save: a Kumo needs a name
                let mut buf = [0u16; MAX_NAME + 1];
                let n = crate::GetWindowTextW(GetDlgItem(dialog, 401), buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                let name = String::from_utf16_lossy(&buf[..n]);
                if name.trim().is_empty() { crate::SetFocus(GetDlgItem(dialog, 401)); return 1; }
                if let Some(e) = (*(&raw mut EDITING)).as_mut() { e.2 = name; e.3 = chosen(dialog); }
                EndDialog(dialog, 1); 1
            }
            0x0111 if (w & 0xFFFF) == 2 => { EndDialog(dialog, 2); 1 } // Cancel or Escape
            _ => 0,
        }
    }
}

fn template(new: bool) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; // Counted by construction, as in welcome.rs.
        if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    const STATIC: u32 = 0x50000000; const FIRST_RADIO: u32 = 0x50030009; const RADIO: u32 = 0x50000009;
    // "Live island" layout (owner's concept 2, 2026-12-08): a heading and one line of help, the island with the name typed on it,
    // one row of colour dots with the chosen colour's name under it, then Cancel and Create. Rounded by DWM.
    let mut v = Vec::new();
    long(&mut v, 0x80080840); long(&mut v, 0); // WS_POPUP|WS_SYSMENU|DS_SETFONT|DS_CENTER (no caption; DWM rounds it and draws its edge)
    v.extend([0, 0, 0, 250, 158, 0, 0]);
    v.extend(wide(if new { "New Kumo" } else { "Edit Kumo" })); v.push(9); v.extend(wide("Segoe UI"));
    item(&mut v, STATIC, [16, 12, 218, 16], 404, 0x82, if new { "New Kumo" } else { "Edit Kumo" });
    item(&mut v, STATIC, [16, 29, 218, 10], 405, 0x82, "Type the name right on the island.");
    item(&mut v, 0x50030080, [80, 62, 90, 10], 401, 0x81, ""); // WS_TABSTOP|WS_GROUP|ES_AUTOHSCROLL, no border; placed on the island at start. Before the panel so it stays on top.
    item(&mut v, 0x5400000D, [16, 46, 218, 44], 403, 0x82, ""); // SS_OWNERDRAW|WS_CLIPSIBLINGS: the island panel
    for (k, &i) in ORDER.iter().enumerate() {
        item(&mut v, if k == 0 { FIRST_RADIO } else { RADIO }, [31 + 24 * k as u16, 94, 20, 19], 410 + i as u16, 0x80, COLORS[i].0);
    }
    item(&mut v, 0x50000001, [16, 114, 218, 10], 406, 0x82, ""); // SS_CENTER: the chosen colour's name
    item(&mut v, 0x50030000, [118, 134, 52, 16], 2, 0x80, "Cancel"); // WS_TABSTOP|WS_GROUP
    item(&mut v, 0x50010001, [174, 134, 60, 16], 1, 0x80, if new { "Create Kumo" } else { "Save Kumo" }); // BS_DEFPUSHBUTTON|WS_TABSTOP
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

#[cfg(test)] mod tests {
    #[test] fn dialog_declares_every_control_and_names_are_bounded() {
        let words: Vec<u16> = super::template(true).iter().flat_map(|d| [*d as u16, (*d >> 16) as u16]).collect();
        assert_eq!(words[4], 15); // heading, help, the name field, the island, 8 colours, the colour name, Cancel and Create
        let mut order = super::ORDER; order.sort(); assert_eq!(order, [0, 1, 2, 3, 4, 5, 6, 7]); // every colour shown once
        assert_eq!(super::clean_name("  \t "), "Untitled");
        assert_eq!(super::clean_name(&"x".repeat(80)).len(), 60);
        assert_eq!(super::clean_name(" Work\tStuff\n"), "WorkStuff");
    }
}
