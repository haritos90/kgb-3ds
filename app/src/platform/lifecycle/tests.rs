use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

use super::*;
use crate::tests::WAIT;

/// A service nobody waits for in vain.
fn service() -> Lifecycle {
    Lifecycle::here(WAIT)
}

#[test]
fn nothing_opens_while_home_or_sleep_has_the_console() {
    let service = service();
    assert_eq!(service.open_if_here(|| 1), Some(1));
    service.suspend(|_| {});
    assert_eq!(service.open_if_here(|| 1), None);
    // Sleep behind HOME, and the app back from both.
    service.suspend(|_| {});
    service.resume();
    assert_eq!(service.open_if_here(|| 1), Some(1));
    service.close();
    service.resume();
    assert_eq!(service.open_if_here(|| 1), None, "a closing app opens nothing");
    assert_eq!(service.open_when_back(|| 1), None);
}

#[test]
fn no_change_holds_the_lock_or_meets_another() {
    let service = service();
    let is_free = || service.state.try_locked().is_some();
    assert_eq!(service.open_if_here(|| (is_free(), service.open_if_here(|| 1))), Some((true, None)));
    assert_eq!(service.open_when_back(is_free), Some(true));
    service.close_when_back(|| assert!(is_free()));
    assert!(service.suspend(|is_late| !is_late && is_free()));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn home_waits_for_a_service_that_opens_or_closes() {
    let (service, is_done) = (service(), AtomicBool::new(false));
    let (begins, begun) = channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            service.close_when_back(|| {
                begins.send(()).unwrap();
                let failing = Instant::now() + WAIT;
                while service.is_here() && Instant::now() < failing {
                    thread::yield_now();
                }
                is_done.store(true, Ordering::Release);
            });
        });
        begun.recv().unwrap();
        assert!(service.suspend(|is_late| !is_late && is_done.load(Ordering::Acquire)));
    });
}

/// Runs `check` while an opening hangs, which ends afterwards.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn while_an_opening_hangs(check: impl FnOnce(&Lifecycle)) -> Option<Held> {
    let service = &Lifecycle::here(Duration::ZERO);
    let ((begins, begun), (frees, freed)) = (channel(), channel());
    thread::scope(|scope| {
        let opening = scope.spawn(move || {
            service.open_when_back(|| {
                begins.send(()).unwrap();
                hang(&freed);
                Held
            })
        });
        begun.recv().unwrap();
        check(service);
        assert!(service.state.locked().change == Change::Late);
        frees.send(()).unwrap();
        while service.state.locked().change != Change::Over {
            thread::yield_now();
        }
        if service.state.locked().stage == Stage::Away {
            let is_used = (0..1000).any(|_| {
                thread::yield_now();
                opening.is_finished()
            });
            assert!(!is_used, "handed on behind HOME");
            service.resume();
        }
        opening.join().unwrap()
    })
}

/// Hangs until freed, or until a waiting hook has failed.
fn hang(freed: &Receiver<()>) {
    freed.recv_timeout(WAIT).unwrap();
}

/// Counts what was opened and closed again.
static CLOSED: AtomicU32 = AtomicU32::new(0);

#[derive(Debug)]
struct Held;

impl Drop for Held {
    fn drop(&mut self) {
        CLOSED.fetch_add(1, Ordering::AcqRel);
    }
}

#[test]
fn no_hook_and_no_exit_waits_for_a_change_that_never_ends() {
    let is_late = |service: &Lifecycle| service.suspend(|is_late| is_late);
    // HOME, and then sleep behind it.
    let opened = while_an_opening_hangs(|service| {
        assert!(is_late(service) && is_late(service));
        assert!(!service.is_here(), "the opening may ask before it starts anything");
        assert_eq!(service.open_if_here(|| 1), None);
    });
    assert!(opened.is_some(), "it is used once back");
    // Back before the change ended: nothing opens beside it.
    let opened = while_an_opening_hangs(|service| {
        assert!(is_late(service));
        service.resume();
        assert_eq!(service.open_if_here(|| 1), None);
    });
    assert!(opened.is_some());
    drop(opened);
    let closed = CLOSED.load(Ordering::Acquire);
    assert!(while_an_opening_hangs(Lifecycle::close).is_none());
    assert_eq!(CLOSED.load(Ordering::Acquire), closed + 1, "opened too late, it is closed again");
}

#[test]
fn a_change_that_was_late_once_is_waited_for_no_more() {
    assert_eq!([Change::Over, Change::Runs, Change::Late].map(Change::is_awaited), [false, true, false]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn an_end_that_was_late_once_is_waited_for_no_more() {
    let ending = Ending::awaited();
    assert!(!ending.comes_within(Duration::ZERO));
    let (tells, told) = channel();
    let is_over = thread::scope(|scope| {
        scope.spawn(|| tells.send(ending.comes_within(WAIT * 2)).unwrap());
        let is_over = told.recv_timeout(WAIT);
        ending.came();
        is_over
    });
    assert_eq!(is_over, Ok(false), "HOME, sleep and exit wait for it again");
    assert!(ending.comes_within(Duration::ZERO), "it has let everything go");
    assert!(Ending::past().comes_within(Duration::ZERO));
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn an_end_is_waited_for_until_it_comes() {
    let ending = Ending::awaited();
    thread::scope(|scope| {
        let waiting = scope.spawn(|| ending.comes_within(WAIT));
        ending.came();
        assert!(waiting.join().unwrap());
    });
}

/// Whether what waited while away was opened, once `back` ran.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn opens_after(back: fn(&Lifecycle)) -> bool {
    let (service, is_back) = (service(), AtomicBool::new(false));
    let (asks, asked) = channel();
    service.suspend(|_| {});
    thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            asks.send(()).unwrap();
            let opened = service.open_when_back(|| assert!(is_back.load(Ordering::Acquire), "it ran while away"));
            service.close_when_back(|| assert!(is_back.load(Ordering::Acquire)));
            opened.is_some()
        });
        asked.recv().unwrap();
        is_back.store(true, Ordering::Release);
        back(&service);
        waiting.join().unwrap()
    })
}

#[test]
fn what_waits_goes_on_when_back_and_when_the_app_closes() {
    assert!(opens_after(Lifecycle::resume));
    assert!(!opens_after(Lifecycle::close));
}
