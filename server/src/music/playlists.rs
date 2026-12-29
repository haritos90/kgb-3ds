//! Persistent music playlists and the pre-existing Favorites list.

mod format;
mod glance;
mod inner;
mod loading;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io;
#[cfg(not(target_os = "horizon"))]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use super::cache::{Cache as SongCache, Cached};
use super::queue::Track;
use super::tags::{title_or_name, visible};
use crate::card::{self, dirs};
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::state::{Note, State};
use crate::storage::PLAYLISTS_FILE;
use format::encode;
pub use glance::{Brief, is_early};
use inner::{Inner, PendingOp};
use loading::Loaded;

/// Stable internal ID for the built-in Favorites playlist.
pub const FAVORITES_ID: &str = "favorites";
/// Most playlists kept, including the built-in Favorites list.
pub const PLAYLISTS_MAX: usize = 64;
/// Most tracks kept in one playlist.
pub const TRACKS_MAX: usize = 2_000;
/// Longest user playlist name in characters.
pub const NAME_CHARS_MAX: usize = 64;
/// Longest SD card path stored in a playlist.
const PATH_BYTES_MAX: usize = 1024;
/// Largest playlist file read from or written to SD.
const FILE_BYTES_MAX: u64 = 2 << 20;
/// Between a song's artist and album in `Track::detail`.
const JOINER: &str = " · ";

/// One playlist: built-in Favorites or a user-created list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Playlist {
    pub id: String,
    /// User-chosen name; empty for built-in Favorites.
    pub name: String,
    pub is_system: bool,
    pub tracks: Vec<String>,
}

/// Why a playlist edit was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PlaylistError {
    EmptyName,
    DuplicateName,
    TooManyPlaylists,
    TooManyTracks,
    TooLarge,
    NotFound,
    Protected,
    InvalidPath,
    /// A later version of the app keeps the file.
    Newer,
}

/// What could not be kept, until the screen says it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// The file could not be written.
    Save(Failure),
    /// A playlist made before the load.
    Create(PlaylistError),
    /// Another edit made before the load.
    Edit(PlaylistError),
}

/// Shared playlist store, loaded and saved off the screen thread.
pub struct Playlists {
    inner: Mutex<Inner>,
    write: Mutex<()>,
    is_loaded: AtomicBool,
    max_bytes: usize,
    #[cfg(not(target_os = "horizon"))]
    copies: AtomicUsize,
    #[cfg(not(target_os = "horizon"))]
    searches: AtomicUsize,
}

impl Default for Playlists {
    fn default() -> Playlists {
        Playlists::with_max_bytes(FILE_BYTES_MAX as usize)
    }
}

impl Playlists {
    pub fn with_max_bytes(max_bytes: usize) -> Playlists {
        Playlists {
            inner: Mutex::default(),
            write: Mutex::default(),
            is_loaded: AtomicBool::new(false),
            max_bytes,
            #[cfg(not(target_os = "horizon"))]
            copies: AtomicUsize::new(0),
            #[cfg(not(target_os = "horizon"))]
            searches: AtomicUsize::new(0),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.is_loaded.load(Ordering::Acquire)
    }

    pub fn is_dirty(&self) -> bool {
        self.inner.locked().is_dirty
    }

    /// Whether unsaved edits await an off-thread flush.
    pub fn needs_flush(&self) -> bool {
        let inner = self.inner.locked();
        let is_outgrown = inner.outgrown == Some(inner.generation) && inner.unsaved.contains(&Failure::TooLarge);
        (inner.is_dirty && !is_outgrown) || !inner.pending.is_empty()
    }

    /// What was not kept, and why; told once.
    pub fn take_refused(&self) -> Option<Refused> {
        self.inner.locked().refused.take()
    }

    /// Monotonic counter bumped on every playlist or favorite change.
    pub fn revision(&self) -> u64 {
        self.inner.locked().revision
    }

    /// Snapshot of all playlists, Favorites pinned first.
    pub fn snapshot(&self) -> Vec<Playlist> {
        #[cfg(not(target_os = "horizon"))]
        self.copies.fetch_add(1, Ordering::Relaxed);
        self.inner.locked().playlists.clone()
    }

    /// Snapshot of one playlist by ID.
    pub fn playlist(&self, id: &str) -> Option<Playlist> {
        #[cfg(not(target_os = "horizon"))]
        self.copies.fetch_add(1, Ordering::Relaxed);
        self.inner.locked().playlists.iter().find(|list| list.id == id).cloned()
    }

    /// Lists copied whole, and searches through every list.
    #[cfg(not(target_os = "horizon"))]
    pub fn work(&self) -> (usize, usize) {
        (self.copies.load(Ordering::Relaxed), self.searches.load(Ordering::Relaxed))
    }

    /// Number of songs in Favorites.
    pub fn favorites_count(&self) -> usize {
        self.inner.locked().favorites.len()
    }

    /// O(1) FAT32 case-insensitive membership check in Favorites.
    pub fn is_favorite(&self, path: &str) -> bool {
        self.inner.locked().favorites.contains(&fold_key(path))
    }

    /// The lists to edit; refused where edits are lost.
    fn editable(&self) -> Result<MutexGuard<'_, Inner>, PlaylistError> {
        let inner = self.inner.locked();
        if inner.is_newer { Err(PlaylistError::Newer) } else { Ok(inner) }
    }

