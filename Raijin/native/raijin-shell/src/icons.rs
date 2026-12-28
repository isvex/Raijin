// Raijin's own toolbar icons (owner's concept J "Kumo Badge", 2026-12-07): bubbly, round line icons on a faint round badge,
// drawn as antialiased vectors through GDI+ (Windows' gdiplus.dll) instead of the Segoe Fluent Icons glyphs Edge also uses.
// Each icon is a few SVG-style paths on a 24-unit grid; the chrome keeps asking for its old glyph code, so a missing icon
// or an unavailable GDI+ simply falls back to the font glyph. No fonts, files or downloads.
use crate::ui;

#[link(name = "gdi32")] unsafe extern "system" { fn GetTextColor(dc: crate::Hdc) -> u32; }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg { Move(f32, f32), Line(f32, f32), Cubic(f32, f32, f32, f32, f32, f32), Close }

// One part of an icon: a stroked or filled path, a circle or a rounded rectangle (24-unit grid).
enum Part { S(&'static str), F(&'static str), Dot(f32, f32, f32), Ring(f32, f32, f32), Box(f32, f32, f32, f32, f32) }
use Part::*;

fn icon(glyph: &str) -> Option<&'static [Part]> {
    Some(match glyph {
        "\u{E8A0}" => &[Box(3.0, 5.0, 18.0, 14.0, 6.0), S("M9 9.5v5")], // sidebar
        "dlg-media" => &[S("M9 17.5V6.5l10-2v11"), Ring(6.5, 17.5, 2.5), Ring(16.5, 15.5, 2.5)], // pop-up badges (dialogs.rs)
        "dlg-clear" => &[S("M5 7h14M10 7V5h4v2"), S("M6.5 7l.8 11a2 2 0 0 0 2 1.8h5.4a2 2 0 0 0 2-1.8l.8-11"), S("M10.5 11v5M13.5 11v5")],
        "dlg-import" => &[S("M12 4v10M8 10.5l4 4 4-4"), S("M5 14.5V17a3 3 0 0 0 3 3h8a3 3 0 0 0 3-3v-2.5")],
        "dlg-key" => &[Ring(8.0, 12.0, 3.5), S("M11.5 12h9M17 12v3M20 12v2")],
        "dlg-camera" => &[S("M4 9a2 2 0 0 1 2-2h2l1.5-2h5L16 7h2a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2Z"), Ring(12.0, 13.0, 3.2)],
        "dlg-link" => &[S("M10 14a4 4 0 0 0 5.7 0l2.6-2.6a4 4 0 0 0-5.7-5.7L11.5 6.8"), S("M14 10a4 4 0 0 0-5.7 0l-2.6 2.6a4 4 0 0 0 5.7 5.7l1.1-1.1")],
        "dlg-qr" => &[Box(4.0, 4.0, 7.0, 7.0, 1.8), Box(13.0, 4.0, 7.0, 7.0, 1.8), Box(4.0, 13.0, 7.0, 7.0, 1.8), Dot(15.0, 15.0, 1.3), Dot(18.5, 18.5, 1.3), Dot(18.5, 14.5, 1.3)],
        "dlg-apps" => &[Box(4.0, 4.0, 7.0, 7.0, 2.5), Box(13.0, 4.0, 7.0, 7.0, 2.5), Box(4.0, 13.0, 7.0, 7.0, 2.5), Box(13.0, 13.0, 7.0, 7.0, 2.5)],
        "dlg-search" => &[Ring(10.5, 10.5, 6.0), S("M15 15l4.5 4.5")],
        "\u{E945}" => &[Ring(12.0, 12.0, 8.5), S("M12.9 7.2 9.5 12.6h3l-.9 4.2 3.5-5.4h-3.1Z")], // new tab: Raijin's bolt in a ring (owner chose concept 3, 2026-12-08)
        "\u{E72B}" => &[S("M11 6.5 5.5 12l5.5 5.5"), S("M6 12h7"), Dot(17.3, 12.0, 1.7)], // back
        "\u{E72A}" => &[S("M13 6.5l5.5 5.5-5.5 5.5"), S("M18 12h-7"), Dot(6.7, 12.0, 1.7)], // forward
        "\u{E72C}" => &[S("M18.6 9.6A7 7 0 1 0 19 13"), Dot(18.4, 6.0, 1.8)], // refresh
        "\u{E711}" => &[S("M8 8l8 8M16 8l-8 8")], // stop loading
        "\u{E80F}" => &[S("M5 12.2c0-1 .4-1.8 1.2-2.4l4.6-3.8a2 2 0 0 1 2.4 0l4.6 3.8c.8.6 1.2 1.4 1.2 2.4V17a3 3 0 0 1-3 3H8a3 3 0 0 1-3-3Z"), Dot(12.0, 14.6, 1.6)], // home
        "\u{E72E}" => &[Box(5.5, 10.5, 13.0, 9.5, 3.5), S("M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5"), Dot(12.0, 15.2, 1.3)], // lock (secure page)
        "\u{E774}" => &[Ring(12.0, 12.0, 8.0), S("M4 12h16"), S("M12 4a4 8 0 0 1 0 16 4 8 0 0 1 0-16Z")], // globe
        "\u{E734}" => &[S(HEART)], // favourite
        "\u{E735}" => &[F(HEART), S(HEART)], // favourite, saved
        "\u{E8C1}" => &[S("M9 3.8a5.2 5.2 0 0 1 0 10.4c-.9 0-1.7-.2-2.4-.6L4 14.5l.8-2.4A5.2 5.2 0 0 1 9 3.8Z"), S("M14.6 10.3a5 5 0 1 1 1.6 9.6l-2.6.9.7-2.3")], // translate
        "\u{E736}" => &[Ring(7.0, 14.0, 4.0), Ring(17.0, 14.0, 4.0), S("M11 13.6c.6-.5 1.4-.5 2 0M3.1 13.2 3 7.6M20.9 13.2 21 7.6")], // reader view (taller, 2026-12-10)
        "\u{EA86}" => &[S("M9 3.8v4M15 3.8v4"), S("M6 8h12v3a6 6 0 0 1-12 0Z"), S("M12 17v3.2")], // extensions
        "\u{EA18}" => &[S("M12 4c2.5 1.5 4.5 2 7 2 0 7-2.5 12-7 14-4.5-2-7-7-7-14 2.5 0 4.5-.5 7-2Z"), S("M9.6 14.6h4.8a1.9 1.9 0 0 0 .2-3.8 2.6 2.6 0 0 0-5-.5 2.1 2.1 0 0 0 0 4.3Z")], // Kekkai: a shield holding a Kumo (owner chose concept 8, 2026-12-08)
        "\u{E708}" => &[Ring(12.0, 12.0, 7.5), F("M12 4.5a7.5 7.5 0 0 0 0 15 4 7.5 0 0 0 0-15Z")], // dark mode on
        "\u{E706}" => &[Ring(12.0, 12.0, 3.6), S("M12 3.5v2M12 18.5v2M3.5 12h2M18.5 12h2M6 6l1.4 1.4M16.6 16.6 18 18M18 6l-1.4 1.4M7.4 16.6 6 18")], // dark mode off
        "\u{E896}" => &[S("M12 4v8.5M8.5 9.5 12 13l3.5-3.5"), Box(4.0, 15.5, 16.0, 4.5, 2.25)], // downloads
        "\u{E712}" => &[Dot(12.0, 6.9, 2.3), Dot(6.9, 15.9, 2.3), Dot(17.1, 15.9, 2.3)], // more (larger, 2026-12-10)
        "\u{E8FD}" => &[S("M7 5.5a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2v14l-5-3.5-5 3.5Z")], // saved
        "\u{E81C}" => &[Ring(12.0, 12.0, 8.0), S("M12 8v4.5l3 2")], // history
        "\u{E710}" => &[S("M12 6.5v11M6.5 12h11")], // new tab, add
        "\u{E8BB}" => &[S("M8 8l8 8M16 8l-8 8")], // close (window)
        "\u{E921}" => &[S("M7 12h10")], // minimize
        "\u{E922}" => &[Box(6.5, 6.5, 11.0, 11.0, 3.5)], // maximize
        "\u{E923}" => &[Box(5.0, 9.0, 10.0, 10.0, 3.0), S("M9 6.5c.2-.9.9-1.5 1.8-1.5h5.4A2.8 2.8 0 0 1 19 7.8v5.4c0 .9-.6 1.6-1.5 1.8")], // restore
        "\u{E895}" => &[S("M12 4.5a7.5 7.5 0 1 1-7.5 7.5"), Dot(4.5, 12.0, 1.5), S("M12.8 8.3 10.3 12.4h3.4l-2.5 3.9")], // loading: a charging ring around a bolt
        "\u{E753}" => &[S("M7.6 18.5h9.2a3.9 3.9 0 0 0 .5-7.8 5.4 5.4 0 0 0-10.4-1.1 4.5 4.5 0 0 0 .7 8.9Z"), S("M13 10.6 10.7 14.2h2.8l-2.2 3.2")], // Kumo (spaces): a cloud holding Raijin's bolt (owner chose concept 3, 2026-12-08)
        "\u{EA90}" => &[S("M8 3.5h6l4.5 4.5v10a2.5 2.5 0 0 1-2.5 2.5H8A2.5 2.5 0 0 1 5.5 18V6A2.5 2.5 0 0 1 8 3.5Z"), S("M14 3.5V8h4.5"), S("M8.8 12.5h6.4M8.8 15.8h4")], // PDF document (tab icon)
        "\u{E74E}" => &[S("M6.5 4.5h9l4 4V17a2.5 2.5 0 0 1-2.5 2.5H7A2.5 2.5 0 0 1 4.5 17V6.5a2 2 0 0 1 2-2Z"), S("M8.5 19.5v-5h7v5M8.5 4.5v3.5h5.5")], // save
        "\u{E749}" => &[S("M7.5 9V4.5h9V9"), S("M7.5 16.5H6.5a2 2 0 0 1-2-2V11a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v3.5a2 2 0 0 1-2 2h-1"), Box(7.5, 13.5, 9.0, 6.0, 1.5)], // print
        "\u{E8C8}" => &[Box(8.5, 8.5, 11.0, 11.0, 3.0), S("M15.5 8.5V7a2.5 2.5 0 0 0-2.5-2.5H7A2.5 2.5 0 0 0 4.5 7v6A2.5 2.5 0 0 0 7 15.5h1.5")], // copy
        "\u{E77F}" => &[Box(5.5, 6.0, 13.0, 14.0, 3.0), Box(9.0, 4.0, 6.0, 3.5, 1.5)], // paste
        "\u{E8C6}" => &[Ring(7.5, 17.0, 2.5), Ring(16.5, 17.0, 2.5), S("M9.2 15.2 16.5 4.5M14.8 15.2 7.5 4.5")], // cut
        "\u{E8B3}" => &[Box(4.5, 4.5, 15.0, 15.0, 4.0), S("M8.8 12.2l2.2 2.2 4.2-4.4")], // select all
        "\u{E943}" => &[S("M9 7.5 4.5 12 9 16.5M15 7.5l4.5 4.5-4.5 4.5")], // inspect (code)
        "\u{E76E}" => &[Ring(12.0, 12.0, 8.0), S("M8.8 14.2c1.6 2 4.8 2 6.4 0"), Dot(9.3, 10.0, 1.2), Dot(14.7, 10.0, 1.2)], // emoji
        "\u{E7A7}" => &[S("M9 6.5 5 10.5l4 4"), S("M5 10.5h9a5 5 0 0 1 0 10h-2")], // undo, reopen closed tab
        "\u{E7A6}" => &[S("M15 6.5l4 4-4 4"), S("M19 10.5h-9a5 5 0 0 0 0 10h2")], // redo
        "\u{E8A7}" => &[Box(4.5, 7.5, 12.0, 12.0, 3.0), S("M13.5 4.5h6v6M19.5 4.5 12 12")], // open in a new tab
        "\u{E71B}" => &[S("M10.5 13.5a3.5 3.5 0 0 0 5 0l3-3a3.5 3.5 0 0 0-5-5l-1 1"), S("M13.5 10.5a3.5 3.5 0 0 0-5 0l-3 3a3.5 3.5 0 0 0 5 5l1-1")], // link
        "\u{E721}" => &[Ring(10.5, 10.5, 5.5), S("M14.5 14.5 19 19")], // search
        "\u{E727}" => &[S("M4.5 9.5c2-1.3 4.5-2 7.5-2s5.5.7 7.5 2c0 3.2-1.5 5.5-3.7 5.5-1.6 0-2.4-1.5-3.8-1.5s-2.2 1.5-3.8 1.5c-2.2 0-3.7-2.3-3.7-5.5Z")], // private (mask)
        "\u{E728}" => &[S(HEART)], // favourites
        "\u{E740}" => &[S("M5 9.5V5h4.5M14.5 5H19v4.5M19 14.5V19h-4.5M9.5 19H5v-4.5")], // full screen
        "\u{E713}" => &[Ring(12.0, 12.0, 2.8), Ring(12.0, 12.0, 5.8), S("M12 3.8v2.4M12 17.8v2.4M3.8 12h2.4M17.8 12h2.4M6.2 6.2l1.7 1.7M16.1 16.1l1.7 1.7M17.8 6.2l-1.7 1.7M7.9 16.1l-1.7 1.7")], // settings
        "\u{ED14}" => &[Box(4.5, 4.5, 6.0, 6.0, 1.5), Box(13.5, 4.5, 6.0, 6.0, 1.5), Box(4.5, 13.5, 6.0, 6.0, 1.5), Dot(14.5, 14.5, 1.1), Dot(18.5, 18.5, 1.1), Dot(18.5, 14.5, 1.1), Dot(14.5, 18.5, 1.1)], // QR code
        _ => return None,
    })
}
const HEART: &str = "M12 19.5s-7-4.3-7-9.2A3.8 3.8 0 0 1 12 8a3.8 3.8 0 0 1 7 2.3c0 4.9-7 9.2-7 9.2Z";
const STROKE: f32 = 2.3; // on the 24-unit grid, before the badge's 0.7 inset

