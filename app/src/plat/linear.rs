//! Linear memory: libctru's allocator for it takes no lock.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use ctru::linear::LinearAllocator;
use server::lock::LockExt;

/// Guards the allocator; true once the closing thread owns it.
static IS_CLOSED: Mutex<bool> = Mutex::new(false);
/// The last count of free bytes.
static FREE_BYTES: AtomicU32 = AtomicU32::new(0);

/// Held while blocks change hands; none once closed.
pub(super) fn hold() -> Option<MutexGuard<'static, bool>> {
    Some(IS_CLOSED.locked()).filter(|is_closed| !**is_closed)
}

/// The free bytes, as last counted while another thread allocates.
pub(super) fn free_bytes() -> u32 {
    if let Some(is_closed) = IS_CLOSED.try_locked()
        && !*is_closed
    {
        FREE_BYTES.store(LinearAllocator::free_space(), Ordering::Relaxed);
    }
    FREE_BYTES.load(Ordering::Relaxed)
}

/// Leaves the allocator to the closing thread for good.
pub(super) fn close() {
    *IS_CLOSED.locked() = true;
}
