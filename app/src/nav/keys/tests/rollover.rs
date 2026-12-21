use server::config::ScreenshotKeys;
use ui::model::Key;

use super::{Lone, NONE, Seen, XY, pad};
use crate::buttons::Buttons;
use crate::period::PRESS_LIMIT;

/// Each acting button with its console bit.
fn acting() -> impl Iterator<Item = (Key, Buttons)> {
    [Key::A, Key::X, Key::Y, Key::Select].into_iter().map(|key| (key, Buttons::from(key)))
}

/// One frame's outputs and what lights after it.
fn step(lone: &mut Lone, pressed: (Buttons, Buttons), held: Buttons, up: Buttons) -> ((Buttons, Buttons), Option<Key>) {
    let out = lone.frame(pressed, held, up);
    (out, lone.keys.held(held))
}

#[test]
fn an_acting_button_flushes_a_pending_dpad_step_before_acting_in_either_release_order() {
    for (dir_key, dir) in pad() {
        for (act_key, act) in acting() {
            // D-pad lifts first, then the acting button releases.
            let mut lone = Lone::new();
            assert_eq!(step(&mut lone, (dir, dir), dir, NONE), ((NONE, NONE), Some(dir_key)));
            assert_eq!(step(&mut lone, (act, NONE), dir | act, NONE), ((dir, dir), Some(act_key)));
            assert_eq!(step(&mut lone, (NONE, NONE), act, dir), ((NONE, NONE), Some(act_key)));
            assert_eq!(step(&mut lone, (NONE, NONE), NONE, act), ((act, NONE), None));

            // Acting button releases first while the D-pad stays held.
            let mut lone = Lone::new();
            assert_eq!(step(&mut lone, (dir, dir), dir, NONE), ((NONE, NONE), Some(dir_key)));
            assert_eq!(step(&mut lone, (act, NONE), dir | act, NONE), ((dir, dir), Some(act_key)));
            assert_eq!(step(&mut lone, (NONE, NONE), dir, act), ((act, NONE), None));
            assert_eq!(step(lone.at(600), (NONE, dir), dir, NONE), ((NONE, NONE), None));
            assert_eq!(step(lone.at(700), (NONE, NONE), NONE, dir), ((NONE, NONE), None));
            // A fresh D-pad tap works again after release.
            assert_eq!(step(lone.at(800), (dir, dir), dir, NONE), ((NONE, NONE), Some(dir_key)));
            assert_eq!(step(lone.at(850), (NONE, NONE), NONE, dir), ((dir, dir), None));
        }
    }
}

#[test]
fn a_same_frame_press_or_release_steps_before_the_acting_button() {
    for (dir_key, dir) in pad() {
        for (act_key, act) in acting() {
            // Pressed on the same frame: D-pad steps at once.
            let mut lone = Lone::new();
            assert_eq!(step(&mut lone, (dir | act, dir), dir | act, NONE), ((dir, dir), Some(act_key)));
            assert_eq!(step(&mut lone, (NONE, NONE), dir, act), ((act, NONE), None));
            assert_eq!(step(&mut lone, (NONE, NONE), NONE, dir), ((NONE, NONE), None));

            // D-pad releases on the frame the acting button presses.
            let mut lone = Lone::new();
            assert_eq!(step(&mut lone, (dir, dir), dir, NONE), ((NONE, NONE), Some(dir_key)));
            assert_eq!(step(&mut lone, (act, NONE), act, dir), ((dir, dir), Some(act_key)));
            assert_eq!(step(&mut lone, (NONE, NONE), NONE, act), ((act, NONE), None));
        }
    }
}

#[test]
fn a_dpad_pressed_while_an_acting_button_is_held_steps_nothing() {
    let up = Buttons::DPAD_UP;
    for (act_key, act) in acting() {
        let mut lone = Lone::new();
        assert_eq!(step(&mut lone, (act, NONE), act, NONE), ((NONE, NONE), Some(act_key)));
        assert_eq!(step(&mut lone, (up, up), act | up, NONE), ((NONE, NONE), Some(act_key)));
        assert_eq!(step(&mut lone, (NONE, NONE), up, act), ((act, NONE), None));
        assert_eq!(step(lone.at(600), (NONE, up), up, NONE), ((NONE, NONE), None));
        assert_eq!(step(lone.at(700), (NONE, NONE), NONE, up), ((NONE, NONE), None));
    }
}

