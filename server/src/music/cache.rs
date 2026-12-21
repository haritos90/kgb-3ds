//! Song heads and folder counts cached on the card.

mod format;
mod inner;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::tags::Tags;
use super::{Format, Kind};
use crate::card::{self, dirs};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::storage::MUSIC_FILE;
use format::{decode, encode, is_cacheable_path};
use inner::{Inner, affects_folder, fold_key, matches_scope, merge_loaded};

/// Most song heads kept in memory and on the card.
pub const ENTRIES_MAX: usize = 8_000;
/// Unflushed mutations before a folder read saves to the card.
pub const FLUSH_BATCH: usize = 32;
/// Largest cache file read from or written to the card.
const FILE_BYTES_MAX: u64 = 4 << 20;

/// What probing a sound file found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Cached {
    Song { tags: Tags, format: Format },
    Unplayable { format: &'static str },
}

/// Cached recursive playable song count for one folder.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FolderCount {
    pub songs: usize,
    pub is_capped: bool,
}

/// Payload encoded to or decoded from one cache file row.
pub(super) enum RowKind {
    Entry { size: u64, entry: Cached },
    Folder(FolderCount),
}

/// A row encoded to or decoded from the cache file.
pub(super) struct Row {
    pub(super) path: String,
    pub(super) modified: u64,
    pub(super) kind: RowKind,
}

/// Result of reading and decoding the card file unlocked.
enum Loaded {
    Missing,
    Failed,
    Rebuild,
    Rows(Vec<Row>),
}

/// Shared song cache, loaded and saved off the screen thread.
pub struct Cache {
    inner: Mutex<Inner>,
    write: Mutex<()>,
    is_loaded: AtomicBool,
    limit: usize,
    max_bytes: usize,
}

impl Default for Cache {
    fn default() -> Cache {
        Cache::with_limit(ENTRIES_MAX)
    }
}

impl Cache {
    /// Empty cache bounded to `limit` songs and `limit` counts.
    pub fn with_limit(limit: usize) -> Cache {
        Cache::with_bounds(limit, FILE_BYTES_MAX as usize)
    }

    fn with_bounds(limit: usize, max_bytes: usize) -> Cache {
        Cache { inner: Mutex::default(), write: Mutex::default(), is_loaded: AtomicBool::new(false), limit, max_bytes }
    }

    pub fn is_loaded(&self) -> bool {
        self.is_loaded.load(Ordering::Acquire)
    }

    pub fn is_dirty(&self) -> bool {
        self.inner.locked().is_dirty
    }

    /// Whether dirty changes or pre-load forgets await persistence.
    pub fn needs_flush(&self) -> bool {
        let inner = self.inner.locked();
        inner.is_dirty || !inner.forgotten.is_empty()
    }

    pub fn pending_writes(&self) -> usize {
        self.inner.locked().pending_writes
    }

    /// Whether enough dirty writes collected for a batched save.
    pub fn should_save(&self) -> bool {
        let inner = self.inner.locked();
        inner.is_loaded && inner.is_dirty && inner.pending_writes >= FLUSH_BATCH
    }