    /// Toggles `path` in Favorites; returns its new favorited state.
    pub fn toggle_favorite(&self, path: &str) -> Result<bool, PlaylistError> {
        if !is_valid_path(path) {
            return Err(PlaylistError::InvalidPath);
        }
        let mut inner = self.editable()?;
        let key = fold_key(path);
        let now_fav = if inner.favorites.contains(&key) {
            inner.remove_track_raw(FAVORITES_ID, path)?;
            inner.record_pending(PendingOp::RemoveTrack { id: FAVORITES_ID.to_string(), path: path.to_string() });
            false
        } else {
            inner.add_track_raw(FAVORITES_ID, path, self.max_bytes)?;
            inner.record_pending(PendingOp::AddTrack { id: FAVORITES_ID.to_string(), path: path.to_string() });
            true
        };
        inner.note_change();
        Ok(now_fav)
    }

    /// Creates a new user playlist and returns its stable ID.
    pub fn create(&self, name: &str, reserved: &[&str]) -> Result<String, PlaylistError> {
        self.create_with(name, reserved, None).map(|(id, _)| id)
    }

    /// As `create`, with `song` in it if it fits.
    pub fn create_with(
        &self,
        name: &str,
        reserved: &[&str],
        song: Option<&str>,
    ) -> Result<(String, Option<PlaylistError>), PlaylistError> {
        let cleaned = clean_name(name);
        if cleaned.is_empty() {
            return Err(PlaylistError::EmptyName);
        }
        let mut inner = self.editable()?;
        let id = inner.create_raw(&cleaned, reserved, self.max_bytes)?;
        inner.record_pending(PendingOp::Create { id: id.clone(), name: cleaned });
        let added = song.map(|path| (path, inner.add_track_raw(&id, path, self.max_bytes)));
        if let Some((path, Ok(_))) = added {
            inner.record_pending(PendingOp::AddTrack { id: id.clone(), path: path.to_string() });
        }
        inner.note_change();
        Ok((id, added.and_then(|(_, added)| added.err())))
    }

    /// Renames a user playlist; refuses built-in Favorites.
    pub fn rename(&self, id: &str, name: &str, reserved: &[&str]) -> Result<(), PlaylistError> {
        if id == FAVORITES_ID {
            return Err(PlaylistError::Protected);
        }
        let cleaned = clean_name(name);
        if cleaned.is_empty() {
            return Err(PlaylistError::EmptyName);
        }
        let mut inner = self.editable()?;
        if !inner.rename_raw(id, &cleaned, reserved, self.max_bytes)? {
            return Ok(());
        }
        inner.record_pending(PendingOp::Rename { id: id.to_string(), name: cleaned });
        inner.note_change();
        Ok(())
    }

    /// Deletes a user playlist; refuses built-in Favorites.
    pub fn delete(&self, id: &str) -> Result<(), PlaylistError> {
        if id == FAVORITES_ID {
            return Err(PlaylistError::Protected);
        }
        let mut inner = self.editable()?;
        let before = inner.playlists.len();
        inner.playlists.retain(|list| list.id != id);
        if inner.playlists.len() == before {
            return Err(PlaylistError::NotFound);
        }
        inner.gained.retain(|(kept, _)| kept != id);
        inner.record_pending(PendingOp::Delete { id: id.to_string() });
        inner.note_change();
        Ok(())
    }

