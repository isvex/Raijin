// Shared modern dialog chrome for every native prompt: the themed title bar and rounded window, the app-coloured surface, Raijin's own
// rounded/accent controls (ui::style), roomy layout with right-aligned buttons, and a themed replacement for the system MessageBoxW so no
// prompt in the browser carries the stock Windows look. Controls keep their window classes, keyboard behaviour and accessibility roles.
use crate::{theme, ui, webview::{wide, Obj}};
use std::ptr::null_mut;

#[link(name = "user32")] unsafe extern "system" {
    fn DialogBoxIndirectParamW(instance: Obj, template: *const u32, owner: Obj, proc_: unsafe extern "system" fn(Obj, u32, usize, isize) -> isize, param: isize) -> isize;
    fn EndDialog(dialog: Obj, result: isize) -> i32; fn GetDlgItem(dialog: Obj, id: i32) -> Obj; fn GetDlgCtrlID(h: Obj) -> i32;
}
#[link(name = "gdi32")] unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> Obj; fn DeleteObject(o: Obj) -> i32;
    fn SetTextColor(dc: Obj, c: u32) -> u32; fn SetBkColor(dc: Obj, c: u32) -> u32;
}
static mut BRUSH: Obj = null_mut();
static mut BRUSH_THEME: usize = usize::MAX;
// The dialog surface brush, rebuilt when the browser theme changes.
pub fn surface_brush() -> Obj {
    unsafe {
        let t = theme::current();
        if BRUSH.is_null() || BRUSH_THEME != t { if !BRUSH.is_null() { DeleteObject(BRUSH); } BRUSH = CreateSolidBrush(theme::panel()); BRUSH_THEME = t; }
        BRUSH
    }
}
// WM_INITDIALOG: themed frame (dark/light title bar, rounded corners, theme border) and Raijin's control styling.
pub unsafe fn dress(dialog: Obj) { unsafe { ui::style(dialog); theme::frame(dialog); } }

#[derive(Clone, Copy)]
pub enum Placement { Page, Address, Toolbar, Startup }
type DialogProc = unsafe extern "system" fn(Obj, u32, usize, isize) -> isize;
const PRESENTATION: &str = "RaijinDialogPresentation";
const FORM_HEADING: u16 = 9700; const FORM_BADGE: u16 = 9701; const FORM_CLOSE: u16 = 9702;
struct Presentation { proc_: DialogProc, placement: Placement }

#[link(name = "user32")]
unsafe extern "system" {
    fn SetPropW(window: Obj, key: *const u16, value: Obj) -> i32;
    fn GetPropW(window: Obj, key: *const u16) -> Obj;
    fn RemovePropW(window: Obj, key: *const u16) -> Obj;
    fn GetDpiForWindow(window: Obj) -> u32;
}

// Keep native modal behavior and control identities. Replace the caption with Raijin's header (owner, 2026-12-08: every pop-up in the
// Kumo editor's style): an icon badge, the title as a heading and a round close button; no title bar and no light frame.
pub(crate) fn sheet_template(template: &[u32]) -> Option<Vec<u32>> {
    fn field(words: &[u16], at: &mut usize) -> Option<()> {
        let first = *words.get(*at)?;
        *at += 1;
        if first == 0xffff { words.get(*at)?; *at += 1; }
        else if first != 0 {
            *at += words.get(*at..)?.iter().position(|word| *word == 0)? + 1;
        }
        Some(())
    }
    let mut words: Vec<u16> = template.iter().flat_map(|word| [*word as u16, (*word >> 16) as u16]).collect();
    if words.len() < 13 || words[1] == 0xffff || words[0] & 0x40 == 0 { return None; }
    if words[1] & 0x00c0 != 0x00c0 {
        let mut existing = template.to_vec(); // The space editor already has its own in-content heading.
        existing[0] &= !0x800; // The shared placement replaces DS_CENTER.
        return Some(existing);
    }
    let mut at = 9;
    field(&words, &mut at)?; // menu
    field(&words, &mut at)?; // dialog class
    let title_start = at;
    field(&words, &mut at)?;
    let title = words[title_start..at].to_vec();
    at += 1; // point size
    field(&words, &mut at)?; // font face
    let heading_height = 30;
    for _ in 0..words[4] {
        at = (at + 1) & !1;
        let y = words.get_mut(at + 5)?;
        *y = y.checked_add(heading_height)?;
        at += 9;
        field(&words, &mut at)?; // control class
        field(&words, &mut at)?; // control title
        if *words.get(at)? != 0 { return None; }
        at += 1;
    }
    words.truncate(at);
    if words.len() % 2 != 0 { words.push(0); }
    let full = words[7];
    let width = full.checked_sub(12 + 26 + 24)?;
    words.extend([0x0080, 0x5000, 0, 0, 38, 13, width, 13, FORM_HEADING, 0xffff, 0x82]);
    words.extend(title);
    words.push(0);
    if words.len() % 2 != 0 { words.push(0); }
    words.extend([0x000D, 0x5000, 0, 0, 12, 9, 20, 20, FORM_BADGE, 0xffff, 0x82, 0, 0]); // SS_OWNERDRAW: the icon badge
    if words.len() % 2 != 0 { words.push(0); }
    words.extend([0x000B, 0x5000, 0, 0, full.checked_sub(12 + 16)?, 10, 16, 16, FORM_CLOSE, 0xffff, 0x80]); // BS_OWNERDRAW: the round close
    words.extend(wide("Close")); words.push(0);
    if words.len() % 2 != 0 { words.push(0); }
    words[0] = 0x0040; words[1] = 0x8000; // WS_POPUP | DS_SETFONT; DWM rounds the window and draws the theme edge
    words[2] |= 0x80; // WS_EX_TOOLWINDOW
    words[4] = words[4].checked_add(3)?;
    words[8] = words[8].checked_add(heading_height)?;
    Some(words.chunks_exact(2).map(|word| word[0] as u32 | (word[1] as u32) << 16).collect())
}

