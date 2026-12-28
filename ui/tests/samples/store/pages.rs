//! The Store's Section, View, Options and Details pages.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Cell, Command, FactGroup, Focus, Found, Grid, Key, Line, List, Menu, MenuRow, Notice, Opens,
    Pair, PictureControls, PictureSwitch, Place, ShotScreen, Standing, StoreDetail, Switch, Tab, Tone, Top, TopScreen,
};
use ui::screens::MENU_WINDOW;

use super::super::lists::lone;
use super::super::picture::{shot, whole};
use super::super::title_menus::row as menu_row;
use super::super::title_pages::{group, properties_bottom, properties_top};
use super::super::{hints, language, own, text};
use super::apps::{self, Sort, long_card};
use super::games::{self, GAMES};
use super::types::TYPES;
use super::{later, on_homebrew, on_store};

/// Apps in a category, as the picker counts them.
const CATEGORIES: [(&str, usize); 6] =
    [("", 410), ("Emulator", 38), ("Game", 164), ("Media", 52), ("Save-tool", 21), ("Utility", 97)];
/// What the search holds in the samples.
const QUERY: &str = "em";

/// A menu headed `title`, its note naming where it opened.
pub(super) fn menu(tab: Tab, title: String, note: Label, rows: Vec<MenuRow>, cursor: usize) -> BottomScreen {
    let menu = Menu {
        title,
        note: text(note),
        has_back: true,
        rows: List { total: rows.len(), rows, cursor: Some(cursor), first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// What Options offers on the selected game.
#[derive(Clone, Copy)]
enum Mark {
    Add,
    Remove,
    /// An installed game joins no list.
    Installed,
    /// No title is listed yet.
    Unknown,
    Full,
}

/// Play later's row, greyed with why it cannot act.
fn mark_row(mark: Mark) -> MenuRow {
    let off = |why| menu_row(Label::StoreAddLater, &text(why), Tone::Muted, false, false);
    match mark {
        Mark::Add => menu_row(Label::StoreAddLater, "", Tone::Plain, true, true),
        Mark::Remove => menu_row(Label::StoreRemoveLater, "", Tone::Plain, true, true),
        Mark::Installed => off(Label::StoreStandingInstalled),
        Mark::Unknown => off(Label::StoreStandingUnknown),
        Mark::Full => off(Label::ValueFull),
    }
}

/// The first row on any app or game.
pub(super) fn details_row() -> MenuRow {
    menu_row(Label::StoreDetails, "", Tone::Plain, true, true)
}

/// The app's own rows, dimmed by `why`, over the list's.
fn app_options(name: &str, acts: &[Label], why: &str) -> BottomScreen {
    let row = |label: &Label| menu_row(*label, why, Tone::Muted, true, why.is_empty());
    let shots = menu_row(Label::StoreShots, "4", Tone::Muted, true, true);
    let every = menu_row(Label::StoreUpdateAll, "", Tone::Plain, true, true);
    let rows = [details_row()].into_iter().chain(acts.iter().map(row)).chain([shots, every]).collect();
    list_options(Tab::Homebrew, own(name), rows, "")
}

/// Options on `game`, its mark's row over the list's.
fn game_options(game: &games::Sample, mark: Mark, query: &str) -> BottomScreen {
    list_options(Tab::Store, own(game.name), vec![details_row(), mark_row(mark)], query)
}

/// Options on no row: the list's own alone.
fn options(query: &str) -> BottomScreen {
    list_options(Tab::Homebrew, text(Label::HeadHomebrew), Vec::new(), query)
}

/// `own`, then Search, Clear search and Check now.
pub(super) fn list_options(tab: Tab, name: String, own: Vec<MenuRow>, query: &str) -> BottomScreen {
    let searched = if query.is_empty() { String::new() } else { format!("“{query}”") };
    let rows = [
        menu_row(Label::StoreSearch, &searched, Tone::Muted, true, true),
        menu_row(Label::StoreClearSearch, "", Tone::Plain, true, !query.is_empty()),
        menu_row(Label::StoreCheckNow, "", Tone::Plain, true, true),
    ];
    let rows = own.into_iter().chain(rows).collect();
    menu(tab, name, Label::HeadOptions, rows, 0)
}

/// Rows of values under View, `used` marked.
fn values(tab: Tab, title: Label, names: impl IntoIterator<Item = String>, used: usize, cursor: usize) -> BottomScreen {
    let row = |(at, name)| MenuRow {
        name,
        value: String::new(),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Value(at == used),
        is_enabled: true,
    };
    menu(tab, text(title), Label::HeadView, names.into_iter().enumerate().map(row).collect(), cursor)
}

/// The categories and their counts, the one in use accented.
fn categories(current: usize) -> BottomScreen {
    let row = |(at, (name, count)): (usize, &(&str, usize))| MenuRow {
        name: if name.is_empty() { text(Label::ChipAll) } else { own(name) },
        value: count.to_string(),
        note: String::new(),
        tone: if at == current { Tone::Accent } else { Tone::Muted },
        opens: Opens::Page,
        is_enabled: true,
    };
    menu(
        Tab::Homebrew,
        text(Label::ViewCategory),
        Label::HeadView,
        CATEGORIES.iter().enumerate().map(row).collect(),
        current,
    )
}

/// Named values with All first, such as the genres.
fn named(title: Label, labels: &[Label], used: usize, cursor: usize) -> BottomScreen {
    let mut screen =
        values(Tab::Store, title, [Label::ChipAll].iter().chain(labels).map(|label| text(*label)), used, cursor);
    if let Bottom::Menu(menu) = &mut screen.body {
        // The app hands over the rows in sight alone.
        let rows = std::mem::take(&mut menu.rows.rows);
        let mut place = Place::default();
        place.jump(cursor, rows.len(), MENU_WINDOW);
        menu.rows = place.list(rows.len(), MENU_WINDOW, |at| rows[at].clone());
        menu.shift = place.shift(rows.len(), MENU_WINDOW);
    }
    screen
}

fn stores() -> BottomScreen {
    let rows = vec![
        MenuRow {
            name: text(Label::StoreUniversalDb),
            value: String::new(),
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Value(true),
            is_enabled: true,
        },
        menu_row(Label::StoreAdd, "", Tone::Plain, true, true),
    ];
    menu(Tab::Homebrew, text(Label::ViewStore), Label::HeadView, rows, 0)
}

pub(super) fn cell(label: Label, value: &str) -> Cell {
    Cell { label: text(label), value: own(value), is_enabled: true, is_current: false, opens_more: false, switch: None }
}

/// A row that opens its values, `value` in use.
pub(super) fn opener(label: Label, value: Label) -> Cell {
    Cell { opens_more: true, ..cell(label, &text(value)) }
}

/// The View page: optional first row, sorts, Order, then `rest`.
pub(super) fn view_page(
    tab: Tab,
    first: Option<Cell>,
    sorts: &[Label],
    on: usize,
    order: Label,
    rest: Vec<Cell>,
    cursor: usize,
) -> BottomScreen {
    let sorts = sorts.iter().enumerate().map(|(at, sort)| Cell { is_current: at == on, ..cell(*sort, "") });
    let cells = first.into_iter().chain(sorts).chain([cell(Label::ViewOrder, &text(order))]).chain(rest).collect();
    let body = Bottom::Grid(Grid { title: text(Label::HeadView), note: String::new(), columns: 1, cells, cursor });
    if tab == Tab::Store { on_store(body) } else { on_homebrew(body) }
}

/// Homebrew's View with the sort at `on` in use.
fn homebrew_view(on: usize, order: Label, category: &str, cursor: usize) -> BottomScreen {
    let sorts = [Label::ViewKeyStars, Label::ViewKeyName, Label::ViewKeyNewest];
    let category = Cell { opens_more: true, ..cell(Label::ViewCategory, category) };
    let first = Some(opener(Label::ViewStore, Label::StoreUniversalDb));
    view_page(Tab::Homebrew, first, &sorts, on, order, vec![category], cursor)
}

/// The region whose copy shows first, as View names it.
fn regions() -> [String; 4] {
    [text(Label::ViewRegionConsole), own("USA"), own("EUR"), own("JPN")]
}

/// Games' View; no region comes first while every copy shows.
fn games_view(is_one_per_game: bool, region: usize, cursor: usize) -> BottomScreen {
    let sorts = [Label::ViewKeyName, Label::ViewKeyPublisher, Label::ViewKeyReleased];
    let switch = Some(Switch { is_on: is_one_per_game, default: None });
    let first = Some(opener(Label::ViewPlatform, Label::Platform3ds));
    let region_cell = cell(Label::ViewRegionFirst, &regions()[region]);
    let rest = vec![
        opener(Label::ViewType, Label::ChipAll),
        opener(Label::ViewGenre, Label::ChipAll),
        Cell { switch, ..cell(Label::ViewOnePerGame, "") },
        Cell { opens_more: true, is_enabled: is_one_per_game, ..region_cell },
    ];
    view_page(Tab::Store, first, &sorts, 0, Label::ViewAscending, rest, cursor)
}

fn region_page(used: usize, cursor: usize) -> BottomScreen {
    values(Tab::Store, Label::ViewRegionFirst, regions(), used, cursor)
}

/// View under Play later, where every marked copy shows.
fn later_view(kind: Label, genre: Label) -> BottomScreen {
    let sorts = [Label::ViewKeyAdded, Label::ViewKeyName, Label::ViewKeyPublisher, Label::ViewKeyReleased];
    let first = Some(opener(Label::ViewPlatform, Label::Platform3ds));
    let rest = vec![opener(Label::ViewType, kind), opener(Label::ViewGenre, genre)];
    view_page(Tab::Store, first, &sorts, 0, Label::ViewDescending, rest, 0)
}

const GENRES: [Label; 5] =
    [Label::GenreAction, Label::GenreAdventure, Label::GenreArcade, Label::GenreBoard, Label::GenreCommunication];

pub(super) fn fact(label: Label, value: &str) -> Pair {
    Pair::new(text(label), value)
}

fn joined(first: &str, second: &str) -> String {
    language().fill(Label::DetailPair, &[first, second])
}

/// Every fact of an app's card, in three groups.
fn groups(app: &StoreDetail) -> Vec<FactGroup> {
    let about = vec![
        fact(Label::FactAuthor, &app.author),
        fact(Label::FactLicence, &app.licence),
        fact(Label::FactStars, &app.stars),
        fact(Label::FactCategories, &app.categories.join(", ")),
        fact(Label::FactMadeFor, "3DS, DS"),
        fact(Label::FactAiMade, &text(Label::ValueAiMinor)),
        fact(Label::FactAbout, &app.description),
        fact(Label::FactWiki, "https://example.com/lantern-remote-for-every-console/wiki"),
    ];
    let mut releases = vec![fact(Label::ReleaseLatest, &app.version), fact(Label::ReleaseReleased, &app.day)];
    let record = text(Label::ReleaseRecorded);
    let told = |value: &str, is_recorded| if is_recorded { joined(value, &record) } else { own(value) };
    if !app.installed.is_empty() {
        releases.insert(1, fact(Label::ReleaseInstalled, &told(&app.installed, app.is_recorded)));
    }
    let mut here = vec![fact(Label::FactStatus, &told(&text(app.standing.label()), app.is_standing_recorded))];
    match &app.found {
        Some(Found::Title(id)) => here.push(fact(Label::FactTitleId, id)),
        Some(Found::File(path)) => here.push(fact(Label::FactFile, path)),
        None => {}
    }
    let [about, releases, here] =
        [(Label::GroupApp, about), (Label::GroupHomebrew, releases), (Label::GroupHere, here)]
            .map(|(heading, facts)| group(heading, facts));
    let notes = FactGroup { lines: NOTES.map(own).into(), ..group(Label::GroupNotes, Vec::new()) };
    let before = FactGroup { lines: vec![own(BEFORE)], ..group(Label::GroupBefore, Vec::new()) };
    if app.standing == Standing::Update {
        let toned = vec![(0, Tone::Good), (releases.facts.len() - 1, Tone::Good)];
        let releases = FactGroup { toned, ..releases };
        vec![releases, notes, about, before, here]
    } else {
        vec![about, before, releases, here, notes]
    }
}

/// What a store says before an install.
const BEFORE: &str = "Pair the console with the computer first; both must be in one network.";

/// A release's changes as the app reads them.
const NOTES: [&str; 6] = [
    "Pairing and touch",
    "• Pairs with a computer by a six-digit code, and remembers it.",
    "• The touch screen moves the pointer; a double tap clicks. A long press drags what lies under the pointer.",
    "• The connection comes back by itself after sleep.",
    "Fixes",
    "• Pairing no longer stops at the last digit.",
];

/// The facts of the long card, as Details opens them.
fn details() -> (TopScreen, BottomScreen) {
    details_as(Standing::Update, 0)
}

/// The same for an app of `standing`, from row `first`.
fn details_as(standing: Standing, first: usize) -> (TopScreen, BottomScreen) {
    details_of(standing, false, first)
}

/// The same, by the console or KGB's record alone.
fn details_of(standing: Standing, is_recorded: bool, first: usize) -> (TopScreen, BottomScreen) {
    let found = Some(Found::File(own("/3ds/lantern-remote/lantern-remote-3ds-v1.3.0.3dsx")));
    let card = StoreDetail { installed: own("Lantern-Remote-3DS-v1.3.0"), standing, found, ..long_card() };
    let app = StoreDetail { is_recorded, is_standing_recorded: is_recorded, ..card };
    let groups = groups(&app);
    let screen = properties_bottom(&app.name, &app.author, None, &groups);
    (properties_top(&groups, first), BottomScreen { tab: Tab::Homebrew, ..screen })
}

/// Details with the app's action in the pager's header.
fn details_action() -> BottomScreen {
    let mut screen = details().1;
    if let Bottom::Pager(pager) = &mut screen.body {
        pager.header = Some(Command::new(Key::A, text(Label::StoreUpdate)));
        pager.icon = long_card().icon;
    }
    screen
}

/// The key line of Details names the action and Back.
fn details_action_top() -> TopScreen {
    let [update, back] = [Label::StoreUpdate, Label::HintBack].map(text);
    TopScreen { hints: hints(&[(&[Key::A], &update), (&[Key::B], &back)]), ..details().0 }
}

/// The second of four screenshots, whole or on its way.
fn shot_controls(view: Option<PictureSwitch>) -> BottomScreen {
    shot_place("Pairing by a six-digit code", "2 of 4", view)
}

/// A screenshot's caption and place; empty without one.
fn shot_place(caption: &str, position: &str, view: Option<PictureSwitch>) -> BottomScreen {
    let has_shots = !position.is_empty();
    on_homebrew(Bottom::Picture(PictureControls {
        name: own(caption),
        position: own(position),
        facts: view.map(|_| own("400 × 480")).into_iter().collect(),
        folder: long_card().name,
        has_previous: has_shots,
        has_next: has_shots,
        has_options: false,
        switch: view,
        zoom: None,
    }))
}

/// A line in the place of a screenshot.
fn shot_notice(title: Label, line: Label) -> TopScreen {
    let lines = vec![Line::new(text(line), Tone::Muted)];
    let notice = Notice { title: text(title), lines, progress: None, actions: Vec::new(), pressed: None };
    let back = text(Label::HintBack);
    TopScreen { hints: hints(&[(&[Key::B], &back)]), ..lone(Top::Notice(notice)) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-list-options", apps::list(Sort::Name, 4).under(Focus::Item)),
        ("store-options-update", apps::list(Sort::Name, 3).under(Focus::Item)),
        ("store-options-installed", apps::list(Sort::Name, 1).under(Focus::Item)),
        ("store-list-view", apps::list(Sort::Name, 4).under(Focus::List)),
        ("store-list-sorting", apps::list(Sort::Stars, 1).under(Focus::List)),
        ("store-games-options", games::list(2).under(Focus::Item)),
        ("store-games-view", games::list(2).under(Focus::List)),
        ("store-games-later-options", later::list(0).under(Focus::Item)),
        ("store-games-later-view", later::list(0).under(Focus::List)),
        ("store-details", details().0),
        ("store-details-recorded", details_of(Standing::Update, true, 0).0),
        ("store-details-recorded-end", details_of(Standing::Installed, true, 15).0),
        ("store-details-app", details_as(Standing::Installed, 0).0),
        ("store-details-app-more", details_as(Standing::Installed, 11).0),
        ("store-details-action", details_action_top()),
        ("store-shots", whole(shot().top.clone())),
        ("store-shots-whole", whole(shot().fitted.clone())),
        ("store-shots-loading", shot_notice(Label::StoreShots, Label::EmptyLoading)),
        ("store-shots-lost", shot_notice(Label::ShotNotShown, Label::PictureUnsupported)),
        ("store-shots-none", shot_notice(Label::StoreShots, Label::EmptyNoShots)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let all = text(Label::ChipAll);
    let unknown = menu_row(Label::StoreInstall, &text(Label::StoreStandingUnknown), Tone::Muted, true, false);
    vec![
        ("store-options", options("")),
        ("store-options-absent", app_options("Harbor Sync", &[Label::StoreInstall], "")),
        ("store-options-update", app_options("Gearbox Saves", &[Label::StoreUpdate, Label::StoreRemove], "")),
        ("store-options-installed", app_options("Ember Player", &[Label::StoreInstallAgain, Label::StoreRemove], "")),
        ("store-options-queued", app_options("Harbor Sync", &[Label::StoreInstall], &text(Label::JobQueued))),
        ("store-options-unlisted", list_options(Tab::Homebrew, own("Harbor Sync"), vec![details_row(), unknown], "")),
        ("store-options-searched", options(QUERY)),
        ("store-view", homebrew_view(0, Label::ViewDescending, &all, 1)),
        ("store-view-name", homebrew_view(1, Label::ViewAscending, "Utility", 2)),
        ("store-categories", categories(5)),
        ("store-section-page", stores()),
        ("store-games-view", games_view(true, 0, 0)),
        ("store-games-view-region", games_view(true, 2, 8)),
        ("store-games-view-every-copy", games_view(false, 0, 7)),
        ("store-games-region-page", region_page(0, 0)),
        ("store-games-region-page-moved", region_page(2, 1)),
        ("store-games-options", game_options(&GAMES[2], Mark::Add, "")),
        ("store-games-options-installed", game_options(&GAMES[0], Mark::Installed, "")),
        ("store-games-options-unlisted", game_options(&GAMES[2], Mark::Unknown, "")),
        ("store-games-options-full", game_options(&GAMES[6], Mark::Full, "")),
        ("store-games-options-listed", game_options(&GAMES[7], Mark::Remove, QUERY)),
        ("store-games-types", named(Label::ViewType, &TYPES, 0, 0)),
        ("store-games-types-end", named(Label::ViewType, &TYPES, TYPES.len(), TYPES.len())),
        ("store-games-genres", named(Label::ViewGenre, &GENRES, 2, 4)),
        ("store-games-later-view", later_view(Label::ChipAll, Label::ChipAll)),
        ("store-games-later-view-narrowed", later_view(Label::TitleTypeVirtualConsole, Label::GenreRolePlaying)),
        ("store-games-later-options", game_options(&GAMES[1], Mark::Remove, "")),
        ("store-details-panel", details().1),
        ("store-details-action", details_action()),
        ("store-shots", on_homebrew(Bottom::Shot(ShotScreen { rows: shot().bottom.clone() }))),
        ("store-shots-whole", shot_controls(Some(PictureSwitch::Screens))),
        ("store-shots-loading", shot_controls(None)),
        ("store-shots-none", shot_place("", "", None)),
    ]
}
