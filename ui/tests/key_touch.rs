//! A finger kept on a key repeats, holds or taps.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use std::time::{Duration, Instant};

use support::*;
use ui::Language;
use ui::model::*;
use ui::screens::{BOTTOM, Point, Press};

const HOLD_AFTER: Duration = Duration::from_millis(500);
const REPEAT_EVERY: Duration = Duration::from_millis(100);

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn board(screen: &BottomScreen) -> &Keyboard {
    match &screen.body {
        Bottom::Keyboard(board) => board,
        _ => panic!("not the keyboard"),
    }
}

/// A point on the key typing `action`, and its spot.
fn key(screen: &BottomScreen, action: KeyAction) -> (Point, usize) {
    let found = (0..BOTTOM.1).step_by(3).flat_map(|y| (0..BOTTOM.0).step_by(3).map(move |x| (x, y)));
    let hit = found.filter_map(|(x, y)| match touch(screen, x, y) {
        Some(Touch::Row(row)) => Some((at(x, y), row)),
        _ => None,
    });
    let board = board(screen);
    let spots: Vec<_> = board.spots().collect();
    hit.into_iter()
        .find(|(_, row)| board.def(spots[*row]).is_some_and(|def| def.action == action))
        .expect("that key on this page")
}

/// A finger kept at `point`; what each step does.
struct Hand {
    press: Press,
    start: Instant,
    screen: BottomScreen,
}

impl Hand {
    fn new(screen: BottomScreen) -> Hand {
        Hand { press: Press::default(), start: Instant::now(), screen }
    }

    fn down(&mut self, point: Point) -> Option<Touch> {
        let first = self.press.follow(Some(&self.screen), Language::DEFAULT.locale(), Some(point));
        first.or_else(|| self.press.rest(Some(&self.screen), self.start, (HOLD_AFTER, REPEAT_EVERY)))
    }

    /// The finger stays; what rest says after `ms`.
    fn stay(&mut self, point: Point, ms: u64) -> Option<Touch> {
        let now = self.start + Duration::from_millis(ms);
        let followed = self.press.follow(Some(&self.screen), Language::DEFAULT.locale(), Some(point));
        followed.or_else(|| self.press.rest(Some(&self.screen), now, (HOLD_AFTER, REPEAT_EVERY)))
    }

    fn lift(&mut self) -> Option<Touch> {
        self.press.follow(Some(&self.screen), Language::DEFAULT.locale(), None)
    }
}

fn letters() -> BottomScreen {
    sample("editor-letters")
}

#[test]
fn a_tap_that_lifts_before_the_wait_types_once_on_the_lift() {
    let (point, row) = key(&letters(), KeyAction::Backspace);
    let mut hand = Hand::new(letters());
    assert_eq!(hand.down(point), None);
    assert_eq!(hand.stay(point, 300), None);
    assert_eq!(hand.lift(), Some(Touch::Row(row)));
}

#[test]
fn backspace_arrows_and_space_repeat_after_the_wait_and_the_lift_adds_nothing() {
    let moves = sample("editor-move");
    let cases = [
        (letters(), KeyAction::Backspace),
        (letters(), KeyAction::Space),
        (moves.clone(), KeyAction::Move(CaretMove::Left)),
        (moves.clone(), KeyAction::Move(CaretMove::Right)),
        (moves.clone(), KeyAction::Move(CaretMove::Up)),
        (moves, KeyAction::Move(CaretMove::Down)),
    ];
    for (screen, action) in cases {
        let (point, row) = key(&screen, action);
        let mut hand = Hand::new(screen);
        let wait = HOLD_AFTER.as_millis() as u64;
        let every = REPEAT_EVERY.as_millis() as u64;
        assert_eq!(hand.down(point), None, "{action:?}");
        assert_eq!(hand.stay(point, wait - 1), None, "{action:?} waits");
        assert_eq!(hand.stay(point, wait), Some(Touch::Row(row)), "{action:?} first repeat");
        assert_eq!(hand.stay(point, wait + every - 1), None, "{action:?} between repeats");
        assert_eq!(hand.stay(point, wait + every), Some(Touch::Row(row)), "{action:?} again");
        assert_eq!(hand.lift(), None, "{action:?}: the lift after a repeat does nothing");
    }
}

#[test]
fn a_plain_letter_does_not_repeat_and_still_types_on_the_lift() {
    let (point, row) = key(&letters(), KeyAction::Char('a'));
    let mut hand = Hand::new(letters());
    hand.down(point);
    for ms in [500, 600, 1000, 3000] {
        assert_eq!(hand.stay(point, ms), None, "{ms}");
    }
    assert_eq!(hand.lift(), Some(Touch::Row(row)));
}

/// English with `e` offering two others.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn offering() -> BottomScreen {
    let offers = [HeldLetter { letter: 'e', offered: &[KeyAction::Char('é'), KeyAction::Char('è')] }];
    let own: &'static Letters = Box::leak(Box::new(Letters { held: Box::leak(Box::new(offers)), ..*ENGLISH }));
    let mut screen = letters();
    let Bottom::Keyboard(board) = &mut screen.body else { panic!("not the keyboard") };
    board.keyboards = vec![own];
    screen
}

#[test]
fn a_letter_with_offers_holds_once_and_the_lift_types_nothing() {
    let screen = offering();
    let (point, row) = key(&screen, KeyAction::Char('e'));
    let mut hand = Hand::new(screen);
    hand.down(point);
    assert_eq!(hand.stay(point, 499), None);
    assert_eq!(hand.stay(point, 500), Some(Touch::Hold(row)));
    assert_eq!(hand.stay(point, 700), None, "a hold comes once");
    assert_eq!(hand.lift(), None);
}

#[test]
fn a_finger_that_moves_off_the_key_does_not_repeat() {
    let (point, _) = key(&letters(), KeyAction::Backspace);
    let mut hand = Hand::new(letters());
    hand.down(point);
    let off = at(point.x + 30, point.y);
    assert_eq!(hand.stay(off, 700), None);
    assert_eq!(hand.stay(off, 900), None);
    assert_eq!(hand.lift(), None);
}

#[test]
fn the_key_under_the_finger_is_named_until_it_lifts_and_only_on_the_keyboard() {
    let screen = letters();
    let (point, row) = key(&screen, KeyAction::Char('a'));
    let mut press = Press::default();
    assert_eq!(press.spot(Some(&screen)), None);
    press.follow(Some(&screen), Language::DEFAULT.locale(), Some(point));
    assert_eq!(press.spot(Some(&screen)), Some(row));
    assert_eq!(press.spot(Some(&sample("settings"))), None, "other screens light nothing this way");
    press.follow(Some(&screen), Language::DEFAULT.locale(), None);
    assert_eq!(press.spot(Some(&screen)), None);
}

#[test]
fn a_new_touch_after_a_repeat_taps_afresh() {
    let (point, row) = key(&letters(), KeyAction::Backspace);
    let mut hand = Hand::new(letters());
    hand.down(point);
    hand.stay(point, 500);
    hand.lift();
    assert_eq!(hand.down(point), None);
    assert_eq!(hand.lift(), Some(Touch::Row(row)), "the next short tap types");
}
