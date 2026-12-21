//! The Circle Pad scrolls the rows and leaves the caret.

use std::time::{Duration, Instant};

use super::{Document, SHOWN, open};
use crate::model::{ScrollPace, Window};

const PACE: ScrollPace = ScrollPace {
    frame: Duration::from_millis(16),
    step_most: Duration::from_millis(48),
    ramp_after: Duration::from_millis(300),
    ramp: Duration::from_millis(600),
};
const WINDOW: Window = Window { rows: SHOWN, pitch: 16 };
/// The Circle Pad pushed fully down, and up.
const DOWN: i16 = -150;
const UP: i16 = 150;

/// Forty short lines, one row each.
fn lines() -> Document {
    let numbers: Vec<String> = (1..=40).map(|n| n.to_string()).collect();
    open(&(numbers.join("\n") + "\n"))
}

/// `frames` frames of the stick at `stick`; whether any moved.
fn steer(document: &mut Document, stick: i16, frames: u32, now: &mut Instant) -> bool {
    (0..frames).fold(false, |moved, _| {
        *now += PACE.frame;
        document.steer(stick, WINDOW, (&PACE, *now)) | moved
    })
}

#[test]
fn the_stick_scrolls_whole_rows_and_the_caret_stays() {
    let (mut document, mut now) = (lines(), Instant::now());
    assert!(!steer(&mut document, 10, 30, &mut now), "the stick at rest scrolls nothing");
    assert!(steer(&mut document, DOWN, 30, &mut now));
    assert!(document.first() > SHOWN, "{}", document.first());
    assert_eq!((document.caret(), document.page(String::new(), String::new()).caret), (0, None));
    steer(&mut document, DOWN, 300, &mut now);
    assert_eq!(document.first(), 40 + 1 - SHOWN, "it stops at the last rows");
    steer(&mut document, UP, 300, &mut now);
    assert_eq!(document.first(), 0);
}

#[test]
fn moving_the_caret_brings_the_view_back_to_it() {
    let (mut document, mut now) = (lines(), Instant::now());
    document.put_caret(document.text().find("\n20\n").unwrap_or_default() + 1);
    let first = document.first();
    steer(&mut document, UP, 300, &mut now);
    assert_eq!(document.first(), 0);
    document.type_text("x");
    assert_eq!(document.first(), first, "back to where the caret shows, two rows from the edge");
    assert!(document.page(String::new(), String::new()).caret.is_some());
    assert!(steer(&mut document, DOWN, 3, &mut now));
    assert!((first..first + 3).contains(&document.first()), "on from there, not from before");
}
