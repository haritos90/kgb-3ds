mod rollover;

use std::time::{Duration, Instant};

use server::config::ScreenshotKeys;
use ui::model::{Key, Touch};

use super::{Keys, LoneKeys};
use crate::buttons::Buttons;
use crate::period::PRESS_LIMIT;
use crate::remote::Source;

const NONE: Buttons = Buttons::empty();
const XY: ScreenshotKeys = ScreenshotKeys::XAndY;

/// What a frame did, as the loop reads it.
#[derive(Debug, PartialEq)]
struct Seen {
    /// Keys that act this frame.
    acts: Buttons,
    is_shot: bool,
    /// What lights after the frame.
    lit: Option<Key>,
}

/// The loop's filter and its frame clock.
struct Lone {
    keys: LoneKeys,
    start: Instant,
    now: Instant,
}

impl Lone {
    fn new() -> Lone {
        let start = Instant::now();
        Lone { keys: LoneKeys::default(), start, now: start }
    }

    /// The clock at `millis` since the first frame.
    fn at(&mut self, millis: u64) -> &mut Lone {
        self.now = self.start + Duration::from_millis(millis);
        self
    }

    /// A frame as the loop reads it: shot, then filter.
    fn seen(&mut self, keys: ScreenshotKeys, (down, held, up): (Buttons, Buttons, Buttons)) -> Seen {
        let (mut down, mut repeat) = (down, down);
        let is_shot = LoneKeys::take_shot(keys, &mut down, &mut repeat, (held, held)).is_some();
        self.keys.filter(&mut down, &mut repeat, (held, held), up, self.now);
        Seen { acts: down, is_shot, lit: self.keys.held(held) }
    }

    /// What one frame hands on: (pressed, repeating).
    fn frame(&mut self, (down, repeat): (Buttons, Buttons), held: Buttons, up: Buttons) -> (Buttons, Buttons) {
        let (mut down, mut repeat) = (down, repeat);
        self.keys.filter(&mut down, &mut repeat, (held, held), up, self.now);
        (down, repeat)
    }

    /// A frame's filter alone: what acts, and a chord.
    fn chord(&mut self, (down, held, up): (Buttons, Buttons, Buttons)) -> (Buttons, bool) {
        let (mut down, mut repeat) = (down, down);
        let filtered = self.keys.filter(&mut down, &mut repeat, (held, held), up, self.now);
        (down, filtered.is_chord)
    }

    /// One frame filtered into `Keys`, plus its D-pad edges.
    fn keys(&mut self, (down, repeat): (Buttons, Buttons), held: Buttons, up: Buttons) -> (Buttons, Keys) {
        let (mut down, mut repeat) = (down, repeat);
        let filtered = self.keys.filter(&mut down, &mut repeat, (held, held), up, self.now);
        let keys = Keys::new(down, repeat, filtered.pad_edge, (held, 0), None).with_chord(filtered.is_chord);
        (filtered.pad_edge, keys)
    }

    /// A frame with its own repeats: what acts, what lights.
    fn lit(&mut self, pressed: (Buttons, Buttons), held: Buttons, up: Buttons) -> (Buttons, Option<Key>) {
        let (acts, _) = self.frame(pressed, held, up);
        (acts, self.keys.held(held))
    }
}

#[test]
fn a_button_acts_on_its_lone_release() {
    let mut lone = Lone::new();
    assert_eq!(lone.frame((Buttons::A, NONE), Buttons::A, NONE), (NONE, NONE), "nothing on the press");
    assert_eq!(lone.frame((NONE, NONE), Buttons::A, NONE), (NONE, NONE));
    assert_eq!(lone.frame((NONE, NONE), NONE, Buttons::A).0, Buttons::A);
}

