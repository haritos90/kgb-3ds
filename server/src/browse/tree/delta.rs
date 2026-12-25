//! Surgical O(depth) deltas, reconciliation and targeted dirty marking.

use super::format::is_persistable_path;
use super::{DirStats, DirStatsCache, Inner, affects_folder, fold_key, matches_scope, parent_of};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::lock::LockExt;
use crate::paths;

impl Inner {
    /// Shifts the cached folders above `start`; each is counted again.
    pub(super) fn bubble_song_delta(&mut self, start: &str, delta: i64) {
        if delta == 0 {
            return;
        }
        let mut cursor = start;
        while let Some(parent) = parent_of(cursor) {
            let key = fold_key(parent);
            let stamp = self.tick();
            if let Some(stored) = self.dirs.get_mut(&key)
                && apply_song_delta(&mut stored.stats, delta)
            {
                stored.stamp = stamp;
                stored.is_checked = false;
                if is_persistable_path(&stored.path) {
                    self.note_change(1);
                }
            }
            cursor = parent;
        }
    }

    /// Has the songs of `start` and above counted again.
    fn uncheck_ancestors(&mut self, start: &str) {
        let mut cursor = Some(start);
        while let Some(path) = cursor {
            if let Some(stored) = self.dirs.get_mut(&fold_key(path)) {
                stored.is_checked = false;
            }
            cursor = parent_of(path);
        }
    }

    pub(super) fn mark_ancestors_dirty(&mut self, start: &str) {
        let mut cursor = start;
        loop {
            let key = fold_key(cursor);
            if let Some(stored) = self.dirs.get_mut(&key)
                && !stored.stats.is_dirty
            {
                stored.stats.is_dirty = true;
                if is_persistable_path(&stored.path) {
                    self.note_change(1);
                }
            }
            let Some(parent) = parent_of(cursor) else { break };
            cursor = parent;
        }
    }
}

/// Applies signed `delta` to `stats.recursive_songs`; true when mutated.
fn apply_song_delta(stats: &mut DirStats, delta: i64) -> bool {
    if delta == 0 {
        return false;
    }
    if delta > 0 {
        let added = stats.recursive_songs.saturating_add(delta as usize);
        if added >= FOLDER_ENTRIES_MAX {
            stats.recursive_songs = FOLDER_ENTRIES_MAX;
            stats.is_capped = true;
        } else {
            stats.recursive_songs = added;
        }
        return true;
    }
    let sub = delta.unsigned_abs() as usize;
    if stats.is_capped {
        stats.is_dirty = true;
        return true;
    }
    stats.recursive_songs = stats.recursive_songs.saturating_sub(sub);
    true
}

