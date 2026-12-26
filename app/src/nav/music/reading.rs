//! Phase 0 shallow folder reads, surgical invalidation and cache persistence.

use std::mem;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use server::browse::{DirStatsCache, give_way_until_cancelled};
use server::music::cache::Cache as SongCache;
use server::music::folder::{self, Listing};
use server::music::player::Command;
use server::paths;
use server::period::SLOW_LISTING;
use server::state::{FinishedJob, Job, JobEnd, Kind, Subject};
use ui::model::MusicView;
use ui::screens::FILE_LIST_ROWS;

use super::cache::sync_listing_counts;
use super::options::{ListPage, ListView};
use super::{InFlight, Opening, RowCursor, State};
use crate::app::App;

/// Whether `outer` holds `inner`; the root holds everything.
pub(super) fn holds(outer: &str, inner: &str) -> bool {
    outer == "/" || paths::is_inside(outer, inner)
}

/// Whether `job`, now ended, may have changed `folder`.
pub(super) fn changes(job: &Job, folder: &str) -> bool {
    let named = match &job.subject {
        Subject::Path(path) | Subject::InFolder { folder: path, .. } => Some(path.as_str()),
        _ => None,
    };
    let touches = |path: &str| paths::is_same(path, folder) || holds(folder, path) || holds(path, folder);
    match job.kind {
        Kind::Upload | Kind::Replace | Kind::Delete | Kind::Rename | Kind::NewFolder => named.is_none_or(touches),
        // Their subject does not say where they wrote.
        Kind::Copy | Kind::Move | Kind::Extract | Kind::Convert | Kind::Undo => true,
        _ => false,
    }
}

/// Drops song metadata when `job` may have changed files.
fn forget_songs(songs: &SongCache, job: &Job) {
    match job.kind {
        Kind::Upload | Kind::Replace | Kind::Delete => match &job.subject {
            Subject::Path(path) | Subject::InFolder { folder: path, .. } => songs.forget(path),
            Subject::Items(_) | Subject::None => songs.forget("/"),
            _ => {}
        },
        Kind::Rename => match &job.subject {
            Subject::Path(path) => songs.forget(paths::parent(path)),
            Subject::InFolder { folder: path, .. } => songs.forget(path),
            Subject::Items(_) | Subject::None => songs.forget("/"),
            _ => {}
        },
        Kind::Copy | Kind::Move | Kind::Extract | Kind::Convert | Kind::Undo => songs.forget("/"),
        _ => {}
    }
}

impl State {
    /// Opens `folder` from cache, else reads while keeping current list.
    pub(super) fn open(&mut self, folder: String, left: Option<String>, now: Instant) {
        self.cancel_collect();
        self.cancel_resume_start();
        self.generation = self.generation.wrapping_add(1);
        self.cancel_enrich();
        self.cancel_in_flight();
        if let Some(listing) = self.folders.find(&folder) {
            self.apply_opened(folder, listing, false, left);
            return;
        }
        if self.listing.is_none() {
            self.folder = folder;
            self.is_missing = false;
            self.progress.is_capped_read = false;
            self.opening = None;
            self.cursor = RowCursor::default();
            self.search.clear();
            self.view = ListView::default();
            self.list_page = ListPage::Browse;
            self.is_stale = true;
            return;
        }
        self.opening = Some(Opening { folder, left, started: now, is_slow: false });
    }

    /// Switches to a new music root folder from settings.
    pub(super) fn reset_root(&mut self, root: String) {
        self.cancel_collect();
        self.cancel_resume_start();
        self.cancel_library_scan();
        self.library = None;
        self.library_freshness = super::views::LibraryFreshness::Stale;
        if matches!(self.music_view, MusicView::Artists | MusicView::Albums) {
            self.location = super::views::Location::of(self.music_view);
            self.view_rows.clear();
            self.tally = super::views::Tally::default();
        }
        self.covers.clear();
        self.generation = self.generation.wrapping_add(1);
        self.cancel_enrich();
        self.cancel_in_flight();
        self.root = root.clone();
        if let Some(listing) = self.folders.find(&root) {
            self.apply_opened(root, listing, false, None);
            return;
        }
        self.folder = root;
        self.listing = None;
        self.is_missing = false;
        self.progress.is_capped_read = false;
        self.opening = None;
        self.cursor = RowCursor::default();
        self.search.clear();
        self.view = ListView::default();
        self.list_page = ListPage::Browse;
        self.is_stale = true;
    }

