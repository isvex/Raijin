// Browser theme (the WPF shell's ThemeService palettes and choices): Midnight (dark slate blue, the default), Light
// (neutral white/grey) and Pink (pastel pink). Text/background pairs keep at least WCAG AA contrast. The theme colours
// the browser frame only; website dark mode is a separate choice.
use crate::webview::{wide, Obj};
use std::ptr::null_mut;

// Named after Raijin, the Japanese god of thunder (2026-12-01): Raijin himself (Charge, Thunder), his brother the wind god Fūjin and his
// thunder beast Raijū, his sky (Cloud, Arashi "storm", Inazuma "lightning"), his red oni look (Oni) and Japan around him (Washi, Sakura).
pub const NAMES: [&str; 10] = ["Charge", "Thunder", "Raijū", "Arashi", "Inazuma", "Oni", "Cloud", "Fūjin", "Washi", "Sakura"];
pub const DESCRIPTIONS: [&str; 10] = ["Midnight navy with an electric edge", "Storm-cloud slate with lightning gold", "The thunder beast's electric lime", "Storm-sea teal with an aqua surge", "Violet storm with lightning sparks", "Crimson night with a vermilion edge", "Soft cloud white, electric blue", "The wind god's jade green", "Rice paper with a vermilion edge", "Cherry blossom with an electric edge"];
/// A saved theme name from an older Raijin: retired themes open as their Raijin replacements (2026-12-01).
pub fn renamed(name: &str) -> &str { match name { "Midnight" | "Storm glass" => "Charge", "Light" => "Cloud", "Rose gold" => "Washi", "Frosted glass" | "Mist" | "Jade" => "Fūjin", "Aurora" | "Typhoon" => "Arashi", "Dusk" | "Plasma" => "Inazuma", "Ember" => "Oni", "Volt" => "Raijū", "Pink" => "Sakura", other => other } }
pub const FROSTED: usize = 7; // Fūjin, the built-in glass theme
/// The built-in glass theme (Fūjin) is in use: the title strip shows the Mica backdrop.
pub fn glass_theme() -> bool { !private() && imported().is_none() && current() == FROSTED }

