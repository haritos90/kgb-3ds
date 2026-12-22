//! Each title's class, newest versions, release day and store data.

use crate::time::DAY_SECONDS;
use crate::title_id;
use crate::version::Version;

/// No version in the table.
const NONE: u16 = u16::MAX;
/// Joins the keys of one cell in the games table.
const KEY_SEPARATOR: char = '|';
/// Follows a count when a newer DLC exists.
const NEWER: char = '+';

/// The newest versions of the row at `row`.
pub(crate) struct Newest {
    row: u16,
    update: u16,
    dlc: u16,
}

// The rows and their store tables, from `build.rs`.
include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

const KIND_MASK: u8 = (1 << HIGH_SHIFT) - 1;

/// Who a title belongs to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Class {
    #[default]
    Game,
    System,
    Homebrew,
}

impl Class {
    /// The table decides; an unknown plain title is homebrew.
    pub(crate) fn of(listed: Option<Listed>, id: u64) -> Class {
        let high = title_id::high(id);
        match listed {
            _ if high == title_id::SYSTEM => Class::System,
            Some(_) => Class::Game,
            None if matches!(high, title_id::UPDATE | title_id::DLC) => Class::Game,
            None => Class::Homebrew,
        }
    }
}

/// What exists for a game besides the game.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Known {
    /// The newest update's version.
    pub update: Option<u16>,
    /// The newest DLC's version.
    pub dlc: Option<u16>,
}

/// The row of a title; bases match their high half.
fn row(id: u64) -> Option<usize> {
    let at = LOWS.binary_search(&title_id::low(id)).ok()?;
    let is_own = HIGHS.get(usize::from(CODES[at] >> HIGH_SHIFT)) == Some(&title_id::high(id));
    (is_own || listed(at) == Some(Listed::Addon)).then_some(at)
}

fn listed(at: usize) -> Option<Listed> {
    Listed::ALL.get(usize::from(CODES[at] & KIND_MASK)).copied()
}

/// What the table knows of `family`.
pub fn known(family: u64) -> Known {
    let some = |version: u16| Some(version).filter(|&version| version != NONE);
    let newest = |at: usize| {
        let at = u16::try_from(at).ok()?;
        NEWEST.binary_search_by_key(&at, |entry| entry.row).ok().map(|n| &NEWEST[n])
    };
    row(family).and_then(newest).map_or_else(Known::default, |n| Known { update: some(n.update), dlc: some(n.dlc) })
}

/// The member of `all` whose key in `keys` is `key`.
fn of_key<T: Copy>(all: &[T], keys: &[&str], key: &str) -> Option<T> {
    keys.iter().position(|known| *known == key).and_then(|at| all.get(at).copied())
}

/// Bits of the cell's keys `place` knows; others are skipped.
fn key_bits(cell: &str, place: impl Fn(&str) -> Option<usize>) -> u32 {
    cell.split(KEY_SEPARATOR).filter_map(place).fold(0, |bits, at| bits | 1 << at)
}

impl Listed {
    /// Its key in the games table, such as `virtual_console`.
    pub fn key(self) -> &'static str {
        KIND_KEYS[self as usize]
    }

    pub fn of_key(key: &str) -> Option<Listed> {
        of_key(&Listed::ALL, &KIND_KEYS, key)
    }
}

impl Genre {
    /// Its key in the games table, such as `rpg`.
    pub fn key(self) -> &'static str {
        GENRE_KEYS[self as usize]
    }

    pub fn of_key(key: &str) -> Option<Genre> {
        of_key(&Genre::ALL, &GENRE_KEYS, key)
    }
}

impl Platform {
    /// Its key in the games table, such as `card_download`.
    pub fn key(self) -> &'static str {
        PLATFORM_KEYS[self as usize]
    }

    pub fn of_key(key: &str) -> Option<Platform> {
        of_key(&Platform::ALL, &PLATFORM_KEYS, key)
    }
}