#[test]
fn a_button_held_with_another_acts_on_neither() {
    let mut lone = Lone::new();
    lone.frame((Buttons::L, NONE), Buttons::L, NONE);
    lone.frame((Buttons::R, NONE), Buttons::L | Buttons::R, NONE);
    assert_eq!(lone.frame((NONE, NONE), Buttons::R, Buttons::L).0, NONE);
    assert_eq!(lone.frame((NONE, NONE), NONE, Buttons::R).0, NONE);
}

#[test]
fn a_shoulder_lights_while_alone_and_turns_on_its_release() {
    let mut lone = Lone::new();
    assert_eq!(lone.seen(XY, (Buttons::R, Buttons::R, NONE)), Seen { acts: NONE, is_shot: false, lit: Some(Key::R) });
    assert_eq!(lone.seen(XY, (NONE, NONE, Buttons::R)).acts, Buttons::R);
    // With company it goes dark and turns nothing.
    let mut lone = Lone::new();
    lone.seen(XY, (Buttons::L, Buttons::L, NONE));
    assert_eq!(lone.seen(XY, (Buttons::A, Buttons::L | Buttons::A, NONE)).lit, None);
    assert_eq!(lone.seen(XY, (NONE, NONE, Buttons::L | Buttons::A)).acts, NONE);
}

#[test]
fn a_dpad_tap_steps_once_and_a_hold_repeats() {
    let mut lone = Lone::new();
    let down = Buttons::DPAD_DOWN;
    assert_eq!(lone.frame((down, down), down, NONE), (NONE, NONE), "a tap waits for its release");
    assert_eq!(lone.frame((NONE, NONE), NONE, down), (down, down));
    lone.frame((down, down), down, NONE);
    // Held past the delay: repeats step, the release does not.
    assert_eq!(lone.frame((NONE, down), down, NONE), (down, down));
    assert_eq!(lone.frame((NONE, NONE), NONE, down), (NONE, NONE));
}

#[test]
fn the_dpad_keeps_its_repeat_past_the_press_limit() {
    let (mut lone, down) = (Lone::new(), Buttons::DPAD_DOWN);
    assert_eq!(lone.frame((down, down), down, NONE), (NONE, NONE));
    for millis in [500, 1000, 1500, 3000] {
        assert_eq!(lone.at(millis).frame((NONE, down), down, NONE), (down, down), "{millis} ms");
    }
    assert_eq!(lone.at(3100).frame((NONE, NONE), NONE, down), (NONE, NONE));
    // A tap after a long pause still steps once.
    lone.at(5000).frame((down, down), down, NONE);
    assert_eq!(lone.at(5100).frame((NONE, NONE), NONE, down), (down, down));
}

#[test]
fn zl_and_zr_held_together_take_one_screenshot_when_chosen() {
    let (keys, both) = (ScreenshotKeys::ZlAndZr, Buttons::ZL | Buttons::ZR);
    let (mut down, mut repeat) = (Buttons::ZR, Buttons::ZR);
    let shot = LoneKeys::take_shot(keys, &mut down, &mut repeat, (both, both));
    assert_eq!(shot, Some(Source::Console));
    assert!(down.is_empty() && repeat.is_empty(), "neither key acts alone");
    let (mut down, mut repeat) = (NONE, NONE);
    assert_eq!(LoneKeys::take_shot(keys, &mut down, &mut repeat, (both, both)), None, "still held: no second");
    // Chosen apart, X and Y are keys again.
    let mut lone = Lone::new();
    let xy = Buttons::X | Buttons::Y;
    assert!(!lone.seen(keys, (Buttons::X, Buttons::X, NONE)).is_shot);
    assert!(!lone.seen(keys, (Buttons::Y, xy, NONE)).is_shot);
}

