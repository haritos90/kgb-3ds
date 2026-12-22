//! TSV encoding and decoding for saved music playlists.

use std::collections::HashSet;
use std::str::Split;

use super::{FAVORITES_ID, NAME_CHARS_MAX, PLAYLISTS_MAX, Playlist, TRACKS_MAX, clean_name, fold_key, is_valid_path};

const MAGIC: &str = "playlists";
const FORMAT: u32 = 1;
const END: &str = "end";
const FIELD: char = '\t';
const PLAYLIST: &str = "p";
const TRACK: &str = "t";
const SYSTEM: &str = "s";
const USER: &str = "u";
const ID_BYTES_MAX: usize = 64;
/// Enough of a file to tell its format.
pub(super) const HEAD_BYTES: usize = 32;

/// One TSV line being written.
struct Line(String);

impl Line {
    fn new(tag: &str) -> Line {
        Line(tag.to_string())
    }

    fn escaped(mut self, text: &str) -> Line {
        self.0.push(FIELD);
        for character in text.chars() {
            match character {
                '\\' => self.0.push_str("\\\\"),
                '\t' => self.0.push_str("\\t"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                other => self.0.push(other),
            }
        }
        self
    }

    fn plain(mut self, text: &str) -> Line {
        self.0.push(FIELD);
        self.0.push_str(text);
        self
    }
}

fn escaped_len(text: &str) -> usize {
    text.len() + text.bytes().filter(|byte| matches!(byte, b'\\' | b'\t' | b'\n' | b'\r')).count()
}

fn decimal_digits(mut value: usize) -> usize {
    let mut digits = 1;
    while value >= 10 {
        value /= 10;
        digits += 1;
    }
    digits
}

fn head_bytes() -> usize {
    MAGIC.len() + 1 + decimal_digits(FORMAT as usize) + 1
}

fn tail_bytes(line_count: usize) -> usize {
    END.len() + 1 + decimal_digits(line_count) + 1 + 8 + 1
}

fn playlist_line_bytes(id: &str, is_system: bool, name: &str) -> usize {
    let kind = if is_system { SYSTEM } else { USER };
    PLAYLIST.len() + 1 + id.len() + 1 + kind.len() + 1 + escaped_len(name) + 1
}

fn track_line_bytes(path: &str) -> usize {
    TRACK.len() + 1 + escaped_len(path) + 1
}

fn encoded_parts(playlists: &[Playlist]) -> (usize, usize) {
    let mut body = head_bytes();
    let mut lines = 0usize;
    for playlist in playlists.iter().take(PLAYLISTS_MAX) {
        body += playlist_line_bytes(&playlist.id, playlist.is_system, &playlist.name);
        lines += 1;
        for path in playlist.tracks.iter().take(TRACKS_MAX) {
            if !is_valid_path(path) {
                continue;
            }
            body += track_line_bytes(path);
            lines += 1;
        }
    }
    (body, lines)
}

/// Exact serialized byte length of `playlists` without truncation.
#[cfg(test)]
pub(super) fn encoded_bytes(playlists: &[Playlist]) -> usize {
    let (body, lines) = encoded_parts(playlists);
    body + tail_bytes(lines)
}

pub(super) fn would_exceed_create(playlists: &[Playlist], id: &str, name: &str, max_bytes: usize) -> bool {
    let (body, lines) = encoded_parts(playlists);
    body + playlist_line_bytes(id, false, name) + tail_bytes(lines + 1) > max_bytes
}

pub(super) fn would_exceed_rename(playlists: &[Playlist], pos: usize, name: &str, max_bytes: usize) -> bool {
    let list = &playlists[pos];
    let old = playlist_line_bytes(&list.id, list.is_system, &list.name);
    let next = playlist_line_bytes(&list.id, list.is_system, name);
    if next <= old {
        return false;
    }
    let (body, lines) = encoded_parts(playlists);
    body - old + next + tail_bytes(lines) > max_bytes
}

pub(super) fn would_exceed_track(playlists: &[Playlist], path: &str, max_bytes: usize) -> bool {
    let (body, lines) = encoded_parts(playlists);
    body + track_line_bytes(path) + tail_bytes(lines + 1) > max_bytes
}

/// Encodes playlists within `max_bytes`, trailing with a CRC32 checksum.
pub(super) fn encode(playlists: &[Playlist], max_bytes: usize) -> String {
    let head = format!("{MAGIC}{FIELD}{FORMAT}\n");
    let mut lines: Vec<String> = Vec::new();
    let mut body_bytes = head.len();
    'outer: for playlist in playlists.iter().take(PLAYLISTS_MAX) {
        let kind = if playlist.is_system { SYSTEM } else { USER };
        let pl_line = Line::new(PLAYLIST).plain(&playlist.id).plain(kind).escaped(&playlist.name).0;
        let next_count = lines.len() + 1;
        if body_bytes + pl_line.len() + 1 + tail_bytes(next_count) > max_bytes {
            break;
        }
        let header_at = lines.len();
        let header_bytes = pl_line.len() + 1;
        body_bytes += header_bytes;
        lines.push(pl_line);
        for path in playlist.tracks.iter().take(TRACKS_MAX) {
            if !is_valid_path(path) {
                continue;
            }
            let track_line = Line::new(TRACK).escaped(path).0;
            let next_count = lines.len() + 1;
            if body_bytes + track_line.len() + 1 + tail_bytes(next_count) > max_bytes {
                if lines.len() == header_at + 1 {
                    lines.pop();
                    body_bytes -= header_bytes;
                }
                break 'outer;
            }
            body_bytes += track_line.len() + 1;
            lines.push(track_line);
        }
    }
    let mut text = String::with_capacity(body_bytes + 32);
    text.push_str(&head);
    for line in &lines {
        text.push_str(line);
        text.push('\n');
    }
    let sum = crc32fast::hash(text.as_bytes());
    format!("{text}{END}{FIELD}{}{FIELD}{sum:08x}\n", lines.len())
}

