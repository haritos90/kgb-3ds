//! Key repeat, and keys as plain bits.

use ctru::prelude::KeyPad;
use ctru_sys::{hidKeysDownRepeat, hidSetRepeatParameters};

use crate::buttons::Buttons;

/// The same keys as plain bits.
pub fn buttons(keys: KeyPad) -> Buttons {
    Buttons::from_bits_truncate(keys.bits())
}

/// Makes held keys repeat; both values in frames.
pub fn repeat_keys(delay: u32, interval: u32) {
    // SAFETY: takes plain numbers.
    unsafe { hidSetRepeatParameters(delay, interval) };
}

/// The keys pressed or repeating this frame.
pub fn keys_repeating() -> Buttons {
    // SAFETY: reads the input state; takes nothing.
    Buttons::from_bits_truncate(unsafe { hidKeysDownRepeat() })
}
