//! Numbers written with a decimal comma and spaced thousands.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::samples::numbers;
use ui::Canvas;
use ui::canvas::record::{self, Clip, Drawn};
use ui::model::{BottomScreen, TopScreen};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

/// The pills' top row.
const PILLS_TOP: i32 = 30;

/// What drawing in the sample marks puts down and loses.
fn drawn(size: (i32, i32), draw: impl FnOnce(&mut Canvas)) -> (Vec<Clip>, Vec<String>) {
    let mut canvas = Canvas::new(size.0, size.1);
    canvas.set_palette(Theme::Dark.palette());
    canvas.set_locale(numbers::locale());
    record::start();
    draw(&mut canvas);
    let (clips, texts) = record::finish_with_texts();
    (clips, texts.into_iter().map(|Drawn { text, .. }| text).collect())
}

fn top(name: &str) -> TopScreen {
    numbers::tops().into_iter().find(|(known, _)| *known == name).unwrap().1
}

fn bottom(name: &str) -> BottomScreen {
    numbers::bottoms().into_iter().find(|(known, _)| *known == name).unwrap().1
}

#[test]
fn the_titles_list_writes_counts_and_sizes_in_the_marks() {
    let screen = top("numbers-titles");
    let (clips, texts) = drawn(TOP, |canvas| draw_top(canvas, &screen));
    let has = |wanted: &str| texts.iter().any(|text| text == wanted);
    assert!(has("All 1\u{a0}240"), "{texts:?}");
    assert!(has("1\u{a0}180 items"), "{texts:?}");
    assert!(has("1\u{a0}023,9 MB") && has("2,8 GB") && has("1,5 GB") && has("41,0 MB"), "{texts:?}");
    assert!(has("1,3 TB"), "{texts:?}");
    // Only the sliding pills are cut, at their room's end.
    assert!(clips.iter().all(|clip| clip.top == PILLS_TOP), "{clips:?}");
}

#[test]
fn the_activity_panel_writes_counts_and_rates_in_the_marks() {
    let screen = bottom("numbers-activity");
    let (clips, texts) = drawn(BOTTOM, |canvas| draw_bottom(canvas, &screen));
    let has = |wanted: &str| texts.iter().any(|text| text == wanted);
    assert!(has("1\u{a0}240") && has("12\u{a0}345"), "{texts:?}");
    assert!(has("Peak 2\u{a0}800 per s"), "{texts:?}");
    assert!(clips.is_empty(), "{clips:?}");
}
