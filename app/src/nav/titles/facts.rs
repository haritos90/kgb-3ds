//! Properties facts from icon files, DS banners and tables.

use server::banner;
use server::catalog::{Feature, Genre, Platform, Store};
use server::region;
use server::smdh::{Age, Details, Flag};
use server::titles::title_type::TitleType;
use ui::Label;
use ui::model::Pair;
use ui::screens;

use super::panel::{NONE, PENDING, fact};
use crate::language;

/// What the icon file or DS banner gave so far.
#[derive(Clone, Copy)]
pub(super) enum Found<'a> {
    Reading,
    /// The row has none, or it was unreadable.
    Absent,
    Icon(&'a Details),
    /// A DSiWare title's names.
    Banner(&'a banner::Names),
}

fn flag_label(flag: Flag) -> Label {
    match flag {
        Flag::Visible => Label::FlagHomeMenu,
        Flag::AutoBoot => Label::FlagAutoBoot,
        Flag::Uses3d => Label::Flag3d,
        Flag::NeedsEula => Label::FlagEula,
        Flag::AutoSave => Label::FlagAutosave,
        Flag::ExtendedBanner => Label::FlagExtendedBanner,
        Flag::RatingRequired => Label::FlagRatingsRequired,
        Flag::UsesSaveData => Label::FlagSaveData,
        Flag::RecordsUsage => Label::FlagUsageRecord,
        Flag::NoSaveBackups => Label::FlagNoSaveBackups,
        Flag::New3dsOnly => Label::FlagNew3ds,
    }
}

/// Items joined by commas; a dash for none.
pub(super) fn listed(items: &[String]) -> String {
    if items.is_empty() { NONE.to_string() } else { language::current().join(Label::ListPair, items) }
}

/// A value from the icon file: pending, absent or `value`.
fn read_value(found: Found, value: impl Fn(&Details) -> String) -> String {
    match found {
        Found::Reading => PENDING.to_string(),
        Found::Absent | Found::Banner(_) => NONE.to_string(),
        Found::Icon(details) => value(details),
    }
}

/// `text`, a dash when empty.
fn or_none(text: &str) -> String {
    if text.is_empty() { NONE.to_string() } else { text.to_string() }
}

/// Eight hex digits, a dash for zero.
fn hex(id: u32) -> String {
    if id == 0 { NONE.to_string() } else { format!("{id:08X}") }
}

/// The icon file's or banner's names; other languages' after.
pub(super) fn names(details: Found) -> Vec<Pair> {
    if let Found::Banner(banner) = details {
        return vec![
            fact(Label::FactShortName, or_none(&banner.short_name)),
            fact(Label::FactLongName, or_none(&banner.name)),
            fact(Label::FactPublisher, or_none(&banner.publisher)),
        ];
    }
    let own = [
        fact(Label::FactShortName, read_value(details, |found| found.short_name.clone())),
        fact(Label::FactLongName, read_value(details, |found| found.long_name.clone())),
        fact(Label::FactPublisher, read_value(details, |found| found.publisher.clone())),
    ];
    let translations = match details {
        Found::Icon(found) => found.translations.as_slice(),
        Found::Reading | Found::Absent | Found::Banner(_) => &[],
    };
    // Names the font cannot draw would read as question marks.
    let others = translations.iter().filter(|other| screens::is_drawable(&other.name));
    let codes = |codes: &[_]| language::current().join(Label::ListPair, codes);
    own.into_iter().chain(others.map(|other| Pair::new(codes(&other.codes), other.name.clone()))).collect()
}

/// Region, ratings, flags, EULA, StreetPass and matchmaker.
pub(super) fn settings(details: Found, product: Option<&str>) -> Vec<Pair> {
    let region = |found: &Details| {
        region::label(Some(found.region), product).unwrap_or_else(|| language::string(Label::ValueRegionFree))
    };
    let age = |age: Age| match age {
        Age::From(years) => years.to_string(),
        Age::AllAges => language::string(Label::ValueAllAges),
        Age::Pending => language::string(Label::ValuePending),
    };
    let ratings = |found: &Details| {
        let rated: Vec<String> = found
            .ratings
            .iter()
            .map(|rating| language::fill(Label::ValueRating, &[rating.board.name(), &age(rating.age)]))
            .collect();
        listed(&rated)
    };
    let flags = |found: &Details| {
        let set: Vec<String> = found.flags.iter().map(|flag| language::string(flag_label(*flag))).collect();
        listed(&set)
    };
    let matchmaker = |found: &Details| match (found.matchmaker, found.matchmaker_bits) {
        (0, 0) => NONE.to_string(),
        (id, bits) => language::fill(Label::FilesSummary, &[&format!("{id:08X}"), &format!("{bits:016X}")]),
    };
    vec![
        fact(Label::FactRegion, read_value(details, region)),
        fact(Label::FactRatings, read_value(details, ratings)),
        fact(Label::FactFlags, read_value(details, flags)),
        fact(Label::FactEula, read_value(details, |found| format!("{}.{}", found.eula.major, found.eula.minor))),
        fact(Label::FactStreetpass, read_value(details, |found| hex(found.streetpass))),
        fact(Label::FactMatchmaker, read_value(details, matchmaker)),
    ]
}

/// A DSiWare title's region, from its product code alone.
pub(super) fn banner_settings(product: Option<&str>) -> Vec<Pair> {
    vec![fact(Label::FactRegion, region::label(None, product).unwrap_or_else(|| NONE.to_string()))]
}

pub(super) fn type_label(title_type: TitleType) -> Label {
    match title_type {
        TitleType::Game => Label::TitleTypeGame,
        TitleType::DsiWare => Label::TitleTypeDsiware,
        TitleType::Homebrew => Label::TitleTypeHomebrew,
        TitleType::System => Label::TitleTypeSystem,
        TitleType::GameCard => Label::TitleTypeGameCard,
        TitleType::VirtualConsole => Label::TitleTypeVirtualConsole,
        TitleType::Demo => Label::TitleTypeDemo,
        TitleType::Update => Label::TitleTypeUpdate,
        TitleType::Dlc => Label::TitleTypeDlc,
        TitleType::DsGame => Label::TitleTypeDsGame,
        TitleType::GbaGame => Label::TitleTypeGbaGame,
        TitleType::RetroGame => Label::TitleTypeRetroGame,
    }
}

pub(super) fn genre_label(genre: Genre) -> Label {
    match genre {
        Genre::Action => Label::GenreAction,
        Genre::Adventure => Label::GenreAdventure,
        Genre::Arcade => Label::GenreArcade,
        Genre::Board => Label::GenreBoard,
        Genre::Communication => Label::GenreCommunication,
        Genre::Education => Label::GenreEducation,
        Genre::Fighting => Label::GenreFighting,
        Genre::Lifestyle => Label::GenreLifestyle,
        Genre::Multiplayer => Label::GenreMultiplayer,
        Genre::Music => Label::GenreMusic,
        Genre::Party => Label::GenreParty,
        Genre::Platformer => Label::GenrePlatformer,
        Genre::Puzzle => Label::GenrePuzzle,
        Genre::Racing => Label::GenreRacing,
        Genre::RolePlaying => Label::GenreRolePlaying,
        Genre::Shooter => Label::GenreShooter,
        Genre::Simulation => Label::GenreSimulation,
        Genre::Sports => Label::GenreSports,
        Genre::Strategy => Label::GenreStrategy,
        Genre::Training => Label::GenreTraining,
        Genre::Utility => Label::GenreUtility,
    }
}

fn feature_label(feature: Feature) -> Label {
    match feature {
        Feature::Online => Label::FeatureOnline,
        Feature::OnlineOnly => Label::FeatureOnlineOnly,
        Feature::Local => Label::FeatureLocal,
        Feature::DownloadPlay => Label::FeatureDownloadPlay,
        Feature::StreetPass => Label::FeatureStreetPass,
        Feature::SpotPass => Label::FeatureSpotPass,
        Feature::NintendoNetwork => Label::FeatureNintendoNetwork,
        Feature::Mii => Label::FeatureMii,
        Feature::Amiibo => Label::FeatureAmiibo,
        Feature::New3ds => Label::FeatureNew3ds,
        Feature::CirclePadPro => Label::FeatureCirclePadPro,
        Feature::DsWireless => Label::FeatureDsWireless,
        Feature::DsDownloadPlay => Label::FeatureDsDownloadPlay,
    }
}

/// The system a Virtual Console game is from, else none.
pub(super) fn system_label(platform: Platform) -> Option<Label> {
    match platform {
        Platform::Nes => Some(Label::PlatformNes),
        Platform::SuperNes => Some(Label::PlatformSuperNes),
        Platform::GameBoy => Some(Label::PlatformGameBoy),
        Platform::GameBoyColor => Some(Label::PlatformGameBoyColor),
        Platform::GameBoyAdvance => Some(Label::PlatformGameBoyAdvance),
        Platform::GameGear => Some(Label::PlatformGameGear),
        Platform::PcEngine => Some(Label::PlatformPcEngine),
        Platform::CardAndDownload | Platform::Card | Platform::Download => None,
    }
}

/// How it was sold, or for Virtual Console the system.
fn platform_fact(platform: Option<Platform>) -> Pair {
    let Some(platform) = platform else { return fact(Label::FactSoldAs, NONE) };
    if let Some(system) = system_label(platform) {
        return fact(Label::FactSystem, language::string(system));
    }
    let sold = match platform {
        Platform::CardAndDownload => Label::PlatformCardAndDownload,
        Platform::Card => Label::PlatformCard,
        _ => Label::PlatformDownload,
    };
    fact(Label::FactSoldAs, language::string(sold))
}

/// Genres, languages, features and platform, as the eShop lists them.
pub(super) fn store(store: Store) -> Vec<Pair> {
    let genres: Vec<String> = store.genres().map(|genre| language::string(genre_label(genre))).collect();
    let languages: Vec<String> = store.languages().map(str::to_string).collect();
    let features: Vec<String> = store.features().map(|feature| language::string(feature_label(feature))).collect();
    vec![
        fact(Label::FactGenre, listed(&genres)),
        fact(Label::FactLanguages, listed(&languages)),
        fact(Label::FactFeatures, listed(&features)),
        platform_fact(store.platform),
    ]
}

#[cfg(test)]
mod tests;
