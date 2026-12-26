//! Titles: filters, the View page, properties and prompts.

use ui::lang::Label;
use ui::model::{
    Attribute, Bottom, BottomScreen, Cell, Command, Fact, FactGroup, FactPage, FactRow, FileKind, Focus, Grid, Hint,
    Key, Line, List, Pager, Pair, Prompt, Switch, Tab, TitleFilter, TitleLine, TitleList, TitlePanel, Tone, Top,
    TopScreen,
};
use ui::screens::{PROPERTY_ROWS, PROPERTY_WINDOW, fact_column, property_rows};

use super::dates;
use super::lists::{
    COUNTS, MONSTER, NAMES, actions_hint, detail, focused, lone, pills_at, title_panel, title_rows, titles_bottom,
};
use super::title_more::cancelled;
use super::title_table::{card_of, game, toned};
use super::{LONG_TITLE, art, hints, own, text};

/// Shown while a value is read.
const PENDING: &str = "…";
/// Rows above the Package heading.
const PACKAGE_FIRST: usize = 16;

fn fact(label: Label, value: &str) -> Pair {
    Pair::new(text(label), value)
}

pub(super) fn group(heading: Label, facts: Vec<Pair>) -> FactGroup {
    FactGroup { heading: text(heading), facts, ..FactGroup::default() }
}

/// Quarry Hunters' groups; `read` after the reading ends.
fn game_groups(read: bool) -> Vec<FactGroup> {
    let icon = |value: &'static str| if read { value } else { PENDING };
    let title = vec![
        fact(Label::FactShortName, icon(MONSTER)),
        fact(Label::FactLongName, icon("QUARRY HUNTERS 4 ULTIMATE")),
        fact(Label::FactPublisher, icon("QUARRIX")),
        fact(Label::FactType, &text(Label::TitleTypeGame)),
        fact(Label::FactTitleId, "0004000000126300"),
        fact(Label::FactProduct, "CTR-P-BFGE"),
        fact(Label::FactVersion, "0.0.0"),
        fact(Label::FactRegion, icon("USA")),
        fact(Label::FactRatings, icon("ESRB 13, USK 12, PEGI 12, PEGI PRT 12, BBFC 12, COB 12")),
        fact(Label::FactFlags, icon("HOME Menu, 3D, EULA, Ratings required, Save data, Usage record")),
        fact(Label::FactEula, icon("1.0")),
        fact(Label::FactStreetpass, icon("00126300")),
        fact(Label::FactMatchmaker, icon("00012630 · 0001263000000000")),
    ];
    let package = vec![
        fact(Label::FactSize, "2.8 GB"),
        fact(Label::FactStorage, "SD card"),
        fact(Label::FactInstalled, &dates::with("{2026-11-21}, 18:02")),
        fact(Label::FilesPartBase, "2.7 GB"),
        fact(Label::FilesPartUpdate, "1.2.0 · 48.3 MB"),
        fact(Label::FilesPartDlc, "12 items · 12.7 MB"),
        fact(Label::FactContents, icon("3")),
        fact(Label::FactManual, icon("1.9 MB")),
        fact(Label::FactDownloadPlay, icon("21.4 MB")),
        fact(Label::FactTickets, "3"),
    ];
    let play = vec![
        fact(Label::FactSaveData, "1.2 MB"),
        fact(Label::FactExtraData, icon("00001263 · 4.1 MB")),
        fact(Label::FactPlayTime, "86h 40m"),
        fact(Label::FactLaunches, "124"),
        fact(Label::FactFirst, &dates::with("{2015-02-14}")),
        fact(Label::FactLast, &dates::with("{2026-11-21}")),
    ];
    let store = vec![
        fact(Label::FactReleased, &dates::with("{2015-02-13}")),
        fact(Label::FactGenre, "Action, Adventure, Fighting"),
        fact(Label::FactLanguages, "EN, FR, ES"),
        fact(Label::FactFeatures, "Online play, Local play, StreetPass, Nintendo Network, New 3DS enhanced"),
        fact(Label::FactSoldAs, "Card and download"),
        fact(Label::FactLatestUpdate, "1.3.0"),
        fact(Label::FactLatestDlc, "—"),
    ];
    vec![
        group(Label::GroupTitle, title),
        group(Label::GroupPackage, package),
        group(Label::GroupPlay, play),
        group(Label::GroupStore, store),
    ]
}