// Hex as in ThemeService.Palettes, columns Midnight, Light, Pink.
struct Palette { app: u32, panel: u32, surface: u32, input: u32, text: u32, muted: u32, accent: u32, fill: u32, line: u32, disabled: u32, fill_hover: u32, fill_pressed: u32, hover: u32, pressed: u32, selected: u32, highlight: u32 }
const PALETTES: [Palette; 10] = [
    // Charge (the default and Raijin's own look), retuned to the app icon (2026-12-01): near-black with a slight navy tint and the icon's
    // electric cyan. White on the blue-cyan fill keeps WCAG AA (4.9:1); the bright cyan is the accent for glyphs, focus and the loading line.
    Palette { app: 0x0B1019, panel: 0x0F1520, surface: 0x161D2B, input: 0x182030, text: 0xE8EEF8, muted: 0x95A2B8, accent: 0x33E1FF, fill: 0x0A78AD, line: 0x243046, disabled: 0x3F4A60, fill_hover: 0x0B86C0, fill_pressed: 0x08669A, hover: 0x1C2536, pressed: 0x243048, selected: 0x0F2E48, highlight: 0x0F1E2E },
    // Thunder (dark, 2026-12-01: replaces Storm glass): storm-cloud slate with a lightning-gold accent, the thunder to Charge's
    // lightning. White on the deep-gold fill keeps WCAG AA; the bright gold is the accent for glyphs, focus and the loading line.
    Palette { app: 0x15171D, panel: 0x1A1D25, surface: 0x22262F, input: 0x252A34, text: 0xEEF0F4, muted: 0xA3A9B6, accent: 0xFFD34D, fill: 0x8A5F00, line: 0x323743, disabled: 0x4A505E, fill_hover: 0x9C6C00, fill_pressed: 0x744F00, hover: 0x2A2F3A, pressed: 0x333947, selected: 0x3B3320, highlight: 0x262218 },
    // Raijū (dark; was Volt): graphite with an electric-lime accent, the live wire of the set.
    Palette { app: 0x0F1210, panel: 0x141814, surface: 0x1B201B, input: 0x1E241E, text: 0xECF2E8, muted: 0xA0AD99, accent: 0xB8FF3D, fill: 0x3D7812, line: 0x2C342B, disabled: 0x485345, fill_hover: 0x468A15, fill_pressed: 0x356810, hover: 0x232A22, pressed: 0x2C342A, selected: 0x2A3A18, highlight: 0x1F2A16 },
    // Arashi (dark; was Typhoon): storm-sea teal with an aqua accent.
    Palette { app: 0x08181C, panel: 0x0B2025, surface: 0x10292F, input: 0x122E35, text: 0xE3F4F5, muted: 0x8DB6BA, accent: 0x3FF2D8, fill: 0x0B7468, line: 0x1C4248, disabled: 0x3A5E63, fill_hover: 0x0D8577, fill_pressed: 0x095F55, hover: 0x163940, pressed: 0x1C454D, selected: 0x0F3F3D, highlight: 0x0D2E31 },
    // Inazuma (dark; was Plasma): violet storm clouds with a plasma-pink accent.
    Palette { app: 0x140C24, panel: 0x1A1030, surface: 0x22163D, input: 0x271A46, text: 0xEFE9FB, muted: 0xB3A6D6, accent: 0xD27BFF, fill: 0x8A2FD0, line: 0x3F2C66, disabled: 0x584A7E, fill_hover: 0x9A3CE0, fill_pressed: 0x7526B3, hover: 0x2E2050, pressed: 0x38285F, selected: 0x47227A, highlight: 0x2C1A4C },
    // Oni (dark): the red thunder demon of Raijin legend, crimson-black with a vermilion accent.
    Palette { app: 0x1A0E10, panel: 0x221214, surface: 0x2C171A, input: 0x321A1E, text: 0xF5E9E9, muted: 0xC3A0A3, accent: 0xFF5A47, fill: 0xB3261E, line: 0x4A2629, disabled: 0x6A4447, fill_hover: 0xC42D24, fill_pressed: 0x961F18, hover: 0x3A1E22, pressed: 0x46242A, selected: 0x52221F, highlight: 0x3A1A1B },
    // Cloud (light, 2026-12-01): soft cloud whites with the app icon's electric blue (white on the blue fill keeps WCAG AA).
    Palette { app: 0xEEF3FA, panel: 0xE2EAF5, surface: 0xFFFFFF, input: 0xEDF2F9, text: 0x0F1A2E, muted: 0x4A5A78, accent: 0x0A62BE, fill: 0x0A64C0, line: 0xCFDAEA, disabled: 0xA9B6CC, fill_hover: 0x0957AA, fill_pressed: 0x084C94, hover: 0xDCE6F3, pressed: 0xCEDCEF, selected: 0xCFE2FA, highlight: 0xE4EEFB },
    // Fūjin (light glass; was Jade, which replaced Mist, too close to Cloud): celadon jade with a deep jade accent; the frame's panel colour becomes a tinted glass where Windows supports it.
    Palette { app: 0xBFE0CC, panel: 0xACD5BC, surface: 0xEEF8F2, input: 0xD5ECDE, text: 0x0F2419, muted: 0x2F5040, accent: 0x08573B, fill: 0x0F7D57, line: 0x93C4A7, disabled: 0x86AE97, fill_hover: 0x0C6B4A, fill_pressed: 0x0A5A3E, hover: 0xADD5BD, pressed: 0x9ECCB1, selected: 0xA6D9BC, highlight: 0xD2EBDC },
    // Washi (light): a warm kraft-paper frame around rice-paper surfaces, ink text and a vermilion accent.
    Palette { app: 0xE8D9BC, panel: 0xDCC8A2, surface: 0xFBF5E8, input: 0xF1E6CF, text: 0x2A1F1A, muted: 0x574333, accent: 0x9C2716, fill: 0xB8321F, line: 0xCDB68C, disabled: 0xB59F7C, fill_hover: 0xA12B1A, fill_pressed: 0x8A2416, hover: 0xD9C69E, pressed: 0xCFBA8F, selected: 0xEBC9B5, highlight: 0xF2E3C8 },
    // Sakura (light; was Pink), retuned for Raijin: a saturated bubblegum-pink frame with ink-plum text and an electric-magenta accent.
    Palette { app: 0xF3B5CD, panel: 0xEDA2C1, surface: 0xFDE7F0, input: 0xF8CFDF, text: 0x2B1630, muted: 0x5A2448, accent: 0x8E0D58, fill: 0xBE1774, line: 0xE08AB0, disabled: 0xC97FA2, fill_hover: 0xA81466, fill_pressed: 0x8E1057, hover: 0xEBA0C0, pressed: 0xE592B6, selected: 0xE58CB4, highlight: 0xF7CCDD },
];
static mut CURRENT: usize = 0;
static mut EDIT_BRUSH: Obj = null_mut();

