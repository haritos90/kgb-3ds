//! The press queue: lines, order, repeats, pages, silence, refusals.

use std::sync::Arc;

use super::*;
use crate::config::Settings;
use crate::state::{Ask, Watch};

const SECOND: Duration = Duration::from_secs(1);

/// A state where pages `ids` watch.
fn watched(ids: &[u32]) -> Arc<State> {
    let state = State::new(Settings::default());
    for watcher in ids {
        let ask = Ask { watcher: *watcher, since: 0, until: Instant::now() };
        assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
    }
    state
}

/// Every press due by `now`.
fn taken(state: &State, now: Instant) -> Vec<Press> {
    let mut presses = Vec::new();
    state.take_presses(now, &mut |press| {
        presses.push(press);
        true
    });
    presses
}

fn failure(outcome: Result<(), Fault>) -> Option<Failure> {
    outcome.err().map(|fault| fault.failure)
}

#[test]
fn a_batch_is_read_by_line_and_a_wrong_one_refused_whole() {
    let read = batch("17 d A 0\n18 u ZL 96\n19 t 319 239 100\n20 l 140\n21 c -156 156 150\n22 k 400\n").unwrap();
    let presses: Vec<Option<Press>> = read.iter().map(|line| line.press).collect();
    let expected = [
        Some(Press::Down(PageKey::A)),
        Some(Press::Up(PageKey::Zl)),
        Some(Press::Touch { x: 319, y: 239 }),
        Some(Press::Lift),
        Some(Press::Stick { x: -156, y: 156 }),
        None,
    ];
    assert_eq!((presses.as_slice(), read[5].seq, read[5].ms), (expected.as_slice(), 22, 400));
    let wrong = [
        "1 d a 0",
        "1 d HOME 0",
        "1 t 320 0 0",
        "1 t 0 240 0",
        "1 c 157 0 0",
        "0 k 0",
        "1 k",
        "1 k 0 0",
        "1 z 0",
        "2 k 0\n1 k 0",
        "1 k 0\n1 k 0",
        "1 k 9\n2 k 8",
        "-1 k 0",
        "1 l x",
    ];
    for text in wrong {
        assert_eq!(batch(text).err(), Some(Failure::InvalidRequest), "{text}");
    }
    let full: String = (1..=MOST_PRESS_LINES).map(|seq| seq.to_string() + " k 0\n").collect();
    assert_eq!(batch(&full).map(|lines| lines.len()), Ok(MOST_PRESS_LINES));
    assert_eq!(batch(&format!("{full}65 k 0")).err(), Some(Failure::TooLarge));
}

#[test]
fn only_a_watching_page_may_press() {
    let state = watched(&[1]);
    let now = Instant::now();
    assert_eq!(failure(state.press(2, "1 d A 0", now)), Some(Failure::RemoteNotWatching));
    assert_eq!(failure(state.press(1, "1 d A 0", now)), None);
    state.leave(1);
    let left = taken(&state, Instant::now());
    assert_eq!(left, [Press::Down(PageKey::A), Press::Up(PageKey::A)], "leaving lets go");
    assert_eq!(failure(state.press(1, "2 d A 0", now)), Some(Failure::RemoteNotWatching));
    let state = watched(&[1]);
    state.tidy_pictures(Instant::now() + WATCHER_SILENCE);
    assert_eq!(failure(state.press(1, "1 d A 0", now)), Some(Failure::RemoteNotWatching), "silent");
}

#[test]
fn a_repeated_or_older_batch_is_applied_once() {
    let state = watched(&[1]);
    let now = Instant::now();
    for _ in 0..3 {
        assert_eq!(failure(state.press(1, "1 d A 0\n2 u A 50", now)), None);
    }
    assert_eq!(failure(state.press(1, "2 u A 50\n3 d B 60", now)), None, "partly new");
    assert_eq!(failure(state.press(1, "1 d A 0", now)), None, "older");
    let expected = [Press::Down(PageKey::A), Press::Up(PageKey::A), Press::Down(PageKey::B)];
    assert_eq!(taken(&state, now + SECOND), expected);
}

#[test]
fn presses_wait_for_their_time_and_a_silent_page_lets_go_after_a_second() {
    let state = watched(&[1]);
    let now = Instant::now();
    state.press(1, "1 d A 0\n2 t 10 20 300\n3 c 0 -90 5000", now).unwrap();
    assert_eq!(taken(&state, now), [Press::Down(PageKey::A)]);
    let touched = now + Duration::from_millis(300);
    assert_eq!(taken(&state, touched), [Press::Touch { x: 10, y: 20 }]);
    // Replays spread over a second at most.
    assert_eq!(taken(&state, now + REPLAY_MOST), [Press::Stick { x: 0, y: -90 }]);
    state.press(1, "4 k 0", now + REPLAY_MOST).unwrap();
    let alive = now + REPLAY_MOST + PRESS_SILENCE;
    assert_eq!(taken(&state, now + REPLAY_MOST + PRESS_SILENCE / 2), []);
    let expected = [Press::Up(PageKey::A), Press::Lift, Press::Stick { x: 0, y: 0 }];
    assert_eq!(taken(&state, alive), expected);
    assert_eq!(taken(&state, alive + PRESS_SILENCE), [], "once");
}

#[test]
fn a_press_the_app_refuses_waits_at_the_front() {
    let state = watched(&[1]);
    let now = Instant::now();
    state.press(1, "1 d A 0\n2 u A 0", now).unwrap();
    let mut seen = Vec::new();
    state.take_presses(now, &mut |press| {
        seen.push(press);
        seen.len() < 2
    });
    assert_eq!(taken(&state, now), [Press::Up(PageKey::A)]);
}

