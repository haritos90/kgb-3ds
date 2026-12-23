//! Miscellaneous pthread functions

/// Long enough for a lower thread to let go of a lock, 50 microseconds.
const YIELD_NS: i64 = 50_000;

// Differs from the published 5d9e47a, which sleeps for nothing: that never
// runs a lower thread, so one that holds a lock kept a higher one spinning.
#[no_mangle]
pub unsafe extern "C" fn sched_yield() -> libc::c_int {
    ctru_sys::svcSleepThread(YIELD_NS);

    0
}

#[no_mangle]
pub unsafe extern "C" fn pthread_sigmask(
    _how: ::libc::c_int,
    _set: *const libc::sigset_t,
    _oldset: *mut libc::sigset_t,
) -> ::libc::c_int {
    -1
}

#[no_mangle]
pub extern "C" fn pthread_atfork(
    _prepare: Option<unsafe extern "C" fn()>,
    _parent: Option<unsafe extern "C" fn()>,
    _child: Option<unsafe extern "C" fn()>,
) -> libc::c_int {
    0
}
