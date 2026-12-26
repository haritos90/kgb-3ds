//! A stand-in for the kernel, and libctru's variable over it.

use std::cell::RefCell;
use std::hint;
use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{self, ThreadId};
use std::time::Duration;

use server::lock::{CondvarExt, LockExt};

use super::cond::{Arbiter, Cond, Slept};

/// A condition variable under test.
pub trait Variable: Default + Sync {
    fn wait(&self, arbiter: &impl Arbiter, limit: Option<i64>, unlock: impl FnOnce(), lock: impl FnOnce()) -> bool;
    fn notify(&self, arbiter: &impl Arbiter, count: i32);
}

impl Variable for Cond {
    fn wait(&self, arbiter: &impl Arbiter, limit: Option<i64>, unlock: impl FnOnce(), lock: impl FnOnce()) -> bool {
        self.wait(arbiter, limit, unlock, lock)
    }

    fn notify(&self, arbiter: &impl Arbiter, count: i32) {
        self.notify(arbiter, count);
    }
}

/// libctru's `CondVar`, step by step as in its `synchronization.c`.
#[derive(Default)]
pub struct Counter(AtomicI32);

impl Counter {
    /// `CondVar_EndWait`: counts out `count`; whether anybody was counted.
    fn end_wait(&self, count: i32) -> bool {
        let raised = |value: i32| match value {
            0.. => value,
            _ if count < 0 || value > -count => 0,
            _ => value + count,
        };
        self.0.update(Ordering::SeqCst, Ordering::SeqCst, raised) < 0
    }
}

impl Variable for Counter {
    fn wait(&self, arbiter: &impl Arbiter, limit: Option<i64>, unlock: impl FnOnce(), lock: impl FnOnce()) -> bool {
        self.0.fetch_sub(1, Ordering::SeqCst);
        unlock();
        let has_run_out = arbiter.sleep_below(&self.0, 0, limit) == Slept::RanOut && self.end_wait(1);
        lock();
        has_run_out
    }

    fn notify(&self, arbiter: &impl Arbiter, count: i32) {
        if self.end_wait(count) {
            arbiter.signal(&self.0, count);
        }
    }
}

/// Waits with `mutex` held by `held`, as `pthread_cond_wait` does.
pub fn wait<'a, T>(
    variable: &impl Variable,
    arbiter: &impl Arbiter,
    limit: Option<i64>,
    mutex: &'a Mutex<T>,
    held: MutexGuard<'a, T>,
) -> (MutexGuard<'a, T>, bool) {
    let held = RefCell::new(Some(held));
    let has_run_out = variable.wait(arbiter, limit, || drop(held.take()), || drop(held.replace(Some(mutex.locked()))));
    (held.into_inner().unwrap(), has_run_out)
}

/// Whom a signal for one wakes; the console's is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Picks {
    #[default]
    Oldest,
    Newest,
    /// Another place in the line each time.
    Varying,
}

/// Of so many calls the kernel may refuse one.
const REFUSED_EVERY: usize = 5;

/// What a wait is told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answers {
    /// Whether it was woken or its limit ran out.
    #[default]
    Truly,
    /// That its limit ran out, always.
    RanOut,
    /// Now and then that it cannot sleep.
    Refused,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Asleep,
    Woken,
    RanOut,
}

struct Sleeper {
    who: ThreadId,
    /// The word it sleeps on.
    at: usize,
    stands: Stands,
}

#[derive(Default)]
struct Sleepers {
    all: Vec<Sleeper>,
    /// Nobody sleeps any more.
    is_closed: bool,
}

impl Sleepers {
    fn of(&mut self, who: ThreadId) -> Option<&mut Sleeper> {
        self.all.iter_mut().find(|sleeper| sleeper.who == who)
    }

    fn is_asleep(&mut self, who: ThreadId) -> bool {
        self.of(who).is_some_and(|sleeper| sleeper.stands == Stands::Asleep)
    }
}