#[test]
fn a_repeating_dpad_does_not_step_again_when_an_acting_button_joins() {
    let up = Buttons::DPAD_UP;
    for tick in [NONE, up] {
        let mut lone = Lone::new();
        assert_eq!(step(&mut lone, (up, up), up, NONE), ((NONE, NONE), Some(Key::Up)));
        assert_eq!(step(lone.at(500), (NONE, up), up, NONE), ((up, up), Some(Key::Up)));
        assert_eq!(step(lone.at(600), (Buttons::A, tick), up | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
        assert_eq!(step(lone.at(650), (NONE, NONE), up, Buttons::A), ((Buttons::A, NONE), None));
        assert_eq!(step(lone.at(750), (NONE, up), up, NONE), ((NONE, NONE), None));
        assert_eq!(step(lone.at(800), (NONE, NONE), NONE, up), ((NONE, NONE), None));
    }
}

#[test]
fn a_rollover_button_still_cancels_on_a_long_hold_or_company() {
    let up = Buttons::DPAD_UP;
    let limit = u64::try_from(PRESS_LIMIT.as_millis()).unwrap();
    // Held past the press limit after rollover: A cancels.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    assert_eq!(step(lone.at(100), (Buttons::A, NONE), up | Buttons::A, NONE), ((up, up), Some(Key::A)));
    assert_eq!(step(lone.at(100 + limit), (NONE, NONE), up | Buttons::A, NONE), ((NONE, NONE), None));
    assert_eq!(step(lone.at(200 + limit), (NONE, NONE), up, Buttons::A), ((NONE, NONE), None));
    assert_eq!(step(lone.at(250 + limit), (NONE, NONE), NONE, up), ((NONE, NONE), None));

    // Joined by B after rollover: A cancels cleanly.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    assert_eq!(step(&mut lone, (Buttons::A, NONE), up | Buttons::A, NONE), ((up, up), Some(Key::A)));
    let all = up | Buttons::A | Buttons::B;
    assert_eq!(step(&mut lone, (Buttons::B, NONE), all, NONE), ((NONE, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), up, Buttons::A | Buttons::B), ((NONE, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, up), ((NONE, NONE), None));
}

#[test]
fn multi_button_presses_spoil_the_dpad_without_flushing() {
    let up = Buttons::DPAD_UP;
    // Screenshot pair X+Y shoots and spoils Up without stepping.
    let mut lone = Lone::new();
    let xy = Buttons::X | Buttons::Y;
    assert_eq!(lone.seen(XY, (up, up, NONE)), Seen { acts: NONE, is_shot: false, lit: Some(Key::Up) });
    assert_eq!(lone.seen(XY, (xy, up | xy, NONE)), Seen { acts: NONE, is_shot: true, lit: None });
    assert_eq!(lone.seen(XY, (NONE, NONE, up | xy)), Seen { acts: NONE, is_shot: false, lit: None });

    // Acting button pressed together with any other button spoils.
    for pair in
        [Buttons::A | Buttons::B, Buttons::A | Buttons::X, Buttons::A | Buttons::TOUCH, Buttons::A | Buttons::ZL]
    {
        let mut lone = Lone::new();
        lone.seen(ScreenshotKeys::ZlAndZr, (up, up, NONE));
        let seen = lone.seen(ScreenshotKeys::ZlAndZr, (pair, up | pair, NONE));
        assert_eq!(seen.acts - Buttons::TOUCH, NONE, "{pair:?}");
        assert!(!seen.is_shot && seen.lit.is_none(), "{pair:?}: {seen:?}");
        assert_eq!(lone.seen(ScreenshotKeys::ZlAndZr, (NONE, NONE, up | pair)).acts, NONE);
    }

    // L+R search chord spoils Up without stepping.
    let mut lone = Lone::new();
    lone.chord((up, up, NONE));
    assert_eq!(lone.chord((Buttons::L_AND_R, up | Buttons::L_AND_R, NONE)), (NONE, true));
    assert_eq!(lone.chord((NONE, NONE, up | Buttons::L_AND_R)), (NONE, false));
}

#[test]
fn a_spoiled_woken_or_flushed_dpad_never_flushes_on_a_later_button() {
    let up = Buttons::DPAD_UP;
    // Already spoiled by B, then B leaves, then A joins.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    lone.frame((Buttons::B, NONE), up | Buttons::B, NONE);
    lone.frame((NONE, NONE), up, Buttons::B);
    assert_eq!(step(&mut lone, (Buttons::A, NONE), up | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), up, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, up), ((NONE, NONE), None));

    // Forgotten after waking dark screens: never flushes.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    lone.keys.forget();
    assert_eq!(step(&mut lone, (Buttons::A, NONE), up | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), up, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, up), ((NONE, NONE), None));

    // A second A press while Up stays held never double-steps.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    assert_eq!(step(&mut lone, (Buttons::A, NONE), up | Buttons::A, NONE), ((up, up), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), up, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (Buttons::A, NONE), up | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), up, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, up), ((NONE, NONE), None));
}

#[test]
fn diagonal_dpad_rollover_spoils_without_stepping() {
    let (up, right) = (Buttons::DPAD_UP, Buttons::DPAD_RIGHT);
    let both = up | right;

    // Two pending directions: A spoils both without stepping.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    lone.frame((right, right), both, NONE);
    assert_eq!(step(&mut lone, (Buttons::A, NONE), both | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), both, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(lone.at(600), (NONE, both), both, NONE), ((NONE, NONE), None));
    assert_eq!(step(lone.at(700), (NONE, NONE), NONE, both), ((NONE, NONE), None));

    // Same-frame diagonal with A: spoils both without stepping.
    let mut lone = Lone::new();
    assert_eq!(step(&mut lone, (both | Buttons::A, both), both | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), both, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, both), ((NONE, NONE), None));

    // Repeating Up plus accidental Right with A: steps nothing.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    assert_eq!(step(lone.at(500), (NONE, up), up, NONE), ((up, up), Some(Key::Up)));
    let press = (right | Buttons::A, right);
    assert_eq!(step(lone.at(550), press, both | Buttons::A, NONE), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(lone.at(600), (NONE, NONE), both, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(lone.at(700), (NONE, NONE), NONE, both), ((NONE, NONE), None));

    // One direction lifting while another stays held: still diagonal.
    let mut lone = Lone::new();
    lone.frame((up, up), up, NONE);
    lone.frame((right, right), both, NONE);
    assert_eq!(step(&mut lone, (Buttons::A, NONE), right | Buttons::A, up), ((NONE, NONE), Some(Key::A)));
    assert_eq!(step(&mut lone, (NONE, NONE), right, Buttons::A), ((Buttons::A, NONE), None));
    assert_eq!(step(&mut lone, (NONE, NONE), NONE, right), ((NONE, NONE), None));
}
