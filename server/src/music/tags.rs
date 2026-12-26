//! Song title, artist, album, track and disc tags.

use super::read_some_at;
use crate::bytes::{u32_be, u32_le};
use crate::platform::FileRead;
use crate::store::words::{Shape, drawn};

/// The ID3v1 tag at a file's end.
pub const ID3V1_BYTES: usize = 128;
const ID3_HEADER: usize = 10;
const ID3V1_FIELD: usize = 30;
/// Longest text kept from one field.
pub(super) const TEXT_MAX_CHARS: usize = 120;
/// Maximum frames inspected in one ID3v2 tag.
const FRAMES_MAX: usize = 256;
/// Maximum payload bytes read from one wanted text frame.
const TEXT_FRAME_MAX_BYTES: usize = 4096;
/// Max body read for unsynchronised v2.2 / v2.3 tags.
const UNSYNC_MAX_BYTES: usize = 64 * 1024;

/// Windows-1252 map for `0x80..=0x9F` in ISO-8859-1 / ID3v1 text.
const WIN1252: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02C6}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}',
    '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}',
    '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub track: Option<u32>,
    pub disc: Option<u32>,
}

impl Tags {
    pub fn is_empty(&self) -> bool {
        self.title.is_empty()
            && self.artist.is_empty()
            && self.album_artist.is_empty()
            && self.album.is_empty()
            && self.track.is_none()
            && self.disc.is_none()
    }

    /// Fills what this lacks from `other`.
    pub fn or(mut self, other: Tags) -> Tags {
        let keep = |mine: &mut String, theirs: String| {
            if mine.is_empty() {
                *mine = theirs;
            }
        };
        keep(&mut self.title, other.title);
        keep(&mut self.artist, other.artist);
        keep(&mut self.album_artist, other.album_artist);
        keep(&mut self.album, other.album);
        self.track = self.track.or(other.track);
        self.disc = self.disc.or(other.disc);
        self
    }

    fn set(&mut self, field: Field, text: &str) {
        let cleaned = clean_text(text);
        if cleaned.is_empty() {
            return;
        }
        match field {
            Field::Title if self.title.is_empty() => self.title = cleaned,
            Field::Artist if self.artist.is_empty() => self.artist = cleaned,
            Field::AlbumArtist if self.album_artist.is_empty() => self.album_artist = cleaned,
            Field::Album if self.album.is_empty() => self.album = cleaned,
            Field::Track if self.track.is_none() => self.track = leading_number(&cleaned),
            Field::Disc if self.disc.is_none() => self.disc = leading_number(&cleaned),
            Field::Title | Field::Artist | Field::AlbumArtist | Field::Album | Field::Track | Field::Disc => {}
        }
    }

