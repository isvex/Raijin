//! Imported browser themes (owner request 2026-11-17): Chrome Web Store, Edge Add-ons and Firefox Add-ons themes, added with the store's
//! "Add to Raijin" button and applied to Raijin's own frame as faithfully as its layout allows.
//! A theme is data only: colours and images, never code. Only `manifest.json` and the images it names are read from the package (in
//! memory, size-bounded); images are decoded by Windows Imaging Component and must stay within MAX_PIXELS. Each theme is stored per
//! profile in `Themes\<id>\` as Raijin's own normalised `theme.json` plus the original image files; `Themes\active.txt` names the one in
//! use. Mapping: the store's frame colour paints the tab strip, its toolbar colour the toolbar band and the selected tab, the address
//! field its field colour; text keeps WCAG AA contrast (an unreadable pair is corrected). Header images are drawn as the browsers do:
//! Firefox right-aligned across the whole top, Chrome tiled from the left over the tab strip (DPI-scaled), with the toolbar on top.
use crate::json::{self, Value};
use std::path::{Path, PathBuf};

pub const MAX_THEMES: usize = 8;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba { pub r: u8, pub g: u8, pub b: u8, pub a: f32 }
impl Rgba {
    pub fn rgb(self) -> u32 { (self.r as u32) << 16 | (self.g as u32) << 8 | self.b as u32 }
    fn from(c: u32) -> Self { Self { r: (c >> 16) as u8, g: (c >> 8) as u8, b: c as u8, a: 1.0 } }
}

/// The theme colours Raijin uses (store names in comments). Missing ones are derived when mapping.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Colors {
    pub frame: Option<Rgba>,        // frame (Chrome, Firefox; Firefox legacy accentcolor)
    pub frame_text: Option<Rgba>,   // tab_background_text (both; Firefox legacy textcolor)
    pub toolbar: Option<Rgba>,      // toolbar
    pub toolbar_text: Option<Rgba>, // toolbar_text / tab_text / bookmark_text
    pub field: Option<Rgba>,        // omnibox_background (Chrome) / toolbar_field (Firefox)
    pub field_text: Option<Rgba>,   // omnibox_text / toolbar_field_text
    pub field_border: Option<Rgba>, // toolbar_field_border (Firefox)
    pub page: Option<Rgba>,         // ntp_background
    pub popup: Option<Rgba>,        // popup (Firefox)
    pub popup_text: Option<Rgba>,   // popup_text (Firefox)
    pub accent: Option<Rgba>,       // tab_line / popup_highlight / toolbar_field_focus (Firefox)
    pub selected_tab: Option<Rgba>, // tab_selected (Firefox)
    pub selected_text: Option<Rgba>, // tab_text: the selected tab's text (both)
    pub icons: Option<Rgba>,        // icons (Firefox) / toolbar_button_icon (Chrome)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String, pub name: String, pub source: String,
    pub colors: Colors,
    /// Header image file (in the theme's folder) and how it is laid out: Firefox right-aligned and not tiled, Chrome tiled from the left.
    pub frame_image: Option<String>, pub align_right: bool, pub tile: bool, pub firefox: bool,
}

