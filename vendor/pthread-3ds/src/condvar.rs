//! PThread condition variables implemented using libctru's address arbiter.

use static_assertions::const_assert;
use std::mem;
use std::sync::atomic::AtomicI32;

use crate::cond::{Arbiter, Cond, Moment, Slept};
use crate::mutex;

// Differs from the published 5d9e47a, which hands everything here to libctru's
// `CondVar`: see `cond`.
const_assert!(mem::size_of::<Cond>() <= mem::size_of::<libc::pthread_cond_t>());
const_assert!(mem::align_of::<Cond>() <= mem::align_of::<libc::pthread_cond_t>());
// So one that was never passed to `pthread_cond_init` is ready for use.
const_assert!(matches!(
    unsafe { mem::transmute::<libc::pthread_cond_t, [u64; 6]>(libc::PTHREAD_COND_INITIALIZER) },
    [0, 0, 0, 0, 0, 0]
));

struct Kernel;

impl Arbiter for Kernel {
    fn sleep_below(&self, word: &AtomicI32, value: i32, limit: Option<i64>) -> Slept {
        let result = if let Some(limit) = limit {
            unsafe {
                ctru_sys::syncArbitrateAddressWithTimeout(
                    word.as_ptr(),
                    ctru_sys::ARBITRATION_WAIT_IF_LESS_THAN_TIMEOUT,
                    value,
                    limit,
                )
            }
        } else {
            unsafe { ctru_sys::syncArbitrateAddress(word.as_ptr(), ctru_sys::ARBITRATION_WAIT_IF_LESS_THAN, value) }
        };
        if u32::from(ctru_sys::R_DESCRIPTION(result)) == ctru_sys::RD_TIMEOUT as u32 {
            Slept::RanOut
        } else if ctru_sys::R_FAILED(result) {
            Slept::Refused
        } else {
            Slept::Woken
        }
    }

    fn signal(&self, word: &AtomicI32, count: i32) {
        let _ = unsafe { ctru_sys::syncArbitrateAddress(word.as_ptr(), ctru_sys::ARBITRATION_SIGNAL, count) };
    }

    fn rest(&self, nanoseconds: i64) {
        unsafe { ctru_sys::svcSleepThread(nanoseconds) };
    }
}

/// Waits on `cond` with `lock` held; true when the kernel says that `limit`
/// nanoseconds ran out.
unsafe fn wait(cond: *mut libc::pthread_cond_t, lock: *mut libc::pthread_mutex_t, limit: Option<i64>) -> bool {
    // The mutex is let go and taken as its own kind asks, recursive or not.
    let unlock = || {
        mutex::pthread_mutex_unlock(lock);
    };
    let relock = || {
        mutex::pthread_mutex_lock(lock);
    };
    (*cond.cast::<Cond>()).wait(&Kernel, limit, unlock, relock)
}

/// The clock's time, or what reading it failed with.
unsafe fn now() -> Result<Moment, libc::c_int> {
    let mut now = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let r = libc::gettimeofday(&mut now, std::ptr::null_mut());
    if r != 0 {
        return Err(r);
    }

    Ok(Moment { seconds: now.tv_sec, nanoseconds: now.tv_usec as i64 * 1_000 })
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_init(
    cond: *mut libc::pthread_cond_t,
    _attr: *const libc::pthread_condattr_t,
) -> libc::c_int {
    cond.cast::<Cond>().write(Cond::default());

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_signal(cond: *mut libc::pthread_cond_t) -> libc::c_int {
    (*cond.cast::<Cond>()).notify(&Kernel, 1);

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_broadcast(cond: *mut libc::pthread_cond_t) -> libc::c_int {
    (*cond.cast::<Cond>()).notify(&Kernel, ctru_sys::ARBITRATION_SIGNAL_ALL);

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_wait(
    cond: *mut libc::pthread_cond_t,
    lock: *mut libc::pthread_mutex_t,
) -> libc::c_int {
    wait(cond, lock, None);

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_timedwait(
    cond: *mut libc::pthread_cond_t,
    lock: *mut libc::pthread_mutex_t,
    abstime: *const libc::timespec,
) -> libc::c_int {
    // The kernel expects a duration, but we have an absolute timestamp.
    let end = Moment { seconds: (*abstime).tv_sec, nanoseconds: (*abstime).tv_nsec as i64 };
    let limit = match now() {
        Ok(now) => now.until(end),
        Err(r) => return r,
    };

    // The kernel's word is not enough, see `Slept`. After a wake the clock is
    // not read again. It shows whole milliseconds, so less than one left counts
    // as none: std checks `ETIMEDOUT` by a finer clock, but believes a 0.
    if wait(cond, lock, Some(limit)) && now().is_ok_and(|now| now.may_be_past(end)) {
        libc::ETIMEDOUT
    } else {
        0
    }
}

#[no_mangle]
pub unsafe extern "C" fn pthread_cond_destroy(_cond: *mut libc::pthread_cond_t) -> libc::c_int {
    0
}

#[no_mangle]
pub extern "C" fn pthread_condattr_init(_attr: *const libc::pthread_condattr_t) -> libc::c_int {
    0
}

#[no_mangle]
pub extern "C" fn pthread_condattr_destroy(_attr: *const libc::pthread_condattr_t) -> libc::c_int {
    0
}

#[no_mangle]
pub extern "C" fn pthread_condattr_getclock(
    _attr: *const libc::pthread_condattr_t,
    clock_id: *mut libc::clockid_t,
) -> libc::c_int {
    unsafe {
        *clock_id = libc::CLOCK_REALTIME;
    }

    0
}

#[no_mangle]
pub extern "C" fn pthread_condattr_setclock(
    _attr: *mut libc::pthread_condattr_t,
    clock_id: libc::clockid_t,
) -> libc::c_int {
    // only one clock is supported, so all other options are considered an error
    if clock_id == libc::CLOCK_REALTIME {
        0
    } else {
        libc::EINVAL
    }
}
