//! Compact 2D CBMD banner builder for self-contained game wrappers.

mod cgfx;

use std::io;

use super::smdh;
use crate::bytes::u32_le;
use crate::failure::Failure;

pub const WIDTH: usize = 128;
pub const HEIGHT: usize = 64;
pub const RGB8_BYTES: usize = WIDTH * HEIGHT * 3;
/// Maximum banner size within the on-console RAM budget.
pub const MAX_BANNER_BYTES: usize = 80 * 1024;

const TILE: usize = 8;
const CBMD_MAGIC: &[u8; 4] = b"CBMD";
const CBMD_HEADER_BYTES: usize = 0x88;
const CBMD_COMMON_AT: usize = 0x08;
const CBMD_CWAV_AT: usize = 0x84;
const CBMD_SOUND_ALIGN: usize = 16;

const LZ11_MAGIC: u8 = 0x11;
const LZ11_WINDOW: usize = 0x1000;
const LZ11_MAX_LEN: usize = 0x10110;
const LZ11_HASH_BUCKETS: usize = 1024;

const CWAV_MAGIC: &[u8; 4] = b"CWAV";
const CWAV_VERSION: u32 = 0x0201_0000;
const CWAV_HEADER_BYTES: usize = 0x40;
const CWAV_INFO_BYTES: usize = 0x60;
const CWAV_DATA_BYTES: usize = 0x40;
const CWAV_TOTAL_BYTES: usize = CWAV_HEADER_BYTES + CWAV_INFO_BYTES + CWAV_DATA_BYTES;
const CWAV_SAMPLE_RATE: u32 = 8000;
const CWAV_SILENCE_FRAMES: u32 = 32;

fn put_u32(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// Converts row-major RGB8 pixels into Morton-tiled BGR8 texels.
#[optimize(size)]
fn tile_rgb8_bgr(rgb: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; RGB8_BYTES];
    let mut dst = 0;
    for tile_y in (0..HEIGHT).step_by(TILE) {
        for tile_x in (0..WIDTH).step_by(TILE) {
            for morton in 0..TILE * TILE {
                let x = (morton & 1) | ((morton >> 1) & 2) | ((morton >> 2) & 4);
                let y = ((morton >> 1) & 1) | ((morton >> 2) & 2) | ((morton >> 3) & 4);
                let src = ((tile_y + y) * WIDTH + (tile_x + x)) * 3;
                out[dst] = rgb[src + 2];
                out[dst + 1] = rgb[src + 1];
                out[dst + 2] = rgb[src];
                dst += 3;
            }
        }
    }
    out
}

fn hash3(input: &[u8], at: usize) -> usize {
    let key = (usize::from(input[at]) << 16) ^ (usize::from(input[at + 1]) << 8) ^ usize::from(input[at + 2]);
    (key.wrapping_mul(2_654_435_761) >> 22) & (LZ11_HASH_BUCKETS - 1)
}

fn match_len(input: &[u8], prev: usize, pos: usize) -> usize {
    let limit = (input.len() - pos).min(LZ11_MAX_LEN);
    let mut matched = 0;
    while matched < limit && input[prev + matched] == input[pos + matched] {
        matched += 1;
    }
    matched
}

