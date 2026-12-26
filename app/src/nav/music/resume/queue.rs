//! Off-thread queue reconstruction and boot resume verification.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::browse::give_way_until_cancelled;
use server::card::FOLDER_ENTRIES_MAX;
use server::failure::Failure;
use server::lock::LockExt;
use server::music::Kind;
use server::music::cache::Cache as SongCache;
use server::music::library::{self, LibraryIndex, ScanControl};
use server::music::playlists::{Playlists, hydrate_track};
use server::music::queue::Track;
use server::music::resume::{self, Resume, ResumeSource};
use server::paths::{self, join};
use server::platform::{Entry, Fs};
use server::state::State as ServerState;

use super::super::collect::{collect_tracks, sort_folder_entries};
use super::super::playlists::{find_missing_tracks, fold_key, is_missing_audio};
use super::reconcile::{PendingResumeOp, Replay, apply_ops};

/// Between a song's artist and album in `Track::detail`.
pub(super) const JOINER: &str = " · ";

/// Desired disk update queued for off-thread persistence.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum DiskOp {
    Save(Resume),
    Clear,
}

/// Result of one serialized background resume file update.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SaveOutcome {
    Written,
    Skipped,
    Failed,
}

/// Result of reading and verifying boot resume off-thread.
pub(super) enum LoadOutcome {
    Loaded(Option<Resume>),
    Remapped(Resume),
    Cleared,
    NeedsClear,
}

/// Finished off-thread queue build for a resumed song.
pub(super) struct ResumeReady {
    pub id: u64,
    pub saved: Resume,
    pub queue: QueueBuild,
}

/// Active off-thread queue build waiting for its lane.
pub(in crate::nav::music) struct Resuming {
    pub id: u64,
    pub folder: String,
    pub started: Instant,
    pub is_slow: bool,
    pub cancel: Arc<AtomicBool>,
}

/// Inputs passed off-thread to rebuild a saved playback queue.
pub(super) struct ResumeWork<'a> {
    pub fs: &'a dyn Fs,
    pub state: &'a ServerState,
    pub music_root: &'a str,
    pub songs: &'a SongCache,
    pub playlists: &'a Playlists,
    pub cancel: &'a AtomicBool,
    pub audio_active: Option<&'a AtomicBool>,
}

/// Reads boot resume off-thread, replaying pre-load ops with epoch fencing.
pub(super) fn load_verified(
    fs: &dyn Fs,
    lock: &Mutex<()>,
    epoch: &AtomicU32,
    expected: u32,
    ops: &[PendingResumeOp],
) -> LoadOutcome {
    let saved = {
        let _guard = lock.locked();
        if epoch.load(Ordering::Acquire) != expected {
            return LoadOutcome::Loaded(None);
        }
        let Some(loaded) = resume::load(fs) else {
            return LoadOutcome::Loaded(None);
        };
        loaded
    };
    let (candidate, was_remapped) = match apply_ops(&saved, ops) {
        Replay::Unchanged(kept) => (kept, false),
        Replay::Updated(next) => (next, true),
        Replay::Cleared => {
            let _guard = lock.locked();
            if epoch.load(Ordering::Acquire) == expected && resume::clear(fs).is_err() {
                return LoadOutcome::NeedsClear;
            }
            return LoadOutcome::Cleared;
        }
    };
    if !is_missing_audio(fs, &candidate.track_path) {
        return if was_remapped { LoadOutcome::Remapped(candidate) } else { LoadOutcome::Loaded(Some(candidate)) };
    }
    let _guard = lock.locked();
    if epoch.load(Ordering::Acquire) == expected {
        resume::clear(fs).ok();
    }
    LoadOutcome::Loaded(None)
}

/// Builds a sibling track queue in `folder` containing `target_path`.
fn sibling_tracks(fs: &dyn Fs, folder: &str, target_path: &str, songs: &SongCache) -> Option<(Vec<Track>, usize)> {
    let mut files: Vec<Entry> = Vec::new();
    fs.list(folder, &mut |entry| {
        if !entry.is_folder && matches!(Kind::of(&entry.name), Kind::Plays(_)) {
            let full = join(folder, &entry.name);
            if !entry.is_concealed() || paths::is_same(&full, target_path) {
                files.push(entry);
            }
        }
        files.len() < FOLDER_ENTRIES_MAX
    })
    .ok()?;
    let tracks = sort_folder_entries(folder, files, songs);
    let first = tracks.iter().position(|track| paths::is_same(&track.path, target_path))?;
    Some((tracks, first))
}

fn same_tag(left: &str, right: &str) -> bool {
    library::tag_key(left) == library::tag_key(right)
}

