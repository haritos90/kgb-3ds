//! The notification LED, through mcu::HWC.

use std::io;
use std::sync::atomic::{AtomicI32, Ordering};

use ctru_sys::{MCU_InfoLedPattern, MCUHWC_SetInfoLedPattern};

use super::result::{answered, error};
use crate::platform::{Answer, Led, PATTERN_BYTES, Pattern};

/// The applet and panic hooks reach it too.
static LED: Led = Led::dark();

const _: () = assert!(size_of::<MCU_InfoLedPattern>() == PATTERN_BYTES && align_of::<MCU_InfoLedPattern>() == 1);

/// The result that ended the LED's use; zero for none.
static REFUSAL: AtomicI32 = AtomicI32::new(0);
/// The result while `mcu::HWC` never opened.
const NOT_OPEN: ctru_sys::Result = -1;

fn send(pattern: Pattern) -> Answer {
    let sent = pattern.bytes();
    // SAFETY: the bytes fill one pattern, which has no alignment.
    answered(unsafe { MCUHWC_SetInfoLedPattern(sent.as_ptr().cast::<MCU_InfoLedPattern>()) })
}

/// Notes the pattern the next status reading shows.
pub fn want(pattern: &Pattern) {
    LED.want(pattern);
}

/// Shows what is wanted, off the screen thread.
pub fn follow(has_mcu: bool) {
    if let Some(code) = LED.follow(|pattern| if has_mcu { send(pattern) } else { Err(NOT_OPEN) }) {
        REFUSAL.store(code, Ordering::Release);
    }
}

/// Why the LED stays dark, told once.
pub fn take_failure() -> Option<io::Error> {
    answered(REFUSAL.swap(0, Ordering::AcqRel)).err().map(error)
}

/// Darkens the LED if our pattern may be showing.
pub fn clear() {
    LED.clear(send);
}
