//! TSV encoding and decoding for the music metadata cache.

use std::fmt::Display;
use std::str::Split;

use super::{Cached, FolderCount, Row, RowKind};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::music::tags::Tags;
use crate::music::{Codec, Format, UNSUPPORTED};

const MAGIC: &str = "music";
const FORMAT: u32 = 2;
const END: &str = "end";
const FIELD: char = '\t';
const SONG: &str = "s";
const UNPLAYABLE: &str = "u";
const FOLDER: &str = "c";
/// Longest card path stored as a cache key.
pub(super) const PATH_BYTES_MAX: usize = 1024;
const TEXT_BYTES_MAX: usize = 512;

/// Whether `path` is valid and short enough to cache.
pub(super) fn is_cacheable_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= PATH_BYTES_MAX
}

/// `text` cut to `most` bytes at a letter's edge.
fn cut(text: &str, most: usize) -> &str {
    let end = (0..=most.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    &text[..end]
}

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

    fn words(self, text: &str, most: usize) -> Line {
        self.escaped(cut(text, most))
    }

    fn plain<T: Copy + Display>(mut self, value: T) -> Line {
        self.0.push(FIELD);
        self.0.push_str(&value.to_string());
        self
    }

    fn maybe(self, value: Option<impl Display>) -> Line {
        let text = value.map_or_default(|value| value.to_string());
        self.plain(text.as_str())
    }
}

fn encode_row(row: &Row) -> Option<String> {
    if !is_cacheable_path(&row.path) {
        return None;
    }
    let line = match &row.kind {
        RowKind::Entry { size, entry: Cached::Song { tags, format } } => {
            let mut line = Line::new(SONG)
                .escaped(&row.path)
                .plain(*size)
                .plain(row.modified)
                .plain(format.codec.name())
                .plain(format.rate)
                .plain(format.channels)
                .plain(format.kbps)
                .maybe(format.frames)
                .maybe(tags.disc)
                .maybe(tags.track)
                .words(&tags.title, TEXT_BYTES_MAX)
                .words(&tags.artist, TEXT_BYTES_MAX)
                .words(&tags.album, TEXT_BYTES_MAX);
            if !tags.album_artist.is_empty() {
                line = line.words(&tags.album_artist, TEXT_BYTES_MAX);
            }
            line.0
        }
        RowKind::Entry { size, entry: Cached::Unplayable { format } } => {
            Line::new(UNPLAYABLE).escaped(&row.path).plain(*size).plain(row.modified).plain(*format).0
        }
        RowKind::Folder(count) => {
            Line::new(FOLDER)
                .escaped(&row.path)
                .plain(row.modified)
                .plain(count.songs)
                .plain(u8::from(count.is_capped))
                .0
        }
    };
    Some(line)
}

