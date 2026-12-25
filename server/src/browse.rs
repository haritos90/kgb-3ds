//! Shared progressive folder browsing, enrichment and directory stats.

pub mod enrich;
pub mod tree;
pub mod walk;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::paths;
use crate::period::{HIDDEN_COUNT_REST, LIBRARY_AUDIO_YIELD, WRITE_WAIT};
use crate::state::State;

pub use self::enrich::{ENRICH_BATCH_MAX, Viewport, plan_batch, run_batch};
pub use self::tree::{DIRS_MAX, DirStats, DirStatsCache, Kept};
pub use self::walk::{COUNT_DEPTH_MAX, TREE_STEP_DIRS, TreeWalk, WalkProgress, count_recursive};

/// Yields while writes run, returning true when cancelled.
pub fn give_way_until_cancelled(state: &State, cancel: &AtomicBool) -> bool {
    while state.is_writing() {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        thread::sleep(WRITE_WAIT);
    }
    cancel.load(Ordering::Relaxed)
}

/// Yields briefly between background reads while audio plays.
pub fn yield_for_audio(audio_active: Option<&AtomicBool>) {
    if audio_active.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        thread::sleep(LIBRARY_AUDIO_YIELD);
    }
}

/// Lets a playing song read before the next folder.
pub fn rest_for_audio(audio_active: &AtomicBool) {
    if audio_active.load(Ordering::Relaxed) {
        thread::sleep(HIDDEN_COUNT_REST);
    }
}

/// Bounded LRU session cache keyed by card folder path.
pub struct FolderCache<T> {
    kept: VecDeque<(String, T, usize)>,
    max_folders: usize,
    max_weight: usize,
}

impl<T> FolderCache<T> {
    /// Empty cache bounded by folder count and total weight.
    pub fn new(max_folders: usize, max_weight: usize) -> FolderCache<T> {
        FolderCache { kept: VecDeque::new(), max_folders, max_weight }
    }

    /// Returns a cloned value for `folder`, marking it newest.
    pub fn find(&mut self, folder: &str) -> Option<T>
    where
        T: Clone,
    {
        self.find_mut(folder).cloned()
    }

    /// Mutable access to `folder`, marking it most recent.
    pub fn find_mut(&mut self, folder: &str) -> Option<&mut T> {
        let at = self.kept.iter().position(|(path, _, _)| paths::is_same(path, folder))?;
        let entry = self.kept.remove(at)?;
        self.kept.push_back(entry);
        self.kept.back_mut().map(|(_, value, _)| value)
    }

    /// Removes and returns `folder`'s cached value.
    pub fn take(&mut self, folder: &str) -> Option<T> {
        let at = self.kept.iter().position(|(path, _, _)| paths::is_same(path, folder))?;
        self.kept.remove(at).map(|(_, value, _)| value)
    }

    /// Whether `folder` is present in the cache.
    pub fn has(&self, folder: &str) -> bool {
        self.kept.iter().any(|(path, _, _)| paths::is_same(path, folder))
    }

    /// Keeps `value` for `folder`, dropping oldest past bounds.
    pub fn keep(&mut self, folder: String, value: T, weight: usize) {
        self.kept.retain(|(path, _, _)| !paths::is_same(path, &folder));
        if self.max_folders == 0 {
            return;
        }
        self.kept.push_back((folder, value, weight));
        while self.kept.len() > self.max_folders || (self.kept.len() > 1 && self.total_weight() > self.max_weight) {
            self.kept.pop_front();
        }
    }

    /// Keeps entries for which `keep` returns true.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, &mut T) -> bool) {
        self.kept.retain_mut(|(path, value, _)| keep(path, value));
    }

    /// Drops every cached folder.
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    pub fn total_weight(&self) -> usize {
        self.kept.iter().map(|(_, _, weight)| *weight).sum()
    }
}
