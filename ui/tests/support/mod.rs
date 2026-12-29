//! Helpers shared by the screen tests.
#![expect(dead_code, reason = "each test file uses a part")]

pub mod rows;
#[path = "../samples/mod.rs"]
pub mod samples;

use ui::Canvas;
use ui::model::{Attribute, Bottom, BottomScreen, Tab, TableCell, TitleDetail, TopScreen, Touch};
use ui::palette::{DARK, Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, hit};

pub const BG: u32 = DARK.surface;
pub const PANEL: u32 = DARK.panel;
/// The status row, hint row, strips and tabs.
pub const BAR: u32 = DARK.bar;
pub const SELECTED: u32 = DARK.selected_row;
pub const SHEET: u32 = DARK.sheet;
/// A left, top, width and height.
pub type Area = (i32, i32, i32, i32);

/// The middle of each tab's slot, left to right.
pub const TAB_MIDDLES: [i32; Tab::ALL.len()] = [23, 69, 115, 161, 207, 252, 297];

/// Every theme's palette, the default first.
pub fn palettes() -> [&'static Palette; Theme::ALL.len()] {
    Theme::ALL.map(ThemePalette::palette)
}

pub fn packed(color: u32) -> u16 {
    let mut canvas = Canvas::new(1, 1);
    canvas.clear(color);
    canvas.pixel(0, 0)
}

pub fn top(top_screen: &TopScreen) -> Canvas {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_language(samples::texts::language());
    draw_top(&mut canvas, top_screen);
    canvas
}

pub fn bottom(bottom_screen: &BottomScreen) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_language(samples::texts::language());
    draw_bottom(&mut canvas, bottom_screen);
    canvas
}

pub fn sample_top(name: &str) -> TopScreen {
    samples::tops().into_iter().find(|(n, _)| *n == name).unwrap().1
}

pub fn sample(name: &str) -> BottomScreen {
    samples::bottoms().into_iter().find(|(n, _)| *n == name).unwrap().1
}

pub fn pixels(canvas: &Canvas, (x, y, w, h): Area) -> Vec<u16> {
    (y..y + h).flat_map(|row| (x..x + w).map(move |column| canvas.pixel(column, row))).collect()
}

#[track_caller]
pub fn assert_plain(canvas: &Canvas, area: Area, color: u32) {
    assert!(pixels(canvas, area).iter().all(|pixel| *pixel == packed(color)), "ink inside {area:?}");
}

#[track_caller]
pub fn assert_same(left: &Canvas, right: &Canvas, area: Area) {
    assert!(pixels(left, area) == pixels(right, area), "{area:?} differs");
}

/// What a tap lands on, in the samples' language.
pub fn touch(bottom_screen: &BottomScreen, x: i32, y: i32) -> Option<Touch> {
    hit(bottom_screen, samples::texts::language().locale(), x, y)
}

/// What a sweep along `y` lands on, without repeats.
pub fn sweep(bottom_screen: &BottomScreen, y: i32) -> Vec<Touch> {
    let mut found: Vec<Touch> = (0..BOTTOM.0).filter_map(|x| touch(bottom_screen, x, y)).collect();
    found.dedup();
    found
}

/// A string far wider than either screen.
pub fn long() -> String {
    "Wide words keep going ".repeat(12)
}

/// The title card under the strip: x, y, width, height.
pub const TITLE_CARD: Area = (8, 52, 304, 86);

/// The card of sample `name`.
#[expect(clippy::panic, reason = "test helper fails the test")]
pub fn card_of(name: &str) -> TitleDetail {
    let Bottom::TitlePanel(title_panel) = sample(name).body else { panic!("{name} is no title panel") };
    title_panel.item.unwrap_or_else(|| panic!("{name} has no card"))
}

/// The cell for `attribute` on sample `name`'s card.
#[expect(clippy::panic, reason = "test helper fails the test")]
pub fn cell(name: &str, attribute: Attribute) -> TableCell {
    let cells = card_of(name).cells;
    cells.into_iter().find(|cell| cell.attribute == attribute).unwrap_or_else(|| panic!("{name}: no {attribute:?}"))
}

/// Nothing reaches the card's sides or the gap under it.
#[track_caller]
pub fn assert_inside_the_card(canvas: &Canvas) {
    let (x, y, w, h) = TITLE_CARD;
    // Inside the rounded corners.
    assert_plain(canvas, (x + 1, y + 4, 8, h - 8), PANEL);
    assert_plain(canvas, (x + w - 9, y + 4, 8, h - 8), PANEL);
    assert_plain(canvas, (x, y + h, w, 4), BG);
}