impl DirStatsCache {
    /// Stores settled stats for `path` and bubbles any count delta.
    pub fn settle_folder(&self, path: &str, stats: DirStats, since: u64) {
        if !path.starts_with('/') {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.epoch != since {
            return;
        }
        let previous = inner.dirs.get(&fold_key(path)).map(|stored| stored.stats);
        inner.insert(path.to_string(), stats, true, self.limit);
        if let Some(old) = previous
            && old.is_complete
        {
            let delta = stats.recursive_songs as i64 - old.recursive_songs as i64;
            if delta != 0 {
                if old.is_capped && delta < 0 {
                    if let Some(parent) = parent_of(path) {
                        inner.mark_ancestors_dirty(parent);
                    }
                } else {
                    inner.bubble_song_delta(path, delta);
                }
            }
        }
    }

    /// Reconciles shallow direct counts and bubbles any external delta.
    pub fn reconcile_direct(
        &self,
        path: &str,
        direct_songs: usize,
        direct_items: usize,
        has_subfolders: bool,
        since: u64,
    ) {
        if !path.starts_with('/') {
            return;
        }
        let mut inner = self.inner.locked();
        if inner.epoch != since {
            return;
        }
        let direct_songs = direct_songs.min(FOLDER_ENTRIES_MAX);
        let direct_items = direct_items.min(FOLDER_ENTRIES_MAX);
        let key = fold_key(path);
        let was_checked = inner.dirs.get(&key).is_some_and(|stored| stored.is_checked);
        let previous = inner.dirs.get(&key).map(|stored| stored.stats);
        if !has_subfolders {
            let next = DirStats {
                direct_songs,
                recursive_songs: direct_songs,
                direct_items,
                is_capped: direct_songs >= FOLDER_ENTRIES_MAX,
                is_complete: true,
                is_dirty: false,
            };
            inner.insert(path.to_string(), next, true, self.limit);
            if let Some(old) = previous {
                if !old.is_complete || old.is_dirty {
                    if let Some(parent) = parent_of(path) {
                        inner.mark_ancestors_dirty(parent);
                    }
                } else {
                    let delta = direct_songs as i64 - old.recursive_songs as i64;
                    if delta != 0 {
                        if old.is_capped && delta < 0 {
                            if let Some(parent) = parent_of(path) {
                                inner.mark_ancestors_dirty(parent);
                            }
                        } else {
                            inner.bubble_song_delta(path, delta);
                        }
                    }
                }
            }
            return;
        }
        if let Some(mut old) = previous {
            let was_complete = old.is_complete;
            let was_capped = old.is_capped;
            let delta = direct_songs as i64 - old.direct_songs as i64;
            let items_changed = old.direct_items != direct_items;
            old.direct_songs = direct_songs;
            old.direct_items = direct_items;
            if direct_songs >= FOLDER_ENTRIES_MAX {
                old.is_capped = true;
            }
            if delta != 0 {
                apply_song_delta(&mut old, delta);
            }
            // What came or went may be a folder with songs.
            inner.insert(path.to_string(), old, was_checked && !items_changed, self.limit);
            if delta != 0 {
                if !was_complete || (was_capped && delta < 0) {
                    if let Some(parent) = parent_of(path) {
                        inner.mark_ancestors_dirty(parent);
                    }
                } else {
                    inner.bubble_song_delta(path, delta);
                }
            }
        } else {
            let next = DirStats {
                direct_songs,
                recursive_songs: direct_songs,
                direct_items,
                is_capped: direct_songs >= FOLDER_ENTRIES_MAX,
                is_complete: false,
                is_dirty: false,
            };
            inner.insert(path.to_string(), next, false, self.limit);
        }
    }

    /// Drops the counts of `path`, which could not be read.
    pub fn forget_unread(&self, path: &str, since: u64) {
        let mut inner = self.inner.locked();
        if inner.epoch != since || inner.dirs.remove(&fold_key(path)).is_none() {
            return;
        }
        inner.uncheck_ancestors(path);
        if is_persistable_path(path) {
            inner.note_change(1);
        }
    }

    /// Applies an O(depth) +1 delta for a new file.
    pub fn apply_upload(&self, path: &str, is_song: bool) {
        let Some(parent) = parent_of(path) else { return };
        let mut inner = self.inner.locked();
        inner.epoch += 1;
        inner.record_pre_load(path);
        let parent_key = fold_key(parent);
        let stamp = inner.tick();
        if let Some(stored) = inner.dirs.get_mut(&parent_key) {
            stored.stats.direct_items = stored.stats.direct_items.saturating_add(1).min(FOLDER_ENTRIES_MAX);
            if is_song {
                stored.stats.direct_songs = stored.stats.direct_songs.saturating_add(1).min(FOLDER_ENTRIES_MAX);
                apply_song_delta(&mut stored.stats, 1);
            }
            stored.stamp = stamp;
            if is_persistable_path(&stored.path) {
                inner.note_change(1);
            }
        }
        if is_song {
            inner.bubble_song_delta(parent, 1);
            inner.uncheck_ancestors(parent);
        }
    }

    /// Applies an O(depth) -1 delta or folder drop on delete.
    pub fn apply_delete(&self, path: &str, is_song: bool, is_known_folder: bool) {
        let Some(parent) = parent_of(path) else { return };
        let mut inner = self.inner.locked();
        inner.epoch += 1;
        inner.record_pre_load(path);
        let key = fold_key(path);
        let stored_dir = inner.dirs.get(&key).map(|stored| stored.stats);
        let is_dir = is_known_folder
            || stored_dir.is_some()
            || inner.dirs.values().any(|stored| matches_scope(&stored.path, path));
        if is_dir {
            let before = inner.dirs.len();
            inner.dirs.retain(|_, stored| !matches_scope(&stored.path, path));
            let removed = before - inner.dirs.len();
            if removed > 0 && is_persistable_path(path) {
                inner.note_change(removed);
            }
            if let Some(parent_stored) = inner.dirs.get_mut(&fold_key(parent)) {
                parent_stored.stats.direct_items = parent_stored.stats.direct_items.saturating_sub(1);
                if is_persistable_path(&parent_stored.path) {
                    inner.note_change(1);
                }
            }
            if let Some(old) = stored_dir.filter(|stats| stats.is_complete && !stats.is_dirty && !stats.is_capped) {
                let delta = -(old.recursive_songs as i64);
                if let Some(parent_stored) = inner.dirs.get_mut(&fold_key(parent)) {
                    apply_song_delta(&mut parent_stored.stats, delta);
                }
                inner.bubble_song_delta(parent, delta);
            } else {
                inner.mark_ancestors_dirty(parent);
            }
            inner.uncheck_ancestors(parent);
            return;
        }
        let stamp = inner.tick();
        if let Some(stored) = inner.dirs.get_mut(&fold_key(parent)) {
            stored.stats.direct_items = stored.stats.direct_items.saturating_sub(1);
            if is_song {
                stored.stats.direct_songs = stored.stats.direct_songs.saturating_sub(1);
                apply_song_delta(&mut stored.stats, -1);
            }
            stored.stamp = stamp;
            if is_persistable_path(&stored.path) {
                inner.note_change(1);
            }
        }
        if is_song {
            inner.bubble_song_delta(parent, -1);
            inner.uncheck_ancestors(parent);
        } else if !paths::name(path).contains('.') {
            inner.mark_ancestors_dirty(parent);
        }
    }

    /// Adds an empty folder and increments its parent's direct items.
    pub fn apply_new_folder(&self, path: &str) {
        let Some(parent) = parent_of(path) else { return };
        let mut inner = self.inner.locked();
        inner.epoch += 1;
        inner.record_pre_load(path);
        let empty = DirStats { is_complete: true, ..DirStats::default() };
        inner.insert(path.to_string(), empty, false, self.limit);
        let stamp = inner.tick();
        if let Some(stored) = inner.dirs.get_mut(&fold_key(parent)) {
            stored.stats.direct_items = stored.stats.direct_items.saturating_add(1).min(FOLDER_ENTRIES_MAX);
            stored.stamp = stamp;
            if is_persistable_path(&stored.path) {
                inner.note_change(1);
            }
        }
    }

    /// Marks `scope`, its descendants and its ancestors dirty.
    pub fn mark_dirty_tree(&self, scope: &str) {
        let mut inner = self.inner.locked();
        inner.epoch += 1;
        inner.record_pre_load(scope);
        let mut touched = 0usize;
        for stored in inner.dirs.values_mut() {
            if affects_folder(&stored.path, scope) && !stored.stats.is_dirty {
                stored.stats.is_dirty = true;
                if is_persistable_path(&stored.path) {
                    touched += 1;
                }
            }
        }
        if touched > 0 {
            inner.note_change(touched);
        }
    }

    /// Marks `path` and its ancestors dirty, keeping unrelated subtrees.
    pub fn mark_dirty_ancestors(&self, path: &str) {
        let mut inner = self.inner.locked();
        inner.epoch += 1;
        inner.record_pre_load(path);
        inner.mark_ancestors_dirty(path);
    }
}
