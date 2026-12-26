//! Lost wakes, one step at a time, for both variables.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, Scope, ThreadId};

use server::lock::LockExt;

use super::cond::{Arbiter, Cond, Slept};
use super::kernel::{Counter, Kernel, Variable, wait};
use crate::tests::PATIENCE;

const ALL: i32 = -1;

/// What a thread does next, or has just done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Point {
    /// Registered and unlocked, it is about to ask the kernel.
    Asks,
    Sleeps,
    /// Its time ran out in the kernel.
    RanOut,
    /// The variable is changed; the kernel's signal comes next.
    Signals,
    /// It found what it waited for.
    Takes,
    Ended,
}

/// The kernel as one thread meets it, stopped before steps.
struct Held<'a> {
    kernel: &'a Kernel,
    told: Sender<Point>,
    goes: Receiver<()>,
}

impl Held<'_> {
    fn tell(&self, point: Point) {
        // The test may be over.
        let _ = self.told.send(point);
    }

    /// Stops until let go, or until the test ends.
    fn stop(&self, point: Point) {
        self.tell(point);
        let _ = self.goes.recv();
    }
}

impl Arbiter for Held<'_> {
    fn sleep_below(&self, word: &AtomicI32, value: i32, _limit: Option<i64>) -> Slept {
        self.stop(Point::Asks);
        // Only the test lets a limit run out.
        let slept = self.kernel.sleep(word, value, None, || self.tell(Point::Sleeps));
        if slept == Slept::RanOut {
            self.stop(Point::RanOut);
        }
        slept
    }

    fn signal(&self, word: &AtomicI32, count: i32) {
        self.stop(Point::Signals);
        self.kernel.signal(word, count);
    }

    fn rest(&self, _nanoseconds: i64) {}
}

/// A thread the test moves.
struct Actor {
    who: ThreadId,
    points: Receiver<Point>,
    go: Sender<()>,
}

impl Actor {
    /// The next point it comes to.
    #[track_caller]
    fn comes_to(&self) -> Point {
        self.points.recv_timeout(PATIENCE).expect("it moves on")
    }

    #[track_caller]
    fn is_at(&self, point: Point) {
        assert_eq!(self.comes_to(), point);
    }

    /// Lets it go; where it comes next.
    #[track_caller]
    fn goes_to(&self) -> Point {
        self.go.send(()).unwrap();
        self.comes_to()
    }

    #[track_caller]
    fn goes_on_to(&self, points: &[Point]) {
        self.go.send(()).unwrap();
        points.iter().for_each(|point| self.is_at(*point));
    }
}

/// Two kinds of work under one mutex, with one variable.
#[derive(Default)]
struct Rig<V> {
    variable: V,
    kernel: Kernel,
    work: Mutex<[usize; 2]>,
}

/// Lets every thread end, whatever became of the test.
struct Release<'a, V>(&'a Rig<V>);

impl<V> Drop for Release<'_, V> {
    fn drop(&mut self) {
        *self.0.work.locked() = [100; 2];
        self.0.kernel.close();
    }
}

impl<V: Variable> Rig<V> {
    #[expect(clippy::disallowed_methods, reason = "host test runs each part on a thread")]
    fn start<'s>(&'s self, scope: &'s Scope<'s, '_>, part: impl FnOnce(&Held<'s>) + Send + 's) -> Actor {
        let ((told, points), (go, goes)) = (mpsc::channel(), mpsc::channel());
        let thread = scope.spawn(move || {
            let held = Held { kernel: &self.kernel, told, goes };
            part(&held);
            held.tell(Point::Ended);
        });
        Actor { who: thread.thread().id(), points, go }
    }

    /// Takes `times` pieces of `kind`, waiting for each.
    fn taker<'s>(&'s self, scope: &'s Scope<'s, '_>, kind: usize, times: usize, limit: Option<i64>) -> Actor {
        self.start(scope, move |held| {
            for _ in 0..times {
                let mut work = self.work.locked();
                while work[kind] == 0 {
                    work = wait(&self.variable, held, limit, &self.work, work).0;
                }
                work[kind] -= 1;
                held.tell(Point::Takes);
            }
        })
    }

    /// Adds a piece of `kind`, unlocks, then notifies `count`.
    fn adder<'s>(&'s self, scope: &'s Scope<'s, '_>, kind: usize, count: i32) -> Actor {
        self.start(scope, move |held| {
            self.work.locked()[kind] += 1;
            self.variable.notify(held, count);
        })
    }

    /// Adds a piece of `kind`; whether the kernel was called.
    fn adds<'s>(&'s self, scope: &'s Scope<'s, '_>, kind: usize, count: i32) -> bool {
        let adder = self.adder(scope, kind, count);
        let is_signalled = adder.comes_to() == Point::Signals;
        if is_signalled {
            adder.goes_on_to(&[Point::Ended]);
        }
        is_signalled
    }
}

