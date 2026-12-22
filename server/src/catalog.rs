//! What the games table names: kinds, store data, versions.

use crate::title_id;
use crate::version::Version;

/// Joins the keys of one cell in the games table.
const KEY_SEPARATOR: char = '|';
/// Follows a count when a newer DLC exists.
const NEWER: char = '+';
/// StreetPass Mii Plaza in each region, by low half.
const PLAZAS: [u32; 4] = [0x0002_0800, 0x0002_1800, 0x0002_2800, 0x0002_7800];

/// An enum and its games table keys, in bit order.
macro_rules! keyed {
    ($(#[$doc:meta])* $name:ident, $keys:ident, { $($variant:ident = $key:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum $name {
            $($variant,)+
        }

        impl $name {
            pub const ALL: [$name; [$($key),+].len()] = [$($name::$variant),+];
        }

        static $keys: [&str; [$($key),+].len()] = [$($key),+];
    };
}

keyed!(
    /// What a title is; `Addon` rows have no base.
    Listed, KIND_KEYS, {
        Game = "game",
        VirtualConsole = "virtual_console",
        Demo = "demo",
        DsiWare = "dsiware",
        Addon = "addon",
    }
);

keyed!(Genre, GENRE_KEYS, {
    Action = "action",
    Adventure = "adventure",
    Arcade = "arcade",
    Board = "board",
    Communication = "communication",
    Education = "education",
    Fighting = "fighting",
    Lifestyle = "lifestyle",
    Multiplayer = "multiplayer",
    Music = "music",
    Party = "party",
    Platformer = "platformer",
    Puzzle = "puzzle",
    Racing = "racing",
    RolePlaying = "rpg",
    Shooter = "shooter",
    Simulation = "simulation",
    Sports = "sports",
    Strategy = "strategy",
    Training = "training",
    Utility = "utility",
});

keyed!(Feature, FEATURE_KEYS, {
    Online = "online",
    OnlineOnly = "online_only",
    Local = "local",
    DownloadPlay = "download_play",
    StreetPass = "streetpass",
    SpotPass = "spotpass",
    NintendoNetwork = "nintendo_network",
    Mii = "mii",
    Amiibo = "amiibo",
    New3ds = "new_3ds",
    CirclePadPro = "circle_pad_pro",
    DsWireless = "ds_wireless",
    DsDownloadPlay = "ds_download_play",
});

keyed!(
    /// How a game was sold, or its original system.
    Platform, PLATFORM_KEYS, {
        CardAndDownload = "card_download",
        Card = "card",
        Download = "download",
        Nes = "nes",
        SuperNes = "snes",
        GameBoy = "game_boy",
        GameBoyColor = "game_boy_color",
        GameBoyAdvance = "game_boy_advance",
        GameGear = "game_gear",
        PcEngine = "pc_engine",
    }
);

/// The table's language codes, in bit order.
static LANGUAGE_CODES: [&str; 11] = ["EN", "JA", "FR", "DE", "IT", "ES", "NL", "PT", "RU", "KO", "ZH"];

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

/// A system application listed beside the games.
pub fn is_system_app(id: u64) -> bool {
    title_id::high(id) == title_id::SYSTEM && PLAZAS.contains(&title_id::low(id))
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

    #[test]
    fn each_key_names_its_member_and_back() {
        assert!(Listed::ALL.iter().all(|kind| Listed::of_key(kind.key()) == Some(*kind)));
        assert!(Genre::ALL.iter().all(|genre| Genre::of_key(genre.key()) == Some(*genre)));
        assert!(Platform::ALL.iter().all(|platform| Platform::of_key(platform.key()) == Some(*platform)));
        assert_eq!((Genre::ALL.len(), Feature::ALL.len(), Platform::ALL.len()), (21, 13, 10));
        assert_eq!((Genre::RolePlaying.key(), Listed::of_key("tool")), ("rpg", None));
    }

    #[test]
    fn store_data_reads_its_keys_and_skips_others() {
        let store = Store::of_keys("party|racing|unheard", "streetpass|mii", "en|Fr|xx", "game_boy");
        assert_eq!(store.genres().collect::<Vec<_>>(), [Genre::Party, Genre::Racing]);
        assert_eq!(store.features().collect::<Vec<_>>(), [Feature::StreetPass, Feature::Mii]);
        assert_eq!(store.languages().collect::<Vec<_>>(), ["EN", "FR"]);
        assert_eq!(store.platform, Some(Platform::GameBoy));
        assert_eq!(Store::of_keys("", "", "", ""), Store::default());
    }

    #[test]
    fn a_class_follows_the_row_and_the_id() {
        assert_eq!(Class::of(None, 0x0004_0000_0000_0001), Class::Homebrew);
        assert_eq!(Class::of(None, 0x0004_8004_0FFF_FF00), Class::Homebrew);
        assert_eq!(Class::of(None, 0x0004_000E_0FFF_FF00), Class::Game);
        assert_eq!(Class::of(Some(Listed::Addon), 0x0004_0010_0000_0001), Class::System);
        assert_eq!(Class::of(Some(Listed::DsiWare), 0), Class::Game);
    }

    #[test]
    fn only_the_plazas_are_listed_system_apps() {
        let plazas = [0x0004_0010_0002_0800, 0x0004_0010_0002_1800, 0x0004_0010_0002_2800, 0x0004_0010_0002_7800];
        assert!(plazas.into_iter().all(is_system_app));
        assert!(!is_system_app(0x0004_0010_0002_1000) && !is_system_app(0x0004_000E_0002_1800));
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
