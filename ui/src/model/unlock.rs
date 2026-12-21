//! What NAND changes wait for: the PIN, a key sequence.

use super::{Binding, Key, Line, Tone};
use crate::lang::Label;

/// The PIN pad's size; cells go row by row.
pub const PAD_COLUMNS: usize = 3;
pub const PAD_ROWS: usize = 4;

/// Keys a sequence draws from; B stays free to cancel.
pub const SEQUENCE_KEYS: [Key; 7] = [Key::A, Key::X, Key::Y, Key::Up, Key::Down, Key::Left, Key::Right];

/// A cell of the PIN pad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PadKey {
    Digit(u8),
    /// Leaves without the change, as B does.
    Cancel,
    /// Takes back the last digit, as X does.
    Delete,
}

impl PadKey {
    /// Row by row, as drawn.
    pub const ALL: [PadKey; PAD_COLUMNS * PAD_ROWS] = [
        PadKey::Digit(1),
        PadKey::Digit(2),
        PadKey::Digit(3),
        PadKey::Digit(4),
        PadKey::Digit(5),
        PadKey::Digit(6),
        PadKey::Digit(7),
        PadKey::Digit(8),
        PadKey::Digit(9),
        PadKey::Cancel,
        PadKey::Digit(0),
        PadKey::Delete,
    ];

    /// The key that also presses it, and its label.
    pub fn button(self) -> Option<Binding> {
        match self {
            PadKey::Digit(_) => None,
            PadKey::Cancel => Some(Binding::new(Key::B, Label::ButtonCancel)),
            PadKey::Delete => Some(Binding::new(Key::X, Label::ButtonDelete)),
        }
    }
}

/// `cursor` moved `side` columns and `down` rows, round the edges.
fn pad_step(cursor: usize, side: i32, down: i32) -> usize {
    let (columns, rows) = (PAD_COLUMNS as i32, PAD_ROWS as i32);
    let (column, row) = (cursor as i32 % columns, cursor as i32 / columns);
    ((row + down).rem_euclid(rows) * columns + (column + side).rem_euclid(columns)) as usize
}

/// The NAND PIN typed on a number pad.
#[derive(Clone, PartialEq, Debug)]
pub struct PinPad {
    /// What the PIN lets through, such as "Delete movable.sed".
    pub change: String,
    /// Digits typed so far, shown as dots, of `digits`.
    pub typed: String,
    pub digits: usize,
    /// Index into `PadKey::ALL` that the D-pad is on.
    pub cursor: usize,
    /// The last PIN typed was not the NAND PIN.
    pub is_wrong: bool,
}

impl PinPad {
    pub fn new(change: String, digits: usize) -> PinPad {
        PinPad { change, typed: String::new(), digits, cursor: 0, is_wrong: false }
    }

    /// Moves by a tap or the D-pad; the cell chosen.
    pub fn choose(&mut self, tapped: Option<usize>, (side, down): (i32, i32), is_chosen: bool) -> Option<PadKey> {
        let tapped = tapped.filter(|i| *i < PadKey::ALL.len());
        self.cursor = tapped.unwrap_or_else(|| pad_step(self.cursor, side, down));
        tapped.or(is_chosen.then_some(self.cursor)).and_then(|i| PadKey::ALL.get(i).copied())
    }

    /// Types `cell`; hands back the PIN once whole.
    pub fn type_cell(&mut self, cell: PadKey) -> Option<String> {
        match cell {
            PadKey::Digit(digit) => {
                self.typed.push(char::from(b'0' + digit));
                self.is_wrong = false;
            }
            PadKey::Delete | PadKey::Cancel => {
                self.typed.pop();
            }
        }
        (self.typed.len() >= self.digits).then(|| std::mem::take(&mut self.typed))
    }
}

/// What a NAND change waits for, over the touch screen.
#[derive(Clone, PartialEq, Debug)]
pub enum Unlock {
    Pin(PinPad),
    Sequence(KeySequence),
}

/// Keys pressed in order before a protected file changes.
#[derive(Clone, PartialEq, Debug)]
pub struct KeySequence {
    /// What the keys let through, such as "Delete movable.sed".
    pub change: String,
    /// Why the file matters, in `tone`.
    pub reason: String,
    pub tone: Tone,
    pub keys: Vec<Key>,
    /// Keys pressed right so far.
    pub done: usize,
    /// The last press was not the next key.
    pub is_wrong: bool,
}

impl KeySequence {
    /// `count` keys from one random byte each, none twice running.
    pub fn new(
        change: String,
        Line { text: reason, tone, .. }: Line,
        count: usize,
        mut random: impl FnMut(&mut [u8]),
    ) -> Self {
        let mut last: Option<usize> = None;
        let mut pick = || {
            let mut byte = [0u8];
            random(&mut byte);
            let open = SEQUENCE_KEYS.len() - usize::from(last.is_some());
            let at = usize::from(byte[0]) % open;
            let at = if last.is_some_and(|before| at >= before) { at + 1 } else { at };
            last = Some(at);
            SEQUENCE_KEYS[at]
        };
        let keys = (0..count).map(|_| pick()).collect();
        KeySequence { change, reason, tone, keys, done: 0, is_wrong: false }
    }

