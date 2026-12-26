//! Phase 0 shallow listing and Phase 1 visible-first song probing.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{FolderSongs, Listing, Song, Subfolder, Unplayable, build_song, cmp_natural, is_row, sort_songs};
use crate::browse::{DirStats, DirStatsCache, Kept, run_batch, yield_for_audio};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::music::cache::{Cache as SongCache, Cached};
use crate::music::decode::probe;
use crate::music::queue::Track;
use crate::music::tags::title_or_name;
use crate::music::{Codec, Kind};
use crate::paths::join;
use crate::period::ENRICH_BATCH_BUDGET;
use crate::platform::{Entry, Fs};

/// Cold song probes between yields while audio plays.
const AUDIO_YIELD_EVERY: usize = 2;

/// Outcome of a Phase 0 shallow folder read.
#[derive(Debug, Default)]
pub struct ShallowRead {
    pub listing: Listing,
    pub is_capped: bool,
    pub is_cancelled: bool,
}

/// One unprobed song scheduled for background tag reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongProbe {
    pub name: String,
    pub size: u64,
    pub modified: u64,
    pub codec: Codec,
}

/// Background tag probe outcome for one playable file.
#[derive(Clone, Debug, PartialEq)]
pub enum SongProbed {
    Song(Song),
    Unplayable(Unplayable),
}

/// Hydrates subfolder row from `dirs` without SD I/O.
fn subfolder_from_cache(name: String, path: &str, dirs: &DirStatsCache) -> Subfolder {
    match dirs.kept(path) {
        Some(Kept { stats, needs_walk }) if stats.is_complete => Subfolder {
            name,
            state: FolderSongs::Counted { songs: stats.recursive_songs, is_capped: stats.is_capped },
            needs_walk,
        },
        _ => Subfolder { name, state: FolderSongs::Pending, needs_walk: true },
    }
}

/// Builds an unprobed song row playable immediately on A.
fn unprobed_song(path: String, entry: Entry, codec: Codec) -> Song {
    let title = title_or_name(String::new(), &entry.name);
    let track = Track { path, title, detail: String::new(), millis: None };
    Song {
        name: entry.name,
        size: entry.size,
        modified: entry.mtime.unwrap_or(0),
        codec,
        track,
        artist: String::new(),
        album: String::new(),
        disc: None,
        number: None,
        format: None,
    }
}

/// Phase 0 shallow list hydrated strictly from in-memory caches.
pub fn read_shallow(
    fs: &dyn Fs,
    path: &str,
    songs: &SongCache,
    dirs: &DirStatsCache,
    cancel: &AtomicBool,
    give_way: &dyn Fn() -> bool,
) -> io::Result<ShallowRead> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(ShallowRead { is_cancelled: true, ..ShallowRead::default() });
    }
    if !songs.is_loaded() {
        if give_way() || cancel.load(Ordering::Relaxed) {
            return Ok(ShallowRead { is_cancelled: true, ..ShallowRead::default() });
        }
        songs.load(fs);
    }
    if !dirs.is_loaded() {
        if give_way() || cancel.load(Ordering::Relaxed) {
            return Ok(ShallowRead { is_cancelled: true, ..ShallowRead::default() });
        }
        dirs.load(fs);
    }
    if give_way() || cancel.load(Ordering::Relaxed) {
        return Ok(ShallowRead { is_cancelled: true, ..ShallowRead::default() });
    }
    let dir_epoch = dirs.epoch();
    let mut found = Vec::new();
    let mut direct_items = 0usize;
    let mut rows_capped = false;
    let listed = fs.list(path, &mut |entry| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if direct_items < FOLDER_ENTRIES_MAX {
            direct_items += 1;
        }
        if is_row(&entry) {
            if found.len() >= FOLDER_ENTRIES_MAX {
                rows_capped = true;
            } else {
                found.push(entry);
            }
        }
        !(rows_capped && direct_items >= FOLDER_ENTRIES_MAX)
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(ShallowRead { is_cancelled: true, ..ShallowRead::default() });
    }
    listed?;
    let mut listing = Listing::default();
    let mut direct_playable = 0usize;
    for entry in found {
        let inside = join(path, &entry.name);
        if entry.is_folder {
            listing.folders.push(subfolder_from_cache(entry.name, &inside, dirs));
            continue;
        }
        match Kind::of(&entry.name) {
            Kind::Plays(codec) => {
                direct_playable += 1;
                let modified = entry.mtime.unwrap_or(0);
                match songs.find(&inside, entry.size, modified) {
                    Some(Cached::Song { tags, format }) if format.codec == codec => {
                        listing.songs.push(build_song(&inside, entry, tags, format));
                    }
                    Some(Cached::Unplayable { format }) if format == codec.name() => {
                        listing.others.push(Unplayable { name: entry.name, size: entry.size, format });
                    }
                    _ => listing.songs.push(unprobed_song(inside, entry, codec)),
                }
            }
            Kind::Unsupported(format) => listing.others.push(Unplayable { name: entry.name, size: entry.size, format }),
            Kind::NotSound => {}
        }
    }
    listing
        .folders
        .sort_by(|left, right| cmp_natural(&left.name, &right.name).then_with(|| left.name.cmp(&right.name)));
    sort_songs(&mut listing.songs);
    listing.others.sort_by(|left, right| cmp_natural(&left.name, &right.name).then_with(|| left.name.cmp(&right.name)));
    if !rows_capped {
        let has_subfolders = !listing.folders.is_empty();
        dirs.reconcile_direct(path, direct_playable, direct_items, has_subfolders, dir_epoch);
        if has_subfolders && listing.folders.iter().all(Subfolder::is_known) {
            let nested = listing.folders.iter().map(Subfolder::songs).fold(0usize, usize::saturating_add);
            let total = direct_playable.saturating_add(nested);
            let is_capped = total > FOLDER_ENTRIES_MAX || listing.has_capped_folders();
            let stats = DirStats {
                direct_songs: direct_playable.min(FOLDER_ENTRIES_MAX),
                recursive_songs: total.min(FOLDER_ENTRIES_MAX),
                direct_items: direct_items.min(FOLDER_ENTRIES_MAX),
                is_capped,
                is_complete: true,
                is_dirty: false,
            };
            dirs.put_walked(path.to_string(), stats, dir_epoch);
        }
    }
    Ok(ShallowRead { listing, is_capped: rows_capped, is_cancelled: false })
}

