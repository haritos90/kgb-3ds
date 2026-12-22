//! The key sequence a NAND change waits for.

use super::{Key, Line, Tone};

/// Keys a sequence draws from; B stays free to cancel.
pub const SEQUENCE_KEYS: [Key; 7] = [Key::A, Key::X, Key::Y, Key::Up, Key::Down, Key::Left, Key::Right];

/// Keys pressed in order before a NAND change.
#[derive(Clone, PartialEq, Debug)]
pub struct KeySequence {
    /// What the keys let through, such as "Delete movable.sed".
    pub change: String,
    /// Why they are asked, in `tone`.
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
