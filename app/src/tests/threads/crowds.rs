//! Many threads on one variable, none left asleep.

use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::thread;

use server::lock::LockExt;

use super::cond::Cond;
use super::kernel::{Answers, Kernel, Picks, wait};
use crate::tests::wait_until;

const ALL: i32 = -1;
const MOST_WAITERS: usize = 6;
/// Pieces of work each crowd is given.
const PIECES: usize = 300;
/// Nanoseconds; so short that limits run out all the time.
const LIMITS: [i64; 3] = [0, 20_000, 300_000];

/// Which of a crowd's waiters have a limit.
#[derive(Clone, Copy, Debug)]
enum Timed {
    Nobody,
    EverySecond,
    Everybody,
}

/// How one crowd is made up.
#[derive(Clone, Copy, Debug)]
struct Crowd {
    waiters: usize,
    timed: Timed,
    /// How many each notify wakes, all if negative.
    count: i32,
    picks: Picks,
    answers: Answers,
    /// Notifies before it unlocks.
    is_under_lock: bool,
}

impl Crowd {
    fn is_timed(self, waiter: usize) -> bool {
        match self.timed {
            Timed::Nobody => false,
            Timed::EverySecond => waiter % 2 == 1,
            Timed::Everybody => true,
        }
    }

    /// Kinds of work; one wake must suit whoever gets it.
    fn kinds(self) -> usize {
        if self.count == ALL { self.waiters.min(2) } else { 1 }
    }
}

#[derive(Default)]
struct Work {
    /// Pieces waiting, by kind.
    pieces: [usize; 2],
    is_over: bool,
}

/// What the threads of one crowd share.
struct Shared<'a> {
    variable: &'a Cond,
    kernel: Kernel,
    work: Mutex<Work>,
    taken: AtomicUsize,
}

/// Lets every thread end, also after a failed test.
struct Release<'a, 'b>(&'a Shared<'b>);

impl Drop for Release<'_, '_> {
    fn drop(&mut self) {
        self.0.work.locked().is_over = true;
        if thread::panicking() {
            self.0.kernel.close();
        }
        self.0.variable.notify(&self.0.kernel, ALL);
    }
}

impl Shared<'_> {
    /// Takes pieces of `kind` until there will be no more.
    fn take(&self, kind: usize, is_timed: bool) {
        let mut limits = LIMITS.into_iter().cycle();
        let mut work = self.work.locked();
        loop {
            if work.pieces[kind] > 0 {
                work.pieces[kind] -= 1;
                self.taken.fetch_add(1, Ordering::Relaxed);
            } else if work.is_over {
                return;
            } else {
                let limit = limits.next().filter(|_| is_timed);
                work = wait(self.variable, &self.kernel, limit, &self.work, work).0;
            }
        }
    }

    /// Adds half the pieces, while fewer than `room` wait.
    fn add(&self, kind: usize, room: usize, crowd: Crowd) {
        for _ in 0..PIECES / 2 {
            let mut work = self.work.locked();
            while work.pieces[kind] >= room && !work.is_over {
                drop(work);
                thread::yield_now();
                work = self.work.locked();
            }
            work.pieces[kind] += 1;
            if crowd.is_under_lock {
                self.variable.notify(&self.kernel, crowd.count);
            } else {
                drop(work);
                self.variable.notify(&self.kernel, crowd.count);
            }
        }
    }
}

/// Runs `crowd` over `variable` until every piece is taken.
#[expect(clippy::disallowed_methods, reason = "host test runs a crowd of threads")]
fn run(variable: &Cond, crowd: Crowd) {
    let (kernel, work, taken) = (Kernel::of(crowd.picks, crowd.answers), Mutex::default(), AtomicUsize::new(0));
    let shared = &Shared { variable, kernel, work, taken };
    thread::scope(|scope| {
        let _release = Release(shared);
        for at in 0..crowd.waiters {
            scope.spawn(move || shared.take(at % crowd.kinds(), crowd.is_timed(at)));
        }
        for (at, room) in [1, crowd.waiters].into_iter().enumerate() {
            scope.spawn(move || shared.add(at % crowd.kinds(), room, crowd));
        }
        let is_done = || shared.taken.load(Ordering::Relaxed) == PIECES;
        wait_until(is_done, &format!("work lies while who takes it sleeps: {crowd:?}"));
    });
}

