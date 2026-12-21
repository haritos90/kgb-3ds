use qrcodegen::{Mask, QrCode, QrCodeEcc, QrSegment, QrSegmentMode, Version};

use super::codewords::{data_places, mark_functions};
use super::decode::Work;
use super::format::{format_of, version_of};
use super::modules::Modules;
use super::reed_solomon::tests::Seeded;
use super::tables::{Blocks, alignment_centres, count_bits, data_modules};
use super::*;

mod damage;

pub const LEVELS: [Level; 4] = [Level::Low, Level::Medium, Level::Quartile, Level::High];

pub fn ecc(level: Level) -> QrCodeEcc {
    match level {
        Level::Low => QrCodeEcc::Low,
        Level::Medium => QrCodeEcc::Medium,
        Level::Quartile => QrCodeEcc::Quartile,
        Level::High => QrCodeEcc::High,
    }
}

/// The code's modules, as the scanner keeps them.
pub fn modules_of(code: &QrCode) -> Modules {
    let side = code.size() as usize;
    let mut modules = Modules::new();
    modules.reset(side);
    (0..side).for_each(|y| (0..side).for_each(|x| modules.set(x, y, code.get_module(x as i32, y as i32))));
    modules
}

/// The mode a test text is written in.
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    Digits,
    Letters,
    Bytes,
}

/// Characters of `mode` that fill `bits` data bits.
pub fn capacity(mode: Mode, version: u8, bits: usize) -> usize {
    let (counts, mode_bits) = match mode {
        Mode::Digits => ([10, 12, 14], 4),
        Mode::Letters => ([9, 11, 13], 4),
        Mode::Bytes => ([8, 16, 16], 4),
    };
    let left = bits.saturating_sub(mode_bits + count_bits(version, counts) as usize);
    match mode {
        Mode::Digits => left / 10 * 3 + [0, 0, 0, 0, 1, 1, 1, 2, 2, 2][left % 10],
        Mode::Letters => left / 11 * 2 + usize::from(left % 11 >= 6),
        Mode::Bytes => left / 8,
    }
}