/// Encodes newest `rows` within `max_bytes`, preserving oldest-first order.
pub(super) fn encode(rows: &[Row], max_bytes: usize) -> String {
    let head = format!("{MAGIC}{FIELD}{FORMAT}\n");
    let mut kept: Vec<String> = Vec::new();
    let mut body_bytes = head.len();
    for row in rows.iter().rev() {
        let Some(line) = encode_row(row) else { continue };
        let next_count = kept.len() + 1;
        let tail_bytes = format!("{END}{FIELD}{next_count}{FIELD}00000000\n").len();
        if body_bytes + line.len() + 1 + tail_bytes > max_bytes {
            break;
        }
        body_bytes += line.len() + 1;
        kept.push(line);
    }
    kept.reverse();
    let mut text = String::with_capacity(body_bytes + 32);
    text.push_str(&head);
    for line in &kept {
        text.push_str(line);
        text.push('\n');
    }
    let sum = crc32fast::hash(text.as_bytes());
    format!("{text}{END}{FIELD}{}{FIELD}{sum:08x}\n", kept.len())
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

    fn optional_words(&mut self) -> String {
        match self.split.next() {
            Some(raw) => unescape(raw, &mut self.is_bad),
            None => String::new(),
        }
    }

    fn number<T: std::str::FromStr + Default>(&mut self) -> T {
        let parsed = self.raw().parse().ok();
        self.is_bad |= parsed.is_none();
        parsed.unwrap_or_default()
    }

    fn maybe_number<T: std::str::FromStr>(&mut self) -> Option<T> {
        match self.raw() {
            "" => None,
            text => {
                let parsed = text.parse().ok();
                self.is_bad |= parsed.is_none();
                parsed
            }
        }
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

fn parse_codec(word: &str) -> Option<Codec> {
    match word {
        "MP3" => Some(Codec::Mp3),
        "WAV" => Some(Codec::Wav),
        "FLAC" => Some(Codec::Flac),
        "OGG" => Some(Codec::Ogg),
        _ => None,
    }
}

fn parse_format(word: &str) -> Option<&'static str> {
    match word {
        "MP3" => Some("MP3"),
        "WAV" => Some("WAV"),
        "FLAC" => Some("FLAC"),
        "OGG" => Some("OGG"),
        other => UNSUPPORTED.iter().find(|(_, name)| *name == other).map(|(_, name)| *name),
    }
}

fn decode_row(line: &str) -> Option<Row> {
    let mut fields = Fields::new(line);
    let tag = fields.raw();
    let path = fields.words();
    if !is_cacheable_path(&path) {
        return None;
    }
    let (modified, kind) = match tag {
        SONG => {
            let size: u64 = fields.number();
            let modified: u64 = fields.number();
            let codec = parse_codec(fields.raw())?;
            let rate: u32 = fields.number();
            let channels: u8 = fields.number();
            let kbps: u32 = fields.number();
            let frames = fields.maybe_number();
            let disc = fields.maybe_number();
            let track = fields.maybe_number();
            let (title, artist, album) = (fields.words(), fields.words(), fields.words());
            let album_artist = fields.optional_words();
            if rate == 0 || channels == 0 || disc == Some(0) || track == Some(0) {
                return None;
            }
            let entry = Cached::Song {
                tags: Tags { title, artist, album_artist, album, track, disc },
                format: Format { codec, rate, channels, kbps, frames },
            };
            (modified, RowKind::Entry { size, entry })
        }
        UNPLAYABLE => {
            let size: u64 = fields.number();
            let modified: u64 = fields.number();
            let entry = Cached::Unplayable { format: parse_format(fields.raw())? };
            (modified, RowKind::Entry { size, entry })
        }
        FOLDER => {
            let modified: u64 = fields.number();
            let songs: usize = fields.number();
            let is_capped = match fields.raw() {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            if songs > FOLDER_ENTRIES_MAX {
                return None;
            }
            (modified, RowKind::Folder(FolderCount { songs, is_capped }))
        }
        _ => return None,
    };
    fields.is_done().then_some(Row { path, modified, kind })
}

/// Decodes a cache file; none when damaged or unknown version.
pub(super) fn decode(bytes: &[u8], limit: usize) -> Option<Vec<Row>> {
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
    let rows: Vec<Row> = lines.into_iter().map(decode_row).collect::<Option<_>>()?;
    let entry_count = rows.iter().filter(|row| matches!(row.kind, RowKind::Entry { .. })).count();
    let folder_count = rows.len() - entry_count;
    let mut skip_entries = entry_count.saturating_sub(limit);
    let mut skip_folders = folder_count.saturating_sub(limit);
    let kept = rows
        .into_iter()
        .filter(|row| {
            let skip = match row.kind {
                RowKind::Entry { .. } => &mut skip_entries,
                RowKind::Folder(_) => &mut skip_folders,
            };
            if *skip > 0 {
                *skip -= 1;
                false
            } else {
                true
            }
        })
        .collect();
    Some(kept)
}