/// Fields of one TSV line; any fault marks it bad.
struct Fields<'a> {
    split: Split<'a, char>,
    is_bad: bool,
}

impl<'a> Fields<'a> {
    fn new(line: &'a str) -> Fields<'a> {
        Fields { split: line.split(FIELD), is_bad: false }
    }

    fn raw(&mut self) -> &'a str {
        let field = self.split.next();
        self.is_bad |= field.is_none();
        field.unwrap_or_default()
    }

    fn words(&mut self) -> String {
        let raw = self.raw();
        unescape(raw, &mut self.is_bad)
    }

    fn is_done(&mut self) -> bool {
        !self.is_bad && self.split.next().is_none()
    }
}

fn unescape(raw: &str, is_bad: &mut bool) -> String {
    let mut text = String::new();
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('t') => text.push('\t'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => *is_bad = true,
        }
    }
    text
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_BYTES_MAX
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Whether a later version of the app wrote the file.
pub(super) fn is_newer(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(HEAD_BYTES)]);
    let format = head.strip_prefix(MAGIC).and_then(|rest| rest.strip_prefix(FIELD)?.split([FIELD, '\n']).next());
    format.and_then(|format| format.parse::<u32>().ok()).is_some_and(|format| format > FORMAT)
}

/// What can still be read of a damaged file.
pub(super) fn salvage(bytes: &[u8]) -> Vec<Playlist> {
    lists(String::from_utf8_lossy(bytes).lines()).0
}

/// Decodes saved playlists; none when damaged or unknown version.
pub(super) fn decode(bytes: &[u8]) -> Option<Vec<Playlist>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('\r') {
        return None;
    }
    let (body, last) = text.split_at(text.strip_suffix('\n')?.rfind('\n')? + 1);
    let mut tail = last.trim_end_matches('\n').split(FIELD);
    (tail.next()? == END).then_some(())?;
    let count: usize = tail.next()?.parse().ok()?;
    let sum = u32::from_str_radix(tail.next()?, 16).ok()?;
    (tail.next().is_none() && crc32fast::hash(body.as_bytes()) == sum).then_some(())?;

    let mut lines = body.lines();
    let mut head = lines.next()?.split(FIELD);
    let is_known = head.next()? == MAGIC && head.next()?.parse::<u32>().ok()? == FORMAT && head.next().is_none();
    let lines: Vec<&str> = lines.collect();
    (is_known && lines.len() == count).then_some(())?;
    let (out, is_whole) = lists(lines.into_iter());
    is_whole.then_some(out)
}

/// The playlists `lines` spell, and whether every line was sound.
fn lists<'a>(lines: impl Iterator<Item = &'a str>) -> (Vec<Playlist>, bool) {
    let mut is_whole = true;
    let mut out: Vec<Playlist> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    let mut current_tracks: HashSet<String> = HashSet::new();
    let mut accepting = false;

    for line in lines {
        let mut fields = Fields::new(line);
        match fields.raw() {
            PLAYLIST => {
                let id = fields.raw().to_string();
                let kind = fields.raw();
                let name = fields.words();
                let is_system = kind == SYSTEM && id == FAVORITES_ID;
                let is_user = kind == USER && !id.eq_ignore_ascii_case(FAVORITES_ID);
                if !fields.is_done() || !is_valid_id(&id) || !(is_system || is_user) {
                    (is_whole, accepting) = (false, false);
                    continue;
                }
                if out.len() >= PLAYLISTS_MAX || !seen_ids.insert(id.to_ascii_lowercase()) {
                    accepting = false;
                    continue;
                }
                let cleaned = if is_system { String::new() } else { clean_name(&name) };
                if !is_system {
                    let folded = fold_key(&cleaned);
                    if cleaned.is_empty()
                        || cleaned.chars().count() > NAME_CHARS_MAX
                        || folded == FAVORITES_ID
                        || !seen_names.insert(folded)
                    {
                        accepting = false;
                        continue;
                    }
                }
                current_tracks.clear();
                out.push(Playlist { id, name: cleaned, is_system, tracks: Vec::new() });
                accepting = true;
            }
            TRACK => {
                let path = fields.words();
                if !fields.is_done() || out.is_empty() || !is_valid_path(&path) {
                    is_whole = false;
                    continue;
                }
                if !accepting {
                    continue;
                }
                if let Some(playlist) = out.last_mut()
                    && playlist.tracks.len() < TRACKS_MAX
                    && current_tracks.insert(fold_key(&path))
                {
                    playlist.tracks.push(path);
                }
            }
            _ => (is_whole, accepting) = (false, false),
        }
    }
    (out, is_whole)
}
