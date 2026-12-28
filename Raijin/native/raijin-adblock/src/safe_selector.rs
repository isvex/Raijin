// A bounded CSS selector grammar for list-provided cosmetic filters, shared by the publisher (ingest, via `include!`) and the engine (output) so both accept exactly the same text.
// A selector passes only if it parses completely as: a comma list of compound selectors joined by descendant/child/sibling combinators, each compound being a type or `*`, `#id`, `.class`,
// `[attr]` / `[attr op "value"]` (op: = ~= |= ^= $= *=, optional `i`/`s`), and these pseudo-classes only: first-child last-child only-child first-of-type last-of-type only-of-type empty
// checked root, nth-child/nth-last-child/nth-of-type/nth-last-of-type(An+B | odd | even), and not/is/where/has(...) with a nested selector list (at most 3 deep; `has` takes a relative list
// and may name `:scope`). No braces, semicolons, `@`, `<`, comments (the only escapes are a backslash before punctuation inside a name), pseudo-elements or procedural operators: the text can only ever be a selector.
// Text outside ASCII passes only inside a quoted attribute value (`[aria-label="Akceptuję"]`). At most 512 bytes.
// Anything outside this grammar is not rejected here: the callers keep their older, narrower acceptance as a fallback.
pub fn is_safe_css_selector(s: &str) -> bool {
    if s.is_empty() || s.len() > 512 || s.bytes().any(|b| b < b' ' || b == 0x7f) { return false; }
    let mut p = SelParser { b: s.as_bytes(), i: 0, in_has: false };
    p.list(false, 0) && p.i == p.b.len()
}
struct SelParser<'a> { b: &'a [u8], i: usize, in_has: bool }
impl SelParser<'_> {
    fn peek(&self) -> Option<u8> { self.b.get(self.i).copied() }
    fn ws(&mut self) -> bool { let start = self.i; while self.peek() == Some(b' ') { self.i += 1; } self.i > start }
    // A backslash before one punctuation character, which then is an ordinary part of the name (`.lg\:flex`, `.w-\[250px\]`). Braces, `;`, `,`, `<`, `>`,
    // `@`, the backslash itself and hex escapes (letters and digits) stay refused.
    fn escape(&mut self) -> bool {
        let punct = self.peek() == Some(b'\\') && self.b.get(self.i + 1).is_some_and(|c| b"[]:/.()!%#&*+=?^|~$'\"".contains(c));
        if punct { self.i += 2; }
        punct
    }
    fn ident(&mut self) -> bool {
        let start = self.i;
        match self.peek() { Some(c) if c.is_ascii_alphabetic() || c == b'_' => self.i += 1, Some(b'-') if self.b.get(self.i + 1).is_some_and(|n| n.is_ascii_alphabetic() || matches!(*n, b'_' | b'-' | b'\\')) => self.i += 1, _ => if !self.escape() { return false } }
        loop { if self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') { self.i += 1; } else if !self.escape() { break; } }
        self.i - start <= 128
    }
    fn list(&mut self, relative: bool, depth: u8) -> bool {
        if depth > 3 { return false; }
        loop {
            self.ws();
            if relative && matches!(self.peek(), Some(b'>' | b'+' | b'~')) { self.i += 1; self.ws(); }
            if !self.complex(relative, depth) { return false; }
            self.ws();
            if self.peek() == Some(b',') { self.i += 1; continue; }
            return true;
        }
    }
    fn complex(&mut self, relative: bool, depth: u8) -> bool {
        if !self.compound(relative, depth) { return false; }
        loop {
            let had_space = self.ws();
            match self.peek() {
                Some(b'>' | b'+' | b'~') => { self.i += 1; self.ws(); if !self.compound(relative, depth) { return false; } }
                None | Some(b',' | b')') => return true,
                _ => { if !had_space || !self.compound(relative, depth) { return false; } }
            }
        }
    }
    fn compound(&mut self, relative: bool, depth: u8) -> bool {
        let mut any = false; let star = self.peek() == Some(b'*'); let mut qualifiers = 0;
        if star { self.i += 1; any = true; } else if self.peek().is_some_and(|c| c.is_ascii_alphabetic()) { if !self.ident() { return false; } any = true; }
        loop {
            match self.peek() {
                Some(b'#' | b'.') => { self.i += 1; if !self.ident() { return false; } qualifiers += 1; }
                Some(b'[') => { if !self.attr() { return false; } qualifiers += 1; }
                Some(b':') => {
                    // `*:has(...)` (every element tested) is refused as needlessly expensive
                    if star && qualifiers == 0 && self.b[self.i..].len() >= 5 && self.b[self.i..self.i + 5].eq_ignore_ascii_case(b":has(") { return false; }
                    if !self.pseudo(relative, depth) { return false; } qualifiers += 1;
                }
                // a bare `*` as a whole compound inside `:has(...)` (any child at all) is refused too
                _ => return any && !(star && qualifiers == 0 && self.in_has),
            }
            any = true;
        }
    }
    fn attr(&mut self) -> bool {
        self.i += 1; self.ws();
        if !self.ident() { return false; }
        self.ws();
        if self.peek() == Some(b']') { self.i += 1; return true; }
        let op = match (self.peek(), self.b.get(self.i + 1)) { (Some(b'='), _) => 1, (Some(b'~' | b'|' | b'^' | b'$' | b'*'), Some(b'=')) => 2, _ => return false };
        self.i += op; self.ws();
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.i += 1;
                while let Some(c) = self.peek() { if c == q { break; } if matches!(c, b'\\' | b'{' | b'}' | b'<') { return false; } self.i += 1; }
                if self.peek() != Some(q) { return false; } self.i += 1;
            }
            _ => { let start = self.i; while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.')) { self.i += 1; } if self.i == start { return false; } }
        }
        let spaced = self.ws();
        if spaced && matches!(self.peek(), Some(b'i' | b's' | b'I' | b'S')) && self.b.get(self.i + 1) == Some(&b']') { self.i += 1; }
        self.ws();
        if self.peek() != Some(b']') { return false; }
        self.i += 1; true
    }
    fn pseudo(&mut self, relative: bool, depth: u8) -> bool {
        self.i += 1;
        if self.peek() == Some(b':') { return false; }
        let start = self.i; if !self.ident() { return false; }
        let name = String::from_utf8_lossy(&self.b[start..self.i]).to_ascii_lowercase();
        let open = self.peek() == Some(b'(');
        match name.as_str() {
            "first-child" | "last-child" | "only-child" | "first-of-type" | "last-of-type" | "only-of-type" | "empty" | "checked" | "root" => !open,
            "scope" => !open && relative,
            "not" | "is" | "where" | "has" => {
                if !open { return false; } self.i += 1;
                // CSS does not allow `:has()` inside `:has()`: such a selector is invalid and would void the whole rule
                if name == "has" && self.in_has { return false; }
                let outer = self.in_has; if name == "has" { self.in_has = true; }
                let listed = self.list(name == "has", depth + 1); self.in_has = outer;
                if !listed { return false; }
                self.ws(); if self.peek() != Some(b')') { return false; } self.i += 1; true
            }
            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                if !open { return false; } self.i += 1;
                let from = self.i; while self.peek().is_some_and(|c| c != b')') { self.i += 1; }
                let arg = String::from_utf8_lossy(&self.b[from..self.i]).to_ascii_lowercase(); let arg = arg.trim();
                let ok = matches!(arg, "odd" | "even") || (!arg.is_empty() && arg.len() <= 16 && arg.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'n' | b'+' | b'-' | b' ')) && arg.bytes().any(|c| c.is_ascii_digit() || c == b'n'));
                if !ok || self.peek() != Some(b')') { return false; } self.i += 1; true
            }
            _ => false,
        }
    }
}
#[cfg(test)] mod safe_selector_tests {
    use super::is_safe_css_selector as ok;
    #[test] fn accepts_real_list_selectors_and_nothing_that_could_escape_a_rule() {
        for good in [".ad", "#AD_160", "div.ad-slot", ".a > .b", "a + b ~ c", "div[class^=\"Layout-sc-\"] > div[style^=\"transition:\"]", "a[href*=\"aclick\" i]", "div:not(.x):not([id])", "p:nth-child(2n+1)", "li:first-child",
            ".y100:has([data-block-type=\"ad\"])", "div:has(> a.ad)", ".x:has(:scope > div:only-child > img[src^=\"https://v.wpimg.pl/\"])", "div:is(.a, .b) > span", "[style]:has([href*=\"&utm_source\"])", "*", "a,b",
            ".lg\\:flex", ".bottom-\\[50px\\]", "div.\\!bottom-0 > a", "#a\\/b", ".-\\[x\\]", "[aria-label=\"Zgoda na użycie\"] > a", "a[title='広告']", ".w-1\\/2", ".x\\=\\="] {
            assert!(ok(good), "{good}");
        }
        for bad in ["", "a{b}", "a;b", "a\\31 b", "a:hover", "a::before", "a:has-text(x)", "a:matches-css(x)", "a:upward(2)", "a:xpath(//a)", "a:remove()", "a:style(x)", "div[a=\"x\\\"]", "div[a=\"<x>\"]", "@a", "a /* c */",
            "a:not(:not(:not(:not(.x))))", "a:has(", "a:has(.b:has(.c))", "*:has(.ad)", ".card:has(*)", "a:has()", "a:nth-child(x)", "[a", "a >", "> a", ".1a", "a[b=]", "a[b=\"c\"", "a:scope", ".rekläme", "#広告", "a[title=広告]", "a[b=\"é\n\"]", "a:nth-child(é)", "żx",
            "a\\{b", "a\\}b", "a\\;b", "a\\,b", "a\\\\b", "a\\@b", "a\\<b", "a\\", "\\31 a", ".a\\ b", ".a\\:hover{x}", ".a\\/* c */"] {
            assert!(!ok(bad), "{bad}");
        }
        assert!(!ok(&"a ".repeat(300)), "length bound");
    }
}
