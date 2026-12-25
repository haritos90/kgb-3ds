//! Visible-first background song probing and recursive subfolder counting.

mod count;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::browse::{DirStats, ENRICH_BATCH_MAX, Viewport, WalkProgress, give_way_until_cancelled, plan_batch};
use server::card::FOLDER_ENTRIES_MAX;
use server::music::folder::{
    self, FolderSongs, Listing, SongProbe, SongProbed, Subfolder, cmp_natural, is_playable_name, sort_songs,
};
use server::paths;
use server::state::{Kind, Phase, Transfer};
use ui::model::MusicView;
use ui::screens::FILE_LIST_ROWS;

pub(super) use self::count::Counted;
use self::count::{ActiveWalk, CountJob, Place};
use super::list::Row;
use super::{Page, State};
use crate::app::App;

/// Cap on synchronous inline enrichment drain iterations in tests.
const INLINE_STEPS_MAX: usize = 64;
/// Most folders out of sight counted by one job.
const HIDDEN_FOLDERS_MAX: usize = 32;

/// Finished result of one background enrichment step.
pub(super) enum Enriched {
    Songs { generation: u64, folder: String, probed: Vec<(String, SongProbed)> },
    Folders { generation: u64, folder: String, counted: Vec<Counted> },
}

/// Resumable walk and sort flags for the open folder.
#[derive(Default)]
pub(super) struct ProgressState {
    pub(super) walk: Option<ActiveWalk>,
    /// Set while a job counts folders.
    counting: Option<Place>,
    pub(super) needs_resort: bool,
    pub(super) is_capped_read: bool,
    /// A kept listing opened; `dirs` may hold newer counts.
    pub(super) needs_sync: bool,
}

/// Next background enrichment step planned from the viewport.
enum NextWork {
    Songs(Vec<SongProbe>),
    Folders(Vec<String>, Place),
}

impl State {
    /// Cancels any in-flight enrichment step and clears active walk.
    pub(super) fn cancel_enrich(&mut self) {
        if let Some(cancel) = self.enrich_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.progress.walk = None;
        self.progress.needs_resort = false;
    }

    /// Cancels an active tree walk overlapping `path`.
    pub(super) fn cancel_walk_overlapping(&mut self, path: &str) {
        let overlaps = |root: &str| {
            paths::is_same(root, path)
                || root == "/"
                || path == "/"
                || paths::is_inside(root, path)
                || paths::is_inside(path, root)
        };
        let active_overlaps = self.progress.walk.as_ref().is_some_and(|active| overlaps(active.walk.root()));
        let folder_overlaps = self.enrich_cancel.is_some() && overlaps(&self.folder);
        if active_overlaps || folder_overlaps {
            self.generation = self.generation.wrapping_add(1);
            if let Some(cancel) = self.enrich_cancel.take() {
                cancel.store(true, Ordering::Relaxed);
            }
            self.progress.walk = None;
        }
    }

    /// Whether Phase 1 or Phase 2 enrichment is active here.
    pub(super) fn is_enriching(&self) -> bool {
        !self.enriching.is_free()
            || self.progress.walk.is_some()
            || self.listing.as_deref().is_some_and(Listing::needs_enrichment)
    }

    /// Drives enrichment: takes finished batches and starts next micro-batch.
    pub(super) fn pump_enrich(&mut self, app: &App, is_scanned: bool, is_shown: bool) {
        let may_count = is_shown && self.may_count(app);
        self.stop_late_count(may_count);
        for _ in 0..INLINE_STEPS_MAX {
            self.take_enriched(app);
            if !is_scanned
                || !is_shown
                || self.opening.is_some()
                || self.is_stale
                || !self.reading.is_free()
                || app.state.is_writing()
            {
                break;
            }
            if !self.enriching.is_free() {
                break;
            }
            if !self.start_enrich(app, may_count) {
                break;
            }
            // Asynchronous workers return without result; synchronous fake finishes inline.
            if !self.enriching.has_result() {
                break;
            }
        }
        self.take_enriched(app);
    }