    pub fn len(&self) -> usize {
        self.inner.locked().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Monotonic epoch bumped whenever `forget` runs.
    pub fn epoch(&self) -> u64 {
        self.inner.locked().forget_epoch
    }

    /// Loads from card; corrupt rebuilds, transient errors keep disk.
    pub fn load(&self, fs: &dyn Fs) {
        if self.is_loaded.load(Ordering::Acquire) {
            return;
        }
        let loaded = match card::read_capped(fs, MUSIC_FILE, FILE_BYTES_MAX) {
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
        let forgotten = std::mem::take(&mut inner.forgotten);
        let rows = match loaded {
            Loaded::Missing | Loaded::Failed => return,
            Loaded::Rebuild => {
                inner.note_change(FLUSH_BATCH);
                return;
            }
            Loaded::Rows(rows) => rows,
        };
        merge_loaded(&mut inner, rows, &forgotten, self.limit);
    }

    /// Last cached head for `path`, without checking size or mtime.
    pub fn peek(&self, path: &str) -> Option<Cached> {
        let key = fold_key(path);
        self.inner.locked().entries.get(&key).map(|stored| stored.entry.clone())
    }

    /// Cached playable songs inside `root` without card I/O.
    pub fn cached_under(&self, root: &str, limit: usize) -> Vec<(String, u64, Tags, Format)> {
        let root = normalize_root(root);
        if root.is_empty() || limit == 0 {
            return Vec::new();
        }
        let root_parts = root.split('/').filter(|part| !part.is_empty()).count();
        let inner = self.inner.locked();
        let mut out = Vec::new();
        for stored in inner.entries.values() {
            if !is_inside_root(root, &stored.path) {
                continue;
            }
            let concealed = stored
                .path
                .split('/')
                .filter(|part| !part.is_empty())
                .skip(root_parts)
                .any(|part| part.starts_with('.'));
            if concealed {
                continue;
            }
            let Cached::Song { tags, format } = &stored.entry else { continue };
            let matches_ext =
                matches!(Kind::of(paths::name(&stored.path)), Kind::Plays(codec) if codec == format.codec);
            if !matches_ext {
                continue;
            }
            out.push((stored.path.clone(), stored.size, tags.clone(), *format));
            if out.len() >= limit {
                break;
            }
        }
        out
    }

    /// Drops cached entries under `root` absent from `present`.
    pub fn prune_under_if_current<'a>(
        &self,
        root: &str,
        present: impl IntoIterator<Item = &'a str>,
        since: u64,
    ) -> usize {
        let root = normalize_root(root);
        if root.is_empty() {
            return 0;
        }
        let keep: HashSet<String> = present.into_iter().map(fold_key).collect();
        let mut inner = self.inner.locked();
        if inner.forget_epoch != since {
            return 0;
        }
        let before = inner.entries.len();
        inner.entries.retain(|key, stored| !is_inside_root(root, &stored.path) || keep.contains(key));
        let dropped = before - inner.entries.len();
        if dropped > 0 {
            inner.note_change(dropped);
        }
        dropped
    }

    /// Cached head for `path`, `size` and `modified`.
    pub fn find(&self, path: &str, size: u64, modified: u64) -> Option<Cached> {
        let key = fold_key(path);
        let mut inner = self.inner.locked();
        let matches = inner.entries.get(&key).is_some_and(|stored| {
            stored.size == size && (stored.modified == 0 || modified == 0 || stored.modified == modified)
        });
        if !matches {
            return None;
        }
        let stamp = inner.tick();
        let stored = inner.entries.get_mut(&key)?;
        stored.stamp = stamp;
        Some(stored.entry.clone())
    }

    /// Keeps `entry` at `path`, `size` and `modified`.
    pub fn put(&self, path: String, size: u64, modified: u64, entry: Cached) {
        if !is_cacheable_path(&path) {
            return;
        }
        self.inner.locked().insert(path, size, modified, entry, self.limit);
    }

    /// Keeps `entry` unless `forget` ran after `since`.
    pub fn put_if_current(&self, path: String, size: u64, modified: u64, entry: Cached, since: u64) {
        if !is_cacheable_path(&path) {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.forget_epoch != since {
            return;
        }
        inner.insert(path, size, modified, entry, self.limit);
    }

    /// Cached recursive count for `path` at `modified`.
    pub fn find_folder_count(&self, path: &str, modified: u64) -> Option<FolderCount> {
        let key = fold_key(path);
        let mut inner = self.inner.locked();
        let matches = inner.counts.get(&key).is_some_and(|stored| stored.modified == modified);
        if !matches {
            return None;
        }
        let stamp = inner.tick();
        let stored = inner.counts.get_mut(&key)?;
        stored.stamp = stamp;
        Some(stored.count)
    }

    /// Keeps `count` for `path` unless `forget` ran since `since`.
    pub fn put_folder_count_if_current(&self, path: String, modified: u64, count: FolderCount, since: u64) {
        if !is_cacheable_path(&path) {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.forget_epoch != since {
            return;
        }
        inner.insert_count(path, modified, count, self.limit);
    }

    /// Updates `path`'s cached count when stale and drops affected ancestors.
    pub fn reconcile_folder_count(&self, path: &str, count: FolderCount, since: u64) {
        let key = fold_key(path);
        let mut inner = self.inner.locked();
        if inner.forget_epoch != since {
            return;
        }
        let changed = inner.counts.get(&key).is_some_and(|stored| stored.count != count);
        if !changed {
            return;
        }
        let stamp = inner.tick();
        if let Some(stored) = inner.counts.get_mut(&key) {
            stored.count = count;
            stored.stamp = stamp;
        }
        let before = inner.counts.len();
        inner.counts.retain(|_, stored| paths::is_same(&stored.path, path) || !matches_scope(path, &stored.path));
        let dropped = before - inner.counts.len();
        inner.note_change(1 + dropped);
    }

    /// Drops entries and affected folder counts at `path`.
    pub fn forget(&self, path: &str) {
        let mut inner = self.inner.locked();
        inner.forget_epoch += 1;
        let before_entries = inner.entries.len();
        inner.entries.retain(|_, stored| !matches_scope(&stored.path, path));
        let before_counts = inner.counts.len();
        inner.counts.retain(|_, stored| !affects_folder(&stored.path, path));
        let dropped = (before_entries - inner.entries.len()) + (before_counts - inner.counts.len());
        if dropped > 0 {
            inner.note_change(dropped);
        }
        if !inner.is_loaded && !inner.forgotten.iter().any(|seen| matches_scope(path, seen)) {
            inner.forgotten.retain(|seen| !matches_scope(seen, path));
            inner.forgotten.push(path.to_string());
        }
    }

    /// Writes the cache atomically when loaded and changed; false otherwise.
    pub fn save(&self, fs: &dyn Fs) -> io::Result<bool> {
        let _writing = self.write.locked();
        let snapshot = {
            let inner = self.inner.locked();
            if !inner.is_loaded || !inner.is_dirty {
                return Ok(false);
            }
            let mut ordered: Vec<(u64, Row)> = Vec::with_capacity(inner.entries.len() + inner.counts.len());
            ordered.extend(inner.entries.values().map(|stored| {
                let kind = RowKind::Entry { size: stored.size, entry: stored.entry.clone() };
                (stored.stamp, Row { path: stored.path.clone(), modified: stored.modified, kind })
            }));
            ordered.extend(inner.counts.values().map(|stored| {
                (
                    stored.stamp,
                    Row { path: stored.path.clone(), modified: stored.modified, kind: RowKind::Folder(stored.count) },
                )
            }));
            ordered.sort_by_key(|(stamp, _)| *stamp);
            let rows: Vec<Row> = ordered.into_iter().map(|(_, row)| row).collect();
            (inner.generation, inner.pending_writes, rows)
        };
        let (generation, saved_writes, rows) = snapshot;
        let text = encode(&rows, self.max_bytes);
        card::ensure_dirs(fs, dirs::APP)?;
        card::write_whole(fs, MUSIC_FILE, text.as_bytes())?;
        let mut inner = self.inner.locked();
        if inner.generation == generation {
            inner.is_dirty = false;
            inner.pending_writes = 0;
        } else {
            inner.pending_writes = inner.pending_writes.saturating_sub(saved_writes);
        }
        Ok(true)
    }

    /// Retries deferred loads, applies pre-load forgets and saves when dirty.
    pub fn flush(&self, fs: &dyn Fs) -> io::Result<bool> {
        let needs_load = {
            let inner = self.inner.locked();
            !inner.is_loaded && (inner.is_dirty || !inner.forgotten.is_empty())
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

/// Strips trailing slashes while keeping root slash intact.
fn normalize_root(root: &str) -> &str {
    let trimmed = root.trim_end_matches('/');
    if trimmed.is_empty() && root.starts_with('/') { "/" } else { trimmed }
}

/// Whether `path` lies strictly inside normalized `root`.
fn is_inside_root(root: &str, path: &str) -> bool {
    if root == "/" { path.starts_with('/') && path.len() > 1 } else { paths::is_inside(root, path) }
}
