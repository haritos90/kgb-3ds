//! Games under the filter Play later: marked for another day.

use ui::lang::Label;
use ui::model::{BottomScreen, GameDetail, Standing, StoreCheck, StoreFilter, StoreItem, StoreSection, TopScreen};

use super::super::{dates, own, text};
use super::games::{self, COUNTS, GAMES, RELEASED, Sample};
use super::{Listing, at, summary};

const FILTER: StoreFilter = StoreFilter::PlayLater;
/// Marked games by their kept names.
const TOTAL: usize = COUNTS[3];
/// The marked row that the table lacks.
const MISSING: usize = 3;
const INSTALLED: usize = 5;

/// Marked before the table dropped it.
const GONE: Sample = Sample {
    name: "Cloud Archer: Rising",
    publisher: "",
    region: "",
    day: "",
    standing: Standing::Missing,
    added: "2026-11-03",
};

/// The marked games, added last at the top.
const MARKED: [&Sample; TOTAL] =
    [&GAMES[1], &GAMES[7], &GAMES[5], &GONE, &RELEASED[1], &RELEASED[3], &RELEASED[2], &RELEASED[5]];

/// The marked games by the day added, `cursor` on one.
pub(super) fn list(cursor: usize) -> Listing {
    Listing {
        rows: MARKED.iter().map(|game| games::row(game, dates::full(game.added))).collect(),
        first: 0,
        total: TOTAL,
        summary: summary(Label::ViewKeyAdded, false),
        filter: FILTER,
        ..games::list(cursor)
    }
}

/// No games table: the kept names, without regions.
fn bare(check: StoreCheck) -> Listing {
    let mut listing = Listing { check, has_table: false, counts: vec![0, 0, 0, TOTAL], ..list(0) };
    for row in &mut listing.rows {
        row.region.clear();
        if row.standing == Standing::Missing {
            row.standing = Standing::Listed;
        }
    }
    listing
}

/// Nothing marked, beside the table's games.
fn empty() -> Listing {
    let counts = vec![COUNTS[0], COUNTS[1], COUNTS[2], 0];
    Listing { counts, ..list(0).unmatched(FILTER, 0) }
}

/// Nothing marked and no games table.
fn empty_bare(check: StoreCheck) -> Listing {
    Listing { check, has_table: false, ..list(0).unmatched(FILTER, 0) }
}

/// A game known by its kept name and day alone.
fn bare_card(game: &Sample, standing: Standing) -> GameDetail {
    GameDetail {
        name: own(game.name),
        publisher: String::new(),
        kind: String::new(),
        platform: String::new(),
        tags: Vec::new(),
        region: String::new(),
        product: String::new(),
        day: String::new(),
        languages: String::new(),
        standing,
        title_id: own("0004000000C0B200"),
        added: dates::full(game.added),
        rating: String::new(),
        collection: String::new(),
    }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let searched = Listing { search: own("zebra"), ..list(0).unmatched(FILTER, 0) };
    let narrowed = Listing { is_narrowed: true, ..list(0).unmatched(FILTER, 0) };
    let misread = Listing { check: StoreCheck::Unread, filter: FILTER, ..list(0).unread() };
    vec![
        ("store-games-later", list(0).top()),
        ("store-games-later-missing", list(MISSING).top()),
        ("store-games-later-installed", list(INSTALLED).top()),
        ("store-games-later-no-table", bare(StoreCheck::Never).top()),
        ("store-games-later-no-table-checking", bare(StoreCheck::Checking).top()),
        ("store-games-later-no-table-failed", bare(StoreCheck::Failed).top()),
        ("store-games-later-empty", empty().top()),
        ("store-games-later-empty-checking", empty_bare(StoreCheck::Checking).top()),
        ("store-games-later-none", searched.top()),
        ("store-games-later-narrowed", narrowed.top()),
        ("store-games-later-misread", misread.top()),
    ]
}

fn panel(card: Option<GameDetail>, position: &str) -> BottomScreen {
    super::panel((StoreSection::Games, FILTER), card.map(StoreItem::Game), position)
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let one = |row: usize, card| panel(Some(card), &at(row + 1, TOTAL));
    let installed = GameDetail { tags: vec![text(Label::GenreCommunication)], ..games::card(&RELEASED[3]) };
    vec![
        ("store-games-later-card", one(0, games::card(&GAMES[1]))),
        ("store-games-later-card-installed", one(INSTALLED, installed)),
        ("store-games-later-card-missing", one(MISSING, bare_card(&GONE, Standing::Missing))),
        ("store-games-later-card-no-table", one(0, bare_card(&GAMES[1], Standing::Listed))),
        ("store-games-later-panel-empty", panel(None, "")),
    ]
}
