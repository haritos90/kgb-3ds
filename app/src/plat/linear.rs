//! Linear memory: libctru's allocator for it takes no lock.

use std::io;
use std::mem::{ManuallyDrop, replace};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};

use ctru::linear::LinearAllocator;
use server::failure::Failure;
use server::lock::LockExt;

/// Guards the allocator, and no service call; true once closed.
static IS_CLOSED: Mutex<bool> = Mutex::new(false);
/// The last count of free bytes.
static FREE_BYTES: AtomicU32 = AtomicU32::new(0);

/// Held while blocks change hands; none once closed.
fn hold() -> Option<MutexGuard<'static, bool>> {
    Some(IS_CLOSED.locked()).filter(|is_closed| !**is_closed)
}

/// A block of linear memory.
pub(super) type Block = Vec<u8, LinearAllocator>;

/// `count` blocks of `bytes` zeros, for any thread.
pub(super) fn zeroed(count: usize, bytes: usize) -> io::Result<Vec<Block>> {
    let _held = hold().ok_or_else(|| Failure::Closing.io(io::ErrorKind::Other))?;
    let zeros = |_| {
        let mut block = Vec::new_in(LinearAllocator);
        block.try_reserve_exact(bytes).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        block.resize(bytes, 0);
        Ok(block)
    };
    (0..count).map(zeros).collect()
}

/// Moves a block out, leaving an empty one.
pub(super) fn take(block: &mut Block) -> Block {
    replace(block, Vec::new_in(LinearAllocator))
}

/// Frees `blocks` from any thread; once closed, they stay.
pub(super) fn free(blocks: Vec<Block>) {
    let blocks = ManuallyDrop::new(blocks);
    if let Some(_held) = hold() {
        drop(ManuallyDrop::into_inner(blocks));
    }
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
