//! A title's icon file: names, publisher, regions and two icons.

use std::io;
use std::ops::Range;

use crate::bytes::{u16_le, u32_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;

pub const SIZE: usize = 0x36C0;
const MAGIC: &[u8] = b"SMDH";
/// One slot per language: short name, long name, publisher.
const TITLES_AT: usize = 8;
const TITLE_BYTES: usize = 0x200;
const SHORT_NAME_BYTES: usize = 0x80;
const LONG_NAME_AT: usize = 0x80;
const PUBLISHER_AT: usize = 0x180;
const LANGUAGES: usize = 16;
pub(crate) const ENGLISH: usize = 1;
/// The slots in use, by their language's code.
const CODES: [&str; 12] = ["JA", "EN", "FR", "DE", "IT", "ES", "ZH", "KO", "NL", "PT", "RU", "TW"];
/// One age byte per rating board, after the titles.
const RATINGS_AT: usize = 0x2008;
/// After the titles and the ratings.
const REGION_AT: usize = 0x2018;
const MATCHMAKER_AT: usize = 0x201C;
const MATCHMAKER_BITS_AT: usize = 0x2020;
const FLAGS_AT: usize = 0x2028;
/// Minor, then major.
const EULA_AT: usize = 0x202C;
const STREETPASS_AT: usize = 0x2034;
/// An age byte: in use, pending, unrestricted, then the age.
const RATING_ON: u8 = 0x80;
const RATING_PENDING: u8 = 0x40;
const RATING_ALL_AGES: u8 = 0x20;
const RATING_AGE: u8 = 0x1F;
const SMALL_AT: usize = 0x2040;
const LARGE_AT: usize = 0x24C0;
/// Pixels on a tile's side.
const TILE: usize = 8;

/// What a title is called, and where it is sold.
pub struct Names {
    pub name: String,
    pub long_name: String,
    pub publisher: String,
    /// Bits of the regions it is locked to; see `region`.
    pub region: u32,
}

/// A board that rates games for an age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    Cero,
    Esrb,
    Usk,
    PegiGen,
    PegiPrt,
    PegiBbfc,
    Cob,
    Grb,
    Cgsrr,
}

impl Board {
    /// By the slot of its age byte.
    const SLOTS: [(usize, Board); 9] = [
        (0, Board::Cero),
        (1, Board::Esrb),
        (3, Board::Usk),
        (4, Board::PegiGen),
        (6, Board::PegiPrt),
        (7, Board::PegiBbfc),
        (8, Board::Cob),
        (9, Board::Grb),
        (10, Board::Cgsrr),
    ];

    /// Its own name, the same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Board::Cero => "CERO",
            Board::Esrb => "ESRB",
            Board::Usk => "USK",
            Board::PegiGen => "PEGI",
            Board::PegiPrt => "PEGI PRT",
            Board::PegiBbfc => "BBFC",
            Board::Cob => "COB",
            Board::Grb => "GRB",
            Board::Cgsrr => "CGSRR",
        }
    }
}

/// What a board says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    From(u8),
    AllAges,
    Pending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rating {
    pub board: Board,
    pub age: Age,
}

/// A setting in the icon file's flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// Listed on the HOME Menu.
    Visible,
    AutoBoot,
    Uses3d,
    NeedsEula,
    AutoSave,
    ExtendedBanner,
    RatingRequired,
    UsesSaveData,
    RecordsUsage,
    NoSaveBackups,
    New3dsOnly,
}

impl Flag {
    /// In bit order, with their bits.
    pub const ALL: [(u32, Flag); 11] = [
        (0x0001, Flag::Visible),
        (0x0002, Flag::AutoBoot),
        (0x0004, Flag::Uses3d),
        (0x0008, Flag::NeedsEula),
        (0x0010, Flag::AutoSave),
        (0x0020, Flag::ExtendedBanner),
        (0x0040, Flag::RatingRequired),
        (0x0080, Flag::UsesSaveData),
        (0x0100, Flag::RecordsUsage),
        (0x0400, Flag::NoSaveBackups),
        (0x1000, Flag::New3dsOnly),
    ];
}

