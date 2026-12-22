//! Linear memory: libctru's allocator for it takes no lock.

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use ctru::linear::LinearAllocator;
use server::lock::LockExt;

static LINEAR: Mutex<()> = Mutex::new(());
/// The last count of free bytes.
static FREE_BYTES: AtomicU32 = AtomicU32::new(0);

/// Held while blocks are taken or given back.
pub(super) fn hold() -> MutexGuard<'static, ()> {
    LINEAR.locked()
}

/// The free bytes, as last counted while another thread allocates.
pub(super) fn free_bytes() -> u32 {
    if let Some(_guard) = LINEAR.try_locked() {
        FREE_BYTES.store(LinearAllocator::free_space(), Ordering::Relaxed);
    }
    FREE_BYTES.load(Ordering::Relaxed)
}

/// Leaves the allocator to the closing thread for good.
pub(super) fn close() {
    let _kept = ManuallyDrop::new(hold());
}