pub fn current() -> usize { unsafe { match &*(&raw const IMPORTED) { Some(i) => IMPORTED_BASE + i.generation as usize, None => CURRENT } } }
pub fn preview(index:usize)->[u32;4]{let p=&PALETTES[index.min(PALETTES.len()-1)];[p.surface,p.app,p.fill,if DARK.contains(&index.min(PALETTES.len()-1)){0x40FFFFFF}else{0x26000000}]}
const DARK: [usize; 6] = [0, 1, 2, 3, 4, 5]; // Charge, Thunder, Raijū, Arashi, Inazuma, Oni (then the four light themes)
pub fn dark() -> bool { if private() { return true; } unsafe { match &*(&raw const IMPORTED) { Some(i) => i.mapped.dark, None => { let c = CURRENT; DARK.contains(&c) } } } }
fn p() -> &'static Palette { if private() { return &PRIVATE_BLACK; } unsafe { match &*(&raw const IMPORTED) { Some(i) => &i.palette, None => &PALETTES[CURRENT.min(PALETTES.len() - 1)] } } }
pub fn set(theme: usize) {
    unsafe {
        CURRENT = theme.min(PALETTES.len() - 1);
        if !EDIT_BRUSH.is_null() { crate::DeleteObject(EDIT_BRUSH); EDIT_BRUSH = null_mut(); }
    }
}