/// A European game named in more languages.
fn named_groups() -> Vec<FactGroup> {
    let mut groups = game_groups(true);
    let names = [
        fact(Label::FactShortName, "Harbor Moon"),
        fact(Label::FactLongName, "Harbor Moon"),
        fact(Label::FactPublisher, "Nintendo"),
        Pair::new(own("FR"), own("Harbor Lune")),
        Pair::new(own("DE"), own("Harbor Mond")),
        Pair::new(own("IT, ES"), own("Harbor Luna")),
    ];
    groups[0].facts.splice(..3, names);
    groups
}

/// A Virtual Console game: the system, few facts.
fn console_groups() -> Vec<FactGroup> {
    let mut groups = game_groups(true);
    groups[0].facts[3].value = text(Label::TitleTypeVirtualConsole);
    let store = vec![
        fact(Label::FactReleased, "—"),
        fact(Label::FactGenre, "Action"),
        fact(Label::FactLanguages, "EN"),
        fact(Label::FactFeatures, "—"),
        fact(Label::FactSystem, "Game Boy"),
        fact(Label::FactLatestUpdate, "—"),
        fact(Label::FactLatestDlc, "—"),
    ];
    groups[3].facts = store;
    groups
}

/// Checkpoint as an app: no catalogue row, a release.
fn app_groups() -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactShortName, "Checkpoint"),
        fact(Label::FactLongName, "Fast and simple save manager"),
        fact(Label::FactPublisher, "Bernardo Giordano, FlagBrew"),
        fact(Label::FactType, &text(Label::TitleTypeHomebrew)),
        fact(Label::FactTitleId, "000400000BCFFF00"),
        fact(Label::FactProduct, "CTR-HB-CKPT"),
        fact(Label::FactVersion, "5.2.0"),
        fact(Label::FactRegion, "Region free"),
        fact(Label::FactRatings, "—"),
        fact(Label::FactFlags, "HOME Menu"),
        fact(Label::FactEula, "0.0"),
        fact(Label::FactStreetpass, "—"),
        fact(Label::FactMatchmaker, "—"),
    ];
    let package = vec![
        fact(Label::FactSize, "2.9 MB"),
        fact(Label::FactStorage, "SD card"),
        fact(Label::FactInstalled, &dates::with("{2026-02-02}, 10:14")),
        fact(Label::FilesPartBase, "2.9 MB"),
        fact(Label::FactContents, "1"),
        fact(Label::FactManual, "—"),
        fact(Label::FactDownloadPlay, "—"),
        fact(Label::FactTickets, "1"),
    ];
    let play = vec![
        fact(Label::FactSaveData, "—"),
        fact(Label::FactExtraData, "—"),
        fact(Label::FactScreenTime, "1h 35m"),
        fact(Label::FactLaunches, "14"),
        fact(Label::FactFirst, &dates::with("{2026-02-02}")),
        fact(Label::FactLast, &dates::with("{2026-11-24}")),
    ];
    let homebrew = vec![
        fact(Label::ReleaseLatest, "5.3.0"),
        fact(Label::ReleaseReleased, &dates::with("{2026-10-13}")),
        fact(Label::FactAlso, "3DSX"),
        fact(Label::FactAbout, "Fast and simple save manager."),
    ];
    vec![
        group(Label::GroupTitle, title),
        group(Label::GroupPackage, package),
        group(Label::GroupPlay, play),
        group(Label::GroupStore, Vec::new()),
        group(Label::GroupHomebrew, homebrew),
    ]
}

/// The app whose version KGB's record alone tells.
fn recorded_groups() -> Vec<FactGroup> {
    let mut groups = app_groups();
    groups[0].facts[6].value = own("—");
    groups[4].facts.insert(0, fact(Label::ReleaseRecorded, "5.2.0"));
    groups
}

/// A `.3dsx` file's groups.
fn file_groups() -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactShortName, "Checkpoint"),
        fact(Label::FactLongName, "Fast and simple save manager"),
        fact(Label::FactPublisher, "Bernardo Giordano, FlagBrew"),
        fact(Label::FactType, &text(Label::TitleTypeHomebrew)),
        fact(Label::FactRegion, "Region free"),
        fact(Label::FactRatings, "—"),
        fact(Label::FactFlags, "HOME Menu"),
        fact(Label::FactEula, "0.0"),
        fact(Label::FactStreetpass, "—"),
        fact(Label::FactMatchmaker, "—"),
    ];
    let package = vec![
        fact(Label::FactFile, "/3ds/Checkpoint/Checkpoint.3dsx"),
        fact(Label::FactSize, "2.7 MB"),
        fact(Label::FactModified, &dates::with("{2026-02-02}, 10:12")),
    ];
    let homebrew = vec![
        fact(Label::ReleaseLatest, "3.10.1"),
        fact(Label::ReleaseReleased, &dates::with("{2026-10-13}")),
        fact(Label::FactAbout, "Fast and simple save manager."),
    ];
    vec![group(Label::GroupTitle, title), group(Label::GroupPackage, package), group(Label::GroupHomebrew, homebrew)]
}

