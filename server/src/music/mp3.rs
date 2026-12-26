//! MP3 files through `nanomp3`, read a block at a time.

mod vbr;

use std::io;

use nanomp3::{Channels, DecodeError, MAX_SAMPLES_PER_FRAME};

use self::vbr::{DECODER_DELAY, SeekTable, linear_offset, probe_untagged_bitrate};
use super::decode::Decoder;
use super::tags::{self, ID3V1_BYTES, Tags};
use super::{Codec, Format, Frame, damaged, read_some_at, unsupported};
use crate::bytes::u32_le;
use crate::platform::FileRead;

/// Bytes kept ahead; a frame is known by later ones.
const READ_BYTES: usize = 64 * 1024;
/// Initial read size when probing format and tags.
const PROBE_READ_BYTES: usize = 16 * 1024;
/// Refill once fewer bytes than this wait.
const REFILL_BELOW: usize = READ_BYTES / 2;
/// Bad frames in a row that make it damaged.
const BAD_FRAMES_MAX: u32 = 64;
/// Bytes without sound in one block that make it damaged.
const BARREN_BYTES_MAX: usize = 512 * 1024;
/// The longest frame there is.
const FRAME_BYTES_MAX: usize = 2881;
/// Frames decoded unheard to reach a place near the start.
const SKIP_FRAMES_MAX: u64 = 1 << 16;
/// Maximum stacked ID3v2 headers parsed at file start.
const ID3V2_STACK_MAX: usize = 4;
/// Maximum bytes scanned past ID3v2 for the first frame.
const SYNC_SCAN_MAX: u64 = 64 * 1024;
/// Overlap retained across sync-scan chunks for multi-frame header validation.
const SCAN_OVERLAP: usize = 4 * 1024;
/// Enhanced ID3v1 (`TAG+`) block preceding ID3v1 (`TAG`).
const ENHANCED_ID3V1_BYTES: usize = 227;
/// APEv2 footer/header length.
const APE_FOOTER_BYTES: usize = 32;
/// Single tail read covering `APETAGEX` + `TAG+` + `TAG`.
const TAIL_READ_BYTES: usize = ID3V1_BYTES + ENHANCED_ID3V1_BYTES + APE_FOOTER_BYTES;

/// Where the frames lie, and what the first one says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Layout {
    /// The first frame of sound, past any tag frame.
    first: u64,
    /// Where the sound ends, before any trailing tags.
    end: u64,
    /// Total raw decoded PCM frames before gapless start/end trimming.
    raw_frames: u64,
    /// Decoded PCM frames skipped at stream start (`encoder_delay + 529`).
    start_skip: u32,
    /// Whether trailing encoder padding is trimmed at `format.frames`.
    has_gapless: bool,
    format: Format,
}

/// Parses up to four stacked leading ID3v2 headers.
fn read_leading_tags(file: &mut dyn FileRead, head_buf: &[u8], size: u64) -> io::Result<(u64, Tags)> {
    let mut tag_end = 0u64;
    let mut tags = Tags::default();
    for _ in 0..ID3V2_STACK_MAX {
        if tag_end >= size {
            break;
        }
        let mut head = [0u8; 10];
        let got = if tag_end + 10 <= head_buf.len() as u64 {
            let at = tag_end as usize;
            head.copy_from_slice(&head_buf[at..at + 10]);
            10
        } else {
            read_some_at(file, tag_end, &mut head)?
        };
        let len = tags::id3v2_len(&head[..got]) as u64;
        if len == 0 {
            break;
        }
        let found = if tag_end.checked_add(len).is_some_and(|end| end <= head_buf.len() as u64) {
            let at = tag_end as usize;
            tags::id3v2(&head_buf[at..at + len as usize])
        } else {
            tags::id3v2_from(file, tag_end, size)
        };
        tags = tags.or(found);
        tag_end = tag_end.saturating_add(len).min(size);
    }
    Ok((tag_end, tags))
}

