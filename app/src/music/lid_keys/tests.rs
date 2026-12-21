use std::time::{Duration, Instant};

use ui::model::{Tab, Touch};

use super::*;
use crate::nav::Keys;
use crate::tests::{Bench, answered};

const NONE: Buttons = Buttons::empty();
const LEFT: Buttons = Buttons::L;
const RIGHT: Buttons = Buttons::R;
const STEP: Duration = Duration::from_millis(25);

/// One pass: keys down, let go, and held.
fn pass(down: Buttons, up: Buttons, held: Buttons) -> Console {
    Console { keys: Read { down, up, repeat: down, held }, finger: Finger::Up, stick: 0 }
}

fn emptied() -> Console {
    pass(NONE, NONE, NONE)
}

fn name_of(command: Option<&Command>) -> &'static str {
    match command {
        None => "",
        Some(Command::Previous) => "previous",
        Some(Command::Next) => "next",
        Some(Command::Toggle) => "toggle",
        Some(_) => "other",
    }
}

/// Runs timed passes with pauses after single releases.
fn sequence() -> [(Duration, Console); 10] {
    [
        (Duration::ZERO, pass(LEFT, NONE, LEFT)),
        (STEP, pass(NONE, LEFT, NONE)),
        (LID_CHORD_WINDOW, emptied()),
        (STEP, pass(RIGHT, NONE, RIGHT)),
        (STEP, pass(NONE, RIGHT, NONE)),
        (LID_CHORD_WINDOW, emptied()),
        (STEP, pass(LEFT, NONE, LEFT)),
        (STEP, pass(RIGHT, NONE, LEFT | RIGHT)),
        (STEP, pass(NONE, LEFT, RIGHT)),
        (STEP, pass(NONE, RIGHT, NONE)),
    ]
}

fn heard(lid: &mut LidKeys, is_shut: bool, is_on: bool) -> (Vec<&'static str>, Vec<Console>) {
    let mut now = Instant::now();
    let (mut commands, mut left) = (Vec::new(), Vec::new());
    for (wait, mut console) in sequence() {
        now += wait;
        commands.push(name_of(lid.take(&mut console, is_shut, is_on, now).as_ref()));
        left.push(console);
    }
    (commands, left)
}

#[test]
fn with_the_switch_on_l_r_and_both_reach_music_alone() {
    let (heard, left) = heard(&mut LidKeys::default(), true, true);
    assert_eq!(heard, ["", "", "previous", "", "", "next", "", "toggle", "", ""]);
    assert!(left.iter().all(|console| *console == emptied()));
}

#[test]
fn with_the_switch_off_no_key_does_anything() {
    let (heard, left) = heard(&mut LidKeys::default(), true, false);
    assert!(heard.iter().all(|name| name.is_empty()));
    assert!(left.iter().all(|console| *console == emptied()));
}

#[test]
fn an_open_lid_lets_every_key_through() {
    let mut lid = LidKeys::default();
    let (heard, left) = heard(&mut lid, false, true);
    assert!(heard.iter().all(|name| name.is_empty()));
    let expected: Vec<Console> = sequence().into_iter().map(|(_, console)| console).collect();
    assert_eq!(left, expected);
}

#[test]
fn keys_held_across_lid_close_never_fire_on_release() {
    let mut lid = LidKeys::default();
    let now = Instant::now();
    // Held while lid is open, then closed and released.
    assert!(lid.take(&mut pass(LEFT, NONE, LEFT), false, true, now).is_none());
    let mut still_held = pass(NONE, NONE, LEFT);
    assert!(lid.take(&mut still_held, true, true, now + STEP).is_none());
    assert_eq!(still_held, emptied());
    let mut released = pass(NONE, LEFT, NONE);
    assert!(lid.take(&mut released, true, true, now + STEP * 2).is_none());
    assert_eq!(released, emptied());
    assert!(lid.take(&mut emptied(), true, true, now + STEP * 2 + LID_CHORD_WINDOW).is_none());
    // Fresh press while closed works normally.
    assert!(lid.take(&mut pass(LEFT, NONE, LEFT), true, true, now + STEP * 10).is_none());
    assert!(lid.take(&mut pass(NONE, LEFT, NONE), true, true, now + STEP * 11).is_none());
    assert!(matches!(
        lid.take(&mut emptied(), true, true, now + STEP * 11 + LID_CHORD_WINDOW),
        Some(Command::Previous)
    ));
}

