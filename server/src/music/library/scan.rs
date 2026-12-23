//! Two-phase progressive library scan with live snapshots and stats.

mod discover;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::thread;
use std::time::Instant;

use super::{
    DEPTH_MAX, LibraryIndex, LibraryProgress, LibrarySong, ScanPhase, TRACKS_MAX, build, make_song, seed_from_cache,
};
use crate::browse::DirStatsCache;
use crate::card::FOLDER_ENTRIES_MAX;
use crate::music::Codec;
use crate::music::cache::{Cache as SongCache, Cached};
use crate::music::decode::probe;
use crate::period::{LIBRARY_AUDIO_YIELD, LIBRARY_PROGRESS_PACE};
use crate::platform::{Entry, Fs};
use discover::discover;

/// Most directories visited during one library scan.
const DIRS_MAX: usize = FOLDER_ENTRIES_MAX;
/// Newly probed files between mid-scan cache saves when silent.
const SCAN_SAVE_STRIDE: usize = 64;
/// Newly probed files before publishing the first cold snapshot.
const FIRST_SNAPSHOT_SONGS: usize = 4;
/// Newly probed files between progressive index snapshots.
const SNAPSHOT_STRIDE: usize = 16;
/// Folders listed between discovery progress notifications.
const DISCOVER_STRIDE: usize = 8;
/// Newly probed files between yields while audio plays.
const AUDIO_YIELD_EVERY: usize = 4;

/// Limits enforced by one library scan run.
#[derive(Clone, Copy)]
pub(super) struct ScanBounds {
    pub(super) depth: usize,
    pub(super) tracks: usize,
    pub(super) dirs: usize,
    pub(super) folder_entries: usize,
    pub(super) save_stride: usize,
    pub(super) first_snapshot: usize,
    pub(super) snapshot_stride: usize,
    pub(super) discover_stride: usize,
}

impl ScanBounds {
    pub(super) const DEFAULT: ScanBounds = ScanBounds {
        depth: DEPTH_MAX,
        tracks: TRACKS_MAX,
        dirs: DIRS_MAX,
        folder_entries: FOLDER_ENTRIES_MAX,
        save_stride: SCAN_SAVE_STRIDE,
        first_snapshot: FIRST_SNAPSHOT_SONGS,
        snapshot_stride: SNAPSHOT_STRIDE,
        discover_stride: DISCOVER_STRIDE,
    };
}

/// Runtime hooks for a progressive off-thread library scan.
pub struct ScanControl<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: Option<&'a LibraryProgress>,
    pub dirs: Option<&'a DirStatsCache>,
    pub audio_active: Option<&'a AtomicBool>,
    pub give_way: &'a dyn Fn(),
    pub on_progress: &'a dyn Fn(),
    pub is_closing: &'a dyn Fn() -> bool,
}

impl ScanControl<'_> {
    fn is_cancelled(&self) -> bool {
        self.cancel.load(AtomicOrdering::Relaxed)
    }

    fn is_playing(&self) -> bool {
        self.audio_active.is_some_and(|flag| flag.load(AtomicOrdering::Relaxed))
    }
}

/// Partition of discovered audio files into cached and uncached.
struct Partitioned {
    songs: Vec<LibrarySong>,
    uncached: Vec<(String, Entry, Codec)>,
    processed: usize,
}

/// Scans `root` in two progressive phases with live snapshots.
#[optimize(size)]
pub fn scan(fs: &dyn Fs, root: &str, cache: &SongCache, control: &ScanControl<'_>) -> LibraryIndex {
    scan_bounded(fs, root, cache, control, ScanBounds::DEFAULT)
}

