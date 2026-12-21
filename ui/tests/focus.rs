//! The top list shows what the open menu acts on.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::{Focus, TopScreen};
use ui::palette::Palette;
use ui::screens::{TOP, draw_top};

const ROWS_TOP: i32 = 51;
const ROW_HEIGHT: i32 = 20;
const ROWS_SHOWN: i32 = 8;
/// Inside the bar at a targeted row's left edge.
const EDGE_X: i32 = 1;
/// Between that bar and a row's first mark.
const BAND_X: i32 = 5;

fn drawn(top_screen: &TopScreen, palette: &'static Palette) -> Canvas {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(palette);
    draw_top(&mut canvas, top_screen);
    canvas
}

fn with(name: &str, focus: Focus) -> TopScreen {
    let mut top_screen = sample_top(name);
    top_screen.body.set_focus(focus);
    top_screen
}

/// Lines of the list whose band shows `color`.
fn lines_with(canvas: &Canvas, color: u32) -> usize {
    (ROWS_TOP..ROWS_TOP + ROWS_SHOWN * ROW_HEIGHT).filter(|y| canvas.pixel(BAND_X, *y) == packed(color)).count()
}

/// Rows showing `color` at `x`.
fn rows_at(canvas: &Canvas, x: i32, color: u32) -> Vec<i32> {
    (0..ROWS_SHOWN).filter(|i| canvas.pixel(x, ROWS_TOP + i * ROW_HEIGHT + 1) == packed(color)).collect()
}

/// Rows whose band shows `color`.
fn rows_with(canvas: &Canvas, color: u32) -> Vec<i32> {
    rows_at(canvas, BAND_X, color)
}

/// Whether any pixel of `area` shows `color`.
fn shows(canvas: &Canvas, area: Area, color: u32) -> bool {
    pixels(canvas, area).contains(&packed(color))
}

#[test]
fn an_item_menu_tints_the_selected_row_only() {
    for palette in palettes() {
        let canvas = drawn(&with("browse-actions-one", Focus::Item), palette);
        assert_eq!(rows_with(&canvas, palette.warning_band), [5]);
        assert_eq!(rows_at(&canvas, EDGE_X, palette.target), [5]);
        assert_eq!(rows_with(&canvas, palette.selected_band), []);
    }
}

#[test]
fn an_item_menu_tints_the_marked_rows_when_several_are_marked() {
    for palette in palettes() {
        let canvas = drawn(&sample_top("browse-actions"), palette);
        assert_eq!(rows_with(&canvas, palette.warning_band), [3, 5]);
        assert_eq!(rows_at(&canvas, EDGE_X, palette.target), [3, 5]);
    }
}

#[test]
fn what_a_menu_acts_on_leaves_the_chosen_colour_for_the_target() {
    let row = |i: i32| (0, ROWS_TOP + i * ROW_HEIGHT, 30, ROW_HEIGHT);
    let summary = (150, 24, 180, 18);
    for palette in palettes() {
        let acted = drawn(&sample_top("browse-actions"), palette);
        let plain = drawn(&with("browse-actions", Focus::None), palette);
        for marked in [3, 5] {
            assert!(shows(&plain, row(marked), palette.chosen) && !shows(&acted, row(marked), palette.chosen));
            assert!(shows(&acted, row(marked), palette.target));
        }
        assert!(shows(&plain, summary, palette.accent) && !shows(&acted, summary, palette.accent));
        assert!(shows(&acted, summary, palette.target));
        let (viewed, listed) = (sample_top("titles-list-view"), with("titles-list-view", Focus::None));
        let strip = (60, 24, 340, 18);
        let (viewed, listed) = (pixels(&drawn(&viewed, palette), strip), pixels(&drawn(&listed, palette), strip));
        // The pill in use turns from chosen to target.
        let (chosen, target) = (packed(palette.chosen), packed(palette.target));
        assert!(listed.iter().zip(&viewed).any(|(was, now)| *was == chosen && *now == target));
    }
}

#[test]
fn a_folder_menu_tints_the_whole_list() {
    for palette in palettes() {
        let canvas = drawn(&sample_top("browse-new"), palette);
        // A faint wash, the cursor row banded like a target.
        assert_eq!(rows_with(&canvas, palette.target_wash), [0, 1, 2, 3, 4, 6, 7]);
        assert_eq!(rows_with(&canvas, palette.warning_band), [5]);
        assert_eq!(rows_with(&canvas, palette.selected_band), []);
        assert_plain(&canvas, (0, 0, 8, 18), palette.bar);
    }
}

#[test]
fn without_a_menu_the_plain_band_stays() {
    for palette in palettes() {
        let canvas = drawn(&with("browse", Focus::None), palette);
        assert_eq!(rows_with(&canvas, palette.selected_band), [5]);
        assert_eq!(rows_with(&canvas, palette.warning_band), []);
    }
}

#[test]
fn the_title_list_follows_the_same_states() {
    for palette in palettes() {
        let item = drawn(&sample_top("titles-list-menu"), palette);
        let list = drawn(&sample_top("titles-list-view"), palette);
        let plain = drawn(&with("titles-list-menu", Focus::None), palette);
        let whole = (ROWS_SHOWN * ROW_HEIGHT) as usize;
        assert_eq!(lines_with(&item, palette.warning_band), ROW_HEIGHT as usize);
        assert_eq!(lines_with(&list, palette.target_wash), whole - ROW_HEIGHT as usize);
        assert_eq!(lines_with(&list, palette.warning_band), ROW_HEIGHT as usize);
        assert_eq!(lines_with(&plain, palette.warning_band), 0);
        assert_eq!(lines_with(&plain, palette.selected_band), ROW_HEIGHT as usize);
    }
}

#[test]
fn the_tint_sits_apart_from_the_plain_band() {
    for palette in palettes() {
        assert_ne!(palette.warning_band, palette.selected_band);
        assert_ne!(palette.warning_band, palette.surface);
    }
}