/// Everything the icon file says, its icons aside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub short_name: String,
    pub long_name: String,
    pub publisher: String,
    /// Bits of the regions it is locked to; see `region`.
    pub region: u32,
    pub ratings: Vec<Rating>,
    pub flags: Vec<Flag>,
    pub eula: Eula,
    /// Zero without StreetPass.
    pub streetpass: u32,
    pub matchmaker: u32,
    pub matchmaker_bits: u64,
    /// Short names that differ from `short_name`.
    pub translations: Vec<Translation>,
}

/// A name the icon file gives in other languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    /// Language codes, such as `FR`, in slot order.
    pub codes: Vec<&'static str>,
    pub name: String,
}

/// The EULA version a title asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Eula {
    pub major: u8,
    pub minor: u8,
}

/// The icon file's two icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconSize {
    /// 24 pixels square.
    Small,
    /// 48 pixels square.
    Large,
}

impl IconSize {
    fn side(self) -> usize {
        match self {
            IconSize::Small => 24,
            IconSize::Large => 48,
        }
    }

    fn bytes(self) -> Range<usize> {
        match self {
            IconSize::Small => SMALL_AT..LARGE_AT,
            IconSize::Large => LARGE_AT..SIZE,
        }
    }
}

fn is_smdh(bytes: &[u8]) -> bool {
    bytes.len() >= SIZE && bytes.starts_with(MAGIC)
}

fn text(bytes: &[u8]) -> String {
    let units: Vec<u16> =
        bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units).replace('\n', " ").trim().to_string()
}

/// Icons are 8 by 8 tiles in Z order.
#[optimize(speed)]
fn untile(data: &[u8], side: usize) -> Vec<u16> {
    let mut out = vec![0u16; side * side];
    let mut pixels = data.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair));
    for tile_y in (0..side).step_by(TILE) {
        for tile_x in (0..side).step_by(TILE) {
            for morton in 0..TILE * TILE {
                let x = (morton & 1) | ((morton >> 1) & 2) | ((morton >> 2) & 4);
                let y = ((morton >> 1) & 1) | ((morton >> 2) & 2) | ((morton >> 3) & 4);
                out[(tile_y + y) * side + tile_x + x] = pixels.next().unwrap_or(0);
            }
        }
    }
    out
}

/// Short name, long name and publisher in `language`'s slot.
fn slot(bytes: &[u8], language: usize) -> [String; 3] {
    let at = TITLES_AT + language.min(LANGUAGES - 1) * TITLE_BYTES;
    let part = |from: usize, to: usize| text(&bytes[at + from..at + to]);
    [part(0, SHORT_NAME_BYTES), part(LONG_NAME_AT, PUBLISHER_AT), part(PUBLISHER_AT, TITLE_BYTES)]
}

/// `language`'s slot, else English when it has no name.
fn named_slot(bytes: &[u8], language: usize) -> [String; 3] {
    let found = slot(bytes, language);
    if found[0].is_empty() { slot(bytes, ENGLISH) } else { found }
}

/// Each other short name once, with its languages.
fn translations(bytes: &[u8], shown: &str) -> Vec<Translation> {
    let mut found: Vec<Translation> = Vec::new();
    for (language, code) in CODES.iter().enumerate() {
        let [name, ..] = slot(bytes, language);
        if name.is_empty() || name == shown {
            continue;
        }
        match found.iter_mut().find(|known| known.name == name) {
            Some(known) => known.codes.push(code),
            None => found.push(Translation { codes: vec![code], name }),
        }
    }
    found
}

/// The icon file at `at` in `file`.
pub fn read_at(file: &mut dyn FileRead, at: u64) -> io::Result<Vec<u8>> {
    let mut icon = vec![0u8; SIZE];
    read_exact_at(file, at, &mut icon)?;
    Ok(icon)
}

/// The names in `language`, else in English.
pub fn names(bytes: &[u8], language: usize) -> Option<Names> {
    if !is_smdh(bytes) {
        return None;
    }
    let [name, long_name, publisher] = named_slot(bytes, language);
    Some(Names { name, long_name, publisher, region: u32_le(bytes, REGION_AT)? })
}

