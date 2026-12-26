//! Rust source masking helpers for non-blocking rule tests.

use std::ops::Range;

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Replaces non-newline bytes in `[start..end)` with spaces.
fn blank(bytes: &mut [u8], start: usize, end: usize) {
    for byte in &mut bytes[start..end] {
        if *byte != b'\n' {
            *byte = b' ';
        }
    }
}

/// End of the string literal at `at`, if any.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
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
                return Some(end + 1 + hashes);
            }
            _ => end += 1,
        }
    }
    Some(bytes.len())
}

/// Length of a character literal at `at`; none for lifetimes.
fn char_len(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    if let Some(escaped) = rest.strip_prefix('\\') {
        return escaped.get(1..)?.find('\'').map(|end| end + 4);
    }
    let first = rest.chars().next()?;
    rest[first.len_utf8()..].starts_with('\'').then(|| first.len_utf8() + 2)
}

/// Strips comments and literals while keeping line numbers.
pub fn strip_comments_and_strings(text: &str) -> String {
    let mut out = text.as_bytes().to_vec();
    let mut at = 0;
    while at < out.len() {
        let after_word = at > 0 && is_word(out[at - 1]);
        match out[at] {
            b'/' if out.get(at + 1) == Some(&b'/') => {
                let end = text[at..].find('\n').map_or(out.len(), |off| at + off);
                blank(&mut out, at, end);
                at = end;
            }
            b'/' if out.get(at + 1) == Some(&b'*') => {
                let end = text[at..].find("*/").map_or(out.len(), |off| at + off + 2);
                blank(&mut out, at, end);
                at = end;
            }
            b'"' | b'b' | b'c' | b'r' if !after_word => {
                if let Some(end) = string_end(&out, at) {
                    blank(&mut out, at, end);
                    at = end;
                } else {
                    at += 1;
                }
            }
            b'\'' => {
                if let Some(len) = char_len(text, at) {
                    blank(&mut out, at, at + len);
                    at += len;
                } else {
                    at += 1;
                }
            }
            _ => at += 1,
        }
    }
    String::from_utf8(out).unwrap()
}

