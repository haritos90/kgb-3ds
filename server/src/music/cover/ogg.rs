//! Streaming OGG/Vorbis embedded `METADATA_BLOCK_PICTURE` cover extraction.

use super::{COVER_BYTES_MAX, FLAC_FRONT_COVER, FRAME_OVERHEAD_MAX, URL_MIME, is_image_header};
use crate::bytes::{u32_be, u32_le};
use crate::music::ogg::{COMMENT_TOTAL_MAX, OggPacketStream};
use crate::music::read_some_at;
use crate::music::vorbis::CommentStream;
use crate::platform::FileRead;

const OGG_MAGIC: &[u8; 4] = b"OggS";
const OGG_HEAD_BYTES: usize = 27;
const OGG_COMMENTS_MAX: u32 = 4096;
const PICTURE_PREFIX: &[u8] = b"METADATA_BLOCK_PICTURE=";
/// Maximum decoded `METADATA_BLOCK_PICTURE` payload size.
const DECODED_MAX: usize = COVER_BYTES_MAX + FRAME_OVERHEAD_MAX;
/// Maximum Base64 value length accepted, allowing line-wrap whitespace.
const BASE64_MAX: u64 = (DECODED_MAX as u64).div_ceil(3) * 4 + 256 * 1024;

fn read_u32_le(stream: &mut OggPacketStream<'_>) -> Option<u32> {
    let mut raw = [0u8; 4];
    stream.read_exact(&mut raw).ok()?.then(|| u32::from_le_bytes(raw))
}

fn ogg_bos_end(file: &mut dyn FileRead) -> Option<(u32, u64)> {
    let mut head = [0u8; OGG_HEAD_BYTES];
    if read_some_at(file, 0, &mut head).ok()? != OGG_HEAD_BYTES || &head[..4] != OGG_MAGIC || head[5] & 0x02 == 0 {
        return None;
    }
    let serial = u32_le(&head, 14)?;
    let segs = usize::from(head[26]);
    let mut lacing = [0u8; 255];
    if read_some_at(file, OGG_HEAD_BYTES as u64, &mut lacing[..segs]).ok()? != segs {
        return None;
    }
    let body_len: usize = lacing[..segs].iter().map(|&seg| usize::from(seg)).sum();
    Some((serial, (OGG_HEAD_BYTES + segs + body_len) as u64))
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

enum Base64Stream {
    Decoded(Vec<u8>),
    Skipped,
    Eof,
}

/// Stream-decodes `val_len` Base64 bytes directly into a bounded buffer.
fn decode_base64_stream(stream: &mut OggPacketStream<'_>, val_len: u64, front_only: bool) -> Base64Stream {
    let est = usize::try_from(val_len.div_ceil(4).saturating_mul(3)).unwrap_or(DECODED_MAX).min(DECODED_MAX);
    let mut out = Vec::new();
    let skip_rest = |stream: &mut OggPacketStream<'_>, left: u64| match stream.skip(left) {
        Ok(true) => Base64Stream::Skipped,
        _ => Base64Stream::Eof,
    };
    let (mut head, mut head_len) = ([0u8; 4], 0usize);
    let (mut left, mut acc, mut bits, mut saw_pad) = (val_len, 0u32, 0u8, false);
    while left > 0 {
        let want = usize::try_from(left).unwrap_or(usize::MAX);
        let Ok(chunk) = stream.take_chunk(want) else { return Base64Stream::Eof };
        if chunk.is_empty() {
            return Base64Stream::Eof;
        }
        left -= chunk.len() as u64;
        for &byte in chunk {
            if byte.is_ascii_whitespace() {
                continue;
            }
            if byte == b'=' {
                saw_pad = true;
                continue;
            }
            if saw_pad {
                return skip_rest(stream, left);
            }
            let Some(val) = base64_value(byte) else {
                return skip_rest(stream, left);
            };
            acc = (acc << 6) | u32::from(val);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                let decoded = (acc >> bits) as u8;
                if head_len < 4 {
                    head[head_len] = decoded;
                    head_len += 1;
                    if head_len == 4 {
                        if front_only && u32::from_be_bytes(head) != FLAC_FRONT_COVER {
                            return skip_rest(stream, left);
                        }
                        if out.try_reserve_exact(est).is_err() {
                            return skip_rest(stream, left);
                        }
                        out.extend_from_slice(&head);
                    }
                } else {
                    if out.len() >= DECODED_MAX {
                        return skip_rest(stream, left);
                    }
                    out.push(decoded);
                }
            }
        }
    }
    if head_len < 4 || bits == 6 {
        return Base64Stream::Skipped;
    }
    Base64Stream::Decoded(out)
}