/// A text of `length` characters in `mode`, varied by `seed`.
pub fn sample_text(mode: Mode, length: usize, seed: u64) -> String {
    let mut seeded = Seeded(seed);
    let pick = |seeded: &mut Seeded, from: &[u8]| char::from(from[seeded.below(from.len())]);
    match mode {
        Mode::Digits => (0..length).map(|_| pick(&mut seeded, b"0123456789")).collect(),
        Mode::Letters => {
            (0..length).map(|_| pick(&mut seeded, b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:")).collect()
        }
        Mode::Bytes => {
            let mut text: String = "https://example.com/".chars().take(length).collect();
            let rest = b"abcdefghijklmnopqrstuvwxyz0123456789-_/?=&";
            text.extend((text.len()..length).map(|_| pick(&mut seeded, rest)));
            text
        }
    }
}

pub fn segment(mode: Mode, text: &str) -> QrSegment {
    match mode {
        Mode::Digits => QrSegment::make_numeric(text),
        Mode::Letters => QrSegment::make_alphanumeric(text),
        Mode::Bytes => QrSegment::make_bytes(text.as_bytes()),
    }
}

/// A code of exactly `version` and `mask`.
pub fn make(segments: &[QrSegment], version: u8, level: Level, mask: u8) -> Option<QrCode> {
    let version = Version::new(version);
    QrCode::encode_segments_advanced(segments, ecc(level), version, version, Some(Mask::new(mask)), false).ok()
}

fn decoded(code: &QrCode, work: &mut Work) -> Result<String, Fault> {
    let mut modules = modules_of(code);
    let found = work.decode(&mut modules, code.version().value())?;
    Ok(String::from_utf8_lossy(&work.text[..found.length]).into_owned())
}

/// Every level and mask of `versions`, short texts to full.
fn reads_back(versions: std::ops::RangeInclusive<u8>) {
    let mut work = Work::new();
    for version in versions {
        for level in LEVELS {
            let bits = Blocks::of(version, level).data_codewords() * 8;
            for mask in 0..8u8 {
                let mode = [Mode::Digits, Mode::Letters, Mode::Bytes][usize::from(version + mask) % 3];
                let most = capacity(mode, version, bits);
                // Mask 7 fills the code; others hold a short text.
                let length = if mask == 7 { most } else { most.min(1 + usize::from(mask) * 9) };
                let text = sample_text(mode, length, u64::from(version) * 100 + u64::from(mask));
                let code = make(&[segment(mode, &text)], version, level, mask).expect("fits");
                assert_eq!(decoded(&code, &mut work), Ok(text), "version {version} {level:?} mask {mask}");
            }
        }
    }
}

#[test]
fn versions_1_to_20_read_back_at_every_level_and_mask() {
    reads_back(1..=20);
}

#[test]
fn versions_21_to_30_read_back_at_every_level_and_mask() {
    reads_back(21..=30);
}

#[test]
fn versions_31_to_36_read_back_at_every_level_and_mask() {
    reads_back(31..=36);
}

#[test]
fn versions_37_to_40_read_back_at_every_level_and_mask() {
    reads_back(37..=40);
}

#[test]
fn capacities_match_the_encoder() {
    for version in (1..=40u8).step_by(3).chain([40]) {
        for level in LEVELS {
            let bits = Blocks::of(version, level).data_codewords() * 8;
            for mode in [Mode::Digits, Mode::Letters, Mode::Bytes] {
                let most = capacity(mode, version, bits);
                let fits = |length| make(&[segment(mode, &sample_text(mode, length, 1))], version, level, 0).is_some();
                assert!(fits(most) && !fits(most + 1), "version {version} {level:?} {mode:?}: {most}");
            }
        }
    }
}

#[test]
fn a_mirror_image_reads_and_says_so() {
    let mut work = Work::new();
    for version in [1, 2, 7, 20] {
        let code = make(&[segment(Mode::Bytes, "mirror")], version, Level::Medium, 3).unwrap();
        let mut modules = modules_of(&code);
        modules.transpose();
        let found = work.decode(&mut modules, version).unwrap();
        assert!(found.mirrored);
        assert_eq!(&work.text[..found.length], b"mirror");
    }
}

/// A code whose data codewords are `bits` then padding.
fn crafted(bits: &[(u32, u32)], version: u8) -> QrCode {
    let mut stream = Vec::new();
    for (value, width) in bits {
        (0..*width).rev().for_each(|bit| stream.push(value >> bit & 1 == 1));
    }
    let size = Blocks::of(version, Level::Medium).data_codewords();
    stream.resize(stream.len().div_ceil(8) * 8, false);
    let mut bytes: Vec<u8> =
        stream.chunks(8).map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit))).collect();
    let padding = [0xEC, 0x11].into_iter().cycle();
    let missing = size - bytes.len();
    bytes.extend(padding.take(missing));
    QrCode::encode_codewords(Version::new(version), QrCodeEcc::Medium, &bytes, Some(Mask::new(2)))
}

