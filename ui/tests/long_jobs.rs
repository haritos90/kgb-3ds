//! Long jobs: their prompt, progress, hold, When done and countdown.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Key, Touch};

/// Whether `area` holds anything but `color`.
fn has_ink(canvas: &ui::Canvas, area: Area, color: u32) -> bool {
    pixels(canvas, area).iter().any(|pixel| *pixel != packed(color))
}

#[test]
fn the_long_prompt_wraps_its_title_and_offers_three_ways() {
    let bottom_screen = sample("browse-ask-delete-long");
    assert!(has_ink(&bottom(&bottom_screen), (30, 42, 180, 12), SHEET), "no second title row");
    assert_eq!(sweep(&bottom_screen, 176), [Touch::Key(Key::B), Touch::Key(Key::X), Touch::Key(Key::Y)]);
}

#[test]
fn the_progress_screen_moves_to_the_background_or_cancels() {
    let bottom_screen = sample("browse-deleting");
    assert_eq!(sweep(&bottom_screen, 175), [Touch::Key(Key::B), Touch::Key(Key::X)]);
    assert_eq!(touch(&bottom_screen, 60, 210), None, "the note under B is not a button");
    assert!(has_ink(&bottom(&bottom_screen), (8, 196, 180, 26), BG), "no note under B");
}

#[test]
fn a_stopping_delete_answers_nothing() {
    let bottom_screen = sample("browse-stopping");
    assert!(sweep(&bottom_screen, 175).is_empty(), "greyed while the file finishes");
    assert!(has_ink(&bottom(&bottom_screen), (8, 158, 304, 34), BG), "the greyed button still shows");
}

#[test]
fn notices_draw_a_third_line() {
    for name in ["browse-deleting", "update-receiving", "update-restarting"] {
        assert!(has_ink(&top(&sample_top(name)), (120, 148, 160, 12), PANEL), "{name} lost its third line");
    }
    let canvas = bottom(&sample("update-receiving"));
    assert!(has_ink(&canvas, (40, 106, 240, 12), PANEL), "the touch screen lost the third line");
}

#[test]
fn the_hold_prompt_stacks_whole_buttons_confirm_first() {
    let bottom_screen = sample("browse-quit-running");
    let column: Vec<Option<Touch>> = [141, 174, 205].iter().map(|y| touch(&bottom_screen, 160, *y)).collect();
    assert_eq!(column, [Some(Touch::Key(Key::Y)), Some(Touch::Key(Key::X)), Some(Touch::Key(Key::B))]);
    for y in [141, 174, 205] {
        assert_eq!(touch(&bottom_screen, 30, y), touch(&bottom_screen, 288, y), "a stacked button spans the card");
    }
    assert_eq!(touch(&bottom_screen, 160, 118), None, "the hint is not a button");
}

#[test]
fn when_done_opens_by_tap_only_while_activities_run() {
    assert_eq!(touch(&sample("activity-when-done-set"), 250, 182), Some(Touch::Key(Key::Select)));
    assert_eq!(touch(&sample("jobs-panel-empty"), 250, 182), None, "dimmed with no Activity");
    let list = sample("activity-when-done-list");
    assert_eq!(touch(&list, 100, 150), Some(Touch::Row(3)));
    assert_eq!(touch(&list, 275, 53), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&list, 250, 182), None, "the list covers the controls");
}

#[test]
fn confirming_a_plan_and_the_countdown_offer_cancel_and_go() {
    assert_eq!(sweep(&sample("activity-when-done-confirm"), 158), [Touch::Key(Key::B), Touch::Key(Key::Y)]);
    assert_eq!(sweep(&sample("when-done-countdown"), 175), [Touch::Key(Key::B), Touch::Key(Key::Y)]);
}
