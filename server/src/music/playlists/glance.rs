//! What screens read of the lists, without copies.

#[cfg(not(target_os = "horizon"))]
use std::sync::atomic::Ordering;

use super::inner::{EARLY_ID, Inner, PendingOp};
use super::{FAVORITES_ID, Playlist, Playlists, fold_key};
use crate::lock::LockExt;
use crate::paths;

/// Whether `id` was given before the load, which exchanges it.
pub fn is_early(id: &str) -> bool {
    id.starts_with(EARLY_ID)
}

/// One list as a row shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Brief {
    pub id: String,
    /// Empty for built-in Favorites.
    pub name: String,
    pub is_system: bool,
    pub tracks: usize,
}

impl Brief {
    fn of(list: &Playlist) -> Brief {
        Brief { id: list.id.clone(), name: list.name.clone(), is_system: list.is_system, tracks: list.tracks.len() }
    }
}

/// Where one song stands in each list.
pub(super) struct Standing {
    revision: u64,
    path: String,
    places: Vec<Option<usize>>,
}

impl Playlists {
    /// Every list, Favorites first.
    pub fn briefs(&self) -> Vec<Brief> {
        self.inner.locked().playlists.iter().map(Brief::of).collect()
    }

    /// Whether a later version's file is kept, unread.
    pub fn is_newer(&self) -> bool {
        self.inner.locked().is_newer
    }

    /// Whether edits wait; `is_saving` may take them at once.
    pub fn is_unsaved(&self, is_saving: bool) -> bool {
        let inner = self.inner.locked();
        let waits = inner.is_dirty || inner.pending.iter().any(PendingOp::is_edit);
        waits && (!is_saving || !inner.unsaved.is_empty())
    }

    pub fn brief(&self, id: &str) -> Option<Brief> {
        self.inner.locked().playlists.iter().find(|list| list.id == id).map(Brief::of)
    }

    /// The ID the load gave to the early list `id`.
    pub fn lasting_id(&self, id: &str) -> Option<String> {
        self.inner.locked().exchanged.iter().find(|(early, _)| early == id).map(|(_, made)| made.clone())
    }

    /// Differs once playlist `id` gained a path.
    pub fn stamp(&self, id: &str) -> u64 {
        self.inner.locked().gained.iter().find(|(kept, _)| kept == id).map_or(0, |(_, stamp)| *stamp)
    }

    /// Whether playlist `id` contains `path` (case-insensitive).
    pub fn contains(&self, id: &str, path: &str) -> bool {
        if id == FAVORITES_ID {
            return self.inner.locked().favorites.contains(&fold_key(path));
        }
        self.position(id, path).is_some()
    }

    /// Where `path` stands in playlist `id`, and that list's length.
    pub fn position(&self, id: &str, path: &str) -> Option<(usize, usize)> {
        self.with_places(path, |inner, places| {
            let (list, place) = inner.playlists.iter().zip(places).find(|(list, _)| list.id == id)?;
            Some(((*place)?, list.tracks.len()))
        })
    }

    /// How many user playlists contain `path`.
    pub fn user_playlists_holding(&self, path: &str) -> usize {
        self.with_places(path, |inner, places| {
            inner.playlists.iter().zip(places).filter(|(list, place)| !list.is_system && place.is_some()).count()
        })
    }

    /// Looks `path` up once until a list changes.
    fn with_places<T>(&self, path: &str, read: impl FnOnce(&Inner, &[Option<usize>]) -> T) -> T {
        let mut inner = self.inner.locked();
        let revision = inner.revision;
        let known = inner.standing.take().filter(|known| known.revision == revision && known.path == path);
        let standing = known.unwrap_or_else(|| {
            #[cfg(not(target_os = "horizon"))]
            self.searches.fetch_add(1, Ordering::Relaxed);
            let place = |list: &Playlist| list.tracks.iter().position(|track| paths::is_same(track, path));
            Standing { revision, path: path.to_string(), places: inner.playlists.iter().map(place).collect() }
        });
        let answer = read(&inner, &standing.places);
        inner.standing = Some(standing);
        answer
    }
}
