//! Deterministic 14,016-byte 3DS `icon.smdh` builder.

use crate::paths;

pub const SIZE: usize = crate::smdh::SIZE;
pub const LARGE_SIDE: usize = 48;
pub const LARGE_PIXELS: usize = LARGE_SIDE * LARGE_SIDE;
pub const SMALL_SIDE: usize = 24;
pub const SMALL_PIXELS: usize = SMALL_SIDE * SMALL_SIDE;
pub const REGION_FREE: u32 = 0x7FFF_FFFF;
pub const FLAG_VISIBLE: u32 = 0x0001;
pub const FLAG_RECORDS_USAGE: u32 = 0x0100;
pub const FLAG_NEW_3DS_ONLY: u32 = 0x1000;
pub const DEFAULT_FLAGS: u32 = FLAG_VISIBLE | FLAG_RECORDS_USAGE;

const MAGIC: &[u8; 4] = b"SMDH";
const TITLES_AT: usize = 0x0008;
const TITLE_BYTES: usize = 0x0200;
const VALID_LANGUAGES: usize = 12;
const SHORT_MAX_UNITS: usize = 63;
const LONG_AT: usize = 0x0080;
const LONG_MAX_UNITS: usize = 127;
const PUBLISHER_AT: usize = 0x0180;
const PUBLISHER_MAX_UNITS: usize = 63;
const REGION_AT: usize = 0x2018;
const FLAGS_AT: usize = 0x2028;
const SMALL_ICON_AT: usize = 0x2040;
const LARGE_ICON_AT: usize = 0x24C0;
const TILE: usize = 8;

/// Per-game text, flags, and 48x48 RGB565 icon input.
pub struct Spec<'a> {
    pub short_title: &'a str,
    pub long_title: &'a str,
    pub publisher: &'a str,
    pub new_3ds_only: bool,
    pub icon: &'a [u16; LARGE_PIXELS],
}

/// Encodes `text` as NUL-terminated UTF-16LE, clamped to `max_units`.
#[optimize(size)]
fn write_utf16(dest: &mut [u8], text: &str, max_units: usize) {
    let clipped = paths::cut(text, max_units);
    for (i, unit) in clipped.encode_utf16().enumerate() {
        dest[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
}

/// Box-filters 48x48 RGB565 pixels down to 24x24 RGB565.
#[optimize(size)]
fn downscale_icon(large: &[u16; LARGE_PIXELS]) -> Vec<u16> {
    let mut small = vec![0u16; SMALL_PIXELS];
    for y in 0..SMALL_SIDE {
        for x in 0..SMALL_SIDE {
            let mut red = 0u32;
            let mut green = 0u32;
            let mut blue = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let pixel = u32::from(large[(y * 2 + dy) * LARGE_SIDE + (x * 2 + dx)]);
                    red += (pixel >> 11) & 0x1F;
                    green += (pixel >> 5) & 0x3F;
                    blue += pixel & 0x1F;
                }
            }
            let packed = (((red + 2) >> 2) << 11) | (((green + 2) >> 2) << 5) | ((blue + 2) >> 2);
            small[y * SMALL_SIDE + x] = packed as u16;
        }
    }
    small
}

/// Writes row-major RGB565 `pixels` into Morton-ordered 8x8 tiles.
#[optimize(size)]
fn tile_rgb565(dest: &mut [u8], pixels: &[u16], side: usize) {
    let mut at = 0;
    for tile_y in (0..side).step_by(TILE) {
        for tile_x in (0..side).step_by(TILE) {
            for morton in 0..TILE * TILE {
                let x = (morton & 1) | ((morton >> 1) & 2) | ((morton >> 2) & 4);
                let y = ((morton >> 1) & 1) | ((morton >> 2) & 2) | ((morton >> 3) & 4);
                let pixel = pixels[(tile_y + y) * side + tile_x + x];
                dest[at..at + 2].copy_from_slice(&pixel.to_le_bytes());
                at += 2;
            }
        }
    }
}