    fn is_complete(&self) -> bool {
        !self.title.is_empty()
            && !self.artist.is_empty()
            && !self.album_artist.is_empty()
            && !self.album.is_empty()
            && self.track.is_some()
            && self.disc.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Title,
    Artist,
    AlbumArtist,
    Album,
    Track,
    Disc,
}

/// One line of `raw`; empty when nothing shows.
pub(super) fn visible(raw: &str, most: usize) -> String {
    let mut line = Shape::Line.cut(raw, usize::MAX);
    if drawn(&line).is_empty() {
        return String::new();
    }
    if let Some((end, _)) = line.char_indices().nth(most) {
        line.truncate(end);
        line.truncate(line.trim_end().len());
    }
    line
}

/// A tag's text as screens show it.
pub(super) fn clean_text(text: &str) -> String {
    visible(text, TEXT_MAX_CHARS)
}

/// The tag's title, else what shows of the file's name.
pub fn title_or_name(title: String, name: &str) -> String {
    if !title.is_empty() {
        return title;
    }
    let stem = crate::paths::stem(name);
    let shown = visible(stem, usize::MAX);
    if shown.is_empty() { stem.to_string() } else { shown }
}

/// "3" or "3/12" as 3.
pub(super) fn leading_number(text: &str) -> Option<u32> {
    text.split('/').next()?.trim().parse().ok().filter(|&n| n > 0)
}

/// Whole tag length from its first ten bytes.
pub fn id3v2_len(head: &[u8]) -> usize {
    if head.len() < ID3_HEADER || &head[..3] != b"ID3" {
        return 0;
    }
    let (version, revision, flags) = (head[3], head[4], head[5]);
    if !(2..=4).contains(&version) || revision == 0xFF {
        return 0;
    }
    let Some(body) = syncsafe(&head[6..10]) else {
        return 0;
    };
    let size = body as usize + ID3_HEADER;
    if version == 4 && flags & 0x10 != 0 { size + ID3_HEADER } else { size }
}

fn syncsafe(bytes: &[u8]) -> Option<u32> {
    bytes.iter().try_fold(0u32, |sum, byte| (byte & 0x80 == 0).then_some((sum << 7) | u32::from(*byte)))
}

/// Undoes the unsynchronisation scheme: FF 00 becomes FF.
fn resync(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut after_ff = false;
    for &byte in bytes {
        if !(after_ff && byte == 0) {
            out.push(byte);
        }
        after_ff = byte == 0xFF;
    }
    out
}

enum Input<'a> {
    Slice(&'a [u8]),
    File { file: &'a mut dyn FileRead, limit: u64 },
}

impl Input<'_> {
    fn len(&self) -> u64 {
        match self {
            Input::Slice(bytes) => bytes.len() as u64,
            Input::File { file, limit } => file.size().min(*limit),
        }
    }

    fn read_at(&mut self, at: u64, out: &mut [u8]) -> usize {
        let end = self.len();
        if at >= end || out.is_empty() {
            return 0;
        }
        let wanted = usize::try_from(end - at).unwrap_or(usize::MAX).min(out.len());
        match self {
            Input::Slice(bytes) => {
                let start = at as usize;
                out[..wanted].copy_from_slice(&bytes[start..start + wanted]);
                wanted
            }
            Input::File { file, .. } => read_some_at(*file, at, &mut out[..wanted]).unwrap_or(0),
        }
    }
}

/// What an ID3v2 tag says from an in-memory buffer.
pub fn id3v2(tag: &[u8]) -> Tags {
    parse_id3v2(&mut Input::Slice(tag), 0)
}

/// Streams an ID3v2 tag, skipping non-text frame payloads.
pub fn id3v2_from(file: &mut dyn FileRead, at: u64, limit: u64) -> Tags {
    parse_id3v2(&mut Input::File { file, limit }, at)
}

fn parse_id3v2(input: &mut Input<'_>, at: u64) -> Tags {
    let mut head = [0u8; ID3_HEADER];
    if input.read_at(at, &mut head) < ID3_HEADER || id3v2_len(&head) == 0 {
        return Tags::default();
    }
    let (version, flags) = (head[3], head[5]);
    // ID3v2.2 compression flag has no defined algorithm.
    if version == 2 && flags & 0x40 != 0 {
        return Tags::default();
    }
    let Some(body_len) = syncsafe(&head[6..10]).map(u64::from) else {
        return Tags::default();
    };
    let body_start = at.saturating_add(ID3_HEADER as u64);
    let body_end = body_start.saturating_add(body_len).min(input.len());
    if flags & 0x80 != 0 && version < 4 {
        let take =
            usize::try_from(body_end.saturating_sub(body_start)).unwrap_or(UNSYNC_MAX_BYTES).min(UNSYNC_MAX_BYTES);
        let mut raw = vec![0u8; take];
        let read = input.read_at(body_start, &mut raw);
        let whole = resync(&raw[..read]);
        return parse_frames(&mut Input::Slice(&whole), 0, whole.len() as u64, version, flags & !0x80);
    }
    parse_frames(input, body_start, body_end, version, flags)
}

fn is_frame_id(id: &[u8]) -> bool {
    id.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NextBoundary {
    Frame,
    End,
    Padding,
    Invalid,
}

fn classify_boundary(input: &mut Input<'_>, at: u64, body_end: u64) -> NextBoundary {
    if at > body_end {
        return NextBoundary::Invalid;
    }
    if at == body_end {
        return NextBoundary::End;
    }
    let mut peek = [0u8; 4];
    let left = usize::try_from(body_end - at).unwrap_or(4).min(4);
    if input.read_at(at, &mut peek[..left]) < left {
        return NextBoundary::Invalid;
    }
    if left == 4 && body_end - at >= 10 && is_frame_id(&peek) {
        NextBoundary::Frame
    } else if peek[..left].iter().all(|&byte| byte == 0) {
        NextBoundary::Padding
    } else {
        NextBoundary::Invalid
    }
}

fn v24_frame_size(input: &mut Input<'_>, start: u64, raw: &[u8], body_end: u64) -> Option<u64> {
    let be = u64::from(u32_be(raw, 0)?);
    let Some(ss) = syncsafe(raw).map(u64::from) else {
        return Some(be);
    };
    if ss == be {
        return Some(ss);
    }
    let ss_kind = start.checked_add(ss).map_or(NextBoundary::Invalid, |next| classify_boundary(input, next, body_end));
    if matches!(ss_kind, NextBoundary::Frame | NextBoundary::End) {
        return Some(ss);
    }
    let be_kind = start.checked_add(be).map_or(NextBoundary::Invalid, |next| classify_boundary(input, next, body_end));
    let prefer_be = match ss_kind {
        NextBoundary::Padding => be_kind == NextBoundary::Frame,
        NextBoundary::Invalid => be_kind != NextBoundary::Invalid,
        NextBoundary::Frame | NextBoundary::End => false,
    };
    Some(if prefer_be { be } else { ss })
}

fn frame_size_of(input: &mut Input<'_>, head: &[u8], start: u64, body_end: u64, version: u8) -> Option<u64> {
    match version {
        2 => Some(u64::from(u32::from_be_bytes([0, head[3], head[4], head[5]]))),
        3 => u32_be(head, 4).map(u64::from),
        _ => v24_frame_size(input, start, &head[4..8], body_end),
    }
}

fn extended_header_len(input: &mut Input<'_>, at: u64, body_end: u64, version: u8) -> Option<u64> {
    if body_end.saturating_sub(at) < 4 {
        return None;
    }
    let mut size_bytes = [0u8; 4];
    if input.read_at(at, &mut size_bytes) < 4 {
        return None;
    }
    if version == 3 {
        u32_be(&size_bytes, 0).and_then(|size| size.checked_add(4)).map(u64::from)
    } else {
        syncsafe(&size_bytes).filter(|&size| size >= 6).map(u64::from)
    }
}

fn decode_payload(raw: &[u8], version: u8, tag_flags: u8, frame_flags: u16) -> Vec<u8> {
    match version {
        3 => {
            if frame_flags & 0x0020 != 0 {
                raw.get(1..).unwrap_or(&[]).to_vec()
            } else {
                raw.to_vec()
            }
        }
        4 => {
            // Resync before stripping v2.4 grouping and data length indicator.
            let resynced;
            let mut slice = if tag_flags & 0x80 != 0 || frame_flags & 0x0002 != 0 {
                resynced = resync(raw);
                resynced.as_slice()
            } else {
                raw
            };
            if frame_flags & 0x0040 != 0 {
                slice = slice.get(1..).unwrap_or(&[]);
            }
            if frame_flags & 0x0001 != 0 {
                slice = slice.get(4..).unwrap_or(&[]);
            }
            slice.to_vec()
        }
        _ => raw.to_vec(),
    }
}

fn parse_frames(input: &mut Input<'_>, body_start: u64, body_end: u64, version: u8, tag_flags: u8) -> Tags {
    let mut tags = Tags::default();
    let mut cursor = body_start;
    if tag_flags & 0x40 != 0 && version > 2 {
        let Some(ext) = extended_header_len(input, cursor, body_end, version) else {
            return tags;
        };
        cursor = cursor.saturating_add(ext);
    }
    let (id_bytes, head_len) = if version == 2 { (3usize, 6usize) } else { (4usize, 10usize) };
    let hidden = if version == 3 { 0x00C0 } else { 0x000C };
    let mut scratch = Vec::new();
    for _ in 0..FRAMES_MAX {
        if tags.is_complete() || cursor.saturating_add(head_len as u64) > body_end {
            break;
        }
        let mut head = [0u8; 10];
        if input.read_at(cursor, &mut head[..head_len]) < head_len {
            break;
        }
        let id = &head[..id_bytes];
        if !is_frame_id(id) {
            break;
        }
        let start = cursor + head_len as u64;
        let Some(size) = frame_size_of(input, &head, start, body_end, version) else {
            break;
        };
        let Some(next) = start.checked_add(size).filter(|&end| end <= body_end) else {
            break;
        };
        let frame_flags = if version == 2 { 0 } else { u16::from_be_bytes([head[8], head[9]]) };
        if let Some(field) = field_of(id)
            && frame_flags & hidden == 0
        {
            let take = usize::try_from(size).unwrap_or(TEXT_FRAME_MAX_BYTES).min(TEXT_FRAME_MAX_BYTES);
            scratch.resize(take, 0);
            let read = input.read_at(start, &mut scratch);
            let payload = decode_payload(&scratch[..read], version, tag_flags, frame_flags);
            let multi = !matches!(field, Field::Track | Field::Disc);
            let value = text(&payload, version, multi);
            tags.set(field, &value);
        }
        cursor = next;
    }
    if tags.artist.is_empty() && !tags.album_artist.is_empty() {
        tags.artist.clone_from(&tags.album_artist);
    }
    tags
}

fn field_of(id: &[u8]) -> Option<Field> {
    match id {
        b"TIT2" | b"TT2" => Some(Field::Title),
        b"TPE1" | b"TP1" => Some(Field::Artist),
        b"TPE2" | b"TP2" => Some(Field::AlbumArtist),
        b"TALB" | b"TAL" => Some(Field::Album),
        b"TRCK" | b"TRK" => Some(Field::Track),
        b"TPOS" | b"TPA" => Some(Field::Disc),
        _ => None,
    }
}

/// Decodes text by encoding; joins v2.4 multi-value lists.
fn text(data: &[u8], version: u8, multi: bool) -> String {
    let Some((encoding, rest)) = data.split_first() else { return String::new() };
    let decoded = match encoding {
        0 => latin1(rest),
        1 | 2 => utf16(rest, *encoding == 2),
        3 => String::from_utf8_lossy(rest).into_owned(),
        _ => return String::new(),
    };
    if version == 4 && multi {
        let mut out = String::new();
        for part in decoded.split('\0') {
            let cleaned = clean_text(part);
            if cleaned.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&cleaned);
        }
        out
    } else {
        decoded.split('\0').next().unwrap_or_default().to_string()
    }
}

fn utf16(bytes: &[u8], is_big: bool) -> String {
    let (is_big, bytes) = match bytes {
        [0xFF, 0xFE, rest @ ..] => (false, rest),
        [0xFE, 0xFF, rest @ ..] => (true, rest),
        _ => (is_big, bytes),
    };
    let units = bytes.as_chunks::<2>().0.iter().map(|pair| {
        let pair = *pair;
        if is_big { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) }
    });
    char::decode_utf16(units).map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
}

