//! Launchers' settings files: `key = value` lines under `[section]` headings.

pub(crate) mod luma;
#[cfg(test)]
mod tests;

/// Some editors write it before the first line.
const BYTE_ORDER_MARK: char = '\u{feff}';
/// Trimmed around lines, after keys and before values.
const BLANKS: [char; 2] = [' ', '\t'];
/// A line starting with one of these is a comment.
const COMMENTS: [char; 3] = [';', '/', '!'];
/// What a file without any line break gets.
const NEW_LINE: &str = "\r\n";

/// What one line of a settings file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line<'a> {
    /// Its name is the text up to the first `]`.
    Section(&'a str),
    Pair {
        key: &'a str,
        value: &'a str,
    },
    /// Blank, a comment, or text without `=`.
    Other,
}

impl Line<'_> {
    pub(crate) fn of(text: &str) -> Line<'_> {
        let line = text.trim_start_matches(BYTE_ORDER_MARK).trim_matches(BLANKS);
        if line.is_empty() || line.starts_with(COMMENTS) {
            return Line::Other;
        }
        if let Some((name, _)) = line.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            return Line::Section(name);
        }
        match line.split_once('=') {
            Some((key, value)) => {
                Line::Pair { key: key.trim_end_matches(BLANKS), value: value.trim_start_matches(BLANKS) }
            }
            None => Line::Other,
        }
    }

    fn is_key(self, wanted: &str) -> bool {
        matches!(self, Line::Pair { key, .. } if key == wanted)
    }
}

/// Each line of `text` with its break, kept as written.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let width = if rest[end..].starts_with("\r\n") { 2 } else { usize::from(end < rest.len()) };
        let (line, ending) = (&rest[..end], &rest[end..end + width]);
        rest = &rest[end + width..];
        Some((line, ending))
    })
}

/// `key`'s value in the first `[section]`, matched exactly.
pub(crate) fn value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut lines = lines(text).map(|(line, _)| Line::of(line));
    lines.find(|line| *line == Line::Section(section))?;
    let found = lines.take_while(|line| !matches!(line, Line::Section(_))).find(|line| line.is_key(key));
    match found? {
        Line::Pair { value, .. } => Some(value),
        Line::Section(_) | Line::Other => None,
    }
}

/// Whether `text` has a `[section]` line.
pub(crate) fn has_section(text: &str, section: &str) -> bool {
    lines(text).any(|(line, _)| Line::of(line) == Line::Section(section))
}

/// The line break `lines` use first, else the usual one.
fn file_break<'a>(lines: &[(&str, &'a str)]) -> &'a str {
    lines.iter().map(|(_, ending)| *ending).find(|ending| !ending.is_empty()).unwrap_or(NEW_LINE)
}

/// `text` with `[section]` and `keys` after its last line.
fn with_section(text: &str, lines: &[(&str, &str)], section: &str, keys: &[(&str, &str)]) -> String {
    let between = file_break(lines);
    let mut out = text.to_string();
    if let Some((line, ending)) = lines.last() {
        if ending.is_empty() {
            out.push_str(between);
        }
        // A blank line parts sections, as TWiLight Menu++ writes them.
        if !line.trim_matches(BLANKS).is_empty() {
            out.push_str(between);
        }
    }
    out.extend(["[", section, "]", between]);
    keys.iter().for_each(|(key, value)| out.extend([*key, " = ", *value, between]));
    out
}

/// `text` with `keys` in its first `[section]`, added if missing.
pub(crate) fn with_keys(text: &str, section: &str, keys: &[(&str, &str)]) -> Option<String> {
    let has_break = |text: &str| text.contains(['\r', '\n']);
    if keys.iter().any(|(key, value)| has_break(key) || has_break(value)) {
        return None;
    }
    let lines: Vec<(&str, &str)> = lines(text).collect();
    let Some(start) = lines.iter().position(|(line, _)| Line::of(line) == Line::Section(section)) else {
        return Some(with_section(text, &lines, section, keys));
    };
    let is_section = |(line, _): &(&str, &str)| matches!(Line::of(line), Line::Section(_));
    let end = lines[start + 1..].iter().position(is_section).map_or(lines.len(), |at| start + 1 + at);
    let mut rewritten: Vec<Option<String>> = vec![None; lines.len()];
    let mut added = Vec::new();
    for (key, value) in keys {
        let line = format!("{key} = {value}");
        match (start + 1..end).find(|at| Line::of(lines[*at].0).is_key(key)) {
            Some(at) => rewritten[at] = Some(line),
            None => added.push(line),
        }
    }
    let last = (start..end).rev().find(|at| !lines[*at].0.trim_matches(BLANKS).is_empty()).unwrap_or(start);
    let usual = file_break(&lines);
    let mut out = String::with_capacity(text.len() + added.iter().map(|line| line.len() + 2).sum::<usize>());
    for (at, (line, ending)) in lines.iter().enumerate() {
        out.push_str(rewritten[at].as_deref().unwrap_or(line));
        if at == last {
            // A file without a last line break stays without one.
            let between = if ending.is_empty() { usual } else { ending };
            added.iter().for_each(|line| {
                out.push_str(between);
                out.push_str(line);
            });
        }
        out.push_str(ending);
    }
    Some(out)
}