/// Every way to make up a crowd.
fn crowds() -> impl Iterator<Item = Crowd> {
    let timed = [
        (Timed::Nobody, Answers::Truly),
        (Timed::EverySecond, Answers::Truly),
        (Timed::EverySecond, Answers::Refused),
        (Timed::Everybody, Answers::Truly),
        (Timed::Everybody, Answers::RanOut),
    ];
    let kinds = (1..=MOST_WAITERS).flat_map(move |waiters| timed.map(|(timed, answers)| (waiters, timed, answers)));
    let picked = kinds.flat_map(|kind| [Picks::Oldest, Picks::Newest, Picks::Varying].map(|picks| (kind, picks)));
    let told = picked.flat_map(|picked| [1, ALL].map(|count| (picked, count)));
    told.flat_map(|(((waiters, timed, answers), picks), count)| {
        [false, true].map(|is_under_lock| Crowd { waiters, timed, count, picks, answers, is_under_lock })
    })
}

/// The number and the waiters once one more has waited.
fn settled(variable: &Cond) -> (i32, i32) {
    let nothing = Mutex::new(());
    // A late notify may raise it after the last waiter.
    drop(wait(variable, &Kernel::default(), Some(0), &nothing, nothing.locked()));
    (variable.number.load(Ordering::Relaxed), variable.waiters.load(Ordering::Relaxed))
}

#[test]
fn every_crowd_takes_all_its_work_and_leaves_nothing_behind() {
    for crowd in crowds() {
        let variable = Cond::default();
        run(&variable, crowd);
        assert_eq!(settled(&variable), (0, 0), "{crowd:?}");
    }
}

#[test]
fn crowds_pass_the_highest_number_and_stay_there() {
    for crowd in crowds().filter(|crowd| crowd.waiters % 2 == 1) {
        // One more waiter, who never leaves, keeps the number.
        let variable = Cond { number: AtomicI32::new(i32::MAX - 100), waiters: AtomicI32::new(1) };
        run(&variable, crowd);
        assert_eq!(settled(&variable), (i32::MAX, 1), "{crowd:?}");
    }
}

const EMPTY: i32 = 0;
const PARKED: i32 = 1;
const NOTIFIED: i32 = 2;

/// One thread's parking place, as the standard library makes it.
#[derive(Default)]
struct Parker {
    state: AtomicI32,
    lock: Mutex<()>,
    variable: Cond,
    kernel: Kernel,
}

impl Parker {
    fn change(&self, from: i32, to: i32) -> bool {
        self.state.compare_exchange(from, to, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    fn park(&self) {
        if self.change(NOTIFIED, EMPTY) {
            return;
        }
        let mut held = self.lock.locked();
        if !self.change(EMPTY, PARKED) {
            self.state.swap(EMPTY, Ordering::Acquire);
            return;
        }
        loop {
            held = wait(&self.variable, &self.kernel, None, &self.lock, held).0;
            if self.change(NOTIFIED, EMPTY) {
                return;
            }
        }
    }

    /// Changes the state without the lock, then takes it once.
    fn unpark(&self) {
        if self.state.swap(NOTIFIED, Ordering::Release) == PARKED {
            drop(self.lock.locked());
            self.variable.notify(&self.kernel, 1);
        }
    }
}

/// Ends the parked thread and its wakers, also after failure.
struct Unpark<'a>(&'a Parker, &'a AtomicUsize);

impl Drop for Unpark<'_> {
    fn drop(&mut self) {
        self.1.store(usize::MAX / 2, Ordering::Release);
        self.0.kernel.close();
        self.0.state.store(NOTIFIED, Ordering::Release);
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test runs threads that park")]
fn a_thread_that_parks_is_always_unparked() {
    const ROUNDS: usize = 10_000;
    let (parker, turn) = (&Parker::default(), &AtomicUsize::new(0));
    thread::scope(|scope| {
        let _unpark = Unpark(parker, turn);
        scope.spawn(move || {
            while turn.load(Ordering::Relaxed) < ROUNDS {
                parker.park();
                turn.fetch_add(1, Ordering::Release);
            }
        });
        for first in 0..2 {
            scope.spawn(move || {
                for at in (first..ROUNDS).step_by(2) {
                    while turn.load(Ordering::Acquire) < at {
                        thread::yield_now();
                    }
                    parker.unpark();
                }
            });
        }
        wait_until(|| turn.load(Ordering::Acquire) == ROUNDS, "a parked thread sleeps on");
    });
    assert_eq!(settled(&parker.variable), (0, 0));
}
