//! Bounded ID3v2 picture frame extraction.

use super::{
    COVER_BYTES_MAX, FRAME_OVERHEAD_MAX, FRAMES_MAX, FRONT_COVER, ID3_HEADER, URL_MIME, is_image_header, try_buf,
};
use crate::bytes::u32_be;
use crate::music::{read_some_at, tags};
use crate::platform::FileRead;

const ID3V2_STACK_MAX: usize = 4;
const UNSYNC_MAX_BYTES: usize = COVER_BYTES_MAX + 64 * 1024;

fn syncsafe(bytes: &[u8]) -> Option<u32> {
    bytes.iter().try_fold(0u32, |sum, byte| (byte & 0x80 == 0).then_some((sum << 7) | u32::from(*byte)))
}

fn resync(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(bytes.len()).ok()?;
    let mut after_ff = false;
    for &byte in bytes {
        if !(after_ff && byte == 0) {
            out.push(byte);
        }
        after_ff = byte == 0xFF;
    }
    Some(out)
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

/// Scans leading ID3v2 tags for picture frames.
pub(super) fn extract_id3v2(file: &mut dyn FileRead) -> Option<Vec<u8>> {
    let size = file.size();
    let mut tag_at = 0u64;
    let mut fallback: Option<Vec<u8>> = None;
    for _ in 0..ID3V2_STACK_MAX {
        if tag_at >= size {
            break;
        }
        let mut head = [0u8; ID3_HEADER];
        let got = read_some_at(file, tag_at, &mut head).unwrap_or(0);
        let len = tags::id3v2_len(&head[..got]) as u64;
        if len == 0 {
            break;
        }
        if let Some((pic_type, bytes)) = parse_id3_tag(file, tag_at, &head, size) {
            if pic_type == FRONT_COVER {
                return Some(bytes);
            }
            if fallback.is_none() {
                fallback = Some(bytes);
            }
        }
        tag_at = tag_at.saturating_add(len);
    }
    fallback
}

fn parse_id3_tag(file: &mut dyn FileRead, at: u64, head: &[u8; ID3_HEADER], limit: u64) -> Option<(u8, Vec<u8>)> {
    let (version, flags) = (head[3], head[5]);
    if version == 2 && flags & 0x40 != 0 {
        return None;
    }
    let body_len = u64::from(syncsafe(&head[6..10])?);
    let body_start = at.saturating_add(ID3_HEADER as u64);
    let body_end = body_start.saturating_add(body_len).min(limit);
    if flags & 0x80 != 0 && version < 4 {
        let take = usize::try_from(body_end.saturating_sub(body_start)).ok()?;
        if take > UNSYNC_MAX_BYTES {
            return None;
        }
        let mut raw = try_buf(take)?;
        let read = read_some_at(file, body_start, &mut raw).ok()?;
        let whole = resync(&raw[..read])?;
        return parse_id3_frames(&mut Input::Slice(&whole), 0, whole.len() as u64, version, flags & !0x80);
    }
    parse_id3_frames(&mut Input::File { file, limit }, body_start, body_end, version, flags)
}

fn is_frame_id(id: &[u8]) -> bool {
    id.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Frame,
    End,
    Padding,
    Invalid,
}

fn classify_boundary(input: &mut Input<'_>, at: u64, body_end: u64) -> Boundary {
    if at > body_end {
        return Boundary::Invalid;
    }
    if at == body_end {
        return Boundary::End;
    }
    let mut peek = [0u8; 4];
    let left = usize::try_from(body_end - at).unwrap_or(4).min(4);
    if input.read_at(at, &mut peek[..left]) < left {
        return Boundary::Invalid;
    }
    if left == 4 && body_end - at >= 10 && is_frame_id(&peek) {
        Boundary::Frame
    } else if peek[..left].iter().all(|&byte| byte == 0) {
        Boundary::Padding
    } else {
        Boundary::Invalid
    }
}

fn v24_frame_size(input: &mut Input<'_>, start: u64, raw: &[u8], body_end: u64) -> Option<u64> {
    let be = u64::from(u32_be(raw, 0)?);
    let Some(ss) = syncsafe(raw).map(u64::from) else { return Some(be) };
    if ss == be {
        return Some(ss);
    }
    let ss_kind = start.checked_add(ss).map_or(Boundary::Invalid, |next| classify_boundary(input, next, body_end));
    if matches!(ss_kind, Boundary::Frame | Boundary::End) {
        return Some(ss);
    }
    let be_kind = start.checked_add(be).map_or(Boundary::Invalid, |next| classify_boundary(input, next, body_end));
    let prefer_be = match ss_kind {
        Boundary::Padding => be_kind == Boundary::Frame,
        Boundary::Invalid => be_kind != Boundary::Invalid,
        Boundary::Frame | Boundary::End => false,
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

fn decode_frame_payload(raw: &[u8], version: u8, tag_flags: u8, frame_flags: u16) -> Option<Vec<u8>> {
    match version {
        3 => {
            let slice = if frame_flags & 0x0020 != 0 { raw.get(1..)? } else { raw };
            let mut out = try_buf(slice.len())?;
            out.copy_from_slice(slice);
            Some(out)
        }
        4 => {
            let resynced;
            let mut slice = if tag_flags & 0x80 != 0 || frame_flags & 0x0002 != 0 {
                resynced = resync(raw)?;
                resynced.as_slice()
            } else {
                raw
            };
            if frame_flags & 0x0040 != 0 {
                slice = slice.get(1..)?;
            }
            if frame_flags & 0x0001 != 0 {
                slice = slice.get(4..)?;
            }
            let mut out = try_buf(slice.len())?;
            out.copy_from_slice(slice);
            Some(out)
        }
        _ => {
            let mut out = try_buf(raw.len())?;
            out.copy_from_slice(raw);
            Some(out)
        }
    }
}

fn parse_id3_frames(
    input: &mut Input<'_>,
    body_start: u64,
    body_end: u64,
    version: u8,
    tag_flags: u8,
) -> Option<(u8, Vec<u8>)> {
    let mut cursor = body_start;
    if tag_flags & 0x40 != 0 && version > 2 {
        cursor = cursor.saturating_add(extended_header_len(input, cursor, body_end, version)?);
    }
    let (id_bytes, head_len) = if version == 2 { (3usize, 6usize) } else { (4usize, 10usize) };
    let hidden = if version == 3 { 0x00C0 } else { 0x000C };
    let max_frame = (COVER_BYTES_MAX + FRAME_OVERHEAD_MAX) as u64;
    let mut fallback: Option<(u8, Vec<u8>)> = None;

    for _ in 0..FRAMES_MAX {
        if cursor.saturating_add(head_len as u64) > body_end {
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
        let Some(size) = frame_size_of(input, &head, start, body_end, version) else { break };
        let Some(next) = start.checked_add(size).filter(|&end| end <= body_end) else { break };
        let frame_flags = if version == 2 { 0 } else { u16::from_be_bytes([head[8], head[9]]) };
        let is_pic = if version == 2 { id == b"PIC" } else { id == b"APIC" };
        if is_pic
            && frame_flags & hidden == 0
            && size > 0
            && size <= max_frame
            && let Some(mut raw) = try_buf(size as usize)
        {
            let read = input.read_at(start, &mut raw);
            let parsed = decode_frame_payload(&raw[..read], version, tag_flags, frame_flags)
                .and_then(|payload| parse_picture_frame(&payload, version == 2));
            if let Some((pic_type, bytes)) = parsed {
                if pic_type == FRONT_COVER {
                    return Some((pic_type, bytes));
                }
                if fallback.is_none() {
                    fallback = Some((pic_type, bytes));
                }
            }
        }
        cursor = next;
    }
    fallback
}

/// Finds the byte after a NUL-terminated text description.
fn description_end(data: &[u8], encoding: u8) -> Option<usize> {
    match encoding {
        0 | 3 => data.iter().position(|&byte| byte == 0).map(|pos| pos + 1),
        1 | 2 => data.as_chunks::<2>().0.iter().position(|pair| *pair == [0, 0]).map(|pair_idx| pair_idx * 2 + 2),
        _ => None,
    }
}

/// Parses an ID3v2 `APIC` or v2.2 `PIC` payload.
fn parse_picture_frame(payload: &[u8], is_v22: bool) -> Option<(u8, Vec<u8>)> {
    let &encoding = payload.first()?;
    let (pic_type, rest) = if is_v22 {
        let format = payload.get(1..4)?;
        if format == URL_MIME {
            return None;
        }
        (*payload.get(4)?, payload.get(5..)?)
    } else {
        let after_enc = payload.get(1..)?;
        let nul = after_enc.iter().position(|&byte| byte == 0)?;
        if &after_enc[..nul] == URL_MIME {
            return None;
        }
        (*after_enc.get(nul + 1)?, after_enc.get(nul + 2..)?)
    };
    let data_start = description_end(rest, encoding)?;
    let image = rest.get(data_start..)?;
    if image.is_empty() || image.len() > COVER_BYTES_MAX || !is_image_header(image) {
        return None;
    }
    let mut out = try_buf(image.len())?;
    out.copy_from_slice(image);
    Some((pic_type, out))
}