pub unsafe fn present(owner: Obj, template: &[u32], proc_: DialogProc, placement: Placement) -> isize {
    unsafe {
        let instance = crate::GetModuleHandleW(std::ptr::null());
        let Some(mut template) = sheet_template(template) else {
            return DialogBoxIndirectParamW(instance, template.as_ptr(), owner, proc_, 0);
        };
        if matches!(placement, Placement::Startup) { template[0] |= 0x800; } // DS_CENTER
        let presentation = Presentation { proc_, placement };
        DialogBoxIndirectParamW(instance, template.as_ptr(), owner, sheet_proc, &presentation as *const Presentation as isize)
    }
}

unsafe extern "system" fn sheet_proc(window: Obj, message: u32, w: usize, l: isize) -> isize {
    unsafe {
        let property = wide(PRESENTATION);
        if message == 0x0110 {
            let presentation = &*(l as *const Presentation);
            if SetPropW(window, property.as_ptr(), l as Obj) == 0 { EndDialog(window, 2); return 0; }
            let result = (presentation.proc_)(window, message, w, 0);
            init_sheet(window, presentation.placement);
            return result;
        }
        let state = GetPropW(window, property.as_ptr()) as *const Presentation;
        if state.is_null() { return 0; }
        if message == 0x002B && matches!(w as u16, FORM_BADGE | FORM_CLOSE) { draw_header(window, l as *const DrawItem); return 1; } // WM_DRAWITEM
        if message == 0x0111 && w & 0xFFFF == FORM_CLOSE as usize { crate::SendMessageW(window, 0x0010, 0, 0); return 1; } // the close button: as WM_CLOSE / Esc
        if message == 0x0005 { // WM_SIZE: a sheet that sizes itself to its content keeps the round close at the right edge
            let (close, mut c, mut b) = (GetDlgItem(window, FORM_CLOSE as i32), crate::NONE, crate::NONE);
            if !close.is_null() && crate::GetClientRect(window, &mut c) != 0 && crate::GetWindowRect(close, &mut b) != 0 {
                let side = b.right - b.left; let gap = (side * 3) / 4;
                let mut p = [b.left, b.top]; crate::win32::screen_to_client(window, &mut p);
                crate::MoveWindow(close, c.right - gap - side, p[1], side, b.bottom - b.top, 1);
            }
        }
        if message == 0x0082 { RemovePropW(window, property.as_ptr()); }
        ((*state).proc_)(window, message, w, l)
    }
}

pub(crate) unsafe fn init_sheet(window: Obj, placement: Placement) {
    unsafe {
        dress(window); ui::round_window(window);
        let label = GetDlgItem(window, FORM_HEADING as i32);
        if !label.is_null() {
            let heading = crate::ui::cached_font((17*GetDpiForWindow(window).max(96)/96) as i32, 600, "Segoe UI");
            crate::SendMessageW(label, 0x0030, heading as usize, 0);
        }
        shadow(window);
        place(window, placement);
    }
}

