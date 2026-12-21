//! In-memory storage map and LRU eviction for the song cache.

use std::collections::HashMap;

use super::{Cached, FolderCount, Row, RowKind};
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

/// One cached subfolder count with path, mtime and recency.
#[derive(Clone)]
pub(super) struct StoredCount {
    pub(super) path: String,
    pub(super) modified: u64,
    pub(super) count: FolderCount,
    /// Rises on every hit or insert; lowest leaves first.
    pub(super) stamp: u64,
}

#[derive(Default)]
pub(super) struct Inner {
    /// Keyed by folded path so FAT32 casing matches.
    pub(super) entries: HashMap<String, Stored>,
    /// Cached recursive subfolder counts, keyed by folded folder path.
    pub(super) counts: HashMap<String, StoredCount>,
    pub(super) next_stamp: u64,
    pub(super) generation: u64,
    /// Bumped on every `forget` to reject stale probes and counts.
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
        trim_map(&mut self.entries, limit, |stored| stored.stamp);
        self.note_change(1);
    }

    pub(super) fn insert_count(&mut self, path: String, modified: u64, count: FolderCount, limit: usize) {
        let key = fold_key(&path);
        let unchanged =
            self.counts.get(&key).is_some_and(|stored| stored.modified == modified && stored.count == count);
        let stamp = self.tick();
        if unchanged {
            if let Some(stored) = self.counts.get_mut(&key) {
                stored.stamp = stamp;
            }
            return;
        }
        self.counts.insert(key, StoredCount { path, modified, count, stamp });
        trim_map(&mut self.counts, limit, |stored| stored.stamp);
        self.note_change(1);
    }
}

/// Drops least-recently-used entries past `limit`.
fn trim_map<V>(map: &mut HashMap<String, V>, limit: usize, stamp: impl Fn(&V) -> u64) {
    let excess = map.len().saturating_sub(limit);
    if excess == 0 {
        return;
    }
    if excess == 1 {
        if let Some(oldest) = map.iter().min_by_key(|(_, value)| stamp(value)).map(|(key, _)| key.clone()) {
            map.remove(&oldest);
        }
        return;
    }
    let mut order: Vec<(u64, String)> = map.iter().map(|(key, value)| (stamp(value), key.clone())).collect();
    order.sort_unstable_by_key(|(at, _)| *at);
    for (_, key) in order.into_iter().take(excess) {
        map.remove(&key);
    }
}

/// Merges decoded disk rows under newer in-memory entries and forgets.
pub(super) fn merge_loaded(inner: &mut Inner, rows: Vec<Row>, forgotten: &[String], limit: usize) {
    let existing_entries = std::mem::take(&mut inner.entries);
    let existing_counts = std::mem::take(&mut inner.counts);
    let mut dropped = 0usize;
    for row in rows {
        let is_forgotten = match &row.kind {
            RowKind::Entry { .. } => forgotten.iter().any(|scope| matches_scope(&row.path, scope)),
            RowKind::Folder(_) => forgotten.iter().any(|scope| affects_folder(&row.path, scope)),
        };
        if is_forgotten {
            dropped += 1;
            continue;
        }
        let key = fold_key(&row.path);
        match row.kind {
            RowKind::Entry { size, entry } if !existing_entries.contains_key(&key) => {
                let stamp = inner.tick();
                inner.entries.insert(key, Stored { path: row.path, size, modified: row.modified, entry, stamp });
            }
            RowKind::Folder(count) if !existing_counts.contains_key(&key) => {
                let stamp = inner.tick();
                inner.counts.insert(key, StoredCount { path: row.path, modified: row.modified, count, stamp });
            }
            RowKind::Entry { .. } | RowKind::Folder(_) => {}
        }
    }
    let mut newer_entries: Vec<(String, Stored)> = existing_entries.into_iter().collect();
    newer_entries.sort_by_key(|(_, stored)| stored.stamp);
    for (key, stored) in newer_entries {
        let stamp = inner.tick();
        inner.entries.insert(key, Stored { stamp, ..stored });
    }
    let mut newer_counts: Vec<(String, StoredCount)> = existing_counts.into_iter().collect();
    newer_counts.sort_by_key(|(_, stored)| stored.stamp);
    for (key, stored) in newer_counts {
        let stamp = inner.tick();
        inner.counts.insert(key, StoredCount { stamp, ..stored });
    }
    trim_map(&mut inner.entries, limit, |stored| stored.stamp);
    trim_map(&mut inner.counts, limit, |stored| stored.stamp);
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

/// Whether changing `scope` may invalidate `folder`'s recursive count.
pub(super) fn affects_folder(folder: &str, scope: &str) -> bool {
    matches_scope(folder, scope) || matches_scope(scope, folder)
}
