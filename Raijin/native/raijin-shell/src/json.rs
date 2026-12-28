// A small, strict JSON reader for results of Raijin's own page scripts (reader text, media state). Bounded: input
// size, nesting depth and element count are limited, and anything malformed is rejected rather than guessed.
#[derive(Clone, Debug, PartialEq)]
pub enum Value { Null, Bool(bool), Num(f64), Str(String), Arr(Vec<Value>), Obj(Vec<(String, Value)>) }
impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> { if let Value::Obj(o) = self { o.iter().find(|(k, _)| k == key).map(|(_, v)| v) } else { None } }
    pub fn str(&self) -> Option<&str> { if let Value::Str(s) = self { Some(s) } else { None } }
    pub fn num(&self) -> Option<f64> { if let Value::Num(n) = self { Some(*n) } else { None } }
    pub fn bool(&self) -> Option<bool> { if let Value::Bool(b) = self { Some(*b) } else { None } }
    pub fn arr(&self) -> Option<&[Value]> { if let Value::Arr(a) = self { Some(a) } else { None } }
}
pub const MAX_BYTES: usize = 1024 * 1024;
// A JSON string literal for script arguments (quotes, backslashes, controls and the two JS line separators escaped).
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2); o.push('"');
    for c in s.chars() { match c { '"' => o.push_str("\\\""), '\\' => o.push_str("\\\\"), c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => o.push_str(&format!("\\u{:04x}", c as u32)), c => o.push(c) } }
    o.push('"'); o
}
// Compact JSON text for a value (used to rewrite a verified extension manifest).
pub fn to_string(v: &Value) -> String {
    match v {
        Value::Null => "null".into(), Value::Bool(b) => b.to_string(),
        Value::Num(n) => if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", *n as i64) } else { format!("{n}") },
        Value::Str(s) => quote(s),
        Value::Arr(a) => format!("[{}]", a.iter().map(to_string).collect::<Vec<_>>().join(",")),
        Value::Obj(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}:{}", quote(k), to_string(v))).collect::<Vec<_>>().join(",")),
    }
}
pub fn array(items: &[String]) -> String { format!("[{}]", items.iter().map(|s| quote(s)).collect::<Vec<_>>().join(",")) }
const MAX_DEPTH: usize = 16;
const MAX_ITEMS: usize = 20_000;