// --- Colours -----------------------------------------------------------------------------------------------------------------------
const NAMED: [(&str, u32); 22] = [("black", 0x000000), ("white", 0xFFFFFF), ("red", 0xFF0000), ("green", 0x008000), ("blue", 0x0000FF), ("yellow", 0xFFFF00), ("orange", 0xFFA500), ("purple", 0x800080), ("pink", 0xFFC0CB), ("gray", 0x808080), ("grey", 0x808080), ("silver", 0xC0C0C0), ("navy", 0x000080), ("teal", 0x008080), ("maroon", 0x800000), ("olive", 0x808000), ("lime", 0x00FF00), ("aqua", 0x00FFFF), ("cyan", 0x00FFFF), ("fuchsia", 0xFF00FF), ("magenta", 0xFF00FF), ("darkgray", 0xA9A9A9)];
/// A theme colour: CSS (#rgb, #rgba, #rrggbb, #rrggbbaa, rgb()/rgba() with commas or spaces and "/ alpha", a few names, transparent) or a JSON array [r, g, b(, a)].
pub fn color(v: &Value) -> Option<Rgba> {
    if let Some(a) = v.arr() {
        let n: Vec<f64> = a.iter().filter_map(Value::num).collect();
        if n.len() != a.len() || !(3..=4).contains(&n.len()) { return None; }
        let c = |x: f64| x.clamp(0.0, 255.0).round() as u8;
        return Some(Rgba { r: c(n[0]), g: c(n[1]), b: c(n[2]), a: n.get(3).map_or(1.0, |x| x.clamp(0.0, 1.0) as f32) });
    }
    let s = v.str()?.trim().to_ascii_lowercase();
    if s.len() > 64 { return None; }
    if s == "transparent" { return Some(Rgba { r: 0, g: 0, b: 0, a: 0.0 }); }
    if let Some(&(_, c)) = NAMED.iter().find(|(n, _)| *n == s) { return Some(Rgba::from(c)); }
    if let Some(h) = s.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        let d = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        let (r, g, b, a) = match h.len() {
            3 | 4 => { let x = |i: usize| d(i, 1).map(|v| v * 17); (x(0)?, x(1)?, x(2)?, if h.len() == 4 { x(3)? } else { 255 }) }
            6 | 8 => (d(0, 2)?, d(2, 2)?, d(4, 2)?, if h.len() == 8 { d(6, 2)? } else { 255 }),
            _ => return None,
        };
        return Some(Rgba { r, g, b, a: a as f32 / 255.0 });
    }
    if let Some(inner) = s.strip_prefix("hsla(").or_else(|| s.strip_prefix("hsl(")).and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split([',', ' ', '/']).map(str::trim).filter(|p| !p.is_empty()).collect();
        if !(3..=4).contains(&parts.len()) { return None; }
        let h = parts[0].trim_end_matches("deg").parse::<f64>().ok()?.rem_euclid(360.0) / 360.0;
        let pct = |p: &str| -> Option<f64> { Some((p.strip_suffix('%')?.parse::<f64>().ok()? / 100.0).clamp(0.0, 1.0)) };
        let (sat, l) = (pct(parts[1])?, pct(parts[2])?);
        let q = if l < 0.5 { l * (1.0 + sat) } else { l + sat - l * sat }; let p2 = 2.0 * l - q;
        let hue = |mut t: f64| { if t < 0.0 { t += 1.0 } if t > 1.0 { t -= 1.0 } if t < 1.0 / 6.0 { p2 + (q - p2) * 6.0 * t } else if t < 0.5 { q } else if t < 2.0 / 3.0 { p2 + (q - p2) * (2.0 / 3.0 - t) * 6.0 } else { p2 } };
        let ch = |v: f64| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        let a = match parts.get(3) { Some(x) => if let Some(pc) = x.strip_suffix('%') { (pc.parse::<f64>().ok()? / 100.0).clamp(0.0, 1.0) as f32 } else { x.parse::<f64>().ok()?.clamp(0.0, 1.0) as f32 }, None => 1.0 };
        return Some(Rgba { r: ch(hue(h + 1.0 / 3.0)), g: ch(hue(h)), b: ch(hue(h - 1.0 / 3.0)), a });
    }
    let inner = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb("))?.strip_suffix(')')?;
    let parts: Vec<&str> = inner.split([',', ' ', '/']).map(str::trim).filter(|p| !p.is_empty()).collect();
    if !(3..=4).contains(&parts.len()) { return None; }
    let chan = |p: &str| -> Option<u8> { if let Some(pc) = p.strip_suffix('%') { Some((pc.parse::<f64>().ok()?.clamp(0.0, 100.0) * 2.55).round() as u8) } else { Some(p.parse::<f64>().ok()?.clamp(0.0, 255.0).round() as u8) } };
    let alpha = |p: &str| -> Option<f32> { if let Some(pc) = p.strip_suffix('%') { Some((pc.parse::<f64>().ok()? / 100.0).clamp(0.0, 1.0) as f32) } else { Some(p.parse::<f64>().ok()?.clamp(0.0, 1.0) as f32) } };
    Some(Rgba { r: chan(parts[0])?, g: chan(parts[1])?, b: chan(parts[2])?, a: match parts.get(3) { Some(p) => alpha(p)?, None => 1.0 } })
}

