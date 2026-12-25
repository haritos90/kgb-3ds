//! How long a question waits, and between keyframes.

use std::sync::mpsc;

use super::*;
use crate::period::PICTURE_WAIT;
use crate::tests::waiting::{PATIENCE, is_silent};

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_question_nothing_answers_ends_when_its_time_is_up() {
    let (state, now) = (State::new(Settings::default()), Instant::now());
    state.hold_clock(Some(now));
    let ask = Ask { watcher: 1, since: 0, until: now + PICTURE_WAIT };
    let (asking, (told, tells)) = (state.clone(), mpsc::channel());
    std::thread::spawn(move || told.send(matches!(asking.watch(ask, &|| false), Watch::Nothing)));
    assert!(is_silent(&tells), "it waits for a picture");
    // Its page is not yet silent: only time ends it.
    state.hold_clock(Some(ask.until));
    let ended = tells.recv_timeout(PATIENCE);
    state.leave(ask.watcher);
    assert_eq!(ended, Ok(true));
}

#[test]
fn a_keyframe_goes_to_a_page_at_most_once_a_pace() {
    let (state, mut app, start) = (State::new(Settings::default()), App::new(), Instant::now());
    let ask = |until| Ask { watcher: 1, since: 0, until };
    assert!(matches!(state.watch(ask(start), &|| true), Watch::Nothing));
    for (at, pixel) in app.top.iter_mut().enumerate() {
        *pixel = (at as u16).wrapping_mul(40503);
    }
    state.publish(&app.picture(Due::Whole, Marks::default()), start);
    let size = |watched| if let Watch::Answer(answer) = watched { answer.size() } else { 0 };
    // Each keyframe went between its two times.
    let next = |is_patient: bool| {
        let (before, until) = (Instant::now(), Instant::now() + if is_patient { LONG } else { Duration::ZERO });
        let bytes = at_once(|| size(state.watch(ask(until), &|| !is_patient)));
        (bytes > 150 * 1024).then(|| (before, Instant::now()))
    };
    let mut last = next(false).expect("the first goes at once");
    for is_patient in (0..200).map(|_| false).chain([true; 3]) {
        let sent = next(is_patient);
        assert!(sent.is_some() || !is_patient, "it goes once the pace passed");
        if let Some(sent) = sent {
            assert!(sent.1 - last.0 >= PICTURE_PACE, "a second keyframe within the pace");
            last = sent;
        }
    }
}
