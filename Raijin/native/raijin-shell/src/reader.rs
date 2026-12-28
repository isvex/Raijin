// Reader mode (ADR 0074). On request a fixed page script picks the article on ANY page (a semantic article/main region when it holds real text, otherwise the densest text block, scored like Readability) and returns
// typed text blocks (headings, paragraphs, lists, quotes, code, captions) with title, byline, site and date, bounded to 700 blocks / 150,000 characters. Raijin shows them as a typeset, read-only rich-text view in its own
// tab (system RichEdit control, loaded on first use: no web view, no extra process, no images, links or scripts from the page; nothing saved or uploaded). The original page stays open in its tab.
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app, call, handler, json, webview::{self, wide, Event, Obj, Rect}};
use std::ffi::c_void;
use std::fmt::Write as _;
use std::ptr::{null, null_mut};

#[link(name = "user32")]
unsafe extern "system" { fn GetDlgItem(h: Obj, id: i32) -> Obj; fn IsChild(parent: Obj, child: Obj) -> i32; }
#[link(name = "kernel32")]
unsafe extern "system" { fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void; }

// Runs in the page, once, on request. Reads only; returns typed blocks as "<type>:<text>" (p paragraph, 1-6 headings, l bullet, m nested bullet, n numbered, q quote, c code, f caption).
pub const SCRIPT: &str = r##"(() => {
  const MAXB = 700, MAXC = 150000, MAXN = 9000;
  const SKIP = 'nav,footer,aside,form,script,style,template,noscript,iframe,svg,canvas,video,audio,button,input,textarea,select,dialog,menu,[hidden],[aria-hidden="true"],[contenteditable],[role="navigation"],[role="banner"],[role="complementary"],[role="contentinfo"],[role="search"],[role="dialog"],[role="menu"],[role="note"]';
  const STRONG = /comment|disqus|related|recommend|newsletter|subscri|sponsor|advert|cookie|consent|popup|modal|taboola|outbrain|share|social|breadcrumb|toolbar|pagination|hatnote|navbox|mw-editsection/i;
  const IDS = /^(comments?|disqus|respond|related|share|social|newsletter|cookie|sidebar)/i;
  const BLK = 'p,div,li,ul,ol,blockquote,pre,h1,h2,h3,h4,h5,h6,table,section,article,figure';
  const NESTED = /^(UL|OL|TABLE|PRE|BLOCKQUOTE|SCRIPT|STYLE)$/;
  const vis = n => n.checkVisibility ? n.checkVisibility({ visibilityProperty: true }) : n.getClientRects().length > 0;
  const tl = n => n.textContent.length;
  const linkLen = n => { let l = 0; for (const a of n.getElementsByTagName('a')) l += a.textContent.length; return l; };
  const density = n => Math.min(0.9, linkLen(n) / Math.max(1, tl(n)));
  const strong = n => (typeof n.className === 'string' && STRONG.test(n.className)) || (n.id && IDS.test(n.id));
  const shown = n => { const c = getComputedStyle(n); return c.display !== 'none' && c.visibility !== 'hidden'; };
  const pLen = n => { let l = 0, c = 0; for (const p of n.getElementsByTagName('p')) { if (c++ > 1000) break; l += p.textContent.length; } return l; };
  let root = null;
  const found = [];
  for (const n of document.querySelectorAll('article,main,[role="main"],[itemprop="articleBody"]')) { if (!shown(n)) continue; const l = pLen(n) * (1 - density(n)); if (l >= 300) found.push([n, l]); }
  if (found.length) { const top = Math.max(...found.map(f => f[1])); root = found.filter(f => f[1] >= 0.6 * top).sort((a, b) => tl(a[0]) - tl(b[0]))[0][0]; }
  if (!root) {
    // No semantic region: every text leaf (a paragraph, or a container whose text is not split into blocks) adds its text, minus its link text, to each ancestor up to 12 levels. Leaves inside
    // navigation, sidebars, comments and the like add nothing. The article is the smallest element holding at least 60% of all that text (else the one holding the most).
    const mass = new Map(); let total = 0, bodyMass = 0, seen = 0;
    for (const p of document.querySelectorAll('p,div,section,td,pre,font')) {
      if (++seen > 3000) break;
      const para = p.tagName === 'P' || p.tagName === 'PRE';
      const leaf = para || !p.querySelector(BLK);
      let len = 0;
      if (leaf) len = tl(p); else for (const c of p.childNodes) if (c.nodeType === 3) len += c.data.length;
      if (len < 25 || !vis(p)) continue;
      const w = len * (1 - density(p));
      const chain = []; let bad = false;
      for (let e = para ? p.parentElement : p; e && e !== document.body && e !== document.documentElement && chain.length < 12; e = e.parentElement) { if (e.matches(SKIP) || strong(e)) { bad = true; break; } chain.push(e); }
      if (bad) continue;
      total += w;
      if (!chain.length) { bodyMass += w; continue; }
      for (const e of chain) mass.set(e, (mass.get(e) || 0) + w);
    }
    if (total >= 200 && bodyMass >= 0.6 * total) root = document.body;
    else if (total >= 200) {
      let bestLen = Infinity, top = 0;
      for (const [e, m] of mass) { if (m >= 0.6 * total && tl(e) < bestLen) { bestLen = tl(e); root = e; } }
      if (!root) for (const [e, m] of mass) if (m > top) { top = m; root = e; }
    }
  }
  if (!root) return null;
  const rootLen = tl(root), cut = rootLen * 0.5;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT, { acceptNode: n => {
    if (n === root) return NodeFilter.FILTER_ACCEPT;
    if (n.matches(SKIP)) return NodeFilter.FILTER_REJECT;
    if (strong(n) && tl(n) < cut) return NodeFilter.FILTER_REJECT;
    return NodeFilter.FILTER_ACCEPT; } });
  const vtext = c => shown(c) ? (c.innerText || '') : '';
  const ownText = n => { let s = ''; for (const c of n.childNodes) { if (c.nodeType === 3) s += c.data; else if (c.nodeType === 1 && !NESTED.test(c.tagName) && !c.matches(SKIP)) s += (/^(DIV|P|SECTION)$/.test(c.tagName) ? ' ' : '') + vtext(c); } return s; };
  const items = []; let chars = 0, scanned = 0, truncated = false, skipUnder = null;
  const GENERIC = /^(DIV|SECTION|TD|DD|FONT|CENTER|ARTICLE|MAIN)$/;
  const norm = t => t.replace(/\s+/g, ' ').trim();
  // Records one block with the node it came from (blocks are put back in document order at the end). Returns false when a limit is reached.
  const add = (node, type, text) => {
    if (type !== 'c') text = text.replace(/\[(?:\d{1,3}|[a-z]|edit)\]/gi, '').replace(/ {2,}/g, ' ').trim();
    if (type >= '1' && type <= '6') text = text.replace(/\s*[¶#]+$/, '');
    if (!text) return true;
    if (text.length < 30 && /^(advertisement|share|read more|sponsored|continue reading|subscribe|sign up|related)\b/i.test(text)) return true;
    const room = MAXC - chars; items.push({ n: node, t: type + ':' + text.slice(0, room) }); chars += Math.min(text.length, room);
    if (text.length > room || chars >= MAXC || items.length >= MAXB) { truncated = true; return false; }
    return true;
  };
  // The text a container holds directly (plain text and inline elements, not nested blocks), in paragraphs split at <br><br>.
  const runs = n => {
    let buf = '', first = null;
    const type = n.closest('blockquote') ? 'q' : 'p';
    const flush = () => { const b = buf, f = first; buf = ''; first = null; if (!b.trim()) return true; for (const part of b.split(/\n\s*\n/)) { const t = norm(part); if (t.length >= 40 && !add(f || n, type, t)) return false; } return true; };
    for (const c of n.childNodes) {
      if (c.nodeType === 3) { if (!first) first = c; buf += c.data.replace(/\s+/g, ' '); }
      else if (c.nodeType === 1) {
        if (c.tagName === 'BR') buf += '\n';
        else if (c.matches(SKIP) || c.matches(BLK) || c.querySelector(BLK)) { if (!flush()) return false; }
        else { if (!first) first = c; buf += vtext(c).replace(/\s+/g, ' '); }
      }
    }
    return flush();
  };
  for (let n = root; n; n = walker.nextNode()) {
    if (++scanned > MAXN) { truncated = true; break; }
    if (skipUnder && skipUnder.contains(n)) continue;
    const tag = n.tagName; let type = '';
    if (tag === 'P') type = 'p';
    else if (tag.length === 2 && tag[0] === 'H' && tag[1] >= '1' && tag[1] <= '6') type = tag[1];
    else if (tag === 'LI') type = 'l';
    else if (tag === 'BLOCKQUOTE') type = 'q';
    else if (tag === 'PRE') type = 'c';
    else if (tag === 'FIGCAPTION') type = 'f';
    else if (GENERIC.test(tag)) { if (!n.closest('li') && vis(n) && !runs(n)) break; continue; }
    if (!type) continue;
    if ((type === 'p' || type === 'f') && n.closest('li')) continue;
    if ((type === 'q' || type === 'f') && n.querySelector('p,li,blockquote,pre,h1,h2,h3,h4,h5,h6,ul,ol,table')) continue;
    if (type === 'p' && n.querySelector('p,pre,ul,ol')) continue;
    if (!vis(n)) continue;
    if (type === 'p' && n.closest('blockquote')) type = 'q';
    let text;
    if (type === 'l') text = norm(ownText(n));
    else if (type === 'c') text = (n.innerText || '').replace(/\s+$/, '');
    else text = norm(n.innerText || '');
    if (!text) continue;
    if ((type === 'l' || type === 'p') && text.length < 200 && n.getElementsByTagName('a').length) { const ld = linkLen(n) / text.length; if (ld > 0.7 && (type === 'l' || text.length < 80)) continue; }
    if (type === 'l') {
      const par = n.parentElement;
      if (par && par.closest('li')) type = 'm';
      else if (par && par.tagName === 'OL') { type = 'n'; text = (Array.prototype.indexOf.call(par.children, n) + (parseInt(par.getAttribute('start'), 10) || 1)) + '.\t' + text; }
    } else skipUnder = n;
    if (!add(n, type, text)) break;
  }
  items.sort((a, b) => a.n === b.n ? 0 : (a.n.compareDocumentPosition(b.n) & 4 ? -1 : 1));
  const out = []; for (const it of items) if (!out.length || out[out.length - 1] !== it.t) out.push(it.t);
  if (chars < 200 || out.filter(b => b.length >= 82).length < 3) return null;
  const q = (s, a) => { const e = document.querySelector(s); return e ? ((a ? e.getAttribute(a) : e.textContent) || '') : ''; };
  const h1 = root.querySelector('h1');
  const rawTitle = ((h1 && h1.textContent.trim()) || q('meta[property="og:title"]', 'content') || document.title || '').replace(/\s+/g, ' ').trim();
  const title = rawTitle.replace(/\s+[|–—·]\s+[^|–—·]{2,40}$/, '').replace(/\s*[¶#]+$/, '').trim().slice(0, 300);
  const bl = (q('meta[name="author"]', 'content') || q('[rel="author"]') || q('[itemprop="author"]') || q('.byline,.author')).replace(/\s+/g, ' ').replace(/^by\s+/i, '').trim();
  const byline = bl.length <= 60 && !/\d{3,}/.test(bl) ? bl : '';
  const site = (q('meta[property="og:site_name"]', 'content') || location.hostname).trim().slice(0, 80);
  const t = root.querySelector('time[datetime]') || document.querySelector('time[datetime]');
  const dt = t ? t.getAttribute('datetime') : q('meta[property="article:published_time"]', 'content');
  return { Title: title, Byline: byline, Site: site, Date: /^\d{4}-\d\d-\d\d/.test(dt || '') ? dt.slice(0, 10) : '', Rtl: getComputedStyle(root).direction === 'rtl', Blocks: out, Truncated: truncated };
})()"##;
const TEXT: i32 = 403;

pub struct Article { pub title: String, pub byline: String, pub site: String, pub date: String, pub rtl: bool, pub blocks: Vec<(char, String)>, pub truncated: bool }
pub struct Page { pub tab: u64, window: Obj, brush: Obj, article: Article, origin: String, plain: String,
    outline: Vec<(String, i32, u8)>, zoom: u32, progress: f32, current: usize, seen: (i32, u32, i32) } // Reader Halo: headings (text, first character, level), text size %, how far read, the heading being read
// Reader Halo (Next Tech concept T): the article on a rounded page card, and on wide windows a rail with "On this page" (the headings,
// each a button that jumps there; the one being read is lit), reading progress with the minutes left, and text size buttons. Plain
// controls in the reader's own window: no timer, no web view; progress follows the text control's own update notices.
const OUTLINE: i32 = 520; const OUTLINES: usize = 14; const SMALLER: i32 = 510; const LARGER: i32 = 511;
fn utf16_len(s: &str) -> i32 { s.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').map(|c| c.len_utf16() as i32).sum() }
// The headings (levels 1-3) with the character each starts at in the typeset text: one paragraph per block, bullets add two characters.
fn outline_of(a: &Article) -> Vec<(String, i32, u8)> {
    let mut at = 0; let mut out = Vec::new();
    if !a.title.is_empty() { at += utf16_len(&a.title) + 1; }
    at += utf16_len(&header_line(a)) + 1;
    for (t, s) in &a.blocks {
        if matches!(t, '1'..='3') && out.len() < OUTLINES { let text: String = s.split_whitespace().collect::<Vec<_>>().join(" "); if !text.is_empty() { out.push((text, at, *t as u8 - b'0')); } }
        at += utf16_len(s) + if matches!(t, 'l' | 'm') { 2 } else { 0 } + 1;
    }
    out
}
impl Drop for Page { fn drop(&mut self) { unsafe { crate::DestroyWindow(self.window); if !self.brush.is_null() { crate::DeleteObject(self.brush); } } } }
pub static mut STATUS: String = String::new(); // Last outcome, for the fixture state file
pub static mut META: String = String::new(); // Header line and block types of the last article, for the fixture state file
static mut PENDING: Option<(u64, u64, String)> = None; // tab, navigation epoch, address
static mut ASKED: Option<std::time::Instant> = None;
pub static mut MILLIS: u128 = 0; // Page script + typesetting + window creation of the last article, for the fixture state file

fn pages() -> &'static mut Vec<Page> { &mut app().readers }
fn current() -> Option<&'static mut Page> { let id = app().tabs.get(app().active).map(|t| t.id)?; pages().iter_mut().find(|p| p.tab == id) }
fn by_window(h: Obj) -> Option<&'static mut Page> { pages().iter_mut().find(|p| p.window == h) }
pub fn glyph(tab: u64) -> Option<&'static str> { pages().iter().any(|p| p.tab == tab).then_some("\u{E736}") }
pub fn count() -> usize { pages().len() }
pub unsafe fn detach() { pages().clear(); }
pub unsafe fn detach_tab(tab: u64) { pages().retain(|p| p.tab != tab); }
pub unsafe fn hide() { unsafe { for p in pages().iter() { if crate::GetForegroundWindow() == app().main && IsChild(p.window, crate::GetFocus()) != 0 { crate::SetFocus(app().edit); } crate::ShowWindow(p.window, 0); } } }
pub unsafe fn resize() {
    unsafe {
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(app().main, &mut r);
        let active = app().tabs.get(app().active).map(|t| t.id);
        for p in pages().iter() {
            if Some(p.tab) == active { crate::MoveWindow(p.window, crate::content_left(), crate::content_top(), (r.right - crate::content_left()).max(0), (r.bottom - crate::content_top()).max(0), 1); crate::ShowWindow(p.window, 1); }
            else { crate::ShowWindow(p.window, 0); }
        }
    }
}

// Asks the active page for its article; the answer arrives as Event::Reader.
pub unsafe fn request() {
    unsafe {
        let a = app();
        let Some(t) = a.tabs.get(a.active) else { return };
        if t.core.is_null() || t.internal || t.loading || t.certificate_error || !crate::valid_document(&t.url) { STATUS = "unavailable".into(); if !a.test_open_file { crate::error("Open a loaded article page to use Reader mode."); } return; }
        *(&raw mut PENDING) = Some((t.id, t.epoch, t.url.clone())); ASKED = Some(std::time::Instant::now());
        let h = handler(Event::Reader, t.id); call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide(SCRIPT).as_ptr(), h); webview::release(h as Obj); // ExecuteScript
    }
}
pub unsafe fn answered(tab: u64, hr: i32, result: Obj) {
    unsafe {
        let Some((id, epoch, url)) = (*(&raw mut PENDING)).take() else { return };
        // The page must still be the one that was asked.
        let Some(i) = crate::tab_index(tab).filter(|i| id == tab && app().tabs[*i].epoch == epoch && app().tabs[*i].url == url) else { STATUS = "stale".into(); return };
        let text = if hr >= 0 && !result.is_null() { let p = result as *const u16; let mut n = 0; while *p.add(n) != 0 && n <= json::MAX_BYTES { n += 1; } String::from_utf16_lossy(std::slice::from_raw_parts(p, n)) } else { String::new() };
        if text.len() > 900_000 { STATUS = "too-large".into(); if !app().test_open_file { crate::error("This article is too large for Reader mode."); } return; }
        let Some(article) = parse(&text) else { STATUS = "no-article".into(); if !app().test_open_file { crate::error("Reader mode could not find enough article text on this page."); } return };
        let origin = crate::origin(&app().tabs[i].url).to_string();
        let n = article.blocks.len();
        open(article, &origin);
        STATUS = format!("shown:{n}"); MILLIS = (*(&raw const ASKED)).map(|t| t.elapsed().as_millis()).unwrap_or(0);
    }
}

fn clean(s: &str) -> String { s.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').take(150_000).collect() }
// The page script's JSON → a bounded article. A first heading that repeats the title is dropped (the title is shown once, above the text).
pub fn parse(text: &str) -> Option<Article> {
    let v = json::parse(text)?;
    let field = |k: &str| v.get(k).and_then(|x| x.str()).map(|s| clean(s).replace(['\n', '\t'], " ").trim().to_string()).unwrap_or_default();
    let mut blocks: Vec<(char, String)> = v.get("Blocks")?.arr()?.iter().take(700).filter_map(|b| {
        let s = b.str()?; let mut it = s.chars(); let t = it.next()?; if it.next()? != ':' || !"p123456lmnqcf".contains(t) { return None; }
        let body = clean(&s[2..]); let body = if t == 'c' { body.trim_end().to_string() } else { body.trim().to_string() };
        (!body.is_empty()).then_some((t, body))
    }).collect();
    let title = field("Title");
    if let Some((t, first)) = blocks.first() { if matches!(t, '1' | '2') && !title.is_empty() && { let (f, t) = (first.to_lowercase(), title.to_lowercase()); f == t || t.starts_with(&f) || f.starts_with(&t) } { blocks.remove(0); } }
    if blocks.is_empty() { return None; }
    Some(Article { title, byline: field("Byline"), site: field("Site"), date: field("Date"), rtl: v.get("Rtl").and_then(|x| x.bool()).unwrap_or(false), blocks, truncated: v.get("Truncated").and_then(|x| x.bool()).unwrap_or(false) })
}
pub fn minutes(a: &Article) -> usize { let words: usize = a.blocks.iter().map(|(_, t)| t.split_whitespace().count()).sum(); words.div_ceil(230).max(1) }
fn header_line(a: &Article) -> String {
    let mut parts: Vec<String> = Vec::new();
    for s in [&a.site, &a.byline, &a.date] { if !s.is_empty() { parts.push(s.clone()); } }
    parts.push(format!("{} min read", minutes(a)));
    parts.join(" \u{b7} ")
}
fn plain_text(a: &Article) -> String {
    let mut s = String::new();
    if !a.title.is_empty() { s.push_str(&a.title); s.push_str("\r\n\r\n"); }
    s.push_str(&a.blocks.iter().map(|(_, t)| t.replace('\n', "\r\n")).collect::<Vec<_>>().join("\r\n\r\n")); s
}

// ---- Typesetting: RTF for the RichEdit control (ASCII only; other characters as \u escapes) ----
fn esc(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"), '{' => out.push_str("\\{"), '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\line "), '\t' => out.push_str("\\tab "),
            c if (c as u32) < 0x20 => {}
            c if (c as u32) < 0x80 => out.push(c),
            c => { let mut b = [0u16; 2]; for u in c.encode_utf16(&mut b) { let _ = write!(out, "\\u{}?", *u as i16); } }
        }
    }
}
// `text` and `muted` are COLORREFs (0x00BBGGRR).
pub fn rtf(a: &Article, origin: &str, text: u32, muted: u32) -> String {
    let rgb = |c: u32| format!("\\red{}\\green{}\\blue{};", c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF);
    let mut o = String::with_capacity(a.blocks.iter().map(|(_, t)| t.len() + 120).sum::<usize>() + 2048);
    o.push_str("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0\\froman\\fcharset0 Georgia;}{\\f1\\fswiss\\fcharset0 Segoe UI;}{\\f2\\fmodern\\fcharset0 Consolas;}}");
    let _ = write!(o, "{{\\colortbl ;{}{}}}\\viewkind4\\uc1 ", rgb(text), rgb(muted));
    let dir = if a.rtl { "\\rtlpar\\qr" } else { "\\ltrpar\\ql" };
    let (li, ri) = if a.rtl { ("\\ri", "\\li") } else { ("\\li", "\\ri") };
    let body = "\\sl336\\slmult1\\f0\\fs30\\cf1 ";
    if !a.title.is_empty() { let _ = write!(o, "\\pard\\plain{dir}\\sa140\\sl300\\slmult1\\f1\\fs52\\b\\cf1 "); esc(&mut o, &a.title); o.push_str("\\par "); }
    let _ = write!(o, "\\pard\\plain{dir}\\sa440\\f1\\fs22\\cf2 "); esc(&mut o, &header_line(a)); o.push_str("\\par ");
    for (t, s) in &a.blocks {
        match t {
            '1'..='6' => { let size = match t { '1' => 44, '2' => 38, '3' => 32, _ => 29 }; let _ = write!(o, "\\pard\\plain{dir}\\sb360\\sa120\\sl300\\slmult1\\keepn\\f1\\fs{size}\\b\\cf1 "); }
            'l' => { let _ = write!(o, "\\pard\\plain{dir}{li}480\\fi-300\\tx480\\sa100{body}\\u8226?\\tab "); }
            'm' => { let _ = write!(o, "\\pard\\plain{dir}{li}900\\fi-300\\tx900\\sa100{body}\\u8211?\\tab "); }
            'n' => { let _ = write!(o, "\\pard\\plain{dir}{li}560\\fi-420\\tx560\\sa100{body}"); }
            'q' => { let _ = write!(o, "\\pard\\plain{dir}{li}600{ri}300\\sa200\\sl336\\slmult1\\f0\\fs30\\i\\cf2 "); }
            'c' => { let _ = write!(o, "\\pard\\plain{dir}{li}300\\sa180\\sl264\\slmult1\\f2\\fs25\\cf1 "); }
            'f' => { let _ = write!(o, "\\pard\\plain{dir}\\sa220\\sl300\\slmult1\\f1\\fs23\\cf2 "); }
            _ => { let _ = write!(o, "\\pard\\plain{dir}\\sa200{body}"); }
        }
        esc(&mut o, s); o.push_str("\\par ");
    }
    let _ = write!(o, "\\pard\\plain{dir}\\sb480\\f1\\fs20\\cf2 ");
    esc(&mut o, &format!("Text-only local view of {origin}. The original page stays open in its tab and may keep playing or loading. Nothing is uploaded or saved.{}", if a.truncated { " The article was shortened to keep this view lightweight; return to the original page for the rest." } else { "" }));
    o.push_str("\\par }"); o
}

#[repr(C, packed(4))] struct EditStream { cookie: usize, error: u32, callback: unsafe extern "system" fn(usize, *mut u8, i32, *mut i32) -> u32 }
struct Feed { bytes: Vec<u8>, at: usize }
unsafe extern "system" fn feed(cookie: usize, buf: *mut u8, cb: i32, got: *mut i32) -> u32 {
    unsafe { let f = &mut *(cookie as *mut Feed); let n = (f.bytes.len() - f.at).min(cb.max(0) as usize); std::ptr::copy_nonoverlapping(f.bytes.as_ptr().add(f.at), buf, n); f.at += n; *got = n as i32; 0 }
}
// Replaces the whole document with the typeset article (EM_STREAMIN, SF_RTF) and keeps the reading position.
unsafe fn set_rtf(edit: Obj, rtf: String) {
    unsafe {
        let mut pos = [0i32; 2]; crate::SendMessageW(edit, 0x4DD, 0, pos.as_mut_ptr() as isize); // EM_GETSCROLLPOS
        let mut feed_state = Feed { bytes: rtf.into_bytes(), at: 0 };
        let mut es = EditStream { cookie: &mut feed_state as *mut Feed as usize, error: 0, callback: feed };
        crate::SendMessageW(edit, 0x449, 2, &mut es as *mut EditStream as isize); // EM_STREAMIN, SF_RTF
        crate::SendMessageW(edit, 0x4DE, 0, pos.as_ptr() as isize); // EM_SETSCROLLPOS
    }
}

unsafe fn open(article: Article, origin: &str) {
    unsafe {
        crate::settings::hide(); crate::library::hide(); hide();
        let a = app();
        // The system rich-text control, from System32 only, loaded on first use.
        if LoadLibraryExW(wide("Msftedit.dll").as_ptr(), null_mut(), 0x800).is_null() { STATUS = "no-richedit".into(); if !a.test_open_file { crate::error("Reader mode could not load the system text control."); } return; }
        crate::fullscreen::end_page_unless(0); if a.active < a.tabs.len() { crate::set_visible(a.active, false); }
        a.next += 1; let tab = a.next;
        let label = if article.title.is_empty() { origin.to_string() } else { article.title.clone() };
        let mut t = crate::Tab::new(tab, None); t.internal = true; t.title = format!("Reader: {label}"); a.tabs.push(t); a.active = a.tabs.len() - 1;
        let instance = crate::GetModuleHandleW(null()); let class = wide("RaijinReader");
        let wc = crate::WndClassEx { size: size_of::<crate::WndClassEx>() as u32, style: 0, proc_, cls: 0, wnd: 0, instance, icon: null_mut(), cursor: crate::LoadCursorW(null_mut(), 32512), background: null_mut(), menu: null(), name: class.as_ptr(), small_icon: null_mut() };
        crate::RegisterClassExW(&wc);
        let window = crate::CreateWindowExW(0x10000, class.as_ptr(), wide("Reader mode").as_ptr(), 0x52000000, 0, 0, 1, 1, a.main, null_mut(), instance, null_mut());
        if window.is_null() { crate::close_tab(a.active); return; }
        // TABSTOP | VSCROLL | MULTILINE | READONLY | AUTOVSCROLL | NOHIDESEL
        let edit = crate::CreateWindowExW(0, wide("RICHEDIT50W").as_ptr(), wide("").as_ptr(), 0x50000000 | 0x10000 | 0x200000 | 0x4 | 0x800 | 0x40 | 0x100, 0, 0, 1, 1, window, TEXT as usize as *mut c_void, instance, null_mut());
        if edit.is_null() { crate::DestroyWindow(window); crate::close_tab(a.active); STATUS = "no-richedit".into(); return; }
        let plain = plain_text(&article);
        META = format!("{}|{}", header_line(&article), article.blocks.iter().map(|b| b.0).collect::<String>());
        let outline = outline_of(&article);
        for (i, (text, _, _)) in outline.iter().enumerate() { crate::CreateWindowExW(0, wide("BUTTON").as_ptr(), wide(text).as_ptr(), 0x4001_000B, 0, 0, 1, 1, window, (OUTLINE + i as i32) as usize as *mut c_void, instance, null_mut()); } // WS_CHILD|WS_TABSTOP|BS_OWNERDRAW; shown by layout on wide windows
        for (id, text) in [(SMALLER, "Smaller text"), (LARGER, "Larger text")] { crate::CreateWindowExW(0, wide("BUTTON").as_ptr(), wide(text).as_ptr(), 0x4001_000B, 0, 0, 1, 1, window, id as usize as *mut c_void, instance, null_mut()); }
        crate::SendMessageW(edit, 0x445, 0, 0x2); // EM_SETEVENTMASK: ENM_UPDATE, so reading progress follows scrolling
        pages().push(Page { tab, window, brush: null_mut(), article, origin: origin.to_string(), plain, outline, zoom: 100, progress: 0.0, current: 0, seen: (-1, 0, -1) });
        retheme();
        crate::SetWindowTextW(a.edit, wide("").as_ptr());
        crate::layout(); crate::update_title(); crate::tabs::reveal(app().active);
        crate::SetFocus(edit); crate::SendMessageW(edit, 0xB1, 0, 0);
    }
}
pub unsafe fn retheme() {
    unsafe {
        for p in pages().iter_mut() {
            if !p.brush.is_null() { crate::DeleteObject(p.brush); }
            p.brush = crate::CreateSolidBrush(crate::theme::app_bg());
            let edit = GetDlgItem(p.window, TEXT);
            crate::SendMessageW(edit, 0x443, 0, crate::theme::surface() as isize); // EM_SETBKGNDCOLOR: the page card
            crate::settings::set_theme(edit, if crate::theme::dark() { "DarkMode_Explorer" } else { "Explorer" }); // its scroll bar follows the theme (was always light)
            set_rtf(edit, rtf(&p.article, &p.origin, crate::theme::text(), crate::theme::muted()));
            layout(p.window); crate::InvalidateRect(p.window, null(), 1);
        }
    }
}
// Where things go: the rail (wide windows only) and the rounded page card; the text control sits inside the card, its text a reading column.
struct Places { rail: Option<Rect>, card: Rect }
fn places(r: &Rect) -> Places {
    let px = crate::px; let wide = r.right >= px(980.0);
    let rail = wide.then(|| Rect { left: px(20.0), top: px(18.0), right: px(20.0) + px(232.0), bottom: r.bottom - px(18.0) });
    let area_left = rail.map_or(px(12.0), |x| x.right + px(20.0)); let area_right = r.right - px(12.0);
    let width = (area_right - area_left).min(px(860.0)).max(px(100.0)); let left = area_left + ((area_right - area_left) - width) / 2;
    Places { rail, card: Rect { left, top: px(12.0), right: left + width, bottom: (r.bottom - px(12.0)).max(px(80.0)) } }
}
unsafe fn layout(w: Obj) {
    unsafe {
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(w, &mut r);
        let px = crate::px; let pl = places(&r); let c = pl.card;
        let edit = GetDlgItem(w, TEXT);
        crate::MoveWindow(edit, c.left + px(8.0), c.top + px(10.0), c.right - c.left - px(16.0), c.bottom - c.top - px(20.0), 1); // inside the card, so its rounded corners show
        let iw = c.right - c.left - px(16.0); let col = (iw - 2 * px(28.0)).min(px(720.0)).max(px(100.0)); let cl = (iw - col) / 2;
        let rect = Rect { left: cl, top: px(24.0), right: cl + col, bottom: (c.bottom - c.top - px(30.0)).max(px(64.0)) };
        crate::SendMessageW(edit, 0xB3, 0, &rect as *const Rect as isize); // EM_SETRECT
        let Some(p) = by_window(w) else { return };
        let rail = pl.rail.unwrap_or(Rect { left: 0, top: 0, right: 0, bottom: 0 });
        let mut y = rail.top + px(34.0); let bottom_room = px(118.0);
        for i in 0..OUTLINES {
            let b = GetDlgItem(w, OUTLINE + i as i32); if b.is_null() { continue; }
            let fits = pl.rail.is_some() && i < p.outline.len() && y + px(34.0) <= rail.bottom - bottom_room;
            if fits { let indent = px(10.0) * (p.outline[i].2.saturating_sub(1)).min(2) as i32; crate::MoveWindow(b, rail.left + indent, y, rail.right - rail.left - indent, px(32.0), 1); y += px(34.0); }
            crate::ShowWindow(b, if fits { 5 } else { 0 });
        }
        for (k, id) in [SMALLER, LARGER].into_iter().enumerate() {
            let b = GetDlgItem(w, id); let x = rail.left + px(92.0) + k as i32 * px(64.0);
            if pl.rail.is_some() { crate::MoveWindow(b, x, rail.bottom - px(40.0), px(56.0), px(32.0), 1); }
            crate::ShowWindow(b, if pl.rail.is_some() { 5 } else { 0 });
        }
        track(w);
    }
}
// Reading progress and the heading being read, from the text control's scroll position (called when it redraws); repaints the rail only on change.
unsafe fn track(w: Obj) {
    unsafe {
        let Some(p) = by_window(w) else { return };
        let edit = GetDlgItem(w, TEXT); let mut pos = [0i32; 2]; crate::SendMessageW(edit, 0x4DD, 0, pos.as_mut_ptr() as isize); // EM_GETSCROLLPOS
        let key = (pos[1], p.zoom, crate::SendMessageW(edit, 0x000E, 0, 0) as i32); if key == p.seen { return; } p.seen = key; // nothing moved: nothing to measure
        let mut view = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(edit, &mut view);
        let len = crate::SendMessageW(edit, 0x000E, 0, 0) as i32; // WM_GETTEXTLENGTH
        let y_of = |i: i32| { let mut pt = [0i32; 2]; crate::SendMessageW(edit, 0xD6, pt.as_mut_ptr() as usize, i as isize); pt[1] + pos[1] }; // EM_POSFROMCHAR (document y)
        let total = y_of(len.max(1) - 1);
        let progress = if total <= view.bottom { 1.0 } else { (pos[1] as f32 / (total - view.bottom + crate::px(40.0)).max(1) as f32).clamp(0.0, 1.0) };
        let current = p.outline.iter().rposition(|(_, at, _)| y_of(*at) <= pos[1] + crate::px(80.0)).unwrap_or(0);
        if (progress - p.progress).abs() > 0.004 || current != p.current {
            let lit = current != p.current; p.progress = progress; p.current = current;
            let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(w, &mut r);
            if let Some(rail) = places(&r).rail { let band = Rect { left: rail.left, top: rail.bottom - px_(112.0), right: rail.right, bottom: rail.bottom - px_(44.0) }; crate::InvalidateRect(w, &band, 1); }
            if lit { for i in 0..p.outline.len() { crate::InvalidateRect(GetDlgItem(w, OUTLINE + i as i32), null(), 0); } }
        }
    }
}
fn px_(v: f32) -> i32 { crate::px(v) }
// Background, page card and the rail's painted parts (title, progress line, minutes left, the text size label).
unsafe fn paint_back(w: Obj, dc: Obj) {
    unsafe {
        let Some(p) = by_window(w) else { return };
        let mut r = Rect { left: 0, top: 0, right: 0, bottom: 0 }; crate::GetClientRect(w, &mut r); crate::FillRect(dc, &r, p.brush);
        let s = crate::app().scale; let pl = places(&r); let c = pl.card;
        crate::ui::round_rect(dc, &crate::ui::Rect { left: c.left, top: c.top, right: c.right, bottom: c.bottom }, 18.0 * s, Some(crate::theme::surface()), Some((crate::theme::line(), 1.0)));
        let Some(rail) = pl.rail else { return };
        let font = |size: f32, weight: i32| crate::ui::cached_font((size * s).round() as i32, weight, "Segoe UI");
        let (label, body) = (font(11.0, 700), font(13.0, 400)); crate::SetBkMode(dc, 1);
        let put = |f: Obj, color: u32, text: &str, rect: Rect| { let old = crate::SelectObject(dc, f); crate::SetTextColor(dc, color); let mut r = rect; let t = wide(text); crate::DrawTextW(dc, t.as_ptr(), -1, &mut r, 0x8824); crate::SelectObject(dc, old); };
        if !p.outline.is_empty() { put(label, crate::theme::muted(), "ON THIS PAGE", Rect { left: rail.left + px_(10.0), top: rail.top + px_(4.0), right: rail.right, bottom: rail.top + px_(26.0) }); }
        let bar = Rect { left: rail.left + px_(10.0), top: rail.bottom - px_(104.0), right: rail.right - px_(10.0), bottom: rail.bottom - px_(98.0) };
        crate::ui::round_rect(dc, &crate::ui::Rect { left: bar.left, top: bar.top, right: bar.right, bottom: bar.bottom }, 3.0 * s, Some(crate::theme::hover()), None);
        let fill = bar.left + ((bar.right - bar.left) as f32 * p.progress) as i32;
        if fill > bar.left + px_(6.0) { crate::ui::round_rect(dc, &crate::ui::Rect { left: bar.left, top: bar.top, right: fill, bottom: bar.bottom }, 3.0 * s, Some(crate::theme::accent()), None); }
        let left = ((minutes(&p.article) as f32) * (1.0 - p.progress)).ceil() as usize;
        put(body, crate::theme::muted(), &if p.progress >= 0.995 { "Finished".to_string() } else if left <= 1 { "Under a minute left".to_string() } else { format!("{left} min left") }, Rect { left: bar.left, top: bar.bottom + px_(6.0), right: bar.right, bottom: bar.bottom + px_(30.0) });
        put(body, crate::theme::muted(), "Text size", Rect { left: rail.left + px_(10.0), top: rail.bottom - px_(40.0), right: rail.left + px_(90.0), bottom: rail.bottom - px_(8.0) });
    }
}
// The rail's buttons: a heading (the one being read lit, the others muted), or A- / A+.
#[repr(C)] struct DrawItem { kind: u32, id: u32, item: u32, action: u32, state: u32, window: Obj, dc: Obj, rect: Rect, data: usize }
unsafe fn draw_item(w: Obj, l: isize) {
    unsafe {
        let d = &*(l as *const DrawItem); let Some(p) = by_window(w) else { return };
        let s = crate::app().scale; let r = d.rect; let dc = d.dc; crate::SetBkMode(dc, 1);
        let bg = crate::CreateSolidBrush(crate::theme::app_bg()); crate::FillRect(dc, &r, bg); crate::DeleteObject(bg);
        let id = d.id as i32; let pressed = d.state & 1 != 0; let keyboard = d.state & 0x10 != 0 && d.state & 0x200 == 0;
        let lit = id >= OUTLINE && (id - OUTLINE) as usize == p.current;
        if lit || pressed || keyboard { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 12.0 * s, Some(if lit { crate::theme::selected() } else { crate::theme::hover() }), if keyboard { Some((crate::theme::accent(), 1.0)) } else { None }); }
        if id == SMALLER || id == LARGER { crate::ui::round_rect(dc, &crate::ui::Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, (r.bottom - r.top) as f32 / 2.0, None, Some((crate::theme::line(), 1.0))); }
        let font = crate::ui::cached_font((13.0 * s).round() as i32, if id == LARGER || id == SMALLER { 600 } else { 400 }, "Segoe UI");
        let old = crate::SelectObject(dc, font); crate::SetTextColor(dc, if lit { crate::theme::text() } else if id >= OUTLINE { crate::theme::muted() } else { crate::theme::text() });
        let text = match id { SMALLER => "A\u{2212}".to_string(), LARGER => "A+".to_string(), _ => p.outline.get((id - OUTLINE) as usize).map(|o| o.0.clone()).unwrap_or_default() };
        let mut tr = if id >= OUTLINE { Rect { left: r.left + px_(10.0), right: r.right - px_(6.0), ..r } } else { r };
        let t = wide(&text); crate::DrawTextW(dc, t.as_ptr(), -1, &mut tr, if id >= OUTLINE { 0x8824 } else { 0x25 });
        crate::SelectObject(dc, old);
    }
}
// A heading button: bring that heading to the top of the card. A- / A+: text size in 10 % steps (80-160 %).
unsafe fn command(w: Obj, id: i32) {
    unsafe {
        let Some(p) = by_window(w) else { return }; let edit = GetDlgItem(w, TEXT);
        if id == SMALLER || id == LARGER { p.zoom = if id == LARGER { (p.zoom + 10).min(160) } else { (p.zoom.saturating_sub(10)).max(80) }; crate::SendMessageW(edit, 0x4E1, p.zoom as usize, 100); track(w); return; } // EM_SETZOOM
        if let Some((_, at, _)) = p.outline.get((id - OUTLINE) as usize) {
            let mut pos = [0i32; 2]; crate::SendMessageW(edit, 0x4DD, 0, pos.as_mut_ptr() as isize);
            let mut pt = [0i32; 2]; crate::SendMessageW(edit, 0xD6, pt.as_mut_ptr() as usize, *at as isize);
            let target = [0i32, (pos[1] + pt[1] - crate::px(24.0)).max(0)]; crate::SendMessageW(edit, 0x4DE, 0, target.as_ptr() as isize); // EM_SETSCROLLPOS
            crate::SendMessageW(edit, 0xB1, *at as usize, *at as isize); crate::SetFocus(edit); track(w);
        }
    }
}
unsafe extern "system" fn proc_(h: Obj, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        match msg {
            0x0005 => { layout(h); 0 }
            0x0014 => { paint_back(h, w as Obj); 1 }
            0x002B => { draw_item(h, l); 1 } // WM_DRAWITEM: rail buttons
            0x0111 if (w >> 16) == 0x0400 && (w & 0xFFFF) as i32 == TEXT => { track(h); 0 } // EN_UPDATE: the text scrolled or changed
            0x0111 if (w >> 16) == 0 && (w & 0xFFFF) as i32 != TEXT => { command(h, (w & 0xFFFF) as i32); 0 } // BN_CLICKED
            _ => crate::DefWindowProcW(h, msg, w, l),
        }
    }
}
pub unsafe fn dialog_message(msg: &mut Msg) -> bool {
    unsafe {
        let Some(p) = current() else { return false };
        let m = &*(msg as *const crate::Msg);
        if m.hwnd != p.window && IsChild(p.window, m.hwnd) == 0 { return false; }
        if (m.message == 0x100 || m.message == 0x104) && (crate::GetKeyState(0x11) < 0 || m.message == 0x104 || m.wparam == 0x74 || m.wparam == 0x7B) {
            if crate::shortcut(m.wparam as u32, crate::GetKeyState(0x11) < 0, crate::GetKeyState(0x10) < 0, m.message == 0x104) { return true; }
        }
        IsDialogMessageW(p.window, msg) != 0
    }
}
pub unsafe fn focus_page() { unsafe { if crate::GetForegroundWindow() == app().main { if let Some(p) = current() { crate::SetFocus(GetDlgItem(p.window, TEXT)); } } } }
pub fn text_of_current() -> String { current().map(|p| p.plain.clone()).unwrap_or_default() }

