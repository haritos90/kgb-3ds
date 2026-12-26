//! The viewer's zoom: the drag, the zoom card, the window.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Language;
use ui::canvas::Canvas;
use ui::canvas::record;
use ui::model::{BottomScreen, Key, Touch};
use ui::palette::{Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, Point, Press, TOP, draw_bottom};

/// Each frame's action: the finger along `path`, then up.
fn acts(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Touch> {
    let mut press = Press::default();
    let frames = path.iter().map(|(x, y)| Some(Point { x: *x, y: *y })).chain([None]);
    frames.filter_map(|frame| press.follow(Some(bottom_screen), Language::DEFAULT.locale(), frame)).collect()
}

/// Where the sheet is, with no button over it.
const SHEET: (i32, i32) = (160, 90);
/// The Options button.
const OPTIONS: (i32, i32) = (198, 182);

#[test]
fn a_drag_over_a_zoomed_picture_moves_the_window_both_ways() {
    let zoomed = sample("picture-zoomed");
    let path = [SHEET, (160, 92), (150, 85), (140, 82), (141, 90)];
    // The window moves against the finger; small moves wait.
    assert_eq!(
        acts(&zoomed, &path),
        [Touch::Pan { x: 10, y: 5 }, Touch::Pan { x: 10, y: 3 }, Touch::Pan { x: -1, y: -8 }]
    );
}

#[test]
fn a_press_on_a_button_or_a_fitted_picture_pans_nothing() {
    let zoomed = sample("picture-zoomed");
    assert_eq!(acts(&zoomed, &[OPTIONS, (150, 150), (100, 120)]), []);
    // A fitted picture has nothing to move.
    let fitted = sample("browse-viewer");
    assert_eq!(acts(&fitted, &[SHEET, (160, 92), (150, 85), (140, 82)]), []);
    // Other pages are dragged as before.
    assert_eq!(acts(&sample("browse-panel"), &[SHEET, (160, 92), (150, 85), (140, 82)]), []);
}

#[test]
fn a_tap_on_a_zoomed_picture_still_acts() {
    let zoomed = sample("picture-zoomed");
    assert_eq!(acts(&zoomed, &[OPTIONS]), [Touch::Key(Key::X)]);
    assert_eq!(acts(&zoomed, &[(270, 143)]), [Touch::Key(Key::A)]);
}

/// The bottom screen drawn in `theme`.
fn in_theme(screen: &BottomScreen, theme: Theme) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    canvas.set_language(samples::texts::language());
    draw_bottom(&mut canvas, screen);
    canvas
}

/// How many pixels of `area` hold `color`.
fn count(canvas: &Canvas, area: Area, color: u32) -> usize {
    pixels(canvas, area).iter().filter(|pixel| **pixel == packed(color)).count()
}

/// The zoom card's map.
const MAP: Area = (20, 120, 64, 34);

#[test]
fn the_map_shows_the_window_in_each_themes_colours() {
    for theme in Theme::ALL {
        let colors: &Palette = theme.palette();
        let (fitted, zoomed) = (in_theme(&sample("browse-viewer"), theme), in_theme(&sample("picture-zoomed"), theme));
        let (all, part) = (count(&fitted, MAP, colors.accent), count(&zoomed, MAP, colors.accent));
        // Fitted, the window is the whole picture.
        assert!(part > 0 && part * 2 < all, "{theme:?}: {part} of {all}");
        assert!(count(&zoomed, MAP, colors.track) > part, "{theme:?}: the rest of the picture shows as the track");
    }
}

#[test]
fn a_zoomed_window_leaves_the_key_line_below_it() {
    let zoomed = top(&sample_top("picture-zoomed"));
    let fitted = top(&sample_top("picture"));
    let line = (0, TOP.1 - 18, TOP.0, 18);
    // Under a window the line sits on the bar.
    assert_eq!(zoomed.pixel(2, 230), packed(BAR));
    assert_ne!(fitted.pixel(2, 230), packed(BAR));
    assert!(pixels(&zoomed, line).iter().any(|pixel| *pixel != packed(BAR)), "the hints are on the line");
}

#[test]
fn a_long_picture_name_keeps_its_ending() {
    let screen = sample("browse-viewer-long");
    record::start();
    bottom(&screen);
    let (_, drawn) = record::finish_with_texts();
    let name = drawn.iter().find(|drawn| drawn.text.starts_with("Moonlit")).unwrap();
    assert!(name.text.contains('…') && name.text.ends_with("].bin"), "{}", name.text);
}
