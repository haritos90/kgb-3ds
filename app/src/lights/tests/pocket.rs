//! Pocket pause grace window and closed-lid listening cadence tests.

use std::time::Duration;

use server::config::Settings;
use server::music::player::Command;
use ui::screens::{Finger, Point};

use super::{Bench, FACE_KEY, MOMENT, NO_INPUT, SERVING_UNDER_LID, SHOULDER_KEY, Wait, Work};
use crate::buttons::Buttons;
use crate::music::lid_keys::{self, LidKeys};
use crate::period::{DARK_STEP, LID_CHORD_WINDOW, LID_EVERY, LID_LISTEN_STEP, POCKET_PAUSE_GRACE};
use crate::remote::{self, Inputs, Read};

#[test]
fn a_closed_lid_sleeps_longer_between_passes_unless_a_song_listens() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    bench.frame(NO_INPUT, None);
    assert_eq!(bench.lights.wait(false), Wait::Sleep(LID_EVERY));
    assert_eq!(bench.lights.wait(true), Wait::Frame);
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep && !bench.lights.is_lit(), "a song keeps it awake");
    assert_eq!(bench.lights.wait(false), Wait::Sleep(LID_LISTEN_STEP));
    bench.work = Work::default();
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.sleep, "a paused song lets it sleep");
}

#[test]
fn pocket_pause_keeps_awake_for_grace_window_then_sleeps() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.lid_open = false;
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep && bench.lights.is_under_lid());
    assert_eq!(bench.lights.wait(false), Wait::Sleep(LID_LISTEN_STEP));

    // User pauses in pocket with headphones and lid keys enabled.
    bench.work = Work { is_listening: true, can_pocket_resume: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep, "grace window prevents immediate sleep");
    assert_eq!(bench.lights.wait(false), Wait::Sleep(LID_LISTEN_STEP));

    // Still awake just before grace expires.
    bench.later(POCKET_PAUSE_GRACE.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep);

    // Resuming clears timer; next pause starts a fresh window.
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    bench.work = Work { is_listening: true, can_pocket_resume: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    bench.later(POCKET_PAUSE_GRACE.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep, "second pause received a fresh grace window");

    // Once expired, console sleeps and never re-arms while paused.
    bench.later(MOMENT);
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.sleep);
    bench.later(Duration::from_secs(10));
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.sleep, "expired grace must not re-arm");
}

#[test]
fn pocket_pause_without_headphones_or_lid_keys_sleeps_at_once() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.lid_open = false;
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep);

    // Headphones unplugged or lid keys off: can_pocket_resume is false.
    bench.work = Work { is_listening: false, can_pocket_resume: false, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.sleep);
}

#[test]
fn pocket_pause_grace_works_right_after_face_key_starts_playback() {
    let mut bench = Bench::new(&Settings::default());
    // Pressing A sets the 30 s open-lid proof window.
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(FACE_KEY, None);
    assert!(!bench.console.allowed.sleep);

    // Close lid 2 s later and pause via L+R.
    bench.later(Duration::from_secs(2));
    bench.console.lid_open = false;
    bench.work = Work { is_listening: true, can_pocket_resume: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep, "grace must not be masked by open_until");

    // Stays awake across the 3-minute grace window, then sleeps.
    bench.later(POCKET_PAUSE_GRACE.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep);
    bench.later(MOMENT);
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.sleep);
}

fn step_dark(bench: &mut Bench, lid: &mut LidKeys, console: remote::Console, is_on: bool) -> Option<Command> {
    let mut pass = console;
    let is_shut = bench.lights.is_under_lid() || !bench.console.lid_open;
    let active = lid_keys::mode(is_shut, bench.lights.is_dark(), is_on);
    let command = lid.take_in(&mut pass, active, bench.console.now);
    let input = Inputs::default().join(pass, &bench.state, bench.console.now, false).lights(true);
    bench.frame(input, None);
    command
}

