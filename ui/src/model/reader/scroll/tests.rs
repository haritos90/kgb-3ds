use std::time::{Duration, Instant};

use super::*;

const WINDOW: Window = Window { rows: 28, pitch: 16 };
const TOTAL: usize = 400;
const PACE: ScrollPace = ScrollPace {
    frame: Duration::from_micros(16_667),
    step_most: Duration::from_millis(50),
    ramp_after: Duration::from_secs(1),
    ramp: Duration::from_secs(2),
};

/// Offsets after each of `frames` frames of `steer`, from `start`.
fn run(scroll: &mut Scroll, steer: Steer, frames: usize, start: Instant) -> Vec<i32> {
    (1..=frames as u32)
        .map(|i| {
            scroll.follow(&steer, (WINDOW, TOTAL), &PACE, start + PACE.frame * i);
            scroll.offset()
        })
        .collect()
}

#[test]
fn a_held_key_reads_at_a_pace_then_picks_up() {
    let mut scroll = Scroll::default();
    let held = Steer { hold: 1, ..Steer::default() };
    let start = Instant::now();
    let first = run(&mut scroll, held, 60, start);
    // A second at reading pace: 64 pixels, one a frame.
    assert!((60..=66).contains(&first[59]), "{}", first[59]);
    assert!(first.windows(2).all(|pair| (0..=2).contains(&(pair[1] - pair[0]))), "{first:?}");
    let later = run(&mut scroll, held, 180, start + PACE.frame * 60);
    let fast = later[179] - later[119];
    assert!((180..=200).contains(&fast), "{fast} pixels in the last second");
}

#[test]
fn a_tap_glides_a_row_and_a_page_glides_on() {
    let mut scroll = Scroll::default();
    let start = Instant::now();
    scroll.follow(&Steer { tap: 1, ..Steer::default() }, (WINDOW, TOTAL), &PACE, start);
    let steps = run(&mut scroll, Steer::default(), 20, start);
    assert!(steps[0] < 16 && steps[0] > 0, "a glide, not a cut: {steps:?}");
    assert_eq!(steps[19], 16);
    scroll.follow(&Steer { side: 1, ..Steer::default() }, (WINDOW, TOTAL), &PACE, start + PACE.frame * 21);
    let page = run(&mut scroll, Steer::default(), 40, start + PACE.frame * 21);
    assert_eq!(page[39], 16 + 27 * 16);
}

#[test]
fn the_stick_scrolls_in_proportion_to_its_push() {
    let speed = |stick: i16| {
        let mut scroll = Scroll { at: 160 * SUBPIXELS, ..Scroll::default() };
        let offsets = run(&mut scroll, Steer { stick, ..Steer::default() }, 61, Instant::now());
        offsets[60] - offsets[0]
    };
    assert_eq!(speed(10), 0, "still near rest");
    let (half, full) = (speed(-85), speed(-150));
    assert!((full - 480).abs() <= 8 && (half * 2 - full).abs() <= 16, "{half} {full}");
    assert!(speed(150) < 0, "up moves back");
}

#[test]
fn a_longer_column_moves_only_a_view_at_its_end() {
    let end = WINDOW.end(TOTAL);
    let mut reading = Scroll { at: 100 * SUBPIXELS, target: Some(300), ..Scroll::default() };
    let before = reading.clone();
    reading.extend(end, end + 48);
    assert_eq!((reading.offset(), reading.target()), (before.offset(), before.target()));
    let mut at_end = Scroll::default();
    at_end.set(end);
    at_end.extend(end, end + 48);
    assert_eq!(at_end.target(), Some(end + 48));
    // Still on its way there, it keeps following.
    at_end.extend(end + 48, end + 96);
    assert_eq!(at_end.target(), Some(end + 96));
}

#[test]
fn a_rebase_keeps_the_motion() {
    let mut scroll = Scroll { at: 100 * SUBPIXELS + 5, target: Some(140), ..Scroll::default() };
    scroll.rebase(32);
    assert_eq!((scroll.at, scroll.target()), (68 * SUBPIXELS + 5, Some(108)));
}