/// Runs `steps`, and says whether a wake was lost.
fn loses<V: Variable>(steps: impl for<'s> FnOnce(&'s Rig<V>, &'s Scope<'s, '_>) -> bool) -> bool {
    let rig = Rig::default();
    thread::scope(|scope| {
        // The rig outlives the scope, its threads end first.
        let rig: &Rig<V> = &rig;
        let _release = Release(rig);
        steps(rig, scope)
    })
}

/// One told before it slept; then another starts to wait.
fn a_second_waiter<'s, V: Variable>(rig: &'s Rig<V>, scope: &'s Scope<'s, '_>, count: i32) -> bool {
    let told = rig.taker(scope, 0, 1, None);
    told.is_at(Point::Asks);
    assert!(rig.adds(scope, 0, count));
    let second = rig.taker(scope, 1, 1, None);
    second.is_at(Point::Asks);
    told.goes_to() == Point::Sleeps
}

#[test]
fn a_second_waiter_puts_nobody_to_sleep_who_was_told() {
    for count in [1, ALL] {
        assert!(!loses::<Cond>(|rig, scope| a_second_waiter(rig, scope, count)), "{count}");
        assert!(loses::<Counter>(|rig, scope| a_second_waiter(rig, scope, count)), "{count}");
    }
}

/// Two about to sleep, and a piece for one.
fn two_about_to_sleep<'s, V: Variable>(rig: &'s Rig<V>, scope: &'s Scope<'s, '_>) -> bool {
    let takers = [(); 2].map(|()| rig.taker(scope, 0, 1, None));
    takers.iter().for_each(|taker| taker.is_at(Point::Asks));
    assert!(rig.adds(scope, 0, 1));
    takers.iter().all(|taker| taker.goes_to() == Point::Sleeps)
}

#[test]
fn one_of_two_about_to_sleep_takes_the_work() {
    assert!(!loses::<Cond>(two_about_to_sleep));
    assert!(loses::<Counter>(two_about_to_sleep));
}

/// A signal that comes once its waiter waits again.
fn a_late_signal<'s, V: Variable>(rig: &'s Rig<V>, scope: &'s Scope<'s, '_>) -> bool {
    let taker = rig.taker(scope, 0, 2, None);
    taker.is_at(Point::Asks);
    let late = rig.adder(scope, 0, 1);
    late.is_at(Point::Signals);
    taker.goes_on_to(&[Point::Takes, Point::Asks]);
    assert_eq!(taker.goes_to(), Point::Sleeps);
    late.goes_on_to(&[Point::Ended]);
    // Woken for nothing, it waits a third time.
    taker.is_at(Point::Asks);
    assert!(rig.adds(scope, 0, 1));
    taker.goes_to() == Point::Sleeps
}

#[test]
fn a_late_signal_costs_no_later_wake() {
    assert!(!loses::<Cond>(a_late_signal));
    assert!(loses::<Counter>(a_late_signal));
}

