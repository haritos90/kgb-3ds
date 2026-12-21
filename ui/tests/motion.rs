//! The motion card: figures at rest, at extremes, and unknown.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::samples::{self, numbers};
use ui::Canvas;
use ui::canvas::record::{self, Drawn};
use ui::model::BottomScreen;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, draw_bottom};

/// Losses and texts drawn, in the sample marks if `marked`.
fn drawn(screen: &BottomScreen, marked: bool) -> (Vec<record::Clip>, Vec<Drawn>) {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(Theme::Dark.palette());
    canvas.set_language(samples::texts::language());
    if marked {
        canvas.set_locale(numbers::locale());
    }
    record::start();
    draw_bottom(&mut canvas, screen);
    record::finish_with_texts()
}

fn texts(screen: &str) -> (Vec<record::Clip>, Vec<String>) {
    let (clips, drawn) = drawn(&support::sample(screen), false);
    (clips, drawn.into_iter().map(|Drawn { text, .. }| text).collect())
}

fn count(texts: &[String], wanted: &str) -> usize {
    texts.iter().filter(|text| *text == wanted).count()
}

#[test]
fn a_still_console_shows_each_axis_signed_and_in_fixed_places() {
    let (clips, shown) = texts("pad-still");
    for wanted in ["+0.01", "-0.02", "+1.00"] {
        assert_eq!(count(&shown, wanted), 1, "{wanted} in {shown:?}");
    }
    // Rates under half a degree round to plain zero.
    assert_eq!(count(&shown, "+0"), 3, "{shown:?}");
    assert!(shown.iter().all(|text| !text.starts_with("-0") || text == "-0.02"), "{shown:?}");
    assert!(clips.is_empty(), "{clips:?}");
}

#[test]
fn a_moved_console_shows_its_tilt_and_turn() {
    let (_, shown) = texts("pad");
    for wanted in ["+0.31", "-0.78", "+0.52", "+84", "-132", "+12"] {
        assert_eq!(count(&shown, wanted), 1, "{wanted} in {shown:?}");
    }
}

#[test]
fn the_extremes_stay_in_their_columns() {
    let (clips, drawn) = drawn(&support::sample("pad-extreme"), false);
    assert!(clips.is_empty(), "{clips:?}");
    let shown: Vec<&str> = drawn.iter().map(|text| text.text.as_str()).collect();
    for wanted in ["+64.00", "-64.00", "+0.50", "-2,280", "+2,279", "-1,000"] {
        assert!(shown.contains(&wanted), "{wanted} in {shown:?}");
    }
    // Both lines share three right edges.
    let line =
        |wanted: &[&str]| -> Vec<&Drawn> { drawn.iter().filter(|text| wanted.contains(&text.text.as_str())).collect() };
    let accel = line(&["+64.00", "-64.00", "+0.50"]);
    let gyro = line(&["-2,280", "+2,279", "-1,000"]);
    let rights = |cells: &[&Drawn]| cells.iter().map(|cell| cell.right).collect::<Vec<_>>();
    assert_eq!(rights(&accel), rights(&gyro));
    // The labels end before the first column starts.
    let label_ends = drawn
        .iter()
        .filter(|text| text.text.starts_with("Accelerometer") || text.text.starts_with("Gyroscope"))
        .map(|text| text.right);
    let first_column = accel.iter().chain(&gyro).map(|cell| cell.x).min().unwrap();
    assert!(label_ends.max().unwrap() < first_column);
    // Neighbours never touch.
    for cells in [&accel, &gyro] {
        assert!(cells.windows(2).all(|pair| pair[0].right < pair[1].x), "{:?}", rights(cells));
    }
}

#[test]
fn a_sensor_that_gives_nothing_shows_the_unknown_mark_and_no_figure() {
    let (_, shown) = texts("pad-unknown");
    // Three axes of each sensor, and the touch point.
    assert_eq!(count(&shown, "--"), 7, "{shown:?}");
    assert!(shown.iter().all(|text| !text.contains('.') && text != "+0"), "{shown:?}");
    let (_, shown) = texts("pad-no-gyro");
    assert_eq!(count(&shown, "--"), 4, "{shown:?}");
    assert_eq!(count(&shown, "+1.00"), 1, "{shown:?}");
    assert_eq!(count(&shown, "+0"), 0, "{shown:?}");
}

#[test]
fn the_readings_follow_the_chosen_marks() {
    let numbers = numbers::bottoms().into_iter().find(|(name, _)| *name == "numbers-pad").unwrap().1;
    let (clips, shown) = drawn(&numbers, true);
    let shown: Vec<String> = shown.into_iter().map(|Drawn { text, .. }| text).collect();
    for wanted in ["-0,31", "+0,78", "-0,52", "+1\u{a0}234", "-56", "+7"] {
        assert!(shown.iter().any(|text| text == wanted), "{wanted} in {shown:?}");
    }
    assert!(clips.is_empty(), "{clips:?}");
}