/// Draws the Raijin icon for `glyph` centred in `r` in the DC's text colour; false when there is none (draw the glyph instead).
// Stand-in for a site without its own icon (owner chose the letter tile over the globe, 2026-12-10): the site's first letter in a
// small rounded accent tile, like the History and Bookmarks pages. Addresses without a name (127.0.0.1, [::1]) keep the globe.
pub fn site_letter(url: &str) -> Option<char> {
    let rest = url.split_once("://").map_or(url, |p| p.1);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() || host.starts_with('[') || host.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ':')) { return None; }
    // The site's own name, not its subdomain: mail.proton.me -> P, bbc.co.uk -> B.
    let labels: Vec<&str> = host.split(':').next().unwrap_or(host).split('.').filter(|l| !l.is_empty()).collect();
    let name = match labels.len() { 0 => host, 1 => labels[0], n if n >= 3 && labels[n - 1].len() <= 3 && labels[n - 2].len() <= 3 => labels[n - 3], n => labels[n - 2] };
    name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().next().unwrap_or(c))
}
#[cfg(test)] #[test] fn site_letter_uses_the_site_name() {
    for (u, l) in [("https://www.google.com/", Some('G')), ("https://mail.proton.me/u/0/inbox", Some('P')), ("https://bbc.co.uk/news", Some('B')), ("http://localhost:8080/x", Some('L')), ("https://github.com", Some('G')), ("http://127.0.0.1:5000/", None), ("http://[::1]/", None), ("https://user@sub.example.org/", Some('E'))] { assert_eq!(site_letter(u), l, "{u}"); }
}
fn mix(a: u32, b: u32, t: f32) -> u32 { let ch = |s: u32| { let (x, y) = (((a >> s) & 255) as f32, ((b >> s) & 255) as f32); ((x * t + y * (1.0 - t)).round() as u32) << s }; ch(0) | ch(8) | ch(16) }
pub unsafe fn letter_tile(dc: crate::Hdc, url: &str, r: &crate::Rect, size: i32) -> bool { unsafe {
    let Some(letter) = site_letter(url) else { return false };
    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let t = ui::Rect { left: cx - size / 2, top: cy - size / 2, right: cx - size / 2 + size, bottom: cy - size / 2 + size };
    let accent = crate::theme::accent();
    ui::round_rect(dc as crate::webview::Obj, &t, size as f32 * 0.3, Some(mix(accent, crate::theme::surface(), 0.22)), Some((accent, 1.0)));
    let old = crate::SelectObject(dc, ui::cached_font((size as f32 * 0.66).round() as i32, 600, "Segoe UI"));
    crate::SetBkMode(dc, 1); let color = crate::SetTextColor(dc, accent);
    let mut b = crate::Rect { left: t.left, top: t.top, right: t.right, bottom: t.bottom };
    let text: Vec<u16> = letter.to_string().encode_utf16().chain(Some(0)).collect(); crate::DrawTextW(dc, text.as_ptr(), -1, &mut b, 0x25);
    crate::SetTextColor(dc, color); crate::SelectObject(dc, old); true
}}
pub unsafe fn draw(dc: crate::Hdc, glyph: &str, r: &crate::Rect) -> bool { unsafe { let c = GetTextColor(dc); draw_styled(dc, glyph, r, c, 31) } }

