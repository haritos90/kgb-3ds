//! Progressive off-thread library scan orchestration and RAM cache seed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use server::browse::{DirStatsCache, give_way_until_cancelled};
use server::music::cache::Cache as SongCache;
use server::music::library::{self, LibraryIndex, LibraryProgress, ScanControl};
use server::platform::Fs;
use server::state::State as ServerState;
use ui::model::MusicView;
use ui::screens::FILE_LIST_ROWS;

use super::ViewRow;
use crate::app::App;
use crate::nav::Signals;
use crate::nav::music::State;

/// Freshness of the cached library index relative to card files.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::nav::music) enum LibraryFreshness {
    #[default]
    Fresh,
    Stale,
    Seeded,
}

impl LibraryFreshness {
    pub(in crate::nav::music) fn is_stale(self) -> bool {
        self != LibraryFreshness::Fresh
    }
}

/// Finished off-thread library scan result.
pub(in crate::nav::music) struct LibraryRead {
    pub id: u64,
    pub root: String,
    pub index: LibraryIndex,
}

/// Active off-thread library scan state.
pub(in crate::nav::music) struct LibraryScan {
    pub id: u64,
    pub root: String,
    pub cancel: Arc<AtomicBool>,
    pub progress: Arc<LibraryProgress>,
    pub seen_revision: u32,
}

impl LibraryScan {
    /// Whether an active scan has a newer snapshot waiting.
    pub(in crate::nav::music) fn has_unseen_update(&self) -> bool {
        !self.cancel.load(AtomicOrdering::Relaxed) && self.progress.revision() != self.seen_revision
    }
}

/// Bundled off-thread inputs for a progressive library scan.
struct ScanJob {
    id: u64,
    root: String,
    fs: Arc<dyn Fs>,
    songs: Arc<SongCache>,
    dirs: Arc<DirStatsCache>,
    cancel: Arc<AtomicBool>,
    progress: Arc<LibraryProgress>,
    audio_active: Arc<AtomicBool>,
    state: Arc<ServerState>,
    signals: &'static Signals,
}

impl ScanJob {
    fn run(self) -> LibraryRead {
        let pause = || {
            give_way_until_cancelled(&self.state, &self.cancel);
        };
        let is_closing = || self.state.is_closing();
        let control = ScanControl {
            cancel: &self.cancel,
            progress: Some(&self.progress),
            dirs: Some(&self.dirs),
            audio_active: Some(&self.audio_active),
            give_way: &pause,
            on_progress: &|| self.signals.mark_finished(),
            is_closing: &is_closing,
        };
        let index = library::scan(self.fs.as_ref(), &self.root, &self.songs, &control);
        LibraryRead { id: self.id, root: self.root, index }
    }
}

impl State {
    pub(in crate::nav::music) fn is_library_view(&self) -> bool {
        matches!(self.music_view, MusicView::Artists | MusicView::Albums)
    }

    pub(in crate::nav::music) fn is_library_busy(&self) -> bool {
        self.is_library_view() && (self.library_scan.is_some() || self.library.is_none())
    }

    pub(in crate::nav::music) fn mark_library_stale(&mut self) {
        if self.library_freshness == LibraryFreshness::Fresh {
            self.library_freshness = LibraryFreshness::Stale;
        }
        if let Some(scan) = &self.library_scan {
            scan.cancel.store(true, AtomicOrdering::Relaxed);
        }
    }

    pub(in crate::nav::music) fn cancel_library_scan(&mut self) {
        if let Some(scan) = self.library_scan.take() {
            scan.cancel.store(true, AtomicOrdering::Relaxed);
        }
    }

    /// Seeds `self.library` from RAM cache without card I/O.
    pub(super) fn seed_library_from_cache(&mut self) -> bool {
        if self.library.is_some() || !self.songs.is_loaded() || self.root.is_empty() {
            return false;
        }
        let Some(seed) = library::seed_from_cache(&self.root, &self.songs) else {
            return false;
        };
        self.library = Some(Arc::new(seed));
        self.library_freshness = LibraryFreshness::Seeded;
        true
    }

    /// Rebuilds library rows while keeping the selected row.
    fn apply_library_update(&mut self) {
        let kept = self.view_rows.get(self.cursor.cursor()).map(ViewRow::id);
        self.rebuild_library_view();
        let total = self.view_rows.len();
        if let Some(id) = kept
            && let Some(at) = self.view_rows.iter().position(|row| row.id() == id)
        {
            self.cursor.follow(at, total, FILE_LIST_ROWS);
        } else {
            self.cursor.fit(total, FILE_LIST_ROWS);
        }
    }

    /// Starts, streams, and completes the off-thread library index scan.
    pub(in crate::nav::music) fn keep_library(&mut self, app: &App, is_scanned: bool, is_shown: bool) {
        if let Some(done) = self.library_lane.take() {
            let matches = self.library_scan.as_ref().is_some_and(|scan| scan.id == done.id && scan.root == done.root);
            if matches {
                let was_cancelled =
                    self.library_scan.as_ref().is_some_and(|scan| scan.cancel.load(AtomicOrdering::Relaxed));
                self.library_scan = None;
                if !was_cancelled && done.root == self.root {
                    self.library = Some(Arc::new(done.index));
                    self.library_freshness = LibraryFreshness::Fresh;
                    if self.is_library_view() {
                        self.apply_library_update();
                    }
                }
            }
        }
        if self.is_library_view()
            && let Some(scan) = &mut self.library_scan
            && !scan.cancel.load(AtomicOrdering::Relaxed)
            && scan.root == self.root
            && scan.has_unseen_update()
            && let Some((rev, snapshot)) = scan.progress.try_take_snapshot()
        {
            scan.seen_revision = rev;
            self.library = Some(snapshot);
            self.apply_library_update();
        }
        if self.is_library_view() && self.library.is_none() && self.seed_library_from_cache() {
            self.apply_library_update();
        }
        let wants = is_shown && self.is_library_view() && (self.library.is_none() || self.library_freshness.is_stale());
        if wants
            && is_scanned
            && self.library_lane.is_free()
            && self.library_scan.is_none()
            && !self.root.is_empty()
            && !app.state.is_closing()
        {
            let is_awaited = self.library.is_none() || self.library_freshness == LibraryFreshness::Seeded;
            if is_awaited || !app.state.is_writing() {
                self.next_library += 1;
                let id = self.next_library;
                let cancel = Arc::new(AtomicBool::new(false));
                let progress = Arc::new(LibraryProgress::default());
                let root = self.root.clone();
                let job = ScanJob {
                    id,
                    root: root.clone(),
                    fs: app.sd.clone(),
                    songs: self.songs.clone(),
                    dirs: app.dirs.clone(),
                    cancel: cancel.clone(),
                    progress: progress.clone(),
                    audio_active: app.music.audio_active_flag(),
                    state: app.state.clone(),
                    signals: app.signals,
                };
                if self.library_lane.start(app, move || job.run()) {
                    self.library_scan = Some(LibraryScan { id, root, cancel, progress, seen_revision: 0 });
                }
            }
        }
    }
}