    /// Adds `path` to playlist `id`; false if already present.
    pub fn add_track(&self, id: &str, path: &str) -> Result<bool, PlaylistError> {
        let mut inner = self.editable()?;
        let added = inner.add_track_raw(id, path, self.max_bytes)?;
        if added {
            inner.record_pending(PendingOp::AddTrack { id: id.to_string(), path: path.to_string() });
            inner.note_change();
        }
        Ok(added)
    }

    /// Removes `path` from playlist `id`; true if removed.
    pub fn remove_track(&self, id: &str, path: &str) -> Result<bool, PlaylistError> {
        let mut inner = self.editable()?;
        let removed = inner.remove_track_raw(id, path)?;
        if removed {
            inner.record_pending(PendingOp::RemoveTrack { id: id.to_string(), path: path.to_string() });
            inner.note_change();
        }
        Ok(removed)
    }

    /// Removes track at `index` from playlist `id`; true if removed.
    pub fn remove_track_at(&self, id: &str, index: usize) -> Result<bool, PlaylistError> {
        let mut inner = self.editable()?;
        let path = inner
            .playlists
            .iter()
            .find(|list| list.id == id)
            .ok_or(PlaylistError::NotFound)?
            .tracks
            .get(index)
            .cloned();
        let Some(path) = path else { return Ok(false) };
        let removed = inner.remove_track_raw(id, &path)?;
        if removed {
            inner.record_pending(PendingOp::RemoveTrack { id: id.to_string(), path });
            inner.note_change();
        }
        Ok(removed)
    }

    /// Toggles `path` in playlist `id`; returns new membership state.
    pub fn toggle_track(&self, id: &str, path: &str) -> Result<bool, PlaylistError> {
        if id == FAVORITES_ID {
            return self.toggle_favorite(path);
        }
        if !is_valid_path(path) {
            return Err(PlaylistError::InvalidPath);
        }
        let mut inner = self.editable()?;
        let folded = fold_key(path);
        let has = inner
            .playlists
            .iter()
            .find(|list| list.id == id)
            .ok_or(PlaylistError::NotFound)?
            .tracks
            .iter()
            .any(|item| fold_key(item) == folded);
        let now_in = if has {
            inner.remove_track_raw(id, path)?;
            inner.record_pending(PendingOp::RemoveTrack { id: id.to_string(), path: path.to_string() });
            false
        } else {
            inner.add_track_raw(id, path, self.max_bytes)?;
            inner.record_pending(PendingOp::AddTrack { id: id.to_string(), path: path.to_string() });
            true
        };
        inner.note_change();
        Ok(now_in)
    }

    /// Moves a track from `from` to `to` within playlist `id`.
    pub fn move_track(&self, id: &str, from: usize, to: usize) -> Result<bool, PlaylistError> {
        let mut inner = self.editable()?;
        let Some(moved) = inner.move_track_raw(id, from, to)? else { return Ok(false) };
        inner.record_pending(moved);
        inner.note_change();
        Ok(true)
    }

    /// Remaps exact and nested paths across every playlist.
    pub fn remap_prefix(&self, from: &str, to: &str) -> usize {
        let mut inner = self.inner.locked();
        let changed = inner.remap_prefix_raw(from, to);
        if changed > 0 {
            inner.note_change();
        }
        if !inner.is_loaded && !from.trim_end_matches('/').is_empty() && is_valid_path(to) && from != to {
            inner.record_pending(PendingOp::RemapPrefix { from: from.to_string(), to: to.to_string() });
        }
        changed
    }

    /// Removes tracks from playlist `id` absent according to `exists`.
    pub fn prune_missing(&self, id: &str, mut exists: impl FnMut(&str) -> bool) -> usize {
        let tracks = {
            let inner = self.inner.locked();
            let Some(list) = inner.playlists.iter().find(|list| list.id == id) else { return 0 };
            list.tracks.clone()
        };
        let missing: Vec<String> = tracks.into_iter().filter(|path| !exists(path)).collect();
        if missing.is_empty() {
            return 0;
        }
        let missing_keys: HashSet<String> = missing.iter().map(|path| fold_key(path)).collect();
        let mut inner = self.inner.locked();
        let Some(list) = inner.find_mut(id) else { return 0 };
        let is_fav = list.is_system;
        let before = list.tracks.len();
        list.tracks.retain(|track| !missing_keys.contains(&fold_key(track)));
        let removed = before - list.tracks.len();
        if removed > 0 {
            if is_fav {
                inner.rebuild_favorites();
            }
            for path in missing {
                inner.record_pending(PendingOp::RemoveTrack { id: id.to_string(), path });
            }
            inner.note_change();
        }
        removed
    }

