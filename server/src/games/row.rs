//! One line of the games table, split into cells.

use std::borrow::Cow;

use super::game_type::{needs_new_3ds, settled};
use super::{Game, Query};
use crate::catalog::{Genre, Known, Listed, Platform, Store};
use crate::region;
use crate::store::words::{MOST_NAME_BYTES, is_hidden, named};
use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::version::Version;

/// Splits a line into cells.
const CELL_SEPARATOR: char = '\t';
/// What some editors put before a file's first line.
const BYTE_ORDER_MARK: char = '\u{FEFF}';
/// The header names of the cells read, in `Row::of` order.
const NEEDED: [&str; 11] =
    ["title", "kind", "update", "dlc", "released", "genres", "features", "languages", "platform", "name", "publisher"];
/// The product code's header name; the column may be missing.
const PRODUCT: &str = "product";
/// The place of a column the header lacks.
const ABSENT: u8 = u8::MAX;
/// The shortest row: ID, kind, separators, line end.
pub(super) const LINE_MIN_BYTES: usize = 16 + 4 + NEEDED.len();
/// Moves when a row's facts are told or packed anew.
const FACTS_MARK: u8 = 1;
/// Bytes keeping the cells' places, their count and the mark.
pub(super) const COLUMNS_BYTES: usize = NEEDED.len() + 3;
/// Packed facts: genre bits from 0, platform, kind, then region.
const PLATFORM_SHIFT: u32 = 21;
const PLATFORM_MASK: u32 = 0xF;
const KIND_SHIFT: u32 = 25;
const KIND_MASK: u32 = 0x7;
/// The kind packed for games that need a New 3DS.
const NEW_3DS_KIND: u32 = Listed::ALL.len() as u32;
const REGION_SHIFT: u32 = 28;
const REGION_MASK: u32 = 0xF;
/// The region number of copies sold for every region.
pub(super) const REGION_FREE: u8 = 8;
/// The most game code letters a key packs.
const GAME_KEY_BYTES: usize = 8;

const _: () = assert!(Genre::ALL.len() <= PLATFORM_SHIFT as usize);
const _: () = assert!(Platform::ALL.len() < PLATFORM_MASK as usize);
const _: () = assert!(NEW_3DS_KIND <= KIND_MASK);
const _: () = assert!(region::CODES.len() < REGION_FREE as usize && REGION_FREE as u32 <= REGION_MASK);

/// Where the needed cells sit in every row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Columns {
    /// Each needed cell's place, in `NEEDED` order.
    places: [u8; NEEDED.len()],
    /// The product code's place, else `ABSENT`.
    product: u8,
    /// The cells of each row.
    count: u8,
}

impl Columns {
    /// From the header line; none lacking a needed name.
    pub(super) fn of_header(line: &str) -> Option<Columns> {
        let names = || line.trim_start_matches(BYTE_ORDER_MARK).split(CELL_SEPARATOR);
        let count = u8::try_from(names().count()).ok()?;
        let place = |needed: &&str| names().position(|name| name == *needed).and_then(|at| u8::try_from(at).ok());
        let places: Vec<u8> = NEEDED.iter().map(place).collect::<Option<_>>()?;
        let product = place(&PRODUCT).unwrap_or(ABSENT);
        Some(Columns { places: places.try_into().ok()?, product, count })
    }

    pub(super) fn to_bytes(self) -> [u8; COLUMNS_BYTES] {
        let mut bytes = [FACTS_MARK; COLUMNS_BYTES];
        bytes[..NEEDED.len()].copy_from_slice(&self.places);
        bytes[NEEDED.len()..][..2].copy_from_slice(&[self.product, self.count]);
        bytes
    }

    pub(super) fn of_bytes(bytes: [u8; COLUMNS_BYTES]) -> Option<Columns> {
        let (places, rest) = bytes.split_first_chunk::<{ NEEDED.len() }>()?;
        let [product, count, mark] = <[u8; 3]>::try_from(rest).ok()?;
        let is_sane = places.iter().all(|place| *place < count) && (product == ABSENT || product < count);
        (is_sane && mark == FACTS_MARK).then_some(Columns { places: *places, product, count })
    }

    pub(super) fn has_product(self) -> bool {
        self.product != ABSENT
    }

    /// `line`'s needed cells and product; none if counts differ.
    #[optimize(speed)]
    fn cells(self, line: &str) -> Option<([&str; NEEDED.len()], &str)> {
        let (mut found, mut product) = ([""; NEEDED.len()], "");
        let mut count = 0;
        for (at, cell) in line.split(CELL_SEPARATOR).enumerate() {
            let slots = self.places.iter().zip(found.iter_mut());
            slots.filter(|(place, _)| usize::from(**place) == at).for_each(|(_, slot)| *slot = cell);
            product = if usize::from(self.product) == at { cell } else { product };
            count = at + 1;
        }
        (count == usize::from(self.count)).then_some((found, product))
    }
}

/// `cell` as lists show it; borrowed when that changes nothing.
#[optimize(speed)]
fn shown(cell: &str) -> Cow<'_, str> {
    let is_seen = |letter: char| !is_hidden(letter) && !matches!(letter, '\u{2028}' | '\u{2029}');
    let is_ready = cell.len() <= MOST_NAME_BYTES && cell.trim().len() == cell.len() && cell.chars().all(is_seen);
    if is_ready { Cow::Borrowed(cell) } else { Cow::Owned(named(cell)) }
}