/// One lock makes the look and the sleep one step.
#[derive(Default)]
pub struct Kernel {
    picks: Picks,
    answers: Answers,
    /// Its calls so far, which make each dawdle differently.
    calls: AtomicUsize,
    sleepers: Mutex<Sleepers>,
    changed: Condvar,
}

impl Kernel {
    pub fn of(picks: Picks, answers: Answers) -> Kernel {
        Kernel { picks, answers, ..Kernel::default() }
    }

    /// Lets other threads in between two steps, or not.
    fn dawdle(&self) {
        let call = self.calls.fetch_add(1, Ordering::Relaxed);
        (0..call * 7 % 11 * 100).for_each(|_| hint::spin_loop());
    }

    /// Sleeps like the kernel; `is_asleep` runs once signals reach it.
    pub fn sleep(&self, word: &AtomicI32, value: i32, limit: Option<Duration>, is_asleep: impl FnOnce()) -> Slept {
        let mut sleepers = self.sleepers.locked();
        if sleepers.is_closed || word.load(Ordering::Relaxed) >= value {
            return Slept::Woken;
        }
        let who = thread::current().id();
        sleepers.all.push(Sleeper { who, at: ptr::from_ref(word).addr(), stands: Stands::Asleep });
        is_asleep();
        if let Some(limit) = limit {
            sleepers = self.changed.wait_timeout_while_locked(sleepers, limit, |sleepers| sleepers.is_asleep(who));
        } else {
            while sleepers.is_asleep(who) {
                sleepers = self.changed.wait_locked(sleepers);
            }
        }
        let was_woken = sleepers.of(who).is_some_and(|sleeper| sleeper.stands == Stands::Woken);
        sleepers.all.retain(|sleeper| sleeper.who != who);
        if was_woken { Slept::Woken } else { Slept::RanOut }
    }

    /// Ends the sleep of `who`, as its limit does.
    pub fn run_out(&self, who: ThreadId) {
        let mut sleepers = self.sleepers.locked();
        assert!(sleepers.is_asleep(who), "only a sleeper's time runs out");
        sleepers.of(who).unwrap().stands = Stands::RanOut;
        self.changed.notify_all();
    }

    pub fn is_asleep(&self, who: ThreadId) -> bool {
        self.sleepers.locked().is_asleep(who)
    }

    /// Wakes everybody for good.
    pub fn close(&self) {
        let mut sleepers = self.sleepers.locked();
        sleepers.is_closed = true;
        sleepers.all.iter_mut().for_each(|sleeper| sleeper.stands = Stands::Woken);
        self.changed.notify_all();
    }
}

impl Arbiter for Kernel {
    fn sleep_below(&self, word: &AtomicI32, value: i32, limit: Option<i64>) -> Slept {
        self.dawdle();
        let calls = self.calls.load(Ordering::Relaxed);
        if self.answers == Answers::Refused && calls.is_multiple_of(REFUSED_EVERY) {
            return Slept::Refused;
        }
        let slept = self.sleep(word, value, limit.map(|limit| Duration::from_nanos(limit.unsigned_abs())), || {});
        self.dawdle();
        if limit.is_some() && self.answers == Answers::RanOut { Slept::RanOut } else { slept }
    }

    fn signal(&self, word: &AtomicI32, count: i32) {
        self.dawdle();
        let at = ptr::from_ref(word).addr();
        let mut sleepers = self.sleepers.locked();
        let is_here = |sleeper: &&mut Sleeper| sleeper.at == at && sleeper.stands == Stands::Asleep;
        let mut here: Vec<&mut Sleeper> = sleepers.all.iter_mut().filter(is_here).collect();
        let length = here.len();
        match self.picks {
            Picks::Oldest => {}
            Picks::Newest => here.reverse(),
            Picks::Varying => here.rotate_left(self.calls.load(Ordering::Relaxed).checked_rem(length).unwrap_or(0)),
        }
        let most = usize::try_from(count).unwrap_or(usize::MAX);
        here.into_iter().take(most).for_each(|sleeper| sleeper.stands = Stands::Woken);
        self.changed.notify_all();
    }

    fn rest(&self, _nanoseconds: i64) {
        thread::yield_now();
    }
}
