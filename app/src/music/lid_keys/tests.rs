use std::time::{Duration, Instant};

use ui::model::{Tab, Touch};

use super::*;
use crate::nav::Keys;
use crate::platform::StatusSampler;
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

/// The lid as last read, and the keys.
struct Lidded {
    keys: LidKeys,
    lid: StatusSampler,
    now: Instant,
    context: Context,
    /// How often a reading was asked for.
    asked: usize,
}

impl Lidded {
    fn new(context: Context) -> Lidded {
        let (lid, now) = (StatusSampler::default(), Instant::now());
        lid.sample_lid(now, || true);
        Lidded { keys: LidKeys::default(), lid, now: now + STEP, context, asked: 0 }
    }

    /// A pass, `STEP` later; what is left of `console`.
    fn pass(&mut self, mut console: Console) -> (Console, &'static str) {
        self.now += STEP;
        let (lid, asked) = (&self.lid, &mut self.asked);
        let command = self.keys.take_with_lid(&mut console, self.context, self.now, lid.is_lid_open(), |at| {
            *asked += 1;
            lid.lid_since(at)
        });
        (console, name_of(command.as_ref()))
    }

    /// A reading that begins now.
    fn read(&self, is_open: bool) {
        self.lid.sample_lid(self.now, || is_open);
    }
}

const LIT: Context = Context { is_under_lid: false, is_dark: false, is_on: true };

#[test]
fn a_press_right_after_the_lid_closed_reaches_music_alone() {
    let mut lidded = Lidded::new(LIT);
    // The last reading says open; no other began since.
    assert_eq!(lidded.pass(pass(LEFT, NONE, LEFT)), (emptied(), ""));
    assert!(lidded.keys.is_waiting());
    assert_eq!(lidded.pass(pass(NONE, NONE, LEFT)), (emptied(), ""));
    lidded.read(false);
    assert_eq!(lidded.pass(pass(NONE, NONE, LEFT)), (emptied(), ""));
    assert!(!lidded.keys.is_waiting());
    assert_eq!(lidded.pass(pass(NONE, LEFT, NONE)), (emptied(), ""));
    lidded.now += LID_CHORD_WINDOW;
    assert_eq!(lidded.pass(emptied()), (emptied(), "previous"));
    // Both at once, tapped faster than the lid is read.
    lidded.read(true);
    assert_eq!(lidded.pass(pass(LEFT | RIGHT, NONE, LEFT | RIGHT)), (emptied(), ""));
    lidded.read(false);
    assert_eq!(lidded.pass(pass(NONE, LEFT | RIGHT, NONE)), (emptied(), "toggle"));
}

#[test]
fn under_an_open_lid_a_press_comes_a_pass_later_and_whole() {
    let mut lidded = Lidded::new(LIT);
    assert_eq!(lidded.pass(pass(LEFT, NONE, LEFT)), (emptied(), ""));
    lidded.read(true);
    // Let go meanwhile: the press and its end come together.
    assert_eq!(lidded.pass(pass(NONE, LEFT, NONE)), (pass(LEFT, LEFT, NONE), ""));
    assert_eq!(lidded.pass(pass(LEFT, NONE, LEFT)).0, emptied());
    // A key no lid lets through settles it unread.
    let both = pass(LEFT | Buttons::A, NONE, LEFT | Buttons::A);
    assert_eq!(lidded.pass(pass(Buttons::A, NONE, LEFT | Buttons::A)), (both, ""));
    let asked = lidded.asked;
    for console in [emptied(), pass(Buttons::A, NONE, Buttons::A), pass(NONE, LEFT, NONE), pass(NONE, NONE, RIGHT)] {
        assert_eq!(lidded.pass(console), (console, ""), "only a new shoulder press waits");
    }
    assert_eq!(lidded.asked, asked);
}

#[test]
fn a_press_waits_no_longer_than_a_hung_service_may() {
    let mut lidded = Lidded::new(LIT);
    assert_eq!(lidded.pass(pass(LEFT, NONE, LEFT)).0, emptied());
    let since = lidded.now;
    let came = loop {
        let (left, _) = lidded.pass(pass(NONE, NONE, LEFT));
        if left != emptied() {
            break left;
        }
    };
    assert_eq!((came, lidded.now), (pass(LEFT, NONE, LEFT), since + SERVICE_PATIENCE), "as last read: open");
}

#[test]
fn shoulders_under_dark_screens_or_a_lid_known_closed_never_wait() {
    for context in [Context { is_dark: true, ..LIT }, Context { is_under_lid: true, ..LIT }] {
        let mut lidded = Lidded::new(context);
        assert_eq!(lidded.pass(pass(LEFT, NONE, LEFT)), (emptied(), ""));
        assert_eq!(lidded.pass(pass(RIGHT, NONE, LEFT | RIGHT)), (emptied(), "toggle"));
        assert_eq!(lidded.asked, 0);
    }
    // ZL lights dark screens, unless the lid is closed.
    let mut lidded = Lidded::new(Context { is_dark: true, ..LIT });
    let press = pass(Buttons::ZL, NONE, Buttons::ZL);
    assert_eq!(lidded.pass(press).0, emptied());
    lidded.read(true);
    assert_eq!(lidded.pass(pass(NONE, NONE, Buttons::ZL)).0, press);
}
