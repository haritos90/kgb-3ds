use std::sync::mpsc::channel;
use std::thread;

use super::*;
use crate::config::Settings;
use crate::state::{Active, Job, Reach, Subject, Versions};
use crate::tests::waiting::{PATIENCE, is_silent, wait_until};

fn state() -> Arc<State> {
    State::new(Settings::default())
}

/// Lets the time after the last writing request go by.
fn pass_gap(state: &State) {
    state.hold_clock(Some(state.now() + WRITE_GAP));
}

fn job(kind: Kind) -> Job {
    Job::new(kind, Subject::Path("/photos/lake.jpg".into()))
}

/// `begin` under the open keyboard, kept back or not.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn begin_under_it(is_kept: bool, what: &str, begin: impl FnOnce(&Arc<State>) -> Active + Send) {
    let state = &state();
    let mut open = state.open_keyboard();
    assert!(open.is_some(), "nothing writes");
    let (tells, told) = channel();
    thread::scope(|scope| {
        scope.spawn(move || tells.send(begin(state)).unwrap());
        if is_kept {
            assert!(is_silent(&told) && state.transfer_count() == 0, "{what} began under it");
            // Counted meanwhile, so no keyboard opens before it runs.
            let count = |door: &Door| door.starting + door.others;
            wait_until(|| count(&state.keyboard.door.locked()) == 1, what);
            open = None;
        }
        let active = told.recv_timeout(PATIENCE).expect(what);
        assert_eq!(state.transfer_count(), 1);
        drop((active, open));
    });
}

#[test]
fn what_writes_or_fetches_begins_once_the_keyboard_closed() {
    for kind in Kind::ALL {
        let row = state().begin(job(kind), 0, Reach::Anywhere);
        let is_other = matches!(kind, Kind::Download | Kind::Check);
        let is_kept = row.transfer.writes() && kind != Kind::Queued || is_other;
        begin_under_it(is_kept, &format!("{kind:?}"), |state| state.begin(job(kind), 0, Reach::Anywhere));
    }
    begin_under_it(true, "an install", |state| state.begin_install(None, "game.cia", 1, Versions::default()));
    begin_under_it(true, "a resumed install", |state| state.begin_resumed("game.cia", 2, 1));
    let delete = |state: &Arc<State>| state.begin_unless(job(Kind::Delete), 0, Reach::Console, |_| false).unwrap();
    begin_under_it(true, "a guarded job", delete);
    // These wait already, and what they become waits here.
    begin_under_it(false, "a queued install", |state| state.begin_queued("game.cia", 1));
    for kind in [Kind::Move, Kind::Check, Kind::Download, Kind::Uninstall] {
        begin_under_it(false, &format!("a queued {kind:?}"), |state| state.queue(job(kind), Reach::Console));
    }
}

/// Whether HOME, sleep, closing or leaving wait for work.
fn is_waited_for(state: &State) -> bool {
    state.is_writing() || state.is_writing_past_queue() || state.is_writing_or_queued()
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn an_uninstall_counts_as_writing_from_the_door_until_it_ends() {
    let state = &state();
    let running = state.begin(job(Kind::Uninstall), 0, Reach::Anywhere);
    assert!(running.transfer.writes() && state.open_keyboard().is_none(), "it opened over an uninstall");
    assert!(state.is_writing() && state.is_writing_past_queue() && state.is_writing_or_queued());
    running.transfer.cancel();
    assert!(running.transfer.writes() && state.is_writing(), "stopping still holds HOME");
    drop(running);
    assert!(!is_waited_for(state));
    let waiting = state.queue(job(Kind::Uninstall), Reach::Anywhere);
    assert!(!waiting.transfer.writes() && !state.is_writing() && !state.is_writing_past_queue());
    assert!(state.is_writing_or_queued());
    let open = state.open_keyboard().expect("one that waits its turn removes nothing");
    drop(waiting);
    let (tells, told) = channel();
    thread::scope(|scope| {
        let open = open;
        let begun = scope.spawn(move || {
            let running = state.begin(job(Kind::Uninstall), 0, Reach::Anywhere);
            tells.send(()).unwrap();
            running
        });
        wait_until(|| state.is_starting(), "the start never came");
        assert!(is_silent(&told), "it began under the keyboard");
        assert!(state.is_writing() && state.is_writing_past_queue() && state.is_writing_or_queued());
        drop(open);
        let mut has_gap = false;
        while !begun.is_finished() {
            has_gap |= !state.is_writing();
        }
        let running = begun.join().unwrap();
        assert!(!has_gap && state.open_keyboard().is_none() && state.is_writing());
        drop(running);
    });
    assert!(state.open_keyboard().is_some() && !is_waited_for(state));
}

#[test]
fn the_keyboard_stays_shut_between_two_requests_of_a_copy() {
    let (state, begun) = (state(), Instant::now());
    state.hold_clock(Some(begun));
    for _ in 0..2 {
        drop(state.admit_writing().expect("the next one goes on"));
        let ended = state.now();
        state.hold_clock(Some(ended + WRITE_GAP / 2));
        assert!(state.open_keyboard().is_none(), "the next request may be on its way");
    }
    state.hold_clock(Some(begun + 2 * WRITE_GAP));
    assert!(state.open_keyboard().is_some());
}

#[test]
fn the_first_refusal_under_each_keyboard_is_told() {
    let state = state();
    for _ in 0..2 {
        let open = state.open_keyboard();
        assert!(open.is_some() && state.is_first_refusal());
        assert!(!state.is_first_refusal() && !state.is_first_refusal());
    }
}

#[test]
fn the_keyboard_stays_shut_while_anything_writes_or_is_let_in() {
    let state = state();
    let writing = state.begin(job(Kind::Copy), 0, Reach::Anywhere);
    assert!(state.open_keyboard().is_none());
    drop(writing);
    let request = state.admit_writing().expect("the keyboard is shut");
    assert!(state.open_keyboard().is_none(), "judged, but not listed yet");
    drop(request);
    pass_gap(&state);
    let reading = state.begin(job(Kind::Download), 0, Reach::Anywhere);
    let open = state.open_keyboard().expect("reading may be cut short");
    assert!(state.open_keyboard().is_none());
    assert_eq!(state.admit_writing().err(), Some(Failure::KeyboardOpen));
    drop((open, reading));
    // Asked again, the same request is let in.
    assert!(state.admit_writing().is_ok());
    pass_gap(&state);
    assert!(state.open_keyboard().is_some());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn work_kept_back_counts_as_writing_until_it_is_listed() {
    let state = state();
    let open = state.open_keyboard().unwrap();
    thread::scope(|scope| {
        let begun = scope.spawn(|| state.begin(job(Kind::Clear), 0, Reach::Anywhere));
        wait_until(|| state.is_starting(), "the start never came");
        // The main thread asks before it lets go.
        assert!(state.is_writing() && state.is_writing_past_queue() && state.is_writing_or_queued());
        drop(open);
        let mut has_gap = false;
        while !begun.is_finished() {
            has_gap |= !state.is_writing();
        }
        assert!(!has_gap && state.is_writing(), "HOME or sleep could come between");
        drop(begun.join().unwrap());
    });
    assert!(!state.is_writing());
}