    /// Leaves the card to downloads and to the Playing page.
    fn may_count(&self, app: &App) -> bool {
        let is_download = |row: &Arc<Transfer>| row.job().kind == Kind::Download && row.phase() == Phase::Running;
        self.page == Page::List && !app.state.with_transfers(|rows| rows.iter().any(is_download))
    }

    /// Ends a count that must wait, or comes later now.
    fn stop_late_count(&self, may_count: bool) {
        let Some(place) = self.progress.counting else { return };
        let is_due_on_screen = || self.viewport().shown(self.rows()).any(|at| self.row_needs_enrich(at, true));
        let is_late = || place == Place::OutOfSight && is_due_on_screen();
        if (!may_count || is_late())
            && let Some(cancel) = &self.enrich_cancel
        {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn viewport(&self) -> Viewport {
        Viewport { cursor: self.cursor.cursor(), first: self.cursor.first(), visible: FILE_LIST_ROWS }
    }

    /// Plans the highest-priority visible-first batch for the current view.
    fn plan_enrich(&self, may_count: bool) -> Option<NextWork> {
        let listing = self.listing.as_deref()?;
        if !listing.needs_enrichment() {
            return None;
        }
        let total = self.rows();
        let viewport = self.viewport();
        let picked = plan_batch(total, viewport, ENRICH_BATCH_MAX, |idx| self.row_needs_enrich(idx, may_count));
        let Some(&first) = picked.first() else {
            return self.is_searching().then(|| State::plan_hidden(listing, may_count)).flatten();
        };
        match self.row(first)? {
            Row::Folder(_) => Some(self.plan_folders(viewport, first)),
            Row::Song(_, _) => {
                let song_rows = plan_batch(
                    total,
                    viewport,
                    ENRICH_BATCH_MAX,
                    |idx| matches!(self.row(idx), Some(Row::Song(_, song)) if !song.is_probed()),
                );
                let asks: Vec<SongProbe> = song_rows
                    .into_iter()
                    .filter_map(|idx| match self.row(idx) {
                        Some(Row::Song(_, song)) if !song.is_probed() => Some(SongProbe {
                            name: song.name.clone(),
                            size: song.size,
                            modified: song.modified,
                            codec: song.codec,
                        }),
                        _ => None,
                    })
                    .collect();
                (!asks.is_empty()).then_some(NextWork::Songs(asks))
            }
            Row::Other(_) => None,
        }
    }

    /// Picks folders that stand where `first` does.
    fn plan_folders(&self, viewport: Viewport, first: usize) -> NextWork {
        let total = self.rows();
        let shown = viewport.shown(total);
        let (place, most) = if shown.contains(&first) {
            (Place::OnScreen, ENRICH_BATCH_MAX)
        } else {
            (Place::OutOfSight, HIDDEN_FOLDERS_MAX)
        };
        let due = |at: usize| match self.row(at) {
            Some(Row::Folder(folder)) if folder.needs_walk => Some(folder),
            _ => None,
        };
        let is_here = |at: usize| shown.contains(&at) == (place == Place::OnScreen);
        let picked = plan_batch(total, viewport, most, |at| is_here(at) && due(at).is_some());
        NextWork::Folders(picked.into_iter().filter_map(due).map(|folder| folder.name.clone()).collect(), place)
    }

    fn row_needs_enrich(&self, at: usize, may_count: bool) -> bool {
        match self.row(at) {
            Some(Row::Folder(folder)) => may_count && folder.needs_walk,
            Some(Row::Song(_, song)) => !song.is_probed(),
            Some(Row::Other(_)) | None => false,
        }
    }

    /// Picks songs, then folders, that an active search hides.
    fn plan_hidden(listing: &Listing, may_count: bool) -> Option<NextWork> {
        let asks: Vec<SongProbe> = listing
            .songs
            .iter()
            .filter(|song| !song.is_probed())
            .take(ENRICH_BATCH_MAX)
            .map(|song| SongProbe {
                name: song.name.clone(),
                size: song.size,
                modified: song.modified,
                codec: song.codec,
            })
            .collect();
        if !asks.is_empty() {
            return Some(NextWork::Songs(asks));
        }
        let due = listing.folders.iter().filter(|folder| may_count && folder.needs_walk);
        let names: Vec<String> = due.take(HIDDEN_FOLDERS_MAX).map(|folder| folder.name.clone()).collect();
        (!names.is_empty()).then_some(NextWork::Folders(names, Place::OutOfSight))
    }

    /// Launches one visible-first probe or tree-walk micro-batch off-thread.
    fn start_enrich(&mut self, app: &App, may_count: bool) -> bool {
        let Some(work) = self.plan_enrich(may_count) else { return false };
        let generation = self.generation;
        let folder = self.folder.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (fs, state, audio_active) = (app.sd.clone(), app.state.clone(), app.music.audio_active_flag());
        let mut counting = None;
        let started = match work {
            NextWork::Songs(asks) => {
                let songs = self.songs.clone();
                self.enriching.start(app, move || {
                    let pause = || give_way_until_cancelled(&state, &stop);
                    let probed = folder::probe_batch(
                        fs.as_ref(),
                        &folder,
                        asks,
                        &songs,
                        &stop,
                        Some(audio_active.as_ref()),
                        &pause,
                    );
                    Enriched::Songs { generation, folder, probed }
                })
            }
            NextWork::Folders(names, place) => {
                counting = Some(place);
                let dirs = app.dirs.clone();
                let held = self.progress.walk.take().filter(|held| {
                    held.generation == generation && held.folder == folder && held.walk.is_current(&dirs)
                });
                let epoch = dirs.epoch();
                let mut job =
                    CountJob { fs, state, dirs, audio_active, stop, folder: folder.clone(), names, place, held, epoch };
                self.enriching.start(app, move || {
                    let counted = job.run();
                    job.save();
                    Enriched::Folders { generation, folder, counted }
                })
            }
        };
        if started {
            self.enrich_cancel = Some(cancel);
            self.progress.counting = counting;
        }
        started
    }

    /// Applies a finished enrichment micro-batch if generation still matches.
    pub(super) fn take_enriched(&mut self, app: &App) {
        let Some(done) = self.enriching.take() else { return };
        self.enrich_cancel = None;
        self.progress.counting = None;
        match done {
            Enriched::Songs { generation, folder, probed } => {
                if generation != self.generation || folder != self.folder {
                    return;
                }
                self.apply_probed_songs(probed);
            }
            Enriched::Folders { generation, folder, counted } => {
                if generation != self.generation || folder != self.folder {
                    return;
                }
                self.apply_counted(app, counted);
            }
        }
    }

    fn apply_probed_songs(&mut self, probed: Vec<(String, SongProbed)>) {
        if probed.is_empty() {
            return;
        }
        let is_folders = self.music_view == MusicView::Folders;
        let kept = is_folders.then(|| self.row(self.cursor.cursor()).map(Row::id)).flatten();
        let (moved_other, all_probed) = {
            let Some(listing_arc) = self.listing.as_mut() else { return };
            self.folders.release(&self.folder);
            let listing = Arc::make_mut(listing_arc);
            let mut moved_other = false;
            let mut updated_song = false;
            for (name, outcome) in probed {
                let Some(pos) = listing.songs.iter().position(|song| song.name == name) else { continue };
                match outcome {
                    SongProbed::Song(song) => {
                        listing.songs[pos] = song;
                        updated_song = true;
                    }
                    SongProbed::Unplayable(other) => {
                        listing.songs.remove(pos);
                        listing.others.push(other);
                        moved_other = true;
                    }
                }
            }
            if moved_other {
                listing.others.sort_by(|left, right| {
                    cmp_natural(&left.name, &right.name).then_with(|| left.name.cmp(&right.name))
                });
            }
            if updated_song {
                self.progress.needs_resort = true;
            }
            let all_probed = !listing.has_unprobed_songs();
            if all_probed && self.progress.needs_resort {
                sort_songs(&mut listing.songs);
            }
            (moved_other, all_probed)
        };
        let resort_done = all_probed && self.progress.needs_resort;
        if resort_done {
            self.progress.needs_resort = false;
        }
        if moved_other || resort_done || (is_folders && self.is_searching()) {
            self.rebuild_view();
            if is_folders {
                let total = self.rows();
                if let Some(id) = kept
                    && let Some(at) = (0..total).find(|&i| self.row(i).is_some_and(|entry| entry.id() == id))
                {
                    self.cursor.follow(at, total, FILE_LIST_ROWS);
                } else {
                    self.cursor.fit(total, FILE_LIST_ROWS);
                }
            }
        }
        if !self.is_stale
            && !self.is_missing
            && let Some(listing) = self.listing.clone()
        {
            self.folders.keep(self.folder.clone(), listing);
        }
    }

    fn apply_counted(&mut self, app: &App, counted: Vec<Counted>) {
        let Some(listing_arc) = self.listing.as_mut() else { return };
        self.folders.release(&self.folder);
        let listing = Arc::make_mut(listing_arc);
        let mut has_settled = false;
        for Counted { subfolder, progress, walk } in counted {
            if !walk.is_current(&app.dirs) {
                // `dirs` refused the count, so the row waits for another.
                continue;
            }
            let Some(sub) = listing.folders.iter_mut().find(|sub| sub.name == subfolder) else { continue };
            match progress {
                WalkProgress::Tick { songs, is_capped } => {
                    // A kept count stays shown until the walk ends.
                    if !sub.state.is_counted() {
                        sub.state = FolderSongs::Counting { songs, is_capped };
                    }
                    let (generation, folder) = (self.generation, self.folder.clone());
                    self.progress.walk = Some(ActiveWalk { generation, folder, subfolder, walk });
                }
                WalkProgress::Done(stats) => {
                    sub.state = FolderSongs::Counted { songs: stats.recursive_songs, is_capped: stats.is_capped };
                    sub.needs_walk = false;
                    has_settled = true;
                }
                WalkProgress::Failed => {
                    sub.state = FolderSongs::Failed;
                    sub.needs_walk = false;
                }
                WalkProgress::Cancelled => {}
            }
        }
        if has_settled {
            self.settle_folder_stats(app);
        }
        if !self.is_stale
            && !self.is_missing
            && let Some(listing) = self.listing.clone()
        {
            self.folders.keep(self.folder.clone(), listing);
        }
    }

    /// Writes complete recursive stats for `self.folder` once subfolders settle.
    pub(super) fn settle_folder_stats(&self, app: &App) {
        if self.progress.is_capped_read || self.is_missing || self.is_stale {
            return;
        }
        let Some(listing) = self.listing.as_deref() else { return };
        if !listing.folders.iter().all(Subfolder::is_known) {
            return;
        }
        let existing = app.dirs.find(&self.folder);
        let unplayable = listing.others.iter().filter(|other| is_playable_name(&other.name)).count();
        let direct_songs = listing.songs.len().saturating_add(unplayable);
        let direct_items = existing.map_or(listing.row_count(), |stats| stats.direct_items);
        let nested = listing.folders.iter().map(Subfolder::songs).fold(0usize, usize::saturating_add);
        let total = direct_songs.saturating_add(nested);
        let is_capped = total > FOLDER_ENTRIES_MAX || listing.has_capped_folders();
        let settled = DirStats {
            direct_songs: direct_songs.min(FOLDER_ENTRIES_MAX),
            recursive_songs: total.min(FOLDER_ENTRIES_MAX),
            direct_items: direct_items.min(FOLDER_ENTRIES_MAX),
            is_capped,
            is_complete: true,
            is_dirty: false,
        };
        app.dirs.settle_folder(&self.folder, settled, app.dirs.epoch());
    }
}
