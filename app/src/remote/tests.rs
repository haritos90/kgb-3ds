//! Page presses beside the console's: repeat, passes, merge, silence.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use server::config::{ScreenshotKeys, Settings};
use server::period::{PRESS_SILENCE, REPLAY_MOST};
use server::state::{Ask, STICK_REACH, TOUCH_HEIGHT, TOUCH_WIDTH, Watch};

use super::*;
use crate::nav::LoneKeys;

const MS: Duration = Duration::from_millis(1);
const NONE: Buttons = Buttons::empty();
const STILL: Console =
    Console { keys: Read { down: NONE, up: NONE, repeat: NONE, held: NONE }, finger: Finger::Up, stick: 0 };

/// A state where pages 1 and 2 watch.
fn watched() -> Arc<State> {
    let state = State::new(Settings::default());
    for watcher in [1, 2] {
        let ask = Ask { watcher, since: 0, until: Instant::now() };
        assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
    }
    state
}

/// The console pressing `down` and holding `held`.
fn console(down: Buttons, held: Buttons) -> Console {
    Console { keys: Read { down, repeat: down, held: held | down, ..Read::default() }, ..STILL }
}

#[test]
fn a_held_page_key_repeats_as_the_consoles_and_lets_go_after_a_silent_second() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 d DOWN 0", now).unwrap();
    let first = inputs.join(STILL, &state, now, false);
    assert_eq!(
        (first.keys.down, first.keys.repeat, first.source),
        (Buttons::DPAD_DOWN, Buttons::DPAD_DOWN, Source::Page)
    );
    let repeats: Vec<u64> = (1..=800)
        .filter(|at| !inputs.join(STILL, &state, now + MS * *at, false).keys.repeat.is_empty())
        .map(u64::from)
        .collect();
    assert_eq!(repeats, [500, 600, 700, 800]);
    let held = inputs.join(STILL, &state, now + PRESS_SILENCE.saturating_sub(MS), false);
    assert!(held.keys.held.contains(Buttons::DPAD_DOWN) && inputs.holds());
    let silent = inputs.join(STILL, &state, now + PRESS_SILENCE, false);
    assert!(silent.keys.up.contains(Buttons::DPAD_DOWN) && silent.keys.held.is_empty() && !inputs.holds());
}

#[test]
fn a_shoulder_key_arrives_as_the_consoles_own_and_every_page_key_is_a_key_of_its_own() {
    let shoulders = [("L", Buttons::L), ("R", Buttons::R), ("ZL", Buttons::ZL), ("ZR", Buttons::ZR)];
    for (word, buttons) in shoulders {
        let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
        state.press(1, &format!("1 d {word} 0"), now).unwrap();
        let first = inputs.join(STILL, &state, now, false);
        assert_eq!((first.keys.down, first.keys.repeat, first.source), (buttons, buttons, Source::Page), "{word}");
        assert!(first.keys.held.contains(buttons) && inputs.holds(), "{word}: held");
        state.press(1, &format!("2 u {word} 0"), now).unwrap();
        let lifted = inputs.join(STILL, &state, now, false);
        assert!(lifted.keys.up.contains(buttons) && lifted.keys.held.is_empty() && !inputs.holds(), "{word}");
    }
    let all: Vec<Buttons> = PageKey::ALL.into_iter().map(|page| Buttons::from(key(page))).collect();
    assert!(all.iter().all(|buttons| !buttons.is_empty()), "every page key is a console key");
    let joined = all.iter().fold(Buttons::empty(), |sum, buttons| sum | *buttons);
    assert_eq!(all.iter().map(|buttons| buttons.bits().count_ones()).sum::<u32>(), joined.bits().count_ones());
}

#[test]
fn a_tap_or_a_touch_takes_two_passes_and_moves_end_where_the_finger_is() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 d A 0\n2 u A 0\n3 t 10 10 0\n4 t 20 30 0\n5 l 0", now).unwrap();
    let pass = |inputs: &mut Inputs| inputs.join(STILL, &state, now, false);
    let down = pass(&mut inputs);
    assert_eq!((down.keys.down, down.keys.up, down.finger), (Buttons::A, NONE, Finger::Up));
    let up = pass(&mut inputs);
    assert_eq!((up.keys.up, up.finger), (Buttons::A, Finger::At(Point { x: 20, y: 30 })), "the up, then both moves");
    let lifted = pass(&mut inputs);
    assert_eq!((lifted.finger, lifted.source), (Finger::Up, Source::Page));
    assert_eq!(pass(&mut inputs).source, Source::Console, "nothing new");
}

