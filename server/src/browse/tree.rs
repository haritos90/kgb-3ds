//! Persistent bounded directory stats cache with CRC32 verification.

mod delta;
mod format;

use std::collections::HashMap;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::card::{self, dirs};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::storage::{DIRS_FILE, Storage};
use format::{DiskRow, decode, encode, is_persistable_path};

/// Most directories kept in memory and on the card.
pub const DIRS_MAX: usize = 4_000;
/// Unflushed mutations before a batched save triggers.
pub const DIRS_FLUSH_BATCH: usize = 32;
/// Largest directory stats file read from or written to card.
const FILE_BYTES_MAX: u64 = 512 << 10;

/// Cached direct and recursive counts for one directory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirStats {
    pub direct_songs: usize,
    pub recursive_songs: usize,
    pub direct_items: usize,
    pub is_capped: bool,
    pub is_complete: bool,
    /// Stale after bulk change; last counts stay visible.
    pub is_dirty: bool,
}

/// Kept counts, and whether the card must be read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    pub stats: DirStats,
    pub needs_walk: bool,
}

#[derive(Clone)]
pub(super) struct Stored {
    pub(super) path: String,
    pub(super) stats: DirStats,
    pub(super) stamp: u64,
    /// Songs counted on the card since the start; never saved.
    pub(super) is_checked: bool,
}

enum Loaded {
    Missing,
    Failed,
    Rebuild,
    Rows(Vec<DiskRow>),
}

#[derive(Default)]
pub(super) struct Inner {
    pub(super) dirs: HashMap<String, Stored>,
    next_stamp: u64,
    generation: u64,
    pub(super) epoch: u64,
    pending_writes: usize,
    is_dirty: bool,
    is_loaded: bool,
    /// Scopes dirtied or changed before first load from card.
    dirty_before_load: Vec<String>,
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

    pub(super) fn insert(&mut self, path: String, stats: DirStats, is_checked: bool, limit: usize) {
        let key = fold_key(&path);
        let unchanged = self.dirs.get(&key).is_some_and(|stored| stored.stats == stats);
        let stamp = self.tick();
        if unchanged {
            if let Some(stored) = self.dirs.get_mut(&key) {
                stored.stamp = stamp;
                stored.is_checked = is_checked;
            }
            return;
        }
        let persists = is_persistable_path(&path);
        self.dirs.insert(key, Stored { path, stats, stamp, is_checked });
        trim_map(&mut self.dirs, limit);
        if persists {
            self.note_change(1);
        }
    }

    pub(super) fn record_pre_load(&mut self, scope: &str) {
        if self.is_loaded || !is_persistable_path(scope) {
            return;
        }
        if !self.dirty_before_load.iter().any(|seen| matches_scope(scope, seen)) {
            self.dirty_before_load.retain(|seen| !matches_scope(seen, scope));
            self.dirty_before_load.push(scope.to_string());
        }
    }
}