fn lum(c: u32) -> f64 { let ch = |v: u32| { let s = v as f64 / 255.0; if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } }; 0.2126 * ch(c >> 16 & 255) + 0.7152 * ch(c >> 8 & 255) + 0.0722 * ch(c & 255) }
pub fn contrast(a: u32, b: u32) -> f64 { let (x, y) = (lum(a), lum(b)); (x.max(y) + 0.05) / (x.min(y) + 0.05) }
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| { let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32); ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << s };
    ch(16) | ch(8) | ch(0)
}
/// A colour drawn over another (alpha flattened), as the browsers show a translucent toolbar or field over the frame.
fn over(c: Rgba, base: u32) -> u32 { mix(base, c.rgb(), c.a) }
/// The theme's text if it is readable on `bg`, else the more readable of black and white.
fn readable(text: Option<u32>, bg: u32, need: f64) -> u32 {
    if let Some(t) = text && contrast(t, bg) >= need { return t; }
    let best = if contrast(0x000000, bg) >= contrast(0xFFFFFF, bg) { 0x000000 } else { 0xFFFFFF };
    match text { Some(t) => { let mut c = t; for i in 1..=10 { c = mix(t, best, i as f32 / 10.0); if contrast(c, bg) >= need { break; } } c } None => if best == 0 { 0x1A1A1A } else { 0xF5F5F5 } }
}
fn saturation(c: u32) -> f32 { let (r, g, b) = ((c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32); let (mx, mn) = (r.max(g).max(b), r.min(g).min(b)); if mx == 0.0 { 0.0 } else { (mx - mn) / mx } }

/// Raijin's palette for a theme (crate::theme::Palette fields in order) plus the colours only imported themes have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapped {
    pub app: u32, pub panel: u32, pub surface: u32, pub input: u32, pub text: u32, pub muted: u32, pub accent: u32, pub fill: u32, pub line: u32, pub disabled: u32,
    pub fill_hover: u32, pub fill_pressed: u32, pub hover: u32, pub pressed: u32, pub selected: u32, pub highlight: u32,
    pub frame_text: u32, pub toolbar: u32, pub toolbar_alpha: f32, pub input_text: u32, pub dark: bool, pub selected_text: u32, pub dialog: u32, pub strip_hover: u32, pub strip_muted: u32, pub strip_accent: u32,
}
pub fn map(t: &Theme) -> Mapped {
    let c = &t.colors;
    // Chrome's defaults for anything a theme leaves out (light frame, white toolbar); Firefox's when the theme is a Firefox one.
    let frame = c.frame.map(|f| over(f, 0xFFFFFF)).unwrap_or(if t.firefox { 0xF0F0F4 } else { 0xDEE1E6 });
    let frame_text = readable(c.frame_text.map(|x| x.rgb()), frame, 4.5);
    // Firefox draws a missing toolbar colour as a light veil over the header image; Chrome uses white.
    let (toolbar_c, toolbar_alpha) = match c.toolbar { Some(x) => (x.rgb(), x.a), None if t.firefox && t.frame_image.is_some() => (mix(frame, if lum(frame) < 0.25 { 0xFFFFFF } else { 0x000000 }, 0.08), 0.55), None => (if t.firefox { mix(frame, 0xFFFFFF, 0.6) } else { 0xFFFFFF }, 1.0) };
    let toolbar = over(Rgba { a: toolbar_alpha, ..Rgba::from(toolbar_c) }, frame);
    let text = readable(c.toolbar_text.map(|x| x.rgb()).or(c.field_text.map(|x| x.rgb())), toolbar, 4.5);
    let dark = lum(toolbar) < 0.18;
    let selected = c.selected_tab.map(|x| over(x, frame)).unwrap_or(toolbar);
    let selected_text = readable(c.selected_text.map(|x| x.rgb()).or(Some(text)), selected, 4.5);
    let input = c.field.map(|x| over(x, toolbar)).unwrap_or(if dark { mix(toolbar, 0xFFFFFF, 0.08) } else { mix(toolbar, 0x000000, 0.06) });
    let input_text = readable(c.field_text.map(|x| x.rgb()).or(Some(text)), input, 4.5);
    let app = c.page.map(|x| over(x, toolbar)).unwrap_or(toolbar);
    let surface = c.popup.map(|x| over(x, toolbar)).unwrap_or(toolbar);
    let line = c.field_border.map(|x| over(x, toolbar)).filter(|l| contrast(*l, toolbar) > 1.1).unwrap_or(mix(toolbar, text, 0.18));
    let muted = readable(Some(mix(text, toolbar, 0.32)), toolbar, 4.5);
    // Accent: the theme's own highlight, else its most colourful surface; kept visible on the toolbar (3:1).
    let candidate = c.accent.map(|x| x.rgb()).or_else(|| [Some(frame), c.icons.map(|x| x.rgb()), Some(app), Some(toolbar)].into_iter().flatten().filter(|x| saturation(*x) > 0.35).max_by(|a, b| saturation(*a).total_cmp(&saturation(*b))))
        .unwrap_or(if dark { 0x33E1FF } else { 0x0A7490 }); // a colourless theme (Just Black): Raijin's own accent, so switches and focus stay visible
    let mut accent = candidate; for i in 1..=10 { if contrast(accent, toolbar) >= 3.0 { break; } accent = mix(candidate, text, i as f32 / 10.0); }
    // Filled buttons always carry white text: the fill is the accent darkened until that text reads at AA.
    let mut fill = candidate; for i in 1..=10 { if contrast(0xFFFFFF, fill) >= 4.5 { break; } fill = mix(candidate, 0x000000, i as f32 / 12.0); }
    // The text, muted and accent colours are chosen for the toolbar, but pages, cards and dialogs (the theme's other backgrounds) use them too:
    // a background they cannot be read on (a dark frame with a light toolbar, as many themes have) moves toward the toolbar until they can.
    let legible = |bg: u32| { let mut x = bg; for i in 1..=10 { if contrast(text, x) >= 4.5 && contrast(muted, x) >= 3.0 && contrast(accent, x) >= 2.5 { break; } x = mix(bg, toolbar, i as f32 / 10.0); } x };
    let on_frame = |c: u32, least: f64| { let mut x = c; for i in 1..=10 { if contrast(x, frame) >= least { break; } x = mix(c, frame_text, i as f32 / 10.0); } x };
    let (app, surface, dialog) = (legible(app), legible(surface), legible(frame));
    let toward = if dark { 0xFFFFFF } else { 0x000000 };
    Mapped {
        app, panel: frame, surface, input, text, muted, accent, fill, line, disabled: mix(text, toolbar, 0.6),
        fill_hover: mix(fill, toward, 0.10), fill_pressed: mix(fill, toward, 0.20), hover: mix(dialog, text, 0.10), pressed: mix(dialog, text, 0.16), dialog, strip_hover: mix(frame, frame_text, 0.10), strip_muted: on_frame(mix(frame, frame_text, 0.65), 3.0), strip_accent: on_frame(accent, 2.5),
        selected, highlight: mix(accent, surface, 0.78), frame_text, toolbar, toolbar_alpha, input_text, dark, selected_text,
    }
}