/// The same with the badge disc in `badge` at `alpha` (0 = no disc): window buttons tint it red, hovered buttons strengthen it.
pub unsafe fn draw_styled(dc: crate::Hdc, glyph: &str, r: &crate::Rect, badge: u32, alpha: u8) -> bool { unsafe { draw_framed(dc, glyph, frame(r), badge, alpha) } }

/// A large icon that fills `r` (no 24 px cap), for page artwork such as the certificate page's shield.
pub unsafe fn draw_large(dc: crate::Hdc, glyph: &str, r: &crate::Rect, badge: u32, alpha: u8) -> bool {
    unsafe {
        let size = (r.bottom - r.top).min(r.right - r.left) as f32;
        draw_framed(dc, glyph, ((r.left + r.right) as f32 / 2.0 - size / 2.0, (r.top + r.bottom) as f32 / 2.0 - size / 2.0, size / 24.0), badge, alpha)
    }
}

unsafe fn draw_framed(dc: crate::Hdc, glyph: &str, (x, y, k): (f32, f32, f32), badge: u32, alpha: u8) -> bool {
    unsafe {
        let Some(parts) = icon(glyph) else { return false };
        let (x, y) = (x + ui::AA_CENTRE, y + ui::AA_CENTRE);
        // The badge: a faint disc; the icon sits inside it at 70 %.
        let map = |px: f32, py: f32| (x + (3.6 + 0.7 * px) * k, y + (3.6 + 0.7 * py) * k);
        let mut shapes: Vec<(bool, Vec<Seg>)> = Vec::with_capacity(parts.len());
        for p in parts {
            let (fill, d) = match p { S(d) => (false, parse(d)), F(d) => (true, parse(d)), Dot(cx, cy, rr) => (true, circle(*cx, *cy, *rr)), Ring(cx, cy, rr) => (false, circle(*cx, *cy, *rr)), Box(bx, by, w, h, rx) => (false, rounded(*bx, *by, *w, *h, *rx)) };
            shapes.push((fill, d.into_iter().map(|s| match s {
                Seg::Move(a, b) => { let (a, b) = map(a, b); Seg::Move(a, b) }
                Seg::Line(a, b) => { let (a, b) = map(a, b); Seg::Line(a, b) }
                Seg::Cubic(a, b, c, d, e, f) => { let (a, b) = map(a, b); let (c, d) = map(c, d); let (e, f) = map(e, f); Seg::Cubic(a, b, c, d, e, f) }
                Seg::Close => Seg::Close,
            }).collect()));
        }
        ui::vector(dc, (x + 12.0 * k, y + 12.0 * k, 11.2 * k, badge, alpha), &shapes, STROKE * 0.7 * k, GetTextColor(dc))
    }
}

