//! A press that began before a prompt answers nothing.

use std::time::{Duration, Instant};

use ui::model::{BottomScreen, Key, Tab, Touch};
use ui::screens::{Point, Press, hit};

use super::on;
use crate::buttons::Buttons;
use crate::language;
use crate::nav::{Ask, Keys, LoneKeys};
use crate::period::CONFIRM_GUARD;
use crate::tests::Bench;

const NONE: Buttons = Buttons::empty();

/// A person's hands, read as the main loop does.
#[derive(Default)]
pub struct Hands {
    lone: LoneKeys,
    press: Press,
    shown: Option<BottomScreen>,
}

impl Hands {
    /// One frame of buttons and finger, then what they change.
    fn frame(&mut self, bench: &mut Bench, (down, held, up): (Buttons, Buttons, Buttons), finger: Option<Point>) {
        bench.nav.drop_presses(&mut self.lone, &mut self.press);
        let (mut pressed, mut repeat) = (down, down);
        let filtered = self.lone.filter(&mut pressed, &mut repeat, (held, held), up, Instant::now());
        let touch = self.press.follow(self.shown.as_ref(), language::locale(), finger);
        bench.keys(&Keys::new(pressed, repeat, filtered.pad_edge, (held, 0), touch));
        self.shown = Some(bench.screens().1);
    }

    pub fn hold(&mut self, bench: &mut Bench, key: Key) {
        self.frame(bench, (key.into(), key.into(), NONE), None);
    }

    pub fn lift(&mut self, bench: &mut Bench, key: Key) {
        self.frame(bench, (NONE, NONE, key.into()), None);
    }

    pub fn touch(&mut self, bench: &mut Bench, at: Option<Point>) {
        self.frame(bench, (NONE, NONE, NONE), at);
    }
}

/// Where `screen` has the button `key`.
pub fn spot(screen: &BottomScreen, key: Key) -> Vec<(i32, i32)> {
    let at = (0..240).flat_map(|y| (0..320).map(move |x| (x, y)));
    at.filter(|(x, y)| hit(screen, language::locale(), *x, *y) == Some(Touch::Key(key))).collect()
}

/// Longer than a prompt's own wait.
pub fn wait_out_the_guard() {
    std::thread::sleep(CONFIRM_GUARD + Duration::from_millis(50));
}

#[test]
fn a_button_down_before_a_prompt_answers_nothing_and_a_new_press_does() {
    let (mut bench, mut hands) = (on("presses-button", Tab::Home), Hands::default());
    hands.hold(&mut bench, Key::Y);
    bench.nav.open(Ask::CancelAll);
    wait_out_the_guard();
    hands.lift(&mut bench, Key::Y);
    assert!(bench.nav.ask.is_some());
    hands.hold(&mut bench, Key::Y);
    hands.lift(&mut bench, Key::Y);
    assert!(bench.nav.ask.is_none());
}

#[test]
fn a_finger_down_before_a_prompt_answers_nothing_and_a_new_touch_does() {
    let (mut bench, mut hands) = (on("presses-finger", Tab::Files), Hands::default());
    bench.nav.open(Ask::CancelAll);
    let after = spot(&bench.screens().1, Key::Y);
    bench.nav.ask = None;
    hands.touch(&mut bench, None);
    let before = spot(&bench.screens().1, Key::Y);
    let (x, y) = before.into_iter().find(|at| after.contains(at)).expect("a spot that acts as Y on both");
    hands.touch(&mut bench, Some(Point { x, y }));
    bench.nav.open(Ask::CancelAll);
    wait_out_the_guard();
    hands.touch(&mut bench, Some(Point { x, y }));
    hands.touch(&mut bench, None);
    assert!(bench.nav.ask.is_some());
    hands.touch(&mut bench, Some(Point { x, y }));
    hands.touch(&mut bench, None);
    assert!(bench.nav.ask.is_none());
}