/// What the eShop says of a game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Store {
    genres: u32,
    features: u16,
    languages: u16,
    /// How it was sold, or its original system.
    pub platform: Option<Platform>,
}

/// The members of `all` whose bits are set in `bits`.
fn members<T: Copy>(all: &'static [T], bits: u32) -> impl Iterator<Item = T> {
    all.iter().enumerate().filter(move |(bit, _)| bits >> bit & 1 != 0).map(|(_, member)| *member)
}

impl Store {
    /// From a games table row's cells; unknown keys are skipped.
    pub(crate) fn of_keys(genres: &str, features: &str, languages: &str, platform: &str) -> Store {
        let known = |keys: &'static [&str]| move |key: &str| keys.iter().position(|known| *known == key);
        let language = |code: &str| LANGUAGE_CODES.iter().position(|known| known.eq_ignore_ascii_case(code));
        Store {
            genres: key_bits(genres, known(&GENRE_KEYS)),
            features: key_bits(features, known(&FEATURE_KEYS)) as u16,
            languages: key_bits(languages, language) as u16,
            platform: Platform::of_key(platform),
        }
    }

    /// The genres, a bit each in `Genre::ALL` order.
    pub(crate) fn genre_bits(self) -> u32 {
        self.genres
    }

    pub fn genres(self) -> impl Iterator<Item = Genre> {
        members(&Genre::ALL, self.genres)
    }

    pub fn features(self) -> impl Iterator<Item = Feature> {
        members(&Feature::ALL, u32::from(self.features))
    }

    /// Codes such as `EN`.
    pub fn languages(self) -> impl Iterator<Item = &'static str> {
        members(&LANGUAGE_CODES, u32::from(self.languages))
    }
}

/// `bits` wide from `shift` in `packed`.
fn field(packed: u32, shift: u32, bits: u32) -> usize {
    (packed >> shift & ((1 << bits) - 1)) as usize
}

/// The store data of `id`; none without a row.
pub fn store(id: u64) -> Option<Store> {
    let packed = *STORES.get(usize::from(*STORE.get(row(id)?)?))?;
    let (feature_shift, language_shift) = (GENRE_BITS, GENRE_BITS + FEATURE_BITS);
    let platform_shift = language_shift + LANGUAGE_BITS;
    let platform = (packed >> platform_shift).checked_sub(1).and_then(|at| Platform::ALL.get(at as usize));
    Some(Store {
        genres: *GENRE_SETS.get(field(packed, 0, GENRE_BITS))?,
        features: *FEATURE_SETS.get(field(packed, feature_shift, FEATURE_BITS))?,
        languages: *LANGUAGE_SETS.get(field(packed, language_shift, LANGUAGE_BITS))?,
        platform: platform.copied(),
    })
}

/// Seconds from 1970 to midnight of the release day.
pub fn released(id: u64) -> Option<u64> {
    let days = *RELEASED.get(row(id)?)?;
    (days != NONE).then(|| u64::from(days) * DAY_SECONDS)
}

/// The class of the title `id`, by the table.
pub fn class(id: u64) -> Class {
    Class::of(listed_as(id), id)
}

/// What the table's row says `id` is.
pub(crate) fn listed_as(id: u64) -> Option<Listed> {
    row(id).and_then(listed)
}

/// A system application the table has a row for.
pub fn is_system_app(id: u64) -> bool {
    title_id::high(id) == title_id::SYSTEM && row(id).is_some()
}

/// `installed/newest` when it fits, else the newest.
pub fn update_status(installed: Option<u16>, newest: u16, fits: impl Fn(&str) -> bool) -> String {
    let newest_text = Version::of_title(newest);
    let both = installed
        .filter(|&version| version < newest)
        .map(|older| format!("{}/{newest_text}", Version::of_title(older)));
    both.filter(|text| fits(text)).unwrap_or_else(|| newest_text.to_string())
}

