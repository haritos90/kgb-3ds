//! FIRM rows and cards: the running Luma3DS and its payloads.

use ui::lang::Label;
use ui::model::{
    Attribute, Badge, Bottom, BottomScreen, CardType, CellValue, FactGroup, Focus, List, Menu, MenuRow, Opens, Tab,
    TitleFilter, TitleLine, TitleList, TitleRow, Tone, Top, TopScreen,
};

use super::dates;
use super::lists::{actions_hint, lone, pills_at, titles_bottom};
use super::title_pages::{group, properties_bottom, properties_top};
use super::title_table::{Card, dash, file_form, panel as table_panel, plain, said, toned};
use super::titles::{brew, brews, bytes, fact, section};
use super::{MB, own, text};

/// Shown for a value that does not apply.
const NONE: &str = "—";
const GODMODE9_BYTES: f64 = 1.2 * MB;
const OPEN_AGB_FIRM_BYTES: f64 = 112_128.0;
const GODMODE9_PATH: &str = "/luma/payloads/GodMode9.firm";
/// All, games, system and homebrew with the three FIRMs.
const COUNTS: [usize; 7] = [14, 2, 0, 0, 0, 1, 11];

/// A FIRM's row: no icon, its version or day.
fn firm(name: &str, (detail, tone): (&str, Tone), size: String) -> TitleLine {
    let badge = Some(Badge::Form(text(Label::FormFirm)));
    let (name, detail) = (own(name), own(detail));
    TitleLine::Title(TitleRow { icon: None, name, badge, detail, is_recorded: false, tone, size, doing: None })
}

/// Homebrew by name, the FIRMs among them; `is_newer` dates them.
fn homebrew(is_newer: bool) -> Vec<TitleLine> {
    let tone = |i: usize| match i {
        1 | 2 => Tone::Warn,
        5 => Tone::Muted,
        _ => Tone::Plain,
    };
    let brews: Vec<TitleLine> = (brews().iter().enumerate())
        .map(|(i, (name, form, detail, amount))| {
            brew((i != 3).then_some(i as u32), name, *form, (detail, tone(i)), amount * MB)
        })
        .collect();
    let (day, tone) = if is_newer { ("2025-04-14", Tone::Warn) } else { ("2026-03-14", Tone::Plain) };
    let (godmode, agb) =
        if is_newer { (("2.2.1", Tone::Warn), (day, tone)) } else { (("2.2.3", Tone::Plain), (day, tone)) };
    let firms = [
        firm("GodMode9", godmode, bytes(GODMODE9_BYTES)),
        firm("Luma3DS", ("13.5.0", Tone::Plain), own(NONE)),
        firm("open_agb_firm.firm", (&dates::full(agb.0), agb.1), bytes(OPEN_AGB_FIRM_BYTES)),
    ];
    let [godmode, luma, agb] = firms;
    let mut rows = vec![section(Label::SectionHomebrew, COUNTS[6])];
    rows.extend(brews[..5].iter().cloned().chain([godmode]).chain([
        brews[5].clone(),
        luma,
        brews[6].clone(),
        agb,
        brews[7].clone(),
    ]));
    rows
}

/// Homebrew scrolled to the FIRMs, the cursor at `at`.
pub(super) fn firm_list(is_newer: bool, at: usize) -> TopScreen {
    const FIRST: usize = 3;
    let lines = homebrew(is_newer);
    let total = lines.len();
    let rows = lines.into_iter().skip(FIRST).take(ui::screens::TITLE_LIST_ROWS).collect();
    let sizes: f64 = brews().iter().map(|(.., amount)| amount * MB).sum();
    let body = TitleList {
        search: String::new(),
        summary: bytes(sizes + GODMODE9_BYTES + OPEN_AGB_FIRM_BYTES),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::Homebrew,
        shift: pills_at(TitleFilter::Homebrew, &COUNTS),
        focus: Focus::None,
        counts: COUNTS,
        rows: List { rows, cursor: Some(at - FIRST), first: FIRST, total },
    };
    TopScreen { hints: actions_hint(true), ..lone(Top::Titles(body)) }
}

/// A FIRM's card: `version`, and `latest` when newer.
fn panel(name: &str, form: CellValue, via: CellValue, (version, latest): (&str, &str), position: &str) -> BottomScreen {
    let latest = if latest.is_empty() { dash() } else { toned(latest, Tone::Good) };
    let card = Card::new(CardType::Homebrew, name)
        .said(Attribute::Type, Label::TitleTypeHomebrew)
        .with(Attribute::Form, form)
        .with(Attribute::Via, via)
        .with(Attribute::Version, plain(version))
        .with(Attribute::Latest, latest);
    titles_bottom(table_panel(card, TitleFilter::Homebrew, position))
}

