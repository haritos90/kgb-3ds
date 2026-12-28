//! The Games section: the games table, its cards and Details.

use ui::lang::Label;
use ui::model::{
    BottomScreen, FactGroup, Focus, GameDetail, Pair, Standing, StoreCheck, StoreFilter, StoreItem, StoreRow,
    StoreSection, Tab, TopScreen,
};

use super::super::title_pages::{group, properties_bottom, properties_top};
use super::super::{dates, own, text};
use super::{Listing, at, summary};

const SECTION: StoreSection = StoreSection::Games;
/// Games in the table, one row for each.
const ALL: usize = 4182;
/// Games each of the section's filters shows.
pub(super) const COUNTS: [usize; 4] = [ALL, 37, 4145, 8];
/// Where the window of rows starts in the whole list.
const FIRST: usize = 1896;
/// Shown for a fact the table lacks.
const UNKNOWN: &str = "—";

/// One game as the samples know it.
pub(super) struct Sample {
    pub name: &'static str,
    pub publisher: &'static str,
    pub region: &'static str,
    pub day: &'static str,
    pub standing: Standing,
    /// The day it joined Play later, if it did.
    pub added: &'static str,
}

const fn sample(
    name: &'static str,
    publisher: &'static str,
    (region, day): (&'static str, &'static str),
    standing: Standing,
    added: &'static str,
) -> Sample {
    Sample { name, publisher, region, day, standing, added }
}

/// Eight games in the middle of the table, by name.
pub(super) const GAMES: [Sample; 8] = [
    sample("Harbor Moon", "Marrow Bay", ("EUR", "2013-05-17"), Standing::Installed, ""),
    sample("Hollow Garden 3D", "Quarrix", ("USA", "2014-11-07"), Standing::Listed, "2026-11-24"),
    sample("Ion Drifters", "Pale Comet", ("JPN", "2012-08-30"), Standing::Absent, ""),
    sample("Island Villa: New Day", "Juniper House", ("EUR", "2013-06-14"), Standing::Installed, ""),
    sample("Jumbo's Bounce Land", "Tin Whistle", ("USA", "2011-09-22"), Standing::Absent, ""),
    sample("Keeper's Manor 2", "Marrow Bay", ("EUR", "2013-03-28"), Standing::Listed, "2026-11-18"),
    sample("Kite Racer DX", "", ("", "2015-01-29"), Standing::Absent, ""),
    sample(
        "Lantern Tactics: The Fourth Crown",
        "Northlight Interactive",
        ("USA", "2016-02-19"),
        Standing::Listed,
        "2026-11-21",
    ),
];

/// Eight games out last, the newest first.
pub(super) const RELEASED: [Sample; 8] = [
    sample("Paper Harbor", "Quarrix", ("EUR", "2019-06-28"), Standing::Absent, ""),
    sample("Moss & Marrow", "Marrow Bay", ("USA", "2019-05-03"), Standing::Listed, "2026-10-30"),
    sample("Night Ferry", "Pale Comet", ("JPN", "2019-04-11"), Standing::Listed, "2026-09-26"),
    sample("Quarry Hunters Stories", "Quarrix", ("EUR", "2018-12-07"), Standing::Installed, "2026-10-12"),
    sample("Tin Soldier Cup", "Tin Whistle", ("USA", "2018-11-16"), Standing::Absent, ""),
    sample("Yarn Road", "Juniper House", ("EUR", "2018-10-05"), Standing::Listed, "2026-08-15"),
    sample("Skyglider Resort Deluxe", "Northlight Interactive", ("JPN", "2018-08-02"), Standing::Absent, ""),
    sample("Umber Trail", "", ("", "2018-07-26"), Standing::Absent, ""),
];

/// `game` with `detail`, the fact the sort follows.
pub(super) fn row(game: &Sample, detail: String) -> StoreRow {
    StoreRow { name: own(game.name), standing: game.standing, detail, region: own(game.region), ..StoreRow::default() }
}

/// The games by name with their publishers, `cursor` on one.
pub(super) fn list(cursor: usize) -> Listing {
    Listing {
        section: SECTION,
        rows: GAMES.iter().map(|game| row(game, own(game.publisher))).collect(),
        cursor: Some(cursor),
        first: FIRST,
        total: ALL,
        summary: summary(Label::ViewKeyName, true),
        search: String::new(),
        check: StoreCheck::Current,
        is_narrowed: false,
        has_table: true,
        filter: StoreFilter::All,
        counts: COUNTS.into(),
        focus: Focus::None,
    }
}