#[repr(C)] struct DrawItem { kind: u32, id: u32, item: u32, action: u32, state: u32, window: Obj, dc: Obj, rect: crate::Rect, data: usize }
// Raijin's own icon for a pop-up, from its title (Kumo Badge style, icons.rs); any other pop-up gets the bolt in a ring.
fn badge_glyph(title: &str) -> &'static str {
    let t = title.to_ascii_lowercase();
    let has = |w: &str| t.contains(w);
    if has("media") { "dlg-media" } else if has("translat") { "\u{E8C1}" } else if has("clear") { "dlg-clear" } else if has("import") { "dlg-import" }
    else if has("password") || has("autofill") { "dlg-key" } else if has("bookmark") || has("favorite") { "\u{E734}" } else if has("screenshot") { "dlg-camera" }
    else if has("link") { "dlg-link" } else if has("permission") { "\u{EA18}" } else if has("restore") || has("recover") || has("session") { "\u{E72C}" }
    else if has("qr") || has("share") { "dlg-qr" } else if has("app") { "dlg-apps" } else if has("command") || has("find") { "dlg-search" } else { "\u{E945}" }
}
// The header's owner-drawn parts: the icon in the accent colour on a soft accent disc, and the round close button with its cross.
unsafe fn draw_header(window: Obj, d: *const DrawItem) {
    unsafe {
        let Some(d) = d.as_ref() else { return };
        let (dc, r) = (d.dc, d.rect); let s = GetDpiForWindow(window).max(96) as f32 / 96.0;
        let bg = CreateSolidBrush(theme::panel()); crate::FillRect(dc, &r, bg); DeleteObject(bg);
        let side = (r.right - r.left).min(r.bottom - r.top) as f32;
        let (x, y) = (r.left as f32 + ((r.right - r.left) as f32 - side) / 2.0, r.top as f32 + ((r.bottom - r.top) as f32 - side) / 2.0);
        if d.id == FORM_BADGE as u32 {
            ui::ellipse(dc, x, y, side, side, crate::mix_color(theme::panel(), theme::accent(), 0.16));
            let mut title = [0u16; 128]; let n = crate::GetWindowTextW(window, title.as_mut_ptr(), 128).max(0) as usize;
            let pad = (side * 0.22) as i32; let icon = crate::Rect { left: x as i32 + pad, top: y as i32 + pad, right: (x + side) as i32 - pad, bottom: (y + side) as i32 - pad };
            let old = SetTextColor(dc, theme::accent()); crate::icons::draw_styled(dc, badge_glyph(&String::from_utf16_lossy(&title[..n])), &icon, theme::accent(), 0); SetTextColor(dc, old);
        } else {
            let pressed = d.state & 1 != 0; let focus = d.state & 0x10 != 0;
            ui::ellipse(dc, x, y, side, side, if pressed { theme::pressed() } else { theme::surface() });
            ui::round_rect(dc, &ui::Rect { left: x as i32, top: y as i32, right: (x + side) as i32, bottom: (y + side) as i32 }, side / 2.0, None, Some((if focus { theme::accent() } else { theme::line() }, 1.0 * s)));
            let (c, k) = (side / 2.0, side * 0.17);
            ui::lines(dc, &[(x + c - k, y + c - k), (x + c + k, y + c + k)], theme::muted(), 1.5 * s);
            ui::lines(dc, &[(x + c + k, y + c - k), (x + c - k, y + c + k)], theme::muted(), 1.5 * s);
        }
    }
}

pub(crate) unsafe fn place(window: Obj, placement: Placement) {
    unsafe {
        if matches!(placement, Placement::Startup) { return; }
        let app = crate::app();
        let mut bounds = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 };
        let mut size = bounds;
        if crate::GetClientRect(app.main, &mut bounds) == 0 || crate::GetWindowRect(window, &mut size) == 0 { return; }
        let width = size.right-size.left;
        let height = size.bottom-size.top;
        let page = crate::page_rect();
        let gap = crate::px(8.0);
        let (left, top) = match placement {
            Placement::Page => ((page.left + page.right - width)/2, page.top + gap),
            Placement::Address => {
                let address = crate::address_rect(bounds.right);
                (address.left, address.bottom + gap)
            }
            Placement::Toolbar => {
                let address = crate::address_rect(bounds.right);
                (address.right-width, address.bottom + gap)
            }
            Placement::Startup => return,
        };
        let mut point = [
            left.clamp(gap, (bounds.right-width-gap).max(gap)),
            top.clamp(gap, (bounds.bottom-height-gap).max(gap)),
        ];
        crate::win32::client_to_screen(app.main, &mut point);
        crate::SetWindowPos(window, null_mut(), point[0], point[1], 0, 0, 0x0015);
    }
}

// WM_CTLCOLORDLG / STATIC / BTN / EDIT answer: text in the theme colour on the app surface.
pub unsafe fn paint(dc: usize) -> isize { unsafe { SetTextColor(dc as Obj, theme::text()); SetBkColor(dc as Obj, theme::panel()); surface_brush() as isize } }
pub fn is_color_message(msg: u32) -> bool { matches!(msg, 0x0133 | 0x0135 | 0x0136 | 0x0138) }

