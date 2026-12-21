//! The restart question, settings waiting for it, and its plan.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{Bottom, Key, Tone, Touch};

/// The middle of Settings row `row`, unscrolled.
fn row_y(row: i32) -> i32 {
    32 + 28 * row + 13
}

#[test]
fn with_nothing_running_b_cancels_and_y_restarts() {
    assert_eq!(sweep(&sample("settings-restart-ask"), 163), [Touch::Key(Key::B), Touch::Key(Key::Y)]);
}

#[test]
fn with_activities_running_y_x_and_b_stack_whole() {
    let bottom_screen = sample("settings-restart-busy");
    let column: Vec<Option<Touch>> = [130, 162, 194].iter().map(|y| touch(&bottom_screen, 160, *y)).collect();
    assert_eq!(column, [Some(Touch::Key(Key::Y)), Some(Touch::Key(Key::X)), Some(Touch::Key(Key::B))]);
    for y in [130, 162, 194] {
        assert_eq!(touch(&bottom_screen, 30, y), touch(&bottom_screen, 288, y), "a stacked button spans the card");
    }
}

#[test]
fn a_waiting_row_is_marked_and_still_answers_touch() {
    let bottom_screen = sample("settings-waiting");
    let Bottom::Menu(menu) = &bottom_screen.body else { panic!("no menu") };
    let waiting: Vec<&str> =
        menu.rows.rows.iter().filter(|row| row.tone == Tone::Warn).map(|row| row.name.as_str()).collect();
    assert_eq!(waiting, ["Port", "Bonjour"]);
    // The group's view: its heading, Web page, Port, Bonjour.
    assert_eq!(touch(&bottom_screen, 270, row_y(3)), Some(Touch::Switch(3)));
    assert_eq!(touch(&bottom_screen, 160, row_y(2)), Some(Touch::Row(2)));
}

#[test]
fn a_waiting_switch_draws_its_note_where_its_default_was() {
    let (waiting, plain) = (bottom(&sample("settings-waiting")), bottom(&sample("settings-restart")));
    let note = (80, row_y(3) - 6, 120, 12);
    assert_ne!(pixels(&waiting, note), pixels(&plain, note), "no note after Bonjour");
}

#[test]
fn the_planned_restart_opens_when_done_and_is_listed_second() {
    assert_eq!(touch(&sample("activity-when-done-server"), 250, 182), Some(Touch::Key(Key::Select)));
    let list = sample("activity-when-done-server-list");
    assert_eq!(touch(&list, 100, 94), Some(Touch::Row(1)));
    assert_eq!(touch(&list, 275, 43), Some(Touch::Key(Key::B)));
}