/// Parses a FLAC `PICTURE` payload in place.
fn parse_flac_picture_vec(mut raw: Vec<u8>) -> Option<(u32, Vec<u8>)> {
    let pic_type = u32_be(&raw, 0)?;
    let mime_len = usize::try_from(u32_be(&raw, 4)?).ok()?;
    let mime = raw.get(8..8usize.checked_add(mime_len)?)?;
    if mime == URL_MIME {
        return None;
    }
    let desc_len_at = 8 + mime_len;
    let desc_len = usize::try_from(u32_be(&raw, desc_len_at)?).ok()?;
    let data_len_at = desc_len_at.checked_add(4)?.checked_add(desc_len)?.checked_add(16)?;
    let data_len = usize::try_from(u32_be(&raw, data_len_at)?).ok()?;
    let data_at = data_len_at.checked_add(4)?;
    let data_end = data_at.checked_add(data_len)?;
    let image = raw.get(data_at..data_end)?;
    if image.is_empty() || image.len() > COVER_BYTES_MAX || !is_image_header(image) {
        return None;
    }
    raw.copy_within(data_at..data_end, 0);
    raw.truncate(data_len);
    Some((pic_type, raw))
}

/// Extracts bounded `METADATA_BLOCK_PICTURE` from an OGG Vorbis comment packet.
pub(super) fn extract_ogg(file: &mut dyn FileRead) -> Option<Vec<u8>> {
    let (serial, start_at) = ogg_bos_end(file)?;
    let mut stream = OggPacketStream::new(file, serial, start_at, false);
    let mut head = [0u8; 7];
    if !stream.read_exact(&mut head).ok()? || head[0] != 0x03 || &head[1..7] != b"vorbis" {
        return None;
    }
    let vendor_len = u64::from(read_u32_le(&mut stream)?);
    if vendor_len > COMMENT_TOTAL_MAX as u64 || !stream.skip(vendor_len).ok()? {
        return None;
    }
    let count = read_u32_le(&mut stream)?;
    let mut fallback: Option<Vec<u8>> = None;
    for _ in 0..count.min(OGG_COMMENTS_MAX) {
        let Some(len) = read_u32_le(&mut stream).map(u64::from) else { break };
        if len <= PICTURE_PREFIX.len() as u64 {
            if !matches!(stream.skip(len), Ok(true)) {
                break;
            }
            continue;
        }
        let mut prefix = [0u8; PICTURE_PREFIX.len()];
        if !matches!(stream.read_exact(&mut prefix), Ok(true)) {
            break;
        }
        let val_len = len - PICTURE_PREFIX.len() as u64;
        if !prefix.eq_ignore_ascii_case(PICTURE_PREFIX) || val_len > BASE64_MAX {
            if !matches!(stream.skip(val_len), Ok(true)) {
                break;
            }
            continue;
        }
        let raw = match decode_base64_stream(&mut stream, val_len, fallback.is_some()) {
            Base64Stream::Decoded(raw) => raw,
            Base64Stream::Skipped => continue,
            Base64Stream::Eof => break,
        };
        let Some((pic_type, bytes)) = parse_flac_picture_vec(raw) else { continue };
        if pic_type == FLAC_FRONT_COVER {
            return Some(bytes);
        }
        if fallback.is_none() {
            fallback = Some(bytes);
        }
    }
    fallback
}
