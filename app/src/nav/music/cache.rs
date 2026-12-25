//! Recently visited music folders kept in memory.

use std::sync::Arc;
use std::time::Instant;

use server::browse::{DirStatsCache, FolderCache as SharedCache, Kept};
use server::music::folder::{FolderSongs, Listing, Subfolder};
use server::paths;

use crate::app::App;
use crate::nav::Lane;

/// Most recently visited folders kept in memory.
pub(super) const FOLDERS_MAX: usize = 64;
/// Most total rows kept across cached folders.
pub(super) const ROWS_MAX: usize = 8_000;
/// Idle pause before dirty song metadata flushes off-thread.
pub(super) use crate::period::MUSIC_CACHE_IDLE_FLUSH as IDLE_FLUSH;

/// Syncs the rows of `listing` from `dirs` in RAM.
pub(super) fn sync_listing_counts(
    folder: &str,
    listing: &mut Arc<Listing>,
    dirs: &DirStatsCache,
    is_changed: &dyn Fn(&str) -> bool,
) -> bool {
    let mut changed = false;
    for sub in &listing.folders {
        let child = paths::join(folder, &sub.name);
        let desired = desired_subfolder_state(sub, &child, dirs, is_changed);
        if let Some((state, needs_walk)) = desired
            && (sub.state != state || sub.needs_walk != needs_walk)
        {
            changed = true;
            break;
        }
    }
    if !changed {
        return false;
    }
    let inner = Arc::make_mut(listing);
    for sub in &mut inner.folders {
        let child = paths::join(folder, &sub.name);
        if let Some((state, needs_walk)) = desired_subfolder_state(sub, &child, dirs, is_changed) {
            sub.state = state;
            sub.needs_walk = needs_walk;
        }
    }
    true
}

/// What `sub` must show; none when it stays.
fn desired_subfolder_state(
    sub: &Subfolder,
    path: &str,
    dirs: &DirStatsCache,
    is_changed: &dyn Fn(&str) -> bool,
) -> Option<(FolderSongs, bool)> {
    let Some(Kept { stats, needs_walk }) = dirs.kept(path) else {
        // `dirs` keeps only so many folders.
        return is_changed(path).then_some((sub.state, true));
    };
    let state = FolderSongs::Counted { songs: stats.recursive_songs, is_capped: stats.is_capped };
    stats.is_complete.then_some((state, needs_walk))
}

/// Recently visited folders, oldest first and newest last.
pub(super) struct FolderCache {
    kept: SharedCache<Arc<Listing>>,
    flushing: Lane<()>,
    dirty_since: Option<Instant>,
}

impl Default for FolderCache {
    fn default() -> FolderCache {
        FolderCache { kept: SharedCache::new(FOLDERS_MAX, ROWS_MAX), flushing: Lane::default(), dirty_since: None }
    }
}

impl FolderCache {
    /// Returns `folder`'s cached listing and marks it most recent.
    pub(super) fn find(&mut self, folder: &str) -> Option<Arc<Listing>> {
        self.kept.find(folder)
    }

    /// Keeps `listing` for `folder`, dropping oldest past bounds.
    pub(super) fn keep(&mut self, folder: String, listing: Arc<Listing>) {
        let weight = listing.row_count();
        self.kept.keep(folder, listing, weight);
    }

    /// Lets go of `folder`; changing its listing then copies nothing.
    pub(super) fn release(&mut self, folder: &str) {
        drop(self.kept.take(folder));
    }

    /// Keeps only folders for which `keep` returns true.
    pub(super) fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.kept.retain(|path, _| keep(path));
    }

    /// Drops every cached folder listing.
    pub(super) fn clear(&mut self) {
        self.kept.clear();
    }

    /// Updates cached subfolder counts in RAM from `dirs`.
    pub(super) fn sync_counts(&mut self, dirs: &DirStatsCache, is_changed: &dyn Fn(&str) -> bool) {
        self.kept.retain(|folder, listing| {
            sync_listing_counts(folder, listing, dirs, is_changed);
            true
        });
    }

    /// Whether `path` is known as a folder in memory.
    pub(super) fn has_folder(&self, path: &str) -> bool {
        self.kept.has(path)
    }

    /// Whether dirty metadata waited long enough to flush.
    pub(super) fn is_flush_due(&mut self, needs_flush: bool, now: Instant) -> bool {
        self.flushing.take();
        if !needs_flush {
            self.dirty_since = None;
            return false;
        }
        let since = *self.dirty_since.get_or_insert(now);
        self.flushing.is_free() && now.saturating_duration_since(since) >= IDLE_FLUSH
    }

    /// Runs a background cache flush on its own lane.
    pub(super) fn start_flush(&mut self, app: &App, now: Instant, job: impl FnOnce() + Send + 'static) {
        if self.flushing.start(app, job) {
            self.dirty_since = Some(now);
        }
    }

    #[cfg(test)]
    pub(super) fn with_limit(limit: usize) -> FolderCache {
        FolderCache { kept: SharedCache::new(limit, ROWS_MAX), flushing: Lane::default(), dirty_since: None }
    }

    #[cfg(test)]
    pub(super) fn has(&self, folder: &str) -> bool {
        self.kept.has(folder)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.kept.len()
    }
}
