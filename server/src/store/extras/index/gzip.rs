//! Bounded RFC 1952 gzip decompression using `miniz_oxide`.

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};

use super::super::{ExtrasError, check_optional_sha256};
use crate::bytes::{u16_le, u32_le};

const GZIP_ID1: u8 = 0x1F;
const GZIP_ID2: u8 = 0x8B;
const GZIP_METHOD_DEFLATE: u8 = 8;
const GZIP_HEADER_MIN: usize = 10;
const GZIP_TRAILER_BYTES: usize = 8;
const FLG_FHCRC: u8 = 0x02;
const FLG_FEXTRA: u8 = 0x04;
const FLG_FNAME: u8 = 0x08;
const FLG_FCOMMENT: u8 = 0x10;
const FLG_RESERVED: u8 = 0xE0;
const SCRATCH_BYTES: usize = 2048;

/// Maximum concatenated RFC 1952 gzip members accepted in one stream.
pub const MAX_GZIP_MEMBERS: usize = 16;

/// Inflates a gzip stream within strict packed and raw limits.
#[optimize(size)]
pub fn decompress_gzip_bounded(packed: &[u8], max_packed: usize, max_raw: usize) -> Result<Vec<u8>, ExtrasError> {
    if packed.len() > max_packed {
        return Err(ExtrasError::TooLarge);
    }
    if packed.len() < GZIP_HEADER_MIN + GZIP_TRAILER_BYTES {
        return Err(ExtrasError::CorruptCompression);
    }
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut scratch = vec![0u8; SCRATCH_BYTES];
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut members = 0usize;
    while pos < packed.len() {
        if members >= MAX_GZIP_MEMBERS {
            return Err(ExtrasError::LimitExceeded);
        }
        if members > 0 {
            state.reset(DataFormat::Raw);
        }
        members += 1;
        let body_start = parse_gzip_header(packed, pos)?;
        let out_start = out.len();
        let consumed = inflate_member(&mut state, &packed[body_start..], &mut scratch, max_raw, &mut out)?;
        let trailer_at = body_start.checked_add(consumed).ok_or(ExtrasError::CorruptCompression)?;
        let trailer_end = trailer_at.checked_add(GZIP_TRAILER_BYTES).ok_or(ExtrasError::CorruptCompression)?;
        if trailer_end > packed.len() {
            return Err(ExtrasError::CorruptCompression);
        }
        let expected_crc = u32_le(packed, trailer_at).ok_or(ExtrasError::CorruptCompression)?;
        let expected_size = u32_le(packed, trailer_at + 4).ok_or(ExtrasError::CorruptCompression)?;
        let member = &out[out_start..];
        if crc32fast::hash(member) != expected_crc || (member.len() as u32) != expected_size {
            return Err(ExtrasError::CorruptCompression);
        }
        pos = trailer_end;
    }
    Ok(out)
}

/// Inflates, verifies optional SHA-256, and decodes UTF-8 gzip text.
#[optimize(size)]
#[inline(never)]
pub(crate) fn decompress_gzip_utf8(
    packed: &[u8],
    max_packed: usize,
    max_raw: usize,
    expected_raw_sha256: Option<&[u8; 32]>,
) -> Result<String, ExtrasError> {
    let raw = decompress_gzip_bounded(packed, max_packed, max_raw)?;
    check_optional_sha256(&raw, expected_raw_sha256)?;
    String::from_utf8(raw).map_err(|_| ExtrasError::InvalidUtf8)
}

/// Reserves capacity for `needed` bytes without exceeding `max_raw`.
pub(crate) fn grow_bounded(out: &mut Vec<u8>, needed: usize, max_raw: usize) -> Result<(), ExtrasError> {
    if needed > max_raw {
        return Err(ExtrasError::TooLarge);
    }
    if needed > out.capacity() {
        let target = out.capacity().saturating_mul(2).max(needed).min(max_raw);
        out.try_reserve_exact(target - out.len()).map_err(|_| ExtrasError::TooLarge)?;
    }
    Ok(())
}

