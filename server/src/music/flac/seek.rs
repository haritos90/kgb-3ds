//! FLAC frame header parsing and bisection seeking.

use std::io;

use claxon::input::ReadBytes;

use super::{FlacState, Layout};
use crate::bytes::u16_be;
use crate::music::decode::{BLOCK_BYTES_MAX, FileCursor};
use crate::music::{damaged, is_song_at_fault};

/// Maximum byte span decoded linearly rather than bisecting.
const LINEAR_SEEK_BYTES: u64 = 32 * 1024;
/// Maximum bytes scanned from a midpoint to find sync.
const SYNC_SCAN_MAX: u64 = 64 * 1024;
const SYNC_CHUNK_BYTES: usize = 4 * 1024;
pub(super) const FRAME_HEADER_MAX: usize = 16;
const SEEK_RESYNC_MAX: usize = 8;
/// A frame's bytes beside its samples, at most.
const FRAME_EXTRA_BYTES: usize = 64;

pub(super) fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

/// The checksum that ends a frame, one byte further.
fn crc16(crc: u16, byte: u8) -> u16 {
    let step = |crc: u16, _| if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
    (0..8).fold(crc ^ (u16::from(byte) << 8), step)
}

fn read_utf8_number(bytes: &[u8], at: &mut usize, max_bytes: usize) -> Option<u64> {
    let first = *bytes.get(*at)?;
    *at += 1;
    if first < 0x80 {
        return Some(u64::from(first));
    }
    let total = first.leading_ones() as usize;
    if total < 2 || total > max_bytes {
        return None;
    }
    let extra = total - 1;
    let mask = if total == 7 { 0x00 } else { 0x7F >> extra };
    let mut value = u64::from(first & mask);
    for _ in 0..extra {
        let byte = *bytes.get(*at)?;
        *at += 1;
        if byte & 0xC0 != 0x80 {
            return None;
        }
        value = (value << 6) | u64::from(byte & 0x3F);
    }
    Some(value)
}

fn header_rate(code: u8, bytes: &[u8], at: &mut usize, stream_rate: u32) -> Option<u32> {
    match code {
        0 => Some(stream_rate),
        1 => Some(88_200),
        2 => Some(176_400),
        3 => Some(192_000),
        4 => Some(8_000),
        5 => Some(16_000),
        6 => Some(22_050),
        7 => Some(24_000),
        8 => Some(32_000),
        9 => Some(44_100),
        10 => Some(48_000),
        11 => Some(96_000),
        12 => {
            let value = u32::from(*bytes.get(*at)?);
            *at += 1;
            Some(value * 1000)
        }
        13 => {
            let value = u32::from(u16_be(bytes, *at)?);
            *at += 2;
            Some(value)
        }
        14 => {
            let value = u32::from(u16_be(bytes, *at)?);
            *at += 2;
            Some(value * 10)
        }
        _ => None,
    }
}