#[cfg(test)]
mod tests {
    use super::*;
    fn article(json: &str) -> Option<Article> { parse(json) }
    #[test] fn parses_typed_blocks_and_drops_the_repeated_title_heading() {
        let a = article(r#"{"Title":"The heading","Byline":"A Writer","Site":"Example","Date":"2026-01-02","Rtl":false,"Truncated":false,"Blocks":["1:The heading","p:First paragraph.","l:Item","n:1.\tOne","q:Quoted","c:let x = 1;\nlet y = 2;\n","zz","x:bad type","p:  "]}"#).unwrap();
        assert_eq!(a.blocks.iter().map(|b| b.0).collect::<String>(), "plnqc");
        assert_eq!(a.title, "The heading"); assert_eq!(a.byline, "A Writer"); assert_eq!(a.blocks[4].1, "let x = 1;\nlet y = 2;");
        assert_eq!(header_line(&a), "Example \u{b7} A Writer \u{b7} 2026-01-02 \u{b7} 1 min read");
    }
    #[test] fn a_page_without_blocks_is_not_an_article() { assert!(article(r#"{"Title":"x","Blocks":[]}"#).is_none()); assert!(article("not json").is_none()); assert!(article(r#"{"Title":"x"}"#).is_none()); }
    #[test] fn reading_time_rounds_up_from_230_words_a_minute() {
        let words = |n: usize| Article { title: String::new(), byline: String::new(), site: String::new(), date: String::new(), rtl: false, blocks: vec![('p', vec!["word"; n].join(" "))], truncated: false };
        assert_eq!(minutes(&words(10)), 1); assert_eq!(minutes(&words(230)), 1); assert_eq!(minutes(&words(231)), 2); assert_eq!(minutes(&words(2300)), 10);
    }
    #[test] fn rtf_is_ascii_escapes_specials_and_encodes_unicode() {
        let a = Article { title: "T {x}".into(), byline: String::new(), site: "s".into(), date: String::new(), rtl: false, blocks: vec![('2', "Back\\slash".into()), ('p', "caf\u{e9} \u{1F600} \u{4e2d}".into()), ('c', "a\nb".into()), ('l', "item".into())], truncated: true };
        let r = rtf(&a, "http://x.test", 0x00112233, 0x00AABBCC);
        assert!(r.is_ascii() && r.starts_with("{\\rtf1") && r.ends_with('}'));
        assert!(r.contains("T \\{x\\}") && r.contains("Back\\\\slash") && r.contains("caf\\u233?") && r.contains("\\u-10179?\\u-8704?") && r.contains("\\u20013?") && r.contains("a\\line b"));
        assert!(r.contains("\\red51\\green34\\blue17;") && r.contains("\\red204\\green187\\blue170;") && r.contains("shortened"));
        assert_eq!(r.matches('{').count() - r.matches("\\{").count(), r.matches('}').count() - r.matches("\\}").count(), "braces balance");
    }
    #[test] fn right_to_left_articles_use_rtl_paragraphs() {
        let a = Article { title: String::new(), byline: String::new(), site: String::new(), date: String::new(), rtl: true, blocks: vec![('p', "\u{5e9}\u{5dc}\u{5d5}\u{5dd}".into())], truncated: false };
        assert!(rtf(&a, "o", 0, 0).contains("\\rtlpar\\qr"));
    }
}
