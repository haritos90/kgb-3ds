//! In-memory storage map and LRU eviction for the song cache.

use std::collections::HashMap;

use super::{Cached, Row};
use crate::paths;

/// One cached file with path, size, mtime and recency.
#[derive(Clone)]
pub(super) struct Stored {
    pub(super) path: String,
    pub(super) size: u64,
    pub(super) modified: u64,
    pub(super) entry: Cached,
    /// Rises on every hit or insert; lowest leaves first.
    pub(super) stamp: u64,
}

impl Stored {
    pub(super) fn row(&self) -> Row {
        Row { path: self.path.clone(), size: self.size, modified: self.modified, entry: self.entry.clone() }
    }
}

#[derive(Default)]
pub(super) struct Inner {
    /// Keyed by folded path so FAT32 casing matches.
    pub(super) entries: HashMap<String, Stored>,
    pub(super) next_stamp: u64,
    pub(super) generation: u64,
    /// Bumped on every `forget` to reject stale probes.
    pub(super) forget_epoch: u64,
    /// Unflushed mutations since the last successful save.
    pub(super) pending_writes: usize,
    pub(super) is_dirty: bool,
    pub(super) is_loaded: bool,
    /// Paths forgotten before the first load from the card.
    pub(super) forgotten: Vec<String>,
}

impl Inner {
    pub(super) fn tick(&mut self) -> u64 {
        self.next_stamp += 1;
        self.next_stamp
    }

    pub(super) fn note_change(&mut self, writes: usize) {
        self.is_dirty = true;
        self.generation += 1;
        self.pending_writes = self.pending_writes.saturating_add(writes);
    }

    pub(super) fn insert(&mut self, path: String, size: u64, modified: u64, entry: Cached, limit: usize) {
        let key = fold_key(&path);
        let unchanged = self
            .entries
            .get(&key)
            .is_some_and(|stored| stored.size == size && stored.modified == modified && stored.entry == entry);
        let stamp = self.tick();
        if unchanged {
            if let Some(stored) = self.entries.get_mut(&key) {
                stored.stamp = stamp;
            }
            return;
        }
        self.entries.insert(key, Stored { path, size, modified, entry, stamp });
        trim(&mut self.entries, limit);
        self.note_change(1);
    }
}

/// Drops least-recently-used entries past `limit`.
fn trim(map: &mut HashMap<String, Stored>, limit: usize) {
    let excess = map.len().saturating_sub(limit);
    if excess == 0 {
        return;
    }
    if excess == 1 {
        if let Some(oldest) = map.iter().min_by_key(|(_, stored)| stored.stamp).map(|(key, _)| key.clone()) {
            map.remove(&oldest);
        }
        return;
    }
    let mut order: Vec<(u64, String)> = map.iter().map(|(key, stored)| (stored.stamp, key.clone())).collect();
    order.sort_unstable_by_key(|(at, _)| *at);
    for (_, key) in order.into_iter().take(excess) {
        map.remove(&key);
    }
}

/// Merges decoded disk rows under newer in-memory entries and forgets.
pub(super) fn merge_loaded(inner: &mut Inner, rows: Vec<Row>, forgotten: &[String], limit: usize) {
    let existing = std::mem::take(&mut inner.entries);
    let mut dropped = 0usize;
    for Row { path, size, modified, entry } in rows {
        if forgotten.iter().any(|scope| matches_scope(&path, scope)) {
            dropped += 1;
            continue;
        }
        let key = fold_key(&path);
        if !existing.contains_key(&key) {
            let stamp = inner.tick();
            inner.entries.insert(key, Stored { path, size, modified, entry, stamp });
        }
    }
    let mut newer: Vec<(String, Stored)> = existing.into_iter().collect();
    newer.sort_by_key(|(_, stored)| stored.stamp);
    for (key, stored) in newer {
        let stamp = inner.tick();
        inner.entries.insert(key, Stored { stamp, ..stored });
    }
    trim(&mut inner.entries, limit);
    if dropped > 0 {
        inner.note_change(dropped);
    }
}

/// Case-folded key matching FAT32 path comparison.
pub(super) fn fold_key(path: &str) -> String {
    paths::folded(path).collect()
}

/// Whether `path` is `scope` or inside it.
pub(super) fn matches_scope(path: &str, scope: &str) -> bool {
    scope == "/" || paths::is_same(path, scope) || paths::is_inside(scope, path)
}