/// Inflates one RFC 1950 zlib stream, rejecting trailing bytes.
#[optimize(size)]
pub(crate) fn decompress_zlib_bounded(
    packed: &[u8],
    max_packed: usize,
    max_raw: usize,
) -> Result<Vec<u8>, ExtrasError> {
    if packed.len() > max_packed {
        return Err(ExtrasError::TooLarge);
    }
    if packed.len() < 6 {
        return Err(ExtrasError::CorruptCompression);
    }
    let mut state = InflateState::new_boxed(DataFormat::Zlib);
    let mut scratch = vec![0u8; SCRATCH_BYTES];
    let mut out = Vec::new();
    let consumed = inflate_member(&mut state, packed, &mut scratch, max_raw, &mut out)?;
    if consumed != packed.len() {
        return Err(ExtrasError::CorruptCompression);
    }
    Ok(out)
}

#[optimize(size)]
fn parse_gzip_header(packed: &[u8], start: usize) -> Result<usize, ExtrasError> {
    let head = packed.get(start..start + GZIP_HEADER_MIN).ok_or(ExtrasError::CorruptCompression)?;
    let flags = head[3];
    if head[0] != GZIP_ID1 || head[1] != GZIP_ID2 || head[2] != GZIP_METHOD_DEFLATE || (flags & FLG_RESERVED) != 0 {
        return Err(ExtrasError::CorruptCompression);
    }
    let mut pos = start + GZIP_HEADER_MIN;
    if (flags & FLG_FEXTRA) != 0 {
        let extra_len = usize::from(u16_le(packed, pos).ok_or(ExtrasError::CorruptCompression)?);
        pos = pos.checked_add(2 + extra_len).ok_or(ExtrasError::CorruptCompression)?;
        if pos > packed.len() {
            return Err(ExtrasError::CorruptCompression);
        }
    }
    if (flags & FLG_FNAME) != 0 {
        pos = skip_cstr(packed, pos)?;
    }
    if (flags & FLG_FCOMMENT) != 0 {
        pos = skip_cstr(packed, pos)?;
    }
    if (flags & FLG_FHCRC) != 0 {
        let stored = u16_le(packed, pos).ok_or(ExtrasError::CorruptCompression)?;
        let actual = (crc32fast::hash(&packed[start..pos]) & 0xFFFF) as u16;
        if stored != actual {
            return Err(ExtrasError::CorruptCompression);
        }
        pos += 2;
    }
    if pos + GZIP_TRAILER_BYTES > packed.len() {
        return Err(ExtrasError::CorruptCompression);
    }
    Ok(pos)
}

fn skip_cstr(bytes: &[u8], start: usize) -> Result<usize, ExtrasError> {
    let rest = bytes.get(start..).ok_or(ExtrasError::CorruptCompression)?;
    let offset = rest.iter().position(|byte| *byte == 0).ok_or(ExtrasError::CorruptCompression)?;
    Ok(start + offset + 1)
}

#[optimize(size)]
#[inline(never)]
fn inflate_member(
    state: &mut InflateState,
    body: &[u8],
    scratch: &mut [u8],
    max_raw: usize,
    out: &mut Vec<u8>,
) -> Result<usize, ExtrasError> {
    let mut in_pos = 0usize;
    loop {
        let step = inflate(state, &body[in_pos..], scratch, MZFlush::None);
        in_pos += step.bytes_consumed;
        if step.bytes_written > 0 {
            let next_len = out.len().checked_add(step.bytes_written).ok_or(ExtrasError::TooLarge)?;
            grow_bounded(out, next_len, max_raw)?;
            out.extend_from_slice(&scratch[..step.bytes_written]);
        }
        match step.status {
            Ok(MZStatus::StreamEnd) => return Ok(in_pos),
            Ok(_) if step.bytes_consumed == 0 && step.bytes_written == 0 => {
                return Err(ExtrasError::CorruptCompression);
            }
            Ok(_) => {}
            Err(_) => return Err(ExtrasError::CorruptCompression),
        }
    }
}