/// Package and play groups with dates past the clock.
fn ahead_groups() -> Vec<FactGroup> {
    let ahead = |group: FactGroup, at: Vec<usize>| {
        let toned = at.into_iter().map(|at| (at, Tone::Warn)).collect();
        FactGroup { toned, note: text(Label::NoteClockAhead), ..group }
    };
    let package = vec![
        fact(Label::FactFile, "/3ds/Checkpoint/Checkpoint.3dsx"),
        fact(Label::FactSize, "2.7 MB"),
        fact(Label::FactModified, &dates::with("{2052-05-27}, 10:12")),
    ];
    let play = vec![
        fact(Label::FactScreenTime, "1h 35m"),
        fact(Label::FactLaunches, "14"),
        fact(Label::FactFirst, &dates::with("{2026-02-02}")),
        fact(Label::FactLast, &dates::with("{2052-05-27}")),
    ];
    vec![ahead(group(Label::GroupPackage, package), vec![2]), ahead(group(Label::GroupPlay, play), vec![3])]
}

/// A game's card whose last play is past the clock.
fn ahead_card() -> BottomScreen {
    let ahead = toned(&dates::full("2052-05-27"), Tone::Warn);
    card_of(game(MONSTER).played(Some((10, 1, "2052-05-27"))).with(Attribute::Last, ahead))
}

/// The window of `groups` from `first`, as the app slices.
pub(super) fn properties_top(groups: &[FactGroup], first: usize) -> TopScreen {
    let rows = property_rows(groups);
    let (total, value_left) = (rows.len(), fact_column(rows.iter().filter_map(FactRow::label)));
    let first = first.min(total.saturating_sub(PROPERTY_ROWS));
    let shown = rows.into_iter().skip(first).take(PROPERTY_ROWS).collect();
    let rows = List { rows: shown, cursor: None, first, total };
    let body = Top::Properties(FactPage { rows, shift: 0, value_left });
    TopScreen { hints: hints(&[(&[Key::B], "Back")]), ..lone(body) }
}

pub(super) fn properties_bottom(name: &str, detail: &str, icon: Option<u32>, groups: &[FactGroup]) -> BottomScreen {
    let total = property_rows(groups).len();
    let body = Pager {
        window: PROPERTY_WINDOW,
        shift: 0,
        header: None,
        head: text(Label::HeadProperties),
        name: own(name),
        detail: own(detail),
        icon: icon.map(|hue| art(48, hue)),
        kind: FileKind::Package,
        first: 0,
        shown: total.min(PROPERTY_ROWS),
        total,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Pager(body), prompt: None, flow: None, held: None }
}

/// The column switches of the View page, in its order.
const COLUMNS: [Label; 4] =
    [Label::ViewPartsColumn, Label::ViewRegionColumn, Label::ViewVersionColumn, Label::ViewSizeColumn];

/// The View page with `on` in use and `shown` columns.
fn view(on: usize, order: Label, shown: [bool; 4], cursor: usize) -> BottomScreen {
    let key = |(i, label): (usize, Label)| Cell {
        label: text(label),
        value: String::new(),
        is_enabled: true,
        is_current: i == on,
        opens_more: false,
        switch: None,
    };
    let keys = [Label::ViewKeyName, Label::ViewKeyInstallDate, Label::ViewKeySize].into_iter().enumerate().map(key);
    let turn = Cell {
        label: text(Label::ViewOrder),
        value: text(order),
        is_enabled: true,
        is_current: false,
        opens_more: false,
        switch: None,
    };
    let column = |(label, is_on): (Label, bool)| Cell {
        label: text(label),
        value: String::new(),
        is_enabled: true,
        is_current: false,
        opens_more: false,
        switch: Some(Switch { is_on, default: None }),
    };
    let switches = COLUMNS.into_iter().zip(shown).map(column);
    let grid = Grid {
        title: text(Label::HeadView),
        note: text(Label::ViewSectionsStay),
        columns: 1,
        cells: keys.chain([turn]).chain(switches).collect(),
        cursor,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Grid(grid), prompt: None, flow: None, held: None }
}

