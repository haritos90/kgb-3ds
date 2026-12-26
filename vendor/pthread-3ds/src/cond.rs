//! A condition variable for any number of waiters, apart from the system calls.
//!
//! Not in the published 5d9e47a, which uses libctru's `CondVar`. That one only
//! counts who waits, so a thread that was told before it slept cannot see it
//! once another starts to wait, and sleeps on.

use std::sync::atomic::AtomicI32;
use std::sync::atomic::Ordering::Relaxed;

/// How long, in nanoseconds, a waiter rests that cannot sleep until told.
const REST: i64 = 1_000_000;

/// How a sleep in the kernel ended.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Slept {
    /// A signal came, or there was no need to sleep.
    Woken,
    /// The kernel says that the limit ran out. That alone proves nothing: it
    /// may say so too when it did not sleep.
    RanOut,
    /// It could not sleep.
    Refused,
}

/// What the kernel does for a thread that waits.
pub trait Arbiter {
    /// Sleeps if `word` is below `value`, for at most `limit` nanoseconds.
    ///
    /// No signal comes between the look and the sleep.
    fn sleep_below(&self, word: &AtomicI32, value: i32, limit: Option<i64>) -> Slept;
    /// Wakes `count` threads that sleep on `word`, all if negative.
    fn signal(&self, word: &AtomicI32, count: i32);
    /// Sleeps for `nanoseconds`.
    fn rest(&self, nanoseconds: i64);
}

/// How far the clock can lag, in nanoseconds: it counts whole milliseconds.
const CLOCK_STEP: i64 = 1_000_000;

/// A time by the clock.
#[derive(Clone, Copy)]
pub struct Moment {
    pub seconds: i64,
    pub nanoseconds: i64,
}

impl Moment {
    /// Nanoseconds from here to `end`; none once it has passed.
    pub fn until(self, end: Moment) -> i64 {
        end.seconds
            .saturating_sub(self.seconds)
            .saturating_mul(1_000_000_000)
            .saturating_add(end.nanoseconds)
            .saturating_sub(self.nanoseconds)
            .max(0)
    }

    /// Whether `end` may have passed, for all that the clock tells.
    pub fn may_be_past(self, end: Moment) -> bool {
        self.until(end) < CLOCK_STEP
    }
}

/// All zeros is a variable that nobody waits on.
///
/// `Relaxed` is enough for both: the mutex puts a waiter's steps and the change
/// it waits for in order, and the kernel's calls hold a barrier of their own.
#[derive(Default)]
#[repr(C)]
pub struct Cond {
    /// Each notify raises it, so a waiter not yet asleep stays awake.
    pub number: AtomicI32,
    /// Changes only with the mutex held.
    pub waiters: AtomicI32,
}

impl Cond {
    /// Wakes `count` waiters, all if negative.
    pub fn notify(&self, arbiter: &impl Arbiter, count: i32) {
        // The mutex is held for a change, or taken once after it: who waits later
        // sees the change, and needs no wake.
        if self.waiters.load(Relaxed) == 0 {
            return;
        }
        // The highest number stays: a waiter would sleep through a lower one.
        let _ = self.number.try_update(Relaxed, Relaxed, |number| number.checked_add(1));
        arbiter.signal(&self.number, count);
    }

    /// Called with the mutex held; true when the kernel says that `limit`
    /// nanoseconds ran out.
    pub fn wait(&self, arbiter: &impl Arbiter, limit: Option<i64>, unlock: impl FnOnce(), lock: impl FnOnce()) -> bool {
        let seen = self.number.load(Relaxed);
        self.waiters.store(self.waiters.load(Relaxed) + 1, Relaxed);
        unlock();
        // Nothing is above the highest number.
        let slept = seen.checked_add(1).map_or(Slept::Refused, |next| arbiter.sleep_below(&self.number, next, limit));
        let has_run_out = if slept == Slept::Refused {
            // Its caller looks again soon, but never without a pause.
            let rest = limit.map_or(REST, |limit| limit.min(REST));
            arbiter.rest(rest);
            limit == Some(rest)
        } else {
            slept == Slept::RanOut
        };
        lock();
        let left = self.waiters.load(Relaxed) - 1;
        if left == 0 {
            // No waiter is left who saw a higher number.
            self.number.store(0, Relaxed);
        }
        self.waiters.store(left, Relaxed);
        has_run_out
    }
}
