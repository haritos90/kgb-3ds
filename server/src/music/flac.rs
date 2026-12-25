//! FLAC files: 8, 16 or 24-bit PCM, mono or stereo.

mod seek;

use std::io;

use claxon::Error as FlacError;
use claxon::frame::FrameReader;
use seek::{FRAME_HEADER_MAX, bisect_frames, find_frame_header, parse_frame_header};

use super::decode::{CURSOR_BUF_BYTES, Decoder, FileCursor, RATES};
use super::tags::{self, Tags};
use super::vorbis;
use super::{Codec, Format, Frame, damaged, read_some_at, unsupported};
use crate::bytes::{u16_be, u32_be, u64_be};
use crate::card::read_exact_at;
use crate::platform::FileRead;

const FLAC_MAGIC: &[u8; 4] = b"fLaC";
const BLOCK_HEAD_BYTES: u64 = 4;
const STREAMINFO_BYTES: u32 = 34;
const SEEKPOINT_BYTES: usize = 18;
const METADATA_BLOCKS_MAX: usize = 128;
const SEEKPOINTS_MAX: usize = 2048;
const SEEKTABLE_CHUNK_BYTES: usize = 4 * 1024;
const SEEK_RESYNC_MAX: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct SeekPoint {
    sample: u64,
    offset: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Layout {
    first_frame: u64,
    max_block_size: u16,
    bits: u8,
    format: Format,
}

struct StreamInfo {
    max_block_size: u16,
    rate: u32,
    channels: u8,
    bits: u8,
    total_samples: u64,
}

fn parse_streaminfo(body: &[u8; STREAMINFO_BYTES as usize]) -> io::Result<StreamInfo> {
    let min_block_size = u16_be(body, 0).ok_or_else(damaged)?;
    let max_block_size = u16_be(body, 2).ok_or_else(damaged)?;
    if min_block_size < 16 || max_block_size < min_block_size {
        return Err(damaged());
    }
    let rate = (u32::from(body[10]) << 12) | (u32::from(body[11]) << 4) | (u32::from(body[12]) >> 4);
    if rate == 0 {
        return Err(damaged());
    }
    let channels = ((body[12] >> 1) & 0x07) + 1;
    let bits = (((body[12] & 1) << 4) | (body[13] >> 4)) + 1;
    let total_hi = u64::from(body[13] & 0x0F);
    let total_lo = u64::from(u32_be(body, 14).ok_or_else(damaged)?);
    let total_samples = (total_hi << 32) | total_lo;
    if !RATES.contains(&rate) || !(1..=2).contains(&channels) || ![8, 16, 24].contains(&bits) {
        return Err(unsupported());
    }
    Ok(StreamInfo { max_block_size, rate, channels, bits, total_samples })
}

fn read_seektable(file: &mut dyn FileRead, at: u64, length: u32) -> io::Result<Vec<SeekPoint>> {
    if length < SEEKPOINT_BYTES as u32 || !length.is_multiple_of(SEEKPOINT_BYTES as u32) {
        return Ok(Vec::new());
    }
    let total_entries = length as usize / SEEKPOINT_BYTES;
    let stride = total_entries.div_ceil(SEEKPOINTS_MAX).max(1);
    let mut points = Vec::with_capacity(total_entries.min(SEEKPOINTS_MAX));
    let chunk_cap = (SEEKTABLE_CHUNK_BYTES / SEEKPOINT_BYTES) * SEEKPOINT_BYTES;
    let mut buf = vec![0u8; chunk_cap.min(length as usize)];
    let mut offset = 0usize;
    let mut index = 0usize;
    while offset < length as usize {
        let want = (length as usize - offset).min(buf.len());
        read_exact_at(file, at + offset as u64, &mut buf[..want]).map_err(|_| damaged())?;
        for entry in buf[..want].as_chunks::<SEEKPOINT_BYTES>().0 {
            if index.is_multiple_of(stride)
                && let (Some(sample), Some(byte_off), Some(samples)) =
                    (u64_be(entry, 0), u64_be(entry, 8), u16_be(entry, 16))
                && sample != u64::MAX
                && samples > 0
            {
                points.push(SeekPoint { sample, offset: byte_off });
            }
            index += 1;
        }
        offset += want;
    }
    Ok(points)
}

fn read_leading_id3(file: &mut dyn FileRead, want_tags: bool) -> io::Result<(u64, Tags)> {
    let mut prefix = [0u8; 10];
    let read = read_some_at(file, 0, &mut prefix)?;
    let id3_len = tags::id3v2_len(&prefix[..read]) as u64;
    if id3_len == 0 || !want_tags {
        return Ok((id3_len, Tags::default()));
    }
    Ok((id3_len, tags::id3v2_from(file, 0, id3_len)))
}

fn filter_seektable(mut table: Vec<SeekPoint>, audio_bytes: u64) -> Vec<SeekPoint> {
    let mut prev: Option<SeekPoint> = None;
    table.retain(|point| {
        let ok = point.offset < audio_bytes
            && prev.is_none_or(|last| point.sample > last.sample && point.offset > last.offset);
        if ok {
            prev = Some(*point);
        }
        ok
    });
    table
}

fn read_head(
    file: &mut dyn FileRead,
    want_tags: bool,
    want_seektable: bool,
) -> io::Result<(Layout, Tags, Vec<SeekPoint>)> {
    let size = file.size();
    let (start, id3_tags) = read_leading_id3(file, want_tags)?;
    let mut magic = [0u8; 4];
    read_exact_at(file, start, &mut magic).map_err(|_| damaged())?;
    if &magic != FLAC_MAGIC {
        return Err(damaged());
    }

    let mut at = start + 4;
    let mut info: Option<StreamInfo> = None;
    let mut vorbis_tags = Tags::default();
    let mut seektable = Vec::new();
    let mut saw_last = false;

    for block_index in 0..METADATA_BLOCKS_MAX {
        let mut head = [0u8; 4];
        read_exact_at(file, at, &mut head).map_err(|_| damaged())?;
        let is_last = head[0] & 0x80 != 0;
        let kind = head[0] & 0x7F;
        let length = u32::from_be_bytes([0, head[1], head[2], head[3]]);
        if kind == 127 {
            return Err(damaged());
        }
        let body_at = at + BLOCK_HEAD_BYTES;
        let next = body_at.checked_add(u64::from(length)).filter(|end| *end <= size).ok_or_else(damaged)?;
        if block_index == 0 {
            if kind != 0 || length != STREAMINFO_BYTES {
                return Err(damaged());
            }
            let mut body = [0u8; STREAMINFO_BYTES as usize];
            read_exact_at(file, body_at, &mut body).map_err(|_| damaged())?;
            info = Some(parse_streaminfo(&body)?);
        } else {
            match kind {
                0 => return Err(damaged()),
                3 if want_seektable && seektable.is_empty() => {
                    seektable = read_seektable(file, body_at, length)?;
                }
                4 if want_tags => {
                    vorbis_tags = vorbis::parse_file(file, body_at, length)?;
                }
                _ => {}
            }
        }
        at = next;
        if is_last {
            saw_last = true;
            break;
        }
    }

    if !saw_last {
        return Err(damaged());
    }
    let info = info.ok_or_else(damaged)?;
    let first_frame = at;
    let mut sync = [0u8; 2];
    read_exact_at(file, first_frame, &mut sync).map_err(|_| damaged())?;
    if sync[0] != 0xFF || sync[1] & 0xFE != 0xF8 {
        return Err(damaged());
    }

    let audio_bytes = size.saturating_sub(first_frame);
    let seektable = filter_seektable(seektable, audio_bytes);
    let kbps = if info.total_samples > 0 {
        u32::try_from(u128::from(audio_bytes) * 8 * u128::from(info.rate) / u128::from(info.total_samples) / 1000)
            .unwrap_or(u32::MAX)
    } else {
        u32::try_from(u64::from(info.rate) * u64::from(info.channels) * u64::from(info.bits) / 1000).unwrap_or(u32::MAX)
    };
    let format = Format {
        codec: Codec::Flac,
        rate: info.rate,
        channels: info.channels,
        kbps,
        frames: (info.total_samples > 0).then_some(info.total_samples),
    };
    let layout = Layout { first_frame, max_block_size: info.max_block_size, bits: info.bits, format };
    Ok((layout, vorbis_tags.or(id3_tags), seektable))
}

pub fn probe(file: &mut dyn FileRead) -> io::Result<(Format, Tags)> {
    read_head(file, true, false).map(|(layout, tags, _)| (layout.format, tags))
}

#[optimize(speed)]
fn scale_sample(sample: i32, bits: u8) -> i16 {
    match bits {
        8 => (sample.clamp(-128, 127) as i16) << 8,
        24 => (sample >> 8).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
        _ => sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
    }
}

fn map_flac_error(error: FlacError) -> io::Error {
    match error {
        FlacError::IoError(err) if err.kind() != io::ErrorKind::UnexpectedEof => err,
        FlacError::Unsupported(_) => unsupported(),
        FlacError::IoError(_) | FlacError::FormatError(_) => damaged(),
    }
}

struct FlacState {
    cursor: FileCursor,
    layout: Layout,
    seektable: Vec<SeekPoint>,
    block_channels: usize,
    block_len: usize,
    cursor_in_block: usize,
    current_frame: u64,
}

impl FlacState {
    fn clear_block(&mut self) {
        self.block_len = 0;
        self.cursor_in_block = 0;
    }

    fn peek_frame_start(&mut self) -> io::Result<Option<u64>> {
        let saved = self.cursor.position();
        let mut head = [0u8; FRAME_HEADER_MAX];
        let got = self.cursor.read_some(&mut head)?;
        self.cursor.seek_to(saved);
        Ok(parse_frame_header(&head[..got], &self.layout).map(|(sample, _)| sample))
    }

    #[optimize(speed)]
    fn decode_next(&mut self, samples: &mut Vec<i32>) -> io::Result<Option<u64>> {
        let hinted = self.peek_frame_start()?;
        let taken = std::mem::take(samples);
        let mut reader = FrameReader::new(&mut self.cursor);
        match reader.read_next_or_eof(taken) {
            Ok(Some(block)) => {
                let channels = block.channels() as usize;
                let duration = block.duration() as usize;
                if channels != usize::from(self.layout.format.channels) || duration == 0 {
                    *samples = block.into_buffer();
                    return Err(damaged());
                }
                let start = hinted.unwrap_or_else(|| block.time());
                self.block_channels = channels;
                self.block_len = duration;
                self.cursor_in_block = 0;
                *samples = block.into_buffer();
                Ok(Some(start))
            }
            Ok(None) => {
                self.clear_block();
                Ok(None)
            }
            Err(error) => {
                self.clear_block();
                Err(map_flac_error(error))
            }
        }
    }

    fn locate_target(&mut self, target: u64) -> io::Result<u64> {
        let size = self.cursor.size();
        let mut lo_byte = self.layout.first_frame;
        let mut hi_byte = size;

        if !self.seektable.is_empty() {
            let pos = self.seektable.partition_point(|point| point.sample <= target);
            if pos > 0 {
                let before = self.seektable[pos - 1];
                lo_byte = self.layout.first_frame + before.offset;
                if before.sample == target {
                    return Ok(lo_byte);
                }
            }
            if let Some(after) = self.seektable.get(pos) {
                hi_byte = (self.layout.first_frame + after.offset).min(size);
            }
        }
        bisect_frames(&mut self.cursor, &self.layout, target, lo_byte, hi_byte)
    }

    fn decode_first_after_seek(&mut self, start_byte: u64, samples: &mut Vec<i32>) -> io::Result<Option<u64>> {
        let mut pos = start_byte;
        let mut scratch = Vec::new();
        let size = self.cursor.size();
        for _ in 0..SEEK_RESYNC_MAX {
            self.cursor.seek_to(pos);
            match self.decode_next(samples) {
                Ok(found) => return Ok(found),
                Err(err) if err.kind() == io::ErrorKind::InvalidData => {}
                Err(err) => return Err(err),
            }
            let next = find_frame_header(&mut self.cursor, pos.saturating_add(1), size, &self.layout, &mut scratch)?;
            let Some((next_off, _, _)) = next else { break };
            pos = next_off;
        }
        self.cursor.seek_to(self.layout.first_frame);
        self.decode_next(samples)
    }

    fn seek_to(&mut self, frame: u64, samples: &mut Vec<i32>) -> io::Result<u64> {
        let target = self.layout.format.frames.map_or(frame, |total| frame.min(total));
        self.clear_block();
        if target == 0 {
            self.cursor.seek_to(self.layout.first_frame);
            self.current_frame = 0;
            return Ok(0);
        }
        if self.layout.format.frames.is_some_and(|total| target >= total) {
            self.cursor.seek_to(self.cursor.size());
            self.current_frame = target;
            return Ok(target);
        }

        let start_byte = self.locate_target(target)?;
        let Some(mut block_start) = self.decode_first_after_seek(start_byte, samples)? else {
            self.current_frame = self.layout.format.frames.unwrap_or(0);
            return Ok(self.current_frame);
        };
        if target < block_start && start_byte > self.layout.first_frame {
            let size = self.cursor.size();
            let fallback = bisect_frames(&mut self.cursor, &self.layout, target, self.layout.first_frame, size)?;
            if let Some(found) = self.decode_first_after_seek(fallback, samples)? {
                block_start = found;
            }
        }

        loop {
            let block_end = block_start.saturating_add(self.block_len as u64);
            if target < block_start {
                self.cursor_in_block = 0;
                self.current_frame = block_start;
                return Ok(block_start);
            }
            if target < block_end {
                self.cursor_in_block = (target - block_start) as usize;
                self.current_frame = target;
                return Ok(target);
            }
            let Some(next_start) = self.decode_next(samples)? else {
                self.current_frame = block_end;
                return Ok(block_end);
            };
            block_start = next_start;
        }
    }
}

/// Allocates FLAC decoder state off its caller's stack.
#[inline(never)]
fn open_state(mut file: Box<dyn FileRead>, buf_pool: &mut Vec<u8>) -> io::Result<Box<FlacState>> {
    let (layout, _, seektable) = read_head(file.as_mut(), false, true)?;
    let mut cursor = FileCursor::with_buffer(file, std::mem::take(buf_pool));
    cursor.seek_to(layout.first_frame);
    Ok(Box::new(FlacState {
        cursor,
        layout,
        seektable,
        block_channels: usize::from(layout.format.channels),
        block_len: 0,
        cursor_in_block: 0,
        current_frame: 0,
    }))
}

/// Decodes FLAC files into stereo 16-bit PCM frames.
pub struct Flac {
    state: Option<Box<FlacState>>,
    buf_pool: Vec<u8>,
    samples: Vec<i32>,
}

const _: () = assert!(size_of::<Flac>() <= 256);

impl Flac {
    pub fn new() -> Flac {
        Flac { state: None, buf_pool: vec![0; CURSOR_BUF_BYTES], samples: Vec::new() }
    }

    fn reclaim_buffer(&mut self) {
        if let Some(state) = self.state.take() {
            self.buf_pool = state.cursor.into_buffer();
        }
    }
}

impl Default for Flac {
    fn default() -> Flac {
        Flac::new()
    }
}

impl Decoder for Flac {
    fn open(&mut self, file: Box<dyn FileRead>) -> io::Result<Format> {
        self.reclaim_buffer();
        let state = open_state(file, &mut self.buf_pool)?;
        let format = state.layout.format;
        self.state = Some(state);
        Ok(format)
    }

    #[optimize(speed)]
    fn read(&mut self, out: &mut [Frame]) -> io::Result<usize> {
        let Some(state) = self.state.as_mut() else { return Ok(0) };
        let bits = state.layout.bits;
        let mut given = 0;
        while given < out.len() {
            if state.cursor_in_block >= state.block_len {
                if state.decode_next(&mut self.samples)?.is_none() {
                    break;
                }
                continue;
            }
            let take = (state.block_len - state.cursor_in_block).min(out.len() - given);
            let from = state.cursor_in_block;
            let stride = state.block_len;
            if state.block_channels == 2 {
                let left = &self.samples[from..from + take];
                let right = &self.samples[stride + from..stride + from + take];
                for ((frame, &ch0), &ch1) in out[given..given + take].iter_mut().zip(left).zip(right) {
                    *frame = [scale_sample(ch0, bits), scale_sample(ch1, bits)];
                }
            } else {
                let mono = &self.samples[from..from + take];
                for (frame, &ch0) in out[given..given + take].iter_mut().zip(mono) {
                    let sample = scale_sample(ch0, bits);
                    *frame = [sample, sample];
                }
            }
            state.cursor_in_block += take;
            state.current_frame += take as u64;
            given += take;
        }
        Ok(given)
    }

    fn seek(&mut self, frame: u64) -> io::Result<u64> {
        let Some(state) = self.state.as_mut() else { return Ok(0) };
        state.seek_to(frame, &mut self.samples)
    }

    fn close(&mut self) {
        self.reclaim_buffer();
    }
}

#[cfg(test)]
mod tests;
