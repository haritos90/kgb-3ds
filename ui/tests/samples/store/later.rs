//! The Play later section: games marked for another day.

use ui::lang::Label;
use ui::model::{
    BottomScreen, Focus, GameDetail, Standing, StoreCheck, StoreFilter, StoreItem, StoreRow, StoreSection, TopScreen,
};

use super::super::{dates, own, text};
use super::games::{self, GAMES, RELEASED, Sample};
use super::{Listing, at, summary};

const SECTION: StoreSection = StoreSection::PlayLater;
/// All, installed and not installed.
const COUNTS: [usize; 3] = [8, 1, 7];
/// The listed row that the table lacks.
const MISSING: usize = 3;
const INSTALLED: usize = 5;

/// A listed game: its name, region, standing and day added.
const fn listed(name: &'static str, region: &'static str, standing: Standing, added: &'static str) -> Sample {
    Sample { name, publisher: "", region, day: "", standing, added }
}

/// The list, added last at the top.
const LISTED: [Sample; 8] = [
    listed("Hollow Garden 3D", "USA", Standing::Listed, "2026-11-24"),
    listed("Lantern Tactics: The Fourth Crown", "USA", Standing::Listed, "2026-11-21"),
    listed("Keeper's Manor 2", "EUR", Standing::Listed, "2026-11-18"),
    listed("Cloud Archer: Rising", "", Standing::Missing, "2026-11-03"),
    listed("Moss & Marrow", "USA", Standing::Listed, "2026-10-30"),
    listed("Quarry Hunters Stories", "EUR", Standing::Installed, "2026-10-12"),
    listed("Night Ferry", "JPN", Standing::Listed, "2026-09-26"),
    listed("Yarn Road", "EUR", Standing::Listed, "2026-08-15"),
];

fn row(game: &Sample) -> StoreRow {
    let (name, region) = (own(game.name), own(game.region));
    StoreRow { name, standing: game.standing, detail: dates::full(game.added), region }
}

/// The list by the day added, `cursor` on one.
pub(super) fn list(cursor: usize) -> Listing {
    Listing {
        section: SECTION,
        rows: LISTED.iter().map(row).collect(),
        cursor: Some(cursor),
        first: 0,
        total: LISTED.len(),
        summary: summary(Label::ViewKeyAdded, false),
        search: String::new(),
        check: StoreCheck::Current,
        has_table: true,
        filter: StoreFilter::All,
        counts: COUNTS.into(),
        focus: Focus::None,
    }
}

/// The list without a games table: names kept, no regions.
fn bare(check: StoreCheck) -> Listing {
    let mut listing = Listing { check, ..list(0) };
    for row in &mut listing.rows {
        row.region.clear();
        if row.standing != Standing::Installed {
            row.standing = Standing::Absent;
        }
    }
    listing
}

/// Counts in the thousands, which slide the strip's pills.
fn sliding(filter: StoreFilter) -> TopScreen {
    let counts = vec![1_300, 150, 1_150];
    Listing { filter, counts, first: 640, total: 1_150, ..list(2) }.top()
}

/// A game known by its kept name and day alone.
fn bare_card(game: &Sample, standing: Standing) -> GameDetail {
    GameDetail {
        name: own(game.name),
        publisher: String::new(),
        kind: String::new(),
        tags: Vec::new(),
        region: String::new(),
        product: String::new(),
        day: String::new(),
        languages: String::new(),
        standing,
        title_id: own("0004000000C0B200"),
        added: dates::full(game.added),
    }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let empty = |check| list(0).unchecked(check).top();
    let searched = Listing { search: own("zebra"), ..list(0).unmatched(StoreFilter::All, 0) };
    vec![
        ("store-later-list", list(0).top()),
        ("store-later-list-missing", list(MISSING).top()),
        ("store-later-list-installed", list(INSTALLED).top()),
        ("store-later-no-table", bare(StoreCheck::Never).top()),
        ("store-later-no-table-checking", bare(StoreCheck::Checking).top()),
        ("store-later-no-table-failed", bare(StoreCheck::Failed).top()),
        ("store-later-empty", empty(StoreCheck::Current)),
        ("store-later-empty-checking", empty(StoreCheck::Checking)),
        ("store-later-none", searched.top()),
        ("store-pills-slide", sliding(StoreFilter::All)),
        ("store-pills-slide-end", sliding(StoreFilter::NotInstalled)),
    ]
}

fn panel(card: Option<GameDetail>, position: &str) -> BottomScreen {
    super::panel((SECTION, StoreFilter::All), card.map(StoreItem::Game), position)
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let one = |row: usize, card| panel(Some(card), &at(row + 1, LISTED.len()));
    let installed = GameDetail { tags: vec![text(Label::GenreCommunication)], ..games::card(&RELEASED[3]) };
    vec![
        ("store-later-card", one(0, games::card(&GAMES[1]))),
        ("store-later-card-installed", one(INSTALLED, installed)),
        ("store-later-card-missing", one(MISSING, bare_card(&LISTED[MISSING], Standing::Missing))),
        ("store-later-card-no-table", one(0, bare_card(&LISTED[0], Standing::Absent))),
        ("store-later-panel-empty", panel(None, "")),
    ]
}