    /// Loads from card; transient errors keep disk for another try.
    pub fn load(&self, fs: &dyn Fs, state: &State) {
        drop(self.read_card(fs, state));
    }

    fn read_card(&self, fs: &dyn Fs, state: &State) -> io::Result<()> {
        let _alone = self.write.locked();
        if self.is_loaded() {
            return Ok(());
        }
        let loaded = loading::load(fs, state, self.max_bytes as u64)?;
        let mut inner = self.inner.locked();
        inner.is_loaded = true;
        self.is_loaded.store(true, Ordering::Release);
        let pending = std::mem::take(&mut inner.pending);
        let is_damaged = matches!(loaded, Loaded::Damaged(_));
        inner.playlists = match loaded {
            Loaded::Newer => {
                inner.give_way(&pending);
                return Ok(());
            }
            Loaded::Damaged(list) | Loaded::List(list) => list,
            Loaded::Missing => Vec::new(),
        };
        inner.ensure_favorites();
        inner.note_gain(FAVORITES_ID);
        inner.next_id = 1;
        inner.sync_next_id();
        if inner.replay(pending, self.max_bytes) || is_damaged {
            inner.note_change();
        } else {
            (inner.is_dirty, inner.revision) = (false, inner.revision + 1);
        }
        Ok(())
    }

    /// Writes atomically when loaded and dirty; false otherwise.
    pub fn save(&self, fs: &dyn Fs) -> io::Result<bool> {
        let _writing = self.write.locked();
        let (generation, snapshot) = {
            let inner = self.inner.locked();
            if !inner.is_loaded || !inner.is_dirty {
                return Ok(false);
            }
            (inner.generation, inner.playlists.clone())
        };
        let Some(text) = encode(&snapshot, self.max_bytes) else {
            self.inner.locked().outgrown = Some(generation);
            return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
        };
        card::ensure_dirs(fs, dirs::APP)?;
        card::write_whole(fs, PLAYLISTS_FILE, text.as_bytes())?;
        let mut inner = self.inner.locked();
        inner.unsaved.clear();
        if inner.generation == generation {
            inner.is_dirty = false;
        }
        Ok(true)
    }

    /// Retries deferred load if needed, then saves when dirty.
    pub fn flush(&self, fs: &dyn Fs, state: &State) -> io::Result<bool> {
        let needs_load = {
            let inner = self.inner.locked();
            !inner.is_loaded && (inner.is_dirty || !inner.pending.is_empty())
        };
        let read = if needs_load { self.read_card(fs, state) } else { Ok(()) };
        let saved = read.and_then(|()| self.save(fs));
        if let Err(error) = &saved {
            self.tell_unsaved(error, state);
        }
        saved
    }

    /// Tells why the edits are not saved, once per cause.
    fn tell_unsaved(&self, error: &io::Error, state: &State) {
        let fault = Fault::of_io(error);
        let mut inner = self.inner.locked();
        // An early edit's word goes first; the next try tells.
        let is_held = matches!(inner.refused, Some(Refused::Create(_) | Refused::Edit(_)));
        if is_held || inner.unsaved.contains(&fault.failure) {
            return;
        }
        inner.unsaved.push(fault.failure);
        inner.refused = Some(Refused::Save(fault.failure));
        drop(inner);
        state.log(Note::save_failed(PLAYLISTS_FILE, fault));
    }
}

/// Hydrates a playlist track from `cache` with zero SD I/O.
pub fn hydrate_track(path: &str, cache: &SongCache) -> Track {
    let name = paths::name(path);
    if let Some(Cached::Song { tags, format }) = cache.peek(path) {
        let title = title_or_name(tags.title, name);
        let detail =
            [tags.artist, tags.album].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(JOINER);
        return Track { path: path.to_string(), title, detail, millis: format.millis() };
    }
    Track { path: path.to_string(), title: title_or_name(String::new(), name), detail: String::new(), millis: None }
}

/// Case-folded key matching FAT32 path comparison.
pub(super) fn fold_key(text: &str) -> String {
    paths::fold(text)
}

/// Whether `path` is valid and short enough to persist.
pub(super) fn is_valid_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= PATH_BYTES_MAX && !path.contains('\0')
}

/// A list's name as shown; empty when nothing shows.
pub(super) fn clean_name(text: &str) -> String {
    visible(text, NAME_CHARS_MAX)
}