#[test]
fn x_and_y_take_a_screenshot_and_neither_acts() {
    let (mut lone, xy) = (Lone::new(), Buttons::X | Buttons::Y);
    let frames = [(Buttons::X, Buttons::X, NONE), (Buttons::Y, xy, NONE), (NONE, Buttons::Y, Buttons::X)];
    let frames: Vec<Seen> =
        frames.into_iter().chain([(NONE, NONE, Buttons::Y)]).map(|frame| lone.seen(XY, frame)).collect();
    assert_eq!(frames.iter().map(|frame| frame.is_shot).collect::<Vec<_>>(), [false, true, false, false]);
    assert!(frames.iter().all(|frame| frame.acts.is_empty()), "{frames:?}");
    // X lights until Y joins; then nothing does.
    assert_eq!(frames.iter().map(|frame| frame.lit).collect::<Vec<_>>(), [Some(Key::X), None, None, None]);
    // Pressed at once, the pair shoots too.
    assert!(Lone::new().seen(XY, (xy, xy, NONE)).is_shot);
    // ZL and ZR then act on nothing at all.
    let shoulders = Lone::new().seen(XY, (Buttons::ZL | Buttons::ZR, Buttons::ZL | Buttons::ZR, NONE));
    assert_eq!(shoulders, Seen { acts: NONE, is_shot: false, lit: None });
}

#[test]
fn the_screenshot_pair_shoots_after_the_press_limit() {
    let (mut lone, xy) = (Lone::new(), Buttons::X | Buttons::Y);
    lone.seen(XY, (Buttons::X, Buttons::X, NONE));
    assert_eq!(lone.at(1100).seen(XY, (NONE, Buttons::X, NONE)).lit, None, "X went dark");
    assert_eq!(lone.at(1200).seen(XY, (Buttons::Y, xy, NONE)), Seen { acts: NONE, is_shot: true, lit: None });
    assert_eq!(lone.at(2500).seen(XY, (NONE, NONE, xy)).acts, NONE);
    // Held together long, the pair shoots once and nothing acts.
    let mut lone = Lone::new();
    assert!(lone.seen(XY, (xy, xy, NONE)).is_shot);
    assert_eq!(lone.at(2000).seen(XY, (NONE, xy, NONE)), Seen { acts: NONE, is_shot: false, lit: None });
    assert_eq!(lone.at(2100).seen(XY, (NONE, NONE, xy)).acts, NONE);
}

/// Each watched key with its console bit.
fn watched() -> impl Iterator<Item = (Key, Buttons)> {
    LoneKeys::WATCHED.into_iter().map(|key| (key, Buttons::from(key)))
}

#[test]
fn a_release_within_the_press_limit_acts() {
    for (key, bit) in watched() {
        let mut lone = Lone::new();
        assert_eq!(lone.seen(XY, (bit, bit, NONE)), Seen { acts: NONE, is_shot: false, lit: Some(key) });
        assert_eq!(lone.at(500).seen(XY, (NONE, bit, NONE)).lit, Some(key), "{key:?}");
        assert_eq!(lone.at(900).seen(XY, (NONE, NONE, bit)), Seen { acts: bit, is_shot: false, lit: None });
        assert_eq!(lone.at(950).seen(XY, (NONE, NONE, NONE)).lit, None);
    }
}

#[test]
fn a_hold_past_the_press_limit_goes_dark_and_acts_on_nothing() {
    let limit = u64::try_from(PRESS_LIMIT.as_millis()).unwrap();
    for (key, bit) in watched() {
        let mut lone = Lone::new();
        lone.seen(XY, (bit, bit, NONE));
        assert_eq!(lone.at(limit - 1).seen(XY, (NONE, bit, NONE)).lit, Some(key), "{key:?}: lit just before");
        assert_eq!(lone.at(limit).seen(XY, (NONE, bit, NONE)).lit, None, "{key:?}: dark at the limit");
        assert_eq!(lone.at(1100).seen(XY, (NONE, NONE, bit)).acts, NONE, "{key:?}: the release does nothing");
        // The next short press acts again.
        lone.at(1200).seen(XY, (bit, bit, NONE));
        assert_eq!(lone.at(1300).seen(XY, (NONE, NONE, bit)).acts, bit, "{key:?}");
    }
    // Unseen between press and release, the hold still cancels.
    let mut lone = Lone::new();
    lone.seen(XY, (Buttons::A, Buttons::A, NONE));
    assert_eq!(lone.at(1100).seen(XY, (NONE, NONE, Buttons::A)).acts, NONE);
}

