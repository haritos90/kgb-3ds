//! What the QR standard fixes for each version and level.

use super::Level;

pub const MIN_VERSION: u8 = 1;
pub const MAX_VERSION: u8 = 40;
/// Modules across the largest version.
pub const MAX_SIDE: usize = side(MAX_VERSION);
/// Codewords in the largest version.
pub const MAX_CODEWORDS: usize = 3706;
/// The longest block, data and correction together.
pub const MAX_BLOCK: usize = 153;
/// Alignment pattern centres along one side, at most.
pub const MAX_ALIGNMENTS: usize = 7;
/// Version 32 breaks the spacing rule the others follow.
const ODD_SPACING_VERSION: u8 = 32;
const ODD_SPACING: usize = 26;
/// The first alignment centre, on the timing pattern.
pub const TIMING_LINE: usize = 6;
/// Versions from 7 carry version information.
pub const VERSION_INFO_FROM: u8 = 7;

/// Correction codewords per block, by level then version.
const ECC_PER_BLOCK: [[u8; 40]; 4] = [
    [
        7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28,
        28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    ],
    [
        13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
];

/// Blocks per code, by level then version.
const BLOCKS: [[u8; 40]; 4] = [
    [
        1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18,
        19, 19, 20, 21, 22, 24, 25,
    ],
    [
        1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31,
        33, 35, 37, 38, 40, 43, 45, 47, 49,
    ],
    [
        1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40,
        43, 45, 48, 51, 53, 56, 59, 62, 65, 68,
    ],
    [
        1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48,
        51, 54, 57, 60, 63, 66, 70, 74, 77, 81,
    ],
];

/// Codewords kept from correction to catch misreads, in small codes.
const PROTECTED: [(u8, Level, usize); 6] = [
    (1, Level::Low, 3),
    (1, Level::Medium, 2),
    (1, Level::Quartile, 1),
    (1, Level::High, 1),
    (2, Level::Low, 2),
    (3, Level::Low, 1),
];

/// How a code's codewords split into blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocks {
    pub count: usize,
    /// The first blocks hold one data codeword fewer.
    pub short_count: usize,
    pub short_data: usize,
    pub ecc: usize,
    /// Codeword errors each block may correct.
    pub correctable: usize,
}

impl Blocks {
    pub fn of(version: u8, level: Level) -> Blocks {
        let at = usize::from(version.clamp(MIN_VERSION, MAX_VERSION) - 1);
        let count = usize::from(BLOCKS[level as usize][at]);
        let ecc = usize::from(ECC_PER_BLOCK[level as usize][at]);
        let total = codewords(version);
        let protected = PROTECTED.iter().find(|(from, kind, _)| *from == version && *kind == level);
        let reserve = protected.map_or(0, |(_, _, reserve)| *reserve);
        Blocks {
            count,
            short_count: count - total % count,
            short_data: total / count - ecc,
            ecc,
            correctable: (ecc - reserve) / 2,
        }
    }

    pub fn data_codewords(self) -> usize {
        self.count * self.short_data + (self.count - self.short_count)
    }

    /// Data codewords in block `index`.
    pub fn data_in(self, index: usize) -> usize {
        self.short_data + usize::from(index >= self.short_count)
    }
}

pub const fn side(version: u8) -> usize {
    17 + 4 * version as usize
}

/// Alignment centres per side, none for version 1.
pub const fn alignment_count(version: u8) -> usize {
    if version < 2 { 0 } else { version as usize / 7 + 2 }
}

/// Alignment pattern centres along one side, from the top.
pub fn alignment_centres(version: u8) -> ([usize; MAX_ALIGNMENTS], usize) {
    let count = alignment_count(version);
    let mut centres = [0; MAX_ALIGNMENTS];
    if count == 0 {
        return (centres, 0);
    }
    let last = side(version) - 7;
    let spacing = if version == ODD_SPACING_VERSION {
        ODD_SPACING
    } else {
        // Even, and as even as the span allows.
        2 * (last - TIMING_LINE).div_ceil(2 * (count - 1))
    };
    centres[0] = TIMING_LINE;
    (1..count).for_each(|index| centres[index] = last - (count - 1 - index) * spacing);
    (centres, count)
}

/// Modules that carry data, before splitting into codewords.
pub fn data_modules(version: u8) -> usize {
    let side = side(version);
    let finders = 3 * 64;
    let format = 2 * 15 + 1;
    let timing = 2 * (side - 16);
    let count = alignment_count(version);
    // Patterns on a timing line share five modules with it.
    let alignment = if count == 0 { 0 } else { 25 * (count * count - 3) - 10 * (count - 2) };
    let version_info = if version >= VERSION_INFO_FROM { 2 * 18 } else { 0 };
    side * side - finders - format - timing - alignment - version_info
}

pub fn codewords(version: u8) -> usize {
    data_modules(version) / 8
}

/// Bits of a segment's character count.
pub fn count_bits(version: u8, by_group: [u32; 3]) -> u32 {
    match version {
        0..=9 => by_group[0],
        10..=26 => by_group[1],
        _ => by_group[2],
    }
}