/// Builds a deterministic 14,016-byte `icon.smdh` on the heap.
#[optimize(size)]
pub fn build(spec: &Spec<'_>) -> Vec<u8> {
    let mut out = vec![0u8; SIZE];
    out[0..4].copy_from_slice(MAGIC);

    for lang in 0..VALID_LANGUAGES {
        let base = TITLES_AT + lang * TITLE_BYTES;
        write_utf16(&mut out[base..base + LONG_AT], spec.short_title, SHORT_MAX_UNITS);
        write_utf16(&mut out[base + LONG_AT..base + PUBLISHER_AT], spec.long_title, LONG_MAX_UNITS);
        write_utf16(&mut out[base + PUBLISHER_AT..base + TITLE_BYTES], spec.publisher, PUBLISHER_MAX_UNITS);
    }

    out[REGION_AT..REGION_AT + 4].copy_from_slice(&REGION_FREE.to_le_bytes());
    let flags = DEFAULT_FLAGS | if spec.new_3ds_only { FLAG_NEW_3DS_ONLY } else { 0 };
    out[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&flags.to_le_bytes());

    let small = downscale_icon(spec.icon);
    tile_rgb565(&mut out[SMALL_ICON_AT..LARGE_ICON_AT], &small, SMALL_SIDE);
    tile_rgb565(&mut out[LARGE_ICON_AT..SIZE], spec.icon, LARGE_SIDE);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::smdh::{Flag, IconSize, details, icon};

    fn pattern_icon() -> Box<[u16; LARGE_PIXELS]> {
        let mut pixels = vec![0u16; LARGE_PIXELS];
        for y in 0..LARGE_SIDE {
            for x in 0..LARGE_SIDE {
                let red = ((x * 31) / (LARGE_SIDE - 1)) as u16;
                let green = ((y * 63) / (LARGE_SIDE - 1)) as u16;
                let blue = (((x + y) * 31) / (2 * LARGE_SIDE - 2)) as u16;
                pixels[y * LARGE_SIDE + x] = (red << 11) | (green << 5) | blue;
            }
        }
        pixels.into_boxed_slice().try_into().unwrap()
    }

    #[test]
    fn round_trips_titles_flags_region_and_morton_icons_through_smdh_reader() {
        let pixels = pattern_icon();
        let spec = Spec {
            short_title: "Starlight Harbor",
            long_title: "Starlight Harbor DX",
            publisher: "Portable Studio",
            new_3ds_only: false,
            icon: &pixels,
        };
        let built = build(&spec);
        assert_eq!(built.len(), SIZE);
        assert_eq!(built, build(&spec));

        for lang in 0..VALID_LANGUAGES {
            let parsed = details(&built, lang).unwrap();
            assert_eq!(parsed.short_name, "Starlight Harbor");
            assert_eq!(parsed.long_name, "Starlight Harbor DX");
            assert_eq!(parsed.publisher, "Portable Studio");
            assert_eq!(parsed.region, REGION_FREE);
            assert_eq!(parsed.flags, [Flag::Visible, Flag::RecordsUsage]);
            assert!(parsed.translations.is_empty());
        }

        let large = icon(&built, IconSize::Large).unwrap();
        assert_eq!(large.as_slice(), pixels.as_slice());

        let small = icon(&built, IconSize::Small).unwrap();
        assert_eq!(small.len(), SMALL_PIXELS);
        assert_eq!(small[0], 1 << 5);
    }

    #[test]
    fn sets_new_3ds_flag_box_filters_small_icon_and_clamps_long_utf16() {
        let mut pixels = vec![0u16; LARGE_PIXELS];
        // Top-left 2x2 red averages 31 and 0 to 16.
        pixels[0] = 31 << 11;
        pixels[1] = 31 << 11;
        pixels[LARGE_SIDE] = 0;
        pixels[LARGE_SIDE + 1] = 0;
        let pixels: Box<[u16; LARGE_PIXELS]> = pixels.into_boxed_slice().try_into().unwrap();
        let long = "漢".repeat(100);
        let built =
            build(&Spec { short_title: &long, long_title: &long, publisher: &long, new_3ds_only: true, icon: &pixels });
        let parsed = details(&built, 1).unwrap();
        assert_eq!(parsed.flags, [Flag::Visible, Flag::RecordsUsage, Flag::New3dsOnly]);
        assert_eq!(parsed.short_name.chars().count(), 63);
        assert_eq!(parsed.publisher.chars().count(), 63);
        assert_eq!(parsed.long_name.chars().count(), 100);

        let small = icon(&built, IconSize::Small).unwrap();
        assert_eq!(small[0], 16 << 11);

        // SMP surrogate pairs never split at unit limits.
        let boundary = format!("{}😀", "a".repeat(62));
        let all_emoji = "😀".repeat(40);
        let smp = build(&Spec {
            short_title: &boundary,
            long_title: &all_emoji,
            publisher: &all_emoji,
            new_3ds_only: false,
            icon: &pixels,
        });
        let smp_details = details(&smp, 1).unwrap();
        assert_eq!(smp_details.short_name, "a".repeat(62));
        assert_eq!(smp_details.publisher, "😀".repeat(31));
        assert_eq!(smp_details.long_name, "😀".repeat(40));
    }
}
