//! The Homebrew section: its list, card and states.

use ui::lang::Label;
use ui::model::{
    BottomScreen, Focus, Found, Icon, Line, Standing, StoreCheck, StoreDetail, StoreFilter, StoreItem, StoreRow,
    StoreSection, Tone, TopScreen,
};
use ui::screens::list_icon;

use super::super::jobs::{asks, doing};
use super::super::{art, dates, language, own, text};
use super::{Listing, at, summary};

const SECTION: StoreSection = StoreSection::Homebrew;
/// Apps in the store, as the list counts them.
const ALL: usize = 410;
/// Apps each of the section's filters shows.
const COUNTS: [usize; 5] = [ALL, 12, 3, 7, 9];

/// What the sort follows in a row's detail.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    Name,
    Stars,
    Newest,
}

/// One app as the samples know it.
struct Sample {
    name: &'static str,
    author: &'static str,
    stars: u64,
    version: &'static str,
    day: &'static str,
    standing: Standing,
}

const fn sample(
    name: &'static str,
    author: &'static str,
    stars: u64,
    (version, day): (&'static str, &'static str),
    standing: Standing,
) -> Sample {
    Sample { name, author, stars, version, day, standing }
}

/// Eight apps in the middle of the list, by name.
const APPS: [Sample; 8] = [
    sample("Dune Racer 3D", "Mira Alder", 1240, ("v1.2.0", "2026-10-02"), Standing::Absent),
    sample("Ember Player", "Tomas Velde", 14762, ("v5.0.2", "2026-11-12"), Standing::Installed),
    sample("Fjord Notes", "Nova Studio", 38, ("v0.9", "2025-08-19"), Standing::Absent),
    sample("Gearbox Saves", "Kestrel Labs", 3120, ("2.4.1", "2026-11-20"), Standing::Update),
    sample("Harbor Sync", "Ivo Penn", 612, ("v1.1.0", "2026-09-14"), Standing::Absent),
    sample("Ion Sketch", "Lena Brook", 7, ("v0.3.0-beta", "2026-11-24"), Standing::New),
    sample("Juniper Radio", "Oskar Finch", 905, ("3.6", "2026-06-30"), Standing::Installed),
    sample("Kestrel Chess", "Pia Marsh", 86, ("v2.10.3", "2024-12-05"), Standing::Absent),
];

/// Eight installed apps, the Installed filter's rows.
const MINE: [Sample; 8] = [
    sample("Anvil Backup", "Dara Quill", 211, ("v2.3.0", "2026-08-03"), Standing::Installed),
    sample("Ember Player", "Tomas Velde", 14762, ("v5.0.2", "2026-11-12"), Standing::Installed),
    sample("Frost Calendar", "Nova Studio", 54, ("1.0.1", "2026-05-21"), Standing::Installed),
    sample("Gearbox Saves", "Kestrel Labs", 3120, ("2.4.1", "2026-11-20"), Standing::Update),
    sample("Hollow Notes", "Ivo Penn", 19, ("v0.7", "2025-12-11"), Standing::Installed),
    sample("Juniper Radio", "Oskar Finch", 905, ("3.6", "2026-06-30"), Standing::Installed),
    sample("Kite Browser", "Lena Brook", 402, ("v12.0.1", "2026-10-29"), Standing::Update),
    sample("Lumen Camera", "Pia Marsh", 77, ("v1.8.2", "2026-04-17"), Standing::Installed),
];

/// Eight apps a search for "em" finds.
const MATCHES: [Sample; 8] = [
    sample("Anemone Draw", "Mira Alder", 33, ("v0.4", "2026-03-09"), Standing::Absent),
    sample("Chemist Quiz", "Oskar Finch", 8, ("v3.1.0", "2025-02-14"), Standing::Absent),
    sample("Ember Player", "Tomas Velde", 14762, ("v5.0.2", "2026-11-12"), Standing::Installed),
    sample("Gem Quest", "Kestrel Labs", 640, ("v1.0", "2026-09-02"), Standing::Absent),
    sample("Lemon Tracker", "Dara Quill", 121, ("v2.2.0", "2026-11-22"), Standing::New),
    sample("Memory Cards", "Nova Studio", 96, ("1.5", "2026-07-30"), Standing::Absent),
    sample("Remote Pad", "Ivo Penn", 2210, ("v4.0.0-rc2", "2026-10-08"), Standing::Update),
    sample("Tempo Clock", "Lena Brook", 15, ("v0.2", "2026-01-19"), Standing::Absent),
];

