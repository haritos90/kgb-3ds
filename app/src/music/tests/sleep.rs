//! No sleep comes while the sound service opens or closes.

use server::music::player::{Command, Status};

use super::{GateGuard, bench, settled, tracks, wait_gate_calls};

#[test]
fn sleep_is_held_off_until_sound_opened_and_until_it_closed() {
    let bench = bench("music-sleep");
    let (music, sound) = (&bench.app.music, &bench.fake.sound);
    assert!(!music.keeps_awake());
    let opens = sound.open_gate.calls();
    sound.open_gate.close();
    let opening = GateGuard(sound.open_gate.clone());
    music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert!(music.keeps_awake(), "from the press on");
    wait_gate_calls(&sound.open_gate, opens + 1);
    music.follow(&bench.app, false, false);
    assert!(music.keeps_awake() && music.view().status == Status::Stopped, "nothing plays yet");
    drop(opening);
    assert_eq!(settled(&bench, false, false).status, Status::Playing);

    let clears = sound.clear_gate.calls();
    sound.clear_gate.close();
    let closing = GateGuard(sound.clear_gate.clone());
    music.send(&bench.app, Command::Stop);
    wait_gate_calls(&sound.clear_gate, clears + 1);
    music.follow(&bench.app, false, false);
    assert!(music.keeps_awake() && !music.view().is_live(), "stopped, but not closed");
    drop(closing);
    settled(&bench, false, false);
    assert!(!music.keeps_awake());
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
        assert!(!music.keeps_awake(), "nobody knows whether it ever ends");
    }
    drop(opening);
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    // It answers again, so the next change counts.
    let clears = sound.clear_gate.calls();
    sound.clear_gate.close();
    let closing = GateGuard(sound.clear_gate.clone());
    music.send(&bench.app, Command::Stop);
    wait_gate_calls(&sound.clear_gate, clears + 1);
    assert!(music.keeps_awake());
    drop(closing);
    music.quit();
}