/// Only the badge disc, for a menu row whose icon has no Raijin drawing yet (its font glyph then sits on the same disc).
pub unsafe fn badge(dc: crate::Hdc, r: &crate::Rect, color: u32) -> bool {
    unsafe { let (x, y, k) = frame(r); ui::vector(dc, (x + 12.0 * k, y + 12.0 * k, 11.2 * k, color, 31), &[], 1.0, color) }
}

// The icon's 24-unit square: 24 px at 100 %, never more than the rectangle plus a little, centred.
fn frame(r: &crate::Rect) -> (f32, f32, f32) {
    let scale = crate::app().scale;
    let size = (24.0 * scale).min((r.bottom - r.top).min(r.right - r.left) as f32 + 6.0 * scale);
    ((r.left + r.right) as f32 / 2.0 - size / 2.0, (r.top + r.bottom) as f32 / 2.0 - size / 2.0, size / 24.0)
}

fn circle(cx: f32, cy: f32, r: f32) -> Vec<Seg> { parse(&format!("M{} {}A{r} {r} 0 1 0 {} {}A{r} {r} 0 1 0 {} {}Z", cx - r, cy, cx + r, cy, cx - r, cy)) }
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<Seg> {
    parse(&format!("M{} {y}H{}A{r} {r} 0 0 1 {} {}V{}A{r} {r} 0 0 1 {} {}H{}A{r} {r} 0 0 1 {x} {}V{}A{r} {r} 0 0 1 {} {y}Z",
        x + r, x + w - r, x + w, y + r, y + h - r, x + w - r, y + h, x + r, y + h - r, y + r, x + r))
}