#[test]
fn keys_join_and_the_consoles_own_always_count() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 d A 0", now).unwrap();
    let both = inputs.join(console(Buttons::DPAD_DOWN, NONE), &state, now, false);
    assert_eq!((both.keys.down, both.source), (Buttons::DPAD_DOWN, Source::Console), "the page's waits");
    let page = inputs.join(console(NONE, Buttons::DPAD_DOWN), &state, now, false);
    assert_eq!((page.keys.down, page.keys.held), (Buttons::A, Buttons::A | Buttons::DPAD_DOWN));
    let again = inputs.join(console(Buttons::A, Buttons::DPAD_DOWN), &state, now, false);
    assert!(again.keys.down.contains(Buttons::A), "pressed anew, though the page holds it");
    let released = Console { keys: Read { up: Buttons::A, ..Read::default() }, ..STILL };
    let let_go = inputs.join(released, &state, now, false);
    assert!(let_go.keys.up.contains(Buttons::A) && let_go.keys.held.contains(Buttons::A), "the page still holds it");
    let held = inputs.join(console(NONE, Buttons::A), &state, now + PAGE_REPEAT_DELAY, false);
    assert!(held.keys.repeat.is_empty(), "no page repeats a key the console holds");
    state.press(1, "2 u A 0", now).unwrap();
    let let_go = inputs.join(console(NONE, Buttons::A), &state, now + PAGE_REPEAT_DELAY, false);
    assert!(let_go.keys.up.is_empty() && let_go.keys.held.contains(Buttons::A), "the console still holds it");
}

#[test]
fn page_presses_never_light_the_screens_or_hold_them_on() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 d A 0\n2 t 5 5 0\n3 u A 50\n4 l 50", now).unwrap();
    for at in 0..4 {
        let joined = inputs.join(STILL, &state, now + MS * 50 * at, false);
        assert_eq!(joined.lights(true), Input { wakes: false, opens: false, is_any: false });
    }
    let pressed = inputs.join(console(Buttons::B, NONE), &state, now, false);
    assert_eq!(pressed.lights(true), Input { wakes: true, opens: true, is_any: true });
}

#[test]
fn the_console_finger_wins_and_the_pages_waits_for_its_lift() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 t 5 5 0", now).unwrap();
    assert_eq!(inputs.join(STILL, &state, now, false).finger, Finger::At(Point { x: 5, y: 5 }));
    let here = Finger::At(Point { x: 100, y: 100 });
    let taken = inputs.join(Console { finger: here, ..STILL }, &state, now, false);
    assert_eq!((taken.finger, taken.is_finger_taken), (here, true));
    let kept = inputs.join(Console { finger: here, ..STILL }, &state, now, false);
    assert_eq!((kept.finger, kept.is_finger_taken), (here, false));
    state.press(1, "2 t 6 6 0", now).unwrap();
    assert_eq!(inputs.join(STILL, &state, now, false).finger, Finger::Up, "spent until it lifts");
    state.press(1, "3 l 0\n4 t 7 7 0", now).unwrap();
    inputs.join(STILL, &state, now, false);
    assert_eq!(inputs.join(STILL, &state, now, false).finger, Finger::At(Point { x: 7, y: 7 }));
}

#[test]
fn a_screen_of_the_consoles_own_drops_page_presses_and_what_they_held() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 d A 0\n2 c 0 150 0", now).unwrap();
    inputs.join(STILL, &state, now, false);
    assert!(inputs.holds());
    state.press(1, "3 d B 0", now).unwrap();
    let dropped = inputs.join(STILL, &state, now, true);
    assert!(dropped.keys.held.is_empty() && dropped.source == Source::Console && !inputs.holds());
    assert!(!state.has_presses());
}

#[test]
fn the_circle_pad_passes_its_height_and_directions() {
    let (state, mut inputs, now) = (watched(), Inputs::default(), Instant::now());
    state.press(1, "1 c 0 156 0\n2 c 0 30 0", now).unwrap();
    let tilted = inputs.join(STILL, &state, now, false);
    assert_eq!((tilted.keys.down, tilted.stick), (Buttons::CPAD_UP, 156));
    let back = inputs.join(STILL, &state, now, false);
    assert_eq!((back.keys.up, back.stick), (Buttons::CPAD_UP, 30));
    let console_tilt = inputs.join(Console { stick: -80, ..STILL }, &state, now, false);
    assert_eq!(console_tilt.stick, -80);
}