// An imported store theme (themes.rs) overrides the built-in palette while it is active; `current()` then reports a value above the
// built-in range that changes with every activation, so views that cache by theme redraw.
const IMPORTED_BASE: usize = 1000;
struct Imported { palette: Palette, mapped: crate::themes::Mapped, theme: crate::themes::Theme, image: Option<crate::themes::Image>, generation: u32, band: Option<((i32, i32, i32, i32, i32, u32), Vec<u32>)> }
static mut IMPORTED: Option<Box<Imported>> = None;
static mut GENERATION: u32 = 0;
/// The theme in use, by name: an added theme's own name, else the built-in one's.
pub fn name() -> String { unsafe { match &*(&raw const IMPORTED) { Some(i) => i.theme.name.clone(), None => NAMES[CURRENT.min(NAMES.len() - 1)].to_string() } } }
pub fn imported() -> Option<crate::themes::Theme> { unsafe { (*(&raw const IMPORTED)).as_ref().map(|i| i.theme.clone()) } }
/// Activates an imported theme (its header image decoded here, once), or returns to the built-in palette with None.
pub fn set_imported(theme: Option<(crate::themes::Theme, Option<std::path::PathBuf>)>) {
    unsafe {
        if !EDIT_BRUSH.is_null() { crate::DeleteObject(EDIT_BRUSH); EDIT_BRUSH = null_mut(); }
        *(&raw mut IMPORTED) = theme.map(|(t, image)| {
            let m = crate::themes::map(&t); GENERATION = GENERATION.wrapping_add(1);
            let palette = Palette { app: m.app, panel: m.dialog, surface: m.surface, input: m.input, text: m.text, muted: m.muted, accent: m.accent, fill: m.fill, line: m.line, disabled: m.disabled, fill_hover: m.fill_hover, fill_pressed: m.fill_pressed, hover: m.hover, pressed: m.pressed, selected: m.selected, highlight: m.highlight };
            Box::new(Imported { palette, mapped: m, image: image.and_then(|p| crate::themes::decode(&p)), theme: t, generation: GENERATION, band: None })
        });
    }
}
/// Miniature colours for an imported theme's card (as `preview` for the built-in ones).
pub fn imported_preview(t: &crate::themes::Theme) -> [u32; 4] { let m = crate::themes::map(t); [m.toolbar, m.panel, m.fill, if m.dark { 0x40FFFFFF } else { 0x26000000 }] }
/// Text drawn on the tab strip (inactive tabs, space headers, the caption): the theme's frame text, else the normal text.
pub fn strip_text() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.frame_text), None => text() } } }
/// Quiet text and accents on the tab strip, readable on an added theme's frame.
pub fn strip_muted() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.strip_muted), None => muted() } } }
pub fn strip_accent() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.strip_accent), None => accent() } } }
/// The tab strip itself and a hovered item on it: an added theme's own frame colour, else the normal panel.
pub fn strip() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.panel), None => panel() } } }
pub fn strip_hover() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.strip_hover), None => hover() } } }
/// Text on the selected tab: the theme's selected-tab text, else the normal text.
pub fn selected_text() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.selected_text), None => text() } } }
/// Glyphs inside the address field (site info, reader, star) and its accent text: readable on the field (3:1); built-in themes unchanged.
pub fn field_muted() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(field_tone(crate::themes::mix(i.mapped.input_text, i.mapped.input, 0.35), i.mapped.input, i.mapped.input_text)), None => muted() } } }
pub fn field_accent() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(field_tone(i.mapped.accent, i.mapped.input, i.mapped.input_text)), None => accent() } } }
fn field_tone(c: u32, bg: u32, text: u32) -> u32 { let mut x = c; for k in 1..=10 { if crate::themes::contrast(x, bg) >= 3.0 { break; } x = crate::themes::mix(c, text, k as f32 / 10.0); } x }
/// Text in the address field: the theme's field text, else the normal text.
pub fn input_text() -> u32 { unsafe { match imported_colours() { Some(i) => crate::rgb(i.mapped.input_text), None => text() } } }
/// Paints an imported theme's frame (colour, header image, toolbar band) over the top of the window; false without one.
/// The composed pixels are kept until the size, the band or the scale changes.
pub unsafe fn paint_band(dc: Obj, width: i32, height: i32, toolbar_top: i32, toolbar_bottom: i32, left: i32, scale: f32) -> bool {
    unsafe {
        if private() { return false; } // private windows are always plain black (no header image)
        let Some(i) = (*(&raw mut IMPORTED)).as_mut() else { return false };
        if width <= 0 || height <= 0 { return true; }
        let key = (width, height, toolbar_top, toolbar_bottom, left, scale.to_bits());
        if i.band.as_ref().is_none_or(|b| b.0 != key) {
            let mut px = crate::themes::compose(&i.mapped, &i.theme, i.image.as_ref(), width, height, toolbar_top, toolbar_bottom, scale);
            if left > 0 { // Beside the sidebar the band starts where the toolbar does, so the sidebar is one colour from top to bottom
                let frame = crate::themes::compose(&i.mapped, &i.theme, i.image.as_ref(), width, height, toolbar_top, toolbar_top, scale);
                for (row, plain) in px.chunks_mut(width as usize).zip(frame.chunks(width as usize)) { let n = (left as usize).min(row.len()); row[..n].copy_from_slice(&plain[..n]); }
            }
            i.band = Some((key, px));
        }
        let px = &i.band.as_ref().unwrap().1;
        #[repr(C)] struct Header { size: u32, width: i32, height: i32, planes: u16, bits: u16, compression: u32, image: u32, xppm: i32, yppm: i32, used: u32, important: u32 }
        #[link(name = "gdi32")] unsafe extern "system" { fn SetDIBitsToDevice(dc: Obj, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u32, info: *const Header, usage: u32) -> i32; }
        let h = Header { size: 40, width, height: -height, planes: 1, bits: 32, compression: 0, image: 0, xppm: 0, yppm: 0, used: 0, important: 0 };
        SetDIBitsToDevice(dc, 0, 0, width as u32, height as u32, 0, 0, 0, height as u32, px.as_ptr(), &h, 0);
        true
    }
}

