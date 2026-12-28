//! Raijin: pattern matching that needs no compiled regex.
//!
//! [`matches`] answers a wildcard pattern (`*` and `^`) straight from its text, exactly as the regex
//! `compile_regex` would build for it. [`required_literal`] finds text every match of a `/regex/` filter
//! must contain, so that a filter whose text is absent is answered without compiling its regex.

use memchr::memmem;

/// uBO/ABP separator: anything but a letter, a digit, or one of `_ - . %` (`[^\w\d\._%-]`, ASCII).
fn is_separator(b: u8) -> bool {
    !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'%'))
}

/// Whether [`matches`] can answer this pattern. A backslash and `^^` have a different meaning in the
/// regex translation, and its `.*` does not cross a line break: those keep the regex.
pub(crate) fn supports(pattern: &str, text: &str) -> bool {
    memchr::memchr(b'\\', pattern.as_bytes()).is_none()
        && !pattern.contains("^^")
        && memchr::memchr(b'\n', text.as_bytes()).is_none()
}

/// Whether `segment` (no `*`) matches `text` at `at`; returns the end of the match. With `last`, a
/// final `^` also matches the end of the text.
fn segment_at(segment: &[u8], text: &[u8], at: usize, last: bool) -> Option<usize> {
    let (len, n) = (segment.len(), text.len());
    let at_end = last && at + len == n + 1 && segment[len - 1] == b'^';
    if at + len > n && !at_end {
        return None;
    }
    let end = (at + len).min(n);
    segment
        .iter()
        .zip(&text[at..end])
        .all(|(p, t)| p == t || (*p == b'^' && is_separator(*t)))
        .then_some(end)
}

/// Leftmost match of `segment` in `text` starting at or after `from`; returns the end of the match.
fn segment_find(segment: &[u8], text: &[u8], from: usize, last: bool) -> Option<usize> {
    let skip = segment.iter().take_while(|b| **b == b'^').count();
    let literal = &segment[skip..];
    let literal = &literal[..memchr::memchr(b'^', literal).unwrap_or(literal.len())];
    if literal.is_empty() {
        return (from..=text.len()).find_map(|at| segment_at(segment, text, at, last));
    }
    let mut search = from + skip;
    while search <= text.len() {
        let hit = search + memmem::find(&text[search..], literal)?;
        if let Some(end) = segment_at(segment, text, hit - skip, last) {
            return Some(end);
        }
        search = hit + 1;
    }
    None
}

/// Whether a wildcard pattern matches `text`, anchored to its start and/or end.
pub(crate) fn matches(pattern: &str, text: &str, left_anchor: bool, right_anchor: bool) -> bool {
    let text = text.as_bytes();
    let mut at = 0;
    let mut segments = pattern.as_bytes().split(|b| *b == b'*').peekable();
    let mut first = true;
    while let Some(segment) = segments.next() {
        let last = segments.peek().is_none();
        let anchored = first && left_anchor;
        first = false;
        if segment.is_empty() {
            continue; // either side of a `*`; an anchor there constrains nothing
        }
        let end = if last && right_anchor {
            // Must end the text: a final `^` either consumes the last byte or matches the end itself.
            let starts = [
                text.len().checked_sub(segment.len()),
                (segment[segment.len() - 1] == b'^')
                    .then(|| (text.len() + 1).checked_sub(segment.len()))
                    .flatten(),
            ];
            starts
                .into_iter()
                .flatten()
                .filter(|s| if anchored { *s == at } else { *s >= at })
                .find_map(|s| segment_at(segment, text, s, true))
        } else if anchored {
            segment_at(segment, text, at, last)
        } else {
            segment_find(segment, text, at, last)
        };
        match end {
            Some(end) => at = end,
            None => return false,
        }
    }
    true
}

/// The longest text that every match of this regex contains, or `None` when none is certain. It only
/// reads text outside groups and classes and gives up on anything that could change what text means
/// (top-level alternation, inline flags, look-around, unusual escapes).
pub(crate) fn required_literal(regex: &str) -> Option<String> {
    const SHORTEST: usize = 3;
    fn flush(run: &mut String, best: &mut String) {
        if run.len() > best.len() {
            std::mem::swap(run, best);
        }
        run.clear();
    }
    /// Index after the class opening at `i`.
    fn class_end(b: &[u8], mut i: usize) -> Option<usize> {
        i += 1;
        if b.get(i) == Some(&b'^') {
            i += 1;
        }
        if b.get(i) == Some(&b']') {
            i += 1;
        }
        loop {
            match b.get(i)? {
                b'\\' => i += 2,
                b'[' => return None,
                b']' => return Some(i + 1),
                _ => i += 1,
            }
        }
    }
    if !regex.is_ascii() {
        return None;
    }
    let b = regex.as_bytes();
    // `(?:` is a plain group; every other `(?` changes flags, names a group or looks around.
    if regex.match_indices("(?").any(|(i, _)| b.get(i + 2) != Some(&b':')) {
        return None;
    }
    let (mut run, mut best) = (String::new(), String::new());
    let (mut i, mut depth) = (0, 0usize);
    while i < b.len() {
        let c = b[i];
        match c {
            b'\\' => {
                let e = *b.get(i + 1)?;
                if matches!(e, b'<' | b'>') {
                    return None; // word boundaries, not text
                }
                i += 2;
                if e.is_ascii_punctuation() {
                    if depth == 0 {
                        run.push(e as char);
                    }
                    continue;
                }
                if !matches!(e, b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'b' | b'B') {
                    return None;
                }
                flush(&mut run, &mut best);
                continue;
            }
            b'[' => {
                i = class_end(b, i)?;
                flush(&mut run, &mut best);
                continue;
            }
            b'(' => {
                depth += 1;
                flush(&mut run, &mut best);
            }
            b')' => depth = depth.checked_sub(1)?,
            b'|' if depth == 0 => return None,
            _ if depth > 0 => {}
            b'*' | b'?' | b'{' => {
                // The character before it is optional (or repeated a number of times not read here).
                run.pop();
                flush(&mut run, &mut best);
                if c == b'{' {
                    i += memchr::memchr(b'}', &b[i..])?;
                }
            }
            b'+' | b'.' | b'^' | b'$' => flush(&mut run, &mut best),
            _ => run.push(c as char),
        }
        i += 1;
    }
    flush(&mut run, &mut best);
    (depth == 0 && best.len() >= SHORTEST).then_some(best)
}

#[cfg(test)]
#[path = "../tests/unit/glob.rs"]
mod unit_tests;