fn library_tracks(index: &LibraryIndex, source: &ResumeSource, target_path: &str) -> Option<(Vec<Track>, usize)> {
    let pick = |ids: &[usize]| -> Option<(Vec<Track>, usize)> {
        let tracks = index.tracks_for(ids);
        let first = tracks.iter().position(|track| paths::is_same(&track.path, target_path))?;
        Some((tracks, first))
    };
    match source {
        ResumeSource::Artist(artist) => {
            index.artists.iter().find(|group| same_tag(&group.name, artist)).and_then(|group| pick(&group.songs))
        }
        ResumeSource::Album(album) => {
            let mut has_shared = false;
            for group in &index.albums {
                if same_tag(&group.name, album) && (group.is_various || group.artist.is_empty()) {
                    has_shared = true;
                    if let Some(found) = pick(&group.songs) {
                        return Some(found);
                    }
                }
            }
            if has_shared {
                return None;
            }
            index.albums.iter().filter(|group| same_tag(&group.name, album)).find_map(|group| pick(&group.songs))
        }
        ResumeSource::ArtistAlbum { artist, album } => index
            .artists
            .iter()
            .find(|group| same_tag(&group.name, artist))
            .and_then(|group| group.albums.iter().find(|item| same_tag(&item.name, album)))
            .and_then(|item| pick(&item.songs))
            .or_else(|| {
                index
                    .albums
                    .iter()
                    .find(|group| !group.is_various && same_tag(&group.name, album) && same_tag(&group.artist, artist))
                    .and_then(|group| pick(&group.songs))
            }),
        ResumeSource::Folder(_) | ResumeSource::Playlist(_) | ResumeSource::Single => None,
    }
}

/// Outcome of reconstructing a resumed playback queue off-thread.
pub(super) enum QueueBuild {
    Ready { tracks: Vec<Track>, first: usize, source: ResumeSource },
    Missing,
    Failed(Failure),
    Cancelled,
}

/// Restores queue and effective source off-thread.
pub(super) fn build_resume_queue(work: &ResumeWork<'_>, saved: &Resume) -> QueueBuild {
    let pause = || {
        give_way_until_cancelled(work.state, work.cancel);
    };
    if work.cancel.load(Ordering::Relaxed) {
        return QueueBuild::Cancelled;
    }
    match work.fs.stat(&saved.track_path) {
        Ok(entry) if !entry.is_folder => {}
        Ok(_) => return QueueBuild::Missing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return QueueBuild::Missing,
        Err(error) => return QueueBuild::Failed(Failure::of_io(&error)),
    }
    if !work.songs.is_loaded() {
        pause();
        if work.cancel.load(Ordering::Relaxed) {
            return QueueBuild::Cancelled;
        }
        work.songs.load(work.fs);
    }
    match &saved.source {
        ResumeSource::Playlist(id) => {
            if work.cancel.load(Ordering::Relaxed) {
                return QueueBuild::Cancelled;
            }
            if !work.playlists.is_loaded() {
                pause();
                if work.cancel.load(Ordering::Relaxed) {
                    return QueueBuild::Cancelled;
                }
                work.playlists.load(work.fs, work.state);
            }
            let id = &work.playlists.lasting_id(id).unwrap_or_else(|| id.clone());
            if let Some(list) = work.playlists.playlist(id)
                && list.tracks.iter().any(|path| paths::is_same(path, &saved.track_path))
            {
                let mut kept = list.tracks;
                let Some(missing) =
                    find_missing_tracks(work.fs, work.state, &kept, work.cancel, work.audio_active, false)
                else {
                    return QueueBuild::Cancelled;
                };
                kept.retain(|path| !missing.contains(&fold_key(path)));
                if let Some(first) = kept.iter().position(|path| paths::is_same(path, &saved.track_path)) {
                    let tracks = kept.iter().map(|path| hydrate_track(path, work.songs)).collect();
                    return QueueBuild::Ready { tracks, first, source: ResumeSource::Playlist(id.clone()) };
                }
            }
        }
        ResumeSource::Folder(folder) => {
            let parent = paths::parent(&saved.track_path);
            if paths::is_same(parent, folder) {
                if let Some((tracks, first)) = sibling_tracks(work.fs, folder, &saved.track_path, work.songs) {
                    return QueueBuild::Ready { tracks, first, source: ResumeSource::Folder(folder.clone()) };
                }
            } else {
                let tracks = collect_tracks(work.fs, folder, work.songs, work.cancel, work.audio_active, pause);
                if work.cancel.load(Ordering::Relaxed) {
                    return QueueBuild::Cancelled;
                }
                if let Some(first) = tracks.iter().position(|track| paths::is_same(&track.path, &saved.track_path)) {
                    return QueueBuild::Ready { tracks, first, source: ResumeSource::Folder(folder.clone()) };
                }
            }
        }
        ResumeSource::Artist(_) | ResumeSource::Album(_) | ResumeSource::ArtistAlbum { .. } => {
            if !work.music_root.is_empty() {
                let is_closing = || work.state.is_closing();
                let control = ScanControl {
                    cancel: work.cancel,
                    progress: None,
                    dirs: None,
                    audio_active: work.audio_active,
                    give_way: &pause,
                    on_progress: &|| {},
                    is_closing: &is_closing,
                };
                let index = library::scan(work.fs, work.music_root, work.songs, &control);
                if work.cancel.load(Ordering::Relaxed) {
                    return QueueBuild::Cancelled;
                }
                if let Some((tracks, first)) = library_tracks(&index, &saved.source, &saved.track_path) {
                    return QueueBuild::Ready { tracks, first, source: saved.source.clone() };
                }
            }
        }
        ResumeSource::Single => {}
    }
    if work.cancel.load(Ordering::Relaxed) {
        return QueueBuild::Cancelled;
    }
    let parent = paths::parent(&saved.track_path);
    let (tracks, first) = sibling_tracks(work.fs, parent, &saved.track_path, work.songs)
        .unwrap_or_else(|| (vec![hydrate_track(&saved.track_path, work.songs)], 0));
    QueueBuild::Ready { tracks, first, source: ResumeSource::Single }
}
