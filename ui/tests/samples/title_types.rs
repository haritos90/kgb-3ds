//! Each title type, and DSiWare homebrew named by its banner.

use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, FactGroup, Focus, List, TitleFilter, TitleLine, TitleList, Tone, Top, TopScreen,
};
use ui::screens::TITLE_LIST_ROWS;

use super::lists::{actions_hint, lone, pills_at, titles_bottom};
use super::title_pages::{group, properties_bottom, properties_top};
use super::title_table::{Card, panel, plain};
use super::titles::{brew, brews, bytes, fact, section};
use super::{MB, dates, own, text};

/// Shown for a value that does not apply.
const NONE: &str = "—";
/// The banner's name lines, joined, as the list names it.
const TWILIGHT: &str = "TWiLight Menu++ DS(i) menu";
const TWILIGHT_SHORT: &str = "TWiLight Menu++";
const TWILIGHT_PUBLISHER: &str = "RocketRobz";
const TWILIGHT_ID: &str = "0004800453524C41";
/// Read from its settings file; equals the table's latest.
const TWILIGHT_VERSION: &str = "27.25.1";
const TWILIGHT_BYTES: f64 = 0.9 * MB;
/// Its row among the homebrew, sorted by name.
const TWILIGHT_AT: usize = 7;
/// All, games, system and homebrew with TWiLight Menu++.
const COUNTS: [usize; 7] = [12, 2, 0, 0, 0, 1, 9];

/// The homebrew rows, TWiLight Menu++ among them.
fn homebrew_lines() -> Vec<TitleLine> {
    // Checkpoint is outdated twice; KGB unknown, TWiLight current.
    let tone = |i: usize| match i {
        1 | 2 => Tone::Warn,
        5 => Tone::Muted,
        _ => Tone::Plain,
    };
    let mut brews: Vec<TitleLine> = (brews().iter().enumerate())
        .map(|(i, (name, form, detail, amount))| {
            brew((i != 3).then_some(i as u32), name, *form, (detail, tone(i)), amount * MB)
        })
        .collect();
    let twilight = brew(Some(2), TWILIGHT, Label::FormApp, (TWILIGHT_VERSION, Tone::Plain), TWILIGHT_BYTES);
    brews.insert(TWILIGHT_AT, twilight);
    [section(Label::SectionHomebrew, COUNTS[6])].into_iter().chain(brews).collect()
}

/// The Homebrew filter, TWiLight Menu++ chosen.
fn dsiware_list() -> TopScreen {
    let lines = homebrew_lines();
    let (total, at) = (lines.len(), TWILIGHT_AT + 1);
    let first = total - TITLE_LIST_ROWS;
    let rows = lines.into_iter().skip(first).take(TITLE_LIST_ROWS).collect();
    let sizes: f64 = brews().iter().map(|(.., amount)| amount * MB).sum();
    let body = TitleList {
        search: String::new(),
        summary: bytes(sizes + TWILIGHT_BYTES),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::Homebrew,
        shift: pills_at(TitleFilter::Homebrew, &COUNTS),
        focus: Focus::None,
        counts: COUNTS,
        rows: List { rows, cursor: Some(at - first), first, total },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// Its card: its file's version, or what is wrong.
fn dsiware_card(state: Option<(Label, Tone)>) -> BottomScreen {
    let card = Card::new(CardType::Homebrew, TWILIGHT)
        .said(Attribute::Type, Label::TitleTypeHomebrew)
        .said(Attribute::Form, Label::FormTitleNand)
        .said(Attribute::Via, Label::ViaDsMode)
        .with(Attribute::Version, plain(if state.is_none() { TWILIGHT_VERSION } else { NONE }))
        .with(Attribute::Publisher, plain(TWILIGHT_PUBLISHER))
        .played(Some((2290, 211, "2026-11-26")));
    let card = match state {
        Some((label, tone)) => card.state(label, tone),
        None => card,
    };
    let position = format!("{} of {}", TWILIGHT_AT + 1, COUNTS[6]);
    titles_bottom(panel(card, TitleFilter::Homebrew, &position))
}

/// Its groups: the banner's names, its region by product code.
fn dsiware_groups() -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactShortName, TWILIGHT_SHORT),
        fact(Label::FactLongName, TWILIGHT),
        fact(Label::FactPublisher, TWILIGHT_PUBLISHER),
        fact(Label::FactType, &text(Label::TitleTypeDsiware)),
        fact(Label::FactTitleId, TWILIGHT_ID),
        fact(Label::FactProduct, NONE),
        fact(Label::FactVersion, TWILIGHT_VERSION),
        fact(Label::FactRegion, NONE),
    ];
    let package = vec![
        fact(Label::FactSize, &bytes(TWILIGHT_BYTES)),
        fact(Label::FactStorage, &text(Label::ValueNand)),
        fact(Label::FactInstalled, &format!("{}, 21:40", dates::full("2026-10-12"))),
        fact(Label::FilesPartBase, &bytes(TWILIGHT_BYTES)),
        fact(Label::FactContents, "1"),
        fact(Label::FactManual, NONE),
        fact(Label::FactDownloadPlay, NONE),
        fact(Label::FactTickets, "1"),
    ];
    let play = vec![
        fact(Label::FactSaveData, NONE),
        fact(Label::FactExtraData, NONE),
        fact(Label::FactScreenTime, "38h 10m"),
        fact(Label::FactLaunches, "211"),
        fact(Label::FactFirst, &dates::full("2025-01-14")),
        fact(Label::FactLast, &dates::full("2026-11-26")),
    ];
    let homebrew =
        vec![fact(Label::ReleaseLatest, "27.25.1"), fact(Label::ReleaseReleased, &dates::full("2026-10-13"))];
    vec![
        group(Label::GroupTitle, title),
        group(Label::GroupPackage, package),
        group(Label::GroupPlay, play),
        group(Label::GroupHomebrew, homebrew),
    ]
}

