//! Bounded extraction of embedded and folder album cover art.

mod flac;
mod id3;
mod ogg;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use super::{Codec, Kind};
use crate::card::{self, FOLDER_ENTRIES_MAX};
use crate::lock::{CondvarExt, LockExt};
use crate::paths;
use crate::period::COVER_PRIME_WAIT;
use crate::platform::{FileRead, Fs};

/// Largest raw album art payload read from disk.
pub const COVER_BYTES_MAX: usize = 2 * 1024 * 1024;
/// Folder cover file names tried in priority order.
pub const FOLDER_COVER_NAMES: [&str; 6] =
    ["cover.jpg", "folder.jpg", "front.jpg", "album.jpg", "cover.png", "folder.png"];
/// Maximum parent folders climbed while searching for folder art.
pub const PARENT_DEPTH_MAX: usize = 4;
/// Maximum resolved folder cover paths kept in memory.
pub const FOLDER_CACHE_MAX: usize = 64;

const ID3_HEADER: usize = 10;
const FRAMES_MAX: usize = 256;
const FRAME_OVERHEAD_MAX: usize = 4096;
const FRONT_COVER: u8 = 3;
const FLAC_FRONT_COVER: u32 = 3;
const URL_MIME: &[u8] = b"-->";

/// Where a cover image came from, used to key caches.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CoverSource {
    /// Embedded artwork inside this audio track.
    Track(String),
    /// Shared folder artwork file.
    File(String),
}

/// Extracted raw image bytes and their cache key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CoverBytes {
    pub source: CoverSource,
    pub bytes: Vec<u8>,
}

/// Result of locating cover art for a playing track.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FoundCover {
    /// Newly read image bytes to decode.
    Bytes(CoverBytes),
    /// Track has no embedded art; reuse cached folder file.
    ReuseFile(String),
}

/// Cached cover resolution for one folder.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FolderCover {
    /// No cover found in this folder or its ancestors.
    None,
    /// Shared folder artwork file path.
    File(String),
}

impl FolderCover {
    pub fn file(&self) -> Option<&str> {
        match self {
            FolderCover::None => None,
            FolderCover::File(path) => Some(path.as_str()),
        }
    }
}

/// Cover search result plus any newly scanned folder mapping.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CoverLookup {
    pub found: Option<FoundCover>,
    pub scanned_folder: Option<(String, FolderCover)>,
}

/// Decoded cover art or a reusable cached folder path.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DecodedCover<T> {
    /// Newly decoded artwork and its cache key.
    Decoded { source: CoverSource, art: T },
    /// Track has no usable embedded art; reuse cached folder file.
    ReuseFile(String),
}

/// Decoded cover result plus any newly scanned folder mapping.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DecodedLookup<T> {
    pub found: Option<DecodedCover<T>>,
    pub scanned_folder: Option<(String, FolderCover)>,
}

/// Bounded LRU mapping track folders to resolved cover paths.
#[derive(Clone, Default, Debug)]
pub struct FolderCoverCache {
    entries: VecDeque<(String, FolderCover)>,
}

impl FolderCoverCache {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Promotes `dir` to most-recent; none on cache miss.
    pub fn lookup(&mut self, dir: &str) -> Option<FolderCover> {
        let pos = self.entries.iter().position(|(cached, _)| paths::is_same(cached, dir))?;
        let entry = self.entries.remove(pos)?;
        let cover = entry.1.clone();
        self.entries.push_back(entry);
        Some(cover)
    }