fn latin1(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| match byte {
            0x80..=0x9F => WIN1252[usize::from(byte - 0x80)],
            _ => char::from(byte),
        })
        .collect()
}

fn utf8_or_latin1(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| latin1(bytes), str::to_string)
}

/// The ID3v1 tag in a file's last 128 bytes.
pub fn id3v1(last: &[u8]) -> Tags {
    let mut tags = Tags::default();
    if last.len() != ID3V1_BYTES || &last[..3] != b"TAG" {
        return tags;
    }
    let field = |at: usize| latin1(crate::bytes::c_str(&last[at..at + ID3V1_FIELD]));
    tags.set(Field::Title, &field(3));
    tags.set(Field::Artist, &field(3 + ID3V1_FIELD));
    tags.set(Field::Album, &field(3 + 2 * ID3V1_FIELD));
    // ID3v1.1 keeps a track number in the comment's last byte.
    let (zero, number) = (last[125], last[126]);
    tags.track = (zero == 0 && number != 0).then_some(u32::from(number));
    tags
}

/// The tags in a WAV file's LIST INFO chunk body.
pub fn riff_info(body: &[u8]) -> Tags {
    let mut tags = Tags::default();
    if body.get(..4) != Some(b"INFO") {
        return tags;
    }
    let mut at = 4;
    while let (Some(id), Some(size)) = (body.get(at..at + 4), u32_le(body, at + 4)) {
        let start = at + 8;
        let Some(data) = start.checked_add(size as usize).and_then(|end| body.get(start..end)) else { break };
        let field = match id {
            b"INAM" => Some(Field::Title),
            b"IART" => Some(Field::Artist),
            b"IPRD" => Some(Field::Album),
            b"ITRK" | b"IPRT" => Some(Field::Track),
            _ => None,
        };
        if let Some(field) = field {
            tags.set(field, &utf8_or_latin1(crate::bytes::c_str(data)));
        }
        at = start + data.len() + data.len() % 2;
    }
    tags
}

#[cfg(test)]
mod tests;
