//! The room every upload shares, sized from the console's memory.

use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::{BUFFER_SIZE, stop_if_cancelled};
use crate::lock::{CondvarExt, LockExt};
use crate::platform::QUEUE_BLOCKS;
use crate::state::Transfer;

/// Uploads may hold this part of the heap.
const HEAP_SHARE: u64 = 16;
/// One upload at the deepest queue, and three blocks more.
pub const LEAST_BLOCKS: usize = *QUEUE_BLOCKS.end() as usize + 3;
/// How often a waiting upload looks for its cancel.
const CANCEL_CHECK: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Count {
    held: usize,
    /// The most held at once so far.
    peak: usize,
}

/// The blocks uploads share; readers wait while it is full.
pub struct Budget {
    most: usize,
    count: Mutex<Count>,
    freed: Condvar,
}

impl Budget {
    pub fn new(most: usize) -> Budget {
        Budget { most, count: Mutex::default(), freed: Condvar::new() }
    }

    /// A share of `heap_bytes`, never too small for one upload.
    pub fn for_heap(heap_bytes: u64) -> Budget {
        let blocks = heap_bytes / HEAP_SHARE / BUFFER_SIZE as u64;
        Budget::new(usize::try_from(blocks).unwrap_or(usize::MAX).max(LEAST_BLOCKS))
    }

    /// No bound, where the platform tells no memory.
    pub fn unbounded() -> Budget {
        Budget::new(usize::MAX)
    }

    pub fn most(&self) -> usize {
        self.most
    }

    /// The most blocks held at once so far.
    pub fn peak(&self) -> usize {
        self.count.locked().peak
    }

    /// Waits for room for a block; a cancel ends it.
    pub fn take(self: &Arc<Self>, transfer: &Transfer) -> io::Result<Share> {
        let mut count = self.count.locked();
        while count.held >= self.most {
            stop_if_cancelled(transfer)?;
            count = self.freed.wait_timeout_locked(count, CANCEL_CHECK);
        }
        count.held += 1;
        count.peak = count.peak.max(count.held);
        Ok(Share(self.clone()))
    }
}

/// Room for one block, given back when dropped.
pub struct Share(Arc<Budget>);

impl Drop for Share {
    fn drop(&mut self) {
        self.0.count.locked().held -= 1;
        self.0.freed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::config::Settings;
    use crate::state::{Kind, Reach, State};
    use crate::tests::waiting::{PATIENCE, is_silent};

    #[test]
    fn the_heap_sizes_it_and_one_upload_always_fits() {
        assert_eq!(Budget::for_heap(0).most(), LEAST_BLOCKS);
        assert_eq!(Budget::for_heap(64 << 20).most(), LEAST_BLOCKS.max(32));
        assert_eq!(Budget::for_heap(110 << 20).most(), 55);
        assert_eq!(LEAST_BLOCKS, 17);
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn a_full_budget_waits_until_room_or_a_cancel() {
        let state = State::new(Settings::default());
        let active = state.begin(Kind::Upload.into(), 0, Reach::Anywhere);
        let budget = Arc::new(Budget::new(1));
        let held = budget.take(&active.transfer).unwrap();
        let (taken, takes) = mpsc::channel();
        let take = || {
            let (waiting, transfer, taken) = (budget.clone(), active.transfer.clone(), taken.clone());
            std::thread::spawn(move || taken.send(waiting.take(&transfer).map(drop)).unwrap())
        };
        let waiter = take();
        assert!(is_silent(&takes), "a full budget is waited for");
        drop(held);
        assert!(takes.recv_timeout(PATIENCE).unwrap().is_ok());
        waiter.join().unwrap();
        let _again = budget.take(&active.transfer).unwrap();
        let waiter = take();
        assert!(is_silent(&takes));
        active.transfer.cancel();
        let refused = takes.recv_timeout(PATIENCE).expect("a cancel ends the wait").unwrap_err();
        assert_eq!(crate::failure::Failure::of_io(&refused), crate::failure::Failure::Cancelled);
        waiter.join().unwrap();
        assert_eq!(budget.peak(), 1);
    }
}