/// SVG path data (M L H V C S A Z, absolute and relative) as moves, lines and cubic curves; arcs become curves.
pub fn parse(d: &str) -> Vec<Seg> {
    let b = d.as_bytes(); let mut i = 0; let mut out = Vec::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32); let mut last_c2: Option<(f32, f32)> = None; let mut cmd = b'M';
    let num = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && (b[*i] == b' ' || b[*i] == b',') { *i += 1; }
        let s = *i; if *i < b.len() && (b[*i] == b'-' || b[*i] == b'+') { *i += 1; }
        let mut dot = false; while *i < b.len() && (b[*i].is_ascii_digit() || (b[*i] == b'.' && !dot)) { if b[*i] == b'.' { dot = true; } *i += 1; }
        if *i == s { return None; } d[s..*i].parse().ok()
    };
    loop {
        while i < b.len() && (b[i] == b' ' || b[i] == b',') { i += 1; }
        if i >= b.len() { break; }
        if b[i].is_ascii_alphabetic() { cmd = b[i]; i += 1; if cmd == b'Z' || cmd == b'z' { out.push(Seg::Close); cx = sx; cy = sy; last_c2 = None; continue; } }
        let rel = cmd.is_ascii_lowercase(); let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => { let (Some(x), Some(y)) = (num(&mut i), num(&mut i)) else { break }; cx = ox + x; cy = oy + y; sx = cx; sy = cy; out.push(Seg::Move(cx, cy)); cmd = if rel { b'l' } else { b'L' }; last_c2 = None; }
            b'L' => { let (Some(x), Some(y)) = (num(&mut i), num(&mut i)) else { break }; cx = ox + x; cy = oy + y; out.push(Seg::Line(cx, cy)); last_c2 = None; }
            b'H' => { let Some(x) = num(&mut i) else { break }; cx = ox + x; out.push(Seg::Line(cx, cy)); last_c2 = None; }
            b'V' => { let Some(y) = num(&mut i) else { break }; cy = oy + y; out.push(Seg::Line(cx, cy)); last_c2 = None; }
            b'C' => { let v: Option<Vec<f32>> = (0..6).map(|_| num(&mut i)).collect(); let Some(v) = v else { break };
                let (x1, y1, x2, y2) = (ox + v[0], oy + v[1], ox + v[2], oy + v[3]); cx = ox + v[4]; cy = oy + v[5]; out.push(Seg::Cubic(x1, y1, x2, y2, cx, cy)); last_c2 = Some((x2, y2)); }
            b'S' => { let v: Option<Vec<f32>> = (0..4).map(|_| num(&mut i)).collect(); let Some(v) = v else { break };
                let (x1, y1) = last_c2.map_or((cx, cy), |(px, py)| (2.0 * cx - px, 2.0 * cy - py)); let (x2, y2) = (ox + v[0], oy + v[1]); cx = ox + v[2]; cy = oy + v[3]; out.push(Seg::Cubic(x1, y1, x2, y2, cx, cy)); last_c2 = Some((x2, y2)); }
            b'A' => { let v: Option<Vec<f32>> = (0..7).map(|_| num(&mut i)).collect(); let Some(v) = v else { break };
                let (x, y) = (ox + v[5], oy + v[6]); arc(&mut out, (cx, cy), v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0, (x, y)); cx = x; cy = y; last_c2 = None; }
            _ => break,
        }
    }
    out
}
// SVG elliptical arc (endpoint form) as cubic curves of at most 90 degrees each (SVG 1.1 implementation notes F.6).
fn arc(out: &mut Vec<Seg>, p0: (f32, f32), rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, p1: (f32, f32)) {
    if p0 == p1 { return; }
    let (mut rx, mut ry) = (rx.abs() as f64, ry.abs() as f64); if rx == 0.0 || ry == 0.0 { out.push(Seg::Line(p1.0, p1.1)); return; }
    let phi = (rot as f64).to_radians(); let (s, c) = phi.sin_cos();
    let (dx, dy) = ((p0.0 - p1.0) as f64 / 2.0, (p0.1 - p1.1) as f64 / 2.0);
    let (x1, y1) = (c * dx + s * dy, -s * dx + c * dy);
    let l = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry); if l > 1.0 { rx *= l.sqrt(); ry *= l.sqrt(); }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0); let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut f = (num / den).sqrt(); if large == sweep { f = -f; }
    let (cxp, cyp) = (f * rx * y1 / ry, -f * ry * x1 / rx);
    let (cx, cy) = (c * cxp - s * cyp + (p0.0 + p1.0) as f64 / 2.0, s * cxp + c * cyp + (p0.1 + p1.1) as f64 / 2.0);
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| { let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy); a };
    let t1 = ang(1.0, 0.0, (x1 - cxp) / rx, (y1 - cyp) / ry);
    let mut dt = ang((x1 - cxp) / rx, (y1 - cyp) / ry, (-x1 - cxp) / rx, (-y1 - cyp) / ry);
    if !sweep && dt > 0.0 { dt -= std::f64::consts::TAU; } else if sweep && dt < 0.0 { dt += std::f64::consts::TAU; }
    let n = (dt.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize; let step = dt / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| { let (st, ct) = t.sin_cos(); (cx + c * rx * ct - s * ry * st, cy + s * rx * ct + c * ry * st) };
    let deriv = |t: f64| { let (st, ct) = t.sin_cos(); (-c * rx * st - s * ry * ct, -s * rx * st + c * ry * ct) };
    let mut t = t1;
    for j in 0..n {
        let t2 = t + step; let (a, b) = (point(t), point(t2)); let (da, db) = (deriv(t), deriv(t2));
        let end = if j + 1 == n { (p1.0 as f64, p1.1 as f64) } else { b };
        out.push(Seg::Cubic((a.0 + k * da.0) as f32, (a.1 + k * da.1) as f32, (b.0 - k * db.0) as f32, (b.1 - k * db.1) as f32, end.0 as f32, end.1 as f32));
        t = t2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn end(s: &Seg) -> (f32, f32) { match *s { Seg::Move(x, y) | Seg::Line(x, y) | Seg::Cubic(_, _, _, _, x, y) => (x, y), Seg::Close => (f32::NAN, f32::NAN) } }
    fn near(a: (f32, f32), b: (f32, f32)) -> bool { (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 }
    #[test]
    fn paths_parse_absolute_relative_and_implicit_commands() {
        let p = parse("M11 6.5 5.5 12l5.5 5.5");
        assert_eq!(p, vec![Seg::Move(11.0, 6.5), Seg::Line(5.5, 12.0), Seg::Line(11.0, 17.5)]);
        let p = parse("M9 3.8v4M15 3.8v4"); assert!(near(end(&p[1]), (9.0, 7.8)) && near(end(&p[3]), (15.0, 7.8)));
        let p = parse("M6 8h12v3a6 6 0 0 1-12 0Z"); assert!(near(end(&p[2]), (18.0, 11.0)) && p.last() == Some(&Seg::Close));
        assert!(near(end(&p[p.len() - 2]), (6.0, 11.0)));
        let p = parse("M.5-.5.25.75"); assert_eq!(p, vec![Seg::Move(0.5, -0.5), Seg::Line(0.25, 0.75)]);
    }
    #[test]
    fn arcs_become_curves_that_stay_on_the_circle() {
        let p = circle(12.0, 12.0, 8.0); assert!(p.iter().filter(|s| matches!(s, Seg::Cubic(..))).count() >= 4);
        for s in &p { if let Seg::Cubic(..) = s { let (x, y) = end(s); assert!(((x - 12.0).hypot(y - 12.0) - 8.0).abs() < 0.01); } }
        let p = parse(HEART); assert!(near(end(p.last().unwrap()), (f32::NAN, f32::NAN)) || p.last() == Some(&Seg::Close));
        assert!(p.iter().all(|s| { let (x, y) = end(s); x.is_nan() || ((-1.0..=25.0).contains(&x) && (-1.0..=25.0).contains(&y)) }));
    }
    #[test]
    fn every_chrome_glyph_has_an_icon_inside_the_grid() {
        for g in ["\u{E8A0}", "\u{E72B}", "\u{E72A}", "\u{E72C}", "\u{E711}", "\u{E80F}", "\u{E72E}", "\u{E774}", "\u{E734}", "\u{E735}", "\u{E8C1}", "\u{E736}", "\u{EA86}", "\u{EA18}", "\u{E708}", "\u{E706}", "\u{E896}", "\u{E712}", "\u{E8FD}", "\u{E81C}", "\u{E710}", "\u{E8BB}", "\u{E921}", "\u{E922}", "\u{E923}", "\u{E895}", "\u{E74E}", "\u{E749}", "\u{E8C8}", "\u{E77F}", "\u{E8C6}", "\u{E8B3}", "\u{E943}", "\u{E76E}", "\u{E7A7}", "\u{E7A6}", "\u{E8A7}", "\u{E71B}", "\u{E721}", "\u{E727}", "\u{E728}", "\u{E740}", "\u{E713}", "\u{ED14}"] {
            let parts = icon(g).expect(g);
            for p in parts { let d = match p { S(d) | F(d) => parse(d), Dot(x, y, r) | Ring(x, y, r) => circle(*x, *y, *r), Box(x, y, w, h, r) => rounded(*x, *y, *w, *h, *r) };
                assert!(!d.is_empty(), "{g:?}");
                for s in &d { let (x, y) = end(s); assert!(x.is_nan() || ((0.0..=24.0).contains(&x) && (0.0..=24.0).contains(&y)), "{g:?} {s:?}"); } }
        }
        assert!(icon("\u{E700}").is_none()); // anything else keeps its glyph
    }
}