// Private windows (owner, 2026-12-05: "make the theme black instead of the purple"): one neutral black palette whatever theme
// is chosen, so a private window is always recognisable; added themes' colours and header images do not apply there.
// White on the grey fill is 9.7:1; the near-white accent marks focus, glyphs and the selection outline.
static mut PRIVATE: bool = false;
pub fn set_private(on: bool) { unsafe { PRIVATE = on; } }
fn private() -> bool { unsafe { PRIVATE } }
const PRIVATE_BLACK: Palette = Palette { app: 0x050505, panel: 0x0B0B0C, surface: 0x161618, input: 0x1A1A1D, text: 0xF2F2F3, muted: 0xA1A1AA, accent: 0xE4E4E7, fill: 0x3F3F46, line: 0x2A2A2E, disabled: 0x4A4A50, fill_hover: 0x4C4C55, fill_pressed: 0x333339, hover: 0x202023, pressed: 0x2A2A2E, selected: 0x26262A, highlight: 0x151517 };
// An added theme's own text/field colours, except in private windows (which use PRIVATE_BLACK throughout).
unsafe fn imported_colours() -> Option<&'static Imported> { unsafe { if private() { None } else { (*(&raw const IMPORTED)).as_deref() } } }
// The frame's panel and window colours as 0xRRGGBB (the glass pass keys on the same panel colour).
fn panel_hex() -> u32 { p().panel }
fn app_hex() -> u32 { p().app }

