//! The process's last step, in place of libctru's.

use std::cell::Cell;
use std::ffi::c_int;

use ctru_sys::svcExitProcess;

unsafe extern "C" {
    /// The call that closes the app, when `aptExit` left one.
    safe static __system_retAddr: Cell<Option<extern "C" fn()>>;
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