    /// Stores `dir -> cover`, evicting the oldest entry past capacity.
    pub fn remember(&mut self, dir: String, cover: FolderCover) {
        self.entries.retain(|(cached, _)| !paths::is_same(cached, &dir));
        while self.entries.len() >= FOLDER_CACHE_MAX {
            self.entries.pop_front();
        }
        self.entries.push_back((dir, cover));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Keeps only cached entries accepted by `keep`.
    pub fn retain(&mut self, mut keep: impl FnMut(&str, Option<&str>) -> bool) {
        self.entries.retain(|(dir, cover)| keep(dir, cover.file()));
    }

    /// Evicts cached folders affected by a change at `changed_path`.
    pub fn invalidate_path(&mut self, changed_path: &str, music_root: &str) {
        let changed_dir = paths::parent(changed_path);
        self.entries.retain(|(dir, cover)| {
            if paths::is_same(dir, changed_path) || holds(changed_path, dir) {
                return false;
            }
            if cover.file().is_some_and(|file| paths::is_same(file, changed_path) || holds(changed_path, file)) {
                return false;
            }
            !ancestor_chain_touches(dir, music_root, |anc| {
                paths::is_same(anc, changed_path) || paths::is_same(anc, changed_dir)
            })
        });
    }
}

/// Cancellation signal for deferred off-thread cover loads.
#[derive(Default)]
pub struct CoverCancel {
    cancelled: Mutex<bool>,
    wake: Condvar,
}

impl CoverCancel {
    pub fn cancel(&self) {
        *self.cancelled.locked() = true;
        self.wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancelled.locked()
    }

    /// Waits up to `limit` unless cancelled; true if still active.
    pub fn wait(&self, limit: Duration) -> bool {
        let guard = self.wake.wait_timeout_while_locked(self.cancelled.locked(), limit, |flag| !*flag);
        !*guard
    }
}

/// Defers cover reads briefly while audio primes; false if cancelled.
pub fn wait_audio_prime(audio_active: Option<&AtomicBool>, cancel: &CoverCancel) -> bool {
    if !audio_active.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return !cancel.is_cancelled();
    }
    cancel.wait(COVER_PRIME_WAIT)
}

/// Whether `bytes` opens with a supported image signature.
pub fn is_image_header(bytes: &[u8]) -> bool {
    matches!(
        bytes,
        [0xFF, 0xD8, 0xFF, ..] | [0x89, b'P', b'N', b'G', ..] | [b'G', b'I', b'F', b'8', ..] | [b'B', b'M', ..]
    )
}

/// Allocates a zeroed buffer of `len`, failing cleanly on OOM.
fn try_buf(len: usize) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).ok()?;
    buf.resize(len, 0);
    Some(buf)
}

/// Reads cover art: embedded track art first, then folder art.
pub fn find_cover(fs: &dyn Fs, track_path: &str, music_root: &str, known_files: &[String]) -> Option<FoundCover> {
    find_cover_with_folder(fs, track_path, music_root, known_files, None).found
}

/// Reads cover art while consulting and updating `folder_cache`.
pub fn find_cover_cached(
    fs: &dyn Fs,
    track_path: &str,
    music_root: &str,
    known_files: &[String],
    folder_cache: &mut FolderCoverCache,
) -> Option<FoundCover> {
    let dir = paths::parent(track_path);
    let cached = folder_cache.lookup(dir);
    let lookup = find_cover_with_folder(fs, track_path, music_root, known_files, cached.as_ref());
    if let Some((scanned_dir, cover)) = lookup.scanned_folder {
        folder_cache.remember(scanned_dir, cover);
    }
    lookup.found
}

fn is_cancelled(cancel: Option<&CoverCancel>) -> bool {
    cancel.is_some_and(CoverCancel::is_cancelled)
}

/// Reads cover art using an optional cached folder cover resolution.
pub fn find_cover_with_folder(
    fs: &dyn Fs,
    track_path: &str,
    music_root: &str,
    known_files: &[String],
    cached_folder: Option<&FolderCover>,
) -> CoverLookup {
    let lookup =
        find_cover_decoded(fs, track_path, music_root, known_files, cached_folder, None, |bytes| Some(bytes.to_vec()));
    let found = lookup.found.map(|item| match item {
        DecodedCover::Decoded { source, art } => FoundCover::Bytes(CoverBytes { source, bytes: art }),
        DecodedCover::ReuseFile(path) => FoundCover::ReuseFile(path),
    });
    CoverLookup { found, scanned_folder: lookup.scanned_folder }
}

