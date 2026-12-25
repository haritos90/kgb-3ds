//! A DS banner: a title's names and its icon.

/// What `FSUSER_GetLegacyBannerData` fills.
pub const SIZE: usize = 0x23C0;
const ICON_AT: usize = 0x20;
const PALETTE_AT: usize = 0x220;
const TITLES_AT: usize = 0x240;
const TITLE_BYTES: usize = 0x100;
const SIDE: usize = 32;
const TILE: usize = 8;
const ENGLISH: usize = 1;
const CHINESE: usize = 6;
const KOREAN: usize = 7;
/// Index 0 is see-through; shown on white.
const CLEAR: u16 = 0xFFFF;

/// Name and publisher, as an icon file gives them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// The first line.
    pub short_name: String,
    /// The lines before the publisher, joined.
    pub name: String,
    pub publisher: String,
}

/// The DS slot for a 3DS language; English where none.
fn slot(language: usize) -> usize {
    match language {
        0..=7 => language,
        11 => CHINESE,
        _ => ENGLISH,
    }
}

/// Banner versions 2 and 3 add Chinese, then Korean.
fn has_slot(bytes: &[u8], slot: usize) -> bool {
    let version = u16::from_le_bytes([bytes[0], bytes[1]]);
    match slot {
        CHINESE => version >= 2,
        KOREAN => version >= 3,
        _ => true,
    }
}

fn title(bytes: &[u8], slot: usize) -> String {
    let at = TITLES_AT + slot * TITLE_BYTES;
    let units = bytes[at..at + TITLE_BYTES].as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair));
    let text: String =
        char::decode_utf16(units.take_while(|unit| *unit != 0)).map(|character| character.unwrap_or('?')).collect();
    text.trim().to_string()
}

/// Lines are name lines, then the publisher.
pub fn names(bytes: &[u8], language: usize) -> Option<Names> {
    if bytes.len() < SIZE {
        return None;
    }
    let wanted = slot(language);
    let text = Some(wanted)
        .filter(|slot| has_slot(bytes, *slot))
        .map(|slot| title(bytes, slot))
        .filter(|found| !found.is_empty());
    let text = text.unwrap_or_else(|| title(bytes, ENGLISH));
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let (publisher, named) = match lines.split_last()? {
        (only, []) => ("", std::slice::from_ref(only)),
        (last, rest) => (*last, rest),
    };
    let short_name = named.first().map_or_default(|first| (*first).to_string());
    Some(Names { short_name, name: named.join(" "), publisher: publisher.to_string() })
}

/// Five-bit blue, green, red to the screen's 5-6-5.
fn rgb565(color: u16) -> u16 {
    let (red, green, blue) = (color & 0x1F, (color >> 5) & 0x1F, (color >> 10) & 0x1F);
    (red << 11) | (((green << 1) | (green >> 4)) << 5) | blue
}

/// The icon, 32 pixels square, `side` square out.
#[optimize(speed)]
pub fn icon(bytes: &[u8], side: usize) -> Option<Vec<u16>> {
    if bytes.len() < SIZE {
        return None;
    }
    let palette: Vec<u16> = bytes[PALETTE_AT..PALETTE_AT + 32]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| rgb565(u16::from_le_bytes(*pair)))
        .collect();
    let mut pixels = vec![CLEAR; SIDE * SIDE];
    // Four by four tiles of eight, two pixels a byte.
    for (i, byte) in bytes[ICON_AT..PALETTE_AT].iter().enumerate() {
        let (tile, within) = (i / 32, i % 32);
        let (tile_x, tile_y) = ((tile % 4) * TILE, (tile / 4) * TILE);
        let (y, x) = (tile_y + within / 4, tile_x + (within % 4) * 2);
        for (dx, index) in [(0, byte & 0xF), (1, byte >> 4)] {
            if index != 0 {
                pixels[y * SIDE + x + dx] = palette[usize::from(index)];
            }
        }
    }
    Some(resized(&pixels, SIDE, side))
}

/// Nearest pixel, so pixel art stays sharp.
#[optimize(speed)]
fn resized(pixels: &[u16], from: usize, to: usize) -> Vec<u16> {
    if from == to {
        return pixels.to_vec();
    }
    (0..to * to).map(|i| pixels[(i / to) * from / to * from + (i % to) * from / to]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn banner(version: u16, titles: &[(usize, &str)]) -> Vec<u8> {
        let mut bytes = vec![0u8; SIZE];
        bytes[..2].copy_from_slice(&version.to_le_bytes());
        for (slot, text) in titles {
            let at = TITLES_AT + slot * TITLE_BYTES;
            for (i, unit) in text.encode_utf16().enumerate() {
                bytes[at + 2 * i..at + 2 * i + 2].copy_from_slice(&unit.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn the_last_line_is_the_publisher() {
        let bytes = banner(1, &[(ENGLISH, "TWiLight Menu++\nDS(i) menu\nRocketRobz")]);
        let n = names(&bytes, ENGLISH).unwrap();
        assert_eq!((n.name.as_str(), n.publisher.as_str()), ("TWiLight Menu++ DS(i) menu", "RocketRobz"));
        assert_eq!(n.short_name, "TWiLight Menu++");
        let one = names(&banner(1, &[(ENGLISH, "Solo")]), ENGLISH).unwrap();
        assert_eq!((one.short_name.as_str(), one.name.as_str(), one.publisher.as_str()), ("Solo", "Solo", ""));
        let two = names(&banner(1, &[(ENGLISH, "Sketch Studio\nNintendo")]), ENGLISH).unwrap();
        assert_eq!((two.short_name.as_str(), two.name.as_str()), ("Sketch Studio", "Sketch Studio"));
    }

    #[test]
    fn a_missing_language_falls_back_to_english() {
        let bytes = banner(1, &[(0, "Nihon\nPub"), (ENGLISH, "English\nPub"), (CHINESE, "Zhong\nPub")]);
        assert_eq!(names(&bytes, 0).unwrap().name, "Nihon");
        // Version 1 has no Chinese slot.
        assert_eq!(names(&bytes, 11).unwrap().name, "English");
        assert_eq!(names(&bytes, 9).unwrap().name, "English");
        assert!(names(&banner(1, &[]), ENGLISH).is_none());
        assert!(names(&[0; 16], ENGLISH).is_none());
    }

    #[test]
    fn the_icon_reads_tiles_and_palette() {
        let mut bytes = banner(1, &[]);
        // Palette 1 is red, on the second tile's first pixel.
        bytes[PALETTE_AT + 2..PALETTE_AT + 4].copy_from_slice(&0x001Fu16.to_le_bytes());
        bytes[ICON_AT + 32] = 0x01;
        let pixels = icon(&bytes, SIDE).unwrap();
        assert_eq!(pixels[8], 0xF800);
        assert_eq!(pixels[0], CLEAR);
        let big = icon(&bytes, 48).unwrap();
        assert_eq!((big.len(), big[12], big[0]), (48 * 48, 0xF800, CLEAR));
        assert_eq!(icon(&bytes, 24).unwrap().len(), 24 * 24);
    }
}
