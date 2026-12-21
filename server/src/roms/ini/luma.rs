//! Luma3DS's reading of its settings file, with each value's place.

use super::{BYTE_ORDER_MARK, lines};

/// What C's `isspace` skips inside a line.
const BLANKS: [char; 4] = [' ', '\t', '\x0b', '\x0c'];
/// Its longest line, line break included.
const LINE_BYTES_MAX: usize = 199;

/// One `name = value` line, as Luma3DS reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Setting<'a> {
    pub name: &'a str,
    pub value: &'a str,
    /// Where the value starts in the whole text.
    pub at: usize,
}

/// A line that Luma3DS reads another way, or stops at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unreadable;

/// The first stop, or an inline comment, in `text`.
fn stop(text: &str, stops: &[char]) -> Option<(usize, char)> {
    let mut was_blank = false;
    for (at, character) in text.char_indices() {
        if stops.contains(&character) || (was_blank && character == ';') {
            return Some((at, character));
        }
        was_blank = BLANKS.contains(&character);
    }
    None
}

/// Whether a carriage return stands alone; Luma3DS breaks no line.
fn has_lone_return(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(at, byte)| *byte == b'\r' && bytes.get(at + 1) != Some(&b'\n'))
}

/// A `[section]` line's name; a comment before `]` is refused.
fn section_name(line: &str) -> Result<&str, Unreadable> {
    let inside = line.strip_prefix('[').ok_or(Unreadable)?;
    match stop(inside, &[']']) {
        Some((end, ']')) => Ok(&inside[..end]),
        _ => Err(Unreadable),
    }
}

/// The settings under every `[section]` line; none without one.
pub(crate) fn settings<'a>(text: &'a str, section: &str) -> Result<Option<Vec<Setting<'a>>>, Unreadable> {
    if has_lone_return(text) {
        return Err(Unreadable);
    }
    let (mut found, mut is_inside, mut has_name, mut offset) = (None, false, false, 0);
    for (number, (line, ending)) in lines(text).enumerate() {
        let line_at = offset;
        let line_len = line.len() + ending.len();
        offset += line_len;
        if line_len > LINE_BYTES_MAX {
            return Err(Unreadable);
        }
        let body = if number == 0 { line.strip_prefix(BYTE_ORDER_MARK).unwrap_or(line) } else { line };
        let unindented = body.trim_start_matches(BLANKS);
        let indent = body.len() - unindented.len();
        let start = unindented.trim_end_matches(BLANKS);
        if start.is_empty() || start.starts_with([';', '#']) {
            continue;
        }
        // An indented line goes on with the name before it.
        if has_name && indent > 0 {
            return Err(Unreadable);
        }
        if start.starts_with('[') {
            is_inside = section_name(start)? == section;
            has_name = false;
            if is_inside {
                found.get_or_insert_with(Vec::new);
            }
            continue;
        }
        let Some((at, '=' | ':')) = stop(start, &['=', ':']) else { return Err(Unreadable) };
        has_name = true;
        if !is_inside {
            continue;
        }
        let after = &start[at + 1..];
        let region = &after[..stop(after, &[]).map_or(after.len(), |(end, _)| end)];
        let value = region.trim_start_matches(BLANKS);
        let place = line_at + (line.len() - body.len()) + indent + at + 1 + (region.len() - value.len());
        let setting =
            Setting { name: start[..at].trim_end_matches(BLANKS), value: value.trim_end_matches(BLANKS), at: place };
        found.get_or_insert_with(Vec::new).push(setting);
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