#[test]
fn manual_dark_shoulder_keys_control_playback_without_waking_and_other_input_wakes() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.darken();
    bench.fade_out();
    assert!(bench.lights.is_dark() && !bench.console.lit && bench.console.lid_open);
    assert_eq!(bench.lights.wait(false), Wait::Sleep(LID_LISTEN_STEP));

    let mut lid = LidKeys::default();
    let key =
        |down, up, held| remote::Console { keys: Read { down, up, repeat: down, held }, finger: Finger::Up, stick: 0 };
    let none = Buttons::empty();

    // L press/release emits Previous without waking screens.
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::L, none, Buttons::L), true).is_none());
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(none, Buttons::L, none), true).is_none());
    bench.later(LID_CHORD_WINDOW);
    assert!(matches!(step_dark(&mut bench, &mut lid, key(none, none, none), true), Some(Command::Previous)));
    assert!(bench.lights.is_dark() && !bench.console.lit, "L keeps screens dark");

    // R press/release emits Next without waking screens.
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::R, none, Buttons::R), true).is_none());
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(none, Buttons::R, none), true).is_none());
    bench.later(LID_CHORD_WINDOW);
    assert!(matches!(step_dark(&mut bench, &mut lid, key(none, none, none), true), Some(Command::Next)));
    assert!(bench.lights.is_dark() && !bench.console.lit, "R keeps screens dark");

    // L+R chord emits Toggle without waking screens.
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::L, none, Buttons::L), true).is_none());
    bench.later(Duration::from_millis(20));
    let chord = step_dark(&mut bench, &mut lid, key(Buttons::R, none, Buttons::L | Buttons::R), true);
    assert!(matches!(chord, Some(Command::Toggle)));
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(none, Buttons::L | Buttons::R, none), true).is_none());
    assert!(bench.lights.is_dark() && !bench.console.lit, "L+R keeps screens dark");

    // Pressing A wakes screens cleanly.
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::A, none, Buttons::A), true).is_none());
    assert!(bench.lights.is_lit() && bench.console.lit, "A wakes dark screens");

    // Touch also wakes screens cleanly.
    bench.darken();
    bench.fade_out();
    assert!(bench.lights.is_dark() && !bench.console.lit);
    let touch = remote::Console {
        keys: Read { down: Buttons::TOUCH, repeat: Buttons::TOUCH, held: Buttons::TOUCH, up: none },
        finger: Finger::At(Point { x: 160, y: 120 }),
        stick: 0,
    };
    assert!(step_dark(&mut bench, &mut lid, touch, true).is_none());
    assert!(bench.lights.is_lit() && bench.console.lit, "Touch wakes dark screens");
}

#[test]
fn manual_dark_shoulders_wake_screens_when_setting_off_or_music_stopped() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = Work { is_playing: false, is_listening: false, ..Work::default() };
    bench.darken();
    bench.fade_out();
    assert!(bench.lights.is_dark() && !bench.console.lit);
    assert_eq!(bench.lights.wait(false), Wait::Sleep(DARK_STEP));

    let mut lid = LidKeys::default();
    let press_r = remote::Console {
        keys: Read { down: Buttons::R, repeat: Buttons::R, held: Buttons::R, up: Buttons::empty() },
        finger: Finger::Up,
        stick: 0,
    };
    assert!(step_dark(&mut bench, &mut lid, press_r, false).is_none());
    assert!(bench.lights.is_lit() && bench.console.lit, "R wakes screens when lid keys off or stopped");
}