/// Strips trailing ID3v1, Enhanced ID3v1 and APEv2 tags.
fn strip_trailing_tags(file: &mut dyn FileRead, tag_end: u64, size: u64) -> io::Result<(u64, Tags)> {
    let mut end = size;
    let mut tags = Tags::default();
    if size <= tag_end {
        return Ok((end, tags));
    }
    let tail_at = size.saturating_sub(TAIL_READ_BYTES as u64).max(tag_end);
    let mut tail = [0u8; TAIL_READ_BYTES];
    let read = read_some_at(file, tail_at, &mut tail)?;
    let mut slice = &tail[..read];
    if slice.len() >= ID3V1_BYTES {
        let split = slice.len() - ID3V1_BYTES;
        if &slice[split..split + 3] == b"TAG" {
            tags = tags::id3v1(&slice[split..]);
            slice = &slice[..split];
            end -= ID3V1_BYTES as u64;
            if slice.len() >= ENHANCED_ID3V1_BYTES {
                let plus = slice.len() - ENHANCED_ID3V1_BYTES;
                if &slice[plus..plus + 4] == b"TAG+" {
                    slice = &slice[..plus];
                    end -= ENHANCED_ID3V1_BYTES as u64;
                }
            }
        }
    }
    if slice.len() >= APE_FOOTER_BYTES {
        let footer = &slice[slice.len() - APE_FOOTER_BYTES..];
        if &footer[..8] == b"APETAGEX" {
            let tag_size = u64::from(u32_le(footer, 12).unwrap_or(0));
            let has_header = footer[23] & 0x80 != 0;
            let total = tag_size.saturating_add(if has_header { APE_FOOTER_BYTES as u64 } else { 0 });
            if tag_size >= APE_FOOTER_BYTES as u64 && end.saturating_sub(tag_end) >= total {
                end -= total;
            }
        }
    }
    Ok((end, tags))
}

/// Length of the ID3v2 or APEv2 tag that starts `bytes`.
fn tag_len(bytes: &[u8]) -> usize {
    let is_ape_head = bytes.len() >= APE_FOOTER_BYTES && bytes.starts_with(b"APETAGEX") && bytes[23] & 0x20 != 0;
    if !is_ape_head {
        return tags::id3v2_len(bytes);
    }
    u32_le(bytes, 12).map_or(0, |size| APE_FOOTER_BYTES.saturating_add(size as usize))
}

/// Scans up to `SYNC_SCAN_MAX` bytes for the first frame.
fn find_first_frame(
    file: &mut dyn FileRead,
    buffer: &mut [u8],
    head_read: usize,
    tag_end: u64,
    end: u64,
) -> io::Result<(u64, usize, usize)> {
    if tag_end >= end {
        return Err(damaged());
    }
    let mut chunk_at = tag_end;
    let mut valid = if tag_end == 0 {
        head_read.min(usize::try_from(end).unwrap_or(usize::MAX))
    } else {
        let room = usize::try_from(end - tag_end).unwrap_or(usize::MAX).min(buffer.len());
        read_some_at(file, tag_end, &mut buffer[..room])?
    };
    loop {
        if let Some(frame) = nanomp3::frames(&buffer[..valid]).next() {
            let frame_at = chunk_at + frame.offset as u64;
            if frame_at.saturating_sub(tag_end) > SYNC_SCAN_MAX {
                return Err(damaged());
            }
            return Ok((chunk_at, valid, frame.offset));
        }
        let chunk_end = chunk_at + valid as u64;
        if chunk_end >= end || chunk_at.saturating_sub(tag_end) >= SYNC_SCAN_MAX {
            return Err(damaged());
        }
        let overlap = valid.min(SCAN_OVERLAP);
        let advance = valid - overlap;
        if advance == 0 {
            return Err(damaged());
        }
        buffer.copy_within(advance..valid, 0);
        chunk_at += advance as u64;
        let next_at = chunk_at + overlap as u64;
        let room = usize::try_from(end.saturating_sub(next_at)).unwrap_or(usize::MAX).min(buffer.len() - overlap);
        if room == 0 {
            return Err(damaged());
        }
        let got = read_some_at(file, next_at, &mut buffer[overlap..overlap + room])?;
        if got == 0 {
            return Err(damaged());
        }
        valid = overlap + got;
    }
}