/// What a board's age byte says, when it rates.
fn age(byte: u8) -> Option<Age> {
    match byte {
        _ if byte & RATING_ON == 0 => None,
        _ if byte & RATING_PENDING != 0 => Some(Age::Pending),
        _ if byte & RATING_ALL_AGES != 0 => Some(Age::AllAges),
        _ => Some(Age::From(byte & RATING_AGE)),
    }
}

/// The names in `language`, else English, and every setting.
pub fn details(bytes: &[u8], language: usize) -> Option<Details> {
    if !is_smdh(bytes) {
        return None;
    }
    let [short_name, long_name, publisher] = named_slot(bytes, language);
    let rating = |&(slot, board): &(usize, Board)| age(bytes[RATINGS_AT + slot]).map(|age| Rating { board, age });
    let flags = u32_le(bytes, FLAGS_AT)?;
    let eula = u16_le(bytes, EULA_AT)?.to_le_bytes();
    let bits = bytes.get(MATCHMAKER_BITS_AT..MATCHMAKER_BITS_AT + 8)?.try_into().ok().map(u64::from_le_bytes)?;
    Some(Details {
        translations: translations(bytes, &short_name),
        short_name,
        long_name,
        publisher,
        region: u32_le(bytes, REGION_AT)?,
        ratings: Board::SLOTS.iter().filter_map(rating).collect(),
        flags: Flag::ALL.iter().filter(|(bit, _)| flags & bit != 0).map(|(_, flag)| *flag).collect(),
        eula: Eula { major: eula[1], minor: eula[0] },
        streetpass: u32_le(bytes, STREETPASS_AT)?,
        matchmaker: u32_le(bytes, MATCHMAKER_AT)?,
        matchmaker_bits: bits,
    })
}