fn lines(text: &str, per_line: usize) -> usize {
    text.replace("\r\n", "\n").split('\n').map(|p| ((p.chars().count() + per_line - 1) / per_line.max(1)).max(1)).sum::<usize>().max(1)
}
// A roomy dialog: wrapped static text on top, buttons right-aligned underneath. Sizes are dialog units (9 pt Segoe UI).
#[allow(dead_code)] pub fn template(title: &str, text: &str, buttons: &[(u16, &str)]) -> Vec<u32> { template_id(title, text, buttons, 100) }
// `text_id` is the control ID of the message text: message boxes use the standard IDC_STATIC (0xFFFF) so assistive and test tooling find it where the system box puts it.
pub fn template_id(title: &str, text: &str, buttons: &[(u16, &str)], text_id: u16) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn control(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    const WIDTH: u16 = 300; const MARGIN: u16 = 16; const BUTTON_W: u16 = 80; const BUTTON_H: u16 = 24; const GAP: u16 = 6;
    let text_w = WIDTH - 2 * MARGIN;
    let text_h = (lines(text, 64) as u16 * 11 + 4).max(24);
    let height = MARGIN + text_h + 14 + BUTTON_H + MARGIN - 4;
    let mut v = Vec::new();
    long(&mut v, 0x80c808c0); long(&mut v, 0); v.extend([1 + buttons.len() as u16, 0, 0, WIDTH, height, 0, 0]); v.extend(wide(title)); v.push(9); v.extend(wide("Segoe UI"));
    control(&mut v, 0x50000080, [MARGIN, MARGIN, text_w, text_h], text_id, 0x82, text); // static, SS_NOPREFIX: wraps, never scrolls
    let total = buttons.len() as u16 * BUTTON_W + (buttons.len() as u16).saturating_sub(1) * GAP;
    let mut x = WIDTH - MARGIN - total;
    for (i, (id, label)) in buttons.iter().enumerate() {
        control(&mut v, 0x50010000 | u32::from(i == 0), [x, MARGIN + text_h + 14, BUTTON_W, BUTTON_H], *id, 0x80, label);
        x += BUTTON_W + GAP;
    }
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}