/// Finds and decodes cover art while consulting and updating `folder_cache`.
pub fn find_cover_cached_decoded<T>(
    fs: &dyn Fs,
    track_path: &str,
    music_root: &str,
    known_files: &[String],
    folder_cache: &mut FolderCoverCache,
    cancel: Option<&CoverCancel>,
    decode: impl FnMut(&[u8]) -> Option<T>,
) -> Option<DecodedCover<T>> {
    let dir = paths::parent(track_path);
    let cached = folder_cache.lookup(dir);
    let lookup = find_cover_decoded(fs, track_path, music_root, known_files, cached.as_ref(), cancel, decode);
    if let Some((scanned_dir, cover)) = lookup.scanned_folder {
        folder_cache.remember(scanned_dir, cover);
    }
    lookup.found
}

/// Finds and decodes cover art across embedded, folder and parents.
pub fn find_cover_decoded<T>(
    fs: &dyn Fs,
    track_path: &str,
    music_root: &str,
    known_files: &[String],
    cached_folder: Option<&FolderCover>,
    cancel: Option<&CoverCancel>,
    mut decode: impl FnMut(&[u8]) -> Option<T>,
) -> DecodedLookup<T> {
    if is_cancelled(cancel) {
        return DecodedLookup { found: None, scanned_folder: None };
    }
    if let Kind::Plays(codec) = Kind::of(paths::name(track_path))
        && codec != Codec::Wav
        && let Ok(mut file) = fs.open(track_path)
        && let Some(bytes) = extract_embedded(file.as_mut(), codec)
    {
        if is_cancelled(cancel) {
            return DecodedLookup { found: None, scanned_folder: None };
        }
        if let Some(art) = decode(&bytes) {
            return DecodedLookup {
                found: Some(DecodedCover::Decoded { source: CoverSource::Track(track_path.to_string()), art }),
                scanned_folder: None,
            };
        }
        if is_cancelled(cancel) {
            return DecodedLookup { found: None, scanned_folder: None };
        }
    }
    let dir = paths::parent(track_path);
    if let Some(cached) = cached_folder {
        let Some(cover_path) = cached.file() else {
            return DecodedLookup { found: None, scanned_folder: None };
        };
        if known_files.iter().any(|known| paths::is_same(known, cover_path)) {
            return DecodedLookup {
                found: Some(DecodedCover::ReuseFile(cover_path.to_string())),
                scanned_folder: None,
            };
        }
        if let Ok(bytes) = card::read_capped(fs, cover_path, COVER_BYTES_MAX as u64)
            && is_image_header(&bytes)
        {
            if is_cancelled(cancel) {
                return DecodedLookup { found: None, scanned_folder: None };
            }
            if let Some(art) = decode(&bytes) {
                return DecodedLookup {
                    found: Some(DecodedCover::Decoded { source: CoverSource::File(cover_path.to_string()), art }),
                    scanned_folder: None,
                };
            }
            if is_cancelled(cancel) {
                return DecodedLookup { found: None, scanned_folder: None };
            }
        }
    }
    let found = find_folder_cover(fs, dir, music_root, known_files, cancel, &mut decode);
    if is_cancelled(cancel) {
        return DecodedLookup { found: None, scanned_folder: None };
    }
    let resolved = match &found {
        Some(DecodedCover::ReuseFile(path) | DecodedCover::Decoded { source: CoverSource::File(path), .. }) => {
            FolderCover::File(path.clone())
        }
        _ => FolderCover::None,
    };
    DecodedLookup { found, scanned_folder: Some((dir.to_string(), resolved)) }
}

/// Extracts bounded embedded artwork from an open audio file.
pub fn extract_embedded(file: &mut dyn FileRead, codec: Codec) -> Option<Vec<u8>> {
    match codec {
        Codec::Mp3 => id3::extract_id3v2(file),
        Codec::Flac => flac::extract_flac(file).or_else(|| id3::extract_id3v2(file)),
        Codec::Ogg => ogg::extract_ogg(file),
        Codec::Wav => None,
    }
}

/// Whether `outer` holds `inner`; the root holds everything.
fn holds(outer: &str, inner: &str) -> bool {
    outer == "/" || paths::is_inside(outer, inner)
}

/// Walks `dir` and up to `PARENT_DEPTH_MAX` ancestors inside `music_root`.
fn ancestor_chain_touches(dir: &str, music_root: &str, mut predicate: impl FnMut(&str) -> bool) -> bool {
    let mut current = dir;
    for _ in 0..=PARENT_DEPTH_MAX {
        if predicate(current) {
            return true;
        }
        let can_climb = !music_root.is_empty()
            && current != "/"
            && !paths::is_same(current, music_root)
            && holds(music_root, current);
        if !can_climb {
            break;
        }
        current = paths::parent(current);
    }
    false
}