#[test]
fn a_spoiled_press_goes_dark_and_acts_on_nothing() {
    let mut lone = Lone::new();
    assert_eq!(lone.seen(XY, (Buttons::B, Buttons::B, NONE)).lit, Some(Key::B));
    let both = Buttons::B | Buttons::A;
    assert_eq!(lone.seen(XY, (Buttons::A, both, NONE)).lit, None, "another key joined");
    assert_eq!(lone.seen(XY, (NONE, Buttons::B, Buttons::A)).lit, None, "nor once it left");
    assert_eq!(lone.seen(XY, (NONE, NONE, Buttons::B)).acts, NONE);
    // A touch, ZL or ZR spoil a press too.
    for company in [Buttons::TOUCH, Buttons::ZL] {
        let mut lone = Lone::new();
        lone.seen(XY, (Buttons::R, Buttons::R, NONE));
        assert_eq!(lone.seen(XY, (company, Buttons::R | company, NONE)).lit, None, "{company:?}");
    }
    // A key the console no longer holds lights nothing.
    let mut lone = Lone::new();
    lone.seen(XY, (Buttons::L, Buttons::L, NONE));
    assert_eq!(lone.keys.held(NONE), None);
}

/// Each D-pad direction with its console bit.
fn pad() -> impl Iterator<Item = (Key, Buttons)> {
    LoneKeys::PAD.into_iter().map(|key| (key, Buttons::from(key)))
}

#[test]
fn a_dpad_direction_lights_while_held_and_repeating() {
    for (key, bit) in pad() {
        let mut lone = Lone::new();
        assert_eq!(lone.lit((bit, bit), bit, NONE), (NONE, Some(key)), "{key:?}: lit on the press");
        assert_eq!(lone.at(300).lit((NONE, NONE), bit, NONE), (NONE, Some(key)));
        // Repeats step and keep it lit past the press limit.
        for millis in [500, 600, 1000, 1500, 3000] {
            assert_eq!(lone.at(millis).lit((NONE, bit), bit, NONE), (bit, Some(key)), "{key:?} at {millis} ms");
            assert_eq!(lone.at(millis + 50).lit((NONE, NONE), bit, NONE), (NONE, Some(key)));
        }
        assert_eq!(lone.keys.held(NONE), None, "{key:?}: not held, not lit");
        assert_eq!(lone.at(3100).lit((NONE, NONE), NONE, bit), (NONE, None), "{key:?}: dark on release");
        // A tap lights until its release steps.
        assert_eq!(lone.at(4000).lit((bit, bit), bit, NONE), (NONE, Some(key)));
        assert_eq!(lone.at(4100).lit((NONE, NONE), NONE, bit), (bit, None), "{key:?}");
    }
}