// Windows COLORREF values for GDI.
pub fn app_bg() -> u32 { crate::rgb(app_hex()) }
pub fn panel() -> u32 { crate::rgb(panel_hex()) }
pub fn surface() -> u32 { crate::rgb(p().surface) }
pub fn input() -> u32 { crate::rgb(p().input) }
pub fn text() -> u32 { crate::rgb(p().text) }
pub fn muted() -> u32 { crate::rgb(p().muted) }
pub fn accent() -> u32 { crate::rgb(p().accent) }
pub fn line() -> u32 { crate::rgb(p().line) }
pub fn disabled() -> u32 { crate::rgb(p().disabled) }
// WPF AccentFillBrush and its hover/pressed shades; HoverBrush, PressedBrush, SelectedBrush, HighlightBrush.
pub fn fill() -> u32 { crate::rgb(p().fill) }
pub fn accent_hover() -> u32 { crate::rgb(p().fill_hover) }
pub fn accent_pressed() -> u32 { crate::rgb(p().fill_pressed) }
pub fn hover() -> u32 { crate::rgb(p().hover) }
pub fn pressed() -> u32 { crate::rgb(p().pressed) }
pub fn selected() -> u32 { crate::rgb(p().selected) }
pub fn highlight() -> u32 { crate::rgb(p().highlight) }
// CSS colours for the new tab page.
pub fn css() -> [(&'static str, String); 8] {
    let h = |v: u32| format!("#{v:06X}");
    [("{CBG}", h(p().app)), ("{CFG}", h(p().text)), ("{CLINE}", h(p().line)), ("{CFIELD}", h(p().surface)), ("{CFOCUS}", h(p().fill)), ("{CSCHEME}", (if dark() { "dark" } else { "light" }).into()), ("{CACCENT}", h(p().accent)), ("{CMUTED}", h(p().muted))]
}

// The address field's background brush, kept until the theme changes.
pub fn edit_brush() -> Obj {
    unsafe { if EDIT_BRUSH.is_null() { EDIT_BRUSH = crate::CreateSolidBrush(input()); } EDIT_BRUSH }
}
unsafe fn dwm_module()->Obj{unsafe{let name=wide("dwmapi.dll");let loaded=crate::GetModuleHandleW(name.as_ptr());if loaded.is_null(){crate::LoadLibraryW(name.as_ptr())}else{loaded}}}

// Title bar to match: dark mode frame for Midnight, the panel colour as caption (dwmapi loaded at run time).
pub unsafe fn frame(window: Obj) {
    unsafe {
        let dwm = crate::GetProcAddress(dwm_module(), b"DwmSetWindowAttribute\0".as_ptr());
        if dwm.is_null() { return; }
        let set: unsafe extern "system" fn(Obj, u32, *const std::ffi::c_void, u32) -> i32 = std::mem::transmute(dwm);
        let dark = dark() as i32; set(window, 20, &dark as *const i32 as *const std::ffi::c_void, 4);
        // Rounded corners on every Raijin window and panel, borderless ones included (Windows 11 squares those by default; rounded shapes stay).
        let round = 2i32; set(window, 33, &round as *const i32 as *const std::ffi::c_void, 4); // DWMWA_WINDOW_CORNER_PREFERENCE: DWMWCP_ROUND
        // Frosted glass: the system caption band keeps its default (transparent) fill, so the whole glass strip is one tinted backdrop; an opaque caption colour left a lighter stripe where it met the translucent rest of the strip.
        let caption = if glass_theme() && !crate::fullscreen::active() { 0xFFFF_FFFF } else { panel() }; set(window, 35, &caption as *const u32 as *const std::ffi::c_void, 4);
        let words = strip_text(); set(window, 36, &words as *const u32 as *const std::ffi::c_void, 4);
        // Rounded window corners and the thin theme-coloured border (WPF: CornerRadius 12 around a 1 px LineBrush border); Windows 11 only, ignored elsewhere.
        let round: u32 = if crate::fullscreen::active(){1}else{2}; set(window, 33, &round as *const u32 as *const std::ffi::c_void, 4); // Fullscreen has no rounded screen-edge cutouts.
        let border = if crate::fullscreen::active(){0xFFFFFFFE}else{line()}; set(window, 34, &border as *const u32 as *const std::ffi::c_void, 4); // DWMWA_BORDER_COLOR / COLOR_NONE
    }
}

#[cfg(test)] mod tests {
    // WCAG relative luminance contrast, as the WPF palette promises (AA: 4.5 for body text).
    fn lum(c: u32) -> f64 { let ch = |v: u32| { let s = v as f64 / 255.0; if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } }; 0.2126 * ch(c >> 16 & 255) + 0.7152 * ch(c >> 8 & 255) + 0.0722 * ch(c & 255) }
    fn contrast(a: u32, b: u32) -> f64 { let (x, y) = (lum(a), lum(b)); (x.max(y) + 0.05) / (x.min(y) + 0.05) }
    #[test] fn every_palette_keeps_text_readable() {
        for p in super::PALETTES.iter().chain([&super::PRIVATE_BLACK]) {
            for bg in [p.app, p.panel, p.surface, p.input] { assert!(contrast(p.text, bg) >= 4.5, "{:06X} on {bg:06X}", p.text); assert!(contrast(p.muted, bg) >= 4.5 || bg == p.input, "{:06X} on {bg:06X}", p.muted); }
            assert!(contrast(p.accent, p.surface) >= 3.0);
        }
    }
}

