//! Internal mutable playlist state and pre-load mutation replay.

use std::collections::HashSet;

use super::glance::Standing;
use super::{
    FAVORITES_ID, PLAYLISTS_MAX, Playlist, PlaylistError, Refused, TRACKS_MAX, fold_key, format, is_valid_path,
};
use crate::failure::Failure;
use crate::paths;

/// Starts a saved playlist's ID.
const SAVED_ID: &str = "u-";
/// Starts an early playlist's ID; no saved one can.
pub(super) const EARLY_ID: &str = "u:";

/// Mutation recorded before the first disk load succeeds.
#[derive(Clone)]
pub(super) enum PendingOp {
    Create {
        id: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
    },
    AddTrack {
        id: String,
        path: String,
    },
    RemoveTrack {
        id: String,
        path: String,
    },
    /// `path` stands right before `beside`, or right after it.
    MoveTrack {
        id: String,
        path: String,
        beside: String,
        is_after: bool,
    },
    RemapPrefix {
        from: String,
        to: String,
    },
}

impl PendingOp {
    /// Whether a person made it, not a moved file.
    pub(super) fn is_edit(&self) -> bool {
        !matches!(self, PendingOp::RemapPrefix { .. })
    }
}

pub(super) struct Inner {
    /// Built-in Favorites stays pinned at index 0.
    pub playlists: Vec<Playlist>,
    /// Case-folded paths in Favorites for O(1) lookup.
    pub favorites: HashSet<String>,
    /// Next numeric suffix for new user playlist IDs.
    pub next_id: u64,
    pub generation: u64,
    pub revision: u64,
    pub is_dirty: bool,
    pub is_loaded: bool,
    /// A later version's file is kept, so nothing is edited.
    pub is_newer: bool,
    /// The generation too large for the file.
    pub outgrown: Option<u64>,
    /// What could not be kept, until the screen says it.
    pub refused: Option<Refused>,
    /// Why saves failed since the last good one.
    pub unsaved: Vec<Failure>,
    pub pending: Vec<PendingOp>,
    /// Early IDs, and the ones they were exchanged for.
    pub exchanged: Vec<(String, String)>,
    /// When each list last gained a path, as a count.
    pub gained: Vec<(String, u64)>,
    pub gains: u64,
    /// The song a screen last asked about.
    pub standing: Option<Standing>,
}

impl Default for Inner {
    fn default() -> Inner {
        Inner {
            playlists: vec![favorites_playlist()],
            favorites: HashSet::new(),
            next_id: 1,
            generation: 0,
            revision: 0,
            is_dirty: false,
            is_loaded: false,
            is_newer: false,
            outgrown: None,
            refused: None,
            unsaved: Vec::new(),
            pending: Vec::new(),
            exchanged: Vec::new(),
            gained: Vec::new(),
            gains: 0,
            standing: None,
        }
    }
}

pub(super) fn favorites_playlist() -> Playlist {
    Playlist { id: FAVORITES_ID.to_string(), name: String::new(), is_system: true, tracks: Vec::new() }
}

impl Inner {
    pub(super) fn note_change(&mut self) {
        self.is_dirty = true;
        self.generation += 1;
        self.revision += 1;
    }

    /// List `id` holds a path it did not hold before.
    pub(super) fn note_gain(&mut self, id: &str) {
        self.gains += 1;
        if let Some((_, stamp)) = self.gained.iter_mut().find(|(kept, _)| kept == id) {
            *stamp = self.gains;
        } else {
            self.gained.push((id.to_string(), self.gains));
        }
    }

    /// Keeps a later version's file; early edits go.
    pub(super) fn give_way(&mut self, early: &[PendingOp]) {
        let refused = early.iter().any(PendingOp::is_edit).then_some(Refused::Edit(PlaylistError::Newer));
        let revision = self.revision + 1;
        *self = Inner { is_loaded: true, is_newer: true, revision, refused, ..Inner::default() };
    }

    pub(super) fn record_pending(&mut self, op: PendingOp) {
        if !self.is_loaded {
            self.pending.push(op);
        }
    }

    pub(super) fn rebuild_favorites(&mut self) {
        self.favorites.clear();
        if let Some(fav) = self.playlists.first().filter(|list| list.is_system) {
            self.favorites.extend(fav.tracks.iter().map(|path| fold_key(path)));
        }
    }

    pub(super) fn ensure_favorites(&mut self) {
        if let Some(pos) = self.playlists.iter().position(|list| list.id == FAVORITES_ID) {
            let mut fav = self.playlists.remove(pos);
            fav.is_system = true;
            fav.name.clear();
            self.playlists.insert(0, fav);
        } else {
            if self.playlists.len() >= PLAYLISTS_MAX {
                self.playlists.truncate(PLAYLISTS_MAX - 1);
            }
            self.playlists.insert(0, favorites_playlist());
        }
        self.rebuild_favorites();
    }