/// The Games section alone, its pill and chip lit.
fn games_top() -> TopScreen {
    let head = TitleLine::Section { name: text(Label::SectionGames), count: COUNTS[1] };
    let rows: Vec<TitleLine> = [head].into_iter().chain(title_rows(&NAMES[..7], true)).collect();
    let body = TitleList {
        search: String::new(),
        summary: own("19.6 GB"),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::Games,
        shift: pills_at(TitleFilter::Games, &COUNTS),
        focus: Focus::None,
        counts: COUNTS,
        rows: List { rows, cursor: Some(2), first: 0, total: COUNTS[1] + 1 },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

fn games_panel() -> BottomScreen {
    titles_bottom(TitlePanel { filter: TitleFilter::Games, ..title_panel(Some(detail(MONSTER))) })
}

/// A list whose bottom line names a prompt's keys.
fn asked_top(cancel: Label) -> TopScreen {
    let cancel = text(cancel);
    let hints = vec![Hint::new(vec![Key::B], cancel)];
    let rows = super::lists::title_list(title_rows(&NAMES, true), "21.4 GB", Some(5));
    focused(TopScreen { hints, ..rows }, Focus::Item)
}

/// Launching, with `jobs` running.
fn launch(jobs: usize) -> BottomScreen {
    let prompt = Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::PromptLaunchTitle),
        name: own(MONSTER),
        lines: [Line::new(text(Label::PromptLaunchCloses), Tone::Muted)].into_iter().chain(cancelled(jobs)).collect(),
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: Some(art(48, 0)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonLaunch))),
        is_dangerous: jobs > 0,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..titles_bottom(title_panel(Some(detail(MONSTER)))) }
}

/// Removing an app that has one part.
fn uninstall_one(saves: bool) -> BottomScreen {
    let size = Fact { label: text(Label::FactSize), value: own("2.9 MB"), tone: Tone::Plain, mark: None };
    let prompt = Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::UninstallTitle),
        name: own("Checkpoint"),
        lines: saves.then(|| Line::new(text(Label::UninstallSavesRemoved), Tone::Warn)).into_iter().collect(),
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: vec![size],
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: Some(art(48, 1)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonUninstall))),
        is_dangerous: true,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..titles_bottom(title_panel(Some(detail(MONSTER)))) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let line: &[(&[Key], &str)] = &[(&[Key::A], "Choose"), (&[Key::B], "Back")];
    let viewing =
        TopScreen { hints: hints(line), ..super::lists::title_list(title_rows(&NAMES, true), "21.4 GB", Some(5)) };
    let viewing = focused(viewing, Focus::List);
    vec![
        ("titles-list-games", games_top()),
        ("titles-list-view", viewing),
        ("titles-list-launch", asked_top(Label::ButtonKeep)),
        ("titles-list-uninstall", asked_top(Label::ButtonKeep)),
        ("titles-properties", properties_top(&game_groups(true), 0)),
        ("titles-properties-package", properties_top(&game_groups(true), PACKAGE_FIRST)),
        ("titles-properties-end", properties_top(&game_groups(true), usize::MAX)),
        ("titles-properties-console-end", properties_top(&console_groups(), usize::MAX)),
        ("titles-properties-reading", properties_top(&game_groups(false), 0)),
        ("titles-properties-reading-package", properties_top(&game_groups(false), PACKAGE_FIRST)),
        ("titles-properties-names", properties_top(&named_groups(), 0)),
        ("titles-properties-app", properties_top(&app_groups(), 0)),
        ("titles-properties-app-end", properties_top(&app_groups(), usize::MAX)),
        ("titles-properties-app-recorded", properties_top(&recorded_groups(), usize::MAX)),
        ("titles-properties-file", properties_top(&file_groups(), 0)),
        ("titles-properties-file-end", properties_top(&file_groups(), usize::MAX)),
        ("titles-properties-ahead", properties_top(&ahead_groups(), 0)),
    ]
    .into_iter()
    .chain(super::title_types::tops())
    .collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-games", games_panel()),
        ("titles-view", view(0, Label::ViewAscending, [true; 4], 0)),
        ("titles-view-date", view(1, Label::ViewDescending, [true; 4], 1)),
        ("titles-view-columns", view(0, Label::ViewAscending, [false, true, true, false], 7)),
        ("titles-panel-launch", launch(3)),
        ("titles-panel-launch-idle", launch(0)),
        ("titles-panel-launch-one", launch(1)),
        ("titles-panel-uninstall-one", uninstall_one(true)),
        ("titles-panel-uninstall-update", uninstall_one(false)),
        ("titles-properties", properties_bottom(MONSTER, "QUARRIX", Some(0), &game_groups(true))),
        (
            "titles-properties-file",
            properties_bottom("Checkpoint", "Bernardo Giordano, FlagBrew", Some(1), &file_groups()),
        ),
        ("titles-panel-ahead", ahead_card()),
        ("titles-properties-long", properties_bottom(LONG_TITLE, "", None, &game_groups(false))),
    ]
    .into_iter()
    .chain(super::title_types::bottoms())
    .collect()
}