#[test]
fn a_spoiled_dpad_press_goes_dark_and_steps_nothing() {
    let up = Buttons::DPAD_UP;
    let spoilers = [Buttons::B, Buttons::L, Buttons::R, Buttons::START, Buttons::TOUCH, Buttons::ZL, Buttons::ZR];
    for company in spoilers {
        let mut lone = Lone::new();
        assert_eq!(lone.lit((up, up), up, NONE), (NONE, Some(Key::Up)));
        let (acts, lit) = lone.lit((company, company), up | company, NONE);
        assert!(!acts.contains(up) && lit != Some(Key::Up), "{company:?} joined: {acts:?} {lit:?}");
        assert_eq!(lone.lit((NONE, NONE), up, company).1, None, "{company:?}: nor once it left");
        assert_eq!(lone.at(600).lit((NONE, up), up, NONE), (NONE, None), "{company:?}: repeats step nothing");
        assert_eq!(lone.at(700).lit((NONE, NONE), NONE, up), (NONE, None));
    }
    // Pressed with company, it never lights or steps.
    for company in [Buttons::A, Buttons::B, Buttons::ZL] {
        let mut lone = Lone::new();
        lone.lit((company, NONE), company, NONE);
        let (acts, lit) = lone.lit((up, up), up | company, NONE);
        assert!(acts.is_empty() && lit != Some(Key::Up), "{company:?} already held: {acts:?} {lit:?}");
        assert_eq!(lone.lit((NONE, NONE), company, up).0, NONE, "{company:?}: release steps nothing");
    }
}

#[test]
fn the_circle_pad_lights_nothing() {
    for bit in [Buttons::CPAD_UP, Buttons::CPAD_DOWN, Buttons::CPAD_LEFT, Buttons::CPAD_RIGHT] {
        let mut lone = Lone::new();
        let frames = [((bit, bit), bit, NONE), ((NONE, NONE), bit, NONE), ((NONE, bit), bit, NONE)];
        for (millis, (pressed, held, up)) in [0, 300, 600].into_iter().zip(frames) {
            assert_eq!(lone.at(millis).lit(pressed, held, up).1, None, "{bit:?} at {millis} ms");
        }
        assert_eq!(lone.at(700).lit((NONE, NONE), NONE, bit).1, None);
    }
}

#[test]
fn a_dpad_held_through_a_wake_lights_once_it_repeats() {
    let (mut lone, down) = (Lone::new(), Buttons::DPAD_DOWN);
    lone.lit((down, down), down, NONE);
    lone.keys.forget();
    assert_eq!(lone.at(100).lit((NONE, NONE), down, NONE), (NONE, None), "its release would step nothing");
    assert_eq!(lone.at(500).lit((NONE, down), down, NONE), (down, Some(Key::Down)));
    assert_eq!(lone.at(600).lit((NONE, NONE), NONE, down), (NONE, None));
}

const L_KEY: Buttons = Buttons::L;
const R_KEY: Buttons = Buttons::R;

#[test]
fn l_and_r_chord_as_the_second_goes_down_in_any_order_and_neither_acts() {
    for (first, second) in [(L_KEY, R_KEY), (R_KEY, L_KEY)] {
        let (mut lone, both) = (Lone::new(), L_KEY | R_KEY);
        assert_eq!(lone.at(0).chord((first, first, NONE)), (NONE, false), "{first:?} alone is no chord yet");
        assert_eq!(lone.at(30).chord((second, both, NONE)), (NONE, true), "{second:?} closes it");
        assert_eq!(lone.keys.held(both), None, "nothing stays lit");
        for (millis, frame) in [(60, (NONE, both, NONE)), (90, (NONE, second, first)), (120, (NONE, NONE, second))] {
            assert_eq!(lone.at(millis).chord(frame), (NONE, false), "{millis} ms: no second chord, no key acts");
        }
    }
}

#[test]
fn l_and_r_down_in_one_frame_chord_at_once() {
    let (mut lone, both) = (Lone::new(), L_KEY | R_KEY);
    assert_eq!(lone.chord((both, both, NONE)), (NONE, true));
    assert_eq!(lone.keys.held(both), None);
    assert_eq!(lone.at(50).chord((NONE, NONE, both)), (NONE, false), "letting go acts on nothing");
}

