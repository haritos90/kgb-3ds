//! A store someone added: its list, card, states and pages.

use ui::lang::{Label, capitalized};
use ui::model::{
    AddedList, AddedPanel, AddedStore, Bottom, BottomScreen, Focus, Found, MenuRow, Opens, Standing, StoreCheck,
    StoreDetail, StoreFilter, StoreItem, StoreList, StoreRow, StoreSection, Tab, Tone, Top, TopScreen,
};
use ui::screens::added_pills_rest;

use super::super::title_menus::row as menu_row;
use super::super::title_pages::{group, properties_bottom, properties_top};
use super::super::{dates, fill, language, own, text};
use super::pages::{cell, fact, list_options, menu, opener, view_page};
use super::{Listing, at, on_homebrew, searched, summary};

pub const STORE: &str = "Harbor Shelf";
pub const ADDRESS: &str = "apps.example.com/shelf.unistore";
/// Its name until its file is read.
const LINKED: &str = "shelf.unistore";
/// The app that Homebrew also has.
pub const TWIN: &str = "Lantern Sync";
/// Apps in the store, and in each filter.
const ALL: usize = 142;
const COUNTS: [usize; 3] = [ALL, 5, 1];
/// Every store a console may add.
pub const STORES: [&str; 8] = [
    STORE,
    "Quiet Corner",
    "Pixel Attic",
    "Driftwood Tools",
    "Small Hours",
    "Tin Robot",
    "Copper Kettle: Games and Tools of the Northern Coast",
    "Yarrow",
];

struct Sample {
    name: &'static str,
    author: &'static str,
    version: &'static str,
    day: &'static str,
    standing: Standing,
    is_twin: bool,
}

const fn sample(
    name: &'static str,
    author: &'static str,
    (version, day): (&'static str, &'static str),
    standing: Standing,
    is_twin: bool,
) -> Sample {
    Sample { name, author, version, day, standing, is_twin }
}

/// Eight apps in the middle of the list.
const APPS: [Sample; 8] = [
    sample("Ember Player", "Tomas Velde", ("v5.0.2", "2026-11-12"), Standing::Installed, false),
    sample("Glass Tides", "Pia Marsh", ("v1.4", "2026-02-27"), Standing::Absent, false),
    sample("Harbor Chat", "Mira Alder", ("v0.8.1", "2026-09-30"), Standing::Installed, false),
    sample("Ink Garden", "Lena Brook", ("2.0", "2025-10-05"), Standing::Absent, false),
    sample(TWIN, "Ivo Penn", ("v3.2.0", "2026-12-01"), Standing::Absent, true),
    sample("Moth Radio", "Oskar Finch", ("v1.9.9", "2026-11-28"), Standing::Update, false),
    sample("Night Ferry", "Dara Quill", ("v0.6", "2024-08-16"), Standing::Absent, false),
    sample("Paper Comet", "Kestrel Labs", ("v1.1.3", "2026-07-07"), Standing::Absent, false),
];

fn row(app: &Sample) -> StoreRow {
    let region = if app.is_twin { text(Label::StripHomebrew) } else { String::new() };
    let (name, detail, version) = (own(app.name), dates::full(app.day), own(app.version));
    StoreRow { name, standing: app.standing, detail, region, version, ..StoreRow::default() }
}