// A Chrome/Edge/Brave-style flyout (owner request 2026-11-28: site permission and add-extension prompts integrated into the browser
// instead of separate windows, looking like those browsers' bubbles): no title bar, rounded corners with a theme border and a soft
// shadow, a close button at the top right (control 103, same as Cancel/Block), a bold heading (control 100), an optional icon
// (control 102, Segoe Fluent Icons) beside the heading or the body, the body as borderless read-only text (control 101; scrolls when
// long), `left` buttons at the left and `right` buttons right-aligned, `default` the default button. `title` stays the window's
// accessible name. Placed under the address bar by `flyout_init`.
pub const FLYOUT_HEADING: i32 = 100; pub const FLYOUT_BODY: i32 = 101; pub const FLYOUT_ICON: i32 = 102; pub const FLYOUT_CLOSE: i32 = 103;
pub unsafe fn item(d: Obj, id: i32) -> Obj { unsafe { GetDlgItem(d, id) } }
pub fn flyout_template(title: &str, heading: &str, body: &str, body_rows: u16, icon: &str, icon_by_heading: bool, left: &[(u16, &str)], right: &[(u16, &str)], default: u16, width: u16) -> Vec<u32> {
    flyout_form_template(title, heading, body, body_rows, icon, icon_by_heading, &[], left, right, default, width)
}
// A flyout with one-line text boxes under its body (a website's prompt, a website's sign-in): (control id, password).
pub fn flyout_form_template(title: &str, heading: &str, body: &str, body_rows: u16, icon: &str, icon_by_heading: bool, fields: &[(u16, bool)], left: &[(u16, &str)], right: &[(u16, &str)], default: u16, width: u16) -> Vec<u32> {
    fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
    fn control(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
        v[4] += 1; if v.len() % 2 != 0 { v.push(0); }
        long(v, style); long(v, 0); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
    }
    const MARGIN: u16 = 12; const BUTTON_H: u16 = 16; const GAP: u16 = 6; const ICON: u16 = 14; const CLOSE: u16 = 12;
    let heading_x = if !icon.is_empty() && icon_by_heading { MARGIN + ICON + 6 } else { MARGIN };
    let heading_w = width - heading_x - MARGIN - CLOSE - 4;
    let heading_h = lines(heading, (heading_w * 2 / 9) as usize) as u16 * 11 + 1; // bold Segoe UI: about 4.5 dialog units a character
    let body_x = if !icon.is_empty() && !icon_by_heading { MARGIN + ICON + 6 } else { MARGIN };
    let body_h = body_rows.max(1) * 10 + 4;
    let body_y = MARGIN + heading_h + 6;
    const FIELD_H: u16 = 14;
    let fields_y = body_y + body_h + 6;
    let buttons_y = if fields.is_empty() { body_y + body_h + 10 } else { fields_y + fields.len() as u16 * (FIELD_H + GAP) + 6 };
    let height = buttons_y + BUTTON_H + MARGIN;
    let mut v = Vec::new();
    long(&mut v, 0x80800040); long(&mut v, 0); v.extend([0, 0, 0, width, height, 0, 0]); v.extend(wide(title)); v.push(9); v.extend(wide("Segoe UI")); // WS_POPUP|WS_BORDER|DS_SETFONT
    if !icon.is_empty() { control(&mut v, 0x50000081, if icon_by_heading { [MARGIN, MARGIN - 1, ICON, ICON] } else { [MARGIN, body_y, ICON, ICON] }, FLYOUT_ICON as u16, 0x82, icon); } // SS_CENTER|SS_NOPREFIX
    control(&mut v, 0x50000080, [heading_x, MARGIN, heading_w, heading_h], FLYOUT_HEADING as u16, 0x82, heading); // static, SS_NOPREFIX
    control(&mut v, 0x50210844, [body_x, body_y, width - body_x - MARGIN, body_h], FLYOUT_BODY as u16, 0x81, &body.replace("\r\n", "\n").replace('\n', "\r\n")); // TABSTOP|VSCROLL|MULTILINE|READONLY|AUTOVSCROLL
    for (i, (id, password)) in fields.iter().enumerate() { control(&mut v, 0x50810080 | if *password { 0x20 } else { 0 }, [MARGIN, fields_y + i as u16 * (FIELD_H + GAP), width - 2 * MARGIN, FIELD_H], *id, 0x81, ""); } // TABSTOP|BORDER|AUTOHSCROLL (PASSWORD)
    let widths = |b: &[(u16, &str)]| b.iter().map(|(_, l)| ((l.chars().count() as u16) * 4 + 16).max(52)).collect::<Vec<u16>>();
    let mut x = MARGIN;
    for ((id, label), w) in left.iter().zip(widths(left)) { control(&mut v, 0x50010000 | u32::from(*id == default), [x, buttons_y, w, BUTTON_H], *id, 0x80, label); x += w + GAP; }
    let rw = widths(right); let total: u16 = rw.iter().sum::<u16>() + (right.len() as u16).saturating_sub(1) * GAP;
    let mut x = width - MARGIN - total;
    for ((id, label), w) in right.iter().zip(rw) { control(&mut v, 0x50010000 | u32::from(*id == default), [x, buttons_y, w, BUTTON_H], *id, 0x80, label); x += w + GAP; }
    // Last, so tab order and the dialog's default handling stay on the real buttons; Esc closes as well.
    control(&mut v, 0x50000381, [width - MARGIN + 4 - CLOSE, 7, CLOSE, CLOSE], FLYOUT_CLOSE as u16, 0x82, "\u{E8BB}"); // SS_NOTIFY|SS_CENTERIMAGE|SS_CENTER|SS_NOPREFIX: a click arrives as WM_COMMAND 103
    if v.len() % 2 != 0 { v.push(0); }
    v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect()
}
// Colours for a flyout's controls: the icon in the accent colour, the close glyph muted, the rest as every dialog.
pub unsafe fn flyout_paint(dc: usize, control: isize) -> isize {
    unsafe {
        let r = paint(dc);
        let id = if control == 0 { 0 } else { GetDlgCtrlID(control as Obj) };
        if id == FLYOUT_ICON { SetTextColor(dc as Obj, theme::accent()); } else if id == FLYOUT_CLOSE { SetTextColor(dc as Obj, theme::muted()); }
        r
    }
}pub fn flyout_rows(body: &str, width: u16) -> u16 { lines(body, ((width - 24) / 4) as usize) as u16 }
// The most body rows a flyout can have with its heading and buttons still inside the window; a longer text scrolls.
unsafe fn fitting_rows() -> u16 { unsafe { let mut c = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(crate::app().main, &mut c); ((c.bottom as f32 / crate::app().scale.max(0.5) - 180.0) / 18.75).clamp(4.0, 60.0) as u16 } }
static mut HEADING_FONT: (Obj, i32) = (null_mut(), 0);
static mut ICON_FONT: (Obj, (i32, u32)) = (null_mut(), (0, 0)); static mut CLOSE_FONT: (Obj, (i32, u32)) = (null_mut(), (0, 0));
// The soft shadow Chrome/Edge bubbles have: DWM draws one under a frameless popup once its frame reaches into the client area
// (1 px; the dialog paints that pixel itself). Without DWM the flyout keeps its border only.
unsafe fn shadow(d: Obj) {
    unsafe {
        #[repr(C)] struct Margins { l: i32, r: i32, t: i32, b: i32 }
        static SHADOW: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let dwm = *SHADOW.get_or_init(|| {
            let module = crate::GetModuleHandleW(wide("dwmapi.dll").as_ptr());
            if module.is_null() { 0 } else { crate::GetProcAddress(module, b"DwmExtendFrameIntoClientArea\0".as_ptr()) as usize }
        });
        if dwm == 0 { return; }
        let extend: unsafe extern "system" fn(Obj, *const Margins) -> i32 = std::mem::transmute(dwm);
        extend(d, &Margins { l: 0, r: 0, t: 0, b: 1 });
    }
}
// WM_INITDIALOG of a flyout: Raijin's control styling, rounded theme border, bold heading, a scroll bar only when the body is longer
// than its box, and the place under the address bar (`right`: its right end, where extensions live; else its start, where the site is
// named). Full screen or a hidden address bar: the window's top corner.
pub unsafe fn flyout_init(d: Obj, right: bool) {
    unsafe {
        dress(d); ui::round_window(d);
        let size = crate::px(14.0);
        if HEADING_FONT.0.is_null() || HEADING_FONT.1 != size { if !HEADING_FONT.0.is_null() { DeleteObject(HEADING_FONT.0); } HEADING_FONT = (crate::CreateFontW(-size, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()), size); }
        crate::SendMessageW(GetDlgItem(d, FLYOUT_HEADING), 0x30, HEADING_FONT.0 as usize, 0); // WM_SETFONT
        let glyphs = crate::px(15.0);
        if ICON_FONT.0.is_null() || ICON_FONT.1 != (glyphs, crate::ui::icon_quality()) { if !ICON_FONT.0.is_null() { DeleteObject(ICON_FONT.0); } ICON_FONT = (crate::CreateFontW(-glyphs, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, crate::ui::icon_quality(), 0, wide("Segoe Fluent Icons").as_ptr()), (glyphs, crate::ui::icon_quality())); }
        let small = crate::px(10.0);
        if CLOSE_FONT.0.is_null() || CLOSE_FONT.1 != (small, crate::ui::icon_quality()) { if !CLOSE_FONT.0.is_null() { DeleteObject(CLOSE_FONT.0); } CLOSE_FONT = (crate::CreateFontW(-small, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, crate::ui::icon_quality(), 0, wide("Segoe Fluent Icons").as_ptr()), (small, crate::ui::icon_quality())); }
        crate::SendMessageW(GetDlgItem(d, FLYOUT_ICON), 0x30, ICON_FONT.0 as usize, 0); crate::SendMessageW(GetDlgItem(d, FLYOUT_CLOSE), 0x30, CLOSE_FONT.0 as usize, 0);
        crate::settings::set_theme(GetDlgItem(d, FLYOUT_BODY), if crate::theme::dark() { "DarkMode_Explorer" } else { "Explorer" }); // its scroll bar follows the theme (was always light)
        crate::SendMessageW(GetDlgItem(d, FLYOUT_BODY), 0xD3, 3, 0); // EM_SETMARGINS 0: the text starts under the heading, not 3 px in
        shadow(d);
        flyout_scroll(d);
        place(d, if right { Placement::Toolbar } else { Placement::Address });
    }
}
// The body's scroll bar, only when its text is longer than the box (after the text changes, too).
pub unsafe fn flyout_scroll(d: Obj) {
    unsafe {
        #[link(name = "user32")] unsafe extern "system" { fn ShowScrollBar(h: Obj, bar: i32, show: i32) -> i32; }
        let body = GetDlgItem(d, FLYOUT_BODY);
        let lines = crate::SendMessageW(body, 0xBA, 0, 0); // EM_GETLINECOUNT
        let mut r = crate::Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(body, &mut r);
        let line_h = crate::px(16.0).max(1);
        ShowScrollBar(body, 1, (lines as i32 * line_h > r.bottom - r.top) as i32);
    }
}

