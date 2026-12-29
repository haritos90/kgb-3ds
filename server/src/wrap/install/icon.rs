//! Fallback 48x48 RGB888 icon generator and RGB565 decoder.

use super::{ensure, smdh};
use crate::failure::Failure;

/// Exact byte length of a 48x48 RGB888 icon image.
pub const ICON_RGB8_BYTES: usize = smdh::LARGE_PIXELS * 3;
const FNV_OFFSET: u32 = 0x811C_9DC5;
const FNV_PRIME: u32 = 0x0100_0193;
pub(super) type Palette = ([u8; 3], [u8; 3], [u8; 3]);
const DEFAULT_PALETTE: Palette = ([46, 68, 102], [104, 144, 196], [236, 242, 250]);
const SYSTEM_PALETTES: &[(&[&str], Palette)] = &[
    (&["gb", "gbc"], ([42, 88, 62], [94, 166, 112], [228, 244, 224])),
    (&["gba"], ([52, 56, 134], [112, 120, 206], [234, 238, 250])),
    (&["nes", "fds"], ([128, 42, 48], [204, 86, 86], [246, 236, 236])),
    (&["snes", "sfc"], ([78, 56, 126], [146, 118, 204], [242, 238, 250])),
    (&["md", "gen", "sms", "gg"], ([28, 64, 112], [76, 148, 208], [232, 244, 252])),
    (&["pce", "tg16"], ([136, 74, 34], [214, 136, 72], [250, 242, 232])),
    (&["psx", "ps1"], ([40, 86, 98], [92, 166, 178], [234, 246, 248])),
];

#[optimize(size)]
pub(super) fn system_palette(system_hint: &str) -> Palette {
    SYSTEM_PALETTES
        .iter()
        .find(|(keys, _)| keys.iter().any(|key| key.eq_ignore_ascii_case(system_hint)))
        .map_or(DEFAULT_PALETTE, |(_, palette)| *palette)
}

/// Builds a deterministic 48x48 RGB888 fallback icon on the heap.
#[inline(never)]
#[optimize(size)]
pub fn fallback_icon_rgb8(system_hint: &str, short_name: &str) -> Vec<u8> {
    let (backdrop, border, accent) = system_palette(system_hint);
    let edge = backdrop.map(|channel| channel / 2);
    let mut hash = FNV_OFFSET;
    for byte in system_hint.bytes().chain([0]).chain(short_name.bytes()) {
        hash = (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(FNV_PRIME);
    }
    // Keep at least two symmetric cells lit.
    let bits = (((hash ^ (hash >> 8) ^ (hash >> 16)) & 0xFF) as u8) | 0x24;
    let side = smdh::LARGE_SIDE;
    let mut rgb = vec![0u8; ICON_RGB8_BYTES];
    for y in 0..side {
        for x in 0..side {
            let in_bar = (7..11).contains(&y) && (8..side - 8).contains(&x);
            let colour = if !(2..side - 2).contains(&x) || !(2..side - 2).contains(&y) {
                edge
            } else if !(4..side - 4).contains(&x) || !(4..side - 4).contains(&y) || in_bar {
                border
            } else if (16..32).contains(&x) && (16..32).contains(&y) {
                let bit = ((y - 16) / 4) * 2 + ((x - 16) / 4).min(3 - (x - 16) / 4);
                if (bits >> bit) & 1 != 0 { accent } else { backdrop }
            } else {
                backdrop
            };
            let dst = (y * side + x) * 3;
            rgb[dst..dst + 3].copy_from_slice(&colour);
        }
    }
    rgb
}

/// Converts a 48x48 RGB565 icon into RGB888 bytes.
#[inline(never)]
#[optimize(size)]
pub fn rgb565_to_rgb888(pixels: &[u16]) -> Option<Vec<u8>> {
    if pixels.len() * 3 != ICON_RGB8_BYTES {
        return None;
    }
    let mut rgb = Vec::with_capacity(ICON_RGB8_BYTES);
    for &px in pixels {
        let red = ((px >> 11) & 0x1F) as u8;
        let green = ((px >> 5) & 0x3F) as u8;
        let blue = (px & 0x1F) as u8;
        rgb.push((red << 3) | (red >> 2));
        rgb.push((green << 2) | (green >> 4));
        rgb.push((blue << 3) | (blue >> 2));
    }
    Some(rgb)
}

#[inline(never)]
#[optimize(size)]
pub(super) fn decode_icon(
    icon_rgb8: Option<&[u8]>,
    system_hint: &str,
    short_name: &str,
) -> Result<Box<[u16; smdh::LARGE_PIXELS]>, Failure> {
    let generated = icon_rgb8.is_none().then(|| fallback_icon_rgb8(system_hint, short_name));
    let rgb = icon_rgb8.or(generated.as_deref()).unwrap_or_default();
    ensure(rgb.len() == ICON_RGB8_BYTES, Failure::InvalidRequest)?;
    let mut pixels = vec![0u16; smdh::LARGE_PIXELS];
    for (dst, px) in pixels.iter_mut().zip(rgb.as_chunks::<3>().0) {
        *dst = ((u16::from(px[0]) >> 3) << 11) | ((u16::from(px[1]) >> 2) << 5) | (u16::from(px[2]) >> 3);
    }
    pixels.into_boxed_slice().try_into().map_err(|_| Failure::InvalidRequest)
}
