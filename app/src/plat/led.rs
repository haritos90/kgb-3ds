//! The notification LED, through mcu::HWC.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use ctru_sys::{MCU_InfoLedPattern, MCUHWC_SetInfoLedPattern};

use super::result::check;
use crate::platform::{PATTERN_BYTES, Pattern};

/// Whether a pattern of ours may be showing.
static SHOWING: AtomicBool = AtomicBool::new(false);

const _: () = assert!(size_of::<MCU_InfoLedPattern>() == PATTERN_BYTES && align_of::<MCU_InfoLedPattern>() == 1);

/// Shows `pattern` on the LED.
pub fn show(pattern: &Pattern) -> io::Result<()> {
    let sent = pattern.bytes();
    // SAFETY: the bytes fill one pattern, which has no alignment.
    check(unsafe { MCUHWC_SetInfoLedPattern(sent.as_ptr().cast::<MCU_InfoLedPattern>()) })?;
    SHOWING.store(*pattern != Pattern::OFF, Ordering::Relaxed);
    Ok(())
}

/// Darkens the LED if our pattern may be showing.
pub fn clear() {
    if SHOWING.load(Ordering::Relaxed) {
        show(&Pattern::OFF).ok();
    }
}