/// Compresses `input` into 3DS LZ11 format using linear-time hashing.
#[inline(never)]
#[optimize(size)]
fn compress_lz11(input: &[u8]) -> Vec<u8> {
    let size = input.len();
    let mut out = Vec::with_capacity(size / 2 + 64);
    out.extend_from_slice(&[LZ11_MAGIC, (size & 0xFF) as u8, ((size >> 8) & 0xFF) as u8, ((size >> 16) & 0xFF) as u8]);

    let mut head = vec![u32::MAX; LZ11_HASH_BUCKETS];
    let mut pos = 0usize;
    while pos < size {
        let flag_at = out.len();
        out.push(0);
        for bit in (0..8).rev() {
            if pos >= size {
                break;
            }
            let (mut best_len, mut best_disp) = (0usize, 0usize);
            if pos + 3 <= size {
                // Check repeating 1-byte runs first, then hashed match.
                if pos > 0 && input[pos - 1] == input[pos] {
                    best_len = match_len(input, pos - 1, pos);
                    best_disp = 1;
                }
                let slot = hash3(input, pos);
                let prev = head[slot];
                head[slot] = pos as u32;
                if prev != u32::MAX {
                    let prev = prev as usize;
                    let disp = pos - prev;
                    if disp <= LZ11_WINDOW && disp > 0 {
                        let cand = match_len(input, prev, pos);
                        if cand > best_len {
                            best_len = cand;
                            best_disp = disp;
                        }
                    }
                }
            }
            if best_len >= 3 {
                out[flag_at] |= 1 << bit;
                let back = best_disp - 1;
                if best_len > 0x110 {
                    let enc = best_len - 0x111;
                    out.push(0x10 | ((enc >> 12) & 0x0F) as u8);
                    out.push(((enc >> 4) & 0xFF) as u8);
                    out.push((((enc & 0x0F) << 4) | ((back >> 8) & 0x0F)) as u8);
                    out.push((back & 0xFF) as u8);
                } else if best_len > 0x10 {
                    let enc = best_len - 0x11;
                    out.push(((enc >> 4) & 0x0F) as u8);
                    out.push((((enc & 0x0F) << 4) | ((back >> 8) & 0x0F)) as u8);
                    out.push((back & 0xFF) as u8);
                } else {
                    let enc = best_len - 1;
                    out.push((((enc & 0x0F) << 4) | ((back >> 8) & 0x0F)) as u8);
                    out.push((back & 0xFF) as u8);
                }
                let advance = best_len.min(16);
                for skip in 1..advance {
                    if pos + skip + 3 <= size {
                        let slot = hash3(input, pos + skip);
                        head[slot] = (pos + skip) as u32;
                    }
                }
                pos += best_len;
            } else {
                out.push(input[pos]);
                pos += 1;
            }
        }
    }
    let pad = (4 - (out.len() % 4)) % 4;
    out.resize(out.len() + pad, 0);
    out
}

/// Decompresses a 3DS LZ11 stream, bounded to `max_out` bytes.
fn decompress_lz11(data: &[u8], max_out: usize) -> io::Result<Vec<u8>> {
    let bad = || Failure::InvalidData.invalid();
    if data.len() < 4 || data[0] != LZ11_MAGIC {
        return Err(bad());
    }
    let expected = usize::from(data[1]) | (usize::from(data[2]) << 8) | (usize::from(data[3]) << 16);
    if expected > max_out {
        return Err(bad());
    }
    let mut out = Vec::with_capacity(expected);
    let mut at = 4usize;
    while out.len() < expected {
        let flags = *data.get(at).ok_or_else(bad)?;
        at += 1;
        for bit in (0..8).rev() {
            if out.len() >= expected {
                break;
            }
            if (flags >> bit) & 1 == 0 {
                out.push(*data.get(at).ok_or_else(bad)?);
                at += 1;
                continue;
            }
            let first = *data.get(at).ok_or_else(bad)?;
            let kind = first >> 4;
            let (length, back) = match kind {
                0 => {
                    let second = *data.get(at + 1).ok_or_else(bad)?;
                    let third = *data.get(at + 2).ok_or_else(bad)?;
                    at += 3;
                    let length = (((usize::from(first) & 0x0F) << 4) | (usize::from(second) >> 4)) + 0x11;
                    let back = (((usize::from(second) & 0x0F) << 8) | usize::from(third)) + 1;
                    (length, back)
                }
                1 => {
                    let second = *data.get(at + 1).ok_or_else(bad)?;
                    let third = *data.get(at + 2).ok_or_else(bad)?;
                    let fourth = *data.get(at + 3).ok_or_else(bad)?;
                    at += 4;
                    let length =
                        (((usize::from(first) & 0x0F) << 12) | (usize::from(second) << 4) | (usize::from(third) >> 4))
                            + 0x111;
                    let back = (((usize::from(third) & 0x0F) << 8) | usize::from(fourth)) + 1;
                    (length, back)
                }
                _ => {
                    let second = *data.get(at + 1).ok_or_else(bad)?;
                    at += 2;
                    let length = usize::from(kind) + 1;
                    let back = (((usize::from(first) & 0x0F) << 8) | usize::from(second)) + 1;
                    (length, back)
                }
            };
            if back > out.len() || out.len() + length > expected {
                return Err(bad());
            }
            for _ in 0..length {
                let byte = out[out.len() - back];
                out.push(byte);
            }
        }
    }
    Ok(out)
}

const fn put_u16_const(buf: &mut [u8], at: usize, value: u16) {
    let bytes = value.to_le_bytes();
    buf[at] = bytes[0];
    buf[at + 1] = bytes[1];
}

const fn put_u32_const(buf: &mut [u8], at: usize, value: u32) {
    let bytes = value.to_le_bytes();
    buf[at] = bytes[0];
    buf[at + 1] = bytes[1];
    buf[at + 2] = bytes[2];
    buf[at + 3] = bytes[3];
}