/// A payload Luma3DS starts.
fn payload(name: &str, versions: (&str, &str), position: &str) -> BottomScreen {
    panel(name, plain(&file_form(Label::FormFirm)), said(Label::ViaLuma), versions, position)
}

/// GodMode9: a newer release, or the newest.
fn godmode9(is_newer: bool) -> BottomScreen {
    payload("GodMode9", if is_newer { ("2.2.1", "2.2.3") } else { ("2.2.3", "") }, "6 of 11")
}

/// open_agb_firm carries no version: Version and Latest stay dashes.
fn open_agb_firm() -> BottomScreen {
    payload("open_agb_firm.firm", ("", ""), "10 of 11")
}

/// Luma3DS as its kernel reports it: a version, no file.
pub(super) fn luma(is_newer: bool) -> BottomScreen {
    panel("Luma3DS", dash(), dash(), if is_newer { ("13.4.0", "13.5.0") } else { ("13.5.0", "") }, "8 of 11")
}

/// A FIRM's actions: Launch dimmed, its file and properties.
fn actions(name: &str, rows: &[Label]) -> BottomScreen {
    let row = |label: &Label| match label {
        Label::TitleLaunch => super::title_menus::launch_off(Label::TitleLaunchNoApp),
        _ => MenuRow {
            name: text(*label),
            value: String::new(),
            note: String::new(),
            tone: Tone::Plain,
            opens: Opens::Page,
            is_enabled: true,
        },
    };
    let menu = Menu {
        title: own(name),
        note: text(Label::HeadOptions),
        has_back: true,
        rows: List { rows: rows.iter().map(row).collect(), cursor: Some(0), first: 0, total: rows.len() },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::Titles, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// Universal-DB's newest release of a FIRM.
fn release_group(latest: &str, released: &str, about: &str) -> FactGroup {
    let facts =
        vec![fact(Label::ReleaseLatest, latest), fact(Label::ReleaseReleased, released), fact(Label::FactAbout, about)];
    group(Label::GroupHomebrew, facts)
}

/// GodMode9's version, file, size and day, then its release.
fn godmode9_groups() -> Vec<FactGroup> {
    let size = bytes(GODMODE9_BYTES);
    let package = vec![
        fact(Label::FactFile, GODMODE9_PATH),
        fact(Label::FactSize, &size),
        fact(Label::FactModified, &dates::with("{2026-04-14}, 09:30")),
    ];
    vec![
        group(Label::GroupTitle, vec![fact(Label::FactVersion, "2.2.3")]),
        group(Label::GroupPackage, package),
        release_group(
            "2.2.3",
            &dates::full("2026-03-31"),
            "GodMode9 Explorer - A full access file browser for the Nintendo 3DS console",
        ),
    ]
}

/// Luma3DS's facts, its game patching as `patching` says.
pub(super) fn luma_groups(patching: &str) -> Vec<FactGroup> {
    let title = vec![
        fact(Label::FactVersion, "13.5.0"),
        fact(Label::FactCommit, "1a2b3c4d"),
        fact(Label::FactGamePatching, patching),
    ];
    vec![
        group(Label::GroupTitle, title),
        release_group("13.5.0", &dates::full("2026-11-02"), "Nintendo 3DS \"Custom Firmware\""),
    ]
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("titles-list-firms", firm_list(true, 6)),
        ("titles-list-firms-current", firm_list(false, 8)),
        ("titles-properties-firm", properties_top(&godmode9_groups(), 0)),
        ("titles-properties-luma", properties_top(&luma_groups(&text(Label::FactOn)), 0)),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("titles-panel-firm", godmode9(true)),
        ("titles-panel-firm-current", godmode9(false)),
        ("titles-panel-firm-date", open_agb_firm()),
        ("titles-panel-luma", luma(false)),
        ("titles-panel-luma-newer", luma(true)),
        (
            "titles-actions-firm",
            actions("GodMode9", &[Label::TitleLaunch, Label::TitleShowInFiles, Label::TitleProperties]),
        ),
        ("titles-properties-firm", properties_bottom("GodMode9", "", None, &godmode9_groups())),
        ("titles-properties-luma", properties_bottom("Luma3DS", "", None, &luma_groups(&text(Label::FactOn)))),
    ]
}