/// A limit runs out as all are told; another waits.
fn a_limit_that_ran_out<'s, V: Variable>(rig: &'s Rig<V>, scope: &'s Scope<'s, '_>) -> bool {
    let timed = rig.taker(scope, 0, 1, Some(1));
    timed.is_at(Point::Asks);
    assert_eq!(timed.goes_to(), Point::Sleeps);
    rig.kernel.run_out(timed.who);
    timed.is_at(Point::RanOut);
    assert!(rig.adds(scope, 0, ALL));
    let other = rig.taker(scope, 1, 1, None);
    other.is_at(Point::Asks);
    assert_eq!(other.goes_to(), Point::Sleeps);
    timed.goes_on_to(&[Point::Takes, Point::Ended]);
    if rig.adds(scope, 1, ALL) {
        other.is_at(Point::Takes);
        return false;
    }
    rig.kernel.is_asleep(other.who)
}

#[test]
fn a_limit_that_ran_out_leaves_no_other_waiter_deaf() {
    assert!(!loses::<Cond>(a_limit_that_ran_out));
    assert!(loses::<Counter>(a_limit_that_ran_out));
}

#[test]
fn a_notify_that_finds_nobody_calls_no_kernel() {
    let asks_nothing = |rig: &Rig<Cond>| rig.variable.number.load(Relaxed) == 0;
    let is_called = loses::<Cond>(|rig, scope| {
        let is_called = |count| rig.adds(scope, 0, count);
        let before = is_called(1) || is_called(ALL);
        let taker = rig.taker(scope, 1, 1, None);
        taker.is_at(Point::Asks);
        assert!(rig.adds(scope, 1, 1));
        taker.goes_on_to(&[Point::Takes, Point::Ended]);
        before || is_called(1) || is_called(ALL) || !asks_nothing(rig)
    });
    assert!(!is_called);
}

/// Notes each rest and refuses every sleep.
#[derive(Default)]
struct Refuses {
    asked: Cell<usize>,
    rests: RefCell<Vec<i64>>,
}

impl Arbiter for Refuses {
    fn sleep_below(&self, _word: &AtomicI32, _value: i32, _limit: Option<i64>) -> Slept {
        self.asked.update(|asked| asked + 1);
        Slept::Refused
    }

    fn signal(&self, _word: &AtomicI32, _count: i32) {}

    fn rest(&self, nanoseconds: i64) {
        self.rests.borrow_mut().push(nanoseconds);
    }
}

impl Refuses {
    /// Waits on `variable` with each limit; each wait rests once.
    fn rests_once_a_wait(&self, variable: &Cond) {
        let limits = [None, Some(0), Some(500), Some(1_000_000), Some(1_000_001)];
        let has_run_out = limits.map(|limit| variable.wait(self, limit, || {}, || {}));
        assert_eq!(has_run_out, [false, true, true, true, false]);
        assert_eq!(self.rests.take(), [1_000_000, 0, 500, 1_000_000, 1_000_000]);
    }
}

fn words(variable: &Cond) -> (i32, i32) {
    (variable.number.load(Relaxed), variable.waiters.load(Relaxed))
}

#[test]
fn a_waiter_the_kernel_refuses_rests_and_looks_again() {
    let (refuses, variable) = (Refuses::default(), Cond::default());
    refuses.rests_once_a_wait(&variable);
    assert_eq!((refuses.asked.get(), words(&variable)), (5, (0, 0)));
}

#[test]
fn a_waiter_at_the_highest_number_rests_and_looks_again() {
    let refuses = Refuses::default();
    // Another one waits throughout, so the number stays.
    let variable = Cond { number: AtomicI32::new(i32::MAX - 1), waiters: AtomicI32::new(1) };
    for _ in 0..3 {
        variable.notify(&refuses, 1);
        assert_eq!(words(&variable), (i32::MAX, 1));
    }
    refuses.rests_once_a_wait(&variable);
    assert_eq!((refuses.asked.get(), words(&variable)), (0, (i32::MAX, 1)));
    // The last one that leaves begins the count again.
    variable.waiters.store(0, Relaxed);
    assert!(!variable.wait(&refuses, None, || {}, || {}));
    assert_eq!(words(&variable), (0, 0));
}
