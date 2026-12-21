//! The buttons as plain bits, in the console's own layout.

use std::ops::{BitOr, BitOrAssign, Sub};

use ui::model::Key;

/// A set of buttons; each bit as libctru reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons(u32);

#[expect(clippy::min_ident_chars, reason = "the console's button names")]
impl Buttons {
    pub const A: Buttons = Buttons(1);
    pub const B: Buttons = Buttons(1 << 1);
    pub const SELECT: Buttons = Buttons(1 << 2);
    pub const START: Buttons = Buttons(1 << 3);
    pub const DPAD_RIGHT: Buttons = Buttons(1 << 4);
    pub const DPAD_LEFT: Buttons = Buttons(1 << 5);
    pub const DPAD_UP: Buttons = Buttons(1 << 6);
    pub const DPAD_DOWN: Buttons = Buttons(1 << 7);
    pub const R: Buttons = Buttons(1 << 8);
    pub const L: Buttons = Buttons(1 << 9);
    pub const X: Buttons = Buttons(1 << 10);
    pub const Y: Buttons = Buttons(1 << 11);
    pub const ZL: Buttons = Buttons(1 << 14);
    pub const ZR: Buttons = Buttons(1 << 15);
    pub const TOUCH: Buttons = Buttons(1 << 20);
    /// The C-stick's four directions.
    const CSTICK: Buttons = Buttons(0xF << 24);
    pub const CPAD_RIGHT: Buttons = Buttons(1 << 28);
    pub const CPAD_LEFT: Buttons = Buttons(1 << 29);
    pub const CPAD_UP: Buttons = Buttons(1 << 30);
    pub const CPAD_DOWN: Buttons = Buttons(1 << 31);
    /// The two front shoulder keys.
    pub const L_AND_R: Buttons = Buttons::L.union(Buttons::R);
    /// A direction by the D-pad or the Circle Pad.
    pub const UP: Buttons = Buttons::DPAD_UP.union(Buttons::CPAD_UP);
    pub const DOWN: Buttons = Buttons::DPAD_DOWN.union(Buttons::CPAD_DOWN);
    pub const LEFT: Buttons = Buttons::DPAD_LEFT.union(Buttons::CPAD_LEFT);
    pub const RIGHT: Buttons = Buttons::DPAD_RIGHT.union(Buttons::CPAD_RIGHT);
    /// The Circle Pad's four directions.
    const CPAD: Buttons = Buttons(0xF << 28);
    /// Every bit that names a button.
    const KNOWN: u32 = 0xFFF | Buttons::ZL.0 | Buttons::ZR.0 | Buttons::TOUCH.0 | Buttons::CSTICK.0 | Buttons::CPAD.0;

    pub const fn empty() -> Buttons {
        Buttons(0)
    }

    /// The bits that name a button; others are dropped.
    pub const fn from_bits_truncate(bits: u32) -> Buttons {
        Buttons(bits & Buttons::KNOWN)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn union(self, other: Buttons) -> Buttons {
        Buttons(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every button of `other` is in the set.
    pub const fn contains(self, other: Buttons) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any button of `other` is in the set.
    pub const fn intersects(self, other: Buttons) -> bool {
        self.0 & other.0 != 0
    }

    /// Whether `keys` are held and one went down now.
    pub const fn has_chord(self, down: Buttons, keys: Buttons) -> bool {
        self.contains(keys) && down.intersects(keys)
    }

    pub fn insert(&mut self, other: Buttons) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Buttons) {
        self.0 &= !other.0;
    }

    /// Inserts `other` when `is_on`, else removes it.
    pub fn set(&mut self, other: Buttons, is_on: bool) {
        if is_on {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }
}

impl BitOr for Buttons {
    type Output = Buttons;

    fn bitor(self, other: Buttons) -> Buttons {
        self.union(other)
    }
}

impl BitOrAssign for Buttons {
    fn bitor_assign(&mut self, other: Buttons) {
        self.insert(other);
    }
}

/// The bit of a key a screen names.
impl From<Key> for Buttons {
    fn from(key: Key) -> Buttons {
        match key {
            Key::A => Buttons::A,
            Key::B => Buttons::B,
            Key::X => Buttons::X,
            Key::Y => Buttons::Y,
            Key::L => Buttons::L,
            Key::R => Buttons::R,
            Key::Left => Buttons::DPAD_LEFT,
            Key::Right => Buttons::DPAD_RIGHT,
            Key::Up => Buttons::DPAD_UP,
            Key::Down => Buttons::DPAD_DOWN,
            Key::Select => Buttons::SELECT,
            Key::Start => Buttons::START,
            Key::ZL => Buttons::ZL,
            Key::ZR => Buttons::ZR,
        }
    }
}

/// The buttons of `self` that `other` lacks.
impl Sub for Buttons {
    type Output = Buttons;

    fn sub(self, other: Buttons) -> Buttons {
        Buttons(self.0 & !other.0)
    }
}
