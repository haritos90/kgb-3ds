//! Threads on a chosen core and priority.

use std::ffi::{c_int, c_void};
use std::mem::MaybeUninit;
use std::panic::catch_unwind;

use crate::starting;
pub use crate::starting::Job;

/// Its argument is the job's number, not an address.
extern "C" fn entry(number: *mut c_void) -> *mut c_void {
    let _ = catch_unwind(|| starting::run(number.addr()));
    std::ptr::null_mut()
}

/// Asks the system for a detached thread that runs `entry`.
fn create(core: c_int, priority: c_int, stack: usize, number: usize) -> bool {
    let mut attribute = MaybeUninit::<libc::pthread_attr_t>::uninit();
    let attribute = attribute.as_mut_ptr();
    let parameter = libc::sched_param { sched_priority: priority };
    let mut thread: libc::pthread_t = 0;
    // SAFETY: `attribute` points at live room for one attribute set.
    unsafe { libc::pthread_attr_init(attribute) };
    // SAFETY: the set `pthread_attr_init` made; a plain size.
    unsafe { libc::pthread_attr_setstacksize(attribute, stack) };
    // SAFETY: that set and a live `parameter`.
    unsafe { libc::pthread_attr_setschedparam(attribute, &raw const parameter) };
    // SAFETY: that set and a plain core number.
    unsafe { libc::pthread_attr_setprocessorid_np(attribute, core) };
    let number = std::ptr::without_provenance_mut(number);
    // SAFETY: `thread` and `attribute` are live; `entry` only reads `number`.
    let code = unsafe { libc::pthread_create(&raw mut thread, attribute, entry, number) };
    // SAFETY: ends the set `pthread_attr_init` made.
    unsafe { libc::pthread_attr_destroy(attribute) };
    if code == 0 {
        // SAFETY: detaches the thread just made.
        unsafe { libc::pthread_detach(thread) };
    }
    code == 0
}

/// Runs `job` on a new thread, or hands it back.
pub fn spawn(core: c_int, priority: c_int, stack: usize, job: Job) -> Result<(), Job> {
    starting::start(job, |number| create(core, priority, stack, number))
}