/// One icon, RGB565 and row by row.
pub fn icon(bytes: &[u8], size: IconSize) -> Option<Vec<u16>> {
    is_smdh(bytes).then(|| untile(&bytes[size.bytes()], size.side()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, text: &str) {
        for (i, unit) in text.encode_utf16().enumerate() {
            bytes[at + i * 2..at + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }

    #[test]
    fn names_fall_back_to_english_and_icons_untile() {
        let mut bytes = vec![0u8; SIZE];
        bytes[..4].copy_from_slice(MAGIC);
        put(&mut bytes, TITLES_AT + TITLE_BYTES, "Game\nName");
        put(&mut bytes, TITLES_AT + TITLE_BYTES + PUBLISHER_AT, "Maker");
        // Tile pixels 3 and 4 sit at (1,1) and (2,0).
        bytes[LARGE_AT + 6..LARGE_AT + 8].copy_from_slice(&0x1234u16.to_le_bytes());
        bytes[LARGE_AT + 8..LARGE_AT + 10].copy_from_slice(&0x5678u16.to_le_bytes());
        // The second tile starts at x 8.
        bytes[LARGE_AT + 128..LARGE_AT + 130].copy_from_slice(&0x9ABCu16.to_le_bytes());
        bytes[REGION_AT..REGION_AT + 4].copy_from_slice(&0x0Cu32.to_le_bytes());
        let found = names(&bytes, 5).unwrap();
        assert_eq!(found.region, 0x0C);
        assert_eq!((found.name.as_str(), found.publisher.as_str()), ("Game Name", "Maker"));
        assert_eq!(found.long_name, "");
        let large = icon(&bytes, IconSize::Large).unwrap();
        assert_eq!((large[48 + 1], large[2], large[8]), (0x1234, 0x5678, 0x9ABC));
        assert_eq!(icon(&bytes, IconSize::Small).map(|small| small.len()), Some(24 * 24));
        assert!(names(&bytes[..100], 1).is_none() && icon(&bytes[..100], IconSize::Small).is_none());
    }

    #[test]
    fn the_long_name_comes_from_the_names_slot_and_falls_back_with_it() {
        let mut bytes = vec![0u8; SIZE];
        bytes[..4].copy_from_slice(MAGIC);
        let slot = |language: usize| TITLES_AT + language * TITLE_BYTES;
        put(&mut bytes, slot(ENGLISH), "Orbit");
        put(&mut bytes, slot(ENGLISH) + LONG_NAME_AT, "A notebook\nfor ideas");
        put(&mut bytes, slot(2), "Orbite");
        let long = |language| names(&bytes, language).map(|found| (found.name, found.long_name));
        let pair = |name: &str, long: &str| Some((name.to_string(), long.to_string()));
        assert_eq!(long(ENGLISH), pair("Orbit", "A notebook for ideas"));
        // A named slot keeps its own long name.
        assert_eq!(long(2), pair("Orbite", ""));
        // A slot without a name is English whole.
        assert_eq!(long(5), pair("Orbit", "A notebook for ideas"));
    }

    #[test]
    fn details_read_names_ratings_flags_and_ids() {
        let mut bytes = vec![0u8; SIZE];
        bytes[..4].copy_from_slice(MAGIC);
        let french = TITLES_AT + 2 * TITLE_BYTES;
        put(&mut bytes, french, "Jeu");
        put(&mut bytes, french + LONG_NAME_AT, "Jeu complet");
        put(&mut bytes, french + PUBLISHER_AT, "Éditeur SA");
        bytes[RATINGS_AT] = RATING_ON | 0x0C;
        bytes[RATINGS_AT + 1] = RATING_ON | RATING_PENDING;
        bytes[RATINGS_AT + 4] = RATING_ON | RATING_ALL_AGES;
        bytes[RATINGS_AT + 3] = 16;
        bytes[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&0x1085u32.to_le_bytes());
        bytes[EULA_AT..EULA_AT + 2].copy_from_slice(&[3, 1]);
        bytes[STREETPASS_AT..STREETPASS_AT + 4].copy_from_slice(&0x0012_6300u32.to_le_bytes());
        bytes[MATCHMAKER_AT..MATCHMAKER_AT + 4].copy_from_slice(&0xABCDu32.to_le_bytes());
        bytes[MATCHMAKER_BITS_AT..MATCHMAKER_BITS_AT + 8].copy_from_slice(&0x0123_4567_89AB_CDEFu64.to_le_bytes());
        let found = details(&bytes, 2).unwrap();
        let names = [found.short_name.as_str(), found.long_name.as_str(), found.publisher.as_str()];
        assert_eq!(names, ["Jeu", "Jeu complet", "Éditeur SA"]);
        let rated = |board, age| Rating { board, age };
        let expected = [rated(Board::Cero, Age::From(12)), rated(Board::Esrb, Age::Pending)];
        assert_eq!(found.ratings, [expected[0], expected[1], rated(Board::PegiGen, Age::AllAges)]);
        assert_eq!(found.flags, [Flag::Visible, Flag::Uses3d, Flag::UsesSaveData, Flag::New3dsOnly]);
        assert_eq!((found.eula, found.streetpass), (Eula { major: 1, minor: 3 }, 0x0012_6300));
        assert_eq!((found.matchmaker, found.matchmaker_bits), (0xABCD, 0x0123_4567_89AB_CDEF));
        assert_eq!(details(&bytes, 5).unwrap().short_name, "");
        assert!(details(&bytes[..100], 1).is_none());
    }

    #[test]
    fn other_names_come_once_with_their_languages() {
        let mut bytes = vec![0u8; SIZE];
        bytes[..4].copy_from_slice(MAGIC);
        let name_at = |language: usize| TITLES_AT + language * TITLE_BYTES;
        for (language, name) in [(1, "Harbor Moon"), (2, "Harbor Lune"), (3, "Harbor Mond"), (4, "Harbor Luna")] {
            put(&mut bytes, name_at(language), name);
        }
        put(&mut bytes, name_at(5), "Harbor Luna");
        put(&mut bytes, name_at(8), "Harbor Moon");
        let found = details(&bytes, 1).unwrap().translations;
        let shown: Vec<(String, &str)> =
            found.iter().map(|translation| (translation.codes.join(", "), translation.name.as_str())).collect();
        let expected =
            [("FR".to_string(), "Harbor Lune"), ("DE".into(), "Harbor Mond"), ("IT, ES".into(), "Harbor Luna")];
        assert_eq!(shown, expected);
        assert!(details(&bytes, 2).unwrap().translations.iter().any(|translation| translation.codes == ["EN", "NL"]));
    }
}
