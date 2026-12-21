//! The reader: one column down both screens, scrolled smoothly.

use std::time::Instant;

use server::config::{ReaderSize as KeptSize, Settings};
use ui::model::{Key, ReaderRow, ReaderSize, ReaderView, Scroll, ScrollPace};
pub use ui::screens::Outcome;
use ui::screens::{ReaderInput, Source, reader_bottom, reader_input, reader_top};

use super::Keys;
use crate::app::App;
use crate::period::{SCROLL_FRAME, SCROLL_RAMP, SCROLL_RAMP_AFTER, SCROLL_STEP_MOST};

/// How smooth scrolling paces itself on the console.
pub const PACE: ScrollPace =
    ScrollPace { frame: SCROLL_FRAME, step_most: SCROLL_STEP_MOST, ramp_after: SCROLL_RAMP_AFTER, ramp: SCROLL_RAMP };

/// The size the reader opens in: the one chosen last.
pub fn size(settings: &Settings) -> ReaderSize {
    match settings.reader {
        KeptSize::Smallest => ReaderSize::Smallest,
        KeptSize::Smaller => ReaderSize::Smaller,
        KeptSize::Small => ReaderSize::Small,
        KeptSize::Medium => ReaderSize::Medium,
        KeptSize::Large => ReaderSize::Large,
        KeptSize::Larger => ReaderSize::Larger,
        KeptSize::Largest => ReaderSize::Largest,
    }
}

/// Keeps `size` for the next time the reader opens.
pub fn keep(app: &App, size: ReaderSize) {
    let kept = match size {
        ReaderSize::Smallest => KeptSize::Smallest,
        ReaderSize::Smaller => KeptSize::Smaller,
        ReaderSize::Small => KeptSize::Small,
        ReaderSize::Medium => KeptSize::Medium,
        ReaderSize::Large => KeptSize::Large,
        ReaderSize::Larger => KeptSize::Larger,
        ReaderSize::Largest => KeptSize::Largest,
    };
    app.update_settings(|settings| settings.reader = kept);
}

/// Both screens' parts of `total` rows that `row` makes.
pub fn views(
    total: usize,
    offset: i32,
    size: ReaderSize,
    row: impl Fn(usize) -> ReaderRow,
) -> (ReaderView, ReaderView) {
    (reader_top(total, offset, size, &row), reader_bottom(total, offset, size, &row))
}

/// Keys that close the text and log readers.
pub const CLOSES: &[Key] = &[Key::B];

/// `closes` close, L and R resize, the rest scrolls.
pub fn input(source: &mut impl Source, place: (&mut Scroll, &mut ReaderSize), keys: &Keys, closes: &[Key]) -> Outcome {
    let is_back = closes.iter().any(|key| keys.is_pressed(*key));
    let input = ReaderInput { is_back, turn: keys.turn, steer: keys.steer() };
    reader_input(source, place, &input, (&PACE, Instant::now()))
}