// A one-line text prompt (rename a favorite): themed, Save is the default button, Esc cancels. Returns the text on Save.
static mut ASK: Option<(String, usize)> = None;
pub unsafe fn ask_text(owner: Obj, title: &str, label: &str, initial: &str, max: usize) -> Option<String> {
    unsafe {
        if (*(&raw const ASK)).is_some() { return None; }
        *(&raw mut ASK) = Some((initial.to_string(), max));
        fn long(v: &mut Vec<u16>, x: u32) { v.extend([x as u16, (x >> 16) as u16]); }
        fn item(v: &mut Vec<u16>, style: u32, rect: [u16; 4], id: u16, class: u16, text: &str) {
            v[4] += 1;
            if v.len() % 2 != 0 { v.push(0); }
            long(v, style); long(v, if class == 0x81 { 0x200 } else { 0 }); v.extend(rect); v.extend([id, 0xffff, class]); v.extend(wide(text)); v.push(0);
        }
        let mut v = Vec::new();
        long(&mut v, 0x80C808C0); long(&mut v, 0); v.extend([0, 0, 0, 220, 70, 0, 0]); v.extend(wide(title)); v.push(9); v.extend(wide("Segoe UI"));
        item(&mut v, 0x50000000, [12, 10, 196, 10], 400, 0x82, label);
        item(&mut v, 0x50010080, [12, 22, 196, 14], 401, 0x81, ""); // WS_TABSTOP|WS_GROUP|ES_AUTOHSCROLL, client edge
        item(&mut v, 0x50010001, [94, 46, 56, 16], 1, 0x80, "Save");
        item(&mut v, 0x50010000, [154, 46, 54, 16], 2, 0x80, "Cancel");
        if v.len() % 2 != 0 { v.push(0); }
        let template: Vec<u32> = v.chunks_exact(2).map(|w| w[0] as u32 | ((w[1] as u32) << 16)).collect();
        let saved = present(owner, &template, ask_proc, Placement::Toolbar) == 1;
        (*(&raw mut ASK)).take().filter(|_| saved).map(|(text, _)| text)
    }
}
unsafe extern "system" fn ask_proc(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        let field = GetDlgItem(dialog, 401);
        match msg {
            0x0110 => { dress(dialog); if let Some((text, max)) = (*(&raw const ASK)).as_ref() { crate::SendMessageW(field, 0xC5, *max, 0); crate::SetWindowTextW(field, wide(text).as_ptr()); } crate::SetFocus(field); crate::SendMessageW(field, 0xB1, 0, -1); 0 }
            m if is_color_message(m) => paint(w),
            0x0111 if (w & 0xFFFF) == 1 => {
                let mut buf = vec![0u16; (*(&raw const ASK)).as_ref().map_or(0, |a| a.1) + 1];
                let n = crate::GetWindowTextW(field, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
                let text = String::from_utf16_lossy(&buf[..n]);
                if text.trim().is_empty() { crate::SetFocus(field); return 1; }
                if let Some(a) = (*(&raw mut ASK)).as_mut() { a.0 = text; }
                EndDialog(dialog, 1); 1
            }
            0x0111 if (w & 0xFFFF) == 2 => { EndDialog(dialog, 2); 1 }
            0x0010 => { EndDialog(dialog, 2); 1 }
            _ => 0,
        }
    }
}

