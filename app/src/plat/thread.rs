//! Threads on a chosen core and priority.

use std::ffi::{c_int, c_void};
use std::mem::MaybeUninit;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub type Job = Box<dyn FnOnce() + Send>;

extern "C" fn entry(raw: *mut c_void) -> *mut c_void {
    if !raw.is_null() {
        let raw = raw.cast::<Job>();
        // SAFETY: `spawn` boxed `raw` for this thread.
        let job = unsafe { Box::from_raw(raw) };
        let _ = catch_unwind(AssertUnwindSafe(*job));
    }
    std::ptr::null_mut()
}

/// Asks the system for a detached thread that runs `entry`.
fn create(core: c_int, priority: c_int, stack: usize, arg: *mut c_void) -> bool {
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
    // SAFETY: `thread`, `attribute` and `arg` are live.
    let code = unsafe { libc::pthread_create(&raw mut thread, attribute, entry, arg) };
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
    let raw = Box::into_raw(Box::new(job));
    if create(core, priority, stack, raw.cast()) {
        return Ok(());
    }
    // SAFETY: `pthread_create` failed; no thread took `raw`.
    let job = unsafe { Box::from_raw(raw) };
    Err(*job)
}
