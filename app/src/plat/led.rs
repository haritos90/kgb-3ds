//! The notification LED, through mcu::HWC.

use std::io;

use ctru_sys::{MCU_InfoLedPattern, MCUHWC_SetInfoLedPattern};

use super::result::check;
use crate::platform::{Led, PATTERN_BYTES, Pattern};

/// The applet and panic hooks reach it too.
static LED: Led = Led::dark();

const _: () = assert!(size_of::<MCU_InfoLedPattern>() == PATTERN_BYTES && align_of::<MCU_InfoLedPattern>() == 1);

fn send(pattern: &Pattern) -> io::Result<()> {
    let sent = pattern.bytes();
    // SAFETY: the bytes fill one pattern, which has no alignment.
    check(unsafe { MCUHWC_SetInfoLedPattern(sent.as_ptr().cast::<MCU_InfoLedPattern>()) })
}

/// Notes the pattern the status worker shows next.
pub fn want(pattern: &Pattern) {
    LED.want(pattern);
}

/// Shows what is wanted, on a worker; its first failure.
pub fn follow(has_mcu: bool) -> Option<io::Error> {
    LED.follow(|pattern| if has_mcu { send(pattern) } else { Err(io::ErrorKind::Unsupported.into()) })
}

/// Darkens the LED if our pattern may be showing.
pub fn clear() {
    LED.clear(send);
}