pub fn parse(text: &str) -> Option<Value> { parse_limited(text, MAX_BYTES, MAX_ITEMS) }
// Larger trusted-format documents (a published file catalog) with their own bounds.
pub fn parse_limited(text: &str, max_bytes: usize, max_items: usize) -> Option<Value> {
    if text.len() > max_bytes { return None; }
    let mut p = Parser { t: text, s: text.as_bytes(), i: 0, items: 0, max_items, without: &[] };
    let v = p.value(0)?; p.ws();
    (p.i == p.s.len()).then_some(v)
}
// The engine's own event text, of any size, leaving out the members named in `without` (null in the result). A paused request carries the
// whole body it uploads, which nothing here needs: read whole it was over the limit, and the upload was refused.
pub fn parse_without(text: &str, without: &[&str]) -> Option<Value> {
    let mut p = Parser { t: text, s: text.as_bytes(), i: 0, items: 0, max_items: MAX_ITEMS, without };
    let v = p.value(0)?; p.ws();
    (p.i == p.s.len()).then_some(v)
}
struct Parser<'a> { t: &'a str, s: &'a [u8], i: usize, items: usize, max_items: usize, without: &'a [&'a str] }
impl Parser<'_> {
    fn ws(&mut self) { while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') { self.i += 1; } }
    fn eat(&mut self, word: &[u8]) -> bool { if self.s[self.i..].starts_with(word) { self.i += word.len(); true } else { false } }
    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH { return None; }
        self.items += 1; if self.items > self.max_items { return None; }
        self.ws();
        match *self.s.get(self.i)? {
            b'n' => self.eat(b"null").then_some(Value::Null),
            b't' => self.eat(b"true").then_some(Value::Bool(true)),
            b'f' => self.eat(b"false").then_some(Value::Bool(false)),
            b'"' => self.string().map(Value::Str),
            b'[' => {
                self.i += 1; let mut out = Vec::new(); self.ws();
                if self.s.get(self.i) == Some(&b']') { self.i += 1; return Some(Value::Arr(out)); }
                loop { out.push(self.value(depth + 1)?); self.ws(); match *self.s.get(self.i)? { b',' => self.i += 1, b']' => { self.i += 1; return Some(Value::Arr(out)); } _ => return None } }
            }
            b'{' => {
                self.i += 1; let mut out = Vec::new(); self.ws();
                if self.s.get(self.i) == Some(&b'}') { self.i += 1; return Some(Value::Obj(out)); }
                loop {
                    self.ws(); let k = self.string()?; self.ws();
                    if self.s.get(self.i) != Some(&b':') { return None; } self.i += 1;
                    let v = if self.without.contains(&k.as_str()) { self.skip()?; Value::Null } else { self.value(depth + 1)? }; out.push((k, v)); self.ws();
                    match *self.s.get(self.i)? { b',' => self.i += 1, b'}' => { self.i += 1; return Some(Value::Obj(out)); } _ => return None }
                }
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i; while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') { self.i += 1; }
                std::str::from_utf8(&self.s[start..self.i]).ok()?.parse::<f64>().ok().filter(|n| n.is_finite()).map(Value::Num)
            }
            _ => None,
        }
    }
    // The end of a string's plain run: the next quote, backslash or control character.
    fn run(&mut self) { while self.i < self.s.len() && !matches!(self.s[self.i], b'"' | b'\\' | 0..=0x1F) { self.i += 1; } }
    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') { return None; } self.i += 1;
        let start = self.i; self.run();
        let mut out = self.t[start..self.i].to_string(); // the whole string, unless it has escapes
        loop {
            match *self.s.get(self.i)? {
                b'"' => { self.i += 1; return Some(out); }
                b'\\' => {
                    self.i += 1; let e = *self.s.get(self.i)?; self.i += 1;
                    out.push(match e { b'"' => '"', b'\\' => '\\', b'/' => '/', b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' => '\u{8}', b'f' => '\u{c}', b'u' => self.unicode()?, _ => return None });
                }
                0..=0x1F => return None,
                _ => { let from = self.i; self.run(); out.push_str(&self.t[from..self.i]); }
            }
        }
    }
    fn hex(&self, at: usize) -> Option<u32> { let h = self.s.get(at..at + 4)?; h.iter().all(u8::is_ascii_hexdigit).then(|| h.iter().fold(0, |n, b| n << 4 | (*b as char).to_digit(16).unwrap())) }
    // After `\u`: one character, joining a surrogate pair written as two escapes; half a pair is the replacement character.
    fn unicode(&mut self) -> Option<char> {
        let unit = self.hex(self.i)?; self.i += 4;
        if (0xD800..0xDC00).contains(&unit) && self.s[self.i..].starts_with(b"\\u") && let Some(low) = self.hex(self.i + 2).filter(|l| (0xDC00..0xE000).contains(l)) {
            self.i += 6; return char::from_u32(0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00));
        }
        Some(char::from_u32(unit).unwrap_or('\u{FFFD}'))
    }
    // Passes over a value without keeping it (`parse_without`).
    fn skip(&mut self) -> Option<()> {
        self.ws(); let mut open = 0usize;
        loop {
            match *self.s.get(self.i)? {
                b'"' => { self.i += 1; loop { match *self.s.get(self.i)? { b'"' => { self.i += 1; break; } b'\\' => self.i += 2, _ => self.i += 1 } } }
                b'[' | b'{' => { open += 1; self.i += 1; continue; }
                b']' | b'}' => { open = open.checked_sub(1)?; self.i += 1; }
                b',' | b':' | b' ' | b'\t' | b'\n' | b'\r' if open > 0 => { self.i += 1; continue; }
                b'-' | b'+' | b'.' | b'0'..=b'9' | b'a'..=b'z' | b'E' => while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'0'..=b'9' | b'a'..=b'z' | b'E') { self.i += 1; },
                _ => return None,
            }
            if open == 0 { return Some(()); }
        }
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn parses_script_results_and_rejects_damage() {
        let v = parse(r#"{"Title":"A \"q\" é😀","Blocks":["one","two"],"Truncated":false,"n":-1.5e2,"z":null}"#).unwrap();
        assert_eq!(v.get("Title").unwrap().str(), Some("A \"q\" \u{e9}\u{1F600}"));
        assert_eq!(v.get("Blocks").unwrap().arr().unwrap().len(), 2); assert_eq!(v.get("n").unwrap().num(), Some(-150.0));
        assert_eq!(parse("null"), Some(Value::Null));
        for bad in ["{", "[1,]", "{\"a\" 1}", "\"\u{1}\"", "1 2", "NaN", &"[".repeat(40)] { assert!(parse(bad).is_none(), "{bad}"); }
        assert!(parse(&format!("[{}0]", "0,".repeat(30_000))).is_none());
        let s = |t: &str| parse(t).and_then(|v| v.str().map(String::from));
        assert_eq!(s(r#""a\ud83d\ude00b\u00e9\n\/""#).as_deref(), Some("a\u{1F600}b\u{e9}\n/"));
        assert_eq!(s(r#""\ud83dx\ude00\ud83d\u0041""#).as_deref(), Some("\u{FFFD}x\u{FFFD}\u{FFFD}A"));
        for bad in [r#""\u12""#, r#""\u+123""#, r#""\x""#, r#"""#, r#""\"#] { assert!(parse(bad).is_none(), "{bad}"); }
    }
    #[test] fn an_event_is_read_without_its_upload() {
        let body = "x\\\"y]}".repeat(400_000); let text = format!(r#"{{"requestId":"1","request":{{"url":"https://a.test/","postData":"{body}","postDataEntries":[{{"bytes":"eA=="}},[1,-2.5e3,null,true]],"method":"POST"}},"n":[1]}}"#);
        assert!(parse(&text).is_none(), "over the ordinary limit");
        let v = parse_without(&text, &["postData", "postDataEntries"]).unwrap(); let r = v.get("request").unwrap();
        assert_eq!((r.get("method").unwrap().str(), r.get("postData"), r.get("postDataEntries"), v.get("n").unwrap().arr().unwrap().len()), (Some("POST"), Some(&Value::Null), Some(&Value::Null), 1));
        for bad in [r#"{"p":}"#, r#"{"p":"x}"#, r#"{"p":[1}"#, r#"{"p":]"#, r#"{"p":{"#, r#"{"p":"\"#] { assert!(parse_without(bad, &["p"]).is_none(), "{bad}"); }
    }
    #[test] #[ignore] fn parse_cost() {
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
        let big = format!(r#"{{"Rules":"{}"}}"#, "QUJD".repeat(2_500_000)); let t = std::time::Instant::now(); for _ in 0..5 { std::hint::black_box(parse_limited(&big, 1 << 30, 100)); } eprintln!("JSON 10 MB string {:.1} ms", ms(t) / 5.0);
        let event = format!(r#"{{"requestId":"interception-job-12.0","request":{{"url":"https://www.example.test/{}","method":"GET","headers":{{{}}}}},"resourceType":"Image"}}"#, "p".repeat(200), (0..14).map(|i| format!(r#""Header-Name-{i}":"some value \"{i}\" of ordinary length""#)).collect::<Vec<_>>().join(","));
        let t = std::time::Instant::now(); for _ in 0..20_000 { std::hint::black_box(parse(&event)); } eprintln!("JSON request event {:.2} us", ms(t) / 20.0);
    }
}