static mut CLOSE_ID: isize = 2;
unsafe extern "system" fn message_proc(dialog: Obj, msg: u32, w: usize, _l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => { dress(dialog); 1 }
            m if is_color_message(m) => paint(w),
            0x0111 => { let id = (w & 0xffff) as isize; if matches!(id, 1 | 2 | 4 | 6 | 7) { EndDialog(dialog, id); } 1 }
            0x0010 => { EndDialog(dialog, CLOSE_ID); 1 }
            _ => 0,
        }
    }
}
// The flyout form of a message box: placed under the toolbar at the window's centre, the default answer focused, Esc or the close mark
// answering `CLOSE_ID`.
unsafe extern "system" fn flyout_box_proc(dialog: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0110 => {
                flyout_init(dialog, false);
                place(dialog, Placement::Page);
                let default = (crate::SendMessageW(dialog, 0x0400, 0, 0) & 0xFFFF) as i32; // DM_GETDEFID
                if default != 0 { crate::SetFocus(GetDlgItem(dialog, default)); } 0
            }
            m if is_color_message(m) => flyout_paint(w, l),
            0x0111 => { let id = (w & 0xffff) as isize; if id == FLYOUT_CLOSE as isize { EndDialog(dialog, CLOSE_ID); } else if matches!(id, 1 | 2 | 4 | 6 | 7) { EndDialog(dialog, id); } 1 }
            0x0010 => { EndDialog(dialog, CLOSE_ID); 1 }
            _ => 0,
        }
    }
}
unsafe fn read(p: *const u16) -> String {
    unsafe { if p.is_null() { return String::new(); } let mut n = 0; while *p.add(n) != 0 && n < 16384 { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) }
}
// MessageBoxW semantics (MB_OK, OKCANCEL, YESNOCANCEL, YESNO, RETRYCANCEL; the default-button bit; IDOK/IDCANCEL/IDRETRY/IDYES/IDNO results) with the
// themed look. Closing the window answers Cancel, else No, else OK, as the system box does.
pub unsafe fn message_box(owner: Obj, text: *const u16, caption: *const u16, flags: u32) -> i32 {
    unsafe {
        let (text, caption) = (read(text), read(caption));
        let (mut buttons, close): (Vec<(u16, &str)>, isize) = match flags & 0xF {
            1 => (vec![(1, "OK"), (2, "Cancel")], 2),
            3 => (vec![(6, "Yes"), (7, "No"), (2, "Cancel")], 2),
            4 => (vec![(6, "Yes"), (7, "No")], 7),
            5 => (vec![(4, "Retry"), (2, "Cancel")], 2),
            _ => (vec![(1, "OK")], 1),
        };
        if flags & 0x100 != 0 && buttons.len() > 1 { buttons.swap(0, 1); } // MB_DEFBUTTON2: the second answer becomes the default (first tab stop)
        choose(owner, &caption, &text, &buttons, close)
    }
}
// A themed question with its own answers; the first button is the default, closing the window answers `close`.
// With the browser window present it is the Chrome/Edge-style flyout the permission prompts use (owner, 2026-12-05: no boxy popups):
// no title bar, a rounded border, the caption as a bold heading and the answers grouped at the right.
// Startup errors use the same heading above their message, centered by Windows.
pub unsafe fn choose(owner: Obj, caption: &str, text: &str, buttons: &[(u16, &str)], close: isize) -> i32 {
    unsafe {
        if !owner.is_null() && crate::GetAncestor(owner, 3) == crate::app().main {
            const WIDTH: u16 = 250;
            let template = flyout_template(caption, caption, text, flyout_rows(text, WIDTH).min(fitting_rows()), "", false, &[], buttons, buttons.first().map_or(1, |b| b.0), WIDTH);
            let previous = CLOSE_ID; CLOSE_ID = close;
            let answer = DialogBoxIndirectParamW(crate::GetModuleHandleW(std::ptr::null()), template.as_ptr(), owner, flyout_box_proc, 0);
            CLOSE_ID = previous;
            return if answer <= 0 { close as i32 } else { answer as i32 };
        }
        let template = template_id(caption, text, buttons, 0xFFFF);
        let previous = CLOSE_ID; CLOSE_ID = close;
        let answer = present(owner, &template, message_proc, Placement::Startup);
        CLOSE_ID = previous;
        if answer <= 0 { return close as i32; }
        answer as i32
    }
}

