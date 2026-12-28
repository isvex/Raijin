// Procedural cosmetic selectors (uBO `#?#` / `:has-text()` style filters) compiled into the task objects uBlock Origin Lite's procedural engine runs, with the same bounds on both sides:
// the publisher uses `compile_procedural(..).is_some()` at ingest (via `include!`) and the engine uses the JSON at output. The grammar: a base CSS selector (the shared bounded CSS grammar),
// then any mix of the operators below and plain CSS fragments (`:has-text(Ad) > p`), then optionally ONE action at the end. Arguments are plain bounded text; nothing here is ever run as code.
//   has-text(text | /re/flags)   matches-css(name: value | /re/flags)   matches-css-before / -after   matches-attr(name | "name"="value")   matches-path(text)   matches-media(query)
//   min-text-length(n)   upward(n 1-8 | selector)   xpath(expr)   others()   shadow(selector)   watch-attr(a,b)   has(...) / not(...) with a procedural argument (nested at most 2 deep)
//   actions: remove()   remove-attr(name)   remove-class(name)   style(safe declarations)
// `:has()` / `:not()` whose argument is plain CSS stay inside the CSS (the browser does them natively).
const PROC_OPS: [&str; 19] = ["matches-css-before", "matches-css-after", "min-text-length", "matches-media", "matches-attr", "matches-path", "matches-css", "remove-class", "remove-attr", "watch-attr", "has-text", "upward", "shadow", "others", "remove", "xpath", "style", "has", "not"];
const PROC_ACTIONS: [&str; 4] = ["remove-class", "remove-attr", "remove", "style"];
fn pj(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2); o.push('"');
    for c in s.chars() { match c { '"' => o.push_str("\\\""), '\\' => o.push_str("\\\\"), c if c < ' ' => o.push_str(&format!("\\u{:04x}", c as u32)), c => o.push(c) } }
    o.push('"'); o
}
// Any printable text (the lists carry words in many languages and regexes with {n} counts and escapes): an argument only ever reaches the page as a JSON string for the bundled engine, never as code or markup.
fn proc_char_ok(c: char) -> bool { !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}') }
fn proc_arg_ok(a: &str, max: usize) -> bool { !a.is_empty() && a.chars().count() <= max && a.chars().all(proc_char_ok) }
// Declarations for a `:style()` action: a short list of harmless visual properties with plain values (the same policy the native runner has always applied).
fn proc_safe_style(css: &str) -> Option<String> {
    const PROPS: &[&str] = &["display", "visibility", "height", "min-height", "max-height", "width", "min-width", "max-width", "margin", "margin-top", "margin-right", "margin-bottom", "margin-left", "padding", "padding-top", "padding-right", "padding-bottom", "padding-left", "opacity", "pointer-events", "overflow", "overflow-y", "overflow-x", "position", "top", "left", "right", "bottom", "z-index", "filter", "color", "background", "background-color", "background-image", "order", "clip-path", "border", "float", "clear", "font-size", "line-height", "transform"];
    let mut out = Vec::new();
    for d in css.split(';') {
        let d = d.trim(); if d.is_empty() { continue; }
        let (prop, value) = d.split_once(':')?; let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim(); let value = value.strip_suffix("!important").unwrap_or(value).trim();
        if !PROPS.contains(&prop.as_str()) || value.is_empty() || value.len() > 64 || !value.bytes().all(|b| b.is_ascii_alphanumeric() || b" .,%#-+/()".contains(&b)) || value.to_ascii_lowercase().contains("url") { return None; }
        out.push(format!("{prop}:{value}"));
    }
    if out.is_empty() || out.len() > 8 { return None; }
    Some(out.join(";"))
}
enum ProcSeg { Css(String), Op(&'static str, String) }
// True when the selector text uses a procedural operator (`:has()` and `:not()` alone are plain CSS).
pub fn proc_has_op(s: &str) -> bool { PROC_OPS.iter().filter(|o| !matches!(**o, "has" | "not")).any(|o| s.contains(&format!(":{o}("))) }
// Where the argument that starts at `start` ends (its closing parenthesis). A backslash takes the next character with it (`\(` in a pattern), and parentheses inside
// quotes do not count; an apostrophe that opens nothing (`:has-text(Don't miss)`) is only text.
fn proc_arg_end(b: &[u8], start: usize) -> Option<usize> {
    let find = |quotes: bool| {
        let (mut j, mut depth, mut quote) = (start, 1i32, None::<u8>);
        while j < b.len() {
            match (quote, b[j]) {
                (_, b'\\') => j += 1,
                (Some(q), c) => if c == q { quote = None; },
                (None, c @ (b'"' | b'\'')) if quotes => quote = Some(c),
                (None, b'(') => depth += 1,
                (None, b')') => { depth -= 1; if depth == 0 { return Some(j); } }
                _ => {}
            }
            j += 1;
        }
        None
    };
    find(true).or_else(|| find(false))
}
fn proc_split(raw: &str) -> Option<Vec<ProcSeg>> {
    let b = raw.as_bytes(); let (mut i, mut css, mut out) = (0usize, String::new(), Vec::new());
    while i < b.len() {
        if b[i] == b':' {
            if let Some(op) = PROC_OPS.iter().find(|o| raw[i + 1..].starts_with(**o) && b.get(i + 1 + o.len()) == Some(&b'(')) {
                let start = i + 2 + op.len(); let j = proc_arg_end(b, start)?;
                let arg = &raw[start..j];
                // `:has(` / `:not(` with a plain CSS argument is just CSS: keep the whole thing in the surrounding CSS text
                if matches!(*op, "has" | "not") && !proc_has_op(arg) { css.push_str(&raw[i..=j]); i = j + 1; continue; }
                // `div > :has-text(x)` and `div :has-text(x)` are about what is inside the div: the operator applies to any element there.
                if css.ends_with([' ', '>', '+', '~']) { css.push('*'); }
                if !css.is_empty() { out.push(ProcSeg::Css(std::mem::take(&mut css))); }
                out.push(ProcSeg::Op(op, arg.to_string())); i = j + 1; continue;
            }
        }
        let c = raw[i..].chars().next()?; css.push(c); i += c.len_utf8();
    }
    if !css.is_empty() { out.push(ProcSeg::Css(css)); }
    Some(out)
}
// The shared grammar is ASCII; words of other languages are accepted where they can only be text, inside a quoted attribute value (`a[aria-label="広告"]`).
fn proc_css_safe(s: &str) -> bool {
    if s.is_ascii() { return is_safe_css_selector(s); }
    let (mut out, mut quote) = (String::with_capacity(s.len()), None::<char>);
    for c in s.chars() {
        if !c.is_ascii() { if quote.is_none() || !proc_char_ok(c) { return false; } out.push('x'); continue; }
        match quote { Some(q) if c == q => quote = None, None if matches!(c, '"' | '\'') => quote = Some(c), _ => {} }
        out.push(c);
    }
    is_safe_css_selector(&out)
}
// A quoted argument is the text between the quotes (`:has-text('a, b')`, `:xpath('//p')`), as uBlock Origin reads it.
fn proc_unquote(a: &str) -> String {
    let Some(q) = a.chars().next().filter(|q| matches!(q, '"' | '\'')) else { return a.to_string() };
    let (mut out, mut chars) = (String::with_capacity(a.len()), a[1..].chars());
    while let Some(c) = chars.next() {
        if c == q { return if chars.next().is_none() { out } else { a.to_string() }; }
        if c != '\\' { out.push(c); continue; }
        match chars.next() { Some(n) if n == q || n == '\\' => out.push(n), Some(n) => { out.push('\\'); out.push(n); } None => return a.to_string() }
    }
    a.to_string()
}
fn proc_css_ok(s: &str, base: bool) -> bool {
    let t = s.trim(); if t.is_empty() { return false; }
    if base && !t.starts_with(['>', '+', '~']) { proc_css_safe(t) } else { proc_css_safe(&format!("a {}", t.trim_start())) || proc_css_safe(&format!("a{s}")) }
}
fn proc_regex_arg(v: &str) -> Option<String> {
    // `/source/flags` stays a regular expression, plain text becomes an exact, escaped match
    if v.len() > 2 && v.starts_with('/') { if let Some(end) = v.rfind('/').filter(|end| *end > 0) { let (src, flags) = (&v[1..end], &v[end + 1..]); if end > 1 && src.len() <= 128 && flags.bytes().all(|c| matches!(c, b'i' | b'm' | b'u')) { return Some(if flags.is_empty() { pj(src) } else { format!("[{},{}]", pj(src), pj(flags)) }); } } }
    let mut esc = String::from("^"); for c in v.chars() { if "\\^$.*+?()[]{}|/".contains(c) { esc.push('\\'); } esc.push(c); } esc.push('$');
    Some(pj(&esc))
}
fn proc_task(op: &str, arg: &str, depth: u8) -> Option<String> {
    Some(match op {
        "has-text" => { let arg = proc_unquote(arg); let arg = arg.as_str(); if !proc_arg_ok(arg, 512) { return None; } format!("[\"has-text\",{}]", pj(arg)) }
        "min-text-length" => { if arg.is_empty() || arg.len() > 5 || !arg.bytes().all(|b| b.is_ascii_digit()) { return None; } format!("[\"min-text-length\",{arg}]") }
        "upward" => { if arg.len() == 1 && (b'1'..=b'8').contains(&arg.as_bytes()[0]) { format!("[\"upward\",{arg}]") } else if proc_arg_ok(arg, 512) && proc_css_safe(arg) { format!("[\"upward\",{}]", pj(arg)) } else { return None; } }
        "matches-css" | "matches-css-before" | "matches-css-after" => {
            let (name, value) = arg.split_once(':')?; let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            if name.is_empty() || name.len() > 40 || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-') || !proc_arg_ok(value, 512) { return None; }
            format!("[\"{op}\",{{\"name\":{},\"value\":{}}}]", pj(&name), proc_regex_arg(value)?)
        }
        "matches-attr" => {
            let (name, value) = match arg.split_once('=') { Some((n, v)) => (n.trim(), v.trim()), None => (arg.trim(), "") };
            let unq = |s: &str| s.strip_prefix('"').and_then(|x| x.strip_suffix('"')).unwrap_or(s).to_string(); let (name, value) = (unq(name), unq(value));
            if !proc_arg_ok(&name, 256) || (!value.is_empty() && !proc_arg_ok(&value, 256)) { return None; }
            format!("[\"matches-attr\",{{\"attr\":{},\"value\":{}}}]", pj(&name), pj(&value))
        }
        "matches-path" if arg.starts_with('~') => format!("[\"not\",{{\"selector\":\"\",\"tasks\":[{}]}}]", proc_task(op, &arg[1..], depth)?), // every page but these
        "matches-path" | "matches-media" | "xpath" => { let arg = proc_unquote(arg); let arg = arg.as_str(); if !proc_arg_ok(arg, 512) { return None; } format!("[\"{op}\",{}]", pj(arg)) }
        "others" => { if !arg.is_empty() { return None; } "[\"others\",\"\"]".to_string() }
        "shadow" => { if !proc_arg_ok(arg, 512) || !proc_css_safe(arg) { return None; } format!("[\"shadow\",{}]", pj(arg)) }
        "watch-attr" => {
            let names: Vec<&str> = arg.split(',').map(str::trim).collect();
            if names.is_empty() || names.len() > 8 || !names.iter().all(|n| !n.is_empty() && n.len() <= 32 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')) { return None; }
            format!("[\"watch-attr\",[{}]]", names.iter().map(|n| pj(n)).collect::<Vec<_>>().join(","))
        }
        "has" | "not" => { if depth >= 2 { return None; } format!("[\"{op}\",{}]", proc_object(arg, depth + 1, true)?) }
        _ => return None,
    })
}
// `{"selector":...,"tasks":[...]}` (plus an action at the top level); `relative` arguments (of has/not) may begin with a combinator and may be empty.
fn proc_object(raw: &str, depth: u8, relative: bool) -> Option<String> {
    if raw.len() > 1536 { return None; }
    let segs = proc_split(raw)?; let n = segs.len(); if n == 0 { return None; }
    // Without a selector in front the search starts at the document: `:xpath(...)` finds elements by itself, `:matches-path(...)` and `:matches-media(...)` need one after them.
    let from_document = match &segs[0] { ProcSeg::Op("xpath", _) => true, ProcSeg::Op("matches-path" | "matches-media", _) => matches!(segs.get(1), Some(ProcSeg::Css(_))), _ => false };
    let (mut selector, mut tasks, mut action): (String, Vec<String>, Option<String>) = (String::new(), Vec::new(), None);
    for (k, seg) in segs.into_iter().enumerate() {
        match seg {
            ProcSeg::Css(c) => {
                if k == 0 { if !(proc_css_ok(&c, true)) { return None; } selector = c.trim().to_string(); }
                else { if !proc_css_ok(&c, false) { return None; } tasks.push(format!("[\"spath\",{}]", pj(&c))); }
            }
            ProcSeg::Op(op, arg) => {
                if k == 0 && !relative && !from_document { return None; }
                if PROC_ACTIONS.contains(&op) {
                    if depth != 0 || k != n - 1 || action.is_some() { return None; }
                    action = Some(match op {
                        "remove" => { if !arg.is_empty() { return None; } "[\"remove\",\"\"]".to_string() }
                        "remove-attr" | "remove-class" => { if !(proc_arg_ok(&arg, 40) && arg.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b)) || arg.len() > 2 && arg.starts_with('/') && arg.ends_with('/') && proc_arg_ok(&arg, 128)) { return None; } format!("[\"{op}\",{}]", pj(&arg)) }
                        _ => format!("[\"style\",{}]", pj(&proc_safe_style(&arg)?.split(';').map(|d| format!("{d}!important")).collect::<Vec<_>>().join(";"))), // the page's own style must not win (the engine library's runner sets every one as important too)
                    });
                } else { tasks.push(proc_task(op, &arg, depth)?); }
            }
        }
    }
    if tasks.is_empty() && action.is_none() { return None; }
    let mut out = format!("{{\"selector\":{},\"tasks\":[{}]", pj(&selector), tasks.join(","));
    if let Some(a) = action { out.push_str(&format!(",\"action\":{a}")); }
    out.push('}'); Some(out)
}
// The task object for one procedural selector, or None when anything is outside the bounded grammar.
pub fn compile_procedural(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > 1536 || !raw.chars().all(proc_char_ok) || !proc_has_op(raw) { return None; }
    proc_object(raw, 0, false)
}
#[cfg(test)] mod procedural_compile_tests {
    use super::compile_procedural as c;
    #[test] fn compiles_the_operator_families_into_task_objects_and_refuses_the_rest() {
        assert_eq!(c("div:has-text(Ad)").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"]]}"#);
        assert_eq!(c("div:has-text(/x|y/i):upward(2)").unwrap(), r#"{"selector":"div","tasks":[["has-text","/x|y/i"],["upward",2]]}"#);
        assert_eq!(c("span:upward(div.card)").unwrap(), r#"{"selector":"span","tasks":[["upward","div.card"]]}"#);
        assert_eq!(c("div:matches-css(z-index: /^2147/)").unwrap(), r#"{"selector":"div","tasks":[["matches-css",{"name":"z-index","value":"^2147"}]]}"#.replace("\"^2147\"", "\"^2147\""));
        assert!(c("div:matches-css-before(content: /x/i)").unwrap().contains(r#"["x","i"]"#));
        assert!(c("div:matches-css(display: block)").unwrap().contains(r#""value":"^block$""#));
        assert_eq!(c("div:matches-attr(\"data-x\"=\"y\")").unwrap(), r#"{"selector":"div","tasks":[["matches-attr",{"attr":"data-x","value":"y"}]]}"#);
        assert_eq!(c("div:min-text-length(50):others()").unwrap(), r#"{"selector":"div","tasks":[["min-text-length",50],["others",""]]}"#);
        assert_eq!(c("div:has-text(Ad) > p").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"],["spath"," > p"]]}"#);
        assert_eq!(c("div:xpath(//p):matches-path(/home)").unwrap(), r#"{"selector":"div","tasks":[["xpath","//p"],["matches-path","/home"]]}"#);
        assert_eq!(c("div:has(> a:has-text(x))").unwrap(), r#"{"selector":"div","tasks":[["has",{"selector":"> a","tasks":[["has-text","x"]]}]]}"#);
        assert_eq!(c("div:not(:has-text(x))").unwrap(), r#"{"selector":"div","tasks":[["not",{"selector":"","tasks":[["has-text","x"]]}]]}"#);
        assert_eq!(c("div:has-text(Ad):remove()").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"]],"action":["remove",""]}"#);
        assert_eq!(c("div:has-text(Ad):remove-attr(class)").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"]],"action":["remove-attr","class"]}"#);
        assert_eq!(c("div:has-text(Ad):remove-class(ad)").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"]],"action":["remove-class","ad"]}"#);
        assert_eq!(c("div:has-text(Ad):style(opacity: 0 !important)").unwrap(), r#"{"selector":"div","tasks":[["has-text","Ad"]],"action":["style","opacity:0!important"]}"#);
        assert!(c("div:shadow(.x):watch-attr(class, style)").is_some() && c(".a:has(> .b):has-text(x)").unwrap().starts_with(r#"{"selector":".a:has(> .b)""#));
        for bad in ["", "div", "div:hover", "div:has(.x)", ":has-text(x)", "div:has-text()", "div:has-text(x):remove():remove()", "div:remove():has-text(x)", "div:style(background: url(http://e/x))", "div:style(behavior: x)",
            "div:upward(9)", "div:upward(1px 2)", "div:min-text-length(x)", "div:matches-css(display)", "div:matches-css(DISPLAY!: b)", "div:others(x)", "div:has-text(x", "{a}:has-text(x)",
            "div:has(:not(:has(:has-text(x))))", "div:remove-attr(on click)", "div:watch-attr()", "div:has-text(x) > ", "a;b:has-text(x)"] { assert!(c(bad).is_none(), "{bad}"); }
        assert!(c(&format!("div:has-text({})", "x".repeat(600))).is_none());
    }
}
#[cfg(test)] mod procedural_text_tests {
    use super::*;
    #[test] fn rules_that_start_at_the_document_quotes_and_other_scripts() {
        let c = |s: &str| compile_procedural(s);
        assert_eq!(c("div:has-text(Don't miss)").unwrap(), r#"{"selector":"div","tasks":[["has-text","Don't miss"]]}"#);
        assert_eq!(c("div:has-text('a, b')").unwrap(), r#"{"selector":"div","tasks":[["has-text","a, b"]]}"#);
        assert_eq!(c(r#":xpath('//*[contains(text(),"VPN")]'):upward(2)"#).unwrap(), r#"{"selector":"","tasks":[["xpath","//*[contains(text(),\"VPN\")]"],["upward",2]]}"#);
        assert_eq!(c(r#":matches-path(/search/) div[role="article"] > a:upward(2)"#).unwrap(), r#"{"selector":"","tasks":[["matches-path","/search/"],["spath"," div[role=\"article\"] > a"],["upward",2]]}"#);
        assert_eq!(c(":matches-path(~/shop) a.ad").unwrap(), r#"{"selector":"","tasks":[["not",{"selector":"","tasks":[["matches-path","/shop"]]}],["spath"," a.ad"]]}"#);
        // The operator after a combinator is about any element there, not about the element before it.
        assert_eq!(c("div.a :has-text(x)").unwrap(), r#"{"selector":"div.a *","tasks":[["has-text","x"]]}"#);
        assert_eq!(c("div.a > :has-text(x)").unwrap(), r#"{"selector":"div.a > *","tasks":[["has-text","x"]]}"#);
        assert!(c(r#"div:has(a[aria-label="広告"]):style(height: 0 !important)"#).unwrap().contains("広告"));
        assert!(c(r"li:has(.x:matches-css-before(content:/^url\(\Sdata:image\/png/))").is_some() && c("img:remove-attr(/data-.+/)").is_some() && c("body:style(background-image:none !important)").is_some());
        for bad in [":matches-path(/x)", ":matches-media(print):remove()", ":has-text(x)", "div広告:has-text(x)", ".広告:has-text(x)", "a[b=\"\u{2028}\"]:has-text(x)", "body:style(background-image:url(x))", "img:remove-attr(/a/ b)"] { assert!(c(bad).is_none(), "{bad}"); }
    }
    #[test] fn arguments_may_be_any_printable_text_including_other_scripts_regex_counts_and_escapes() {
        let c = compile_procedural(r"div.feed:has(span.sub:has-text(/Anzeige|Sponsored|促銷內容|프로모션|Treść promowana/))").unwrap();
        assert!(c.contains("促銷內容") && c.contains("프로모션"), "{c}");
        assert!(compile_procedural(r"body > [id][class] > [class]:matches-css(z-index:/^2147483[0-9]{3}$/)").is_some());
        assert!(compile_procedural(r"img[alt]:not(:matches-attr(alt=/.*\shttps:\/\/t\.co\/[\w]{10}$/))").is_some());
        assert!(compile_procedural("div:has-text(a\u{2028}b)").is_none() && compile_procedural("div:has-text(a\u{0007}b)").is_none(), "control and line-separator characters are refused");
        assert!(compile_procedural(&format!("div:has-text({})", "x".repeat(513))).is_none());
    }
}
