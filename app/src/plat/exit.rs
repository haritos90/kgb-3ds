//! The process's last steps, in place of libctru's.

use std::cell::Cell;
use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};

use ctru_sys::{USERBREAK_PANIC, svcBreak, svcExitProcess};

unsafe extern "C" {
    /// The call that closes the app, when `aptExit` left one.
    safe static __system_retAddr: Cell<Option<extern "C" fn()>>;
}

/// Set as `main` returns or unwinds; an abort does neither.
static HAS_LEFT_MAIN: AtomicBool = AtomicBool::new(false);

/// Held by `main` to its end.
pub struct Leaving;

impl Drop for Leaving {
    fn drop(&mut self) {
        HAS_LEFT_MAIN.store(true, Ordering::Release);
    }
}

/// Runs first: an abort's crash dump then holds its stack.
#[unsafe(no_mangle)]
extern "C" fn userAppExit() {
    if !HAS_LEFT_MAIN.load(Ordering::Acquire) {
        // SAFETY: ends in a crash dump; takes a plain number.
        unsafe { svcBreak(USERBREAK_PANIC) };
    }
}

/// Leaves memory mapped: threads may still run on the heap.
#[unsafe(no_mangle)]
extern "C" fn __libctru_exit(_: c_int) -> ! {
    if let Some(close) = __system_retAddr.get() {
        close();
    }
    // SAFETY: ends this process and its threads; takes nothing.
    unsafe { svcExitProcess() }
}
