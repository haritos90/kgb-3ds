//! Off-thread playlist existence checks, pruning, and I/O lanes.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use server::browse::{give_way_until_cancelled, yield_for_audio};
use server::paths;
use server::platform::Fs;
use server::state::State as ServerState;

use crate::nav::Lane;

/// Tracks checked between write pauses and audio yields.
const PLAYLIST_YIELD_EVERY: usize = 8;
/// Most playlists kept in the missing-track LRU cache.
pub(super) const CHECKED_PLAYLISTS_MAX: usize = 16;

/// Result of an off-thread playlist track existence check.
pub(super) struct MissingCheck {
    pub id: u64,
    pub playlist_id: String,
    pub stamp: u64,
    pub missing: Option<HashSet<String>>,
}

/// Result of an off-thread playlist missing-track prune.
pub(super) struct PrunedPlaylist {
    pub id: u64,
    pub playlist_id: String,
    pub stamp: u64,
    pub pruned: usize,
    pub is_cancelled: bool,
}

/// Missing tracks of one playlist, until it gains a path.
pub(super) struct CheckedPlaylist {
    pub playlist_id: String,
    pub stamp: u64,
    pub missing: HashSet<String>,
}

/// Off-thread load, save, check, and prune lanes for playlists.
#[derive(Default)]
pub(in crate::nav::music) struct Io {
    pub(super) loading: Lane<()>,
    pub(super) saving: Lane<()>,
    pub(super) checking: Lane<MissingCheck>,
    pub(super) pruning: Lane<PrunedPlaylist>,
    pub(super) checked: VecDeque<CheckedPlaylist>,
    pub(super) check_in_flight: Option<u64>,
    pub(super) check_target: Option<(String, u64)>,
    pub(super) check_cancel: Option<Arc<AtomicBool>>,
    pub(super) prune_in_flight: Option<u64>,
    pub(super) prune_cancel: Option<Arc<AtomicBool>>,
    pub(super) next_check: u64,
    pub(super) last_load_try: Option<Instant>,
    pub(super) last_save_try: Option<Instant>,
    /// Whether the screens follow the saved lists already.
    pub(super) knows_saved: bool,
    /// When START began to wait for a save.
    pub(super) closing_since: Option<Instant>,
    /// Whether loaded rows wait to be drawn over early ones.
    pub(in crate::nav::music) has_undrawn: bool,
}

impl Io {
    pub(in crate::nav::music) fn is_moving(&self) -> bool {
        self.has_undrawn
            || self.loading.has_result()
            || self.saving.has_result()
            || self.checking.has_result()
            || self.pruning.has_result()
    }

    /// Cancels any in-flight playlist missing-track check.
    pub(in crate::nav::music) fn cancel_check(&mut self) {
        self.check_in_flight = None;
        self.check_target = None;
        if let Some(cancel) = self.check_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Clears cached missing-track status after a file change.
    pub(in crate::nav::music) fn invalidate_checked(&mut self) {
        self.next_check = self.next_check.wrapping_add(1);
        self.cancel_check();
        self.prune_in_flight = None;
        if let Some(cancel) = self.prune_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.checked.clear();
    }

    pub(super) fn checked_for(&self, id: &str, stamp: u64) -> Option<&CheckedPlaylist> {
        self.checked.iter().find(|entry| entry.playlist_id == id && entry.stamp == stamp)
    }

    /// Promotes a cached entry to most-recent; false on miss.
    pub(super) fn touch_checked(&mut self, id: &str, stamp: u64) -> bool {
        let Some(pos) = self.checked.iter().position(|entry| entry.playlist_id == id && entry.stamp == stamp) else {
            return false;
        };
        if let Some(entry) = self.checked.remove(pos) {
            self.checked.push_back(entry);
        }
        true
    }

    /// Stores a checked playlist within the bounded LRU cache.
    pub(super) fn put_checked(&mut self, next: CheckedPlaylist) {
        self.checked.retain(|entry| entry.playlist_id != next.playlist_id);
        while self.checked.len() >= CHECKED_PLAYLISTS_MAX {
            self.checked.pop_front();
        }
        self.checked.push_back(next);
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn has_checked(&self) -> bool {
        !self.checked.is_empty()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn has_checked_playlist(&self, id: &str, stamp: u64) -> bool {
        self.checked_for(id, stamp).is_some()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn checked_len(&self) -> usize {
        self.checked.len()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn check_cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.check_cancel.clone()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn is_check_free(&self) -> bool {
        self.checking.is_free()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn prune_cancel_flag(&self) -> Option<Arc<AtomicBool>> {
        self.prune_cancel.clone()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn is_prune_free(&self) -> bool {
        self.pruning.is_free()
    }

    #[cfg(test)]
    pub(in crate::nav::music) fn is_io_idle(&self) -> bool {
        self.loading.is_free() && self.saving.is_free() && self.checking.is_free() && self.pruning.is_free()
    }
}

pub(in crate::nav::music) fn fold_key(path: &str) -> String {
    paths::folded(path).collect()
}

/// Whether `path` is confirmed absent or a directory.
pub(in crate::nav::music) fn is_missing_audio(fs: &dyn Fs, path: &str) -> bool {
    match fs.stat(path) {
        Ok(entry) => entry.is_folder,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// Scans `tracks` off-thread for missing files; none when cancelled.
pub(in crate::nav::music) fn find_missing_tracks(
    fs: &dyn Fs,
    state: &ServerState,
    tracks: &[String],
    cancel: &AtomicBool,
    audio_active: Option<&AtomicBool>,
    wait_first: bool,
) -> Option<HashSet<String>> {
    let mut missing = HashSet::new();
    for (idx, path) in tracks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if (wait_first || idx > 0)
            && idx.is_multiple_of(PLAYLIST_YIELD_EVERY)
            && give_way_until_cancelled(state, cancel)
        {
            return None;
        }
        if is_missing_audio(fs, path) {
            missing.insert(fold_key(path));
        }
        if (idx + 1).is_multiple_of(PLAYLIST_YIELD_EVERY) && !cancel.load(Ordering::Relaxed) {
            yield_for_audio(audio_active);
        }
    }
    (!cancel.load(Ordering::Relaxed)).then_some(missing)
}