/// Probes one song's head through `cache`, noting card reads.
fn probe_one(fs: &dyn Fs, path: &str, ask: &SongProbe, cache: &SongCache) -> (SongProbed, bool) {
    let mut entry =
        Entry { name: ask.name.clone(), is_folder: false, size: ask.size, mtime: Some(ask.modified), is_hidden: false };
    if let Some(cached) = cache.find(path, ask.size, ask.modified) {
        match cached {
            Cached::Song { tags, format } if format.codec == ask.codec => {
                return (SongProbed::Song(build_song(path, entry, tags, format)), false);
            }
            Cached::Unplayable { format } if format == ask.codec.name() => {
                return (SongProbed::Unplayable(Unplayable { name: ask.name.clone(), size: ask.size, format }), false);
            }
            Cached::Song { .. } | Cached::Unplayable { .. } => {}
        }
    }
    let epoch = cache.epoch();
    let Ok(mut file) = fs.open(path) else {
        return (
            SongProbed::Unplayable(Unplayable { name: ask.name.clone(), size: ask.size, format: ask.codec.name() }),
            true,
        );
    };
    let probed = probe(ask.codec, file.as_mut());
    drop(file);
    let outcome = match probed {
        Ok((format, tags)) => {
            let stored_mtime = if ask.modified == 0 { fs.mtime(path).unwrap_or(0) } else { ask.modified };
            entry.mtime = Some(stored_mtime);
            cache.put_if_current(
                path.to_string(),
                ask.size,
                stored_mtime,
                Cached::Song { tags: tags.clone(), format },
                epoch,
            );
            SongProbed::Song(build_song(path, entry, tags, format))
        }
        Err(error) => {
            let is_bad = matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Unsupported | io::ErrorKind::UnexpectedEof
            );
            if is_bad {
                let stored_mtime = if ask.modified == 0 { fs.mtime(path).unwrap_or(0) } else { ask.modified };
                cache.put_if_current(
                    path.to_string(),
                    ask.size,
                    stored_mtime,
                    Cached::Unplayable { format: ask.codec.name() },
                    epoch,
                );
            }
            SongProbed::Unplayable(Unplayable { name: ask.name.clone(), size: ask.size, format: ask.codec.name() })
        }
    };
    (outcome, true)
}

/// Probes a visible-first micro-batch of songs within time budget.
pub fn probe_batch(
    fs: &dyn Fs,
    folder: &str,
    asks: Vec<SongProbe>,
    cache: &SongCache,
    cancel: &AtomicBool,
    audio_active: Option<&AtomicBool>,
    give_way: &dyn Fn() -> bool,
) -> Vec<(String, SongProbed)> {
    let mut probed_since_yield = 0usize;
    let found = run_batch(asks, ENRICH_BATCH_BUDGET, cancel, |ask| {
        if give_way() {
            return None;
        }
        let path = join(folder, &ask.name);
        let (probed, touched_sd) = probe_one(fs, &path, &ask, cache);
        if touched_sd {
            probed_since_yield += 1;
            if probed_since_yield >= AUDIO_YIELD_EVERY && !cancel.load(Ordering::Relaxed) {
                probed_since_yield = 0;
                yield_for_audio(audio_active);
            }
        }
        Some((ask.name, probed))
    });
    let is_playing = || audio_active.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if !is_playing() && cache.should_save() && !cancel.load(Ordering::Relaxed) && !give_way() && !is_playing() {
        cache.save_quiet(fs);
    }
    found
}
