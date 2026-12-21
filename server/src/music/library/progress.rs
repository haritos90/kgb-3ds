//! Live progress counters and snapshot handoff for library scans.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};

use super::LibraryIndex;
use crate::lock::LockExt;

/// Stage of an active off-thread library scan.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum ScanPhase {
    #[default]
    Discovering = 0,
    Reading = 1,
}

impl ScanPhase {
    fn from_u8(raw: u8) -> ScanPhase {
        match raw {
            1 => ScanPhase::Reading,
            _ => ScanPhase::Discovering,
        }
    }
}

/// Live progress and progressive index snapshots updated off-thread.
#[derive(Debug, Default)]
pub struct LibraryProgress {
    phase: AtomicU8,
    discovered: AtomicUsize,
    total: AtomicUsize,
    indexed: AtomicUsize,
    folders: AtomicUsize,
    revision: AtomicU32,
    latest: Mutex<Option<(u32, Arc<LibraryIndex>)>>,
}

impl LibraryProgress {
    pub fn phase(&self) -> ScanPhase {
        ScanPhase::from_u8(self.phase.load(AtomicOrdering::Acquire))
    }

    pub fn set_phase(&self, phase: ScanPhase) {
        self.phase.store(phase as u8, AtomicOrdering::Release);
    }

    pub fn discovered(&self) -> usize {
        self.discovered.load(AtomicOrdering::Relaxed)
    }

    pub fn set_discovered(&self, count: usize) {
        self.discovered.store(count, AtomicOrdering::Relaxed);
    }

    pub fn total(&self) -> usize {
        self.total.load(AtomicOrdering::Acquire)
    }

    pub fn set_total(&self, count: usize) {
        self.total.store(count, AtomicOrdering::Release);
    }

    pub fn indexed(&self) -> usize {
        self.indexed.load(AtomicOrdering::Relaxed)
    }

    pub fn set_indexed(&self, count: usize) {
        self.indexed.store(count, AtomicOrdering::Relaxed);
    }

    pub fn folders(&self) -> usize {
        self.folders.load(AtomicOrdering::Relaxed)
    }

    pub fn set_folders(&self, count: usize) {
        self.folders.store(count, AtomicOrdering::Relaxed);
    }

    pub fn revision(&self) -> u32 {
        self.revision.load(AtomicOrdering::Acquire)
    }

    /// Publishes a newer index snapshot and bumps `revision`.
    pub fn publish_snapshot(&self, index: Arc<LibraryIndex>) {
        let mut slot = self.latest.locked();
        let next = self.revision.load(AtomicOrdering::Relaxed).wrapping_add(1);
        *slot = Some((next, index));
        self.revision.store(next, AtomicOrdering::Release);
    }

    /// Takes the newest snapshot and revision without blocking.
    pub fn try_take_snapshot(&self) -> Option<(u32, Arc<LibraryIndex>)> {
        self.latest.try_lock().ok().and_then(|mut slot| slot.take())
    }
}
