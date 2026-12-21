//! Titles: each list column and card value keeps one place.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::font::{LABEL, SMALL};
use ui::model::{Bottom, BottomScreen, CardType, TitleLine, Top};
use ui::screens::{BOTTOM, draw_bottom};
use ui::{Canvas, Label, Language};

/// The list's right end, its top, and a row's height.
const LIST_RIGHT: i32 = 388;
const LIST_TOP: i32 = 51;
const ROW_HEIGHT: i32 = 20;
const SECTION_HEIGHT: i32 = 15;
/// Samples with sizes on: games, DS, homebrew, mixed.
const LISTS: [&str; 5] =
    ["titles-list-games", "titles-list-ds", "titles-list-firms", "titles-list-widest", "titles-list-columns-mixed"];

/// The widest size's room; the detail column ends before it.
fn size_room() -> i32 {
    SMALL.width("1,024.0 MB")
}

fn detail_right() -> i32 {
    LIST_RIGHT - size_room() - 8
}

/// Each title row's top, detail and size, as drawn.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn rows(name: &str) -> Vec<(i32, String, String)> {
    let top_screen = sample_top(name);
    let Top::Titles(list) = &top_screen.body else { panic!("{name} is not a title list") };
    let mut y = LIST_TOP;
    let mut found = Vec::new();
    for line in list.rows.rows.iter().take(8) {
        match line {
            TitleLine::Section { .. } => y += SECTION_HEIGHT,
            TitleLine::Title(row) => {
                found.push((y, row.detail.clone(), row.size.clone()));
                y += ROW_HEIGHT;
            }
        }
    }
    found
}

/// The ink's edges within `xs` in the row at `y`.
fn ink(canvas: &Canvas, y: i32, xs: std::ops::Range<i32>) -> Option<(i32, i32)> {
    let plain = [packed(BG), packed(SELECTED)];
    let inked = |x: &i32| (y + 3..y + ROW_HEIGHT - 3).any(|row| !plain.contains(&canvas.pixel(*x, row)));
    let found: Vec<i32> = xs.filter(inked).collect();
    Some((*found.first()?, *found.last()?))
}

#[test]
fn a_detail_ends_at_one_place_in_every_list() {
    let mut edges: Vec<(String, i32)> = Vec::new();
    for name in LISTS {
        let canvas = top(&sample_top(name));
        for (y, detail, _) in rows(name).into_iter().filter(|(_, detail, _)| !detail.is_empty()) {
            let (_, right) = ink(&canvas, y, detail_right() - 80..detail_right() + 8).expect("a detail");
            // A narrow last digit ends up to three short.
            assert!((detail_right() - 3..detail_right()).contains(&right), "{name}: {detail} ends at {right}");
            edges.push((detail, right));
        }
    }
    for (detail, right) in &edges {
        let twins = edges.iter().filter(|(other, _)| other == detail);
        assert!(twins.into_iter().all(|(_, x)| x == right), "{detail} ends at more than one place: {edges:?}");
    }
    assert!(edges.iter().filter(|(detail, _)| detail == "USA").count() >= 6, "{edges:?}");
}

#[test]
fn sizes_end_at_the_right_and_stay_in_their_room() {
    for name in LISTS {
        let canvas = top(&sample_top(name));
        for (y, detail, size) in rows(name).into_iter().filter(|(_, _, size)| size.ends_with('B')) {
            let (left, right) = ink(&canvas, y, detail_right() + 1..LIST_RIGHT + 1).expect("a size");
            assert!((LIST_RIGHT - 2..LIST_RIGHT).contains(&right), "{name}: {size} ends at {right}");
            assert!(detail.is_empty() || left >= LIST_RIGHT - size_room(), "{name}: {size} starts at {left}");
        }
    }
}

/// Where the table's values start: left column, right column.
fn value_lefts(bottom_screen: &BottomScreen, letters: &[String]) -> (Vec<i32>, Vec<i32>) {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_language(samples::texts::language());
    record::start();
    draw_bottom(&mut canvas, bottom_screen);
    let (_, texts) = record::finish_with_texts();
    let rows = TITLE_CARD.1..TITLE_CARD.1 + TITLE_CARD.3;
    let values = texts
        .iter()
        .filter(|drawn| std::ptr::eq(drawn.face, LABEL) && rows.contains(&drawn.y) && !letters.contains(&drawn.text));
    values.map(|drawn| drawn.x).partition(|x| *x < BOTTOM.0 / 2)
}

#[test]
fn a_types_values_keep_their_columns_on_every_card() {
    let letters =
        [Label::PartGame, Label::PartUpdate, Label::PartDlc].map(|label| Language::DEFAULT.text(label).into());
    let mut seen: Vec<(CardType, i32, i32)> = Vec::new();
    for (name, bottom_screen) in samples::bottoms() {
        let Bottom::TitlePanel(title_panel) = &bottom_screen.body else { continue };
        let Some(item) = title_panel.item.as_ref().filter(|_| bottom_screen.prompt.is_none()) else { continue };
        let (left, right) = value_lefts(&bottom_screen, &letters);
        let (Some(&at_left), Some(&at_right)) = (left.first(), right.first()) else {
            panic!("{name}: {left:?} {right:?}")
        };
        assert!(left.iter().chain(&right).all(|x| [at_left, at_right].contains(x)), "{name}: {left:?} {right:?}");
        match seen.iter().find(|(card, ..)| *card == item.card) {
            Some(first) => assert_eq!((first.1, first.2), (at_left, at_right), "{name}: {:?}", item.card),
            None => seen.push((item.card, at_left, at_right)),
        }
    }
    assert_eq!(seen.len(), CardType::ALL.len(), "{seen:?}");
}
