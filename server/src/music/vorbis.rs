//! Bounded streaming parser for OGG and FLAC Vorbis comments.

use std::io;

use super::tags::{Tags, leading_number};
use super::{damaged, read_some_at};
use crate::platform::FileRead;

/// Longest text kept from one Vorbis comment field.
pub(super) const TEXT_MAX_CHARS: usize = 120;
/// Largest wanted tag value read into memory.
const TEXT_VALUE_MAX: usize = 4 * 1024;
/// Prefix bytes inspected to match a tag key and `=`.
const KEY_PREFIX_MAX: usize = 24;
/// Maximum comment entries scanned in one block.
const VORBIS_COMMENTS_MAX: u32 = 4096;
/// Maximum vendor string or comment block size accepted.
const VORBIS_BLOCK_MAX: u64 = 16 * 1024 * 1024;
/// Read chunk size while streaming FLAC Vorbis comments.
const FILE_BUF_BYTES: usize = 4 * 1024;

/// Sequential byte source over a Vorbis comment payload.
pub(super) trait CommentStream {
    /// Fills `out`; returns false on clean end of block.
    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<bool>;
    /// Skips `amount` bytes; returns false on clean end of block.
    fn skip(&mut self, amount: u64) -> io::Result<bool>;
}

#[derive(Clone, Copy)]
enum Field {
    Title,
    Artist,
    AlbumArtist,
    Album,
    Track,
    Disc,
}

fn read_u32_le(stream: &mut impl CommentStream) -> io::Result<Option<u32>> {
    let mut raw = [0u8; 4];
    if !stream.read_exact(&mut raw)? {
        return Ok(None);
    }
    Ok(Some(u32::from_le_bytes(raw)))
}

fn is_complete(tags: &Tags) -> bool {
    !tags.title.is_empty()
        && !tags.artist.is_empty()
        && !tags.album_artist.is_empty()
        && !tags.album.is_empty()
        && tags.track.is_some()
        && tags.disc.is_some()
}

fn wanted_field(key: &[u8], tags: &Tags) -> Option<Field> {
    if key.eq_ignore_ascii_case(b"TITLE") && tags.title.is_empty() {
        Some(Field::Title)
    } else if key.eq_ignore_ascii_case(b"ARTIST") && tags.artist.is_empty() {
        Some(Field::Artist)
    } else if (key.eq_ignore_ascii_case(b"ALBUMARTIST") || key.eq_ignore_ascii_case(b"ALBUM ARTIST"))
        && tags.album_artist.is_empty()
    {
        Some(Field::AlbumArtist)
    } else if key.eq_ignore_ascii_case(b"ALBUM") && tags.album.is_empty() {
        Some(Field::Album)
    } else if key.eq_ignore_ascii_case(b"TRACKNUMBER") && tags.track.is_none() {
        Some(Field::Track)
    } else if key.eq_ignore_ascii_case(b"DISCNUMBER") && tags.disc.is_none() {
        Some(Field::Disc)
    } else {
        None
    }
}

/// Streams Vorbis comments into `Tags` without buffering large fields.
pub(super) fn parse_comments(stream: &mut impl CommentStream) -> io::Result<Tags> {
    let mut tags = Tags::default();
    let Some(vendor_len) = read_u32_le(stream)? else { return Ok(tags) };
    if u64::from(vendor_len) > VORBIS_BLOCK_MAX || !stream.skip(u64::from(vendor_len))? {
        return Ok(tags);
    }
    let Some(count) = read_u32_le(stream)? else { return Ok(tags) };
    let mut value_buf = Vec::new();
    for _ in 0..count.min(VORBIS_COMMENTS_MAX) {
        if is_complete(&tags) {
            break;
        }
        let Some(len) = read_u32_le(stream)? else { break };
        let len_u64 = u64::from(len);
        let prefix_len = len_u64.min(KEY_PREFIX_MAX as u64) as usize;
        let mut prefix = [0u8; KEY_PREFIX_MAX];
        if !stream.read_exact(&mut prefix[..prefix_len])? {
            break;
        }
        let rest_len = len_u64 - prefix_len as u64;
        let Some(eq) = prefix[..prefix_len].iter().position(|&byte| byte == b'=') else {
            if !stream.skip(rest_len)? {
                break;
            }
            continue;
        };
        let Some(field) = wanted_field(&prefix[..eq], &tags) else {
            if !stream.skip(rest_len)? {
                break;
            }
            continue;
        };
        let prefix_val = &prefix[eq + 1..prefix_len];
        let total_val = prefix_val.len() as u64 + rest_len;
        if total_val > TEXT_VALUE_MAX as u64 {
            if !stream.skip(rest_len)? {
                break;
            }
            continue;
        }
        let total_len = total_val as usize;
        value_buf.resize(total_len, 0);
        value_buf[..prefix_val.len()].copy_from_slice(prefix_val);
        if rest_len > 0 && !stream.read_exact(&mut value_buf[prefix_val.len()..])? {
            break;
        }
        let value = String::from_utf8_lossy(&value_buf);
        let clean: String = value.trim().chars().filter(|letter| !letter.is_control()).take(TEXT_MAX_CHARS).collect();
        if clean.is_empty() {
            continue;
        }
        match field {
            Field::Title => tags.title = clean,
            Field::Artist => tags.artist = clean,
            Field::AlbumArtist => tags.album_artist = clean,
            Field::Album => tags.album = clean,
            Field::Track => tags.track = leading_number(&clean),
            Field::Disc => tags.disc = leading_number(&clean),
        }
    }
    if tags.artist.is_empty() && !tags.album_artist.is_empty() {
        tags.artist.clone_from(&tags.album_artist);
    }
    Ok(tags)
}