/// Reads an MP3 layout, optional seek table and tags.
fn read_head(
    file: &mut dyn FileRead,
    buffer: &mut [u8],
    want_toc: bool,
) -> io::Result<(Layout, Option<Box<SeekTable>>, Tags)> {
    let size = file.size();
    let head_read = read_some_at(file, 0, buffer)?;
    let (tag_end, mut tags) = read_leading_tags(file, &buffer[..head_read], size)?;
    let (end, trailing_tags) = strip_trailing_tags(file, tag_end, size)?;
    tags = tags.or(trailing_tags);
    let (chunk_at, valid, frame_off) = find_first_frame(file, buffer, head_read, tag_end, end)?;
    let frame = nanomp3::frames(&buffer[frame_off..valid]).next().ok_or_else(damaged)?;
    if frame.layer != 3 {
        return Err(unsupported());
    }
    let channels = if frame.channels == Channels::Mono { 1 } else { 2 };
    let rate = frame.sample_rate;
    let samples_per_frame = frame.samples as u64;
    let fallback_kbps = frame.bitrate_kbps;
    let frame_at = chunk_at + frame_off as u64;
    let after_frame = frame_at + frame.data.len() as u64;
    let vbr = vbr::parse(frame.data, frame_at, after_frame, end, samples_per_frame, want_toc);
    let first = if vbr.is_some() { after_frame } else { frame_at };
    let audio_bytes = end.saturating_sub(first);

    let (raw_frames, start_skip, end_trim, has_gapless, kbps, seek_table) = match vbr {
        Some(tag) if tag.frames.is_some() => {
            let count = tag.frames.unwrap_or(0);
            let raw = u64::from(count).saturating_mul(samples_per_frame);
            let (skip, trim, gapless) = match tag.delay_padding {
                Some((delay, padding)) => {
                    let start = u64::from(delay) + DECODER_DELAY;
                    let end_pad = u64::from(padding).saturating_sub(DECODER_DELAY);
                    if start + end_pad < raw { (start as u32, end_pad as u32, true) } else { (0, 0, false) }
                }
                None => (0, 0, false),
            };
            let kbps = if raw > 0 {
                u32::try_from(u128::from(audio_bytes) * 8 * u128::from(rate) / u128::from(raw) / 1000)
                    .unwrap_or(u32::MAX)
            } else {
                fallback_kbps
            };
            (raw, skip, trim, gapless, kbps, tag.toc)
        }
        other => {
            let kbps = probe_untagged_bitrate(file, buffer, (chunk_at, valid), (first, end), rate, fallback_kbps)?;
            let raw = u64::try_from(u128::from(audio_bytes) * 8 * u128::from(rate) / (u128::from(kbps.max(1)) * 1000))
                .unwrap_or(u64::MAX);
            (raw, 0, 0, false, kbps, other.and_then(|tag| tag.toc))
        }
    };
    let playable = raw_frames.saturating_sub(u64::from(start_skip)).saturating_sub(u64::from(end_trim));
    let format = Format { codec: Codec::Mp3, rate, channels, kbps, frames: Some(playable) };
    let layout = Layout { first, end, raw_frames, start_skip, has_gapless, format };
    Ok((layout, seek_table, tags))
}

pub fn probe(file: &mut dyn FileRead) -> io::Result<(Format, Tags)> {
    let mut buffer = vec![0; PROBE_READ_BYTES];
    read_head(file, &mut buffer, false).map(|(layout, _, tags)| (layout.format, tags))
}

/// Decodes frames from a window that slides over the file.
pub struct Mp3 {
    decoder: Box<nanomp3::Decoder>,
    file: Option<Box<dyn FileRead>>,
    layout: Option<Layout>,
    seek_table: Option<Box<SeekTable>>,
    buffer: Box<[u8]>,
    /// The window: bytes `used..filled` of `buffer` wait.
    used: usize,
    filled: usize,
    /// The file offset just past the window.
    read_to: u64,
    pcm: Box<[i16]>,
    /// Decoded frames not yet handed out, and their channels.
    pending: (usize, usize),
    channels: usize,
    /// Decoded frames left to skip for LAME delay.
    skip_left: u64,
    /// Playable PCM frames handed out since start or seek target.
    emitted: u64,
}