// --- Manifests ---------------------------------------------------------------------------------------------------------------------
/// A Chrome or Edge theme from its manifest (`theme.colors`, `theme.images.theme_frame`). None when the manifest is not a theme.
pub fn from_chrome(m: &Value, id: &str, source: &str) -> Option<Theme> {
    let th = m.get("theme")?; let cs = th.get("colors");
    let g = |k: &str| cs.and_then(|c| c.get(k)).and_then(color).filter(|c| c.a >= 0.05); // a transparent colour means "not set"
    let colors = Colors {
        frame: g("frame"), frame_text: g("tab_background_text"), toolbar: g("toolbar"), selected_text: g("tab_text"),
        toolbar_text: g("toolbar_text").or(g("tab_text")).or(g("bookmark_text")), field: g("omnibox_background"), field_text: g("omnibox_text"),
        field_border: None, page: g("ntp_background"), popup: None, popup_text: None, accent: None, selected_tab: None, icons: g("toolbar_button_icon"),
    };
    let frame_image = th.get("images").and_then(|i| i.get("theme_frame")).and_then(Value::str).and_then(safe_relative);
    Some(Theme { id: id.into(), name: name(m), source: source.into(), colors, frame_image, align_right: false, tile: true, firefox: false })
}
/// A Firefox static theme from its manifest (`theme.colors`, `theme.images.theme_frame` or legacy headerURL, `theme.properties`).
pub fn from_firefox(m: &Value, id: &str) -> Option<Theme> {
    let th = m.get("theme")?; let cs = th.get("colors");
    let g = |k: &str| cs.and_then(|c| c.get(k)).and_then(color).filter(|c| c.a >= 0.05); // a transparent colour means "not set"
    let colors = Colors {
        frame: g("frame").or(g("accentcolor")), frame_text: g("tab_background_text").or(g("textcolor")), toolbar: g("toolbar"), selected_text: g("tab_text"),
        toolbar_text: g("toolbar_text").or(g("tab_text")).or(g("bookmark_text")), field: g("toolbar_field"), field_text: g("toolbar_field_text"),
        field_border: g("toolbar_field_border"), page: g("ntp_background"), popup: g("popup"), popup_text: g("popup_text"),
        accent: g("tab_line").or(g("toolbar_field_border_focus")).or(g("popup_highlight").filter(|c| c.a >= 0.5)), selected_tab: g("tab_selected"), icons: g("icons"),
    };
    let images = th.get("images");
    let frame_image = images.and_then(|i| i.get("theme_frame").or_else(|| i.get("headerURL"))).and_then(Value::str)
        .or_else(|| images.and_then(|i| i.get("additional_backgrounds")).and_then(Value::arr).and_then(|a| a.first()).and_then(Value::str)).and_then(safe_relative);
    let props = th.get("properties");
    let first = |k: &str| props.and_then(|p| p.get(k)).and_then(Value::arr).and_then(|a| a.first()).and_then(Value::str).unwrap_or("");
    let align_right = !first("additional_backgrounds_alignment").contains("left");
    let tile = matches!(first("additional_backgrounds_tiling"), "repeat" | "repeat-x");
    Some(Theme { id: id.into(), name: name(m), source: "Firefox Add-ons".into(), colors, frame_image, align_right, tile, firefox: true })
}
fn name(m: &Value) -> String {
    let n = m.get("name").and_then(Value::str).unwrap_or("Theme");
    let n = if n.starts_with("__MSG_") { "Theme" } else { n };
    let clean: String = n.chars().filter(|c| !c.is_control()).take(60).collect();
    if clean.trim().is_empty() { "Theme".into() } else { clean.trim().into() }
}
/// A package-relative image path: no absolute paths, no "..", only png/jpg/jpeg (what the browsers' static themes use and WIC decodes).
fn safe_relative(p: &str) -> Option<String> {
    let p = p.trim_start_matches("./").replace('\\', "/");
    let lower = p.to_ascii_lowercase();
    (p.len() <= 200 && !p.starts_with('/') && !p.contains(':') && !p.split('/').any(|s| s == ".." || s.is_empty()) && (lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg"))).then_some(p)
}

// --- Packages and storage ----------------------------------------------------------------------------------------------------------
/// Reads a theme from a package's zip bytes (a CRX's zip part or a Firefox XPI): the manifest, then only the image it names.
/// Returns the theme and its image bytes. Err when the package is not a theme.
pub fn from_package(zip: &[u8], id: &str, source: &str, firefox: bool) -> Result<(Theme, Option<Vec<u8>>), String> {
    let entries = crate::zip::entries(zip)?;
    let find = |name: &str| entries.iter().find(|e| !e.dir && e.name.trim_start_matches("./") == name);
    let manifest = find("manifest.json").ok_or("The package has no manifest.")?;
    let text = crate::zip::read(zip, manifest)?;
    let m = json::parse(String::from_utf8_lossy(&text).trim_start_matches('\u{FEFF}')).ok_or("The theme's manifest is not readable.")?;
    let mut theme = if firefox { from_firefox(&m, id) } else { from_chrome(&m, id, source) }.ok_or("This item is not a theme.")?;
    // A localised name (__MSG_key__): the package's own messages for its default locale, then English.
    if let Some(key) = m.get("name").and_then(Value::str).and_then(|n| n.strip_prefix("__MSG_")).and_then(|n| n.strip_suffix("__")) {
        let locale = m.get("default_locale").and_then(Value::str).unwrap_or("en");
        for loc in [locale, "en", "en_US"] {
            let Some(e) = find(&format!("_locales/{loc}/messages.json")) else { continue };
            let Ok(b) = crate::zip::read(zip, e) else { continue };
            let Some(msgs) = json::parse(String::from_utf8_lossy(&b).trim_start_matches('\u{FEFF}')) else { continue };
            let entry = if let Value::Obj(o) = &msgs { o.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v) } else { None };
            if let Some(text) = entry.and_then(|v| v.get("message")).and_then(Value::str) { let c: String = text.chars().filter(|c| !c.is_control()).take(60).collect(); if !c.trim().is_empty() { theme.name = c.trim().into(); break; } }
        }
    }
    let image = match &theme.frame_image { Some(p) => match find(p) { Some(e) => { let b = crate::zip::read(zip, e)?; (b.len() as u64 <= MAX_IMAGE_BYTES).then_some(b) } None => None }, None => None };
    Ok((theme, image))
}
pub fn root(data: &Path) -> PathBuf { data.join("Themes") }
fn folder_name(id: &str) -> String { id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(80).collect() }
fn to_json(t: &Theme) -> String {
    let c = &t.colors;
    let col = |k: &str, v: Option<Rgba>| v.map(|x| format!("{}:[{},{},{},{}]", json::quote(k), x.r, x.g, x.b, x.a));
    let cols: Vec<String> = [col("frame", c.frame), col("frame_text", c.frame_text), col("toolbar", c.toolbar), col("toolbar_text", c.toolbar_text), col("field", c.field), col("field_text", c.field_text), col("field_border", c.field_border), col("page", c.page), col("popup", c.popup), col("popup_text", c.popup_text), col("accent", c.accent), col("selected_tab", c.selected_tab), col("selected_text", c.selected_text), col("icons", c.icons)].into_iter().flatten().collect();
    format!("{{\"schema\":1,\"id\":{},\"name\":{},\"source\":{},\"firefox\":{},\"alignRight\":{},\"tile\":{},\"image\":{},\"colors\":{{{}}}}}", json::quote(&t.id), json::quote(&t.name), json::quote(&t.source), t.firefox, t.align_right, t.tile, t.frame_image.as_ref().map_or("null".into(), |_| json::quote("header")), cols.join(","))
}
fn from_json(v: &Value, folder: &Path) -> Option<Theme> {
    let cs = v.get("colors")?; let g = |k: &str| cs.get(k).and_then(color);
    let s = |k: &str| v.get(k).and_then(Value::str).map(str::to_string);
    let image = v.get("image").and_then(Value::str).filter(|_| folder.join("header").is_file()).map(str::to_string);
    Some(Theme { id: s("id")?, name: s("name")?, source: s("source")?, firefox: v.get("firefox")?.bool()?, align_right: v.get("alignRight")?.bool()?, tile: v.get("tile")?.bool()?, frame_image: image,
        colors: Colors { frame: g("frame"), frame_text: g("frame_text"), toolbar: g("toolbar"), toolbar_text: g("toolbar_text"), field: g("field"), field_text: g("field_text"), field_border: g("field_border"), page: g("page"), popup: g("popup"), popup_text: g("popup_text"), accent: g("accent"), selected_tab: g("selected_tab"), selected_text: g("selected_text"), icons: g("icons") } })
}
/// Saves an imported theme (replacing an earlier copy of the same theme) and makes it the active one.
pub fn save(data: &Path, theme: &Theme, image: Option<&[u8]>) -> Result<(), String> {
    let root = root(data); std::fs::create_dir_all(&root).map_err(|_| "Themes could not be saved.")?;
    if list(data).len() >= MAX_THEMES && !list(data).iter().any(|t| t.id == theme.id) { return Err(format!("Raijin keeps up to {MAX_THEMES} added themes; remove one in Settings > Appearance first.")); }
    let dir = root.join(folder_name(&theme.id)); let temp = root.join(format!("{}.partial", folder_name(&theme.id)));
    let _ = std::fs::remove_dir_all(&temp); std::fs::create_dir_all(&temp).map_err(|_| "Themes could not be saved.")?;
    let mut t = theme.clone(); if image.is_none() { t.frame_image = None; }
    let r = (|| { if let Some(b) = image { std::fs::write(temp.join("header"), b)?; } std::fs::write(temp.join("theme.json"), to_json(&t))?; let _ = std::fs::remove_dir_all(&dir); std::fs::rename(&temp, &dir) })();
    if r.is_err() { let _ = std::fs::remove_dir_all(&temp); return Err("Themes could not be saved.".into()); }
    set_active(data, Some(&theme.id))
}
pub fn list(data: &Path) -> Vec<Theme> {
    let mut out: Vec<(std::time::SystemTime, Theme)> = std::fs::read_dir(root(data)).into_iter().flatten().flatten().filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().ends_with(".partial")).filter_map(|e| {
        let text = std::fs::read_to_string(e.path().join("theme.json")).ok()?; let t = from_json(&json::parse(&text)?, &e.path())?;
        Some((e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), t))
    }).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0)); out.into_iter().map(|(_, t)| t).take(MAX_THEMES).collect()
}
pub fn folder(data: &Path, id: &str) -> PathBuf { root(data).join(folder_name(id)) }
pub fn active(data: &Path) -> Option<Theme> { let id = std::fs::read_to_string(root(data).join("active.txt")).ok()?; list(data).into_iter().find(|t| t.id == id.trim()) }
pub fn set_active(data: &Path, id: Option<&str>) -> Result<(), String> {
    let path = root(data).join("active.txt");
    match id { Some(i) => { std::fs::create_dir_all(root(data)).ok(); std::fs::write(path, i).map_err(|_| "The theme choice could not be saved.".into()) } None => { let _ = std::fs::remove_file(path); Ok(()) } }
}
pub fn remove(data: &Path, id: &str) -> Result<(), String> {
    if active(data).is_some_and(|t| t.id == id) { set_active(data, None)?; }
    std::fs::remove_dir_all(folder(data, id)).map_err(|_| "The theme could not be removed.".into())
}

