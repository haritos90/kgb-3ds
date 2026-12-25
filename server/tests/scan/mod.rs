//! Rust source masking helpers for non-blocking rule tests.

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

/// Blanks background `move ||` worker closures outside combinators.
pub fn mask_worker_closures(code: &str, inline_combinators: &[&str]) -> String {
    let mut out = code.as_bytes().to_vec();
    let mut from = 0;
    while let Some(rel) = code[from..].find("move") {
        let start = from + rel;
        let before_ok = start == 0 || !is_word(out[start - 1]);
        let mut at = start + 4;
        while at < out.len() && out[at].is_ascii_whitespace() {
            at += 1;
        }
        if !before_ok || out.get(at..at + 2) != Some(b"||") {
            from = start + 4;
            continue;
        }
        let before = code[..start].trim_end();
        if inline_combinators.iter().any(|prefix| before.ends_with(prefix)) {
            from = at + 2;
            continue;
        }
        let mut body = at + 2;
        while body < out.len() && out[body].is_ascii_whitespace() {
            body += 1;
        }
        let end = if out.get(body) == Some(&b'{') {
            brace_end(&out, body)
        } else {
            let (mut parens, mut brackets, mut braces, mut cursor) = (0usize, 0usize, 0usize, body);
            while cursor < out.len() {
                match out[cursor] {
                    b'(' => parens += 1,
                    b'[' => brackets += 1,
                    b'{' => braces += 1,
                    b')' | b']' | b'}' | b',' | b';' if parens == 0 && brackets == 0 && braces == 0 => break,
                    b')' => parens = parens.saturating_sub(1),
                    b']' => brackets = brackets.saturating_sub(1),
                    b'}' => braces = braces.saturating_sub(1),
                    _ => {}
                }
                cursor += 1;
            }
            cursor
        };
        blank(&mut out, body, end);
        from = end;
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

/// What follows `from` until the guard `name` goes.
fn until_dropped(code: &str, from: usize, name: &str) -> String {
    let dropped = format!("drop({name})");
    let (mut held, mut depth) = (String::new(), 0usize);
    // Dropped in an inner block, held again after it.
    let mut free_in = None;
    for (at, letter) in code[from..].char_indices() {
        match letter {
            '{' => depth += 1,
            '}' if depth == 0 => break,
            '}' => depth -= 1,
            _ if free_in.is_none() && code[from + at..].starts_with(&dropped) => free_in = Some(depth),
            _ => {}
        }
        match free_in {
            Some(0) => break,
            Some(inner) if depth < inner => free_in = None,
            Some(_) => {}
            None => held.push(letter),
        }
    }
    held
}

/// The code run under each lock taken in `code`.
pub fn locked_parts(code: &str) -> Vec<String> {
    let taken = code.match_indices(".locked()").map(|(at, call)| {
        let from = at + call.len();
        let begun = code[..at].rfind([';', '{', '}']).map_or(0, |before| before + 1);
        let head = code[begun..at].trim_start();
        let named = head.strip_prefix("let ").filter(|_| code[from..].starts_with(';'));
        if let Some((name, _)) = named.and_then(|rest| rest.split_once('=')) {
            return until_dropped(code, from, name.trim().trim_start_matches("mut "));
        }
        let is_header = ["for ", "while let ", "if let ", "match "].iter().any(|word| head.contains(word));
        code[from..statement_end(code, from, is_header)].to_string()
    });
    taken.collect()
}
