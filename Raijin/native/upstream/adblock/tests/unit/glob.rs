use super::*;
use crate::regex_manager::compile_regex;

/// Deterministic generator: the cases are the same in every run.
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
    fn text(&mut self, alphabet: &[char], longest: usize) -> String {
        let n = self.below(longest + 1);
        (0..n)
            .map(|_| alphabet[self.below(alphabet.len())])
            .collect()
    }
}

#[test]
fn wildcard_patterns_answer_like_their_regex() {
    let mut r = Random(0x9e37_79b9_7f4a_7c15);
    let pattern_chars = ['a', 'b', 'a', 'b', '*', '^', '^', '/', '.', '-', '?', '$', '|', 'é'];
    let text_chars = ['a', 'b', 'a', 'b', '/', '.', '-', '?', '%', '_', '$', '|', 'é'];
    let (mut compared, mut matched) = (0, 0);
    for _ in 0..40_000 {
        let pattern = r.text(&pattern_chars, 7);
        let (left, right) = (r.below(2) == 1, r.below(2) == 1);
        let regex = compile_regex(std::iter::once(pattern.as_str()), right, left, false);
        for _ in 0..8 {
            let text = r.text(&text_chars, 10);
            if !supports(&pattern, &text) {
                continue;
            }
            let expected = regex.is_match(&text);
            assert_eq!(
                matches(&pattern, &text, left, right),
                expected,
                "pattern {pattern:?} text {text:?} left {left} right {right}"
            );
            compared += 1;
            matched += usize::from(expected);
        }
    }
    assert!(compared > 200_000 && matched > 20_000, "{compared} {matched}");
}

#[test]
fn separators_and_anchors() {
    assert!(matches("/a^", "x/a", false, false)); // the end counts as a separator
    assert!(matches("/a^", "x/a?b", false, false));
    assert!(!matches("/a^", "x/ab", false, false));
    assert!(!matches("/a^*b", "x/a", false, false));
    assert!(matches("a*c", "abc", true, true));
    assert!(!matches("a*c", "abcd", true, true));
    assert!(matches("a^", "a/", true, true));
    assert!(matches("a^", "a", true, true));
    assert!(matches("", "anything", true, true));
    assert!(!supports("a\\b", "a") && !supports("a^^", "a") && !supports("a", "a\nb"));
}

#[test]
fn text_every_match_contains() {
    let of = |r: &str| required_literal(r);
    assert_eq!(of(r"^https:\/\/[a-z]{15,}\.monster\/\?[0-9a-f]{16,}$").as_deref(), Some(".monster/?"));
    assert_eq!(of(r"(https?:\/\/)104\.154\..{100,}").as_deref(), Some("104.154."));
    assert_eq!(of(r"\/verify\b").as_deref(), Some("/verify"));
    assert_eq!(of("abcd?").as_deref(), Some("abc")); // the d is optional
    assert_eq!(of("abcd*?xy").as_deref(), Some("abc"));
    assert_eq!(of("abcd+").as_deref(), Some("abcd"));
    assert_eq!(of("abcd{0,2}").as_deref(), Some("abc"));
    assert_eq!(of("(?:optional)?abc").as_deref(), Some("abc"));
    for uncertain in ["abc|def", "(?i)abc", "(?=abc)", r"abc\x41", "ab", "(abc)", r"abc\<", "[[:alpha:]]abc", "abcé"] {
        assert_eq!(of(uncertain), None, "{uncertain}");
    }
}

#[test]
fn required_text_is_in_every_match() {
    let mut r = Random(0x2545_f491_4f6c_dd1d);
    let parts = [
        "abc", "cab", "a", "b", "ab", "c", "(a|b)", "(?:ab)?", "[ab]", "[^a]", "a?", "b*", "c+", "a{0,2}", "b{2}",
        r"\/", r"\.", r"\d?", ".", "(c(a)?)*", r"[\]a]", "^", "$",
    ];
    let mut hits = 0;
    for _ in 0..60_000 {
        let n = 2 + r.below(8);
        let regex: String = (0..n).map(|_| parts[r.below(parts.len())]).collect();
        let Some(literal) = required_literal(&regex) else { continue };
        let Ok(compiled) = regex::bytes::RegexBuilder::new(&regex).unicode(false).build() else { continue };
        for _ in 0..30 {
            let text = r.text(&['a', 'b', 'c', 'a', 'b', '/', '.', ']'], 12);
            if compiled.is_match(text.as_bytes()) {
                hits += 1;
                assert!(text.contains(&literal), "regex {regex:?} text {text:?} literal {literal:?}");
            }
        }
    }
    assert!(hits > 1_000, "{hits}");
}

#[test]
fn an_unsupported_regex_does_not_disable_the_filters_fused_with_it() {
    let engine = crate::Engine::new_with_list_text(
        "/^https:\\/\\/[a-z]+\\.test\\/[a-z]+\\?rnd=[a-z0-9]{8}$/$script\n/^https:\\/\\/v2\\.(?=a)test\\/$/$script",
    );
    let request = crate::request::Request::new(
        "https://ads.test/tag?rnd=abcd1234",
        "https://page.example/",
        "script",
        "",
    )
    .unwrap();
    assert!(engine.check_network_request(&request).should_block());
}