// Frosted glass: Windows 11's acrylic backdrop behind the frame's glass area (title strip, or the vertical sidebar), where the
// window lets it show. Child windows (the address field, pages) stay opaque. Without the backdrop (older Windows) the theme
// is the same palette, solid.
static mut GLASS: bool = false;
pub fn glass() -> bool { unsafe { GLASS } }
#[repr(C)] struct Margins { left: i32, right: i32, top: i32, bottom: i32 }
pub unsafe fn backdrop(window: Obj, left: i32, top: i32) {
    unsafe {
        let dwm = dwm_module();
        let set = crate::GetProcAddress(dwm, b"DwmSetWindowAttribute\0".as_ptr()); let extend = crate::GetProcAddress(dwm, b"DwmExtendFrameIntoClientArea\0".as_ptr());
        if set.is_null() || extend.is_null() { GLASS = false; return; }
        let set: unsafe extern "system" fn(Obj, u32, *const std::ffi::c_void, u32) -> i32 = std::mem::transmute(set);
        let extend: unsafe extern "system" fn(Obj, *const Margins) -> i32 = std::mem::transmute(extend);
        let want = glass_theme()&&!crate::fullscreen::active(); let kind: i32 = if !want { 1 } else { 2 }; // DWMSBT_TABBEDWINDOW (Mica Alt, made for tab strips: more of the wallpaper's colour) for Storm glass, DWMSBT_MAINWINDOW (Mica) for Frosted glass / auto
        let ok = set(window, 38, &kind as *const i32 as *const std::ffi::c_void, 4) >= 0; // DWMWA_SYSTEMBACKDROP_TYPE (Windows 11 22H2+)
        GLASS = want && ok;
        let m = if GLASS { Margins { left, right: 0, top, bottom: 0 } } else { Margins { left: 0, right: 0, top: 0, bottom: 0 } };
        extend(window, &m);
        // Keep WS_CAPTION: Windows needs it for compositor-driven minimize/maximize transitions. The custom frame handles
        // non-client painting instead of changing the window's shell identity when the theme changes.
    }
}
// After painting into a 32-bit top-down bitmap: the glass area's own panel colour becomes tinted glass (premultiplied alpha);
// everything drawn on it, and everything else, stays opaque.
pub unsafe fn glass_pass(bits: *mut u32, width: i32, height: i32, area: (i32, i32, i32, i32)) {
    unsafe {
        if bits.is_null() { return; }
        let key = panel_hex() & 0xFFFFFF; // 0x00RRGGBB as a DIB pixel without alpha
        let a: u32 = 0xD8; // 85 % tint for Frosted glass (meets the solid toolbar without a visible step); Storm glass lets more of the wallpaper through
        let tint = (((key >> 16 & 0xFF) * a / 255) << 16) | (((key >> 8 & 0xFF) * a / 255) << 8) | ((key & 0xFF) * a / 255) | a << 24;
        let px = std::slice::from_raw_parts_mut(bits, (width * height).max(0) as usize);
        let (l, t, r, b) = area;
        // Only the glass rows: Windows honours alpha only where the frame is extended into the client area (the glass strip), so the
        // rest of the bitmap needs no pass (it was the whole window before: about 20 times the pixels on every glass-theme paint).
        for y in t.max(0)..b.min(height) { for x in 0..width {
            let i = (y * width + x) as usize; let c = px[i] & 0xFFFFFF;
            px[i] = if x >= l && x < r && y >= t && y < b && c == key { tint } else { c | 0xFF00_0000 };
        } }
    }
}
// The frame's off-screen bitmap: a 32-bit top-down DIB (its pixels are returned for the glass pass).
pub unsafe fn frame_bitmap(dc: Obj, width: i32, height: i32) -> (Obj, *mut u32) {
    unsafe {
        #[repr(C)] struct Header { size: u32, width: i32, height: i32, planes: u16, bits: u16, compression: u32, image: u32, xppm: i32, yppm: i32, used: u32, important: u32, colors: u32 }
        #[link(name = "gdi32")] unsafe extern "system" { fn CreateDIBSection(dc: Obj, info: *const std::ffi::c_void, usage: u32, bits: *mut *mut u32, section: Obj, offset: u32) -> Obj; }
        let h = Header { size: 40, width: width.max(1), height: -height.max(1), planes: 1, bits: 32, compression: 0, image: 0, xppm: 0, yppm: 0, used: 0, important: 0, colors: 0 };
        let mut bits: *mut u32 = null_mut(); let b = CreateDIBSection(dc, &h as *const Header as *const std::ffi::c_void, 0, &mut bits, null_mut(), 0);
        if b.is_null() { (crate::CreateCompatibleBitmap(dc, width, height), null_mut()) } else { (b, bits) }
    }
}