    pub(super) fn sync_next_id(&mut self) {
        let highest = self
            .playlists
            .iter()
            .filter_map(|list| list.id.strip_prefix(SAVED_ID)?.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(highest.saturating_add(1));
    }

    pub(super) fn peek_id(&self) -> (String, u64) {
        let prefix = if self.is_loaded { SAVED_ID } else { EARLY_ID };
        let mut cursor = self.next_id;
        loop {
            let candidate = format!("{prefix}{cursor}");
            cursor = cursor.wrapping_add(1).max(1);
            if !self.playlists.iter().any(|list| list.id == candidate) {
                return (candidate, cursor);
            }
        }
    }

    pub(super) fn create_raw(
        &mut self,
        cleaned: &str,
        reserved: &[&str],
        max_bytes: usize,
    ) -> Result<String, PlaylistError> {
        if self.playlists.len() >= PLAYLISTS_MAX {
            return Err(PlaylistError::TooManyPlaylists);
        }
        if self.name_clashes(cleaned, reserved, None) {
            return Err(PlaylistError::DuplicateName);
        }
        let (id, next_id) = self.peek_id();
        if format::would_exceed_create(&self.playlists, &id, cleaned, max_bytes) {
            return Err(PlaylistError::TooLarge);
        }
        self.next_id = next_id;
        let name = cleaned.to_string();
        self.playlists.push(Playlist { id: id.clone(), name, is_system: false, tracks: Vec::new() });
        Ok(id)
    }

    pub(super) fn rename_raw(
        &mut self,
        id: &str,
        cleaned: &str,
        reserved: &[&str],
        max_bytes: usize,
    ) -> Result<bool, PlaylistError> {
        let Some(pos) = self.playlists.iter().position(|list| list.id == id) else {
            return Err(PlaylistError::NotFound);
        };
        if self.name_clashes(cleaned, reserved, Some(id)) {
            return Err(PlaylistError::DuplicateName);
        }
        if self.playlists[pos].name == cleaned {
            return Ok(false);
        }
        if format::would_exceed_rename(&self.playlists, pos, cleaned, max_bytes) {
            return Err(PlaylistError::TooLarge);
        }
        self.playlists[pos].name = cleaned.to_string();
        Ok(true)
    }

    pub(super) fn name_clashes(&self, cleaned: &str, reserved: &[&str], ignore_id: Option<&str>) -> bool {
        let folded = fold_key(cleaned);
        if folded == FAVORITES_ID || reserved.iter().any(|word| fold_key(word) == folded) {
            return true;
        }
        self.playlists
            .iter()
            .filter(|list| !list.is_system && ignore_id != Some(list.id.as_str()))
            .any(|list| fold_key(&list.name) == folded)
    }

    pub(super) fn find_mut(&mut self, id: &str) -> Option<&mut Playlist> {
        self.playlists.iter_mut().find(|list| list.id == id)
    }

    pub(super) fn add_track_raw(&mut self, id: &str, path: &str, max_bytes: usize) -> Result<bool, PlaylistError> {
        if !is_valid_path(path) {
            return Err(PlaylistError::InvalidPath);
        }
        let folded = fold_key(path);
        let Some(pos) = self.playlists.iter().position(|list| list.id == id) else {
            return Err(PlaylistError::NotFound);
        };
        if self.playlists[pos].tracks.iter().any(|existing| fold_key(existing) == folded) {
            return Ok(false);
        }
        if self.playlists[pos].tracks.len() >= TRACKS_MAX {
            return Err(PlaylistError::TooManyTracks);
        }
        if format::would_exceed_track(&self.playlists, path, max_bytes) {
            return Err(PlaylistError::TooLarge);
        }
        let is_fav = self.playlists[pos].is_system;
        self.playlists[pos].tracks.push(path.to_string());
        if is_fav {
            self.favorites.insert(folded);
        }
        self.note_gain(id);
        Ok(true)
    }

    pub(super) fn remove_track_raw(&mut self, id: &str, path: &str) -> Result<bool, PlaylistError> {
        let folded = fold_key(path);
        let Some(list) = self.find_mut(id) else {
            return Err(PlaylistError::NotFound);
        };
        let is_fav = list.is_system;
        let before = list.tracks.len();
        list.tracks.retain(|existing| fold_key(existing) != folded);
        let removed = list.tracks.len() < before;
        if removed && is_fav {
            self.favorites.remove(&folded);
        }
        Ok(removed)
    }

    /// Moves a row; gives the edit a load replays.
    pub(super) fn move_track_raw(
        &mut self,
        id: &str,
        from: usize,
        to: usize,
    ) -> Result<Option<PendingOp>, PlaylistError> {
        let Some(list) = self.find_mut(id) else {
            return Err(PlaylistError::NotFound);
        };
        if from >= list.tracks.len() || to >= list.tracks.len() || from == to {
            return Ok(None);
        }
        let path = list.tracks.remove(from);
        list.tracks.insert(to, path.clone());
        let is_after = from < to;
        let beside = list.tracks[if is_after { to - 1 } else { to + 1 }].clone();
        Ok(Some(PendingOp::MoveTrack { id: id.to_string(), path, beside, is_after }))
    }

    /// Puts `path` next to `beside`; true when it moved.
    fn place_track(&mut self, id: &str, path: &str, beside: &str, is_after: bool) -> bool {
        let Some(list) = self.find_mut(id) else { return false };
        let row = |path: &str| list.tracks.iter().position(|track| paths::is_same(track, path));
        let (Some(from), Some(beside)) = (row(path), row(beside)) else { return false };
        // Taking the song out moves the later rows up.
        let to = beside - usize::from(from < beside) + usize::from(is_after);
        if from == beside || from == to {
            return false;
        }
        let item = list.tracks.remove(from);
        list.tracks.insert(to, item);
        true
    }

    pub(super) fn remap_prefix_raw(&mut self, from: &str, to: &str) -> usize {
        let from = from.trim_end_matches('/');
        let to = to.trim_end_matches('/');
        if from.is_empty() || !is_valid_path(to) {
            return 0;
        }
        let mut changed = 0usize;
        let mut gaining = Vec::new();
        for list in &mut self.playlists {
            let before = changed;
            let mut next = Vec::with_capacity(list.tracks.len());
            let mut seen = HashSet::with_capacity(list.tracks.len());
            for track in std::mem::take(&mut list.tracks) {
                let (candidate, did_remap) = match remap_path(&track, from, to) {
                    Some(mapped) => (mapped, true),
                    None => (track, false),
                };
                if did_remap {
                    changed += 1;
                }
                if seen.insert(fold_key(&candidate)) {
                    next.push(candidate);
                }
            }
            list.tracks = next;
            if changed > before {
                gaining.push(list.id.clone());
            }
        }
        gaining.iter().for_each(|id| self.note_gain(id));
        if changed > 0 {
            self.rebuild_favorites();
        }
        changed
    }

    /// Whether an early edit was kept; notes a refusal.
    fn is_kept(&mut self, edit: Result<bool, PlaylistError>) -> bool {
        edit.unwrap_or_else(|error| {
            self.refused.get_or_insert(Refused::Edit(error));
            false
        })
    }

    pub(super) fn replay(&mut self, ops: Vec<PendingOp>, max_bytes: usize) -> bool {
        let mut id_map: Vec<(String, Option<String>)> = Vec::new();
        let mut changed = false;
        let resolve = |id: &str, map: &[(String, Option<String>)]| -> Option<String> {
            match map.iter().find(|(kept, _)| kept == id) {
                Some((_, mapped)) => mapped.clone(),
                None => Some(id.to_string()),
            }
        };
        for op in ops {
            match op {
                PendingOp::Create { id, name } => {
                    let made = self.create_raw(&name, &[], max_bytes);
                    changed |= made.is_ok();
                    if let Err(error) = made {
                        self.refused.get_or_insert(Refused::Create(error));
                    }
                    let mapped = made.ok();
                    if let Some((_, kept)) = id_map.iter_mut().find(|(early, _)| *early == id) {
                        *kept = mapped;
                    } else {
                        id_map.push((id, mapped));
                    }
                }
                PendingOp::Rename { id, name } => {
                    if let Some(target) = resolve(&id, &id_map)
                        && target != FAVORITES_ID
                    {
                        let renamed = self.rename_raw(&target, &name, &[], max_bytes);
                        changed |= self.is_kept(renamed);
                    }
                }
                PendingOp::Delete { id } => {
                    if let Some(target) = resolve(&id, &id_map)
                        && target != FAVORITES_ID
                    {
                        let before = self.playlists.len();
                        self.playlists.retain(|list| list.id != target);
                        changed |= self.playlists.len() < before;
                    }
                }
                PendingOp::AddTrack { id, path } => {
                    if let Some(target) = resolve(&id, &id_map) {
                        let added = self.add_track_raw(&target, &path, max_bytes);
                        changed |= self.is_kept(added);
                    }
                }
                PendingOp::RemoveTrack { id, path } => {
                    if let Some(target) = resolve(&id, &id_map) {
                        changed |= self.remove_track_raw(&target, &path).unwrap_or(false);
                    }
                }
                PendingOp::MoveTrack { id, path, beside, is_after } => {
                    if let Some(target) = resolve(&id, &id_map) {
                        changed |= self.place_track(&target, &path, &beside, is_after);
                    }
                }
                PendingOp::RemapPrefix { from, to } => {
                    changed |= self.remap_prefix_raw(&from, &to) > 0;
                }
            }
        }
        self.ensure_favorites();
        self.sync_next_id();
        self.exchanged = id_map.into_iter().filter_map(|(early, made)| Some((early, made?))).collect();
        changed
    }
}

/// Relocates `path` from `from` to `to` case-insensitively.
fn remap_path(path: &str, from: &str, to: &str) -> Option<String> {
    if paths::is_same(path, from) {
        return (path != to).then(|| to.to_string());
    }
    if !paths::is_inside(from, path) {
        return None;
    }
    let prefix_slashes = from.bytes().filter(|&byte| byte == b'/').count();
    let mut seen = 0usize;
    let slash_at = path.bytes().enumerate().find_map(|(i, byte)| {
        if byte == b'/' {
            seen += 1;
            (seen == prefix_slashes + 1).then_some(i)
        } else {
            None
        }
    })?;
    let next = format!("{to}{}", &path[slash_at..]);
    (next != path && is_valid_path(&next)).then_some(next)
}