#[test]
fn keys_held_past_press_limit_never_fire() {
    let mut lid = LidKeys::default();
    let now = Instant::now();
    assert!(lid.take(&mut pass(RIGHT, NONE, RIGHT), true, true, now).is_none());
    assert!(lid.take(&mut pass(NONE, RIGHT, NONE), true, true, now + PRESS_LIMIT).is_none());
    assert!(lid.take(&mut emptied(), true, true, now + PRESS_LIMIT + LID_CHORD_WINDOW).is_none());
}

#[test]
fn staggered_non_overlapping_l_then_r_within_chord_window_toggles() {
    let mut lid = LidKeys::default();
    let now = Instant::now();
    // L pressed and released, then R within chord window.
    assert!(lid.take(&mut pass(LEFT, NONE, LEFT), true, true, now).is_none());
    assert!(lid.take(&mut pass(NONE, LEFT, NONE), true, true, now + STEP).is_none());
    assert!(matches!(lid.take(&mut pass(RIGHT, NONE, RIGHT), true, true, now + STEP * 3), Some(Command::Toggle)));
    // Releasing R afterwards must not misfire Next.
    assert!(lid.take(&mut pass(NONE, RIGHT, NONE), true, true, now + STEP * 4).is_none());
    assert!(lid.take(&mut emptied(), true, true, now + STEP * 4 + LID_CHORD_WINDOW).is_none());
}

#[test]
fn rapid_double_tap_same_key_emits_both() {
    let mut lid = LidKeys::default();
    let now = Instant::now();
    assert!(lid.take(&mut pass(RIGHT, NONE, RIGHT), true, true, now).is_none());
    assert!(lid.take(&mut pass(NONE, RIGHT, NONE), true, true, now + STEP).is_none());
    // Second R press flushes the first Next immediately.
    assert!(matches!(lid.take(&mut pass(RIGHT, NONE, RIGHT), true, true, now + STEP * 2), Some(Command::Next)));
    assert!(lid.take(&mut pass(NONE, RIGHT, NONE), true, true, now + STEP * 3).is_none());
    assert!(matches!(lid.take(&mut emptied(), true, true, now + STEP * 3 + LID_CHORD_WINDOW), Some(Command::Next)));
}

#[test]
fn a_key_no_lid_lets_through_passes_untouched() {
    let mut lid = LidKeys::default();
    let now = Instant::now();
    for mut console in [pass(Buttons::A, NONE, Buttons::A), pass(LEFT, NONE, LEFT | Buttons::DPAD_UP)] {
        let before = console;
        assert!(lid.take(&mut console, true, true, now).is_none());
        assert_eq!(console, before);
    }
    let mut touched = Console { finger: Finger::Lost, ..pass(LEFT, NONE, LEFT) };
    assert!(lid.take(&mut touched, true, true, now).is_none());
    assert_eq!(touched.keys.down, LEFT);
}

/// The screens take a pass the lid keys saw first.
fn handled(bench: &mut Bench, console: Console, is_shut: bool, is_on: bool) {
    let mut console = console;
    LidKeys::default().take(&mut console, is_shut, is_on, Instant::now());
    let Read { down, repeat, held, .. } = console.keys;
    bench.keys(&Keys::new(down, repeat, down, (held, console.stick), None));
}

#[test]
fn a_press_through_the_lid_never_reaches_the_screens() {
    for is_on in [true, false] {
        let mut bench = Bench::new(&format!("lid-keys-{is_on}"), Some(&answered()));
        bench.tap(Touch::Tab(Tab::Files));
        let before = bench.screens().1.body;
        for console in [
            pass(LEFT, NONE, LEFT),
            pass(RIGHT, NONE, RIGHT),
            pass(LEFT | RIGHT, NONE, LEFT | RIGHT),
            pass(Buttons::ZR, NONE, Buttons::ZR),
        ] {
            handled(&mut bench, console, true, is_on);
        }
        let (_, after) = bench.screens();
        assert_eq!((after.tab, after.body), (Tab::Files, before), "nothing moved");
        // The same press with the lid open turns the tab.
        handled(&mut bench, pass(RIGHT, NONE, RIGHT), false, is_on);
        assert_ne!(bench.screens().1.tab, Tab::Files);
    }
}