const fn put_bytes_const(buf: &mut [u8], at: usize, src: &[u8]) {
    let mut i = 0;
    while i < src.len() {
        buf[at + i] = src[i];
        i += 1;
    }
}

/// Prebuilt 224-byte silent mono PCM8 BCWAV audio block.
const SILENT_CWAV: [u8; CWAV_TOTAL_BYTES] = {
    let mut out = [0u8; CWAV_TOTAL_BYTES];
    put_bytes_const(&mut out, 0, CWAV_MAGIC);
    put_u16_const(&mut out, 0x04, 0xFEFF);
    put_u16_const(&mut out, 0x06, CWAV_HEADER_BYTES as u16);
    put_u32_const(&mut out, 0x08, CWAV_VERSION);
    put_u32_const(&mut out, 0x0C, CWAV_TOTAL_BYTES as u32);
    put_u16_const(&mut out, 0x10, 2);
    // INFO and DATA sized references.
    put_u16_const(&mut out, 0x14, 0x7000);
    put_u32_const(&mut out, 0x18, CWAV_HEADER_BYTES as u32);
    put_u32_const(&mut out, 0x1C, CWAV_INFO_BYTES as u32);
    put_u16_const(&mut out, 0x20, 0x7001);
    put_u32_const(&mut out, 0x24, (CWAV_HEADER_BYTES + CWAV_INFO_BYTES) as u32);
    put_u32_const(&mut out, 0x28, CWAV_DATA_BYTES as u32);

    // INFO block (PCM8, non-looping, 1 channel).
    let info = CWAV_HEADER_BYTES;
    put_bytes_const(&mut out, info, b"INFO");
    put_u32_const(&mut out, info + 0x04, CWAV_INFO_BYTES as u32);
    put_u32_const(&mut out, info + 0x0C, CWAV_SAMPLE_RATE);
    put_u32_const(&mut out, info + 0x14, CWAV_SILENCE_FRAMES);
    put_u32_const(&mut out, info + 0x1C, 1);
    put_u16_const(&mut out, info + 0x20, 0x7100);
    put_u32_const(&mut out, info + 0x24, 12);
    put_u16_const(&mut out, info + 0x28, 0x1F00);
    put_u32_const(&mut out, info + 0x2C, 0x18);
    put_u32_const(&mut out, info + 0x34, u32::MAX);

    // DATA block (32 zero silence bytes after 24-byte pad).
    let data = CWAV_HEADER_BYTES + CWAV_INFO_BYTES;
    put_bytes_const(&mut out, data, b"DATA");
    put_u32_const(&mut out, data + 0x04, CWAV_DATA_BYTES as u32);
    out
};

/// Builds a CBMD banner from a 128x64 RGB8 pixel buffer.
#[optimize(size)]
pub fn build_rgb8(rgb: &[u8]) -> io::Result<Vec<u8>> {
    if rgb.len() != RGB8_BYTES {
        return Err(Failure::InvalidData.invalid());
    }
    let texels = tile_rgb8_bgr(rgb);
    let model = cgfx::build_card_model(WIDTH as u32, HEIGHT as u32, &texels);
    let packed = compress_lz11(&model);
    let cwav_at = (CBMD_HEADER_BYTES + packed.len()).div_ceil(CBMD_SOUND_ALIGN) * CBMD_SOUND_ALIGN;
    let total = cwav_at + CWAV_TOTAL_BYTES;
    if total > MAX_BANNER_BYTES {
        return Err(Failure::InvalidData.invalid());
    }
    let mut out = vec![0u8; total];
    out[0..4].copy_from_slice(CBMD_MAGIC);
    put_u32(&mut out, CBMD_COMMON_AT, CBMD_HEADER_BYTES as u32);
    put_u32(&mut out, CBMD_CWAV_AT, cwav_at as u32);
    out[CBMD_HEADER_BYTES..CBMD_HEADER_BYTES + packed.len()].copy_from_slice(&packed);
    out[cwav_at..cwav_at + CWAV_TOTAL_BYTES].copy_from_slice(&SILENT_CWAV);
    Ok(out)
}

fn expand_rgb565(pixel: u16) -> [u8; 3] {
    let red = ((pixel >> 11) & 0x1F) as u8;
    let green = ((pixel >> 5) & 0x3F) as u8;
    let blue = (pixel & 0x1F) as u8;
    [(red << 3) | (red >> 2), (green << 2) | (green >> 4), (blue << 3) | (blue >> 2)]
}

