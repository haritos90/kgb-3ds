//! Comments and string literals of Rust source, for rule tests.

/// A `//` comment, from its line.
pub struct Comment<'a> {
    pub line: usize,
    /// The text after the slashes.
    pub text: &'a str,
    /// Nothing but blanks before it on its line.
    pub is_alone: bool,
}

/// A string literal, as written between its quotes.
pub struct Literal<'a> {
    pub line: usize,
    pub text: &'a str,
    /// Inside `#[...]` or `#![...]`.
    pub in_attribute: bool,
}

#[derive(Default)]
pub struct Lexed<'a> {
    pub comments: Vec<Comment<'a>>,
    pub literals: Vec<Literal<'a>>,
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Where the literal at `at` holds its text, and ends.
fn string_end(bytes: &[u8], at: usize) -> Option<(usize, usize, usize)> {
    let mut start = at;
    if matches!(bytes[start], b'b' | b'c') {
        start += 1;
    }
    let is_raw = bytes.get(start) == Some(&b'r');
    let hashes = if is_raw { bytes[start + 1..].iter().take_while(|byte| **byte == b'#').count() } else { 0 };
    let quote = if is_raw { start + 1 + hashes } else { start };
    if bytes.get(quote) != Some(&b'"') {
        return None;
    }
    let mut end = quote + 1;
    while end < bytes.len() {
        match bytes[end] {
            b'\\' if !is_raw => end += 2,
            b'"' if bytes[end + 1..].iter().take(hashes).filter(|byte| **byte == b'#').count() == hashes => {
                return Some((quote + 1, end, end + 1 + hashes));
            }
            _ => end += 1,
        }
    }
    None
}

/// How long the character at `at` is; none for lifetimes.
fn char_length(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    if let Some(escaped) = rest.strip_prefix('\\') {
        return escaped.get(1..)?.find('\'').map(|end| end + 4);
    }
    let first = rest.chars().next()?;
    rest[first.len_utf8()..].starts_with('\'').then(|| first.len_utf8() + 2)
}

/// The comments and literals of `text`.
pub fn lexed(text: &str) -> Lexed<'_> {
    let bytes = text.as_bytes();
    let mut found = Lexed::default();
    let (mut at, mut line, mut has_code) = (0, 1, false);
    // Bracket depths where attributes began.
    let (mut depth, mut attributes): (usize, Vec<usize>) = (0, Vec::new());
    while at < bytes.len() {
        let byte = bytes[at];
        let after_word = at > 0 && is_word(bytes[at - 1]);
        match byte {
            b'\n' => {
                line += 1;
                has_code = false;
                at += 1;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
                found.comments.push(Comment { line, text: &text[at + 2..end], is_alone: !has_code });
                at = end;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let end = text[at..].find("*/").map_or(text.len(), |end| at + end + 2);
                line += text[at..end].matches('\n').count();
                at = end;
            }
            b'#' if text[at + 1..].starts_with('[') || text[at + 1..].starts_with("![") => {
                attributes.push(depth);
                has_code = true;
                at += 1;
            }
            b'[' => {
                depth += 1;
                has_code = true;
                at += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                has_code = true;
                if attributes.last() == Some(&depth) {
                    attributes.pop();
                }
                at += 1;
            }
            b'"' | b'b' | b'c' | b'r' if !after_word && string_end(bytes, at).is_some() => {
                let (start, end, next) = string_end(bytes, at).unwrap_or_default();
                let in_attribute = !attributes.is_empty();
                found.literals.push(Literal { line, text: &text[start..end], in_attribute });
                line += text[at..next].matches('\n').count();
                has_code = true;
                at = next;
            }
            b'\'' => {
                has_code = true;
                at += char_length(text, at).unwrap_or(1);
            }
            _ => {
                has_code |= !byte.is_ascii_whitespace();
                at += 1;
            }
        }
    }
    found
}
