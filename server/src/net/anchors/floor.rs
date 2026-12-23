//! The trusted time: certificates that ended before it fail.

use std::sync::Mutex;

use crate::lock::LockExt;

/// Starts at the app's date; only signed times move it.
pub static FLOOR: Floor = Floor::new();

/// A floor that only moves forward, kept in memory alone.
#[derive(Debug, Default)]
pub struct Floor(Mutex<u64>);

impl Floor {
    pub const fn new() -> Floor {
        Floor(Mutex::new(0))
    }

    /// The floor now, never before the app's own date.
    pub fn now(&self) -> u64 {
        self.0.locked().max(built())
    }

    /// Moves forward to `signed`, never past the console's `now`.
    pub fn lift(&self, signed: u64, now: u64) {
        let mut floor = self.0.locked();
        // The signer's clock may be wrong, far ahead.
        *floor = floor.max(signed.min(now.max(built())));
    }
}

/// The build's commit time; a console build fails without it.
#[cfg(target_os = "horizon")]
const COMMITTED: Option<u64> = Some(seconds(env!("SOURCE_DATE_EPOCH")));
#[cfg(not(target_os = "horizon"))]
const COMMITTED: Option<u64> = match option_env!("SOURCE_DATE_EPOCH") {
    Some(text) => Some(seconds(text)),
    None => None,
};

/// Seconds from decimal digits; anything else stops the build.
#[expect(clippy::panic, reason = "const-evaluated at compile time to reject invalid SOURCE_DATE_EPOCH")]
const fn seconds(text: &str) -> u64 {
    match u64::from_str_radix(text, 10) {
        Ok(seconds) => seconds,
        Err(_) => panic!("SOURCE_DATE_EPOCH"),
    }
}

/// The app's date: its build's, never before its list's.
pub fn built() -> u64 {
    COMMITTED.unwrap_or(0).max(super::listed())
}

#[cfg(test)]
mod tests;
