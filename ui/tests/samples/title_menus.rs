//! A title's menus: actions, a file's and the card's.

use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, Focus, Key, List, Menu, MenuRow, Opens, Tab, Tone, TopScreen};

use super::lists::{MONSTER, NAMES, focused, title_list, title_rows};
use super::{LONG_TITLE, hints, own, text};

/// Shown while a value is read.
const PENDING: &str = "…";

pub(super) fn row(name: Label, value: &str, tone: Tone, more: bool, is_enabled: bool) -> MenuRow {
    let opens = if more { Opens::Page } else { Opens::Nothing };
    MenuRow { name: text(name), value: own(value), note: String::new(), tone, opens, is_enabled }
}

/// Launch, dimmed, with `why` it cannot start beside its name.
pub(super) fn launch_off(why: Label) -> MenuRow {
    row(Label::TitleLaunch, &text(why), Tone::Muted, false, false)
}

/// A title's menu over `rows`, the cursor on the first.
pub(super) fn menu_screen(title: &str, rows: Vec<MenuRow>) -> BottomScreen {
    menu_at(title, rows, 0)
}

/// A title's menu over `rows`, the cursor on row `cursor`.
pub(super) fn menu_at(title: &str, rows: Vec<MenuRow>, cursor: usize) -> BottomScreen {
    let menu = Menu {
        title: own(title),
        note: text(Label::HeadOptions),
        has_back: true,
        rows: List { total: rows.len(), rows, cursor: Some(cursor), first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// A `.3dsx` file's menu, Delete lit.
fn file_actions() -> BottomScreen {
    let names = [Label::TitleLaunch, Label::TitleShowInFiles, Label::TitleProperties, Label::TitleDelete];
    menu_at("Checkpoint", names.map(|name| row(name, "", Tone::Plain, true, true)).into(), 3)
}

/// The app's own `.3dsx` menu, Delete dimmed.
fn own_file_actions() -> BottomScreen {
    let names = [Label::TitleLaunch, Label::TitleShowInFiles, Label::TitleProperties, Label::TitleDelete];
    let rows = names.into_iter().enumerate().map(|(at, name)| row(name, "", Tone::Plain, true, at < 3));
    menu_screen("KGB", rows.collect())
}

/// The title's menu; unless `can`, it is the app itself.
fn actions(title: &str, can: bool, tickets: &str) -> BottomScreen {
    let launch =
        if can { row(Label::TitleLaunch, "", Tone::Plain, true, true) } else { launch_off(Label::TitleLaunchRunning) };
    let rows = vec![
        launch,
        row(Label::TitleProperties, "", Tone::Plain, true, true),
        row(Label::TitleExport, "", Tone::Plain, true, can),
        row(Label::TitleUninstall, "", Tone::Plain, true, can),
        row(Label::TitleTickets, tickets, Tone::Muted, true, tickets != "0"),
    ];
    menu_screen(title, rows)
}

/// A listed game's menu, with its way to Store.
fn game_actions(title: &str, tickets: &str) -> BottomScreen {
    let on = |name| row(name, "", Tone::Plain, true, true);
    let rows = vec![
        on(Label::TitleLaunch),
        on(Label::TitleShowInStore),
        on(Label::TitleProperties),
        on(Label::TitleExport),
        on(Label::TitleUninstall),
        row(Label::TitleTickets, tickets, Tone::Muted, true, true),
    ];
    menu_at(title, rows, 1)
}

/// A homebrew's menu, with its way to Homebrew.
fn homebrew_actions(newer: Option<&str>) -> BottomScreen {
    let store = match newer {
        Some(version) => row(Label::StoreUpdate, version, Tone::Good, true, true),
        None => row(Label::TitleShowInHomebrew, "", Tone::Plain, true, true),
    };
    let on = |name| row(name, "", Tone::Plain, true, true);
    let rest = [Label::TitleProperties, Label::TitleExport, Label::TitleUninstall].map(on);
    menu_at("Gearbox Saves", [on(Label::TitleLaunch), store].into_iter().chain(rest).collect(), 1)
}

/// A DS-type app whose files are missing: Launch dimmed.
fn no_files_actions() -> BottomScreen {
    let names = [Label::TitleShowInHomebrew, Label::TitleProperties, Label::TitleExport, Label::TitleUninstall];
    let rows = names.map(|name| row(name, "", Tone::Plain, true, true));
    menu_screen("TWiLight Menu++", [launch_off(Label::StoreStandingNoFiles)].into_iter().chain(rows).collect())
}

/// A title that is no app: Launch and Export dimmed.
fn no_app_actions() -> BottomScreen {
    let rows = vec![
        launch_off(Label::TitleLaunchNoApp),
        row(Label::TitleProperties, "", Tone::Plain, true, true),
        row(Label::TitleExport, "", Tone::Plain, true, false),
        row(Label::TitleUninstall, "", Tone::Plain, true, true),
        row(Label::TitleTickets, "1", Tone::Muted, true, true),
    ];
    menu_screen("Quarry Hunters 4 · DLC", rows)
}

/// The card's game: no Uninstall.
fn card_actions() -> BottomScreen {
    let on = |name| row(name, "", Tone::Plain, true, true);
    let names = [Label::TitleLaunch, Label::TitleProperties, Label::TitleExport, Label::TitleInstall];
    let rows = names.into_iter().chain([Label::TitleSaveCci, Label::TitleConvertCia]).map(on);
    let tickets = row(Label::TitleTickets, "1", Tone::Muted, true, true);
    menu_screen("Island Villa: New Day", rows.chain([tickets]).collect())
}

/// The list while the title's menu is open.
fn under_menu() -> TopScreen {
    let line: &[(&[Key], &str)] = &[(&[Key::A], &text(Label::HintChoose)), (&[Key::B], &text(Label::HintBack))];
    focused(TopScreen { hints: hints(line), ..title_list(title_rows(&NAMES, true), "21.4 GB", Some(5)) }, Focus::Item)
}

/// The list under an open menu.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![("titles-list-menu", under_menu())]
}

/// The menus.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-actions", actions(MONSTER, true, "3")),
        ("titles-actions-off", actions("KGB", false, "0")),
        ("titles-actions-no-app", no_app_actions()),
        ("titles-actions-no-files", no_files_actions()),
        ("titles-actions-loading", actions(MONSTER, true, PENDING)),
        ("titles-actions-long", actions(LONG_TITLE, true, "12")),
        ("titles-actions-file", file_actions()),
        ("titles-actions-file-own", own_file_actions()),
        ("titles-actions-card", card_actions()),
        ("titles-actions-game", game_actions(MONSTER, "3")),
        ("titles-actions-homebrew", homebrew_actions(None)),
        ("titles-actions-homebrew-update", homebrew_actions(Some("2.4.1"))),
    ]
}