/// The count, with a plus when a newer DLC exists.
pub fn dlc_status(count: String, installed: u16, newest: Option<u16>, fits: impl Fn(&str) -> bool) -> String {
    let marked = format!("{count}{NEWER}");
    if newest.is_some_and(|newest| installed < newest) && fits(&marked) { marked } else { count }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time;

    const KART_LISTED: u64 = 0x0004_0000_0003_0600;
    const PLAZA: u64 = 0x0004_0010_0002_1800;

    fn id_at(at: usize) -> u64 {
        title_id::with_high(u64::from(LOWS[at]), HIGHS[usize::from(CODES[at] >> HIGH_SHIFT)])
    }

    #[test]
    fn the_table_is_small_and_sorted() {
        let bytes = size_of_val(&LOWS) + size_of_val(&CODES) + size_of_val(&NEWEST);
        assert!(bytes < 64 * 1024, "{bytes} bytes");
        assert_eq!(LOWS.len(), CODES.len());
        assert_eq!(LOWS.len(), RELEASED.len());
        assert!(LOWS.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(NEWEST.windows(2).all(|pair| pair[0].row < pair[1].row));
        assert!(NEWEST.iter().all(|entry| entry.update != NONE || entry.dlc != NONE));
        assert!((0..LOWS.len()).all(|at| listed(at).is_some() && row(id_at(at)) == Some(at)));
    }

    #[test]
    fn a_listed_game_has_its_versions() {
        // Dash Karts 7 (Japan).
        assert_eq!(known(KART_LISTED).update, Some(3 << 10 | 5 << 4));
        assert!(NEWEST.iter().any(|newest| newest.update != NONE && newest.dlc != NONE));
        let only_dlc = NEWEST.iter().find(|entry| entry.update == NONE).map_or(0, |entry| usize::from(entry.row));
        let found = known(id_at(only_dlc));
        assert_eq!(found.update, None);
        assert!(found.dlc.is_some());
    }

    #[test]
    fn a_game_has_its_store_data() {
        // Dash Karts 7 (Europe).
        let kart = store(0x0004_0000_0003_0700).unwrap_or_default();
        assert_eq!(kart.genres().collect::<Vec<_>>(), [Genre::Party, Genre::Racing]);
        assert!(kart.features().any(|feature| feature == Feature::StreetPass));
        assert_eq!(kart.languages().collect::<Vec<_>>(), ["EN", "FR", "DE", "IT", "ES", "NL", "PT", "RU"]);
        assert_eq!(kart.platform, Some(Platform::CardAndDownload));
        assert_eq!(store(0x0004_0000_0FFF_FF00), None);
        // A base-less update has a row, no store data.
        assert_eq!(store(0x0004_000E_004C_5700), Some(Store::default()));
        let bytes = size_of_val(&STORE) + size_of_val(&STORES);
        let sets = size_of_val(&GENRE_SETS) + size_of_val(&FEATURE_SETS) + size_of_val(&LANGUAGE_SETS);
        assert!(bytes + sets < 32 * 1024, "{bytes} + {sets} bytes");
        assert_eq!(STORE.len(), LOWS.len());
    }

    #[test]
    fn a_virtual_console_game_names_its_system() {
        let first = |kind: Listed| (0..LOWS.len()).filter(move |&at| listed(at) == Some(kind));
        let systems = first(Listed::VirtualConsole).filter_map(|at| store(id_at(at))?.platform);
        assert!(systems.into_iter().any(|platform| platform == Platform::GameBoy));
    }

    #[test]
    fn a_game_has_its_release_day() {
        assert_eq!(released(KART_LISTED), time::parse_day("2012-11-01"));
        assert_eq!(released(0x0004_0000_0FFF_FF00), None);
        assert!((0..LOWS.len()).any(|at| RELEASED[at] == NONE && released(id_at(at)).is_none()));
    }

    #[test]
    fn a_dlc_at_version_zero_is_listed() {
        // Imagine Fashion Life (US): DLC 0.0.0, no update.
        assert_eq!(known(0x0004_0000_0004_7800), Known { update: None, dlc: Some(0) });
    }

    #[test]
    fn other_titles_know_nothing() {
        assert_eq!(known(0x0004_0000_0FFF_FF00), Known::default());
        assert_eq!(known(0x0004_8004_0003_0600), Known::default());
        assert_eq!(known(0x0004_000E_0003_0600), Known::default());
        assert_eq!(known(0), Known::default());
    }

    #[test]
    fn the_table_tells_games_system_apps_and_the_rest_apart() {
        assert_eq!(class(KART_LISTED), Class::Game);
        assert_eq!(class(PLAZA), Class::System);
        assert!(is_system_app(PLAZA) && !is_system_app(KART_LISTED));
        assert!(!is_system_app(0x0004_0010_0FFF_FF00) && is_system_app(0x0004_0010_0002_2800));
        // The Welcome amiibo update has a row but no base.
        assert_eq!(class(0x0004_000E_004C_5700), Class::Game);
        assert_eq!(class(0x0004_0000_004C_5700), Class::Game);
        assert_eq!(known(PLAZA).update, Some(14 << 10 | 6 << 4));
        // Virtual Console, DSiWare and demo.
        let first = |kind: Listed| (0..LOWS.len()).find(|&at| listed(at) == Some(kind));
        for kind in [Listed::VirtualConsole, Listed::DsiWare, Listed::Demo] {
            assert_eq!(class(id_at(first(kind).unwrap_or_default())), Class::Game, "{kind:?}");
        }
        assert_eq!(class(0x0004_0000_0FFF_FF00), Class::Homebrew);
        assert_eq!(class(0x0004_8004_0FFF_FF00), Class::Homebrew);
        assert_eq!(class(0x0004_000E_0FFF_FF00), Class::Game);
        assert_eq!(Class::of(None, 0x0004_0000_0000_0001), Class::Homebrew);
        assert_eq!(Class::of(Some(Listed::Addon), 0x0004_0010_0000_0001), Class::System);
        assert_eq!(Class::of(Some(Listed::DsiWare), 0), Class::Game);
    }

    #[test]
    fn an_update_shows_both_versions_only_when_they_fit() {
        let (old, new) = (1 << 10 | 1 << 4, 1 << 10 | 2 << 4);
        let room = |text: &str| text.chars().count() <= 11;
        let narrow = |text: &str| text.chars().count() <= 7;
        assert_eq!(update_status(Some(old), new, room), "1.1.0/1.2.0");
        assert_eq!(update_status(Some(old), new, narrow), "1.2.0");
        assert_eq!(update_status(None, new, room), "1.2.0");
        let (old, new) = (1 << 10 | 1 << 4 | 6, 1 << 10 | 1 << 4 | 7);
        assert_eq!(update_status(Some(old), new, narrow), "1.1.7");
        assert_eq!(update_status(Some(old), new, |_| true), "1.1.6/1.1.7");
        assert_eq!(update_status(Some(new), new, |_| true), "1.1.7");
    }

    #[test]
    fn an_older_dlc_adds_a_plus_when_it_fits() {
        let room = |text: &str| text.chars().count() <= 6;
        assert_eq!(dlc_status("12/12".into(), 0, Some(16), room), "12/12+");
        assert_eq!(dlc_status("12/12".into(), 0, Some(0), room), "12/12");
        assert_eq!(dlc_status("12/12".into(), 32, Some(16), room), "12/12");
        assert_eq!(dlc_status("12/12".into(), 0, None, room), "12/12");
        assert_eq!(dlc_status("12/12".into(), 0, Some(16), |text| text.len() <= 5), "12/12");
        assert_eq!(dlc_status("12/12".into(), 0, Some(16), |_| true), "12/12+");
    }
}