const _: () = assert!(size_of::<Mp3>() <= 256);

/// Fresh decoder state, evaluated at compile time.
#[expect(clippy::large_const_arrays, reason = "all-zero const lowers to calloc and memset")]
const FRESH_DECODER: nanomp3::Decoder = nanomp3::Decoder::new();

/// Allocates a decoder off its caller's stack.
#[inline(never)]
fn new_decoder() -> Box<nanomp3::Decoder> {
    Box::new(FRESH_DECODER)
}

/// Resets `decoder` off its caller's stack.
#[inline(never)]
fn reset_decoder(decoder: &mut nanomp3::Decoder) {
    *decoder = FRESH_DECODER;
}

impl Mp3 {
    pub fn new() -> Mp3 {
        Mp3 {
            decoder: new_decoder(),
            file: None,
            layout: None,
            seek_table: None,
            buffer: vec![0; READ_BYTES].into_boxed_slice(),
            used: 0,
            filled: 0,
            read_to: 0,
            pcm: vec![0; MAX_SAMPLES_PER_FRAME].into_boxed_slice(),
            pending: (0, 0),
            channels: 1,
            skip_left: 0,
            emitted: 0,
        }
    }

    /// Starts reading at `at` with a fresh decoder.
    fn restart(&mut self, at: u64) {
        reset_decoder(&mut self.decoder);
        (self.used, self.filled, self.read_to, self.pending) = (0, 0, at, (0, 0));
    }

    /// Moves waiting bytes down, reads more; false at the end.
    fn refill(&mut self, end: u64) -> io::Result<bool> {
        let Some(file) = self.file.as_mut() else { return Ok(false) };
        self.buffer.copy_within(self.used..self.filled, 0);
        (self.filled, self.used) = (self.filled - self.used, 0);
        let room = usize::try_from(end.saturating_sub(self.read_to)).unwrap_or(usize::MAX);
        let space = (self.buffer.len() - self.filled).min(room);
        let read = read_some_at(file.as_mut(), self.read_to, &mut self.buffer[self.filled..self.filled + space])?;
        self.filled += read;
        self.read_to += read as u64;
        Ok(read > 0)
    }

    /// Bytes before a tag among `count`, else all.
    fn tag_within(&self, count: usize) -> usize {
        let bytes = &self.buffer[self.used..self.filled];
        let is_tag = |at: &usize| matches!(bytes[*at], b'A' | b'I') && tag_len(&bytes[*at..]) > 0;
        (0..count).find(is_tag).unwrap_or(count)
    }

    /// Steps over a tag between joined songs; its bytes read.
    fn pass_tag(&mut self) -> usize {
        let len = tag_len(&self.buffer[self.used..self.filled]);
        let held = len.min(self.filled - self.used);
        self.used += held;
        self.read_to += (len - held) as u64;
        held
    }

    /// Decodes the next frame into `pcm`; false at the end.
    #[optimize(speed)]
    fn decode_next(&mut self, end: u64, barren: &mut usize) -> io::Result<bool> {
        let mut bad = 0;
        loop {
            if self.filled - self.used < REFILL_BELOW {
                self.refill(end)?;
            }
            if self.used == self.filled {
                return Ok(false);
            }
            let passed = self.pass_tag();
            *barren += passed;
            if *barren > BARREN_BYTES_MAX {
                return Err(damaged());
            }
            if passed > 0 {
                continue;
            }
            let (consumed, result) = self.decoder.decode(&self.buffer[self.used..self.filled], &mut self.pcm);
            let is_lost = matches!(result, Err(DecodeError::NoFrame));
            let passed = if is_lost { self.tag_within(consumed) } else { consumed };
            self.used += passed;
            *barren += passed;
            match result {
                Ok(info) if info.samples_produced > 0 => {
                    *barren -= passed.min(FRAME_BYTES_MAX);
                    self.channels = usize::from(info.channels.num());
                    self.pending = (0, info.samples_produced);
                    return Ok(true);
                }
                Err(DecodeError::NoFrame) if self.read_to >= end || consumed == 0 => return Ok(false),
                Ok(_) | Err(DecodeError::ReservoirUnavailable(_) | DecodeError::NoFrame) => {}
                Err(DecodeError::UnsupportedLayer(_)) => return Err(unsupported()),
                Err(_) => {
                    bad += 1;
                    if bad > BAD_FRAMES_MAX {
                        return Err(damaged());
                    }
                }
            }
        }
    }
}

