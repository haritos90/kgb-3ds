//! Format and version information, each guarded by a BCH code.

use super::Level;
use super::modules::Modules;
use super::tables::{MAX_VERSION, VERSION_INFO_FROM};

/// x^10+x^8+x^5+x^4+x^2+x+1.
const FORMAT_GENERATOR: u32 = 0x537;
const FORMAT_CHECK_BITS: u32 = 10;
const FORMAT_DATA_BITS: u32 = 5;
/// Applied so no format reads all light.
const FORMAT_MASK: u32 = 0x5412;
/// x^12+x^11+x^10+x^9+x^8+x^5+x^2+1.
const VERSION_GENERATOR: u32 = 0x1F25;
const VERSION_CHECK_BITS: u32 = 12;
const VERSION_DATA_BITS: u32 = 6;
pub const VERSION_BITS: usize = 18;
pub const FORMAT_BITS: usize = 15;
/// Bit errors each code corrects, at distance 7 or more.
const MOST_FORMAT_ERRORS: u32 = 3;
const MOST_VERSION_ERRORS: u32 = 3;
const MASKS: usize = 8;
const VERSION_WORDS: usize = (MAX_VERSION - VERSION_INFO_FROM + 1) as usize;

/// The level and mask a code's format information names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub level: Level,
    pub mask: u8,
}

/// `data` followed by its BCH remainder.
const fn bch(data: u32, data_bits: u32, generator: u32, check_bits: u32) -> u32 {
    let mut remainder = data << check_bits;
    let mut bit = data_bits + check_bits;
    while bit > check_bits {
        bit -= 1;
        if remainder & (1 << bit) != 0 {
            remainder ^= generator << (bit - check_bits);
        }
    }
    (data << check_bits) | remainder
}

const FORMAT_WORDS: [u32; 1 << FORMAT_DATA_BITS] = {
    let mut words = [0; 1 << FORMAT_DATA_BITS];
    let mut data = 0;
    while data < words.len() {
        words[data] = bch(data as u32, FORMAT_DATA_BITS, FORMAT_GENERATOR, FORMAT_CHECK_BITS) ^ FORMAT_MASK;
        data += 1;
    }
    words
};

const VERSION_INFO_WORDS: [u32; VERSION_WORDS] = {
    let mut words = [0; VERSION_WORDS];
    let mut at = 0;
    while at < VERSION_WORDS {
        let version = VERSION_INFO_FROM as u32 + at as u32;
        words[at] = bch(version, VERSION_DATA_BITS, VERSION_GENERATOR, VERSION_CHECK_BITS);
        at += 1;
    }
    words
};

/// The level's two bits in the format information.
const fn level_bits(level: Level) -> u32 {
    match level {
        Level::Low => 0b01,
        Level::Medium => 0b00,
        Level::Quartile => 0b11,
        Level::High => 0b10,
    }
}

const LEVELS: [Level; 4] = [Level::Low, Level::Medium, Level::Quartile, Level::High];

/// The nearest valid word's index and its distance, within `most`.
fn nearest(words: &[u32], read: u32, most: u32) -> Option<(usize, u32)> {
    let distances = words.iter().map(|word| (word ^ read).count_ones()).enumerate();
    distances.min_by_key(|(_, distance)| *distance).filter(|(_, distance)| *distance <= most)
}

/// The format a 15-bit word names, and its bit errors.
pub fn format_of(read: u32) -> Option<(Format, u32)> {
    let (data, distance) = nearest(&FORMAT_WORDS, read, MOST_FORMAT_ERRORS)?;
    let bits = data as u32 >> 3;
    let level = LEVELS.into_iter().find(|level| level_bits(*level) == bits)?;
    Some((Format { level, mask: (data % MASKS) as u8 }, distance))
}

/// The version an 18-bit word names, and its bit errors.
pub fn version_of(read: u32) -> Option<(u8, u32)> {
    let (at, distance) = nearest(&VERSION_INFO_WORDS, read, MOST_VERSION_ERRORS)?;
    Some((VERSION_INFO_FROM + at as u8, distance))
}

/// Where bit `bit` of the top-left copy sits.
pub fn first_copy(bit: usize) -> (usize, usize) {
    match bit {
        0..=5 => (8, bit),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - bit, 8),
    }
}

/// Where bit `bit` of the split copy sits.
pub fn second_copy(bit: usize, side: usize) -> (usize, usize) {
    if bit < 8 { (side - 1 - bit, 8) } else { (8, side - 15 + bit) }
}

/// A word of `count` bits, bit 0 lowest.
pub fn word(count: usize, mut is_dark: impl FnMut(usize) -> bool) -> u32 {
    (0..count).filter(|bit| is_dark(*bit)).fold(0, |word, bit| word | 1 << bit)
}

/// Both copies' formats, the nearer first, without repeats.
pub fn formats(modules: &Modules) -> [Option<Format>; 2] {
    let side = modules.side();
    let read = |place: &dyn Fn(usize) -> (usize, usize)| {
        format_of(word(FORMAT_BITS, |bit| {
            let (x, y) = place(bit);
            modules.is_dark(x, y)
        }))
    };
    let first = read(&first_copy);
    let second = read(&|bit| second_copy(bit, side));
    match (first, second) {
        (Some(one), Some(two)) if one.0 == two.0 => [Some(one.0), None],
        (Some(one), Some(two)) if two.1 < one.1 => [Some(two.0), Some(one.0)],
        (one, two) => [one.map(|found| found.0), two.map(|found| found.0)],
    }
}