/// A star count, grouped as the settings say.
fn stars(count: u64) -> String {
    language().locale().marks.count(count)
}

/// The made-up icon of every app but one.
fn icon_of(app: &Sample) -> Option<Icon> {
    let hue = app.name.bytes().map(u32::from).sum::<u32>() % 12;
    (app.name != "Harbor Sync").then(|| art(48, hue))
}

fn row(app: &Sample, sort: Sort) -> StoreRow {
    let detail = match sort {
        Sort::Stars => stars(app.stars),
        Sort::Name | Sort::Newest => dates::full(app.day),
    };
    let icon = icon_of(app).and_then(|icon| list_icon(&icon));
    let (name, version) = (own(app.name), own(app.version));
    let is_starred = matches!(sort, Sort::Stars);
    StoreRow { name, standing: app.standing, detail, is_starred, version, icon, ..StoreRow::default() }
}

/// The apps by `sort`: names rise, stars and days fall.
fn ordered(apps: &'static [Sample], sort: Sort) -> Vec<&'static Sample> {
    let mut apps: Vec<&Sample> = apps.iter().collect();
    match sort {
        Sort::Name => {}
        Sort::Stars => apps.sort_by_key(|app| std::cmp::Reverse(app.stars)),
        Sort::Newest => apps.sort_by_key(|app| std::cmp::Reverse(app.day)),
    }
    apps
}

/// `apps` under `sort`, `cursor` on one.
fn listing(apps: &'static [Sample], sort: Sort, cursor: usize) -> Listing {
    let (key, is_rising) = match sort {
        Sort::Name => (Label::ViewKeyName, true),
        Sort::Stars => (Label::ViewShortStars, false),
        Sort::Newest => (Label::ViewKeyNewest, false),
    };
    Listing {
        section: SECTION,
        rows: ordered(apps, sort).into_iter().map(|app| row(app, sort)).collect(),
        cursor: Some(cursor),
        first: 120,
        total: ALL,
        summary: summary(key, is_rising),
        search: String::new(),
        check: StoreCheck::Current,
        is_narrowed: false,
        has_table: true,
        filter: StoreFilter::All,
        counts: COUNTS.into(),
        focus: Focus::None,
    }
}

/// The eight apps under `sort`, `cursor` on one.
pub(super) fn list(sort: Sort, cursor: usize) -> Listing {
    listing(&APPS, sort, cursor)
}

fn detail_of(app: &Sample, description: &str) -> StoreDetail {
    StoreDetail {
        name: own(app.name),
        author: own(app.author),
        licence: own("GPL-3.0"),
        stars: stars(app.stars),
        categories: vec![own("Utility"), own("Save-tool")],
        version: own("2.4.1"),
        installed: String::new(),
        is_recorded: false,
        is_standing_recorded: false,
        is_newest: false,
        day: dates::full(app.day),
        description: own(description),
        standing: app.standing,
        found: None,
        icon: Some(icon_of(app).unwrap_or_default()),
        doing: None,
    }
}

const SYNC: &str = "Keeps your save files in step between this console and a shared folder on your network.";

/// An app not installed: no version here, no place.
pub(super) fn plain_card() -> StoreDetail {
    detail_of(&APPS[4], SYNC)
}

/// An installed app with a newer version in the store.
fn update_card() -> StoreDetail {
    let description = "Back up and restore the save data of your games, one title or all of them at once.";
    let found = Some(Found::Title(own("000400000EF1E500")));
    StoreDetail { installed: own("2.3.0"), version: own("2.4.1"), found, ..detail_of(&APPS[3], description) }
}

/// Installed, and nothing newer in the store.
fn newest_card() -> StoreDetail {
    StoreDetail { installed: own("2.4.1"), standing: Standing::Installed, is_newest: true, ..update_card() }
}

/// The same card, told by KGB's record alone.
fn recorded(card: StoreDetail) -> StoreDetail {
    // Missing files are read, whatever tells the version.
    StoreDetail { is_recorded: true, is_standing_recorded: card.standing != Standing::NoFiles, ..card }
}

/// A file that the store has a newer version of.
fn outdated_file() -> StoreDetail {
    StoreDetail { installed: own("5.0.1"), standing: Standing::Update, ..file_card() }
}

/// A payload, which tells its version itself.
fn payload_card() -> StoreDetail {
    let found = Some(Found::File(own("/luma/payloads/ember.firm")));
    StoreDetail { installed: own("5.0.1"), standing: Standing::Update, found, ..file_card() }
}

/// Found only as a file, which tells no version.
fn file_card() -> StoreDetail {
    let found = Some(Found::File(own("/3ds/ember/ember-player.3dsx")));
    let description = "A music player for MP3, FLAC and Ogg files, with playlists and a sleep timer.";
    let rest = detail_of(&APPS[1], description);
    StoreDetail { version: own("5.0.2"), found, licence: own("MIT"), ..rest }
}

/// An app in the store since the last look.
fn new_card() -> StoreDetail {
    let description = "Draw with the stylus on layers, then export to a PNG on the card.";
    StoreDetail { version: own("0.1.0"), licence: String::new(), ..detail_of(&APPS[5], description) }
}

const LONG_DESCRIPTION: &str = "This fork adds local wireless play to a racing game that had none. The goal is to let \
    two consoles race each other while each console runs the game by itself, with a shared \
    clock and a small lobby where the players choose the track.";

/// A long name, author and description.
pub(super) fn long_card() -> StoreDetail {
    let rest = detail_of(&APPS[0], LONG_DESCRIPTION);
    StoreDetail {
        name: own("Yet Another Racing Clone: Local Wireless Multiplayer Edition 3DS"),
        author: own("Kestrel Labs, Nova Studio, Mira Alder (icon, banner, in app art)"),
        version: own("Lantern-Remote-3DS-v1.4.0"),
        categories: vec![own("Utility"), own("Save-tool"), own("Emulator")],
        ..rest
    }
}

/// The apps before the console listed its titles.
fn unlisted() -> Listing {
    let mut listing = list(Sort::Name, 4);
    for row in &mut listing.rows {
        row.standing = Standing::Unknown;
    }
    Listing { counts: vec![ALL], ..listing }
}

/// A list whose first name and author overrun their rooms.
fn long_list() -> Listing {
    let mut listing = list(Sort::Name, 0);
    listing.rows[0].name = own("Yet Another Racing Clone: Local Wireless Multiplayer Edition 3DS");
    listing.rows[1].version = own("Ember-Player-3DS-v5.0.2-rc1");
    listing
}

/// A DS-type app that cannot start as it is.
fn broken_card(standing: Standing) -> StoreDetail {
    let (installed, found) = if standing == Standing::NoTitle {
        ("", Found::File(own("/_nds/Gearbox/main.srldr")))
    } else {
        ("2.4.1", Found::Title(own("00048004474B4541")))
    };
    StoreDetail { standing, installed: own(installed), found: Some(found), ..update_card() }
}

/// Two apps on their way, one at `doing`.
fn arriving(doing: Line) -> Listing {
    let mut listing = list(Sort::Name, 3);
    listing.rows[3].doing = Some(doing);
    listing.rows[4].doing = Some(Line::new(text(Label::JobQueued), Tone::Muted));
    listing
}

/// Two DS-type apps that cannot start as they are.
fn broken() -> Listing {
    let mut listing = list(Sort::Name, 3);
    listing.rows[3].standing = Standing::NoTitle;
    listing.rows[4].standing = Standing::NoFiles;
    listing
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let by_name = |cursor| list(Sort::Name, cursor);
    let installed =
        Listing { filter: StoreFilter::Installed, first: 4, total: COUNTS[1], ..listing(&MINE, Sort::Name, 1) };
    let essentials = Listing { filter: StoreFilter::Essentials, total: COUNTS[4], ..by_name(3) };
    let searched = Listing {
        search: own("em"),
        counts: vec![9, 3, 1, 0, 1],
        first: 1,
        total: 9,
        ..listing(&MATCHES, Sort::Name, 2)
    };
    let failed_unmatched = Listing {
        check: StoreCheck::Failed,
        counts: vec![ALL, 12, 0, 7, 9],
        ..by_name(0).unmatched(StoreFilter::Updates, ALL)
    };
    let unlisted_installed =
        Listing { check: StoreCheck::Unlisted, counts: vec![ALL], ..by_name(0).unmatched(StoreFilter::Installed, 0) };
    vec![
        ("store-list", by_name(4).top()),
        ("store-list-update", by_name(3).top()),
        ("store-list-file", by_name(1).top()),
        ("store-list-new", by_name(5).top()),
        ("store-list-stars", list(Sort::Stars, 1).top()),
        ("store-list-newest", list(Sort::Newest, 0).top()),
        ("store-list-installed", installed.top()),
        ("store-list-essentials", essentials.top()),
        ("store-list-search", searched.top()),
        ("store-list-reading", by_name(0).unread().top()),
        ("store-list-never", by_name(0).unchecked(StoreCheck::Never).top()),
        ("store-list-checking", by_name(0).unchecked(StoreCheck::Checking).top()),
        ("store-list-checking-kept", Listing { check: StoreCheck::Checking, ..by_name(4) }.top()),
        ("store-list-failed", Listing { check: StoreCheck::Failed, ..by_name(4) }.top()),
        ("store-list-failed-empty", by_name(0).unchecked(StoreCheck::Failed).top()),
        ("store-list-empty", by_name(0).unmatched(StoreFilter::Updates, 0).top()),
        ("store-list-failed-unmatched", failed_unmatched.top()),
        ("store-list-long", long_list().top()),
        ("store-list-doing", arriving(doing(Label::JobDownloading, 45)).top()),
        ("store-list-asking", arriving(asks()).top()),
        ("store-list-broken", broken().top()),
        ("store-list-unlisted", unlisted().top()),
        ("store-list-unlisted-installed", unlisted_installed.top()),
    ]
}

fn panel(filter: StoreFilter, card: Option<StoreDetail>, position: &str) -> BottomScreen {
    super::panel((SECTION, filter), card.map(StoreItem::App), position)
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let all = |card, place| panel(StoreFilter::All, Some(card), &at(place, ALL));
    let all_matching = panel(StoreFilter::All, Some(file_card()), &at(4, 9));
    vec![
        ("store-panel", all(plain_card(), 125)),
        ("store-panel-update", all(update_card(), 124)),
        ("store-panel-newest", all(newest_card(), 124)),
        ("store-panel-update-recorded", all(recorded(update_card()), 124)),
        ("store-panel-newest-recorded", all(recorded(newest_card()), 124)),
        ("store-panel-version-recorded", all(StoreDetail { is_recorded: true, ..update_card() }, 124)),
        ("store-panel-standing-recorded", all(StoreDetail { is_standing_recorded: true, ..newest_card() }, 124)),
        ("store-panel-file", all(file_card(), 122)),
        ("store-panel-payload", all(payload_card(), 122)),
        ("store-panel-file-recorded", all(recorded(outdated_file()), 122)),
        ("store-panel-doing", all(StoreDetail { doing: Some(doing(Label::JobDownloading, 45)), ..update_card() }, 124)),
        ("store-panel-asking", all(StoreDetail { doing: Some(asks()), ..update_card() }, 124)),
        ("store-panel-no-title", all(broken_card(Standing::NoTitle), 124)),
        ("store-panel-no-files", all(broken_card(Standing::NoFiles), 124)),
        ("store-panel-no-files-recorded", all(recorded(broken_card(Standing::NoFiles)), 124)),
        ("store-panel-new", all(new_card(), 126)),
        ("store-panel-long", all(long_card(), 121)),
        ("store-panel-unlisted", all(StoreDetail { standing: Standing::Unknown, ..plain_card() }, 125)),
        ("store-panel-installed", panel(StoreFilter::Installed, Some(file_card()), &at(6, COUNTS[1]))),
        ("store-panel-empty", panel(StoreFilter::Updates, None, "")),
        ("store-panel-never", panel(StoreFilter::All, None, "")),
        ("store-panel-search", super::searched(all_matching)),
    ]
}
