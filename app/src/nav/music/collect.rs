//! Off-thread recursive song collection for Play all and Shuffle all.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use server::browse::{give_way_until_cancelled, yield_for_audio};
use server::card::FOLDER_ENTRIES_MAX;
use server::music::Kind;
use server::music::cache::{Cache as SongCache, Cached};
use server::music::folder::{COUNT_DEPTH_MAX, cmp_natural};
use server::music::player::Command;
use server::music::queue::Track;
use server::music::resume::ResumeSource;
use server::music::tags::title_or_name;
use server::paths::join;
use server::period::SLOW_LISTING;
use server::platform::{Entry, Fs};

use super::State;
use crate::app::App;

/// Between a song's artist and album.
const JOINER: &str = " · ";
/// Deepest subfolder level walked when gathering songs.
pub const DEPTH_MAX: usize = COUNT_DEPTH_MAX;
/// Maximum playable tracks collected in a single recursive run.
pub const TRACKS_MAX: usize = FOLDER_ENTRIES_MAX;
/// Maximum directories visited in a single recursive run.
const DIRS_MAX: usize = FOLDER_ENTRIES_MAX;
/// Directories visited between yields while audio plays.
const AUDIO_YIELD_EVERY: usize = 4;

/// Finished result of an off-thread recursive collection.
pub(super) struct Collected {
    pub id: u64,
    pub tracks: Vec<Track>,
    pub shuffle: bool,
}

/// Active recursive collection waiting for its worker lane.
pub(super) struct Collecting {
    pub id: u64,
    pub folder: String,
    pub started: Instant,
    pub is_slow: bool,
    pub cancel: Arc<AtomicBool>,
}

/// Options for starting playback of a track queue.
pub(super) struct Launch {
    pub first: usize,
    pub shuffle: Option<bool>,
    pub source: ResumeSource,
    pub seek_ms: u64,
}

impl Launch {
    pub(super) fn at(first: usize, source: ResumeSource) -> Launch {
        Launch { first, shuffle: None, source, seek_ms: 0 }
    }

    pub(super) fn all(shuffle: bool, source: ResumeSource) -> Launch {
        Launch { first: 0, shuffle: Some(shuffle), source, seek_ms: 0 }
    }
}

/// Builds a `Track` from cached tags or filename stem.
pub(super) fn track_from_cache(cache: &SongCache, path: &str, name: &str, size: u64, modified: u64) -> Track {
    if let Some(Cached::Song { tags, format }) = cache.find(path, size, modified) {
        let title = title_or_name(tags.title, name);
        let detail =
            [tags.artist, tags.album].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(JOINER);
        return Track { path: path.to_string(), title, detail, millis: format.millis() };
    }
    Track { path: path.to_string(), title: title_or_name(String::new(), name), detail: String::new(), millis: None }
}

/// Collects playable tracks under `root`, bounded by depth and count.
pub(super) fn collect_tracks(
    fs: &dyn Fs,
    root: &str,
    cache: &SongCache,
    cancel: &AtomicBool,
    audio_active: Option<&AtomicBool>,
    give_way: impl Fn(),
) -> Vec<Track> {
    if cancel.load(Ordering::Relaxed) {
        return Vec::new();
    }
    if !cache.is_loaded() {
        give_way();
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        cache.load(fs);
    }
    let mut tracks = Vec::new();
    let mut visited = 0;
    let mut stack = vec![(root.to_string(), DEPTH_MAX)];
    while let Some((path, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) || tracks.len() >= TRACKS_MAX || visited >= DIRS_MAX {
            break;
        }
        visited += 1;
        if visited.is_multiple_of(AUDIO_YIELD_EVERY) {
            yield_for_audio(audio_active);
            if cancel.load(Ordering::Relaxed) {
                break;
            }
        }
        give_way();
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut folders: Vec<String> = Vec::new();
        let mut files: Vec<Entry> = Vec::new();
        let listed = fs.list(&path, &mut |entry| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            if entry.is_concealed() {
                return true;
            }
            if entry.is_folder {
                if depth > 1 && folders.len() < FOLDER_ENTRIES_MAX {
                    folders.push(entry.name);
                }
            } else if matches!(Kind::of(&entry.name), Kind::Plays(_)) && files.len() < FOLDER_ENTRIES_MAX {
                files.push(entry);
            }
            folders.len() + files.len() < FOLDER_ENTRIES_MAX
        });
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if listed.is_err() {
            continue;
        }
        append_folder_tracks(&path, files, cache, &mut tracks);
        if depth > 1 {
            folders.sort_by(|left, right| cmp_natural(left, right).then_with(|| left.cmp(right)));
            let budget = DIRS_MAX.saturating_sub(visited);
            // Push in reverse so natural order pops first.
            for name in folders.into_iter().take(budget).rev() {
                stack.push((join(&path, &name), depth - 1));
            }
        }
    }
    tracks
}

/// Song metadata kept for sorting inside one collected folder.
struct CollectedSong {
    album: String,
    disc: Option<u32>,
    track: Option<u32>,
    name: String,
    item: Track,
}

/// Whether `songs` contain at least two distinct non-empty album names.
fn albums_differ(songs: &[CollectedSong]) -> bool {
    let mut first: Option<&str> = None;
    for album in songs.iter().map(|song| song.album.as_str()).filter(|album| !album.is_empty()) {
        match first {
            None => first = Some(album),
            Some(seen) if cmp_natural(seen, album) != std::cmp::Ordering::Equal => return true,
            Some(_) => {}
        }
    }
    false
}