#[test]
fn a_chord_needs_the_first_shoulder_to_be_a_live_lone_press() {
    let both = L_KEY | R_KEY;
    // Held past the limit, it no longer chords.
    let mut lone = Lone::new();
    lone.chord((L_KEY, L_KEY, NONE));
    assert_eq!(lone.at(1000).chord((R_KEY, both, NONE)), (NONE, false));
    // A key that joined first spoiled it.
    let mut lone = Lone::new();
    lone.chord((L_KEY, L_KEY, NONE));
    lone.at(10).chord((Buttons::A, L_KEY | Buttons::A, NONE));
    assert_eq!(lone.at(20).chord((R_KEY, both | Buttons::A, NONE)), (NONE, false));
    // A press that only woke the screens was forgotten.
    let mut lone = Lone::new();
    lone.chord((L_KEY, L_KEY, NONE));
    lone.keys.forget();
    assert_eq!(lone.at(20).chord((R_KEY, both, NONE)), (NONE, false));
}

#[test]
fn a_chord_needs_nothing_else_held() {
    let both = L_KEY | R_KEY;
    let others = [Buttons::A, Buttons::B, Buttons::X, Buttons::Y, Buttons::START, Buttons::SELECT];
    for company in others.into_iter().chain([Buttons::TOUCH, Buttons::ZL, Buttons::ZR]) {
        let apart = [(company, company, NONE), (L_KEY, L_KEY | company, NONE), (R_KEY, both | company, NONE)];
        let mut lone = Lone::new();
        let seen: Vec<bool> = apart.into_iter().map(|frame| lone.chord(frame).1).collect();
        assert_eq!(seen, [false; 3], "{company:?} held first");
        let mut lone = Lone::new();
        lone.chord((company, company, NONE));
        assert!(!lone.chord((both, both | company, NONE)).1, "{company:?}: both at once");
        // A key joining later changes nothing; nothing acts.
        let mut lone = Lone::new();
        assert!(lone.chord((both, both, NONE)).1);
        assert!(!lone.chord((company, both | company, NONE)).1, "{company:?}: later company");
        assert_eq!(lone.chord((NONE, NONE, both | company)).0, NONE);
    }
    // The screenshot pairs count too.
    for pair in [Buttons::X | Buttons::Y, Buttons::ZL | Buttons::ZR] {
        let mut lone = Lone::new();
        lone.chord((pair, pair, NONE));
        assert!(!lone.chord((both, both | pair, NONE)).1, "{pair:?}");
    }
}

#[test]
fn the_pads_do_not_stop_a_chord() {
    for pad in [Buttons::DPAD_DOWN, Buttons::CPAD_LEFT] {
        let mut lone = Lone::new();
        lone.chord((pad, pad, NONE));
        lone.chord((L_KEY, L_KEY | pad, NONE));
        assert!(lone.chord((R_KEY, L_KEY | R_KEY | pad, NONE)).1, "{pad:?}");
    }
}

#[test]
fn a_chord_comes_once_per_hold() {
    let both = L_KEY | R_KEY;
    let mut lone = Lone::new();
    assert!(!lone.chord((L_KEY, L_KEY, NONE)).1);
    assert!(lone.at(20).chord((R_KEY, both, NONE)).1);
    // One goes down again beside the other: no second chord.
    lone.at(40).chord((NONE, L_KEY, R_KEY));
    assert!(!lone.at(60).chord((R_KEY, both, NONE)).1);
    lone.at(80).chord((NONE, NONE, both));
    // Both up, a new hold chords again.
    lone.at(100).chord((R_KEY, R_KEY, NONE));
    assert!(lone.at(120).chord((L_KEY, both, NONE)).1);
}

#[test]
fn a_lone_shoulder_acts_on_the_frame_it_lets_go_with_no_chord_and_no_wait() {
    for bit in [L_KEY, R_KEY] {
        let mut lone = Lone::new();
        assert_eq!(lone.at(0).chord((bit, bit, NONE)), (NONE, false), "the press waits for its release only");
        assert_eq!(lone.at(100).chord((NONE, bit, NONE)), (NONE, false));
        assert_eq!(lone.at(200).chord((NONE, NONE, bit)), (bit, false), "it acts as it lets go");
        // Held nearly to the limit, it still acts.
        assert_eq!(lone.at(300).chord((bit, bit, NONE)), (NONE, false));
        assert_eq!(lone.at(900).chord((NONE, NONE, bit)), (bit, false));
    }
}

