//! Off-thread album cover art loader and bounded LRU cache.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use server::music::cover::{
    CoverCancel, CoverSource, DecodedCover, FolderCover, FolderCoverCache, PARENT_DEPTH_MAX, find_cover_decoded,
    wait_audio_prime,
};
use server::music::{Codec, Kind};
use server::paths;
use server::platform::Fs;
use server::state::{Job, Kind as JobKind, Subject};
use ui::palette::ThemePalette;
use ui::picture::{Picture, decode_cover};
use ui::screens::COVER_SIZE;

use super::reading::{changes, holds};
use crate::app::App;
use crate::nav::Lane;
use crate::period::COVER_PRIME_WAIT;

/// Maximum cached tracks and folder covers held in memory.
pub(super) const COVER_CACHE_MAX: usize = 8;
const COVER_SIDE: usize = COVER_SIZE as usize;

/// Finished result from the background cover worker.
struct Loaded {
    id: u64,
    epoch: u64,
    track: String,
    outcome: Outcome,
    scanned_folder: Option<(String, FolderCover)>,
}

enum Outcome {
    Cancelled,
    None,
    ReuseFile(String),
    Decoded { source: CoverSource, picture: Arc<Picture> },
}

struct CachedTrack {
    track: String,
    art: Option<Arc<Picture>>,
}

struct CachedFile {
    path: String,
    art: Arc<Picture>,
}

struct InFlight {
    id: u64,
    track: String,
    cancel: Arc<CoverCancel>,
}

struct LoadRequest {
    id: u64,
    epoch: u64,
    track: String,
    root: String,
    matte: u32,
    known_files: Vec<String>,
    cached_folder: Option<FolderCover>,
    audio_active: Option<Arc<AtomicBool>>,
    cancel: Arc<CoverCancel>,
}

/// Off-thread album cover loader with bounded LRU caches.
#[derive(Default)]
pub(super) struct CoverLoader {
    lane: Lane<Loaded>,
    next_id: u64,
    epoch: u64,
    matte: u32,
    wanted: Option<String>,
    in_flight: Option<InFlight>,
    tracks: VecDeque<CachedTrack>,
    files: VecDeque<CachedFile>,
    folders: FolderCoverCache,
    #[cfg(test)]
    external_audio: Option<Arc<AtomicBool>>,
}

impl CoverLoader {
    /// Whether a background cover decode finished and waits to apply.
    pub(super) fn has_result(&self) -> bool {
        self.lane.has_result()
    }

    /// Cached cover art for `track` without blocking or mutating.
    pub(super) fn current(&self, track: Option<&str>) -> Option<Arc<Picture>> {
        let track = track?;
        self.tracks.iter().find(|entry| paths::is_same(&entry.track, track)).and_then(|entry| entry.art.clone())
    }

    /// Harvests completed cover work and dispatches loads for `track`.
    pub(super) fn sync(&mut self, app: &App, track: Option<&str>, root: &str) {
        let matte = app.state.settings().theme.palette().frame;
        if matte != self.matte {
            self.matte = matte;
            self.epoch = self.epoch.wrapping_add(1);
            if let Some(flight) = self.in_flight.take() {
                flight.cancel.cancel();
            }
            self.tracks.clear();
            self.files.clear();
        }
        let changed = match track {
            Some(path) if self.wanted.as_deref().is_some_and(|prev| paths::is_same(prev, path)) => false,
            Some(path) => {
                self.wanted = Some(path.to_string());
                true
            }
            None => self.wanted.take().is_some(),
        };
        if changed
            && self
                .in_flight
                .as_ref()
                .is_some_and(|flight| !track.is_some_and(|path| paths::is_same(&flight.track, path)))
            && let Some(flight) = self.in_flight.take()
        {
            flight.cancel.cancel();
        }
        self.take_result();
        let Some(path) = track else {
            return;
        };
        if self.touch_track(path) {
            return;
        }
        if !self.lane.is_free() {
            return;
        }
        self.next_id += 1;
        let id = self.next_id;
        let cancel = Arc::new(CoverCancel::default());
        let known_files: Vec<String> = self.files.iter().map(|entry| entry.path.clone()).collect();
        let cached_folder = self.folders.lookup(paths::parent(path));
        #[cfg(test)]
        let audio = self.external_audio.clone().unwrap_or_else(|| app.music.audio_active_flag());
        #[cfg(not(test))]
        let audio = app.music.audio_active_flag();
        let request = LoadRequest {
            id,
            epoch: self.epoch,
            track: path.to_string(),
            root: root.to_string(),
            matte: self.matte,
            known_files,
            cached_folder,
            audio_active: Some(audio),
            cancel: cancel.clone(),
        };
        let fs = app.sd.clone();
        let started = self.lane.start(app, move || load_cover(fs.as_ref(), request));
        if started {
            self.in_flight = Some(InFlight { id, track: path.to_string(), cancel });
            self.take_result();
        }
    }