/// Compares two collected songs within one album.
fn cmp_within(left: &CollectedSong, right: &CollectedSong) -> std::cmp::Ordering {
    let key = |song: &CollectedSong| {
        (song.disc.is_none() && song.track.is_none(), song.disc.unwrap_or(1), song.track.is_none(), song.track)
    };
    key(left)
        .cmp(&key(right))
        .then_with(|| cmp_natural(&left.name, &right.name))
        .then_with(|| left.name.cmp(&right.name))
}

/// Builds and sorts one folder's playable tracks in canonical order.
pub(super) fn sort_folder_entries(path: &str, files: Vec<Entry>, cache: &SongCache) -> Vec<Track> {
    let mut local: Vec<CollectedSong> = Vec::with_capacity(files.len());
    for entry in files {
        let Kind::Plays(codec) = Kind::of(&entry.name) else { continue };
        let full = join(path, &entry.name);
        let (album, disc, number, item) = match cache.find(&full, entry.size, entry.mtime.unwrap_or(0)) {
            Some(Cached::Unplayable { format }) if format == codec.name() => continue,
            Some(Cached::Song { tags, format }) if format.codec == codec => {
                let title = title_or_name(tags.title, &entry.name);
                let detail = [tags.artist.as_str(), tags.album.as_str()]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(JOINER);
                (tags.album, tags.disc, tags.track, Track { path: full, title, detail, millis: format.millis() })
            }
            _ => (
                String::new(),
                None,
                None,
                Track {
                    path: full,
                    title: title_or_name(String::new(), &entry.name),
                    detail: String::new(),
                    millis: None,
                },
            ),
        };
        local.push(CollectedSong { album, disc, track: number, name: entry.name, item });
    }
    if albums_differ(&local) {
        local.sort_by(|left, right| {
            left.album
                .is_empty()
                .cmp(&right.album.is_empty())
                .then_with(|| cmp_natural(&left.album, &right.album))
                .then_with(|| cmp_within(left, right))
        });
    } else {
        local.sort_by(cmp_within);
    }
    local.into_iter().map(|song| song.item).collect()
}

/// Appends one folder's playable files up to `TRACKS_MAX`.
fn append_folder_tracks(path: &str, files: Vec<Entry>, cache: &SongCache, tracks: &mut Vec<Track>) {
    let room = TRACKS_MAX.saturating_sub(tracks.len());
    tracks.extend(sort_folder_entries(path, files, cache).into_iter().take(room));
}

impl State {
    /// Drops any in-flight collection and signals its worker to stop.
    pub(super) fn cancel_collect(&mut self) {
        if let Some(info) = self.collecting_info.take() {
            info.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Starts off-thread collection of `folder`, then plays or shuffles it.
    pub(super) fn start_collect(&mut self, app: &App, folder: String, shuffle: bool, now: Instant) {
        if !self.collecting.is_free() {
            return;
        }
        self.next_collect += 1;
        let id = self.next_collect;
        let cancel = Arc::new(AtomicBool::new(false));
        let (fs, state, songs) = (app.sd.clone(), app.state.clone(), self.songs.clone());
        let audio_active = app.music.audio_active_flag();
        let (target, stop) = (folder.clone(), cancel.clone());
        let pause_stop = stop.clone();
        let pause = move || {
            give_way_until_cancelled(&state, &pause_stop);
        };
        let started = self.collecting.start(app, move || {
            let tracks = collect_tracks(fs.as_ref(), &target, &songs, &stop, Some(audio_active.as_ref()), pause);
            Collected { id, tracks, shuffle }
        });
        if started {
            self.collecting_info = Some(Collecting { id, folder, started: now, is_slow: false, cancel });
        }
    }

    /// Updates slow-collecting status and launches playback once collection finishes.
    pub(super) fn poll_collected(&mut self, app: &App, now: Instant) {
        if let Some(done) = self.collecting.take() {
            let matches = self.collecting_info.as_ref().is_some_and(|info| info.id == done.id);
            if matches {
                let folder = self.collecting_info.take().map_or_else(String::new, |info| info.folder);
                let source = if folder.is_empty() { ResumeSource::Single } else { ResumeSource::Folder(folder) };
                self.launch_tracks(app, done.tracks, Launch::all(done.shuffle, source), now);
            }
        }
        if let Some(info) = &mut self.collecting_info {
            info.is_slow |= now.saturating_duration_since(info.started) >= SLOW_LISTING;
        }
    }

    pub(super) fn slow_collecting(&self) -> Option<&Collecting> {
        self.collecting_info.as_ref().filter(|info| info.is_slow)
    }

    /// Sets shuffle if asked, sends Play, and opens Playing.
    pub(super) fn launch_tracks(&mut self, app: &App, tracks: Vec<Track>, launch: Launch, now: Instant) {
        self.cancel_resume_start();
        if tracks.is_empty() {
            return;
        }
        self.resume.set_source(launch.source);
        let mut seed_bytes = [0; 8];
        app.plat.random(&mut seed_bytes);
        let seed = u64::from_le_bytes(seed_bytes);
        let start = match launch.shuffle {
            Some(true) => (seed as usize) % tracks.len(),
            Some(false) | None => launch.first.min(tracks.len() - 1),
        };
        if let Some(want_shuffle) = launch.shuffle {
            app.music.send(app, Command::SetShuffle(want_shuffle));
        }
        app.music.send(app, Command::Play { tracks: tracks.into(), first: start, seed, start_ms: launch.seek_ms });
        self.open_playing(now);
    }
}
