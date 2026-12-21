//! Bounded FLAC `METADATA_BLOCK_PICTURE` cover extraction.

use super::{COVER_BYTES_MAX, FLAC_FRONT_COVER, ID3_HEADER, URL_MIME, is_image_header, try_buf};
use crate::music::{read_some_at, tags};
use crate::platform::FileRead;

const FLAC_MAGIC: &[u8; 4] = b"fLaC";
const FLAC_BLOCKS_MAX: usize = 128;
const FLAC_META_FIELD_MAX: usize = 1024;

/// Extracts bounded `METADATA_BLOCK_PICTURE` artwork from a FLAC file.
pub(super) fn extract_flac(file: &mut dyn FileRead) -> Option<Vec<u8>> {
    let size = file.size();
    let mut prefix = [0u8; ID3_HEADER];
    let got = read_some_at(file, 0, &mut prefix).ok()?;
    let start = tags::id3v2_len(&prefix[..got]) as u64;
    let mut magic = [0u8; 4];
    if read_some_at(file, start, &mut magic).ok()? < 4 || &magic != FLAC_MAGIC {
        return None;
    }
    let mut at = start + 4;
    let mut fallback: Option<Vec<u8>> = None;
    for _ in 0..FLAC_BLOCKS_MAX {
        let mut head = [0u8; 4];
        if read_some_at(file, at, &mut head).ok()? < 4 {
            break;
        }
        let is_last = head[0] & 0x80 != 0;
        let kind = head[0] & 0x7F;
        let length = u32::from_be_bytes([0, head[1], head[2], head[3]]);
        let body_at = at + 4;
        let Some(next) = body_at.checked_add(u64::from(length)).filter(|&end| end <= size) else { break };
        if kind == 6
            && let Some((pic_type, bytes)) = read_flac_picture(file, body_at, next)
        {
            if pic_type == FLAC_FRONT_COVER {
                return Some(bytes);
            }
            if fallback.is_none() {
                fallback = Some(bytes);
            }
        }
        at = next;
        if is_last {
            break;
        }
    }
    fallback
}

/// Reads a single FLAC `PICTURE` block directly from `file`.
fn read_flac_picture(file: &mut dyn FileRead, at: u64, end: u64) -> Option<(u32, Vec<u8>)> {
    let read_u32 = |file: &mut dyn FileRead, pos: u64| -> Option<u32> {
        if pos.checked_add(4)? > end {
            return None;
        }
        let mut raw = [0u8; 4];
        (read_some_at(file, pos, &mut raw).ok()? == 4).then(|| u32::from_be_bytes(raw))
    };
    let pic_type = read_u32(file, at)?;
    let mime_len = usize::try_from(read_u32(file, at + 4)?).ok()?;
    if mime_len > FLAC_META_FIELD_MAX {
        return None;
    }
    let mime_at = at + 8;
    let desc_len_at = mime_at.checked_add(mime_len as u64)?;
    if desc_len_at > end {
        return None;
    }
    if mime_len == URL_MIME.len() {
        let mut mime = [0u8; 3];
        if read_some_at(file, mime_at, &mut mime).ok()? == 3 && mime == URL_MIME {
            return None;
        }
    }
    let desc_len = u64::from(read_u32(file, desc_len_at)?);
    let data_len_at = desc_len_at.checked_add(4)?.checked_add(desc_len)?.checked_add(16)?;
    let data_len = usize::try_from(read_u32(file, data_len_at)?).ok()?;
    let data_at = data_len_at.checked_add(4)?;
    if data_len == 0 || data_len > COVER_BYTES_MAX || data_at.checked_add(data_len as u64)? > end {
        return None;
    }
    let mut bytes = try_buf(data_len)?;
    if read_some_at(file, data_at, &mut bytes).ok()? != data_len || !is_image_header(&bytes) {
        return None;
    }
    Some((pic_type, bytes))
}