    /// Drops cached and in-flight cover state on root change.
    pub(super) fn clear(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.wanted = None;
        if let Some(flight) = self.in_flight.take() {
            flight.cancel.cancel();
        }
        self.tracks.clear();
        self.files.clear();
        self.folders.clear();
    }

    /// Evicts cached covers touched by a completed file job.
    pub(super) fn invalidate(&mut self, job: &Job, root: &str) {
        if matches!(
            job.kind,
            JobKind::Upload | JobKind::Replace | JobKind::Delete | JobKind::Rename | JobKind::NewFolder
        ) && let Subject::Path(path) = &job.subject
        {
            self.invalidate_path(path, root);
            return;
        }
        self.tracks.retain(|entry| !affects_dir(job, paths::parent(&entry.track), root));
        self.files.retain(|entry| !changes(job, paths::parent(&entry.path)));
        self.folders.retain(|dir, _| !affects_dir(job, dir, root));
        if self.in_flight.as_ref().is_some_and(|flight| affects_dir(job, paths::parent(&flight.track), root))
            && let Some(flight) = self.in_flight.take()
        {
            self.epoch = self.epoch.wrapping_add(1);
            flight.cancel.cancel();
        }
    }

    /// Evicts cached covers affected by a change at `path`.
    pub(super) fn invalidate_path(&mut self, path: &str, root: &str) {
        let changed_dir = paths::parent(path);
        self.tracks.retain(|entry| !path_affects_dir(path, changed_dir, paths::parent(&entry.track), root));
        self.files.retain(|entry| {
            !paths::is_same(&entry.path, path)
                && !holds(path, &entry.path)
                && !paths::is_same(paths::parent(&entry.path), changed_dir)
        });
        self.folders.invalidate_path(path, root);
        if self
            .in_flight
            .as_ref()
            .is_some_and(|flight| path_affects_dir(path, changed_dir, paths::parent(&flight.track), root))
            && let Some(flight) = self.in_flight.take()
        {
            self.epoch = self.epoch.wrapping_add(1);
            flight.cancel.cancel();
        }
    }

    fn take_result(&mut self) {
        let Some(done) = self.lane.take() else { return };
        let matches_flight = self.in_flight.as_ref().is_some_and(|flight| flight.id == done.id);
        if matches_flight {
            self.in_flight = None;
        }
        let is_wanted = self.wanted.as_deref().is_some_and(|want| paths::is_same(want, &done.track));
        if !matches_flight || !is_wanted || done.epoch != self.epoch || matches!(done.outcome, Outcome::Cancelled) {
            return;
        }
        if let Some((dir, cover)) = done.scanned_folder {
            self.folders.remember(dir, cover);
        }
        match done.outcome {
            Outcome::Cancelled => {}
            Outcome::None => self.keep_track(done.track, None),
            Outcome::ReuseFile(file) => {
                if let Some(art) = self.touch_file(&file) {
                    self.keep_track(done.track, Some(art));
                }
            }
            Outcome::Decoded { source, picture } => {
                if let CoverSource::File(file) = source {
                    self.keep_file(file, picture.clone());
                }
                self.keep_track(done.track, Some(picture));
            }
        }
    }

    /// Promotes `track` to most-recent; returns true on cache hit.
    fn touch_track(&mut self, track: &str) -> bool {
        let Some(pos) = self.tracks.iter().position(|entry| paths::is_same(&entry.track, track)) else {
            return false;
        };
        if let Some(entry) = self.tracks.remove(pos) {
            self.tracks.push_back(entry);
        }
        true
    }

    /// Promotes shared folder file `path` to most-recent and returns it.
    fn touch_file(&mut self, path: &str) -> Option<Arc<Picture>> {
        let pos = self.files.iter().position(|entry| paths::is_same(&entry.path, path))?;
        let entry = self.files.remove(pos)?;
        let art = entry.art.clone();
        self.files.push_back(entry);
        Some(art)
    }