/// Probes one uncached file on SD and updates `cache`.
fn probe_uncached(
    fs: &dyn Fs,
    path: &str,
    entry: Entry,
    codec: Codec,
    cache: &SongCache,
    control: &ScanControl<'_>,
) -> Option<LibrarySong> {
    if control.is_cancelled() {
        return None;
    }
    (control.give_way)();
    if control.is_cancelled() {
        return None;
    }
    let modified = entry.mtime.unwrap_or(0);
    let epoch = cache.epoch();
    let Ok(mut file) = fs.open(path) else {
        return None;
    };
    let probed = probe(codec, file.as_mut());
    drop(file);
    match probed {
        Ok((format, tags)) => {
            let stored_mtime = if modified == 0 { fs.mtime(path).unwrap_or(0) } else { modified };
            cache.put_if_current(
                path.to_string(),
                entry.size,
                stored_mtime,
                Cached::Song { tags: tags.clone(), format },
                epoch,
            );
            Some(make_song(path, entry.name, entry.size, tags, Some(format)))
        }
        Err(error) => {
            let is_bad = matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Unsupported | io::ErrorKind::UnexpectedEof
            );
            if is_bad {
                let stored_mtime = if modified == 0 { fs.mtime(path).unwrap_or(0) } else { modified };
                cache.put_if_current(
                    path.to_string(),
                    entry.size,
                    stored_mtime,
                    Cached::Unplayable { format: codec.name() },
                    epoch,
                );
            }
            None
        }
    }
}

/// Partitions discovered files into RAM-hydrated songs and uncached files.
fn partition_discovered(files: Vec<(String, Entry, Codec)>, cache: &SongCache) -> Partitioned {
    let mut songs = Vec::with_capacity(files.len());
    let mut uncached = Vec::new();
    let mut processed = 0usize;
    for (full, entry, codec) in files {
        let modified = entry.mtime.unwrap_or(0);
        match cache.find(&full, entry.size, modified) {
            Some(Cached::Song { tags, format }) if format.codec == codec => {
                songs.push(make_song(&full, entry.name, entry.size, tags, Some(format)));
                processed += 1;
            }
            Some(Cached::Unplayable { format }) if format == codec.name() => {
                processed += 1;
            }
            Some(Cached::Song { .. } | Cached::Unplayable { .. }) | None => {
                uncached.push((full, entry, codec));
            }
        }
    }
    Partitioned { songs, uncached, processed }
}

/// Flushes dirty `cache` on cancel when silent and open.
fn flush_on_cancel(fs: &dyn Fs, cache: &SongCache, control: &ScanControl<'_>, probed_since_save: usize) {
    if probed_since_save > 0 && cache.is_dirty() && !control.is_playing() && !(control.is_closing)() {
        cache.save_quiet(fs);
    }
}

/// Phase 2: probes uncached files, publishing live snapshots periodically.
fn probe_phase(
    fs: &dyn Fs,
    cache: &SongCache,
    control: &ScanControl<'_>,
    bounds: ScanBounds,
    is_capped: bool,
    part: &mut Partitioned,
) -> bool {
    let (mut probed_total, mut probed_since_publish, mut probed_since_save, mut probed_since_yield) = (0, 0, 0, 0);
    let mut last_publish = Instant::now();
    let uncached = std::mem::take(&mut part.uncached);
    let uncached_len = uncached.len();
    for (idx, (full, entry, codec)) in uncached.into_iter().enumerate() {
        if control.is_cancelled() {
            flush_on_cancel(fs, cache, control, probed_since_save);
            return false;
        }
        let loaded = probe_uncached(fs, &full, entry, codec, cache, control);
        if control.is_cancelled() {
            flush_on_cancel(fs, cache, control, probed_since_save);
            return false;
        }
        if let Some(song) = loaded {
            part.songs.push(song);
        }
        part.processed += 1;
        probed_total += 1;
        probed_since_publish += 1;
        probed_since_save += 1;
        probed_since_yield += 1;
        if let Some(progress) = control.progress {
            progress.set_indexed(part.processed);
            let has_more = idx + 1 < uncached_len;
            let due = has_more
                && (probed_total == bounds.first_snapshot
                    || probed_since_publish >= bounds.snapshot_stride
                    || last_publish.elapsed() >= LIBRARY_PROGRESS_PACE);
            if due {
                probed_since_publish = 0;
                last_publish = Instant::now();
                progress.publish_snapshot(Arc::new(build(part.songs.clone(), is_capped)));
                (control.on_progress)();
            }
        }
        let playing = control.is_playing();
        if playing && probed_since_yield >= AUDIO_YIELD_EVERY {
            probed_since_yield = 0;
            thread::sleep(LIBRARY_AUDIO_YIELD);
        }
        if !playing && probed_since_save >= bounds.save_stride && cache.should_save() {
            probed_since_save = 0;
            (control.give_way)();
            if !control.is_cancelled() && !control.is_playing() {
                cache.save_quiet(fs);
            }
        }
    }
    if control.is_cancelled() {
        flush_on_cancel(fs, cache, control, probed_since_save);
        return false;
    }
    true
}