#[test]
fn manual_dark_mode_passes_l_r_and_chord_only_when_on_and_lets_other_keys_wake() {
    assert_eq!(mode(false, true, true), Mode::Dark);
    assert_eq!(mode(false, true, false), Mode::Off);
    assert_eq!(mode(true, true, false), Mode::Lid { is_on: false });
    assert_eq!(mode(false, false, true), Mode::Off);

    // Manual dark with music live consumes L, R, and L+R.
    let mut lid = LidKeys::default();
    let mut now = Instant::now();
    let (mut commands, mut left) = (Vec::new(), Vec::new());
    for (wait, mut console) in sequence() {
        now += wait;
        commands.push(name_of(lid.take_in(&mut console, Mode::Dark, now).as_ref()));
        left.push(console);
    }
    assert_eq!(commands, ["", "", "previous", "", "", "next", "", "toggle", "", ""]);
    assert!(left.iter().all(|console| *console == emptied()));

    // Non-L/R keys pass untouched in dark mode to wake screens.
    for mut console in [
        pass(Buttons::A, NONE, Buttons::A),
        pass(Buttons::ZL, NONE, Buttons::ZL),
        Console {
            finger: Finger::At(ui::screens::Point { x: 100, y: 100 }),
            ..pass(Buttons::TOUCH, NONE, Buttons::TOUCH)
        },
    ] {
        let before = console;
        assert!(lid.take_in(&mut console, Mode::Dark, now).is_none());
        assert_eq!(console, before);
    }

    // When off or stopped, L passes untouched to wake screens.
    let mut wake_l = pass(LEFT, NONE, LEFT);
    assert!(lid.take_in(&mut wake_l, mode(false, true, false), now).is_none());
    assert_eq!(wake_l, pass(LEFT, NONE, LEFT));
}

#[test]
fn take_with_lid_reads_fresh_lid_on_shoulder_press_even_while_poll_is_blocked() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use server::platform::{Threads, Worker};

    use crate::platform::StatusSampler;
    use crate::tests::Gate;

    struct BlockedThreads;

    impl Threads for BlockedThreads {
        #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
        fn spawn(&self, _worker: Worker, work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
            std::thread::spawn(work);
            Ok(())
        }
    }

    let sampler = Arc::new(StatusSampler::default());
    let gate = Arc::new(Gate::open());
    gate.close();
    let gate_bg = gate.clone();
    assert!(sampler.poll_lid(&BlockedThreads, move || {
        gate_bg.pass();
        true
    }));
    // Wait until async poll holds the worker slot.
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }

    // Hardware lid flips closed while async poll is stuck open.
    let hw_open = Arc::new(AtomicBool::new(false));
    let sync_reads = AtomicUsize::new(0);
    let mut lid = LidKeys::default();
    let mut now = Instant::now();
    let context = Context { is_under_lid: false, is_dark: false, is_on: true };
    let mut step = |console: &mut Console, at: Instant| {
        lid.take_with_lid(console, context, at, |is_fresh| {
            if is_fresh {
                sync_reads.fetch_add(1, Ordering::Relaxed);
                sampler
                    .refresh_lid_now(|| Some(hw_open.load(Ordering::Acquire)))
                    .unwrap_or_else(|| sampler.is_lid_open())
            } else {
                sampler.is_lid_open()
            }
        })
    };

    // Idle frame and face key never trigger synchronous lid IPC.
    assert!(step(&mut emptied(), now).is_none());
    assert!(step(&mut pass(Buttons::A, NONE, Buttons::A), now).is_none());
    assert_eq!(sync_reads.load(Ordering::Relaxed), 0);
    assert!(sampler.is_lid_open(), "cache still stale before shoulder press");

    // Fresh L press refreshes lid synchronously and swallows key.
    let mut press_l = pass(LEFT, NONE, LEFT);
    assert!(step(&mut press_l, now).is_none());
    assert_eq!(press_l, emptied(), "L swallowed under freshly closed lid");
    assert_eq!(sync_reads.load(Ordering::Relaxed), 1);
    assert!(!sampler.is_lid_open(), "cache updated synchronously");

    // Release and wait for chord window emits Previous.
    now += STEP;
    assert!(step(&mut pass(NONE, LEFT, NONE), now).is_none());
    now += LID_CHORD_WINDOW;
    assert!(matches!(step(&mut emptied(), now), Some(Command::Previous)));

    // L+R chord right after lid flip emits Toggle immediately.
    let mut press_both = pass(LEFT | RIGHT, NONE, LEFT | RIGHT);
    now += STEP;
    assert!(matches!(step(&mut press_both, now), Some(Command::Toggle)));
    assert_eq!(press_both, emptied());
    gate.release();
}
