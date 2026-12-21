//! Packed pages without comments and needless white space.

/// Words a pattern may follow; elsewhere a slash divides.
const PATTERN_AFTER: [&str; 14] = [
    "return",
    "typeof",
    "case",
    "do",
    "else",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "instanceof",
    "yield",
    "await",
];
const SCRIPT: [&str; 2] = ["<script>", "</script>"];
const STYLE: [&str; 2] = ["<style>", "</style>"];
/// Characters a style needs no space beside.
const STYLE_TIGHT: &[u8] = b"{};,>";
/// After these a statement goes on; no semicolon comes.
const GOES_ON_AFTER: &[u8] = b";,{([=*%&|^!~?:<>";
/// Before these it goes on, or a semicolon comes anyway.
const GOES_ON_BEFORE: &[u8] = b".,;:?)]}=";

/// What stood between a token and the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    Touching,
    Blank,
    LineBreak,
}

/// One token of a script and the gap before it.
#[derive(Debug, PartialEq, Eq)]
pub struct Token<'a> {
    pub text: &'a str,
    pub gap: Gap,
}

/// `page` with its scripts, styles and markup squeezed.
pub fn strip(page: &str) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page;
    while let Some((at, [open, close])) =
        [SCRIPT, STYLE].into_iter().filter_map(|tags| Some((rest.find(tags[0])?, tags))).min_by_key(|(at, _)| *at)
    {
        let body = at + open.len();
        let Some(length) = rest[body..].find(close) else { break };
        let text = &rest[body..body + length];
        out.push_str(&markup(&rest[..at]));
        out.push_str(open);
        out.push_str(&if open == SCRIPT[0] { script(text) } else { style(text) });
        out.push_str(close);
        rest = &rest[body + length + close.len()..];
    }
    out + &markup(rest)
}

/// Markup with each blank run across lines made one break.
fn markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if !character.is_ascii_whitespace() {
            out.push(character);
            continue;
        }
        let mut run = String::from(character);
        while let Some(next) = chars.next_if(char::is_ascii_whitespace) {
            run.push(next);
        }
        out.push_str(if run.contains('\n') { "\n" } else { &run });
    }
    out
}

/// A script's tokens; breaks kept, blanks only where needed.
pub fn script(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for token in tokens(text) {
        if let (Some(&last), Some(&first)) = (out.as_bytes().last(), token.text.as_bytes().first()) {
            match token.gap {
                Gap::LineBreak if !GOES_ON_AFTER.contains(&last) && !GOES_ON_BEFORE.contains(&first) => out.push('\n'),
                Gap::LineBreak | Gap::Blank if !joins(last, first) => out.push(' '),
                Gap::LineBreak | Gap::Blank | Gap::Touching => {}
            }
        }
        out.push_str(token.text);
    }
    out
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || !byte.is_ascii()
}

/// Whether two tokens may touch without reading as others.
fn joins(last: u8, first: u8) -> bool {
    let merges = (is_word(last) && is_word(first))
        || (last == first && matches!(last, b'+' | b'-'))
        || (last == b'/' && matches!(first, b'/' | b'*'));
    !merges
}

/// A script's tokens; comments go, line breaks are noted.
pub fn tokens(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut found: Vec<Token<'_>> = Vec::new();
    // Open braces in each template's current `${…}`.
    let mut templates: Vec<usize> = Vec::new();
    let (mut at, mut gap) = (0, Gap::Touching);
    while let Some(&byte) = bytes.get(at) {
        let rest = &bytes[at..];
        if byte.is_ascii_whitespace() || rest.starts_with(b"/*") {
            gap = if byte == b'\n' { Gap::LineBreak } else { gap.max(Gap::Blank) };
            at = if byte == b'/' { text[at + 2..].find("*/").map_or(bytes.len(), |end| at + end + 4) } else { at + 1 };
            continue;
        }
        if rest.starts_with(b"//") {
            at += rest.iter().take_while(|next| **next != b'\n').count();
            continue;
        }
        let end = match byte {
            b'\'' | b'"' => quoted(bytes, at + 1, byte),
            b'`' => template(bytes, at + 1, &mut templates),
            b'}' if templates.last() == Some(&0) => {
                templates.pop();
                template(bytes, at + 1, &mut templates)
            }
            b'/' if starts_pattern(found.last()) => pattern(bytes, at + 1),
            _ if is_word(byte) => at + rest.iter().take_while(|next| is_word(**next)).count(),
            _ => {
                if let Some(depth) = templates.last_mut() {
                    *depth = match byte {
                        b'{' => *depth + 1,
                        b'}' => *depth - 1,
                        _ => *depth,
                    };
                }
                at + 1
            }
        };
        found.push(Token { text: &text[at..end], gap });
        (at, gap) = (end, Gap::Touching);
    }
    found
}

/// The end of a string opened before `at`.
fn quoted(bytes: &[u8], mut at: usize, quote: u8) -> usize {
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'\n' => return at,
            _ if byte == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

/// Where a template's text ends: its close or `${`.
fn template(bytes: &[u8], mut at: usize, templates: &mut Vec<usize>) -> usize {
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 2,
            b'`' => return at + 1,
            b'$' if bytes.get(at + 1) == Some(&b'{') => {
                templates.push(0);
                return at + 2;
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

/// Where a pattern opened before `at` ends, flags included.
fn pattern(bytes: &[u8], mut at: usize) -> usize {
    let mut in_class = false;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 1,
            b'[' => in_class = true,
            b']' => in_class = false,
            b'\n' => return at,
            b'/' if !in_class => return at + 1 + bytes[at + 1..].iter().take_while(|byte| is_word(**byte)).count(),
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// Whether a slash after `last` opens a pattern.
fn starts_pattern(last: Option<&Token<'_>>) -> bool {
    let Some(token) = last else { return true };
    let Some(&end) = token.text.as_bytes().last() else { return true };
    if is_word(end) { PATTERN_AFTER.contains(&token.text) } else { !matches!(end, b')' | b']' | b'\'' | b'"' | b'`') }
}

/// A style without comments and blanks beside punctuation.
pub fn style(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut blank) = (text, false);
    let is_tight = |character: char| character.is_ascii() && STYLE_TIGHT.contains(&(character as u8));
    while let Some(character) = rest.chars().next() {
        if let Some(comment) = rest.strip_prefix("/*") {
            rest = comment.find("*/").map_or("", |end| &comment[end + 2..]);
            blank = true;
            continue;
        }
        let length = match character {
            '"' | '\'' => rest[1..].find(character).map_or(rest.len(), |end| end + 2),
            _ => character.len_utf8(),
        };
        rest = &rest[length..];
        if character.is_ascii_whitespace() {
            blank = true;
            continue;
        }
        if character == '}' && out.ends_with(';') {
            out.pop();
        }
        let after = out.chars().last();
        if blank
            && after.is_some_and(|last| !is_tight(last) && !matches!(last, ':' | '('))
            && !is_tight(character)
            && character != ')'
        {
            out.push(' ');
        }
        blank = false;
        out.push_str(&text[text.len() - rest.len() - length..text.len() - rest.len()]);
    }
    out
}