#[cfg(test)]
mod sheet_tests {
    use super::*;

    #[test]
    fn native_sheet_keeps_command_ids_and_replaces_the_caption() {
        let original = template_id("Edit bookmark", "Choose a folder", &[(1, "Done"), (2, "Cancel")], 100);
        let sheet = sheet_template(&original).expect("standard dialog layout");
        assert_eq!(sheet[0] & 0x00C8_0000, 0); // no caption, no frame: DWM draws the rounded theme edge
        assert_eq!(sheet[2] as u16, original[2] as u16 + 3); // heading, icon badge, close
        let words: Vec<u16> = sheet.iter().flat_map(|word| [*word as u16, (*word >> 16) as u16]).collect();
        assert!(words.windows(3).any(|entry| entry == [FORM_HEADING, 0xffff, 0x82]));
        assert!(words.windows(3).any(|entry| entry == [FORM_BADGE, 0xffff, 0x82]));
        assert!(words.windows(3).any(|entry| entry == [FORM_CLOSE, 0xffff, 0x80]));
        assert!(words.windows(3).any(|entry| entry == [1, 0xffff, 0x80]));
        assert!(words.windows(3).any(|entry| entry == [2, 0xffff, 0x80]));
        assert!(sheet_template(&[0xFFFF_0001]).is_none());
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn layout_grows_with_text_and_keeps_every_button() {
        let short = template("T", "One line", &[(1, "OK")]);
        let long = template("T", &"word ".repeat(200), &[(6, "Yes"), (7, "No"), (2, "Cancel")]);
        assert!(long.len() > short.len());
        // header: style, ext style, item count, x, y, cx, cy -> item count is the low word of dword 2
        assert_eq!(short[2] & 0xffff, 2);
        assert_eq!(long[2] & 0xffff, 4);
    }
    #[test] fn line_estimate_counts_paragraphs_and_wraps() {
        assert_eq!(lines("a", 64), 1);
        assert_eq!(lines("a\r\nb", 64), 2);
        assert_eq!(lines(&"x".repeat(130), 64), 3);
        assert_eq!(lines("", 64), 1);
    }
}