    /// Signals any active open read to stop early.
    pub(super) fn cancel_in_flight(&mut self) {
        if let Some(flight) = &self.in_flight {
            flight.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Shows an opened folder and moves the cursor onto `left`.
    pub(super) fn apply_opened(
        &mut self,
        folder: String,
        listing: Arc<Listing>,
        is_missing: bool,
        left: Option<String>,
    ) {
        self.cancel_collect();
        self.cancel_resume_start();
        self.generation = self.generation.wrapping_add(1);
        self.cancel_enrich();
        self.folder = folder;
        self.is_missing = is_missing;
        self.progress.is_capped_read = false;
        self.progress.needs_resort = listing.has_unprobed_songs();
        self.progress.needs_sync = true;
        let left = left.and_then(|name| listing.folders.iter().position(|sub| sub.name == name));
        self.listing = Some(listing);
        self.rebuild_view();
        if self.music_view == MusicView::Folders {
            self.cursor = RowCursor::default();
            self.search.clear();
            self.list_page = ListPage::Browse;
            let total = self.rows();
            if let Some(at) = left {
                self.cursor.follow(at, total, FILE_LIST_ROWS);
            } else {
                self.cursor.fit(total, FILE_LIST_ROWS);
            }
        }
        self.opening = None;
        self.is_stale = false;
    }

    pub(super) fn slow_opening(&self) -> Option<&Opening> {
        self.opening.as_ref().filter(|opening| opening.is_slow)
    }

    /// Flushes song, directory, playlist, and resume data at shutdown.
    pub fn keep_cache(&mut self, app: &App) {
        drop(self.songs.flush(app.sd.as_ref()));
        drop(app.dirs.flush(app.sd.as_ref()));
        drop(self.playlists.flush(app.sd.as_ref(), &app.state));
        self.follow_resume_source();
        self.resume.flush_sync(app.sd.as_ref());
    }

    /// Whether `path` is known in RAM as a folder.
    pub fn is_known_folder(&self, path: &str) -> bool {
        if self.folders.has_folder(path) || paths::is_same(&self.folder, path) {
            return true;
        }
        self.listing.as_deref().is_some_and(|listing| {
            paths::is_same(&self.folder, paths::parent(path))
                && listing.folders.iter().any(|sub| paths::is_same(&sub.name, paths::name(path)))
        })
    }

    /// Reads between frames too, once the start scan is read.
    pub fn keep_ready(&mut self, app: &App, is_scanned: bool, is_shown: bool) -> bool {
        self.keep_read(app, is_scanned, is_shown, app.state.now())
    }

    /// Follows the setting, takes reads, enriches and flushes idle caches.
    pub(super) fn keep_read(&mut self, app: &App, is_scanned: bool, is_shown: bool, now: Instant) -> bool {
        self.title_scan = if is_scanned { super::TitleScan::Done } else { super::TitleScan::Waiting };
        let root = app.state.settings().music_folder;
        if root.as_str() != self.root {
            self.reset_root(root.as_str().to_string());
        }
        self.take_read();
        self.start_read(app, is_scanned, is_shown);
        self.take_read();
        if self.music_view == MusicView::Folders {
            if is_shown
                && mem::take(&mut self.progress.needs_sync)
                && let Some(listing) = &mut self.listing
                && sync_listing_counts(&self.folder, listing, &app.dirs, &|_| false)
            {
                self.settle_folder_stats(app);
            }
            self.pump_enrich(app, is_scanned, is_shown);
        } else {
            self.take_enriched(app);
        }
        self.flush_idle(app, is_scanned, now);
        self.keep_playlists(app, is_scanned, is_shown, now);
        let has_resume = self.keep_resume(app, is_scanned, now);
        self.keep_library(app, is_scanned, is_shown);
        if let Some(opening) = &mut self.opening {
            opening.is_slow |= now.saturating_duration_since(opening.started) >= SLOW_LISTING;
        }
        has_resume
    }

    /// Applies one finished job surgically to song and folder caches.
    pub fn on_job_ended(&mut self, app: &App, ended: &FinishedJob) {
        let job = &ended.job;
        let mut playlists_changed = false;
        for (from, to) in &ended.moved {
            playlists_changed |= self.playlists.remap_prefix(from, to) > 0;
            if app.music.view().is_live() || self.awaiting_play.is_some() || app.music.refusal().is_some() {
                app.music.send(app, Command::RemapPaths { from: from.clone(), to: to.clone() });
            }
            self.remap_open_targets(from, to);
            self.remap_resume_if_moved(app, from, to);
        }
        for (path, _) in &ended.deleted {
            self.forget_resume_if_deleted(app, path);
        }
        if changes(job, "/") {
            self.playlist_io.invalidate_checked();
        }
        if playlists_changed {
            self.flush_playlists_soon(app);
            if self.music_view == MusicView::Playlists {
                self.resort_library_keeping_cursor();
            }
        }
        forget_songs(&self.songs, job);
        self.covers.invalidate(job, &self.root);
        if changes(job, &self.root) {
            self.mark_library_stale();
        }
        if let Some(path) = surgical_path(ended) {
            self.apply_surgical(path, job, &app.dirs);
            return;
        }
        self.folders.retain(|folder| !changes(job, folder));
        self.sync_counts_from_dirs(&app.dirs, &|folder| changes(job, folder));
        self.is_stale |= changes(job, &self.folder);
        if let Some(flight) = &mut self.in_flight
            && changes(job, &flight.folder)
        {
            flight.is_stale = true;
        }
    }

    /// Updates open picker or song options path after move.
    fn remap_open_targets(&mut self, from: &str, to: &str) {
        if let Some(picker) = &mut self.playing_picker
            && let Some(next) = paths::remap_prefix(&picker.path, from, to)
        {
            picker.path = next;
        }
        match &mut self.list_page {
            ListPage::SongOptions { target, .. } => {
                if let Some(next) = paths::remap_prefix(&target.path, from, to) {
                    target.path = next;
                }
            }
            ListPage::PlaylistPicker(picker) => {
                if let Some(next) = paths::remap_prefix(&picker.path, from, to) {
                    picker.path = next;
                }
            }
            _ => {}
        }
    }

    /// Runs a full cache invalidation sweep after finished-ring overflow.
    pub fn on_browse_overflow(&mut self, app: &App) {
        self.songs.forget("/");
        self.generation = self.generation.wrapping_add(1);
        self.cancel_enrich();
        self.folders.clear();
        self.sync_counts_from_dirs(&app.dirs, &|_| true);
        self.covers.clear();
        self.mark_library_stale();
        self.playlist_io.invalidate_checked();
        self.reverify_resume_if_idle(app);
        self.is_stale = true;
        if let Some(flight) = &mut self.in_flight {
            flight.is_stale = true;
        }
    }

    /// Evicts immediate folder and syncs ancestor counts in RAM.
    fn apply_surgical(&mut self, path: &str, job: &Job, dirs: &DirStatsCache) {
        let parent = paths::parent(path);
        let affects_folder = |folder: &str| {
            paths::is_same(folder, parent)
                || (job.kind == Kind::Delete && (paths::is_same(folder, path) || holds(path, folder)))
        };
        self.cancel_walk_overlapping(path);
        self.folders.retain(|folder| !affects_folder(folder));
        self.sync_counts_from_dirs(dirs, &|folder| changes(job, folder));
        if affects_folder(&self.folder) {
            self.is_stale = true;
        }
        if let Some(flight) = &mut self.in_flight
            && affects_folder(&flight.folder)
        {
            flight.is_stale = true;
        }
    }

    /// Syncs subfolder rows in RAM from `dirs` without card reads.
    fn sync_counts_from_dirs(&mut self, dirs: &DirStatsCache, is_changed: &dyn Fn(&str) -> bool) {
        self.folders.sync_counts(dirs, is_changed);
        if let Some(listing) = &mut self.listing {
            sync_listing_counts(&self.folder, listing, dirs, is_changed);
        }
    }

    /// Persists debounced song and directory caches off-thread once idle.
    fn flush_idle(&mut self, app: &App, is_scanned: bool, now: Instant) {
        let needs = self.songs.needs_flush() || app.dirs.needs_flush();
        let audio_active = app.music.audio_active_flag();
        let is_playing = audio_active.load(Ordering::Relaxed);
        let can_flush = is_scanned
            && !is_playing
            && !app.state.is_writing()
            && self.opening.is_none()
            && !self.is_stale
            && self.reading.is_free()
            && self.enriching.is_free();
        if self.folders.is_flush_due(needs, now) && can_flush {
            let (fs, songs, dirs) = (app.sd.clone(), self.songs.clone(), app.dirs.clone());
            self.folders.start_flush(app, now, move || {
                if !audio_active.load(Ordering::Relaxed) {
                    drop(songs.flush(fs.as_ref()));
                }
                if !audio_active.load(Ordering::Relaxed) {
                    drop(dirs.flush(fs.as_ref()));
                }
            });
        }
    }

    /// Picks up a finished shallow folder read, discarding cancelled ones.
    pub(super) fn take_read(&mut self) {
        let Some((id, path, read)) = self.reading.take() else { return };
        let flight = self.in_flight.take();
        let was_stale = flight.as_ref().is_none_or(|flight| flight.id != id || flight.is_stale);
        if let Ok(shallow) = &read
            && shallow.is_cancelled
        {
            if path == self.folder && (self.opening.is_some() || was_stale) {
                self.is_stale = true;
            }
            return;
        }
        let is_missing = read.is_err();
        let (listing, is_capped) = match read {
            Ok(shallow) => (Arc::new(shallow.listing), shallow.is_capped),
            Err(_) => (Arc::new(Listing::default()), false),
        };
        if let Some(opening) = self.opening.as_ref().filter(|opening| opening.folder == path) {
            let target = opening.folder.clone();
            let left = opening.left.clone();
            if !is_missing && !was_stale {
                self.folders.keep(path, listing.clone());
            }
            self.apply_opened(target, listing, is_missing, left);
            self.progress.is_capped_read = is_capped;
            self.is_stale = was_stale;
        } else if path == self.folder {
            if !is_missing && !was_stale {
                self.folders.keep(path, listing.clone());
            }
            if self.opening.is_some() {
                self.is_stale = true;
            } else {
                self.generation = self.generation.wrapping_add(1);
                self.cancel_enrich();
                self.is_missing = is_missing;
                self.progress.is_capped_read = is_capped;
                self.progress.needs_resort = listing.has_unprobed_songs();
                self.progress.needs_sync = true;
                self.listing = Some(listing);
                self.rebuild_view();
                if self.music_view == MusicView::Folders {
                    self.cursor.fit(self.rows(), FILE_LIST_ROWS);
                }
                self.is_stale = was_stale;
            }
        }
    }

    /// Starts shallow read; awaited opens skip write waits.
    fn start_read(&mut self, app: &App, is_scanned: bool, is_shown: bool) {
        let is_opening = self.opening.is_some();
        let target = self
            .opening
            .as_ref()
            .map(|opening| opening.folder.as_str())
            .or_else(|| self.is_stale.then_some(self.folder.as_str()));
        let Some(target) = target else { return };
        let is_awaited = is_shown && (self.listing.is_none() || is_opening);
        let is_held = !is_scanned || (!is_awaited && app.state.is_writing());
        if is_held || !self.reading.is_free() {
            return;
        }
        let path = target.to_string();
        self.next_read += 1;
        let id = self.next_read;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (fs, state, songs, dirs) = (app.sd.clone(), app.state.clone(), self.songs.clone(), app.dirs.clone());
        let work_path = path.clone();
        let started = self.reading.start(app, move || {
            let pause = || {
                if is_awaited { stop.load(Ordering::Relaxed) } else { give_way_until_cancelled(&state, &stop) }
            };
            let read = folder::read_shallow(fs.as_ref(), &work_path, &songs, &dirs, &stop, &pause);
            (id, work_path, read)
        });
        if started {
            self.in_flight = Some(InFlight { id, folder: path, is_stale: false, cancel });
            if !is_opening {
                self.is_stale = false;
            }
        }
    }
}

/// Returns the single mutated path when surgical delta handling applies.
fn surgical_path(ended: &FinishedJob) -> Option<&str> {
    if ended.end != JobEnd::Done {
        return None;
    }
    match (ended.job.kind, &ended.job.subject) {
        (Kind::Upload | Kind::Replace | Kind::Delete | Kind::NewFolder, Subject::Path(path)) => Some(path.as_str()),
        _ => None,
    }
}