#[test]
fn manual_dark_two_shoulder_chords_pause_and_resume_without_waking() {
    let mut bench = Bench::new(&Settings::default());
    let mut view = server::music::player::View {
        status: server::music::player::Status::Playing,
        ..server::music::player::View::default()
    };
    bench.work = Work { is_playing: view.keeps_awake(), is_listening: view.is_live(), ..Work::default() };
    bench.darken();
    bench.fade_out();
    assert!(bench.lights.is_dark() && !bench.console.lit && bench.console.lid_open);

    let mut lid = LidKeys::default();
    let key =
        |down, up, held| remote::Console { keys: Read { down, up, repeat: down, held }, finger: Finger::Up, stick: 0 };
    let none = Buttons::empty();

    // First L+R chord pauses playback; view stays live and dark.
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::L, none, Buttons::L), view.is_live()).is_none());
    bench.later(Duration::from_millis(20));
    let pause = step_dark(&mut bench, &mut lid, key(Buttons::R, none, Buttons::L | Buttons::R), view.is_live());
    assert!(matches!(pause, Some(Command::Toggle)));
    view.status = server::music::player::Status::Paused(server::music::player::Hold::Asked);
    assert!(view.is_live());
    bench.work = Work { is_playing: view.keeps_awake(), is_listening: view.is_live(), ..Work::default() };
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(none, Buttons::L | Buttons::R, none), view.is_live()).is_none());
    assert!(bench.lights.is_dark() && !bench.console.lit, "pause keeps screens dark");

    // Idle frame while paused keeps screens dark and listening.
    bench.later(Duration::from_millis(100));
    assert!(step_dark(&mut bench, &mut lid, key(none, none, none), view.is_live()).is_none());
    assert!(bench.lights.is_dark() && !bench.console.lit);

    // Second L+R chord resumes playback without waking screens.
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(Buttons::L, none, Buttons::L), view.is_live()).is_none());
    bench.later(Duration::from_millis(20));
    let resume = step_dark(&mut bench, &mut lid, key(Buttons::R, none, Buttons::L | Buttons::R), view.is_live());
    assert!(matches!(resume, Some(Command::Toggle)));
    view.status = server::music::player::Status::Playing;
    bench.work = Work { is_playing: view.keeps_awake(), is_listening: view.is_live(), ..Work::default() };
    bench.later(Duration::from_millis(20));
    assert!(step_dark(&mut bench, &mut lid, key(none, Buttons::L | Buttons::R, none), view.is_live()).is_none());
    assert!(bench.lights.is_dark() && !bench.console.lit, "resume keeps screens dark");
}

/// Whether the lights admit a chord now.
fn admits_chord(bench: &mut Bench) -> bool {
    let now = bench.console.now;
    bench.lights.admits_chord(&mut bench.console, now)
}

#[test]
fn a_chord_needs_lit_screens_and_a_lid_read_open_just_now() {
    let mut bench = Bench::new(&Settings::default());
    assert!(admits_chord(&mut bench));
    assert_eq!(bench.console.lid_refreshed, 1, "the lid is read afresh");
    // The lid closed; the lights have not noticed yet.
    bench.console.lid_open = false;
    assert!(bench.lights.is_lit() && !admits_chord(&mut bench));
    // A face key's proof does not carry a chord.
    bench.frame(FACE_KEY, None);
    assert!(bench.lights.is_lit() && !admits_chord(&mut bench));
    // Screens dark by choice.
    bench.console.lid_open = true;
    bench.darken();
    bench.fade_out();
    assert!(!bench.lights.is_lit() && !admits_chord(&mut bench));
}

#[test]
fn a_chord_is_refused_under_a_closed_lid_whatever_a_press_woke() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    bench.frame(NO_INPUT, None);
    assert!(!bench.lights.is_lit());
    bench.frame(SHOULDER_KEY, None);
    assert!(!admits_chord(&mut bench), "dark under the lid");
    bench.console.lid_open = true;
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_lit() && admits_chord(&mut bench), "lit again with the lid open");
}

#[test]
fn admits_chord_and_sleep_guard_read_fresh_lid_even_with_stale_cache() {
    let mut bench = Bench::new(&Settings::default());
    // Hardware lid closes while cached background reading stays open.
    bench.console.cached_lid_open = Some(true);
    bench.console.lid_open = false;
    assert!(bench.lights.is_lit() && !admits_chord(&mut bench));
    assert_eq!(bench.console.lid_sync_refreshed, 1);

    // Hardware lid closes right before sleep-allow flips false.
    bench.console.cached_lid_open = Some(true);
    bench.console.lid_open = false;
    bench.work = Work { is_playing: true, is_listening: true, ..Work::default() };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.sleep && bench.lights.is_under_lid() && !bench.console.lit);
    assert_eq!(bench.console.lid_sync_refreshed, 2);

    // Steady-state frames do zero synchronous lid reads.
    bench.frames(5);
    assert_eq!(bench.console.lid_sync_refreshed, 2);
}
