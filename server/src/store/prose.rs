//! Change notes as plain lines, without Markdown and HTML.

use super::words::Shape;

/// The most bytes of notes shown.
const MOST_BYTES: usize = 4096;
/// The most bytes of one line read, markup and all.
const MOST_LINE_BYTES: usize = 2 * MOST_BYTES;
/// Ends notes that go on.
const MORE: &str = "…";
const BULLET: &str = "• ";
/// What GitHub adds by itself, which tells no change.
const GENERATED: [&str; 3] = ["Full Changelog", "made their first contribution in", "New Contributors"];
/// Letters that alone draw a rule or a table's frame.
const FRAME: [char; 8] = ['-', '=', '*', '_', '|', ':', '+', ' '];
const ENTITIES: [(&str, &str); 6] =
    [("&amp;", "&"), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&nbsp;", " ")];

/// `notes` line by line without markup, cut when long.
pub fn plain(notes: &str) -> Vec<String> {
    let text = uncommented(notes);
    let mut lines = Vec::new();
    let mut room = MOST_BYTES;
    for line in text.lines().filter_map(line) {
        if line.len() > room {
            let start = Shape::Line.cut(&line, room);
            lines.extend((!start.is_empty()).then_some(start));
            lines.push(MORE.into());
            break;
        }
        room -= line.len();
        lines.push(line);
    }
    lines
}

/// `text` without HTML comments.
fn uncommented(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, comment)) = rest.split_once("<!--") {
        kept.push_str(before);
        rest = comment.split_once("-->").map_or("", |(_, after)| after);
    }
    kept + rest
}

/// A line in words; none when it only frames text.
fn line(raw: &str) -> Option<String> {
    let mut text = raw[..raw.floor_char_boundary(MOST_LINE_BYTES)].trim();
    while let Some(quoted) = text.strip_prefix('>') {
        text = quoted.trim_start();
    }
    let is_frame = text.chars().all(|letter| FRAME.contains(&letter)) || text.starts_with("```");
    let is_reference = text.starts_with('[') && text.split_once("]: ").is_some_and(|(name, _)| !name.contains(' '));
    let is_alert = text.starts_with("[!") && text.ends_with(']');
    if is_frame || is_reference || is_alert || GENERATED.iter().any(|words| text.contains(words)) {
        return None;
    }
    let title = text.trim_start_matches('#');
    if title.starts_with(' ') {
        text = title;
    }
    let item = ["- ", "* ", "+ "].iter().find_map(|mark| text.strip_prefix(mark));
    let (mark, text) = item.map_or(("", text), |item| (BULLET, item));
    let cells = text.strip_prefix('|').map(|row| row.trim_end_matches('|').split('|').map(str::trim));
    let row = cells.map(|cells| cells.filter(|cell| !cell.is_empty()).collect::<Vec<_>>().join(" · "));
    let words = Shape::Line.cut(&inline(uncredited(row.as_deref().unwrap_or(text))), usize::MAX);
    (!words.is_empty()).then(|| format!("{mark}{words}"))
}

/// `text` without the author and link GitHub ends it with.
fn uncredited(text: &str) -> &str {
    let is_credit = |credit: &str| {
        let mut words = credit.split(' ').skip(1);
        words.next() == Some("in") && words.next().is_some_and(|link| link.starts_with("http"))
    };
    text.rsplit_once(" by @").filter(|(_, credit)| is_credit(credit)).map_or(text, |(change, _)| change)
}

/// `text` without links, pictures, tags and emphasis.
fn inline(text: &str) -> String {
    let mut words = String::with_capacity(text.len());
    // What follows each link or stress being read.
    let mut ends = Vec::new();
    let mut rest = text;
    loop {
        let Some(letter) = rest.chars().next() else {
            let Some(end) = ends.pop() else { return words };
            rest = end;
            continue;
        };
        let after = &rest[letter.len_utf8()..];
        let last = words.chars().next_back();
        rest = match letter {
            '`' => code(rest, &mut words),
            '!' if after.starts_with('[') && link(after).is_some() => link(after).map_or("", |(_, end)| end),
            '[' if link(rest).is_some() => link(rest).map_or("", |(name, end)| {
                ends.push(end);
                name
            }),
            '<' if tag(after).is_some() => {
                let (name, end) = tag(after).unwrap_or_default();
                words.push_str(name);
                end
            }
            '&' => {
                let known = ENTITIES.iter().find_map(|(name, sign)| Some((sign, rest.strip_prefix(name)?)));
                let (sign, end) = known.map_or(("&", after), |(sign, end)| (*sign, end));
                words.push_str(sign);
                end
            }
            '\\' if after.starts_with(|next: char| next.is_ascii_punctuation()) => {
                words.extend(after.chars().next());
                &after[1..]
            }
            '*' | '~' if after.starts_with(letter) => after.trim_start_matches(letter),
            '*' | '_' if stressed(letter, last, after).is_some() => {
                let (inner, end) = stressed(letter, last, after).unwrap_or_default();
                ends.push(end);
                inner
            }
            _ => {
                words.push(letter);
                after
            }
        };
    }
}

/// Copies the code `text` starts with as it stands.
fn code<'a>(text: &'a str, words: &mut String) -> &'a str {
    let inner = text.trim_start_matches('`');
    let fence = &text[..text.len() - inner.len()];
    let Some((code, end)) = inner.split_once(fence) else { return inner };
    words.push_str(code);
    end
}

/// The name of the link that starts `text`; the rest.
fn link(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    let end = text.char_indices().find_map(|(at, letter)| {
        depth += i32::from(letter == '[') - i32::from(letter == ']');
        (depth == 0).then_some(at)
    })?;
    let (name, target) = (&text[1..end], &text[end + 1..]);
    let close = if target.starts_with('(') { ')' } else { ']' };
    let after = target.strip_prefix(['(', '['])?.split_once(close)?.1;
    Some((name, after))
}

/// What the tag after a `<` shows; the rest.
fn tag(text: &str) -> Option<(&str, &str)> {
    let (inner, end) = text.split_once('>')?;
    if inner.starts_with("http") {
        return Some((inner, end));
    }
    let name = inner.trim_start_matches('/');
    let own = name.trim_start_matches(|letter: char| letter.is_ascii_alphanumeric());
    let is_tag = own.len() < name.len() && (own.is_empty() || own.starts_with([' ', '/']));
    is_tag.then_some((if name.starts_with("br") { " " } else { "" }, end))
}

/// The words up to the next `mark`; the rest.
fn stressed(mark: char, last: Option<char>, after: &str) -> Option<(&str, &str)> {
    // Names and paths hold underscores of their own.
    if last.is_some_and(char::is_alphanumeric) || after.starts_with(char::is_whitespace) {
        return None;
    }
    let mut ends = after.match_indices(mark).map(|(at, _)| (&after[..at], &after[at + 1..]));
    ends.find(|(inner, end)| {
        !inner.is_empty() && !inner.ends_with(char::is_whitespace) && !end.starts_with(char::is_alphanumeric)
    })
}

#[cfg(test)]
mod tests;
