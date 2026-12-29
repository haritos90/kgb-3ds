//! TSV encoding and decoding for the directory stats cache.

use std::fmt::Display;
use std::str::Split;

use super::DirStats;
use crate::card::FOLDER_ENTRIES_MAX;
use crate::storage::Storage;

const MAGIC: &str = "dirs";
const FORMAT: u32 = 1;
const END: &str = "end";
const FIELD: char = '\t';
const DIR_TAG: &str = "d";
/// Longest card path stored as a cache key.
pub(super) const PATH_BYTES_MAX: usize = 1024;

/// A directory stats row encoded to or decoded from disk.
pub(super) struct DiskRow {
    pub(super) path: String,
    pub(super) stats: DirStats,
}

/// Whether `path` is an SD path short enough to persist.
pub(super) fn is_persistable_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= PATH_BYTES_MAX && Storage::of(path) == Some(Storage::Sd)
}

/// One TSV line being assembled.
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

    fn plain<T: Copy + Display>(mut self, value: T) -> Line {
        self.0.push(FIELD);
        self.0.push_str(&value.to_string());
        self
    }
}

fn encode_row(row: &DiskRow) -> Option<String> {
    if row.stats.is_dirty || !is_persistable_path(&row.path) {
        return None;
    }
    Some(
        Line::new(DIR_TAG)
            .escaped(&row.path)
            .plain(row.stats.direct_songs)
            .plain(row.stats.recursive_songs)
            .plain(row.stats.direct_items)
            .plain(u8::from(row.stats.is_capped))
            .plain(u8::from(row.stats.is_complete))
            .0,
    )
}

/// Encodes newest clean `rows` within `max_bytes`, oldest-first.
#[optimize(speed)]
pub(super) fn encode(rows: &[DiskRow], max_bytes: usize) -> String {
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

    fn number(&mut self) -> usize {
        let parsed = self.raw().parse().ok();
        self.is_bad |= parsed.is_none();
        parsed.unwrap_or_default()
    }

    fn flag(&mut self) -> Option<bool> {
        match self.raw() {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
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

#[optimize(speed)]
fn decode_row(line: &str) -> Option<DiskRow> {
    let mut fields = Fields::new(line);
    if fields.raw() != DIR_TAG {
        return None;
    }
    let path = fields.words();
    if !is_persistable_path(&path) {
        return None;
    }
    let direct_songs = fields.number();
    let recursive_songs = fields.number();
    let direct_items = fields.number();
    let is_capped = fields.flag()?;
    let is_complete = fields.flag()?;
    let within_cap = direct_songs <= FOLDER_ENTRIES_MAX
        && recursive_songs <= FOLDER_ENTRIES_MAX
        && direct_items <= FOLDER_ENTRIES_MAX;
    if !within_cap || !fields.is_done() {
        return None;
    }
    let stats = DirStats { direct_songs, recursive_songs, direct_items, is_capped, is_complete, is_dirty: false };
    Some(DiskRow { path, stats })
}

/// Decodes a directory stats file; none when damaged.
pub(super) fn decode(bytes: &[u8], limit: usize) -> Option<Vec<DiskRow>> {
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
    let mut rows = Vec::with_capacity(lines.len());
    for line in lines {
        rows.push(decode_row(line)?);
    }
    rows.drain(..rows.len().saturating_sub(limit));
    Some(rows)
}