// --- Header image: decoded once with Windows Imaging Component to premultiplied BGRA --------------------------------------------------
pub struct Image { pub width: u32, pub height: u32, pub pixels: Vec<u32> }
type Obj = *mut std::ffi::c_void;
#[repr(C)] struct Guid(u32, u16, u16, [u8; 8]);
const CLSID_WIC: Guid = Guid(0xcacaf262, 0x9370, 0x4615, [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a]);
const IID_WIC: Guid = Guid(0xec5ec8a9, 0xc395, 0x4314, [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70]);
const PBGRA: Guid = Guid(0x6fddc324, 0x4e03, 0x4bfe, [0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9, 0x10]);
#[link(name = "ole32")] unsafe extern "system" { fn CoCreateInstance(clsid: *const Guid, outer: Obj, ctx: u32, iid: *const Guid, out: *mut Obj) -> i32; }
unsafe fn vt(o: Obj, slot: usize) -> *const std::ffi::c_void { unsafe { *(*(o as *const *const *const std::ffi::c_void)).add(slot) } }
unsafe fn release(o: Obj) { unsafe { if !o.is_null() { let f: unsafe extern "system" fn(Obj) -> u32 = std::mem::transmute(vt(o, 2)); f(o); } } }
/// Decodes a PNG/JPEG file (bounded) to premultiplied BGRA pixels. COM must be initialised on the calling thread.
pub fn decode(path: &Path) -> Option<Image> {
    if std::fs::metadata(path).ok()?.len() > MAX_IMAGE_BYTES { return None; }
    unsafe {
        let mut f: Obj = std::ptr::null_mut();
        if CoCreateInstance(&CLSID_WIC, std::ptr::null_mut(), 1, &IID_WIC, &mut f) < 0 || f.is_null() { return None; }
        let name: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
        let mut dec: Obj = std::ptr::null_mut();
        let create: unsafe extern "system" fn(Obj, *const u16, *const Guid, u32, u32, *mut Obj) -> i32 = std::mem::transmute(vt(f, 3)); // CreateDecoderFromFilename
        let ok = create(f, name.as_ptr(), std::ptr::null(), 0x8000_0000, 0, &mut dec) >= 0 && !dec.is_null();
        release(f); if !ok { return None; }
        let mut frame: Obj = std::ptr::null_mut();
        let get: unsafe extern "system" fn(Obj, u32, *mut Obj) -> i32 = std::mem::transmute(vt(dec, 13)); // GetFrame
        let ok = get(dec, 0, &mut frame) >= 0 && !frame.is_null(); release(dec); if !ok { return None; }
        // WICConvertBitmapSource is resolved at run time (the bundled linker has no windowscodecs import library).
        let module = crate::LoadLibraryW(crate::webview::wide("windowscodecs.dll").as_ptr());
        let f = if module.is_null() { std::ptr::null_mut() } else { crate::GetProcAddress(module, b"WICConvertBitmapSource\0".as_ptr()) };
        if f.is_null() { release(frame); return None; }
        let convert: unsafe extern "system" fn(*const Guid, Obj, *mut Obj) -> i32 = std::mem::transmute(f);
        let mut conv: Obj = std::ptr::null_mut();
        let ok = convert(&PBGRA, frame, &mut conv) >= 0 && !conv.is_null(); release(frame); if !ok { return None; }
        let (mut w, mut h) = (0u32, 0u32);
        let size: unsafe extern "system" fn(Obj, *mut u32, *mut u32) -> i32 = std::mem::transmute(vt(conv, 3)); // GetSize
        if size(conv, &mut w, &mut h) < 0 || w == 0 || h == 0 || w as u64 * h as u64 > MAX_PIXELS { release(conv); return None; }
        let mut pixels = vec![0u32; (w * h) as usize];
        let copy: unsafe extern "system" fn(Obj, *const std::ffi::c_void, u32, u32, *mut u8) -> i32 = std::mem::transmute(vt(conv, 7)); // CopyPixels
        let ok = copy(conv, std::ptr::null(), w * 4, w * h * 4, pixels.as_mut_ptr() as *mut u8) >= 0; release(conv);
        ok.then_some(Image { width: w, height: h, pixels })
    }
}