#[test]
fn modes_eci_and_refusals() {
    let mut work = Work::new();
    let mixed = [QrSegment::make_numeric("0123"), QrSegment::make_alphanumeric("AB:"), QrSegment::make_bytes(b"x/y")];
    assert_eq!(decoded(&make(&mixed, 3, Level::Low, 1).unwrap(), &mut work).as_deref(), Ok("0123AB:x/y"));
    let utf8 = [QrSegment::make_eci(26), QrSegment::make_bytes("Grüße".as_bytes())];
    assert_eq!(decoded(&make(&utf8, 2, Level::Low, 0).unwrap(), &mut work).as_deref(), Ok("Grüße"));
    let latin = [QrSegment::make_eci(3), QrSegment::make_bytes(&[b'G', 0xFC, b't'])];
    assert_eq!(decoded(&make(&latin, 2, Level::Low, 0).unwrap(), &mut work).as_deref(), Ok("Güt"));
    let long_eci = [QrSegment::make_eci(899), QrSegment::make_bytes(b"x")];
    assert_eq!(decoded(&make(&long_eci, 2, Level::Low, 0).unwrap(), &mut work), Err(Fault::Refused(Refusal::Eci(899))));
    let not_utf8 = [QrSegment::make_bytes(&[0xFF, 0xFE, b'a'])];
    assert_eq!(decoded(&make(&not_utf8, 1, Level::Low, 0).unwrap(), &mut work), Err(Fault::Refused(Refusal::NotUtf8)));
    let kanji = QrSegment::new(QrSegmentMode::Kanji, 1, vec![false; 13]);
    assert_eq!(decoded(&make(&[kanji], 1, Level::Low, 0).unwrap(), &mut work), Err(Fault::Refused(Refusal::Kanji)));
    let refusals = [
        (vec![(0b0011, 4), (0x12, 8), (0xAB, 8)], Refusal::StructuredAppend),
        (vec![(0b0101, 4), (0b0100, 4), (1, 8), (b'1'.into(), 8)], Refusal::Fnc1),
        (vec![(0b1101, 4), (1, 4), (1, 8), (0, 13)], Refusal::Hanzi),
    ];
    for (bits, why) in refusals {
        assert_eq!(decoded(&crafted(&bits, 2), &mut work), Err(Fault::Refused(why)));
    }
    let empty = crafted(&[(0, 4)], 1);
    assert_eq!(decoded(&empty, &mut work).as_deref(), Ok(""));
    let bad_digits = crafted(&[(0b0001, 4), (3, 10), (1000, 10)], 1);
    assert_eq!(decoded(&bad_digits, &mut work), Err(Fault::Unreadable));
}

/// A BCH word worked out apart from the reader's tables.
fn bch_word(data: u32, data_bits: u32, generator: u32, check_bits: u32) -> u32 {
    let top = data_bits + check_bits;
    let rest = (check_bits..top).rev().fold(data << check_bits, |rest, bit| {
        if rest & 1 << bit == 0 { rest } else { rest ^ generator << (bit - check_bits) }
    });
    data << check_bits | rest
}

/// Every pattern of at most three flipped bits among `bits`.
fn flips(bits: u32) -> impl Iterator<Item = u32> {
    (0..bits).flat_map(move |one| {
        (one..bits).flat_map(move |two| (two..bits).map(move |three| 1 << one | 1 << two | 1 << three))
    })
}

#[test]
fn format_and_version_words_correct_three_errors() {
    let level_bits = [(Level::Low, 1), (Level::Medium, 0), (Level::Quartile, 3), (Level::High, 2)];
    for (level, bits) in level_bits {
        for mask in 0..8u32 {
            let clean = bch_word(bits << 3 | mask, 5, 0x537, 10) ^ 0x5412;
            for flipped in flips(15).chain([0]) {
                let (found, _) = format_of(clean ^ flipped).unwrap();
                assert_eq!((found.level, u32::from(found.mask)), (level, mask));
            }
        }
    }
    for version in 7..=40u8 {
        let clean = bch_word(u32::from(version), 6, 0x1F25, 12);
        for flipped in flips(18).chain([0]) {
            assert_eq!(version_of(clean ^ flipped).map(|found| found.0), Some(version));
        }
    }
}

#[test]
fn tables_agree_with_the_module_count() {
    let mut functions = Modules::new();
    for version in 1..=40u8 {
        mark_functions(version, &mut functions);
        assert_eq!(data_places(&functions).count(), data_modules(version), "version {version}");
    }
    let spot = [
        (2, vec![6, 18]),
        (7, vec![6, 22, 38]),
        (32, vec![6, 34, 60, 86, 112, 138]),
        (36, vec![6, 24, 50, 76, 102, 128, 154]),
    ];
    for (version, centres) in spot {
        let (found, count) = alignment_centres(version);
        assert_eq!(found[..count], centres[..]);
    }
    assert_eq!([1, 40].map(|version| Blocks::of(version, Level::Low).data_codewords()), [19, 2956]);
    assert_eq!(Blocks::of(1, Level::Low).correctable, 2);
}
