//! The title list while its titles' files are still read.

use ui::lang::Label;
use ui::model::{
    Attribute, BottomScreen, CardType, CellValue, Focus, List, Part, TitleFilter, TitleLine, TitleList, Tone, TopScreen,
};

use super::lists::{actions_hint, game_row, lone, title_panel, titles_bottom};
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
fn rows() -> Vec<TitleLine> {
    let whole = [Part::Whole, Part::Absent, Part::Absent];
    let named = NAMED
        .iter()
        .enumerate()
        .map(|(i, (name, region, amount))| game_row(Some(i), name, region, &bytes(*amount), whole));
    let unnamed = UNNAMED.iter().map(|(id, amount)| game_row(None, id, "", &bytes(*amount), whole));
    [section(Label::SectionGames, NAMED.len() + UNNAMED.len())].into_iter().chain(named).chain(unnamed).collect()
}

fn list() -> TopScreen {
    let rows = rows();
    let total: f64 = NAMED.iter().map(|(.., amount)| amount).chain(UNNAMED.iter().map(|(_, amount)| amount)).sum();
    let counts = [5, 5, 0, 0, 0, 0, 0];
    let list = List { total: rows.len(), rows, cursor: Some(4), first: 0 };
    let body = TitleList {
        search: String::new(),
        summary: bytes(total),
        empty: text(Label::EmptyNoTitles),
        filter: TitleFilter::All,
        shift: 0,
        focus: Focus::None,
        counts,
        rows: list,
    };
    TopScreen { hints: actions_hint(true), ..lone(ui::model::Top::Titles(body)) }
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
    vec![("titles-list-reading", list())]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![("titles-panel-reading", card())]
}
