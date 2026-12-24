//! NAND changes on the console, unlocked for a while.

use std::sync::Mutex;
use std::time::Instant;

use super::State;
use super::clocks::Moment;
use crate::lock::{LockExt, RwLockExt};
use crate::period::NAND_UNLOCK;
use crate::time;

/// Shut until the keys, and again after their time.
#[derive(Default)]
pub(super) struct NandLock(Mutex<Option<Moment>>);

impl NandLock {
    fn open(&self, now: Instant, told: u64) {
        *self.0.locked() = Some(Moment::new(now, told));
    }

    pub(super) fn shut(&self) {
        *self.0.locked() = None;
    }

    /// Whether the keys still hold; `told` can only end them.
    fn is_open(&self, now: Instant, told: u64) -> bool {
        self.0.locked().is_some_and(|opened| {
            // In doubt, `now` may have stood still in a sleep.
            opened.counted(now) < NAND_UNLOCK && !opened.is_doubtful(now, told)
        })
    }
}

impl State {
    /// Opens the console's NAND changes while NAND access is on.
    pub fn unlock_nand(&self, now: Instant) {
        // Held, so NAND access cannot end in between.
        let settings = self.settings.read_locked();
        if settings.has_nand_access() {
            self.nand_lock.open(now, time::now());
        }
    }

    /// The next NAND change on the console asks for keys.
    pub fn lock_nand(&self) {
        self.nand_lock.shut();
    }

    /// Whether a NAND change on the console may start.
    pub fn is_nand_unlocked(&self, now: Instant) -> bool {
        self.nand_lock.is_open(now, time::now()) && self.settings().has_nand_access()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const TOLD: u64 = 1_700_000_000;

    /// Whether keys pressed `counted` and `passed` ago still hold.
    fn holds(counted: Duration, passed: Duration) -> bool {
        let (lock, start) = (NandLock::default(), Instant::now());
        lock.open(start, TOLD);
        lock.is_open(start + counted, TOLD + passed.as_secs())
    }

    #[test]
    fn the_keys_hold_for_their_time_however_often_they_are_asked() {
        let (lock, start) = (NandLock::default(), Instant::now());
        let is_open = |after: Duration| lock.is_open(start + after, TOLD + after.as_secs());
        assert!(!is_open(Duration::ZERO), "shut until the keys");
        lock.open(start, TOLD);
        let last = NAND_UNLOCK.saturating_sub(Duration::from_secs(1));
        for minute in 0..30 {
            assert!(is_open(Duration::from_mins(minute)), "minute {minute}");
        }
        assert!(is_open(last) && !is_open(NAND_UNLOCK), "no change adds time");
        lock.open(start + NAND_UNLOCK, TOLD + NAND_UNLOCK.as_secs());
        assert!(is_open(NAND_UNLOCK + last) && !is_open(NAND_UNLOCK * 2), "new keys, a new time");
        lock.open(start, TOLD);
        lock.shut();
        assert!(!is_open(Duration::ZERO));
    }

    #[test]
    fn a_sleep_the_clock_counted_uses_up_the_time_and_one_it_missed_ends_it() {
        let minute = Duration::from_mins(1);
        assert!(holds(minute * 20, minute * 20), "counted, and not over");
        assert!(!holds(minute * 40, minute * 40), "counted, and over");
        assert!(!holds(minute * 5, minute * 20), "missed");
        assert!(!holds(minute * 5, minute * 600), "missed a night");
    }

    #[test]
    fn a_clock_set_by_hand_never_makes_the_keys_hold_longer() {
        let minute = Duration::from_mins(1);
        for told in [0, 5, 29, 30, 31, 600] {
            assert!(!holds(NAND_UNLOCK, minute * told), "told {told}");
        }
        assert!(!holds(minute * 5, Duration::ZERO), "set back");
    }
}
