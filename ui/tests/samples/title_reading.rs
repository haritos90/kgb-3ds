//! The title list while its titles' files are still read.

use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, CellValue, Focus, List, Part, TitleFilter, TitleLine, TitleList, Tone, TopScreen,
};
use ui::screens::title_pills_rest;

use super::lists::{actions_hint, game_row, lone, title_panel, titles_bottom};
use super::texts::language;
use super::title_table::{Card, dash, tags, toned};
use super::titles::{bytes, section};
use super::{GB, MB, text};

/// Shown for a value still being read.
const PENDING: &str = "…";
/// Read so far: named games, then two by ID.
const NAMED: [(&str, &str, f64); 3] = [
    ("Island Villa: New Day", "EUR", 1.4 * GB),
    ("Puffy: Planet Rover", "EUR", 1.1 * GB),
    ("Quarry Hunters 4 Ultimate", "USA", 2.8 * GB),
];
const UNNAMED: [(&str, f64); 2] = [("0004000000055D00", 812.0 * MB), ("000400000016C600", 3.4 * GB)];

/// Named rows first; unnamed ones wait at the section's end.
fn rows(unnamed: &[(&str, f64)]) -> Vec<TitleLine> {
    let whole = [Part::Whole, Part::Absent, Part::Absent];
    let named = NAMED
        .iter()
        .enumerate()
        .map(|(i, (name, region, amount))| game_row(Some(i), name, region, &bytes(*amount), whole));
    let head = section(Label::SectionGames, NAMED.len() + unnamed.len());
    let unnamed = unnamed.iter().map(|(id, amount)| game_row(None, id, "", &bytes(*amount), whole));
    [head].into_iter().chain(named).chain(unnamed).collect()
}

/// `rows` of 3DS games, with `summary` in the strip.
fn list(rows: Vec<TitleLine>, summary: String, empty: Label) -> TopScreen {
    let games = rows.len().saturating_sub(1);
    let counts = [games, games, 0, 0, 0, 0, 0];
    let cursor = rows.len().checked_sub(1).map(|last| last.min(4));
    let body = TitleList {
        search: String::new(),
        shift: title_pills_rest(language().locale(), &counts, TitleFilter::All, ("", &summary), 0),
        summary,
        empty: text(empty),
        filter: TitleFilter::All,
        focus: Focus::None,
        counts,
        rows: List { total: rows.len(), rows, cursor, first: 0 },
    };
    TopScreen { hints: actions_hint(cursor.is_some()), ..lone(ui::model::Top::Titles(body)) }
}

fn reading() -> TopScreen {
    let total: f64 = NAMED.iter().map(|(.., amount)| amount).chain(UNNAMED.iter().map(|(_, amount)| amount)).sum();
    list(rows(&UNNAMED), bytes(total), Label::EmptyNoTitles)
}

/// `rows` alone: system memory's titles would not list.
fn without_nand(rows: Vec<TitleLine>) -> TopScreen {
    list(rows, text(Label::TitlesNandUnread), Label::EmptyNandUnread)
}

/// An unnamed title: its ID, publisher and DLC pending.
fn card() -> BottomScreen {
    let pending = toned(PENDING, Tone::Muted);
    let parts = [CellValue::Mark(Part::Whole), dash(), pending.clone()];
    let reading = Card::new(CardType::Game, UNNAMED[0].0)
        .tags(&tags("2014", &[], ""))
        .said(Attribute::Type, Label::TitleTypeGame)
        .said(Attribute::Form, Label::FormTitleSd)
        .parts([Part::Whole, Part::Absent, Part::Whole], parts)
        .with(Attribute::Publisher, pending);
    titles_bottom(title_panel(Some(reading.played(None).detail())))
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("titles-list-reading", reading()),
        ("titles-list-nand-unread", without_nand(rows(&[]))),
        ("titles-list-nand-unread-empty", without_nand(Vec::new())),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![("titles-panel-reading", card())]
}