/// Validates a FLAC frame header; returns `(start_sample, block_size)`.
pub(super) fn parse_frame_header(bytes: &[u8], layout: &Layout) -> Option<(u64, u32)> {
    if bytes.len() < 6 || bytes[0] != 0xFF || bytes[1] & 0xFE != 0xF8 {
        return None;
    }
    let is_variable = bytes[1] & 1 != 0;
    let bs_code = bytes[2] >> 4;
    let sr_code = bytes[2] & 0x0F;
    if bs_code == 0 || sr_code == 0x0F || bytes[3] & 1 != 0 {
        return None;
    }
    let channels = match bytes[3] >> 4 {
        code @ 0..=7 => code + 1,
        8..=10 => 2,
        _ => return None,
    };
    if channels != layout.format.channels {
        return None;
    }
    let bits = match (bytes[3] >> 1) & 0x07 {
        0 => layout.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => return None,
    };
    if bits != layout.bits {
        return None;
    }

    let mut at = 4;
    let number = read_utf8_number(bytes, &mut at, if is_variable { 7 } else { 6 })?;
    if !is_variable && number > 0x7FFF_FFFF {
        return None;
    }
    let block_size = match bs_code {
        1 => 192,
        2..=5 => 576u32 << (bs_code - 2),
        6 => {
            let raw = *bytes.get(at)?;
            at += 1;
            u32::from(raw) + 1
        }
        7 => {
            let raw = u16_be(bytes, at)?;
            at += 2;
            if raw == 0xFFFF {
                return None;
            }
            u32::from(raw) + 1
        }
        8..=15 => 256u32 << (bs_code - 8),
        _ => return None,
    };
    if block_size > u32::from(layout.max_block_size) {
        return None;
    }
    let rate = header_rate(sr_code, bytes, &mut at, layout.format.rate)?;
    if rate != layout.format.rate || crc8(&bytes[..at]) != *bytes.get(at)? {
        return None;
    }
    let start_sample = if is_variable { number } else { number.checked_mul(u64::from(layout.max_block_size))? };
    if layout.format.frames.is_some_and(|total| start_sample >= total) {
        return None;
    }
    Some((start_sample, block_size))
}

/// Scans `[from, limit)` for the first valid FLAC frame header.
pub(super) fn find_frame_header(
    cursor: &mut FileCursor,
    from: u64,
    limit: u64,
    layout: &Layout,
    scratch: &mut Vec<u8>,
) -> io::Result<Option<(u64, u64, u32)>> {
    let end = limit.min(cursor.size());
    if from >= end {
        return Ok(None);
    }
    if scratch.len() < SYNC_CHUNK_BYTES + FRAME_HEADER_MAX {
        scratch.resize(SYNC_CHUNK_BYTES + FRAME_HEADER_MAX, 0);
    }
    let mut pos = from;
    while pos < end {
        let want = usize::try_from(end - pos).unwrap_or(usize::MAX).min(scratch.len());
        cursor.seek_to(pos);
        let read = cursor.read_some(&mut scratch[..want])?;
        if read < 6 {
            return Ok(None);
        }
        let scan_end = if pos + read as u64 >= end { read - 5 } else { read.saturating_sub(FRAME_HEADER_MAX) };
        let mut i = 0;
        while i < scan_end {
            if scratch[i] == 0xFF
                && scratch[i + 1] & 0xFE == 0xF8
                && let Some((sample, block_size)) = parse_frame_header(&scratch[i..read], layout)
            {
                return Ok(Some((pos + i as u64, sample, block_size)));
            }
            i += 1;
        }
        if scan_end == 0 {
            return Ok(None);
        }
        pos += scan_end as u64;
    }
    Ok(None)
}

/// Bisects `[lo_byte, hi_byte)` toward `target` using frame sync headers.
fn bisect_frames(
    cursor: &mut FileCursor,
    layout: &Layout,
    target: u64,
    mut lo_byte: u64,
    mut hi_byte: u64,
) -> io::Result<u64> {
    if hi_byte.saturating_sub(lo_byte) <= LINEAR_SEEK_BYTES {
        return Ok(lo_byte);
    }
    let mut scratch = Vec::new();
    for _ in 0..16 {
        if hi_byte.saturating_sub(lo_byte) <= LINEAR_SEEK_BYTES {
            break;
        }
        let mid = lo_byte + (hi_byte - lo_byte) / 2;
        let scan_limit = (mid + SYNC_SCAN_MAX).min(hi_byte);
        let found = find_frame_header(cursor, mid, scan_limit, layout, &mut scratch)?;
        let Some((byte_off, sample, block_size)) = found else {
            hi_byte = mid;
            continue;
        };
        if sample <= target {
            if byte_off == lo_byte {
                break;
            }
            lo_byte = byte_off;
            if sample.saturating_add(u64::from(block_size)) > target {
                break;
            }
        } else {
            hi_byte = mid;
        }
    }
    Ok(lo_byte)
}