/// The frame's background for an imported theme, composed once per size: the frame colour, the header image (scaled for DPI,
/// placed as the source browser does) and the toolbar band (translucent when the theme's toolbar is). 0x00RRGGBB pixels, top-down.
pub fn compose(m: &Mapped, theme: &Theme, image: Option<&Image>, width: i32, height: i32, toolbar_top: i32, toolbar_bottom: i32, scale: f32) -> Vec<u32> {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let frame = m.panel; let mut px = vec![frame; w * h];
    if let Some(img) = image {
        let s = scale.max(0.5) as f64; let (iw, ih) = ((img.width as f64 * s).round().max(1.0) as usize, (img.height as f64 * s).round().max(1.0) as usize);
        // Chrome tiles its frame image over the tab strip only; Firefox lays its header over the whole top (the toolbar draws over it).
        let bottom = if theme.firefox { h } else { (toolbar_top.max(0) as usize).min(h) };
        let left0: i64 = if theme.align_right { w as i64 - iw as i64 } else { 0 };
        let rows = if theme.tile { bottom } else { bottom.min(ih) };
        for y in 0..rows {
            let sy = ((y % ih) as f64 / s) as usize; let sy = sy.min(img.height as usize - 1);
            for x in 0..w {
                let dx = x as i64 - left0;
                let ix = if theme.tile { dx.rem_euclid(iw as i64) as usize } else if dx < 0 || dx >= iw as i64 { continue } else { dx as usize };
                let sx = ((ix as f64 / s) as usize).min(img.width as usize - 1);
                let p = img.pixels[sy * img.width as usize + sx]; let a = p >> 24;
                if a == 0 { continue; }
                let base = px[y * w + x];
                let blend = |sh: u32| { let src = p >> sh & 255; let dst = base >> sh & 255; (src + dst * (255 - a) / 255).min(255) << sh };
                px[y * w + x] = blend(16) | blend(8) | blend(0);
            }
        }
    }
    let (tt, tb) = ((toolbar_top.max(0) as usize).min(h), (toolbar_bottom.max(0) as usize).min(h));
    let raw = theme.colors.toolbar.map(|c| c.rgb()).unwrap_or(m.toolbar);
    for y in tt..tb { for x in 0..w { let i = y * w + x; px[i] = if m.toolbar_alpha >= 0.999 { m.toolbar } else { mix(px[i], raw, m.toolbar_alpha) }; } }
    px
}