/// The newest games with their release days.
fn released() -> Listing {
    Listing {
        rows: RELEASED.iter().map(|game| row(game, dates::full(game.day))).collect(),
        first: 0,
        summary: summary(Label::ViewKeyReleased, false),
        ..list(0)
    }
}

/// The games not installed: the pills slid part way.
fn absent() -> Listing {
    let after = [&RELEASED[1], &RELEASED[2]];
    let absent = GAMES.iter().filter(|game| game.standing != Standing::Installed).chain(after);
    Listing {
        rows: absent.map(|game| row(game, own(game.publisher))).collect(),
        filter: StoreFilter::NotInstalled,
        total: COUNTS[2],
        ..list(1)
    }
}

/// The cursor went past the rows read so far.
fn unread() -> Listing {
    let mut listing = list(7);
    for row in listing.rows.iter_mut().skip(5) {
        *row = StoreRow::default();
    }
    listing
}

/// The games while Play later cannot be read: no marks.
fn unlisted() -> Listing {
    let mut listing = list(1);
    for row in listing.rows.iter_mut().filter(|row| row.standing == Standing::Listed) {
        row.standing = Standing::Absent;
    }
    listing.counts.pop();
    listing
}

/// A made-up product code, which ends in the region's letter.
fn product(game: &Sample) -> String {
    let region = match game.region {
        "JPN" => 'J',
        "EUR" => 'P',
        _ => 'E',
    };
    format!("CTR-P-A{}{region}", game.name[..2].to_uppercase())
}

/// The games with "harbor" in their names.
fn searched() -> Listing {
    let found = GAMES.iter().chain(&RELEASED).filter(|game| game.name.contains("Harbor"));
    let rows: Vec<StoreRow> = found.map(|game| row(game, own(game.publisher))).collect();
    Listing { total: rows.len(), rows, search: own("harbor"), counts: vec![2, 1, 1, 0], first: 0, ..list(0) }
}

/// The card of `game`, sold as a 3DS game.
pub(super) fn card(game: &Sample) -> GameDetail {
    let day = |day: &str| if day.is_empty() { String::new() } else { dates::full(day) };
    GameDetail {
        name: own(game.name),
        publisher: own(game.publisher),
        kind: text(Label::TitleTypeGame),
        platform: text(Label::Platform3ds),
        tags: vec![text(Label::GenreAdventure), text(Label::GenrePuzzle)],
        region: own(game.region),
        product: product(game),
        day: day(game.day),
        languages: own("EN, FR, DE, ES, IT"),
        standing: game.standing,
        title_id: own("0004000000C0A100"),
        added: day(game.added),
        rating: String::new(),
        collection: String::new(),
    }
}

/// A Game Boy game sold for the console.
fn console_card() -> GameDetail {
    GameDetail {
        kind: text(Label::TitleTypeVirtualConsole),
        platform: text(Label::PlatformGameBoy),
        tags: vec![text(Label::GenrePlatformer), text(Label::GenreAction)],
        product: own("CTR-N-RBJE"),
        languages: own("EN"),
        ..card(&GAMES[4])
    }
}

/// A row whose publisher, region and languages are unknown.
fn unknown_card() -> GameDetail {
    GameDetail {
        kind: text(Label::TitleTypeDsiware),
        platform: text(Label::TitleTypeDsiware),
        tags: vec![text(Label::GenreRacing)],
        product: own("TWL-N-KKRX"),
        languages: String::new(),
        ..card(&GAMES[6])
    }
}

/// Every room of the card filled past its end.
fn long_card() -> GameDetail {
    GameDetail {
        name: own("Lantern Tactics: The Fourth Crown and the Siege of the Glass Harbor"),
        publisher: own("Northlight Interactive Entertainment Europe"),
        kind: text(Label::TitleTypeVirtualConsole),
        platform: text(Label::PlatformGameBoyAdvance),
        tags: [Label::GenreCommunication, Label::GenreRolePlaying, Label::GenreStrategy].map(text).into(),
        languages: own("JA, EN, FR, DE, IT, ES, ZH, KO, NL, PT, RU, TW"),
        ..card(&GAMES[7])
    }
}

