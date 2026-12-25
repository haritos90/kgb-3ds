//! Lists in a prompt use the screen and answer a finger.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::model::*;
use ui::screens::BOTTOM;

/// A choice's height, and its mark.
const ROW_HEIGHT: usize = 20;
const MARK_LEFT: i32 = 32;
const MARK_SIDE: i32 = 12;

/// The row under a finger at each height, top down.
fn rows_under(bottom_screen: &BottomScreen) -> Vec<usize> {
    let row = |y| if let Some(Touch::Row(row)) = touch(bottom_screen, 160, y) { Some(row) } else { None };
    (0..BOTTOM.1).filter_map(row).collect()
}

/// The rows taps find in the sheet, top down.
fn tapped_rows(name: &str) -> Vec<usize> {
    let mut rows = rows_under(&sample(name));
    rows.dedup();
    rows
}

/// Sample `name` with `count` like choices, the pad on `cursor`.
fn listing(name: &str, count: usize, cursor: usize) -> BottomScreen {
    let mut screen = sample(name);
    let prompt = std::sync::Arc::make_mut(screen.prompt.as_mut().unwrap());
    let row = Choice { is_enabled: true, ..prompt.choices[0].clone() };
    (prompt.choices, prompt.cursor) = (vec![row; count], cursor);
    screen
}

#[test]
fn a_list_covers_the_tabs_before_it_scrolls_and_every_row_can_be_reached() {
    // The store's scripts, then the parts that an uninstall ticks.
    for name in ["store-run", "titles-panel-uninstall"] {
        let shown = |count, cursor| {
            let mut rows = rows_under(&listing(name, count, cursor));
            assert!(rows.chunk_by(|one, other| one == other).all(|row| row.len() >= ROW_HEIGHT), "{name} {count}");
            rows.dedup();
            rows
        };
        assert_eq!((shown(4, 0).len(), shown(5, 0).len()), (4, 5), "{name}");
        let (first, last) = (shown(12, 0), shown(12, 11));
        assert!(first.len() >= 5 && first[0] == 0 && last.last() == Some(&11), "{name}: {first:?} {last:?}");
        for cursor in 0..12 {
            let screen = listing(name, 12, cursor);
            assert!(rows_under(&screen).contains(&cursor), "{name} {cursor}");
            assert!((0..BOTTOM.1).any(|y| sweep(&screen, y).contains(&Touch::Key(Key::Y))), "{name} {cursor}");
        }
    }
}

#[test]
fn ticks_among_picks_keep_a_box_and_the_pad_chooses_nothing() {
    let screen = sample("store-run-add-ons");
    let prompt = screen.prompt.as_ref().unwrap();
    assert!(!prompt.is_picked_by_pad() && sample("store-run").prompt.unwrap().is_picked_by_pad());
    assert_eq!((prompt.picks().len(), prompt.ticks().len(), prompt.choice_buttons().len()), (7, 0, 0));
    // A box fills its corners, a dot leaves them.
    let canvas = bottom(&screen);
    let rows = rows_under(&screen);
    let tops: Vec<i32> = (0..BOTTOM.1).filter(|y| matches!(touch(&screen, 160, *y), Some(Touch::Row(_)))).collect();
    let mark = |row: usize| {
        let top = tops[rows.iter().position(|own| *own == row).unwrap()];
        pixels(&canvas, (MARK_LEFT, top + (ROW_HEIGHT as i32 - MARK_SIDE) / 2 + 1, 2, 2))
    };
    assert_ne!(mark(1), mark(2));
    assert_eq!(mark(2), mark(4), "both ticked");
}

#[test]
fn a_tap_picks_the_row_it_lands_on_counted_from_the_first_of_all() {
    assert_eq!(tapped_rows("store-run"), [0, 1]);
    assert_eq!(tapped_rows("store-run-one"), [0]);
    // Of six scripts, two warnings leave room for four.
    assert_eq!(tapped_rows("store-run-many"), [1, 2, 3, 4]);
}

#[test]
fn a_sheet_of_picks_shows_every_line_it_was_given() {
    for (name, screen) in samples::bottoms() {
        let Some(prompt) = screen.prompt.as_ref().filter(|prompt| !prompt.picks().is_empty()) else { continue };
        assert!(prompt.ticks().is_empty() && prompt.choice_buttons().is_empty(), "{name}");
        record::start();
        let _ = bottom(&screen);
        let drawn = record::finish_with_texts().1;
        for line in &prompt.lines {
            let start: String = line.text.chars().take(12).collect();
            assert!(drawn.iter().any(|text| text.text.starts_with(&start)), "{name} leaves out {}", line.text);
        }
    }
}