    /// Takes a frame's keys; any but the next starts over.
    pub fn press(&mut self, pressed: &[Key]) {
        match pressed {
            [] => {}
            [key] if self.keys.get(self.done) == Some(key) => (self.done, self.is_wrong) = (self.done + 1, false),
            _ => (self.done, self.is_wrong) = (0, true),
        }
    }

    /// Whether every key was pressed in order.
    pub fn is_done(&self) -> bool {
        self.done == self.keys.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence(bytes: &[u8]) -> KeySequence {
        let mut source = bytes.iter().copied().cycle();
        let random = |out: &mut [u8]| out.iter_mut().for_each(|byte| *byte = source.next().unwrap_or_default());
        KeySequence::new(String::new(), Line::new(String::new(), Tone::Bad), bytes.len(), random)
    }

    #[test]
    fn the_pad_cursor_wraps_round_both_edges() {
        assert_eq!(PadKey::ALL[pad_step(0, 0, 0)], PadKey::Digit(1));
        assert_eq!(PadKey::ALL[pad_step(0, -1, 0)], PadKey::Digit(3));
        assert_eq!(PadKey::ALL[pad_step(0, 0, -1)], PadKey::Cancel);
        assert_eq!(PadKey::ALL[pad_step(4, 0, 2)], PadKey::Digit(0));
        assert_eq!(PadKey::ALL[pad_step(11, 1, 1)], PadKey::Digit(1));
        let keys: Vec<Key> = PadKey::ALL.iter().filter_map(|cell| cell.button()).map(|binding| binding.key).collect();
        assert_eq!(keys, [Key::B, Key::X]);
    }

    #[test]
    fn the_pad_types_takes_back_and_hands_over_a_whole_pin() {
        let mut pad = PinPad { is_wrong: true, ..PinPad::new(String::new(), 3) };
        let typed: Vec<Option<String>> = [PadKey::Digit(1), PadKey::Digit(2), PadKey::Delete, PadKey::Digit(0)]
            .map(|cell| pad.type_cell(cell))
            .into();
        assert_eq!((typed, pad.typed.as_str(), pad.is_wrong), (vec![None; 4], "10", false));
        assert_eq!(pad.type_cell(PadKey::Digit(9)).as_deref(), Some("109"));
        assert!(pad.typed.is_empty() && pad.type_cell(PadKey::Delete).is_none());
    }

    #[test]
    fn a_tap_moves_the_cursor_and_chooses_but_a_step_only_moves() {
        let mut pad = PinPad::new(String::new(), 6);
        assert_eq!((pad.choose(None, (1, 1), false), pad.cursor), (None, 4));
        assert_eq!(pad.choose(None, (0, 0), true), Some(PadKey::Digit(5)));
        assert_eq!((pad.choose(Some(9), (1, 0), false), pad.cursor), (Some(PadKey::Cancel), 9));
        assert_eq!((pad.choose(Some(12), (0, 0), false), pad.cursor), (None, 9));
    }

    #[test]
    fn keys_come_from_the_alphabet_and_never_repeat_running() {
        let keys = sequence(&[6, 5, 0, 3, 2, 9]).keys;
        assert_eq!(keys, [Key::Right, Key::Left, Key::A, Key::Down, Key::Y, Key::Down]);
        for seed in 0..=255u8 {
            let keys = sequence(&[seed, seed.wrapping_mul(7), seed ^ 0x5A, 255 - seed, seed / 3]).keys;
            assert!(keys.windows(2).all(|pair| pair[0] != pair[1]), "{keys:?}");
            assert!(keys.iter().all(|key| SEQUENCE_KEYS.contains(key) && *key != Key::B));
        }
    }

    #[test]
    fn right_keys_advance_and_any_slip_starts_over() {
        let mut keys = sequence(&[0, 0, 0]);
        assert_eq!(keys.keys, [Key::A, Key::X, Key::A]);
        keys.press(&[]);
        keys.press(&[Key::A]);
        keys.press(&[Key::X]);
        assert_eq!((keys.done, keys.is_wrong, keys.is_done()), (2, false, false));
        keys.press(&[Key::Y]);
        assert_eq!((keys.done, keys.is_wrong), (0, true));
        keys.press(&[Key::A, Key::X]);
        assert_eq!((keys.done, keys.is_wrong), (0, true));
        [Key::A, Key::X, Key::A].iter().for_each(|key| keys.press(&[*key]));
        assert!(keys.is_done() && !keys.is_wrong);
    }
}
