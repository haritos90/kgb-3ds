//! Two clocks side by side: a sleep may stop one.

use std::time::{Duration, Instant};

use super::{Realm, State};
use crate::lock::LockExt;
use crate::period::CLOCKS_APART;
use crate::time;

/// A moment by both clocks.
#[derive(Clone, Copy)]
pub(super) struct Moment {
    at: Instant,
    /// Seconds since the epoch, as the console tells the time.
    told: u64,
}

impl Moment {
    pub(super) fn new(at: Instant, told: u64) -> Moment {
        Moment { at, told }
    }

    /// Its age by the clock that may stop.
    pub(super) fn counted(self, now: Instant) -> Duration {
        now.saturating_duration_since(self.at)
    }

    /// Whether one clock missed time, or was set by hand.
    pub(super) fn is_doubtful(self, now: Instant, told: u64) -> bool {
        let passed = Duration::from_secs(told.saturating_sub(self.told));
        passed.abs_diff(self.counted(now)) >= CLOCKS_APART
    }
}

impl State {
    /// Now, as frames, sign-ins and watching pages count time.
    pub fn now(&self) -> Instant {
        #[cfg(not(target_os = "horizon"))]
        if let Some(held) = *self.held_clock.locked() {
            return held;
        }
        Instant::now()
    }

    /// Holds `now` at `at`, or lets it run; wakes watchers.
    #[cfg(not(target_os = "horizon"))]
    pub fn hold_clock(&self, at: Option<Instant>) {
        // Sessions, programs, tickets, released presses, uploads and devices run on.
        *self.held_clock.locked() = at;
        self.wake_watchers();
    }

    /// Ends PINs and NAND cookies if one clock missed time.
    pub fn woke(&self, now: Instant) {
        let told = time::now();
        let mut agreed = self.agreed.locked();
        if !agreed.is_doubtful(now, told) {
            return;
        }
        *agreed = Moment::new(now, told);
        drop(agreed);
        Realm::ALL.into_iter().for_each(|realm| self.spend_pins(realm));
        self.end_nand_sessions();
    }
}