/// Numbers from a seed, the same each run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn signed(&mut self, reach: i16) -> i16 {
        self.below(2 * reach as u64 + 1) as i16 - reach
    }
}

/// A random batch from `seq` on, and its longest wait.
fn batch(dice: &mut Dice, seq: &mut u32) -> (String, u64) {
    let (mut text, mut ms) = (String::new(), 0);
    for _ in 0..=dice.below(6) {
        *seq += 1;
        ms += dice.below(4) * dice.below(400);
        let key = PageKey::ALL[dice.below(14) as usize].word();
        let kind = match dice.below(6) {
            0 => format!("d {key}"),
            1 => format!("u {key}"),
            2 => format!("t {} {}", dice.below(u64::from(TOUCH_WIDTH)), dice.below(u64::from(TOUCH_HEIGHT))),
            3 => "l".to_string(),
            4 => format!("c {} {}", dice.signed(STICK_REACH), dice.signed(STICK_REACH)),
            _ => "k".to_string(),
        };
        writeln!(text, "{seq} {kind} {ms}").unwrap();
    }
    (text, ms)
}

#[test]
fn any_page_presses_leave_nothing_held_a_second_after_the_last_and_lose_no_console_key() {
    for seed in 1..=300_u64 {
        let (state, mut inputs, start) = (watched(), Inputs::default(), Instant::now());
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (mut seqs, mut sent, mut now, mut last) = ([0, 0], Vec::<(u32, String, u64)>::new(), start, start);
        for _ in 0..=dice.below(10) {
            let page = dice.below(2) as usize;
            let (text, ms) = batch(&mut dice, &mut seqs[page]);
            sent.push((page as u32 + 1, text, ms));
            // Sometimes a batch comes again, or an older one late.
            let at = sent.len() - 1 - dice.below(sent.len() as u64).min(dice.below(2)) as usize;
            let (watcher, text, ms) = &sent[at];
            state.press(*watcher, text, now).ok();
            last = last.max(now + Duration::from_millis(*ms).min(REPLAY_MOST));
            let until = now + MS * u32::try_from(dice.below(1500)).unwrap();
            while now < until {
                let down = [NONE, Buttons::B, Buttons::X][dice.below(3) as usize];
                let held_before = inputs.page.held;
                let joined = inputs.join(console(down, NONE), &state, now, false);
                let kept = joined.keys.down | held_before;
                assert!(kept.contains(down) && joined.keys.held.contains(down), "seed {seed}: console lost");
                assert!(down.is_empty() || joined.source == Source::Console, "seed {seed}");
                now += MS * [17, 50][dice.below(2) as usize];
            }
        }
        while now <= last + PRESS_SILENCE {
            inputs.join(STILL, &state, now, false);
            now += MS * 17;
        }
        let ended = inputs.join(STILL, &state, now, false);
        assert!(!inputs.holds() && ended.keys.held.is_empty() && ended.finger == Finger::Up, "seed {seed}");
    }
}

#[test]
fn a_shot_is_the_consoles_only_while_it_holds_both_keys_itself() {
    let both = Buttons::X | Buttons::Y;
    let shot = |joined: Joined| {
        let Read { mut down, mut repeat, held, .. } = joined.keys;
        LoneKeys::take_shot(ScreenshotKeys::XAndY, &mut down, &mut repeat, (held, joined.own))
    };
    let (state, now) = (watched(), Instant::now());
    let mut inputs = Inputs::default();
    assert_eq!(shot(inputs.join(console(both, NONE), &state, now, false)), Some(Source::Console));
    state.press(1, "1 d X 0", now).unwrap();
    assert_eq!(shot(inputs.join(STILL, &state, now, false)), None, "one key alone");
    // The page still holds X while the console presses.
    assert_eq!(shot(inputs.join(console(Buttons::Y, NONE), &state, now, false)), Some(Source::Page));
    assert_eq!(shot(inputs.join(console(Buttons::Y, Buttons::X), &state, now, false)), Some(Source::Console));
    state.press(1, "2 d Y 0", now).unwrap();
    assert_eq!(shot(inputs.join(STILL, &state, now, false)), Some(Source::Page));
    state.press(1, "3 u Y 0\n4 d Y 0", now).unwrap();
    let held = inputs.join(console(NONE, Buttons::X), &state, now, false);
    assert_eq!(shot(held), None, "Y let go");
    assert_eq!(shot(inputs.join(console(NONE, Buttons::X), &state, now, false)), Some(Source::Page), "Y again");
}