#[test]
fn dpad_edge_fires_once_on_tap_long_hold_and_rollover() {
    for (dir, step) in [(Buttons::DPAD_UP, -1), (Buttons::DPAD_DOWN, 1)] {
        // Short tap fires one edge on release.
        let mut lone = Lone::new();
        let (edge, keys) = lone.keys((dir, dir), dir, NONE);
        assert_eq!((edge, keys.up_down_edge), (NONE, 0));
        let (edge, keys) = lone.at(100).keys((NONE, NONE), NONE, dir);
        assert_eq!((edge, keys.up_down_edge), (dir, step));

        // Long hold fires one edge on the first repeat only.
        let mut lone = Lone::new();
        assert_eq!(lone.keys((dir, dir), dir, NONE).0, NONE);
        assert_eq!(lone.at(300).keys((NONE, NONE), dir, NONE).0, NONE);
        let (edge, keys) = lone.at(500).keys((NONE, dir), dir, NONE);
        assert_eq!((edge, keys.up_down_edge, keys.up_down), (dir, step, step));
        for millis in [600, 700, 1000] {
            let (edge, keys) = lone.at(millis).keys((NONE, dir), dir, NONE);
            assert_eq!((edge, keys.up_down_edge, keys.up_down), (NONE, 0, step), "{millis} ms");
        }
        let (edge, keys) = lone.at(1100).keys((NONE, NONE), NONE, dir);
        assert_eq!((edge, keys.up_down_edge), (NONE, 0));

        // Rollover into an acting button fires one edge on flush.
        let mut lone = Lone::new();
        assert_eq!(lone.keys((dir, dir), dir, NONE).0, NONE);
        let (edge, keys) = lone.at(80).keys((Buttons::A, NONE), dir | Buttons::A, NONE);
        assert_eq!((edge, keys.up_down_edge), (dir, step));
        assert_eq!(lone.at(120).keys((NONE, NONE), dir, Buttons::A).1.up_down_edge, 0);
        assert_eq!(lone.at(600).keys((NONE, dir), dir, NONE).1.up_down_edge, 0);
        assert_eq!(lone.at(700).keys((NONE, NONE), NONE, dir).1.up_down_edge, 0);

        // Same-frame rollover also fires one edge.
        let mut lone = Lone::new();
        let (edge, keys) = lone.keys((dir | Buttons::A, dir), dir | Buttons::A, NONE);
        assert_eq!((edge, keys.up_down_edge), (dir, step));
        assert_eq!(lone.at(50).keys((NONE, NONE), NONE, dir | Buttons::A).1.up_down_edge, 0);
    }
    // Touch direction buttons still produce an edge.
    let touch_down = Keys::new(NONE, NONE, NONE, (NONE, 0), Some(Touch::Key(Key::Down)));
    assert_eq!(touch_down.up_down_edge, 1);
    let touch_up = Keys::new(NONE, NONE, NONE, (NONE, 0), Some(Touch::Key(Key::Up)));
    assert_eq!(touch_up.up_down_edge, -1);
}

#[test]
fn keys_only_rejects_volume_and_seek_touches() {
    let volume = Keys::new(NONE, NONE, NONE, (NONE, 0), Some(Touch::Volume(50)));
    assert_eq!(volume.volume, Some(50));
    assert!(!volume.only(&[Key::A]));
    let seek = Keys::new(NONE, NONE, NONE, (NONE, 0), Some(Touch::Seek(500)));
    assert!(!seek.only(&[Key::A]));
    let key_a = Keys::new(Buttons::A, NONE, NONE, (NONE, 0), None);
    assert!(key_a.only(&[Key::A]));
}
