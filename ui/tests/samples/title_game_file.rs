//! An icon's game file: Options, the sheet once gone, Details.

use ui::lang::Label;
use ui::model::{BottomScreen, Command, FactGroup, Hint, Key, Line, MenuRow, Prompt, Tone, TopScreen};

use super::roms::{forwarder, forwarder_asked};
use super::title_menus::{launch_off, menu_at, row};
use super::title_pages::{group, properties_bottom, properties_top};
use super::titles::fact;
use super::{art, dates, hints, own, text};

const KART: &str = "Dash Karts DS";
const KART_PATH: &str = "/roms/nds/Dash Karts DS (Europe).nds";
/// Wider than the sheet: it keeps its end.
const DEEP_PATH: &str = "/roms/nds/Racing/Kart Series/Dash Karts DS Grand Prix Deluxe Edition (Europe) (Rev 1).nds";
const PRODUCT: &str = "CTR-H-ADKE";

/// A row that opens a page.
fn opening(name: Label) -> MenuRow {
    row(name, "", Tone::Plain, true, true)
}

/// Details to Tickets, as every icon on the SD has.
fn rest() -> Vec<MenuRow> {
    let names = [Label::TitleProperties, Label::TitleSaveData, Label::TitleExport, Label::TitleUninstall];
    names.map(opening).into_iter().chain([row(Label::TitleTickets, "1", Tone::Muted, true, true)]).collect()
}

/// The icon's Options with its game file there.
fn healthy() -> BottomScreen {
    let rows = [opening(Label::TitleLaunch), opening(Label::TitleShowInFiles)];
    menu_at(KART, rows.into_iter().chain(rest()).collect(), 0)
}

/// Options with the game file gone, the cursor on `cursor`.
fn missing(cursor: usize) -> BottomScreen {
    let why = text(Label::TitleLaunchNoFile);
    let files = row(Label::TitleShowInFiles, &why, Tone::Muted, false, false);
    let game_file = row(Label::TitleGameFile, &text(Label::FactGameMissing), Tone::Warn, true, true);
    let rows = [launch_off(Label::TitleLaunchNoFile), files, game_file];
    menu_at(KART, rows.into_iter().chain(rest()).collect(), cursor)
}

/// The sheet the Game file row opens, over the card.
fn sheet(path: &str) -> BottomScreen {
    let lines = vec![
        Line::alone(text(Label::UninstallExpectedAt), Tone::Muted),
        Line::path(path),
        Line::alone(text(Label::UninstallRemovedOnPurpose), Tone::Plain),
    ];
    let prompt = Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: text(Label::UninstallTitle),
        name: own(KART),
        lines,
        cancel: Command::new(Key::B, text(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: Some(art(48, 2)),
        confirm: Some(Command::new(Key::Y, text(Label::ButtonUninstall))),
        is_dangerous: true,
        hint: String::new(),
    };
    BottomScreen { prompt: Some(prompt.into()), ..forwarder(false) }
}

/// The list on the icon while its Options are open.
fn under_menu() -> TopScreen {
    let line: &[(&[Key], &str)] = &[(&[Key::A], &text(Label::HintChoose)), (&[Key::B], &text(Label::HintBack))];
    forwarder_asked(hints(line))
}

/// The list on the icon under the sheet's own keys.
fn under_sheet() -> TopScreen {
    forwarder_asked(vec![Hint::new(vec![Key::B], text(Label::ButtonKeep))])
}

/// The icon's Details: its game file sits with its facts.
fn groups(path: &str, is_gone: bool) -> Vec<FactGroup> {
    let starts = if is_gone { Label::FactGameMissing } else { Label::FactStarts };
    let title = vec![
        fact(Label::FactShortName, KART),
        fact(Label::FactPublisher, "Nintendo"),
        fact(Label::FactType, &text(Label::TitleTypeDsGame)),
        fact(Label::FactTitleId, "000400000FF40001"),
        fact(Label::FactProduct, PRODUCT),
        fact(Label::FactVersion, "1.0.0"),
        fact(starts, path),
    ];
    let package = vec![
        fact(Label::FactSize, "1.2 MB"),
        fact(Label::FactStorage, &text(Label::StorageSd)),
        fact(Label::FactInstalled, &dates::full("2026-10-02")),
    ];
    vec![group(Label::GroupTitle, title), group(Label::GroupPackage, package)]
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("titles-list-icon-menu", under_menu()),
        ("titles-list-icon-uninstall", under_sheet()),
        ("titles-properties-icon", properties_top(&groups(KART_PATH, false), 0)),
        ("titles-properties-icon-missing", properties_top(&groups(KART_PATH, true), 0)),
        ("titles-properties-icon-missing-long", properties_top(&groups(DEEP_PATH, true), 0)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-actions-icon", healthy()),
        ("titles-actions-icon-missing", missing(0)),
        ("titles-actions-icon-missing-row", missing(2)),
        ("titles-panel-icon-uninstall", sheet(KART_PATH)),
        ("titles-panel-icon-uninstall-long", sheet(DEEP_PATH)),
        ("titles-properties-icon", properties_bottom(KART, PRODUCT, Some(2), &groups(KART_PATH, false))),
    ]
}