impl Default for Mp3 {
    fn default() -> Mp3 {
        Mp3::new()
    }
}

impl Decoder for Mp3 {
    fn open(&mut self, mut file: Box<dyn FileRead>) -> io::Result<Format> {
        self.close();
        let (layout, seek_table, _) = read_head(file.as_mut(), &mut self.buffer, true)?;
        self.restart(layout.first);
        self.skip_left = u64::from(layout.start_skip);
        self.emitted = 0;
        self.seek_table = seek_table;
        self.layout = Some(layout);
        self.file = Some(file);
        Ok(layout.format)
    }

    #[optimize(speed)]
    fn read(&mut self, out: &mut [Frame]) -> io::Result<usize> {
        let Some(layout) = self.layout else { return Ok(0) };
        let limit = layout.has_gapless.then_some(layout.format.frames.unwrap_or(0));
        let (mut given, mut barren) = (0, 0);
        while given < out.len() {
            if let Some(cap) = limit
                && self.emitted >= cap
            {
                break;
            }
            let (from, to) = self.pending;
            if from == to {
                if !self.decode_next(layout.end, &mut barren)? {
                    break;
                }
                continue;
            }
            if self.skip_left > 0 {
                let drop = ((to - from) as u64).min(self.skip_left) as usize;
                self.pending.0 += drop;
                self.skip_left -= drop as u64;
                continue;
            }
            let mut take = (to - from).min(out.len() - given);
            if let Some(cap) = limit {
                take = take.min(usize::try_from(cap - self.emitted).unwrap_or(usize::MAX));
            }
            for (i, frame) in out[given..given + take].iter_mut().enumerate() {
                let at = (from + i) * self.channels;
                let left = self.pcm[at];
                *frame = [left, if self.channels == 2 { self.pcm[at + 1] } else { left }];
            }
            self.pending.0 += take;
            self.emitted += take as u64;
            given += take;
        }
        Ok(given)
    }

    /// Seeks via Xing or VBRI TOC, else linear bytes.
    fn seek_within(&mut self, frame: u64, _: &mut u64) -> io::Result<u64> {
        let Some(layout) = self.layout else { return Ok(0) };
        let playable = layout.format.frames.unwrap_or(0);
        let target = frame.min(playable);
        if target == 0 {
            self.restart(layout.first);
            self.skip_left = u64::from(layout.start_skip);
            self.emitted = 0;
            return Ok(0);
        }
        if playable > 0 && target >= playable {
            self.restart(layout.end);
            self.skip_left = 0;
            self.emitted = playable;
            return Ok(playable);
        }
        let raw_target = target.saturating_add(u64::from(layout.start_skip));
        let linear = linear_offset(raw_target, layout.raw_frames, layout.first, layout.end);
        let at = match &self.seek_table {
            Some(table) => table.seek_offset(raw_target, layout.raw_frames, layout.first, layout.end),
            None => linear,
        };
        let at = if at == layout.first && raw_target > SKIP_FRAMES_MAX { linear } else { at };
        self.restart(at);
        self.skip_left = if at == layout.first { raw_target } else { 0 };
        self.emitted = target;
        Ok(target)
    }

    fn close(&mut self) {
        self.file = None;
        self.layout = None;
        self.seek_table = None;
        self.skip_left = 0;
        self.emitted = 0;
    }
}

#[cfg(test)]
mod tests;