/// Frames decoded unheard on the way to a place.
const SKIP_FRAMES_MAX: u64 = 1 << 24;

impl FlacState {
    /// Whether an unbroken frame starts at `at`, by its checksum.
    pub(super) fn is_whole_frame(&mut self, at: u64) -> io::Result<bool> {
        let sample_bytes = usize::from(self.layout.bits / 8 + 1) * usize::from(self.layout.format.channels);
        let longest = usize::from(self.layout.max_block_size) * sample_bytes + FRAME_EXTRA_BYTES;
        self.cursor.seek_to(at);
        let mut crc = 0;
        for _ in 0..longest {
            let Some(byte) = self.cursor.read_u8_or_eof()? else { break };
            crc = crc16(crc, byte);
            let is_end =
                crc == 0 && (self.cursor.position() == self.cursor.size() || self.peek_frame_start()?.is_some());
            if is_end {
                return Ok(true);
            }
        }
        Ok(false)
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

    /// Decodes the first good block at `start_byte` or soon after.
    fn decode_first_after_seek(&mut self, start_byte: u64, samples: &mut Vec<i32>) -> io::Result<Option<u64>> {
        let mut pos = start_byte;
        let mut scratch = Vec::new();
        let mut cause = damaged();
        for _ in 0..SEEK_RESYNC_MAX {
            self.cursor.seek_to(pos);
            match self.decode_next(samples) {
                Ok(found) => return Ok(found),
                Err(err) if is_song_at_fault(&err) => cause = err,
                Err(err) => return Err(err),
            }
            let from = pos.saturating_add(1);
            let limit = from.saturating_add(SYNC_SCAN_MAX);
            let next = find_frame_header(&mut self.cursor, from, limit, &self.layout, &mut scratch)?;
            let Some((next_off, _, _)) = next else { break };
            pos = next_off;
        }
        Err(cause)
    }

    pub(super) fn seek_to(&mut self, frame: u64, samples: &mut Vec<i32>, left: &mut u64) -> io::Result<u64> {
        let (at, into, length) = (self.cursor.position(), self.cursor_in_block, self.block_len);
        let (block_at, current) = (self.block_at, self.current_frame);
        self.cursor.allow(*left);
        let sought = self.find_frame(frame, samples);
        *left = self.cursor.allowed();
        if sought.is_err() {
            self.cursor.allow(BLOCK_BYTES_MAX);
            self.clear_block();
            self.cursor.seek_to(if length > 0 { block_at } else { at });
            if length > 0 {
                self.decode_next(samples)?;
            }
            (self.cursor_in_block, self.current_frame) = (into, current);
        }
        sought
    }

    fn find_frame(&mut self, frame: u64, samples: &mut Vec<i32>) -> io::Result<u64> {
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
        let first = match self.decode_first_after_seek(start_byte, samples) {
            Ok(None) => {
                self.current_frame = self.layout.format.frames.unwrap_or(0);
                return Ok(self.current_frame);
            }
            Ok(found) => found.filter(|start| *start <= target || start_byte <= self.layout.first_frame),
            Err(err) if is_song_at_fault(&err) => None,
            Err(err) => return Err(err),
        };
        let mut block_start = if let Some(start) = first {
            start
        } else {
            let size = self.cursor.size();
            let fallback = bisect_frames(&mut self.cursor, &self.layout, target, self.layout.first_frame, size)?;
            self.decode_first_after_seek(fallback, samples)?.ok_or_else(damaged)?
        };

        let mut skipped = 0u64;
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
            skipped += self.block_len as u64;
            if skipped > SKIP_FRAMES_MAX {
                return Err(damaged());
            }
            let Some(next_start) = self.decode_next(samples)? else {
                self.current_frame = block_end;
                return Ok(block_end);
            };
            block_start = next_start;
        }
    }
}
