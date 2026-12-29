//! In-flight core serialization and unique staging guards for SD cache.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::{KCT_SUFFIX, KGB_PART_SUFFIX, SyncError};
use crate::lock::{CondvarExt, LockExt};
use crate::net::waits::CANCEL_CHECK;
use crate::wrap::install::{StopCheck, is_stopped};

struct ActiveParts {
    next: u64,
    active: Vec<u64>,
}

static ACTIVE_PARTS: Mutex<ActiveParts> = Mutex::new(ActiveParts { next: 1, active: Vec::new() });

/// Whether staging sequence `seq` belongs to a live download.
pub(super) fn is_active_part_seq(seq: u64) -> bool {
    ACTIVE_PARTS.locked().active.contains(&seq)
}

/// Unique staging path registered for the lifetime of one download.
pub(crate) struct PartAttemptGuard {
    seq: u64,
    path: String,
}

impl PartAttemptGuard {
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn new(root: &str, core_key: &str) -> PartAttemptGuard {
        let seq = {
            let mut state = ACTIVE_PARTS.locked();
            let seq = state.next;
            state.next = state.next.wrapping_add(1).max(1);
            state.active.push(seq);
            seq
        };
        let path = format!("{root}/{core_key}{KCT_SUFFIX}.{seq}{KGB_PART_SUFFIX}");
        PartAttemptGuard { seq, path }
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }
}

impl Drop for PartAttemptGuard {
    fn drop(&mut self) {
        let mut state = ACTIVE_PARTS.locked();
        if let Some(pos) = state.active.iter().position(|entry| *entry == self.seq) {
            state.active.swap_remove(pos);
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
#[optimize(size)]
pub(super) fn acquire_core(gate: &Arc<CacheGate>, core_key: &str, stop: StopCheck<'_>) -> Result<CoreGuard, SyncError> {
    let key = core_key.to_ascii_lowercase();
    let mut active = gate.active_cores.locked();
    while active.iter().any(|entry| entry == &key) {
        if is_stopped(stop) {
            return Err(SyncError::Cancelled);
        }
        active = gate.core_free.wait_timeout_locked(active, CANCEL_CHECK);
    }
    if is_stopped(stop) {
        return Err(SyncError::Cancelled);
    }
    active.push(key.clone());
    drop(active);
    Ok(CoreGuard { gate: gate.clone(), key })
}

/// Claims `core_key` immediately if idle; returns `None` when busy.
#[inline(never)]
#[optimize(size)]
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