/// Builds a CBMD banner centering `icon` on `backdrop`.
#[optimize(size)]
pub fn from_icon(icon: &[u16; smdh::LARGE_PIXELS], backdrop: [u8; 3]) -> Vec<u8> {
    let mut rgb = vec![0u8; RGB8_BYTES];
    let border = backdrop.map(|channel| channel / 2);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let is_rim = !(3..WIDTH - 3).contains(&x) || !(3..HEIGHT - 3).contains(&y);
            let colour = if is_rim { border } else { backdrop };
            let dst = (y * WIDTH + x) * 3;
            rgb[dst..dst + 3].copy_from_slice(&colour);
        }
    }
    let left = (WIDTH - smdh::LARGE_SIDE) / 2;
    let top = (HEIGHT - smdh::LARGE_SIDE) / 2;
    for y in 0..smdh::LARGE_SIDE {
        for x in 0..smdh::LARGE_SIDE {
            let colour = expand_rgb565(icon[y * smdh::LARGE_SIDE + x]);
            let dst = ((top + y) * WIDTH + (left + x)) * 3;
            rgb[dst..dst + 3].copy_from_slice(&colour);
        }
    }
    build_rgb8(&rgb).unwrap_or_default()
}

/// Validates a CBMD container and decompresses its common CGFX model.
pub fn unpack_common_cgfx(cbmd: &[u8]) -> io::Result<Vec<u8>> {
    let bad = || Failure::InvalidData.invalid();
    if cbmd.len() < CBMD_HEADER_BYTES || &cbmd[0..4] != CBMD_MAGIC {
        return Err(bad());
    }
    let common = u32_le(cbmd, CBMD_COMMON_AT).ok_or_else(bad)? as usize;
    if common != CBMD_HEADER_BYTES {
        return Err(bad());
    }
    let cwav_at = u32_le(cbmd, CBMD_CWAV_AT).ok_or_else(bad)? as usize;
    let end = if cwav_at == 0 { cbmd.len() } else { cwav_at };
    let slice = cbmd.get(common..end).ok_or_else(bad)?;
    decompress_lz11(slice, 0x0008_0000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_cbmd_with_lz11_cgfx_and_silent_cwav() {
        let mut icon = vec![0u16; smdh::LARGE_PIXELS];
        for y in 0..smdh::LARGE_SIDE {
            for x in 0..smdh::LARGE_SIDE {
                icon[y * smdh::LARGE_SIDE + x] = (((x & 31) as u16) << 11) | (((y & 63) as u16) << 5) | 0x0C;
            }
        }
        let icon: Box<[u16; smdh::LARGE_PIXELS]> = icon.into_boxed_slice().try_into().unwrap();
        let bnr = from_icon(&icon, [40, 70, 120]);
        assert!(bnr.len() <= MAX_BANNER_BYTES, "banner too large: {}", bnr.len());
        assert_eq!(bnr, from_icon(&icon, [40, 70, 120]));
        assert_eq!(&bnr[0..4], b"CBMD");
        assert_eq!(u32_le(&bnr, 0x08), Some(0x88));

        let cwav_at = u32_le(&bnr, 0x84).unwrap() as usize;
        assert_eq!(cwav_at % 16, 0);
        assert_eq!(&bnr[cwav_at..cwav_at + 4], b"CWAV");
        assert_eq!(u32_le(&bnr, cwav_at + 0x0C), Some((bnr.len() - cwav_at) as u32));

        let model = unpack_common_cgfx(&bnr).unwrap();
        assert_eq!(&model[0..4], b"CGFX");
        assert_eq!(u32_le(&model, 0x0C), Some(model.len() as u32));
        let data_size = u32_le(&model, 0x18).unwrap() as usize;
        let imag_at = 0x14 + data_size;
        assert_eq!(&model[imag_at..imag_at + 4], b"IMAG");
        assert_eq!((imag_at + 8) % 128, 0);
        assert_eq!(imag_at + u32_le(&model, imag_at + 4).unwrap() as usize, model.len());
    }

    #[test]
    fn rejects_wrong_pixel_length_and_corrupt_cbmd() {
        assert!(build_rgb8(&[0u8; 16]).is_err());
        assert!(unpack_common_cgfx(b"BAD!").is_err());
    }

    #[test]
    fn const_cgfx_material_hashes_match_crc32fast() {
        for kind in ["shading", "texcoord", "combiner", "fragop"] {
            assert_eq!(cgfx::material_hash(kind), crc32fast::hash(format!("mt_card:COMMON1:o:{kind}").as_bytes()));
        }
    }
}