/// Searches `start_dir` and parents up to `music_root`.
fn find_folder_cover<T>(
    fs: &dyn Fs,
    start_dir: &str,
    music_root: &str,
    known_files: &[String],
    cancel: Option<&CoverCancel>,
    decode: &mut impl FnMut(&[u8]) -> Option<T>,
) -> Option<DecodedCover<T>> {
    let mut found = None;
    ancestor_chain_touches(start_dir, music_root, |dir| {
        if is_cancelled(cancel) {
            return true;
        }
        found = check_folder(fs, dir, known_files, cancel, decode);
        found.is_some() || is_cancelled(cancel)
    });
    found
}

/// Lists `dir` once, matching standard cover names by priority.
fn scan_folder_candidates(
    fs: &dyn Fs,
    dir: &str,
    stop_on_first: bool,
) -> ([Option<String>; FOLDER_COVER_NAMES.len()], bool) {
    let mut found: [Option<String>; FOLDER_COVER_NAMES.len()] = Default::default();
    let mut seen = 0usize;
    let mut stopped_early = false;
    if fs
        .list(dir, &mut |entry| {
            seen += 1;
            if !entry.is_folder && entry.size > 0 && entry.size <= COVER_BYTES_MAX as u64 {
                for (idx, wanted) in FOLDER_COVER_NAMES.iter().enumerate() {
                    if found[idx].is_none() && entry.name.eq_ignore_ascii_case(wanted) {
                        found[idx] = Some(entry.name);
                        if stop_on_first && idx == 0 {
                            stopped_early = true;
                            return false;
                        }
                        break;
                    }
                }
            }
            seen < FOLDER_ENTRIES_MAX
        })
        .is_err()
    {
        return (found, false);
    }
    (found, stopped_early)
}

fn try_candidate<T>(
    fs: &dyn Fs,
    dir: &str,
    name: &str,
    known_files: &[String],
    cancel: Option<&CoverCancel>,
    decode: &mut impl FnMut(&[u8]) -> Option<T>,
) -> Option<DecodedCover<T>> {
    if is_cancelled(cancel) {
        return None;
    }
    let candidate = paths::join(dir, name);
    if known_files.iter().any(|known| paths::is_same(known, &candidate)) {
        return Some(DecodedCover::ReuseFile(candidate));
    }
    let bytes = card::read_capped(fs, &candidate, COVER_BYTES_MAX as u64).ok()?;
    if is_cancelled(cancel) || !is_image_header(&bytes) {
        return None;
    }
    let art = decode(&bytes)?;
    Some(DecodedCover::Decoded { source: CoverSource::File(candidate), art })
}

/// Checks standard cover file names directly inside `dir`.
fn check_folder<T>(
    fs: &dyn Fs,
    dir: &str,
    known_files: &[String],
    cancel: Option<&CoverCancel>,
    decode: &mut impl FnMut(&[u8]) -> Option<T>,
) -> Option<DecodedCover<T>> {
    if is_cancelled(cancel) {
        return None;
    }
    let (candidates, stopped_early) = scan_folder_candidates(fs, dir, true);
    if let Some(first) = candidates[0].as_deref() {
        if let Some(found) = try_candidate(fs, dir, first, known_files, cancel, decode) {
            return Some(found);
        }
        if is_cancelled(cancel) {
            return None;
        }
        if stopped_early {
            let (rest, _) = scan_folder_candidates(fs, dir, false);
            for name in rest[1..].iter().flatten() {
                if let Some(found) = try_candidate(fs, dir, name, known_files, cancel, decode) {
                    return Some(found);
                }
                if is_cancelled(cancel) {
                    return None;
                }
            }
            return None;
        }
    }
    for name in candidates[1..].iter().flatten() {
        if let Some(found) = try_candidate(fs, dir, name, known_files, cancel, decode) {
            return Some(found);
        }
        if is_cancelled(cancel) {
            return None;
        }
    }
    None
}