/// A row read from one line; its texts borrow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row<'a> {
    pub(super) id: u64,
    pub(super) kind: Listed,
    pub(super) known: Known,
    /// Days from 1970.
    pub(super) released: Option<u16>,
    pub(super) store: Store,
    pub(super) name: Cow<'a, str>,
    pub(super) publisher: Cow<'a, str>,
    /// Empty without one.
    pub(super) product: &'a str,
}

impl<'a> Row<'a> {
    /// None to skip: bad text, cells, ID, kind or name.
    #[optimize(speed)]
    pub(super) fn of(line: &'a [u8], columns: Columns) -> Option<Row<'a>> {
        let line = std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line)).ok()?;
        let ([title, kind, update, dlc, released, genres, features, languages, platform, name, publisher], product) =
            columns.cells(line)?;
        let version =
            |cell: &str| Version::parse(cell).and_then(Version::to_title).filter(|packed| *packed != u16::MAX);
        let mut store = Store::of_keys(genres, features, languages, platform);
        let (kind, platform) = settled(Listed::of_key(kind)?, store.platform, product);
        store.platform = platform;
        Some(Row {
            id: title_id::parse(title)?,
            kind,
            known: Known { update: version(update), dlc: version(dlc) },
            released: released.parse().ok().filter(|days| *days != u16::MAX),
            store,
            name: Some(shown(name)).filter(|name| !name.is_empty())?,
            publisher: shown(publisher),
            product,
        })
    }

    /// Its genres, platform, kind and region, packed for the index.
    #[optimize(speed)]
    pub(super) fn facts(&self) -> u32 {
        let platform = self.store.platform.map_or(0, |platform| platform as u32 + 1);
        let is_new = self.kind == Listed::Game && needs_new_3ds(self.product);
        let kind = if is_new { NEW_3DS_KIND } else { self.kind as u32 };
        let named = || region::of_product_code(self.product).and_then(region_number).unwrap_or_default();
        let region = u32::from(if region::is_free(self.product) { REGION_FREE } else { named() });
        self.store.genre_bits() | platform << PLATFORM_SHIFT | kind << KIND_SHIFT | region << REGION_SHIFT
    }

    /// Its game code packed, alike across regions; 0 for none.
    pub(super) fn game_key(&self) -> u64 {
        let Some(code) = region::game_code(self.product) else { return 0 };
        let bytes = code.bytes().filter(|byte| *byte != b'-');
        if bytes.clone().count() > GAME_KEY_BYTES {
            return 0;
        }
        bytes.fold(0, |key, byte| key << 8 | u64::from(byte))
    }

    pub(super) fn game(&self) -> Game {
        Game {
            id: self.id,
            kind: self.kind,
            known: self.known,
            released: self.released.map(|days| u64::from(days) * DAY_SECONDS),
            store: self.store,
            name: self.name.to_string(),
            publisher: self.publisher.to_string(),
            product: self.product.to_string(),
            region: region::of_product_code(self.product),
        }
    }
}

/// A region code's number in packed facts; 0 is none.
pub(super) fn region_number(code: &str) -> Option<u8> {
    let at = region::CODES.iter().position(|known| *known == code)?;
    u8::try_from(at + 1).ok()
}

/// The region number in packed facts.
pub(super) fn region_of(facts: u32) -> u8 {
    (facts >> REGION_SHIFT & REGION_MASK) as u8
}

/// What a query keeps, as masks over packed facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Filter {
    kinds: u32,
    /// Bit 0 stands for rows without a platform.
    platforms: u32,
    /// Every one of these genres.
    genres: u32,
    /// Bit 0 stands for rows without a region.
    regions: u32,
}

impl Filter {
    pub(super) fn of(query: &Query) -> Filter {
        let all_if_none = |bits: u32| if bits == 0 { u32::MAX } else { bits };
        let bits_of = |kind: Listed| 1 << kind as u32 | u32::from(kind == Listed::Game) << NEW_3DS_KIND;
        let kinds = query.kinds.iter().fold(0, |bits, kind| bits | bits_of(*kind));
        let kinds = match query.needs_new_3ds {
            None => all_if_none(kinds),
            Some(true) => all_if_none(kinds) & (1 << NEW_3DS_KIND),
            Some(false) => all_if_none(kinds) & !(1 << NEW_3DS_KIND),
        };
        let platforms = query.platforms.iter().fold(0, |bits, platform| bits | 1 << (*platform as u32 + 1));
        let regions = query.regions.iter().filter_map(|code| region_number(code)).fold(0, |bits, at| bits | 1 << at);
        Filter {
            kinds,
            platforms: all_if_none(platforms),
            genres: query.genre.map_or(0, |genre| 1 << genre as u32),
            regions: if query.regions.is_empty() { u32::MAX } else { regions },
        }
    }

    #[optimize(speed)]
    pub(super) fn keeps(self, facts: u32) -> bool {
        let (kind, platform) = (facts >> KIND_SHIFT & KIND_MASK, facts >> PLATFORM_SHIFT & PLATFORM_MASK);
        let region = region_of(facts);
        self.kinds >> kind & 1 != 0
            && self.platforms >> platform & 1 != 0
            && self.regions >> region & 1 != 0
            && facts & self.genres == self.genres
    }
}