fn trim_map(map: &mut HashMap<String, Stored>, limit: usize) {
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

fn merge_loaded(inner: &mut Inner, rows: Vec<DiskRow>, dirty: &[String], limit: usize) {
    let existing = std::mem::take(&mut inner.dirs);
    let mut dropped = 0usize;
    for row in rows {
        if dirty.iter().any(|scope| affects_folder(&row.path, scope)) {
            dropped += 1;
            continue;
        }
        let key = fold_key(&row.path);
        if !existing.contains_key(&key) {
            let stamp = inner.tick();
            inner.dirs.insert(key, Stored { path: row.path, stats: row.stats, stamp, is_checked: false });
        }
    }
    let mut newer: Vec<(String, Stored)> = existing.into_iter().collect();
    newer.sort_by_key(|(_, stored)| stored.stamp);
    for (key, stored) in newer {
        let stamp = inner.tick();
        inner.dirs.insert(key, Stored { stamp, ..stored });
    }
    trim_map(&mut inner.dirs, limit);
    if dropped > 0 {
        inner.note_change(dropped);
    }
}

/// Shared directory stats cache with CRC32 persistence.
pub struct DirStatsCache {
    pub(super) inner: Mutex<Inner>,
    write: Mutex<()>,
    is_loaded: AtomicBool,
    pub(super) limit: usize,
    max_bytes: usize,
}

impl Default for DirStatsCache {
    fn default() -> DirStatsCache {
        DirStatsCache::with_limit(DIRS_MAX)
    }
}

impl DirStatsCache {
    pub fn with_limit(limit: usize) -> DirStatsCache {
        DirStatsCache::with_bounds(limit, FILE_BYTES_MAX as usize)
    }

    pub fn with_bounds(limit: usize, max_bytes: usize) -> DirStatsCache {
        DirStatsCache {
            inner: Mutex::default(),
            write: Mutex::default(),
            is_loaded: AtomicBool::new(false),
            limit,
            max_bytes,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.is_loaded.load(Ordering::Acquire)
    }

    pub fn is_dirty(&self) -> bool {
        self.inner.locked().is_dirty
    }

    /// Whether dirty changes or pre-load invalidations await persistence.
    pub fn needs_flush(&self) -> bool {
        let inner = self.inner.locked();
        inner.is_dirty || !inner.dirty_before_load.is_empty()
    }

    pub fn should_save(&self) -> bool {
        let inner = self.inner.locked();
        inner.is_loaded && inner.is_dirty && inner.pending_writes >= DIRS_FLUSH_BATCH
    }

    pub fn len(&self) -> usize {
        self.inner.locked().dirs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Monotonic epoch bumped on every delta or dirty mutation.
    pub fn epoch(&self) -> u64 {
        self.inner.locked().epoch
    }

    /// Loads from card; transient errors preserve the disk file.
    pub fn load(&self, fs: &dyn Fs) {
        if self.is_loaded.load(Ordering::Acquire) {
            return;
        }
        let loaded = match card::read_kept(fs, DIRS_FILE, FILE_BYTES_MAX) {
            Ok(bytes) => decode(&bytes, self.limit).map_or(Loaded::Rebuild, Loaded::Rows),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Loaded::Missing,
            Err(error) if matches!(error.kind(), io::ErrorKind::FileTooLarge | io::ErrorKind::InvalidData) => {
                Loaded::Rebuild
            }
            Err(_) => Loaded::Failed,
        };
        if matches!(loaded, Loaded::Failed) {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.is_loaded {
            return;
        }
        inner.is_loaded = true;
        self.is_loaded.store(true, Ordering::Release);
        let dirty = std::mem::take(&mut inner.dirty_before_load);
        let rows = match loaded {
            Loaded::Missing | Loaded::Failed => return,
            Loaded::Rebuild => {
                inner.note_change(DIRS_FLUSH_BATCH);
                return;
            }
            Loaded::Rows(rows) => rows,
        };
        merge_loaded(&mut inner, rows, &dirty, self.limit);
    }

    /// Cached stats for `path`, touching its recency stamp.
    pub fn find(&self, path: &str) -> Option<DirStats> {
        self.kept(path).map(|kept| kept.stats)
    }

    /// Like `find`, telling whether the card must be read again.
    pub fn kept(&self, path: &str) -> Option<Kept> {
        let key = fold_key(path);
        let mut inner = self.inner.locked();
        let stamp = inner.tick();
        let stored = inner.dirs.get_mut(&key)?;
        stored.stamp = stamp;
        Some(Kept { stats: stored.stats, needs_walk: stored.stats.is_dirty || !stored.is_checked })
    }

    /// Cached direct item count for `path` when clean.
    pub fn direct_items(&self, path: &str) -> Option<usize> {
        self.find(path).filter(|stats| !stats.is_dirty).map(|stats| stats.direct_items)
    }

    /// Whether `path` or any descendant is cached as a directory.
    pub fn has_dir(&self, path: &str) -> bool {
        let inner = self.inner.locked();
        inner.dirs.values().any(|stored| matches_scope(&stored.path, path))
    }

    /// Stores walked stats unless a mutation bumped `epoch`.
    pub fn put_walked(&self, path: String, stats: DirStats, since: u64) {
        if !path.starts_with('/') {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.epoch != since {
            return;
        }
        inner.insert(path, stats, true, self.limit);
    }

    /// Writes clean SD entries atomically when loaded and changed.
    pub fn save(&self, fs: &dyn Fs) -> io::Result<bool> {
        let _writing = self.write.locked();
        let snapshot = {
            let inner = self.inner.locked();
            if !inner.is_loaded || !inner.is_dirty {
                return Ok(false);
            }
            let mut ordered: Vec<(u64, DiskRow)> = inner
                .dirs
                .values()
                .filter(|stored| !stored.stats.is_dirty && is_persistable_path(&stored.path))
                .map(|stored| (stored.stamp, DiskRow { path: stored.path.clone(), stats: stored.stats }))
                .collect();
            ordered.sort_by_key(|(stamp, _)| *stamp);
            let rows: Vec<DiskRow> = ordered.into_iter().map(|(_, row)| row).collect();
            (inner.generation, inner.pending_writes, rows)
        };
        let (generation, saved_writes, rows) = snapshot;
        let text = encode(&rows, self.max_bytes);
        card::ensure_dirs(fs, dirs::APP)?;
        card::write_whole(fs, DIRS_FILE, text.as_bytes())?;
        let mut inner = self.inner.locked();
        if inner.generation == generation {
            inner.is_dirty = false;
            inner.pending_writes = 0;
        } else {
            inner.pending_writes = inner.pending_writes.saturating_sub(saved_writes);
        }
        Ok(true)
    }

    /// Retries deferred loads, applies pre-load invalidations and saves.
    pub fn flush(&self, fs: &dyn Fs) -> io::Result<bool> {
        let needs_load = {
            let inner = self.inner.locked();
            !inner.is_loaded && (inner.is_dirty || !inner.dirty_before_load.is_empty())
        };
        if needs_load {
            self.load(fs);
        }
        self.save(fs)
    }

    /// Saves when loaded and dirty, ignoring card errors.
    pub fn save_quiet(&self, fs: &dyn Fs) {
        if self.save(fs).is_err() {}
    }
}

#[optimize(speed)]
pub(super) fn fold_key(path: &str) -> String {
    if path.is_ascii() { path.to_ascii_lowercase() } else { paths::folded(path).collect() }
}

pub(super) fn parent_of(path: &str) -> Option<&str> {
    if Storage::ALL.iter().any(|storage| paths::is_same(path, storage.root())) {
        return None;
    }
    Some(paths::parent(path))
}

pub(super) fn matches_scope(path: &str, scope: &str) -> bool {
    scope == "/" || paths::is_same(path, scope) || paths::is_inside(scope, path)
}

pub(super) fn affects_folder(folder: &str, scope: &str) -> bool {
    matches_scope(folder, scope) || matches_scope(scope, folder)
}
