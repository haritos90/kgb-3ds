//! Key sequences: Cancel answers, and the keys show progress.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::*;
use ui::palette::DARK;

#[test]
fn a_sequence_answers_only_its_cancel_button() {
    for name in ["nand-unlock", "nand-sequence", "nand-sequence-half", "nand-sequence-wrong", "nand-sequence-twl"] {
        let bottom_screen = sample(name);
        assert_eq!(sweep(&bottom_screen, 175), [Touch::Key(Key::B)], "{name}");
        for y in [20, 40, 96, 130, 200, 230] {
            assert!(sweep(&bottom_screen, y).is_empty(), "{name} at {y}");
        }
    }
}

#[test]
fn done_keys_take_the_chosen_colour_and_the_next_one_its_ring() {
    let bottom_screen = sample("nand-sequence-half");
    let canvas = bottom(&bottom_screen);
    let Bottom::Unlock(sequence) = &bottom_screen.body else { panic!("no sequence") };
    assert_eq!((sequence.keys.len(), sequence.done), (6, 3));
    // Six caps of 40, gaps of 8, centred from 20.
    let left = |i: i32| 20 + i * 48;
    let (chosen, ring, inset) = (packed(DARK.chosen), packed(DARK.cursor), packed(DARK.inset));
    assert!((0..3).all(|i| canvas.pixel(left(i) + 4, 96) == chosen));
    assert_eq!((canvas.pixel(left(3), 96), canvas.pixel(left(3) + 4, 96)), (ring, inset));
    assert_eq!((canvas.pixel(left(4), 96), canvas.pixel(left(4) + 4, 96)), (inset, inset));
    // Five keys for the DSi system, the first done.
    let five = bottom(&sample("nand-sequence-twl"));
    assert_eq!((five.pixel(48, 96), five.pixel(92, 96)), (chosen, ring));
}