/// `pairs` as facts; an empty value shows as unknown.
fn facts<const N: usize>(pairs: [(Label, &str); N]) -> Vec<Pair> {
    let known = |value: &str| own(if value.is_empty() { UNKNOWN } else { value });
    pairs.into_iter().map(|(label, value)| Pair::new(text(label), known(value))).collect()
}

/// What the table and the console know of `game`.
fn groups(game: &GameDetail) -> Vec<FactGroup> {
    let about = facts([
        (Label::FactPublisher, &game.publisher),
        (Label::FactType, &game.kind),
        (Label::FactSoldAs, &text(Label::PlatformCardAndDownload)),
        (Label::FactGenre, &game.tags.join(", ")),
        (Label::FactLanguages, &game.languages),
        (Label::FactFeatures, &[Label::FeatureLocal, Label::FeatureStreetPass].map(text).join(", ")),
        (Label::FactReleased, &game.day),
        (Label::FactRegion, &game.region),
        (Label::FactProduct, &game.product),
        (Label::FactLatestUpdate, "1.2.0"),
        (Label::FactLatestDlc, ""),
    ]);
    let here = facts([
        (Label::FactStatus, &text(game.standing.label())),
        (Label::FactTitleId, &game.title_id),
        (Label::FactAdded, &game.added),
        (Label::FactDownload, &text(Label::ValueNotOffered)),
    ]);
    vec![group(Label::GroupGame, about), group(Label::GroupHere, here)]
}

/// Details of a listed game, scrolled to row `first`.
fn details(first: usize) -> (TopScreen, BottomScreen) {
    let game = card(&GAMES[1]);
    let groups = groups(&game);
    let screen = properties_bottom(&game.name, &game.publisher, None, &groups);
    (properties_top(&groups, first), BottomScreen { tab: Tab::Store, ..screen })
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let unmatched = Listing { search: own("zebra"), ..list(0).unmatched(StoreFilter::All, 0) };
    vec![
        ("store-games-list", list(2).top()),
        ("store-games-list-installed", list(0).top()),
        ("store-games-list-listed", list(1).top()),
        ("store-games-list-console", list(4).top()),
        ("store-games-list-unknown", list(6).top()),
        ("store-games-released", released().top()),
        ("store-games-not-installed", absent().top()),
        ("store-games-search", searched().top()),
        ("store-games-list-unread", unread().top()),
        ("store-games-reading", list(0).unread().top()),
        ("store-games-misread", Listing { check: StoreCheck::Unread, ..list(0).unread() }.top()),
        ("store-games-unlisted", unlisted().top()),
        ("store-games-never", list(0).unchecked(StoreCheck::Never).top()),
        ("store-games-checking", list(0).unchecked(StoreCheck::Checking).top()),
        ("store-games-failed", list(0).unchecked(StoreCheck::Failed).top()),
        ("store-games-none", unmatched.top()),
        ("store-games-checking-kept", Listing { check: StoreCheck::Checking, ..list(2) }.top()),
        ("store-games-failed-kept", Listing { check: StoreCheck::Failed, ..list(2) }.top()),
        ("store-games-details", details(0).0),
        ("store-games-details-end", details(usize::MAX).0),
    ]
}

fn panel(card: Option<GameDetail>, position: &str) -> BottomScreen {
    super::panel((SECTION, StoreFilter::All), card.map(StoreItem::Game), position)
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let one = |row: usize, card| panel(Some(card), &at(FIRST + row + 1, ALL));
    let installed = GameDetail { tags: vec![text(Label::GenreArcade), text(Label::GenreBoard)], ..card(&GAMES[0]) };
    vec![
        ("store-games-card", one(2, card(&GAMES[2]))),
        ("store-games-card-installed", one(0, installed)),
        ("store-games-card-listed", one(1, card(&GAMES[1]))),
        ("store-games-card-console", one(4, console_card())),
        ("store-games-card-unknown", one(6, unknown_card())),
        ("store-games-card-long", one(7, long_card())),
        ("store-games-card-unlisted", one(2, GameDetail { standing: Standing::Unknown, ..card(&GAMES[2]) })),
        ("store-games-card-unread", panel(None, &at(FIRST + 8, ALL))),
        ("store-games-empty", panel(None, "")),
        ("store-games-search-card", super::searched(panel(Some(card(&GAMES[0])), &at(1, 2)))),
        ("store-games-search-none", super::searched(panel(None, ""))),
        ("store-games-details", details(0).1),
    ]
}