/// The store's apps by name, `cursor` on one.
fn list(cursor: usize) -> Listing {
    Listing {
        section: StoreSection::Homebrew,
        rows: APPS.iter().map(row).collect(),
        cursor: Some(cursor),
        first: 48,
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

/// The list of apps `screen`, as the store `name`.
fn named(name: &str, mut screen: TopScreen) -> TopScreen {
    let Top::Store(list) = screen.body else { panic!("not the Store") };
    let shift = added_pills_rest(language().locale(), (name, list.filter), &list.counts, &list.search, 0);
    screen.body = Top::AddedStore(Box::new(AddedList { store: own(name), list: StoreList { shift, ..list } }));
    screen
}

/// The list under a page or a question.
fn under(focus: Focus) -> TopScreen {
    named(STORE, list(4).under(focus))
}

/// The store under `check`, which `cause` and `advice` explain.
fn store(check: StoreCheck, why: Option<(Label, Label)>) -> AddedStore {
    let (cause, advice) = why.map_or_else(Default::default, |(cause, advice)| (sentence(cause), sentence(advice)));
    let is_read = why.is_none() && check == StoreCheck::Current;
    AddedStore {
        name: if is_read { own(STORE) } else { own(LINKED) },
        author: if is_read { own("Mira Alder") } else { String::new() },
        address: own(ADDRESS),
        check,
        checked: if is_read { capitalized(&fill(Label::ValueCheckedAt, &["13:20"])) } else { String::new() },
        cause,
        advice,
    }
}

/// `label`'s text as a line of its own starts.
pub fn sentence(label: Label) -> String {
    capitalized(&text(label))
}

/// An added store's panel over `card`, if any.
fn panel(
    filter: StoreFilter,
    card: Option<StoreDetail>,
    position: &str,
    twin: &str,
    store: AddedStore,
) -> BottomScreen {
    let screen = super::panel((StoreSection::Homebrew, filter), card.map(StoreItem::App), position);
    let Bottom::StorePanel(panel) = screen.body else { panic!("not the Store") };
    on_homebrew(Bottom::AddedStore(Box::new(AddedPanel { panel: *panel, twin: own(twin), store })))
}

fn detail(app: &Sample, version: &str, day: &str, description: &str) -> StoreDetail {
    StoreDetail {
        name: own(app.name),
        author: own(app.author),
        licence: String::new(),
        stars: String::new(),
        categories: vec![own("Utility"), own("save-tool")],
        version: own(version),
        installed: String::new(),
        is_recorded: false,
        is_standing_recorded: false,
        is_newest: false,
        day: dates::full(day),
        description: own(description),
        standing: app.standing,
        found: None,
        icon: None,
        doing: None,
    }
}

/// The app that Homebrew also has.
fn twin_card() -> StoreDetail {
    let description = "Keeps your save files in step between this console and a shared folder on your network.";
    detail(&APPS[4], "1.3.0", "2026-11-22", description)
}

fn update_card() -> StoreDetail {
    let description = "Plays internet radio streams and remembers your stations, with a sleep timer and a clock.";
    let found = Some(Found::File(own("/3ds/radio/moth-radio.3dsx")));
    StoreDetail { installed: own("0.8.2"), found, ..detail(&APPS[5], "0.9.0", "2026-10-30", description) }
}

/// The selected app's card.
pub fn twin_panel() -> BottomScreen {
    panel(StoreFilter::All, Some(twin_card()), &at(53, ALL), TWIN, store(StoreCheck::Current, None))
}

/// No row selected: the card tells of the store.
fn bare(check: StoreCheck, why: Option<(Label, Label)>) -> BottomScreen {
    panel(StoreFilter::All, None, "", "", store(check, why))
}

/// A section's row, `value` telling its state.
fn section_row(name: String, value: Option<(Label, Tone)>, is_used: bool) -> MenuRow {
    let (value, tone) = value.map_or((String::new(), Tone::Muted), |(label, tone)| (text(label), tone));
    MenuRow { name, value, note: String::new(), tone, opens: Opens::Value(is_used), is_enabled: true }
}

/// The Store page over `stores`, the `used` one checked.
fn sections(stores: &[&str], states: &[(usize, Label, Tone)], used: usize, view: (usize, usize)) -> BottomScreen {
    let kept = [text(Label::StoreUniversalDb)];
    let row = |(at, name)| {
        let state = states.iter().find(|(place, ..)| *place == at).map(|(_, label, tone)| (*label, *tone));
        section_row(name, state, at == used)
    };
    let mut rows: Vec<MenuRow> =
        kept.into_iter().chain(stores.iter().map(|name| own(name))).enumerate().map(row).collect();
    rows.push(if stores.len() == STORES.len() {
        menu_row(Label::StoreAdd, &sentence(Label::FixRemoveStore), Tone::Muted, false, false)
    } else {
        menu_row(Label::StoreAdd, "", Tone::Plain, true, true)
    });
    let (cursor, first) = view;
    let mut screen = menu(Tab::Homebrew, text(Label::ViewStore), Label::HeadView, rows, cursor);
    if let Bottom::Menu(menu) = &mut screen.body {
        // The app hands over the rows in sight alone.
        let end = menu.rows.rows.len().min(first + ui::screens::MENU_ROWS);
        menu.rows.rows = menu.rows.rows[first..end].to_vec();
        menu.rows.cursor = Some(cursor - first);
        menu.rows.first = first;
    }
    screen
}

/// The Store page on its last row, `count` stores added.
pub fn sections_adding(count: usize) -> BottomScreen {
    sections(&STORES[..count], &[], 0, (1 + count, 0))
}

/// The app's rows, the list's, then the store's.
fn options(name: &str, app: &[Label]) -> BottomScreen {
    let rows = [Label::StoreDetails].iter().chain(app).chain([&Label::StoreShots, &Label::StoreUpdateAll]);
    let rows = rows.map(|label| menu_row(*label, "", Tone::Plain, true, true)).collect();
    let mut screen = list_options(Tab::Homebrew, own(name), rows, "");
    if let Bottom::Menu(menu) = &mut screen.body {
        menu.rows.rows.push(menu_row(Label::StoreForget, "", Tone::Plain, true, true));
        menu.rows.total += 1;
    }
    screen
}

/// The same page scrolled to its end.
fn scrolled(mut screen: BottomScreen) -> BottomScreen {
    if let Bottom::Menu(menu) = &mut screen.body {
        let first = menu.rows.rows.len() - ui::screens::MENU_ROWS;
        menu.rows.rows.drain(..first);
        menu.rows.first = first;
        menu.rows.cursor = Some(ui::screens::MENU_ROWS - 1);
    }
    screen
}

/// Sorts by what a store's file always tells.
fn view() -> BottomScreen {
    let store = ui::model::Cell { value: own(STORE), ..opener(Label::ViewStore, Label::StoreUniversalDb) };
    let category = ui::model::Cell { opens_more: true, ..cell(Label::ViewCategory, &text(Label::ChipAll)) };
    let sorts = &[Label::ViewKeyName, Label::ViewKeyNewest];
    view_page(Tab::Homebrew, Some(store), sorts, 0, Label::ViewAscending, vec![category], 0)
}

/// The store's facts, then every fact of the card.
fn details(app: &StoreDetail, twin: &str, first: usize) -> (TopScreen, BottomScreen) {
    let mut facts = vec![
        fact(Label::FactAuthor, &app.author),
        fact(Label::FactCategories, &app.categories.join(", ")),
        fact(Label::ReleaseLatest, &app.version),
        fact(Label::ReleaseReleased, &app.day),
    ];
    if !twin.is_empty() {
        facts.push(fact(Label::FactTwin, twin));
    }
    facts.push(fact(Label::FactAbout, &app.description));
    let from = vec![
        fact(Label::FactAuthor, "Mira Alder"),
        fact(Label::DiagAddress, ADDRESS),
        fact(Label::FactChecked, "13:20"),
    ];
    let here = vec![fact(Label::FactStatus, &text(app.standing.label()))];
    let mut store = group(Label::GroupHomebrew, from);
    store.heading = own(STORE);
    let groups = [store, group(Label::GroupApp, facts), group(Label::GroupHere, here)];
    let mut screen = properties_bottom(&app.name, &app.author, None, &groups);
    if let Bottom::Pager(pager) = &mut screen.body {
        pager.first = first.min(pager.total - pager.shown);
    }
    (properties_top(&groups, first), BottomScreen { tab: Tab::Homebrew, ..screen })
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let unmatched = Listing { search: own("zither"), counts: vec![0, 0, 0], ..list(0).unmatched(StoreFilter::All, 0) };
    let failed = Listing { check: StoreCheck::Failed, ..list(4) };
    let unread = Listing { check: StoreCheck::Unread, ..list(4) };
    let empty = Listing { counts: vec![0, 0, 0], ..list(0).unmatched(StoreFilter::All, 0) };
    vec![
        ("store-added-list", named(STORE, list(4).top())),
        ("store-added-list-update", named(STORE, list(5).top())),
        ("store-added-list-long", named(STORES[6], list(1).top())),
        ("store-added-list-checking", named(LINKED, list(0).unchecked(StoreCheck::Checking).top())),
        ("store-added-list-refused", named(LINKED, list(0).unchecked(StoreCheck::Failed).top())),
        ("store-added-list-failed", named(STORE, failed.top())),
        ("store-added-list-unread", named(STORE, unread.top())),
        ("store-added-list-empty", named(STORE, empty.top())),
        ("store-added-list-none", named(STORE, unmatched.top())),
        ("store-added-options", under(Focus::Item)),
        ("store-added-options-update-end", named(STORE, list(5).under(Focus::Item))),
        ("store-added-view", under(Focus::List)),
        ("store-added-details", details(&twin_card(), TWIN, 0).0),
        ("store-added-details-end", details(&twin_card(), TWIN, usize::MAX).0),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let refused = |cause, advice| bare(StoreCheck::Failed, Some((cause, advice)));
    let of_store = || store(StoreCheck::Current, None);
    vec![
        ("store-added-panel", twin_panel()),
        ("store-added-panel-update", panel(StoreFilter::All, Some(update_card()), &at(54, ALL), "", of_store())),
        ("store-added-panel-checking", bare(StoreCheck::Checking, None)),
        ("store-added-panel-refused", refused(Label::ErrorNotAStore, Label::FixCheckLink)),
        ("store-added-panel-refused-format", refused(Label::ErrorStoreVersion, Label::FixReportIfLasts)),
        ("store-added-panel-refused-many", refused(Label::ErrorStoreTooManyApps, Label::FixReportIfLasts)),
        ("store-added-panel-refused-server", refused(Label::ErrorSecureFailed, Label::FixRetryLater)),
        ("store-added-panel-unread", bare(StoreCheck::Unread, Some((Label::ErrorFailed, Label::FixTryAgain)))),
        ("store-added-panel-empty", bare(StoreCheck::Current, None)),
        ("store-added-panel-none", searched(bare(StoreCheck::Current, None))),
        ("store-added-sections-none", sections(&[], &[], 0, (0, 0))),
        ("store-added-sections-two", sections(&STORES[..2], &[], 1, (1, 0))),
        ("store-added-sections-full", sections(&STORES, &[], 1, (1, 0))),
        ("store-added-sections-full-end", sections(&STORES, &[], 1, (9, 4))),
        (
            "store-added-sections-checking",
            sections(&[STORE, LINKED], &[(2, Label::StoreChecking, Tone::Muted)], 0, (2, 0)),
        ),
        ("store-added-sections-failed", sections(&STORES[..2], &[(2, Label::StoreCheckFailed, Tone::Warn)], 0, (0, 0))),
        ("store-added-options", options(TWIN, &[Label::StoreInstall])),
        ("store-added-options-update-end", scrolled(options("Moth Radio", &[Label::StoreUpdate, Label::StoreRemove]))),
        ("store-added-view", view()),
        ("store-added-details", details(&twin_card(), TWIN, 0).1),
        ("store-added-details-end", details(&twin_card(), TWIN, usize::MAX).1),
    ]
}
