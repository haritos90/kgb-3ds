//! What the thread library takes from libc, with the console's sizes and values.

use std::cell::Cell;
use std::ffi::c_void;

pub type c_int = i32;
pub type c_long = i32;
pub type clockid_t = u32;

macro_rules! opaque {
    ($($name:ident, $bytes:literal, $align:literal;)*) => {
        $(
            #[repr(C, align($align))]
            pub struct $name(pub [u8; $bytes]);
        )*
    };
}

opaque! {
    pthread_cond_t, 48, 8;
    pthread_condattr_t, 4, 4;
    pthread_mutex_t, 40, 4;
    pthread_mutexattr_t, 4, 4;
    pthread_rwlock_t, 56, 4;
    pthread_rwlockattr_t, 8, 1;
}

pub const PTHREAD_COND_INITIALIZER: pthread_cond_t = pthread_cond_t([0; 48]);
pub const PTHREAD_MUTEX_NORMAL: c_int = 0;
pub const PTHREAD_MUTEX_RECURSIVE: c_int = 1;
pub const CLOCK_REALTIME: clockid_t = 1;
pub const EBUSY: c_int = 16;
pub const EINVAL: c_int = 22;
pub const ETIMEDOUT: c_int = 116;

#[repr(C)]
pub struct timeval {
    pub tv_sec: i64,
    pub tv_usec: i32,
}

#[repr(C)]
pub struct timespec {
    pub tv_sec: i64,
    pub tv_nsec: c_long,
}

thread_local! {
    /// Microseconds the clock shows.
    pub static CLOCK: Cell<i64> = const { Cell::new(0) };
    pub static CLOCK_READS: Cell<u32> = const { Cell::new(0) };
}

pub unsafe fn gettimeofday(now: *mut timeval, _zone: *mut c_void) -> c_int {
    let clock = CLOCK.get();
    CLOCK_READS.set(CLOCK_READS.get() + 1);
    *now = timeval { tv_sec: clock / 1_000_000, tv_usec: (clock % 1_000_000) as i32 };
    0
}