#[test]
fn two_pages_hold_keys_together_and_the_first_finger_keeps_the_touch_screen() {
    let state = watched(&[1, 2]);
    let now = Instant::now();
    state.press(1, "1 d A 0\n2 t 5 5 0", now).unwrap();
    assert_eq!(failure(state.press(2, "1 d A 0\n2 t 9 9 0\n3 d B 0", now)), Some(Failure::TouchHeld));
    state.press(1, "3 u A 0", now).unwrap();
    assert_eq!(taken(&state, now), [Press::Down(PageKey::A), Press::Touch { x: 5, y: 5 }, Press::Down(PageKey::B)]);
    state.press(2, "4 u A 0\n5 l 0", now).unwrap();
    state.press(1, "4 l 0", now).unwrap();
    state.press(2, "6 t 9 9 0", now).unwrap();
    assert_eq!(taken(&state, now), [Press::Up(PageKey::A), Press::Lift, Press::Touch { x: 9, y: 9 }]);
}

/// The shoulder keys by their words.
const SHOULDERS: [(&str, PageKey); 4] =
    [("L", PageKey::L), ("R", PageKey::R), ("ZL", PageKey::Zl), ("ZR", PageKey::Zr)];

#[test]
fn a_shoulder_key_goes_down_holds_and_lifts_as_any_key_does() {
    for (word, key) in SHOULDERS {
        let state = watched(&[1, 2]);
        let now = Instant::now();
        state.press(1, &format!("1 d {word} 0"), now).unwrap();
        state.press(2, &format!("1 d {word} 0"), now).unwrap();
        assert_eq!(taken(&state, now), [Press::Down(key)], "{word}: one press for two pages");
        state.press(1, &format!("2 u {word} 0"), now).unwrap();
        assert_eq!(taken(&state, now), [], "{word}: the second page holds it");
        state.press(2, &format!("2 u {word} 0"), now).unwrap();
        assert_eq!(taken(&state, now), [Press::Up(key)], "{word}: let go with the last page");
        state.press(1, &format!("3 d {word} 0"), now).unwrap();
        assert_eq!(taken(&state, now), [Press::Down(key)], "{word}: pressed again");
        assert_eq!(taken(&state, now + PRESS_SILENCE), [Press::Up(key)], "{word}: a silent page lets go");
    }
}

#[test]
fn every_key_word_is_read_back_whole_and_no_other_word_is() {
    for key in PageKey::ALL {
        assert_eq!(PageKey::parse(key.word()), Some(key), "{}", key.word());
    }
    for word in ["Z", "zl", "ZL ", "C", "HOME"] {
        assert_eq!(PageKey::parse(word), None, "{word}");
    }
}

#[test]
fn console_only_refuses_presses_and_still_lets_go() {
    let state = watched(&[1]);
    let now = Instant::now();
    state.press(1, "1 d A 0\n2 c 0 90 0", now).unwrap();
    state.show_console_only(ConsoleOnly::NandKeys);
    let refused = state.press(1, "3 d B 0\n4 u A 0\n5 c 0 0 0\n6 t 1 1 0", now).unwrap_err();
    assert_eq!((refused.failure, refused.detail.as_deref()), (Failure::ConsoleOnly, Some("nand_keys")));
    let expected =
        [Press::Down(PageKey::A), Press::Stick { x: 0, y: 90 }, Press::Up(PageKey::A), Press::Stick { x: 0, y: 0 }];
    assert_eq!(taken(&state, now), expected);
    state.show_console_only(ConsoleOnly::ButtonTest);
    assert_eq!(failure(state.press(1, "7 t 300 220 0\n8 l 10", now)), None, "its B is tapped");
    assert_eq!(failure(state.press(1, "9 d B 0", now)), Some(Failure::ConsoleOnly));
    state.show_console_only(ConsoleOnly::Typing);
    assert_eq!(failure(state.press(1, "10 t 1 1 0", now)), Some(Failure::ConsoleOnly));
    state.show_console_only(ConsoleOnly::None);
    assert_eq!(failure(state.press(1, "11 d B 0", now)), None);
}

#[test]
fn the_camera_screen_refuses_presses_with_its_own_reason_and_still_lets_go() {
    let state = watched(&[1]);
    let now = Instant::now();
    state.press(1, "1 d A 0", now).unwrap();
    state.show_console_only(ConsoleOnly::Scanning);
    let refused = state.press(1, "2 d B 0\n3 u A 0\n4 t 1 1 0", now).unwrap_err();
    assert_eq!((refused.failure, refused.detail.as_deref()), (Failure::ConsoleOnly, Some("scanning")));
    assert_eq!(taken(&state, now), [Press::Down(PageKey::A), Press::Up(PageKey::A)]);
    state.show_console_only(ConsoleOnly::None);
    assert_eq!(failure(state.press(1, "5 d B 0", now)), None);
}

#[test]
fn presses_the_app_has_not_taken_are_held_to_four_batches() {
    let state = watched(&[1]);
    let now = Instant::now();
    let lines = |from: u32| -> String {
        (from..from + MOST_PRESS_LINES as u32)
            .map(|seq| [seq.to_string(), ["u", "d"][seq as usize % 2].into(), "A 0\n".into()].join(" "))
            .collect()
    };
    for at in 0..4 {
        assert_eq!(failure(state.press(1, &lines(1 + at * 64), now)), None);
    }
    assert_eq!(failure(state.press(1, &lines(257), now)), Some(Failure::PressesWaiting));
    assert_eq!(taken(&state, now).len(), MOST_WAITING);
    assert_eq!(failure(state.press(1, &lines(257), now)), None, "sent again");
    assert!(state.press_bytes() <= 2 * MOST_WAITING * size_of::<(Instant, Press)>() + 4 * size_of::<Page>());
}
