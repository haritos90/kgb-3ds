//! Tab changes slide screens aside; status bar and tabs stay.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::Top;
use ui::screens::{BOTTOM, has_status_bar, slide_kept, slide_kept_top};
use ui::slide::{Rows, Slide, Turn, runs};

/// Home to Activity by R: new pictures enter from right.
const TURN: Turn = Turn { from: 0, to: 1, by: 1 };
/// Twelve vertical blanks, as the console slides.
const FRAMES: u32 = 12;
/// Rows each screen shows outside its bar and tabs.
const ROWS: [i32; 4] = [20, 60, 120, 190];
/// The status bar's rows on the top screen.
const BAR_ROWS: Rows = Rows { top: 0, bottom: 18 };

/// What a screen shows: each run copied to its place.
fn shown(old: &Canvas, new: &Canvas, kept: Rows, offset: i32) -> Vec<u16> {
    let mut pixels = vec![0; new.pixels().len()];
    for run in runs(old.pixels(), new, kept, offset) {
        pixels[run.at..run.at + run.pixels.len()].copy_from_slice(run.pixels);
    }
    pixels
}

#[test]
fn both_screens_slide_and_the_status_bar_and_tabs_stay_put() {
    let (home, activity) = (sample("home"), sample("activity-row-running"));
    let kept = slide_kept(&activity);
    assert_eq!(kept, Rows { top: 202, bottom: BOTTOM.1 });
    let (old_top, new_top) = (sample_top("home"), sample_top("activity-row-running"));
    let kept_top = slide_kept_top(true, &new_top);
    assert_eq!(kept_top, BAR_ROWS);
    let screens = [(top(&old_top), top(&new_top), kept_top), (bottom(&home), bottom(&activity), kept)];
    let step = Slide::after(TURN, FRAMES, true).unwrap().nth(4).unwrap();
    for (old, new, kept) in &screens {
        let (offset, h) = (step.offset(new.w), new.h);
        assert!(0 < offset && offset < new.w, "{offset}");
        let frame = shown(old, new, *kept, offset);
        let at = |x: i32, y: i32| frame[(x * h + h - 1 - y) as usize];
        for y in ROWS {
            // The old picture leaves left, the new one follows.
            assert_eq!(at(0, y), old.pixel(new.w - offset, y));
            assert_eq!(at(offset - 1, y), old.pixel(new.w - 1, y));
            assert_eq!(at(offset, y), new.pixel(0, y));
            assert_eq!(at(new.w - 1, y), new.pixel(new.w - 1 - offset, y));
        }
        let is_still = |y: i32| (0..new.w).all(|x| at(x, y) == new.pixel(x, y));
        assert!((kept.top..kept.bottom).all(is_still), "a kept row moved");
    }
}

#[test]
fn a_mid_slide_top_frame_holds_the_new_bar_whole_and_moves_the_rest() {
    let (old_top, new_top) = (sample_top("home"), sample_top("activity-row-running"));
    let (old, new) = (top(&old_top), top(&new_top));
    let step = Slide::after(TURN, FRAMES, true).unwrap().nth(4).unwrap();
    let (offset, h) = (step.offset(new.w), new.h);
    let frame = shown(&old, &new, slide_kept_top(true, &new_top), offset);
    let at = |x: i32, y: i32| frame[(x * h + h - 1 - y) as usize];
    for y in BAR_ROWS.top..BAR_ROWS.bottom {
        assert!((0..new.w).all(|x| at(x, y) == new.pixel(x, y)), "bar row {y} is not the new bar");
    }
    // The first row under the bar slides like the rest.
    let below = BAR_ROWS.bottom;
    assert_eq!(at(0, below), old.pixel(new.w - offset, below));
    assert_eq!(at(offset, below), new.pixel(0, below));
    let moved = |y: i32| (0..new.w).any(|x| at(x, y) != new.pixel(x, y));
    assert!((below..new.h).any(moved), "nothing under the bar moved");
}

#[test]
fn the_kept_rows_are_the_status_bars_to_the_pixel() {
    let mut barred = 0;
    for (name, screen) in samples::tops() {
        let kept = slide_kept_top(true, &screen);
        if matches!(screen.body, Top::Picture(_) | Top::Scan(_)) {
            assert_eq!((kept, has_status_bar(&screen)), (Rows::NONE, false), "{name}");
            continue;
        }
        barred += 1;
        assert_eq!((kept, has_status_bar(&screen)), (BAR_ROWS, true), "{name}");
        let canvas = top(&screen);
        let rows = |from: i32, to: i32| pixels(&canvas, (0, from, 8, to - from));
        // The bar fills its rows; the next is the page.
        assert!(rows(kept.top, kept.bottom).iter().all(|pixel| *pixel == packed(BAR)), "{name}: the bar's rows");
        assert!(rows(kept.bottom, kept.bottom + 1).iter().all(|pixel| *pixel != packed(BAR)), "{name}: row after");
    }
    assert!(barred > 100, "{barred}");
}

#[test]
fn a_slide_whose_old_or_new_top_picture_lacks_the_bar_keeps_nothing() {
    let barred = sample_top("home");
    let picture = samples::tops().into_iter().map(|(_, screen)| screen).find(|screen| !has_status_bar(screen));
    let picture = picture.expect("a sample that shows a picture");
    assert_eq!(slide_kept_top(false, &barred), Rows::NONE, "the old picture had none");
    assert_eq!(slide_kept_top(true, &picture), Rows::NONE, "the new picture has none");
    assert_eq!(slide_kept_top(false, &picture), Rows::NONE);
    assert_eq!(slide_kept_top(true, &barred), BAR_ROWS);
}

#[test]
fn a_covered_tab_bar_slides_with_the_picture() {
    assert_eq!(slide_kept(&sample("browse-ask-delete")), Rows::NONE);
    assert_eq!(slide_kept(&sample("home")), Rows { top: 202, bottom: BOTTOM.1 });
}
