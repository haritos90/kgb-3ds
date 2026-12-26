//! PThread condition variables implemented using libctru's address arbiter.

use static_assertions::const_assert;
use std::mem;
use std::sync::atomic::AtomicI32;

use crate::cond::{Arbiter, Cond};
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
    fn sleep_below(&self, word: &AtomicI32, value: i32, limit: Option<i64>) -> bool {
        let Some(limit) = limit else {
            let _ = unsafe {
                ctru_sys::syncArbitrateAddress(word.as_ptr(), ctru_sys::ARBITRATION_WAIT_IF_LESS_THAN, value)
            };
            return false;
        };
        let result = unsafe {
            ctru_sys::syncArbitrateAddressWithTimeout(
                word.as_ptr(),
                ctru_sys::ARBITRATION_WAIT_IF_LESS_THAN_TIMEOUT,
                value,
                limit,
            )
        };
        u32::from(ctru_sys::R_DESCRIPTION(result)) == ctru_sys::RD_TIMEOUT as u32
    }

    fn signal(&self, word: &AtomicI32, count: i32) {
        let _ = unsafe { ctru_sys::syncArbitrateAddress(word.as_ptr(), ctru_sys::ARBITRATION_SIGNAL, count) };
    }

    fn rest(&self, nanoseconds: i64) {
        unsafe { ctru_sys::svcSleepThread(nanoseconds) };
    }
}

/// Waits on `cond` with `lock` held; true when `limit` nanoseconds ran out.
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
    // Convert to a duration before calling it.

    // Get the current time so we can make a duration
    let mut now = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let r = libc::gettimeofday(&mut now, std::ptr::null_mut());
    if r != 0 {
        return r;
    }

    // Calculate the duration
    let duration_nsec = (*abstime)
        .tv_sec
        // Get the difference in seconds
        .saturating_sub(now.tv_sec)
        // Convert to nanoseconds
        .saturating_mul(1_000_000_000)
        // Add the difference in nanoseconds
        .saturating_add((*abstime).tv_nsec as i64)
        .saturating_sub(now.tv_usec as i64 * 1_000)
        // Don't go negative
        .max(0);

    if wait(cond, lock, Some(duration_nsec)) {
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