/// Byte right after the `}` matching `open`.
fn brace_end(bytes: &[u8], open: usize) -> usize {
    let (mut depth, mut at) = (0usize, open);
    while at < bytes.len() {
        match bytes[at] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

/// Finds the `{` opening a `fn` body after its header.
fn body_open(bytes: &[u8], from: usize) -> Option<usize> {
    let (mut parens, mut at) = (0usize, from);
    while at < bytes.len() {
        match bytes[at] {
            b'(' => parens += 1,
            b')' => parens = parens.saturating_sub(1),
            b'{' if parens == 0 => return Some(at),
            b';' if parens == 0 => return None,
            _ => {}
        }
        at += 1;
    }
    None
}

/// Body range of `fn <name>` in stripped code.
pub fn find_function_body(code: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = code.as_bytes();
    let needle = format!("fn {name}");
    let mut from = 0;
    while let Some(rel) = code[from..].find(&needle) {
        let start = from + rel;
        let before_ok = start == 0 || !is_word(bytes[start - 1]);
        let after = start + needle.len();
        let after_ok = bytes.get(after).is_none_or(|byte| !is_word(*byte));
        if before_ok && after_ok {
            let trimmed = code[after..].trim_start();
            if (trimmed.starts_with('(') || trimmed.starts_with('<'))
                && let Some(open) = body_open(bytes, after)
            {
                return Some((open, brace_end(bytes, open)));
            }
        }
        from = after;
    }
    None
}

/// Blanks explicitly allowlisted function and impl bodies.
pub fn mask_allowlisted(code: &str, path: &str, impls: &[(&str, &str)], functions: &[(&str, &str)]) -> String {
    let mut out = code.as_bytes().to_vec();
    for &(file, name) in impls {
        if file != path {
            continue;
        }
        let needle = format!("impl {name}");
        let snapshot = String::from_utf8(out.clone()).unwrap();
        let mut from = 0;
        while let Some(rel) = snapshot[from..].find(&needle) {
            let after = from + rel + needle.len();
            if let Some(open) = body_open(snapshot.as_bytes(), after) {
                let end = brace_end(snapshot.as_bytes(), open);
                blank(&mut out, open, end);
                from = end;
            } else {
                from = after;
            }
        }
    }
    for &(file, name) in functions {
        if file != path {
            continue;
        }
        let snapshot = String::from_utf8(out.clone()).unwrap();
        let mut from = 0;
        while let Some((open, end)) = find_function_body(&snapshot[from..], name) {
            let abs_open = from + open;
            let abs_end = from + end;
            blank(&mut out, abs_open + 1, abs_end.saturating_sub(1));
            from = abs_end;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Body ranges of `move ||` closures for workers, outside combinators.
pub fn worker_closures(code: &str, inline_combinators: &[&str]) -> Vec<Range<usize>> {
    let bytes = code.as_bytes();
    let (mut found, mut from) = (Vec::new(), 0);
    while let Some(rel) = code[from..].find("move") {
        let start = from + rel;
        let before_ok = start == 0 || !is_word(bytes[start - 1]);
        let mut at = start + 4;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if !before_ok || bytes.get(at..at + 2) != Some(b"||") {
            from = start + 4;
            continue;
        }
        let before = code[..start].trim_end();
        if inline_combinators.iter().any(|prefix| before.ends_with(prefix)) {
            from = at + 2;
            continue;
        }
        let mut body = at + 2;
        while body < bytes.len() && bytes[body].is_ascii_whitespace() {
            body += 1;
        }
        let end = if bytes.get(body) == Some(&b'{') { brace_end(bytes, body) } else { expression_end(bytes, body) };
        found.push(body..end);
        from = end;
    }
    found
}

/// The end of the argument or statement at `from`.
fn expression_end(bytes: &[u8], from: usize) -> usize {
    let mut depth = 0usize;
    for (at, byte) in bytes.iter().enumerate().skip(from) {
        match byte {
            b')' | b']' | b'}' | b',' | b';' if depth == 0 => return at,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    bytes.len()
}

/// Blanks background `move ||` worker closures outside combinators.
pub fn mask_worker_closures(code: &str, inline_combinators: &[&str]) -> String {
    let mut out = code.as_bytes().to_vec();
    for closure in worker_closures(code, inline_combinators) {
        blank(&mut out, closure.start, closure.end);
    }
    String::from_utf8(out).unwrap()
}

/// The end of the statement or loop holding `from`'s lock.
fn statement_end(code: &str, from: usize, is_header: bool) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    for (at, byte) in bytes.iter().enumerate().skip(from) {
        match byte {
            b'{' if depth == 0 => return if is_header { brace_end(bytes, at) } else { at },
            b';' | b')' | b']' | b'}' if depth == 0 => return at,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    bytes.len()
}

/// Ways to take a lock.
const TAKES: [&str; 4] = [".locked()", ".read_locked()", ".write_locked()", ".try_locked()"];

/// What follows `from` while the guard `name` lives.
fn until_dropped(code: &str, from: usize, name: &str) -> String {
    let (dropped, taken) = (format!("drop({name})"), format!("{name} = "));
    let (mut held, mut depth) = (String::new(), 0usize);
    // Dropped in an inner block, held again after it.
    let (mut free_in, mut is_retaken) = (None, false);
    for (at, letter) in code[from..].char_indices() {
        let rest = &code[from + at..];
        match letter {
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            _ if free_in.is_none() && rest.starts_with(&dropped) => free_in = Some(depth),
            // What makes the new guard runs before it is held.
            _ if free_in.is_some() && rest.starts_with(&taken) => is_retaken = true,
            ';' if is_retaken => (free_in, is_retaken) = (None, false),
            _ => {}
        }
        if free_in.is_some_and(|inner| depth < inner) {
            free_in = None;
        }
        held.push(if free_in.is_some() && letter != '\n' { ' ' } else { letter });
    }
    held
}

/// The last name in `code` before `at`.
pub fn name_before(code: &str, at: usize) -> &str {
    let head = code[..at].trim_end();
    let length = head.bytes().rev().take_while(|byte| is_word(*byte)).count();
    &head[head.len() - length..]
}

/// The names and keywords in `text`.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !letter.is_ascii() || !is_word(letter as u8)).filter(|word| !word.is_empty())
}

/// A lock taken in code.
pub struct Locked<'a> {
    /// The field or variable that holds the lock.
    pub lock: &'a str,
    /// The guard's name; empty when it has none.
    pub guard: &'a str,
    /// The code that runs while it is held.
    pub part: String,
}

/// Each lock taken in stripped `code`.
pub fn locked_parts(code: &str) -> Vec<Locked<'_>> {
    let locked = |(at, call): (usize, &str)| {
        let from = at + call.len();
        let begun = code[..at].rfind([';', '{', '}']).map_or(0, |before| before + 1);
        let head = code[begun..at].trim_start();
        let held = code[..at].trim_end().trim_end_matches("()");
        let lock = name_before(held, held.len());
        let (names, value) = head.strip_prefix("let ").unwrap_or(head).split_once(" = ").unwrap_or_default();
        let name = names.trim_start_matches("mut ").split(": ").next().unwrap_or_default();
        // A star copies the value and lets the lock go.
        let is_guard = !value.starts_with('*') && !name.is_empty() && name.bytes().all(is_word);
        if code[from..].starts_with(';') && is_guard {
            return Locked { lock, guard: name, part: until_dropped(code, from, name) };
        }
        // One of several guards, held until their block ends.
        if head.starts_with("let (") && code[from..].starts_with([',', ')']) {
            return Locked { lock, guard: "", part: until_dropped(code, from + 1, "") };
        }
        let is_header = ["for ", "match ", "while let ", "if let ", "&& let "].iter().any(|word| head.contains(word));
        let part = code[from..statement_end(code, from, is_header)].to_string();
        Locked { lock, guard: "", part }
    };
    TAKES.iter().flat_map(|call| code.match_indices(call)).map(locked).collect()
}

/// A function with a body in stripped code.
#[derive(Clone, Copy)]
pub struct Function<'a> {
    /// The type or trait it belongs to, if any.
    pub kind: &'a str,
    /// Called from other modules than its own too.
    pub is_open: bool,
    pub name: &'a str,
    /// What it takes and gives.
    pub head: &'a str,
    pub body: &'a str,
}

/// The type that the block opened by `head` is about.
fn kind_in(head: &str) -> &str {
    let head = head.rsplit_once(" for ").map_or(head, |(_, kind)| kind).trim_start();
    let named = if head.starts_with('<') { head.split_once("> ").map_or(head, |(_, kind)| kind) } else { head };
    named.split(['<', '{', ':', ' ']).find(|word| !word.is_empty()).unwrap_or_default()
}

/// Each function with a body in stripped `code`.
pub fn functions(code: &str) -> Vec<Function<'_>> {
    let bytes = code.as_bytes();
    let is_word_at = |at: usize| at == 0 || !is_word(bytes[at - 1]);
    let blocks = ["impl", "trait "].iter().flat_map(|word| code.match_indices(word)).filter(|(at, _)| is_word_at(*at));
    let kinds = blocks.filter_map(|(at, word)| {
        let open = body_open(bytes, at)?;
        Some((open..brace_end(bytes, open), kind_in(&code[at + word.len()..open])))
    });
    let kinds: Vec<_> = kinds.collect();
    let whole = code.match_indices("fn ").filter(|(at, _)| is_word_at(*at)).filter_map(|(at, _)| {
        let from = at + 3;
        let length = code[from..].bytes().position(|byte| !is_word(byte)).filter(|length| *length > 0)?;
        let open = body_open(bytes, from + length)?;
        let kind = kinds.iter().find(|(block, _)| block.contains(&at)).map_or("", |(_, kind)| kind);
        let (name, head) = code[from..open].split_at(length);
        let line = code[..at].rsplit(['\n', ';', '}']).next().unwrap_or_default();
        let is_open = line.trim_start().starts_with("pub");
        Some(Function { kind, is_open, name, head, body: &code[open..brace_end(bytes, open)] })
    });
    whole.collect()
}

/// Whose function a call names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Whose<'a> {
    /// A free function's.
    Nobody,
    /// The caller's own type's.
    Own,
    /// Some value's.
    Value,
    /// The type's or module's of this name.
    Named(&'a str),
}

/// Every call that `code` makes, and whose function it names.
pub fn calls(code: &str) -> impl Iterator<Item = (Whose<'_>, &str)> {
    calls_at(code).map(|(_, call)| call)
}

/// Every call that `code` makes, with where its bracket opens.
pub fn calls_at(code: &str) -> impl Iterator<Item = (usize, (Whose<'_>, &str))> {
    code.match_indices('(').filter_map(|(at, _)| {
        let name = name_before(code, at);
        let before = &code[..at - name.len()];
        let whose = match before.strip_suffix("::") {
            Some(path) if path.ends_with("Self") => Whose::Own,
            Some(path) => Whose::Named(name_before(path, path.len())),
            None if before.ends_with("self.") => Whose::Own,
            None if before.ends_with('.') => Whose::Value,
            None => Whose::Nobody,
        };
        (code[..at].ends_with(name) && !name.is_empty() && !before.ends_with("fn ")).then_some((at, (whose, name)))
    })
}