#[cfg(test)]
struct SliceComments<'a>(&'a [u8]);

#[cfg(test)]
impl CommentStream for SliceComments<'_> {
    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<bool> {
        if self.0.len() < out.len() {
            self.0 = &[];
            return Ok(false);
        }
        let (head, tail) = self.0.split_at(out.len());
        out.copy_from_slice(head);
        self.0 = tail;
        Ok(true)
    }

    fn skip(&mut self, amount: u64) -> io::Result<bool> {
        let Ok(step) = usize::try_from(amount) else {
            self.0 = &[];
            return Ok(false);
        };
        if self.0.len() < step {
            self.0 = &[];
            return Ok(false);
        }
        self.0 = &self.0[step..];
        Ok(true)
    }
}

/// Parses an in-memory Vorbis comment slice into `Tags`.
#[cfg(test)]
pub(super) fn parse_slice(body: &[u8]) -> Tags {
    parse_comments(&mut SliceComments(body)).unwrap_or_default()
}

struct FileComments<'a> {
    file: &'a mut dyn FileRead,
    pos: u64,
    end: u64,
    buf: Vec<u8>,
    buf_pos: usize,
    buf_len: usize,
}

impl<'a> FileComments<'a> {
    fn new(file: &'a mut dyn FileRead, start: u64, length: u32) -> FileComments<'a> {
        let end = start.saturating_add(u64::from(length)).min(file.size());
        let cap = usize::try_from(end.saturating_sub(start)).unwrap_or(FILE_BUF_BYTES).min(FILE_BUF_BYTES);
        FileComments { file, pos: start.min(end), end, buf: vec![0u8; cap], buf_pos: 0, buf_len: 0 }
    }

    fn remaining(&self) -> u64 {
        (self.buf_len - self.buf_pos) as u64 + self.end.saturating_sub(self.pos)
    }
}

impl CommentStream for FileComments<'_> {
    fn read_exact(&mut self, mut out: &mut [u8]) -> io::Result<bool> {
        if out.len() as u64 > self.remaining() {
            self.pos = self.end;
            self.buf_pos = self.buf_len;
            return Ok(false);
        }
        while !out.is_empty() {
            if self.buf_pos < self.buf_len {
                let take = out.len().min(self.buf_len - self.buf_pos);
                out[..take].copy_from_slice(&self.buf[self.buf_pos..self.buf_pos + take]);
                self.buf_pos += take;
                out = &mut out[take..];
                continue;
            }
            let left = self.end.saturating_sub(self.pos);
            if left == 0 {
                return Ok(false);
            }
            let want = usize::try_from(left).unwrap_or(self.buf.len()).min(self.buf.len());
            let got = read_some_at(self.file, self.pos, &mut self.buf[..want])?;
            if got == 0 {
                return Err(damaged());
            }
            self.pos += got as u64;
            self.buf_pos = 0;
            self.buf_len = got;
        }
        Ok(true)
    }

    fn skip(&mut self, amount: u64) -> io::Result<bool> {
        if amount > self.remaining() {
            self.pos = self.end;
            self.buf_pos = self.buf_len;
            return Ok(false);
        }
        let buffered = (self.buf_len - self.buf_pos) as u64;
        if amount <= buffered {
            self.buf_pos += amount as usize;
        } else {
            self.buf_pos = 0;
            self.buf_len = 0;
            self.pos += amount - buffered;
        }
        Ok(true)
    }
}

/// Streams a FLAC `VORBIS_COMMENT` block directly from `file`.
pub(super) fn parse_file(file: &mut dyn FileRead, start: u64, length: u32) -> io::Result<Tags> {
    let mut reader = FileComments::new(file, start, length);
    parse_comments(&mut reader)
}