/// What a typed title's first page shows.
struct Typed<'a> {
    /// Name, full name and publisher; dashes without an icon file.
    names: [&'a str; 3],
    title_type: Label,
    id: &'a str,
    product: &'a str,
    version: &'a str,
    region: &'a str,
    /// Ratings, flags, EULA, StreetPass ID and matchmaker.
    settings: [&'a str; 5],
    /// Size, storage and the one part with its size.
    package: [(Label, &'a str); 3],
    /// Play or screen time, then launches.
    played: [(Label, &'a str); 2],
    /// Contents, manual and Download Play; dashes without the game.
    held: [&'a str; 3],
}

/// A title's groups as the app builds them for `typed`.
fn typed_groups(typed: &Typed) -> Vec<FactGroup> {
    let [name, full_name, publisher] = typed.names;
    let [ratings, flags, eula, streetpass, matchmaker] = typed.settings;
    let title = vec![
        fact(Label::FactShortName, name),
        fact(Label::FactLongName, full_name),
        fact(Label::FactPublisher, publisher),
        fact(Label::FactType, &text(typed.title_type)),
        fact(Label::FactTitleId, typed.id),
        fact(Label::FactProduct, typed.product),
        fact(Label::FactVersion, typed.version),
        fact(Label::FactRegion, typed.region),
        fact(Label::FactRatings, ratings),
        fact(Label::FactFlags, flags),
        fact(Label::FactEula, eula),
        fact(Label::FactStreetpass, streetpass),
        fact(Label::FactMatchmaker, matchmaker),
    ];
    let [(size, size_value), (storage, storage_value), (part, part_value)] = typed.package;
    let [contents, manual, download_play] = typed.held;
    let package = vec![
        fact(size, size_value),
        fact(storage, storage_value),
        fact(Label::FactInstalled, &format!("{}, 19:20", dates::full("2024-03-02"))),
        fact(part, part_value),
        fact(Label::FactContents, contents),
        fact(Label::FactManual, manual),
        fact(Label::FactDownloadPlay, download_play),
        fact(Label::FactTickets, "1"),
    ];
    let [(time, spent), (_, launches)] = typed.played;
    let (first, last) =
        if launches == NONE { (own(NONE), own(NONE)) } else { (dates::full("2024-03-02"), dates::full("2026-11-25")) };
    let play = vec![
        fact(Label::FactSaveData, NONE),
        fact(Label::FactExtraData, NONE),
        fact(time, spent),
        fact(Label::FactLaunches, launches),
        fact(Label::FactFirst, &first),
        fact(Label::FactLast, &last),
    ];
    let store = [Label::FactReleased, Label::FactGenre, Label::FactLanguages, Label::FactFeatures, Label::FactSoldAs];
    let store = store.into_iter().chain([Label::FactLatestUpdate, Label::FactLatestDlc]).map(|label| fact(label, NONE));
    vec![
        group(Label::GroupTitle, title),
        group(Label::GroupPackage, package),
        group(Label::GroupPlay, play),
        group(Label::GroupStore, store.collect()),
    ]
}

const ABSENT: [&str; 3] = [NONE; 3];
const NO_SETTINGS: [&str; 5] = [NONE; 5];
const NINTENDO_SETTINGS: [&str; 5] = ["PEGI 3", "HOME Menu, Save data, Usage record", "1.0", NONE, NONE];
const SD: (Label, &str) = (Label::FactStorage, "SD card");
const NEVER: [(Label, &str); 2] = [(Label::FactPlayTime, NONE), (Label::FactLaunches, NONE)];
const HELD: [&str; 3] = ["2", "1.2 MB", NONE];

/// A title of each type the table or media tell.
fn typed() -> [(&'static str, Typed<'static>); 6] {
    [
        (
            "titles-properties-system",
            Typed {
                names: ["Neighborhood Plaza", "Neighborhood Plaza", "Nintendo"],
                title_type: Label::TitleTypeSystem,
                id: "0004001000022800",
                product: "CTR-N-HACP",
                version: "6.0.0",
                region: "EUR",
                settings: NINTENDO_SETTINGS,
                package: [
                    (Label::FactSize, "41.0 MB"),
                    (Label::FactStorage, "NAND"),
                    (Label::FilesPartBase, "13.6 MB"),
                ],
                played: [(Label::FactScreenTime, "12h 5m"), (Label::FactLaunches, "58")],
                held: HELD,
            },
        ),
        (
            "titles-properties-card",
            Typed {
                names: ["Island Villa: New Day", "Island Villa: New Day", "Nintendo"],
                title_type: Label::TitleTypeGameCard,
                id: "0004000000086300",
                product: "CTR-P-EGDE",
                version: "0.0.0",
                region: "USA",
                settings: NINTENDO_SETTINGS,
                package: [
                    (Label::FactSize, "1.7 GB"),
                    (Label::FactStorage, "Game card"),
                    (Label::FilesPartBase, "1.6 GB"),
                ],
                played: [(Label::FactPlayTime, "20h 10m"), (Label::FactLaunches, "96")],
                held: HELD,
            },
        ),
        (
            "titles-properties-console",
            Typed {
                names: ["Super Jumper Land", "Super Jumper Land", "Nintendo"],
                title_type: Label::TitleTypeVirtualConsole,
                id: "0004000000040800",
                product: "CTR-N-RAAE",
                version: "0.0.0",
                region: "USA",
                settings: NINTENDO_SETTINGS,
                package: [(Label::FactSize, "4.2 MB"), SD, (Label::FilesPartBase, "4.2 MB")],
                played: [(Label::FactPlayTime, "1h 2m"), (Label::FactLaunches, "7")],
                held: HELD,
            },
        ),
        (
            "titles-properties-demo",
            Typed {
                names: ["Skyglider Resort", "Skyglider Resort Demo", "Nintendo"],
                title_type: Label::TitleTypeDemo,
                id: "0004000000038100",
                product: "CTR-N-AWAE",
                version: "0.0.0",
                region: "USA",
                settings: NINTENDO_SETTINGS,
                package: [(Label::FactSize, "38.2 MB"), SD, (Label::FilesPartBase, "38.2 MB")],
                played: NEVER,
                held: HELD,
            },
        ),
        (
            "titles-properties-update",
            Typed {
                names: ABSENT,
                title_type: Label::TitleTypeUpdate,
                id: "0004000E004C5700",
                product: "CTR-U-EAAE",
                version: "1.5.0",
                region: NONE,
                settings: NO_SETTINGS,
                package: [(Label::FactSize, "52.4 MB"), SD, (Label::FilesPartUpdate, "1.5.0 · 52.4 MB")],
                played: NEVER,
                held: [NONE; 3],
            },
        ),
        (
            "titles-properties-dlc",
            Typed {
                names: ABSENT,
                title_type: Label::TitleTypeDlc,
                id: "0004008C00126300",
                product: "CTR-M-BFGE",
                version: "1.0.0",
                region: NONE,
                settings: NO_SETTINGS,
                package: [(Label::FactSize, "12.7 MB"), SD, (Label::FilesPartDlc, "12 items · 12.7 MB")],
                played: NEVER,
                held: [NONE; 3],
            },
        ),
    ]
}

/// A Virtual Console title's Details at their end: its system.
fn console_end(console: &Typed) -> TopScreen {
    let mut groups = typed_groups(console);
    let sold = text(Label::FactSoldAs);
    let facts = groups.iter_mut().flat_map(|group| group.facts.iter_mut()).filter(|pair| pair.label == sold);
    facts.for_each(|pair| *pair = fact(Label::FactSystem, &text(Label::PlatformGameBoyColor)));
    properties_top(&groups, usize::MAX)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let typed = typed();
    let console = typed.iter().find(|(name, _)| *name == "titles-properties-console");
    let end = console.map(|(_, console)| ("titles-properties-console-end", console_end(console)));
    let types = typed.iter().map(|(name, typed)| (*name, properties_top(&typed_groups(typed), 0)));
    let dsiware = [
        ("titles-list-dsiware", dsiware_list()),
        ("titles-properties-dsiware", properties_top(&dsiware_groups(), 0)),
        ("titles-properties-dsiware-end", properties_top(&dsiware_groups(), usize::MAX)),
    ];
    dsiware.into_iter().chain(types).chain(end).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let groups = dsiware_groups();
    vec![
        ("titles-panel-dsiware", dsiware_card(None)),
        ("titles-panel-dsiware-no-files", dsiware_card(Some((Label::StoreStandingNoFiles, Tone::Warn)))),
        ("titles-panel-dsiware-files-unread", dsiware_card(Some((Label::TitleFilesUnread, Tone::Muted)))),
        ("titles-properties-dsiware", properties_bottom(TWILIGHT, TWILIGHT_PUBLISHER, Some(2), &groups)),
    ]
}
