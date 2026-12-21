//! The PIN pad and key sequences: taps land where drawn.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::*;
use ui::palette::DARK;

/// The middles of the pad's rows and columns.
const PAD_ROWS_Y: [i32; 4] = [101, 139, 177, 215];
const PAD_COLUMNS_X: [i32; 3] = [58, 160, 262];

#[test]
fn each_pad_cell_answers_by_its_place() {
    let bottom_screen = sample("nand-pin");
    for (row, y) in PAD_ROWS_Y.iter().enumerate() {
        for (column, x) in PAD_COLUMNS_X.iter().enumerate() {
            assert_eq!(touch(&bottom_screen, *x, *y), Some(Touch::Row(row * 3 + column)), "{x}, {y}");
        }
        assert_eq!(sweep(&bottom_screen, *y).len(), 3, "{y}");
    }
    assert_eq!((PadKey::ALL[9], PadKey::ALL[10], PadKey::ALL[11]), (PadKey::Cancel, PadKey::Digit(0), PadKey::Delete));
    // Lines, slots, margins and the tabs' place answer nothing.
    for (x, y) in [(20, 20), (60, 60), (300, 60), (4, 120), (316, 120), (160, 236)] {
        assert_eq!(touch(&bottom_screen, x, y), None, "{x}, {y}");
    }
}

#[test]
fn the_pad_rings_its_cursor_and_the_next_slot() {
    let at = |name: &str, x: i32, y: i32| bottom(&sample(name)).pixel(x, y);
    let accent = packed(DARK.accent);
    // A cell's left rim: ringed under the cursor.
    assert_eq!(at("nand-pin", 10, 101), accent);
    assert_ne!(at("nand-pin-typed", 10, 101), accent);
    assert_eq!(at("nand-pin-typed", 112, 139), accent);
    assert_eq!(at("nand-pin-wrong", 214, 215), accent);
    // Slots: the first ringed while empty, the fifth after four.
    assert_eq!(at("nand-pin", 10, 63), accent);
    assert_eq!(at("nand-pin-typed", 122, 63), accent);
    assert_ne!(at("nand-pin-typed", 10, 63), accent);
}

#[test]
fn a_sequence_answers_only_its_cancel_button() {
    for name in ["nand-sequence", "nand-sequence-half", "nand-sequence-wrong", "nand-sequence-twl"] {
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
    let Bottom::Unlock(Unlock::Sequence(sequence)) = &bottom_screen.body else { panic!("no sequence") };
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