#[cfg(test)] mod tests {
    use super::*;
    fn v(s: &str) -> Value { json::parse(s).unwrap() }
    #[test] fn css_and_array_colours() {
        let c = |s: &str| color(&v(s));
        assert_eq!(c("\"#336699\"").unwrap().rgb(), 0x336699); assert_eq!(c("\"#369\"").unwrap().rgb(), 0x336699);
        assert!((c("\"#33669980\"").unwrap().a - 0.502).abs() < 0.01);
        assert_eq!(c("\"rgb(10, 20, 30)\"").unwrap().rgb(), 0x0A141E); assert!((c("\"rgba(10,20,30,0.5)\"").unwrap().a - 0.5).abs() < 1e-6);
        assert!((c("\"rgb(10 20 30 / 40%)\"").unwrap().a - 0.4).abs() < 1e-6);
        assert_eq!(c("\"White\"").unwrap().rgb(), 0xFFFFFF); assert_eq!(c("\"transparent\"").unwrap().a, 0.0);
        assert_eq!(c("\"hsl(220, 72%, 28%)\"").unwrap().rgb(), 0x14367B); assert_eq!(c("\"hsl(0, 0%, 100%)\"").unwrap().rgb(), 0xFFFFFF);
        assert!((c("\"hsla(220, 54%, 80%, 0.3)\"").unwrap().a - 0.3).abs() < 1e-6); assert_eq!(c("\"hsl(120deg 100% 50%)\"").unwrap().rgb(), 0x00FF00);
        assert_eq!(c("[255, 0, 128]").unwrap().rgb(), 0xFF0080); assert!(c("[1,2]").is_none()); assert!(c("\"url(x)\"").is_none()); assert!(c("\"#12345\"").is_none());
    }
    #[test] fn chrome_and_firefox_manifests_map_readably() {
        let chrome = v(r#"{"name":"Ocean","theme":{"colors":{"frame":[16,42,67],"toolbar":[235,245,255],"tab_background_text":[255,255,255],"tab_text":[10,20,30],"omnibox_background":[255,255,255]},"images":{"theme_frame":"images/frame.png"}}}"#);
        let t = from_chrome(&chrome, "id", "Chrome Web Store").unwrap();
        assert_eq!(t.frame_image.as_deref(), Some("images/frame.png")); assert!(t.tile && !t.align_right);
        let m = map(&t); assert_eq!(m.panel, 0x102A43); assert_eq!(m.toolbar, 0xEBF5FF); assert_eq!(m.frame_text, 0xFFFFFF); assert_eq!(m.selected, m.toolbar); assert!(!m.dark);
        assert!(contrast(m.text, m.toolbar) >= 4.5 && contrast(m.frame_text, m.panel) >= 4.5 && contrast(m.input_text, m.input) >= 4.5);
        for bg in [m.app, m.surface, m.dialog, m.hover] { assert!(contrast(m.text, bg) >= 4.4 && contrast(m.accent, bg) >= 2.2, "dialogs stay readable under a dark frame: {bg:06x}"); }
        let ff = v(r##"{"name":"Night","theme":{"images":{"theme_frame":"bg.jpg"},"colors":{"frame":"#0b0b14","tab_background_text":"#e0e0ff","toolbar":"rgba(20,20,40,0.85)","toolbar_text":"#f0f0ff","tab_line":"#ff3c78","toolbar_field":"#202040"}}}"##);
        let t = from_firefox(&ff, "night@x").unwrap(); let m = map(&t);
        assert!(t.firefox && t.align_right && m.dark && (m.toolbar_alpha - 0.85).abs() < 1e-6);
        assert!(contrast(m.accent, m.toolbar) >= 3.0 && contrast(0xFFFFFF, m.fill) >= 4.5);
        // Firefox colorway shape: hsl colours, a selected tab with its own text, a transparent tab line (ignored).
        let cw = v(r##"{"theme":{"colors":{"tab_background_text":"hsl(0, 0%, 100%)","tab_text":"hsl(0, 0%, 0%)","tab_selected":"hsl(223, 100%, 99%)","tab_line":"transparent","frame":"hsl(220, 72%, 28%)","toolbar":"hsl(220, 49%, 48%)","toolbar_text":"hsl(0, 0%, 100%)","toolbar_field":"hsl(223, 100%, 99%)","toolbar_field_text":"hsl(0, 0%, 0%)","toolbar_field_border_focus":"rgba(0, 179, 244, 1)"}}}"##);
        let t = from_firefox(&cw, "cw").unwrap(); let m = map(&t);
        assert_eq!(m.panel, 0x14367B); assert_eq!(m.selected_text, 0x000000); assert!(contrast(m.selected_text, m.selected) >= 4.5 && contrast(m.text, m.toolbar) >= 4.5);
        assert_eq!(t.colors.accent.map(|a| a.rgb()), Some(0x00B3F4));
        let unreadable = v(r#"{"theme":{"colors":{"frame":[250,250,250],"tab_background_text":[245,245,245],"toolbar":[255,255,255],"toolbar_text":[250,250,250]}}}"#);
        let m = map(&from_chrome(&unreadable, "u", "x").unwrap()); assert!(contrast(m.frame_text, m.panel) >= 4.5 && contrast(m.text, m.toolbar) >= 4.5);
        let black = v(r#"{"theme":{"colors":{"frame":[0,0,0],"toolbar":[45,45,45],"tab_text":[255,255,255],"tab_background_text":[255,255,255]}}}"#);
        let m = map(&from_chrome(&black, "b", "x").unwrap()); assert!(saturation(m.accent) > 0.35 && m.fill != m.text, "a colourless theme still gets a visible accent");
        assert!(from_chrome(&v(r#"{"name":"ext","background":{}}"#), "e", "x").is_none());
    }
    #[test] fn image_paths_stay_inside_the_package() {
        for bad in ["../x.png", "/x.png", "C:/x.png", "a//b.png", "x.svg", "x.gif", "images/../../x.png"] { assert!(safe_relative(bad).is_none(), "{bad}"); }
        assert_eq!(safe_relative("./images/Header.PNG").as_deref(), Some("images/Header.PNG"));
    }
    #[test] fn compose_places_the_header_like_the_browsers() {
        let img = Image { width: 2, height: 1, pixels: vec![0xFF_FF0000, 0xFF_00FF00] };
        let mut t = from_chrome(&v(r#"{"theme":{"colors":{"frame":[0,0,255],"toolbar":[255,255,255]}}}"#), "c", "x").unwrap(); t.frame_image = Some("f.png".into());
        let m = map(&t); let px = compose(&m, &t, Some(&img), 5, 4, 2, 3, 1.0);
        assert_eq!(&px[0..5], &[0xFF0000, 0x00FF00, 0xFF0000, 0x00FF00, 0xFF0000]); // tiled from the left over the tab strip
        assert_eq!(px[2 * 5], 0xFFFFFF); assert_eq!(px[3 * 5], 0x0000FF); // toolbar band, then frame
        let mut f = from_firefox(&v(r##"{"theme":{"colors":{"frame":"#000080","toolbar":"#ffffff"}}}"##), "f").unwrap(); f.frame_image = Some("h.png".into());
        let m = map(&f); let px = compose(&m, &f, Some(&img), 5, 4, 2, 3, 1.0);
        assert_eq!(&px[0..5], &[0x000080, 0x000080, 0x000080, 0xFF0000, 0x00FF00]); // right-aligned, not tiled
    }
    #[test] fn saved_themes_round_trip_and_are_bounded() {
        let dir = std::env::temp_dir().join(format!("raijin-themes-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir);
        let t = from_firefox(&v(r##"{"name":"A","theme":{"colors":{"frame":"#112233","toolbar":"rgba(1,2,3,0.5)"}}}"##), "a@x").unwrap();
        save(&dir, &t, None).unwrap(); assert_eq!(active(&dir), Some(t.clone())); assert_eq!(list(&dir).len(), 1);
        for i in 1..MAX_THEMES { let mut u = t.clone(); u.id = format!("t{i}"); save(&dir, &u, None).unwrap(); }
        let mut over = t.clone(); over.id = "extra".into(); assert!(save(&dir, &over, None).is_err());
        remove(&dir, "t1").unwrap(); assert_eq!(list(&dir).len(), MAX_THEMES - 1); assert!(active(&dir).is_some_and(|a| a.id != "t1"));
        set_active(&dir, None).unwrap(); assert!(active(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
