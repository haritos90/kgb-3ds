//! The start questions: answers by touch, back, sizes.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Language;
use ui::model::{Bottom, Key, Tab, Top, Touch};
use ui::screens::{Point, Press};

/// A row the last answer of every question covers.
const ANSWERS_Y: i32 = 208;
/// A row the agreeing answer covers on the updates question.
const KEEP_Y: i32 = 186;
/// The sixth size, while the sizes are open.
const SIXTH_SIZE_Y: i32 = 180;
/// The touch screen's content edges and the answers' foot.
const LEFT: i32 = 8;
const RIGHT: i32 = 311;
const FOOT: i32 = 231;
/// Every answer's button; a hint under one lifts those above.
const ROW_HIGH: usize = 28;
const HINT_ROOM: i32 = 19;

/// What a sweep down the middle lands on, without repeats.
fn sweep_down(bottom_screen: &ui::model::BottomScreen) -> Vec<Touch> {
    let mut found: Vec<Touch> = (0..240).filter_map(|y| touch(bottom_screen, 160, y)).collect();
    found.dedup();
    found
}

/// What a finger down at `(x, y)`, then up, does.
fn tap(name: &str, x: i32, y: i32) -> Vec<Touch> {
    let (bottom_screen, mut press) = (sample(name), Press::default());
    let frames = [Some(Point { x, y }), None];
    frames
        .into_iter()
        .filter_map(|frame| press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), frame))
        .collect()
}

#[test]
fn each_answer_row_answers_with_its_key() {
    let (y, x, touch_a, touch_b) = (Touch::Key(Key::Y), Touch::Key(Key::X), Touch::Key(Key::A), Touch::Key(Key::B));
    // One answer per value, in the Settings list's order.
    assert_eq!(sweep_down(&sample("setup-updates")), [touch_b, y, x]);
    assert_eq!(sweep_down(&sample("setup-lid")), [y, x]);
    assert_eq!(sweep_down(&sample("setup-undo")), [y, x, touch_a]);
    assert_eq!(tap("setup-updates", 30, ANSWERS_Y), [x]);
    assert_eq!(tap("setup-undo", 300, ANSWERS_Y), [touch_a]);
}

#[test]
fn answers_fill_the_width_and_stack_to_the_foot() {
    for name in ["setup-updates", "setup-undo", "setup-lid"] {
        let bottom_screen = sample(name);
        let xs: Vec<i32> = (0..320).filter(|x| touch(&bottom_screen, *x, ANSWERS_Y).is_some()).collect();
        assert_eq!((xs[0], xs[xs.len() - 1]), (LEFT, RIGHT), "{name}");
        let ys: Vec<i32> = (0..240)
            .filter(|y| touch(&bottom_screen, 160, *y).is_some_and(|touch| touch != Touch::Key(Key::B)))
            .collect();
        // The lid's last answer has its hint under it.
        let foot = if name == "setup-lid" { FOOT - HINT_ROOM } else { FOOT };
        assert_eq!(ys[ys.len() - 1], foot, "{name}");
    }
    let high =
        |name: &str, key: Key| (0..240).filter(|y| touch(&sample(name), 160, *y) == Some(Touch::Key(key))).count();
    assert_eq!([high("setup-updates", Key::Y), high("setup-updates", Key::X)], [ROW_HIGH; 2]);
    assert_eq!([high("setup-lid", Key::Y), high("setup-lid", Key::X)], [ROW_HIGH; 2]);
}

#[test]
fn back_answers_only_after_the_first_question() {
    assert_eq!(touch(&sample("setup-updates"), 20, 14), None);
    assert_eq!(touch(&sample("setup-undo"), 20, 14), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&sample("setup-lid"), 20, 14), Some(Touch::Key(Key::B)));
}

#[test]
fn the_card_answers_nothing() {
    for name in ["setup-updates", "setup-undo", "setup-lid"] {
        let bottom_screen = sample(name);
        assert_eq!(sweep(&bottom_screen, 60), [], "{name}");
        assert_eq!(sweep(&bottom_screen, 90), [], "{name}");
        assert!(matches!(bottom_screen.body, Bottom::Setup(_)) && bottom_screen.tab == Tab::Home);
    }
}

#[test]
fn the_open_sizes_take_every_tap() {
    let bottom_screen = sample("setup-undo-sizes");
    assert_eq!(touch(&bottom_screen, 160, 60), Some(Touch::Row(0)));
    assert_eq!(touch(&bottom_screen, 160, 104), Some(Touch::Row(2)));
    assert_eq!(touch(&bottom_screen, 160, SIXTH_SIZE_Y), Some(Touch::Row(5)));
    assert_eq!(touch(&bottom_screen, 160, 228), None);
    assert!(sweep(&bottom_screen, 32).contains(&Touch::Key(Key::B)));
    assert!(
        !sweep(&bottom_screen, ANSWERS_Y).iter().any(|touch| matches!(touch, Touch::Key(Key::Y | Key::X | Key::A)))
    );
}

#[test]
fn every_question_names_its_step_and_keys() {
    let tops = samples::tops();
    let questions = tops.iter().filter(|(_, top_screen)| matches!(top_screen.body, Top::Setup(_)));
    for (name, top_screen) in questions {
        let Top::Setup(question) = &top_screen.body else { panic!() };
        assert!(question.step.contains(" of ") && !question.lines.is_empty(), "{name}");
        assert!(!top_screen.has_tabs, "{name}");
        // An answer's key is on its button or above.
        let hinted = top_screen.hints.iter().flat_map(|hint| hint.keys.iter().copied());
        let pressed = |touch| if let Touch::Key(key) = touch { Some(key) } else { None };
        let keys: Vec<Key> = hinted.chain(sweep_down(&sample(name)).into_iter().filter_map(pressed)).collect();
        assert!(keys.contains(&Key::A) || keys.contains(&Key::Y), "{name}");
    }
}

#[test]
fn a_touch_that_woke_the_screens_answers_nothing() {
    let (bottom_screen, mut press) = (sample("setup-updates"), Press::default());
    let keep = Some(Point { x: 129, y: KEEP_Y });
    // Dark screens drop the touch in progress each frame.
    press.forget();
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), keep), None);
    // Lit again, the same finger lifts on Keep.
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), keep), None);
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None), None);
    assert_eq!(tap("setup-updates", 129, KEEP_Y), [Touch::Key(Key::Y)]);
}

#[test]
fn the_bar_fills_as_questions_are_answered() {
    // Along the bar beside the step, wherever it sits.
    let count = |name: &str, color: u32| {
        let canvas = top(&sample_top(name));
        let along = |y: i32| (0..400).filter(|x| canvas.pixel(*x, y) == packed(color)).count();
        (24..216).map(along).max().unwrap_or(0)
    };
    let filled = |name: &str| count(name, ui::palette::DARK.progress);
    let (first, middle, last) = (filled("setup-updates"), filled("setup-undo"), filled("setup-lid"));
    assert!(0 < first && first < middle && middle < last, "{first} {middle} {last}");
    assert!(count("setup-lid", ui::palette::DARK.track) > 0);
}
