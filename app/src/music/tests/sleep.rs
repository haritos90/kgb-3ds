//! No sleep comes while the sound service opens or closes.

use std::sync::atomic::Ordering;
use std::time::Instant;

use server::music::player::{Command, Status, View};

use super::{GateGuard, bench, settled, tracks, wait_gate_calls};
use crate::period::CHANGE_WAIT;
use crate::tests::Bench;

#[test]
fn sleep_is_held_off_until_sound_opened_and_until_it_closed() {
    let bench = bench("music-sleep");
    let (music, sound) = (&bench.app.music, &bench.fake.sound);
    assert!(!music.keeps_awake(Instant::now()));
    let opens = sound.open_gate.calls();
    sound.open_gate.close();
    let opening = GateGuard(sound.open_gate.clone());
    music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert!(music.keeps_awake(Instant::now()), "from the press on");
    wait_gate_calls(&sound.open_gate, opens + 1);
    music.follow(&bench.app, false, false);
    assert!(music.keeps_awake(Instant::now()) && music.view().status == Status::Stopped, "nothing plays yet");
    drop(opening);
    assert_eq!(settled(&bench, false, false).status, Status::Playing);

    let clears = sound.clear_gate.calls();
    sound.clear_gate.close();
    let closing = GateGuard(sound.clear_gate.clone());
    // It closes later than this, so no time runs out.
    let asked = Instant::now();
    music.send(&bench.app, Command::Stop);
    wait_gate_calls(&sound.clear_gate, clears + 1);
    music.follow(&bench.app, false, false);
    assert!(music.keeps_awake(asked) && !music.view().is_live(), "stopped, but not closed");
    drop(closing);
    settled(&bench, false, false);
    assert!(!music.keeps_awake(Instant::now()));
    music.quit();
}

#[test]
fn a_sound_thread_that_hangs_since_home_holds_off_no_sleep() {
    let bench = bench("music-stuck");
    let (music, sound) = (&bench.app.music, &bench.fake.sound);
    let play = || Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 };
    let opens = sound.open_gate.calls();
    sound.open_gate.close();
    let opening = GateGuard(sound.open_gate.clone());
    music.send(&bench.app, play());
    wait_gate_calls(&sound.open_gate, opens + 1);
    music.suspended();
    for command in [play(), Command::Stop, play()] {
        music.send(&bench.app, command);
        music.follow(&bench.app, false, false);
        assert!(!music.keeps_awake(Instant::now()), "nobody knows whether it ever ends");
    }
    drop(opening);
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    // It answers again, so the next change counts.
    let clears = sound.clear_gate.calls();
    sound.clear_gate.close();
    let closing = GateGuard(sound.clear_gate.clone());
    // It closes later than this, so no time runs out.
    let asked = Instant::now();
    music.send(&bench.app, Command::Stop);
    wait_gate_calls(&sound.clear_gate, clears + 1);
    assert!(music.keeps_awake(asked));
    drop(closing);
    music.quit();
}

/// What shows, and what stays awake, while closing never ends.
fn while_closing_hangs(name: &str, end: impl FnOnce(&Bench)) {
    let bench = bench(name);
    let (music, sound) = (&bench.app.music, &bench.fake.sound);
    music.send(&bench.app, Command::Play { tracks: tracks(), first: 2, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    let clears = sound.clear_gate.calls();
    sound.clear_gate.close();
    let closing = GateGuard(sound.clear_gate.clone());
    let asked = Instant::now();
    end(&bench);
    wait_gate_calls(&sound.clear_gate, clears + 1);
    music.follow(&bench.app, false, false);
    assert_eq!(music.view(), View::default(), "{name}: the list is over, and nothing sounds");
    assert!(music.keeps_awake(asked), "{name}: it may close in a moment");
    let late = Instant::now() + CHANGE_WAIT;
    assert!(!music.keeps_awake(late), "{name}: nobody knows whether it ever closes");
    // A song asked for meanwhile waits behind it.
    music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert!(!music.keeps_awake(late), "{name}");
    sound.plays_on.store(false, Ordering::Release);
    drop(closing);
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    assert!(music.keeps_awake(late), "{name}: it answers again");
    music.quit();
}

#[test]
fn sound_that_hangs_as_it_closes_holds_off_no_sleep() {
    while_closing_hangs("music-ends", |bench| bench.fake.sound.plays_on.store(true, Ordering::Release));
    while_closing_hangs("music-next", |bench| bench.app.music.send(&bench.app, Command::Next));
    while_closing_hangs("music-stop", |bench| bench.app.music.send(&bench.app, Command::Stop));
}
