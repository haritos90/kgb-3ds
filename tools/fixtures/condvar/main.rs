//! The thread library's waits and locks over calls that are only written down.

mod cond;
mod condvar;
mod mutex;
mod rwlock;

use std::ptr;

use condvar::*;
use ctru_sys::{TRY, WAIT, calls};
use libc::{CLOCK, CLOCK_READS, EBUSY, ETIMEDOUT};
use rwlock::*;

/// 1000 s, in microseconds.
const START: i64 = 1_000_000_000;
/// The kernel's answer when a limit ran out.
const RAN_OUT: i32 = 0x0940_1BFE;

/// A kernel's refusal of a handle.
const REFUSED: i32 = 0xD8E0_07F7_u32 as i32;

/// A mutex of `kind`, free.
fn mutex_of(kind: i32) -> libc::pthread_mutex_t {
    let mut mutex = libc::pthread_mutex_t([0xA5; 40]);
    let mut attributes = libc::pthread_mutexattr_t([0xA5; 4]);
    unsafe {
        mutex::pthread_mutexattr_settype(&mut attributes, kind);
        mutex::pthread_mutex_init(&mut mutex, &attributes);
    }
    calls();
    mutex
}

/// A variable made in memory that was used before.
fn variable() -> libc::pthread_cond_t {
    let mut cond = libc::pthread_cond_t([0xA5; 48]);
    unsafe { pthread_cond_init(&mut cond, ptr::null()) };
    cond
}

/// Waits until 3 ms past the start; its answer, calls and clock reads.
fn timed_wait(result: i32, takes: i64) -> (i32, Vec<String>, u32) {
    let (mut cond, mut mutex) = (variable(), mutex_of(libc::PTHREAD_MUTEX_NORMAL));
    let until = libc::timespec { tv_sec: 1000, tv_nsec: 3_000_000 };
    CLOCK.set(START + 500);
    CLOCK_READS.set(0);
    WAIT.set((result, takes));
    let answer = unsafe { pthread_cond_timedwait(&mut cond, &mut mutex, &until) };
    assert_eq!(cond.0[..8], [0; 8], "it leaves the variable as it was");
    (answer, calls(), CLOCK_READS.get())
}

#[test]
fn a_wait_lets_go_and_takes_the_mutex_by_its_kind() {
    for (kind, name) in [(libc::PTHREAD_MUTEX_NORMAL, "LightLock"), (libc::PTHREAD_MUTEX_RECURSIVE, "RecursiveLock")] {
        let (mut cond, mut mutex) = (variable(), mutex_of(kind));
        assert_eq!(unsafe { pthread_cond_wait(&mut cond, &mut mutex) }, 0);
        assert_eq!(calls(), [&format!("{name}_Unlock"), "sleep below 1 at 0", &format!("{name}_Lock")]);
    }
}

#[test]
fn a_timed_wait_passes_the_time_left_and_tells_how_it_ended() {
    let steps = ["LightLock_Unlock", "sleep below 1 at 0 for 2500000", "LightLock_Lock"].map(String::from);
    assert_eq!(timed_wait(0, 1_000), (0, steps.to_vec(), 1), "woken, without a second look");
    assert_eq!(timed_wait(0, 9_000), (0, steps.to_vec(), 1), "woken, however late");
    assert_eq!(timed_wait(RAN_OUT, 0), (0, steps.to_vec(), 2), "it did not sleep");
    assert_eq!(timed_wait(RAN_OUT, 2_500), (ETIMEDOUT, steps.to_vec(), 2), "its time is up");
    assert_eq!(timed_wait(RAN_OUT, 1_501), (ETIMEDOUT, steps.to_vec(), 2), "up, and the clock lags");
    assert_eq!(timed_wait(RAN_OUT, 1_500), (0, steps.to_vec(), 2), "the clock would show it");
}

#[test]
fn a_wait_the_kernel_refuses_rests_before_it_returns() {
    let steps = ["LightLock_Unlock", "sleep below 1 at 0 for 2500000", "rest 1000000", "LightLock_Lock"];
    assert_eq!(timed_wait(REFUSED, 0), (0, steps.map(String::from).to_vec(), 1));
    let (mut cond, mut mutex) = (variable(), mutex_of(libc::PTHREAD_MUTEX_NORMAL));
    assert_eq!(unsafe { pthread_cond_wait(&mut cond, &mut mutex) }, 0);
    assert_eq!(calls(), ["LightLock_Unlock", "sleep below 1 at 0", "rest 1000000", "LightLock_Lock"]);
}

#[test]
fn a_notify_calls_the_kernel_only_for_a_waiter() {
    let mut cond = variable();
    let notify = |cond: &mut libc::pthread_cond_t| unsafe {
        assert_eq!((pthread_cond_signal(cond), pthread_cond_broadcast(cond)), (0, 0));
        calls()
    };
    assert!(notify(&mut cond).is_empty());
    // The second word counts who waits.
    cond.0[4] = 1;
    assert_eq!(notify(&mut cond), ["signal 1 at 1", "signal -1 at 2"]);
}

#[test]
fn a_try_of_a_held_read_write_lock_fails_at_once() {
    let mut lock = libc::pthread_rwlock_t([0; 56]);
    let lock = &raw mut lock;
    unsafe {
        assert_eq!((pthread_rwlock_trywrlock(lock), pthread_rwlock_trywrlock(lock)), (0, EBUSY));
        assert_eq!(pthread_rwlock_tryrdlock(lock), EBUSY, "a writer has it");
        pthread_rwlock_unlock(lock);
        assert_eq!((pthread_rwlock_tryrdlock(lock), pthread_rwlock_tryrdlock(lock)), (0, 0));
        assert_eq!(pthread_rwlock_trywrlock(lock), EBUSY, "readers have it");
        pthread_rwlock_unlock(lock);
        pthread_rwlock_unlock(lock);
        assert_eq!(pthread_rwlock_trywrlock(lock), 0);
        pthread_rwlock_unlock(lock);
        TRY.set(1);
        assert_eq!((pthread_rwlock_tryrdlock(lock), pthread_rwlock_trywrlock(lock)), (EBUSY, EBUSY), "in use");
    }
    let calls = calls();
    assert!(!calls.iter().any(|call| call.starts_with("sleep")), "{calls:?}");
}