    fn keep_track(&mut self, track: String, art: Option<Arc<Picture>>) {
        self.tracks.retain(|entry| !paths::is_same(&entry.track, &track));
        while self.tracks.len() >= COVER_CACHE_MAX {
            self.tracks.pop_front();
        }
        self.tracks.push_back(CachedTrack { track, art });
    }

    fn keep_file(&mut self, path: String, art: Arc<Picture>) {
        self.files.retain(|entry| !paths::is_same(&entry.path, &path));
        while self.files.len() >= COVER_CACHE_MAX {
            self.files.pop_front();
        }
        self.files.push_back(CachedFile { path, art });
    }

    #[cfg(test)]
    pub(super) fn track_cache_len(&self) -> usize {
        self.tracks.len()
    }

    #[cfg(test)]
    pub(super) fn folder_cache_len(&self) -> usize {
        self.folders.len()
    }

    #[cfg(test)]
    pub(super) fn set_audio_active(&mut self, active: Option<Arc<AtomicBool>>) {
        self.external_audio = active;
    }
}

/// Whether `job` changed `dir` or an ancestor cover folder.
fn affects_dir(job: &Job, dir: &str, root: &str) -> bool {
    let mut current = dir;
    for _ in 0..=PARENT_DEPTH_MAX {
        if changes(job, current) {
            return true;
        }
        let can_climb = !root.is_empty() && current != "/" && !paths::is_same(current, root) && holds(root, current);
        if !can_climb {
            break;
        }
        current = paths::parent(current);
    }
    false
}

fn path_affects_dir(changed_path: &str, changed_dir: &str, dir: &str, root: &str) -> bool {
    if paths::is_same(dir, changed_path) || holds(changed_path, dir) {
        return true;
    }
    let mut current = dir;
    for _ in 0..=PARENT_DEPTH_MAX {
        if paths::is_same(current, changed_path) || paths::is_same(current, changed_dir) {
            return true;
        }
        let can_climb = !root.is_empty() && current != "/" && !paths::is_same(current, root) && holds(root, current);
        if !can_climb {
            break;
        }
        current = paths::parent(current);
    }
    false
}

/// Whether loading `request` requires any SD-card I/O.
fn needs_sd_io(request: &LoadRequest) -> bool {
    let is_wav = matches!(Kind::of(paths::name(&request.track)), Kind::Plays(Codec::Wav));
    if !is_wav {
        return true;
    }
    match &request.cached_folder {
        None => true,
        Some(FolderCover::None) => false,
        Some(FolderCover::File(file)) => !request.known_files.iter().any(|known| paths::is_same(known, file)),
    }
}

/// Reads and decodes cover art off the UI thread.
fn load_cover(fs: &dyn Fs, request: LoadRequest) -> Loaded {
    let keep_going = if needs_sd_io(&request) {
        wait_audio_prime(request.audio_active.as_deref(), &request.cancel, COVER_PRIME_WAIT)
    } else {
        !request.cancel.is_cancelled()
    };
    if !keep_going {
        return Loaded {
            id: request.id,
            epoch: request.epoch,
            track: request.track,
            outcome: Outcome::Cancelled,
            scanned_folder: None,
        };
    }
    let matte = request.matte;
    let cancel = &request.cancel;
    let lookup = find_cover_decoded(
        fs,
        &request.track,
        &request.root,
        &request.known_files,
        request.cached_folder.as_ref(),
        Some(cancel),
        |bytes| decode_cover(bytes, COVER_SIDE, matte).ok(),
    );
    if cancel.is_cancelled() {
        return Loaded {
            id: request.id,
            epoch: request.epoch,
            track: request.track,
            outcome: Outcome::Cancelled,
            scanned_folder: None,
        };
    }
    let outcome = match lookup.found {
        None => Outcome::None,
        Some(DecodedCover::ReuseFile(file)) => Outcome::ReuseFile(file),
        Some(DecodedCover::Decoded { source, art }) => Outcome::Decoded { source, picture: Arc::new(art) },
    };
    Loaded {
        id: request.id,
        epoch: request.epoch,
        track: request.track,
        outcome,
        scanned_folder: lookup.scanned_folder,
    }
}
