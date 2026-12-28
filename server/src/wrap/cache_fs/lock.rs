//! In-flight core serialization and unique staging guards for SD cache.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::{KCT_SUFFIX, KGB_PART_SUFFIX, SyncError};
use crate::lock::{CondvarExt, LockExt};
use crate::net::waits::CANCEL_CHECK;
use crate::wrap::install::StopCheck;

static NEXT_PART_SEQ: AtomicU64 = AtomicU64::new(1);
static ACTIVE_PART_SEQS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Whether staging sequence `seq` belongs to a live download.
pub(super) fn is_active_part_seq(seq: u64) -> bool {
    ACTIVE_PART_SEQS.locked().contains(&seq)
}

/// Unique staging path registered for the lifetime of one download.
pub(crate) struct PartAttemptGuard {
    seq: u64,
    path: String,
}

impl PartAttemptGuard {
    #[inline(never)]
    pub(crate) fn new(root: &str, core_key: &str) -> PartAttemptGuard {
        let seq = NEXT_PART_SEQ.fetch_add(1, Ordering::Relaxed);
        ACTIVE_PART_SEQS.locked().push(seq);
        let path = format!("{root}/{core_key}{KCT_SUFFIX}.{seq}{KGB_PART_SUFFIX}");
        PartAttemptGuard { seq, path }
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }
}

impl Drop for PartAttemptGuard {
    fn drop(&mut self) {
        let mut active = ACTIVE_PART_SEQS.locked();
        if let Some(pos) = active.iter().position(|entry| *entry == self.seq) {
            active.swap_remove(pos);
        }
    }
}

/// Shared locks coordinating manifest writes, downloads, and pruning.
#[derive(Default)]
pub(super) struct CacheGate {
    manifest: Mutex<()>,
    active_cores: Mutex<Vec<String>>,
    core_free: Condvar,
}

impl CacheGate {
    pub(super) fn lock_manifest(&self) -> MutexGuard<'_, ()> {
        self.manifest.locked()
    }
}

/// RAII lease serializing cache mutations for one core key.
pub(crate) struct CoreGuard {
    gate: Arc<CacheGate>,
    key: String,
}

impl Drop for CoreGuard {
    fn drop(&mut self) {
        let mut active = self.gate.active_cores.locked();
        if let Some(pos) = active.iter().position(|entry| entry == &self.key) {
            active.swap_remove(pos);
        }
        drop(active);
        self.gate.core_free.notify_all();
    }
}

/// Waits until `core_key` is idle or `stop()` triggers.
#[inline(never)]
pub(super) fn acquire_core(gate: &Arc<CacheGate>, core_key: &str, stop: StopCheck<'_>) -> Result<CoreGuard, SyncError> {
    let key = core_key.to_ascii_lowercase();
    let mut active = gate.active_cores.locked();
    while active.iter().any(|entry| entry == &key) {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        active = gate.core_free.wait_timeout_locked(active, CANCEL_CHECK);
    }
    if stop() {
        return Err(SyncError::Cancelled);
    }
    active.push(key.clone());
    drop(active);
    Ok(CoreGuard { gate: gate.clone(), key })
}

/// Claims `core_key` immediately if idle; returns `None` when busy.
#[inline(never)]
pub(super) fn try_acquire_core(gate: &Arc<CacheGate>, core_key: &str) -> Option<CoreGuard> {
    let key = core_key.to_ascii_lowercase();
    let mut active = gate.active_cores.locked();
    if active.iter().any(|entry| entry == &key) {
        return None;
    }
    active.push(key.clone());
    drop(active);
    Some(CoreGuard { gate: gate.clone(), key })
}