/// Flushes song and directory caches after a silent scan finishes.
fn flush_final(fs: &dyn Fs, cache: &SongCache, control: &ScanControl<'_>) {
    if !control.is_playing() && cache.is_dirty() {
        (control.give_way)();
        if !control.is_cancelled() && !control.is_playing() {
            cache.save_quiet(fs);
        }
    }
    if !control.is_playing() && control.dirs.is_some_and(DirStatsCache::is_dirty) {
        (control.give_way)();
        if !control.is_cancelled()
            && !control.is_playing()
            && let Some(dirs) = control.dirs
        {
            dirs.save_quiet(fs);
        }
    }
}

/// Loads caches and publishes any warm RAM seed.
fn prepare_caches(fs: &dyn Fs, root: &str, cache: &SongCache, control: &ScanControl<'_>) -> bool {
    if !cache.is_loaded() {
        (control.give_way)();
        if control.is_cancelled() {
            return false;
        }
        cache.load(fs);
    }
    if let Some(dirs) = control.dirs
        && !dirs.is_loaded()
    {
        (control.give_way)();
        if control.is_cancelled() {
            return false;
        }
        dirs.load(fs);
    }
    if let Some(progress) = control.progress
        && let Some(seed) = seed_from_cache(root, cache)
    {
        progress.publish_snapshot(Arc::new(seed));
        (control.on_progress)();
    }
    true
}

pub(super) fn scan_bounded(
    fs: &dyn Fs,
    root: &str,
    cache: &SongCache,
    control: &ScanControl<'_>,
    bounds: ScanBounds,
) -> LibraryIndex {
    if control.is_cancelled() || !prepare_caches(fs, root, cache, control) {
        return LibraryIndex::default();
    }
    let cache_epoch = cache.epoch();
    let dirs_epoch = control.dirs.map_or(0, DirStatsCache::epoch);
    let discovered = discover(fs, root, control, bounds, dirs_epoch);
    if discovered.is_cancelled || control.is_cancelled() {
        return LibraryIndex::default();
    }
    if !discovered.is_capped && !discovered.any_failed {
        cache.prune_under_if_current(root, discovered.files.iter().map(|(path, ..)| path.as_str()), cache_epoch);
    }
    let total = discovered.files.len();
    let is_capped = discovered.is_capped;
    let mut part = partition_discovered(discovered.files, cache);

    if let Some(progress) = control.progress {
        progress.set_total(total);
        progress.set_indexed(part.processed);
        progress.set_phase(ScanPhase::Reading);
        if !part.uncached.is_empty() {
            progress.publish_snapshot(Arc::new(build(part.songs.clone(), is_capped)));
            (control.on_progress)();
        }
    }

    if !probe_phase(fs, cache, control, bounds, is_capped, &mut part) {
        return LibraryIndex::default();
    }
    flush_final(fs, cache, control);
    build(part.songs, is_capped)
}
