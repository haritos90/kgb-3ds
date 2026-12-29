//! Row building, sorting, and track collection for Music library views.

use std::cmp::Ordering;

use server::music::folder::cmp_natural;
use server::music::library::{self, AlbumGroup, ArtistGroup, LibraryIndex, LibrarySong};
use server::music::queue::Track;
use server::music::resume::ResumeSource;
use ui::Label;
use ui::model::Search;
use ui::screens::FILE_LIST_ROWS;

use super::{GroupKind, Location, ViewRow, ViewRowId, album_label, artist_label, playlist_label};
use crate::language;
use crate::nav::music::State;
use crate::nav::music::options::{Order, Sort};

fn album_resume_source(name: &str, artist: &str, is_various: bool) -> ResumeSource {
    if !is_various && !artist.is_empty() {
        ResumeSource::ArtistAlbum { artist: artist.to_string(), album: name.to_string() }
    } else {
        ResumeSource::Album(name.to_string())
    }
}

impl Location {
    pub(in crate::nav::music) fn resume_source(&self) -> ResumeSource {
        match self {
            Location::Artist(name) | Location::ArtistAll(name) => ResumeSource::Artist(name.clone()),
            Location::ArtistAlbum { artist, album } => {
                ResumeSource::ArtistAlbum { artist: artist.clone(), album: album.clone() }
            }
            Location::Album { name, artist, is_various } => album_resume_source(name, artist, *is_various),
            Location::Playlist(id) => ResumeSource::Playlist(id.clone()),
            Location::Folders | Location::Artists | Location::Albums | Location::Playlists => ResumeSource::Single,
        }
    }
}

impl GroupKind {
    pub(in crate::nav::music) fn resume_source(&self) -> ResumeSource {
        match self {
            GroupKind::Artist(name) | GroupKind::ArtistAll(name) => ResumeSource::Artist(name.clone()),
            GroupKind::ArtistAlbum { artist, album } => {
                ResumeSource::ArtistAlbum { artist: artist.clone(), album: album.clone() }
            }
            GroupKind::Album { name, artist, is_various } => album_resume_source(name, artist, *is_various),
        }
    }
}

/// Compares two `LibrarySong`s by `order`.
fn cmp_library_songs(left: &LibrarySong, right: &LibrarySong, order: Order) -> Ordering {
    match order.sort {
        Sort::Default => Ordering::Equal,
        Sort::Title => {
            let cmp = cmp_natural(&left.track.title, &right.track.title)
                .then_with(|| cmp_natural(&left.name, &right.name))
                .then_with(|| left.name.cmp(&right.name));
            if order.is_descending { cmp.reverse() } else { cmp }
        }
        Sort::Artist => {
            let (a_left, a_right) = (left.artist.trim(), right.artist.trim());
            match (a_left.is_empty(), a_right.is_empty()) {
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                _ => {
                    let cmp = cmp_natural(a_left, a_right).then_with(|| a_left.cmp(a_right));
                    let directed = if order.is_descending { cmp.reverse() } else { cmp };
                    directed
                        .then_with(|| cmp_natural(&left.track.title, &right.track.title))
                        .then_with(|| cmp_natural(&left.name, &right.name))
                        .then_with(|| left.name.cmp(&right.name))
                }
            }
        }
        Sort::Length => match (left.track.millis, right.track.millis) {
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left_ms), Some(right_ms)) => {
                let cmp = left_ms.cmp(&right_ms);
                let directed = if order.is_descending { cmp.reverse() } else { cmp };
                directed
                    .then_with(|| cmp_natural(&left.track.title, &right.track.title))
                    .then_with(|| cmp_natural(&left.name, &right.name))
            }
            (None, None) => {
                cmp_natural(&left.track.title, &right.track.title).then_with(|| cmp_natural(&left.name, &right.name))
            }
        },
    }
}

/// Orders `rows` according to `order`, keeping pinned entries stable.
fn sort_view_rows(rows: &mut [ViewRow], order: Order) {
    if rows.is_empty() {
        return;
    }
    if rows.iter().all(|row| matches!(row, ViewRow::Song { .. })) {
        if order.sort == Sort::Default {
            if order.is_descending {
                rows.reverse();
            }
            return;
        }
        rows.sort_by(|left, right| match (left, right) {
            (ViewRow::Song { song: left_song, .. }, ViewRow::Song { song: right_song, .. }) => {
                cmp_library_songs(left_song, right_song, order)
            }
            _ => Ordering::Equal,
        });
        return;
    }
    let slice = if matches!(rows.first(), Some(ViewRow::AllSongs { .. })) { &mut rows[1..] } else { rows };
    if matches!(slice.first(), Some(ViewRow::Artist { .. } | ViewRow::Album { .. })) {
        slice.sort_by(|left, right| cmp_group_rows(left, right, order));
    }
}

fn group_key(row: &ViewRow) -> (&str, &str, bool, usize) {
    match row {
        ViewRow::Artist { name, songs, .. } => (name.as_str(), "", false, *songs),
        ViewRow::Album { name, artist, is_various, songs } => (name.as_str(), artist.as_str(), *is_various, *songs),
        _ => ("", "", false, 0),
    }
}

fn artist_bucket(artist: &str, is_various: bool) -> u8 {
    if is_various {
        1
    } else if artist.is_empty() {
        2
    } else {
        0
    }
}

fn cmp_group_rows(left: &ViewRow, right: &ViewRow, order: Order) -> Ordering {
    let (l_name, l_artist, l_various, l_songs) = group_key(left);
    let (r_name, r_artist, r_various, r_songs) = group_key(right);
    let tie = || {
        l_artist
            .is_empty()
            .cmp(&r_artist.is_empty())
            .then_with(|| cmp_natural(l_artist, r_artist))
            .then_with(|| l_artist.cmp(r_artist))
            .then_with(|| l_various.cmp(&r_various))
    };
    match order.sort {
        Sort::Length => {
            let cmp = l_songs.cmp(&r_songs);
            let directed = if order.is_descending { cmp.reverse() } else { cmp };
            directed.then_with(|| cmp_natural(l_name, r_name)).then_with(tie)
        }
        Sort::Artist if matches!((left, right), (ViewRow::Album { .. }, ViewRow::Album { .. })) => {
            let (l_artist, r_artist) = (l_artist.trim(), r_artist.trim());
            let (l_bucket, r_bucket) = (artist_bucket(l_artist, l_various), artist_bucket(r_artist, r_various));
            l_bucket
                .cmp(&r_bucket)
                .then_with(|| {
                    if l_bucket != 0 {
                        return Ordering::Equal;
                    }
                    let cmp = cmp_natural(l_artist, r_artist).then_with(|| l_artist.cmp(r_artist));
                    if order.is_descending { cmp.reverse() } else { cmp }
                })
                .then_with(|| l_name.is_empty().cmp(&r_name.is_empty()))
                .then_with(|| cmp_natural(l_name, r_name))
                .then_with(|| l_name.cmp(r_name))
        }
        _ => {
            // Unknown group always stays last.
            l_name.is_empty().cmp(&r_name.is_empty()).then_with(|| {
                let cmp = cmp_natural(l_name, r_name).then_with(|| l_name.cmp(r_name));
                let directed = if order.is_descending { cmp.reverse() } else { cmp };
                directed.then_with(tie)
            })
        }
    }
}

fn push_indexed_songs(rows: &mut Vec<ViewRow>, index: &LibraryIndex, ids: &[usize], search: &Search) {
    for &i in ids {
        let song = &index.songs[i];
        if search.matches(&[&song.track.title, &song.track.detail, &song.name]) {
            rows.push(ViewRow::Song { song: Box::new(song.clone()), is_missing: false });
        }
    }
}

fn build_artists_rows(index: &LibraryIndex, search: &Search) -> Vec<ViewRow> {
    let mut rows = Vec::new();
    for group in &index.artists {
        let shown = artist_label(&group.name);
        if search.matches(&[&shown]) {
            rows.push(ViewRow::Artist {
                name: group.name.clone(),
                songs: group.songs.len(),
                albums: group.albums.len(),
            });
        }
    }
    rows
}

fn same_tag(left: &str, right: &str) -> bool {
    library::tag_key(left) == library::tag_key(right)
}

fn same_album(group: &AlbumGroup, name: &str, artist: &str, is_various: bool) -> bool {
    same_tag(&group.name, name) && group.is_various == is_various && same_tag(&group.artist, artist)
}

fn artist_group<'a>(index: &'a LibraryIndex, name: &str) -> Option<&'a ArtistGroup> {
    let key = library::tag_key(name);
    index.artists.iter().find(|item| library::tag_key(&item.name) == key)
}

fn build_artist_rows(index: &LibraryIndex, artist_name: &str, search: &Search) -> Vec<ViewRow> {
    let mut rows = Vec::new();
    let Some(group) = artist_group(index, artist_name) else { return rows };
    if group.albums.len() < 2 {
        push_indexed_songs(&mut rows, index, &group.songs, search);
        return rows;
    }
    let all_label = language::string(Label::MusicAllSongs);
    if search.matches(&[&all_label]) {
        rows.push(ViewRow::AllSongs { artist: group.name.clone(), songs: group.songs.len() });
    }
    for album in &group.albums {
        let shown = album_label(&album.name);
        if search.matches(&[&shown]) {
            rows.push(ViewRow::Album {
                name: album.name.clone(),
                artist: group.name.clone(),
                is_various: false,
                songs: album.songs.len(),
            });
        }
    }
    rows
}

fn build_albums_rows(index: &LibraryIndex, search: &Search) -> Vec<ViewRow> {
    let mut rows = Vec::new();
    for group in &index.albums {
        let shown = album_label(&group.name);
        if search.matches(&[&shown, &group.artist]) {
            rows.push(ViewRow::Album {
                name: group.name.clone(),
                artist: group.artist.clone(),
                is_various: group.is_various,
                songs: group.songs.len(),
            });
        }
    }
    rows
}

/// A playlist's matching `songs`; only those are asked about.
fn playlist_rows(
    songs: impl Iterator<Item = LibrarySong>,
    search: &Search,
    is_missing: impl Fn(&str) -> bool,
) -> Vec<ViewRow> {
    let mut rows = Vec::new();
    for song in songs {
        if search.matches(&[&song.track.title, &song.track.detail, &song.name]) {
            let is_missing = is_missing(&song.track.path);
            rows.push(ViewRow::Song { is_missing, song: Box::new(song) });
        }
    }
    rows
}

/// What headers and Options count of the rows.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::nav::music) struct Tally {
    pub lists: usize,
    pub albums: usize,
    /// Songs that play; missing ones do not count.
    pub songs: usize,
    pub is_by_album: bool,
}

impl Tally {
    fn of(rows: &[ViewRow], is_by_album: bool) -> Tally {
        let mut tally = Tally { is_by_album, ..Tally::default() };
        for row in rows {
            match row {
                ViewRow::Playlist { .. } => tally.lists += 1,
                ViewRow::Album { .. } => tally.albums += 1,
                ViewRow::Song { is_missing: false, .. } => tally.songs += 1,
                _ => {}
            }
        }
        tally
    }
}

impl State {
    fn build_playlists_rows(&self) -> Vec<ViewRow> {
        let mut rows = Vec::new();
        for list in self.playlists.briefs() {
            let shown = playlist_label(&list.name, list.is_system);
            if self.search.matches(&[&shown]) {
                rows.push(ViewRow::Playlist {
                    id: list.id,
                    name: list.name,
                    is_system: list.is_system,
                    songs: list.tracks,
                });
            }
        }
        let new_label = language::string(Label::ActionNewPlaylist);
        if !self.is_searching() || self.search.matches(&[&new_label]) {
            rows.push(ViewRow::NewPlaylist);
        }
        rows
    }

    /// Whether the artist opened has albums to choose from.
    fn is_artist_by_album(&self) -> bool {
        let Location::Artist(name) = &self.location else { return false };
        let group = self.library.as_deref().and_then(|index| artist_group(index, name));
        group.is_some_and(|group| group.albums.len() >= 2)
    }

    fn build_playlist_songs(&self, id: &str) -> Vec<ViewRow> {
        let Some(list) = self.playlists.playlist(id) else { return Vec::new() };
        let songs = list.tracks.iter().map(|path| library::song_from_cache(path, &self.songs));
        playlist_rows(songs, &self.search, |path| self.is_playlist_track_missing(id, path))
    }

    /// Rebuilds visible rows for Artists, Albums, or Playlists views.
    pub(in crate::nav::music) fn rebuild_library_view(&mut self) {
        self.view_revision = self.playlists.revision();
        let mut rows = match &self.location {
            Location::Folders => return,
            Location::Artists => {
                self.library.as_deref().map_or_default(|index| build_artists_rows(index, &self.search))
            }
            Location::Artist(name) => {
                self.library.as_deref().map_or_default(|index| build_artist_rows(index, name, &self.search))
            }
            Location::ArtistAll(name) => {
                let mut list = Vec::new();
                if let Some(index) = self.library.as_deref()
                    && let Some(group) = artist_group(index, name)
                {
                    push_indexed_songs(&mut list, index, &group.songs, &self.search);
                }
                list
            }
            Location::ArtistAlbum { artist, album } => {
                let mut list = Vec::new();
                if let Some(index) = self.library.as_deref()
                    && let Some(group) = artist_group(index, artist)
                    && let Some(al) = group.albums.iter().find(|item| same_tag(&item.name, album))
                {
                    push_indexed_songs(&mut list, index, &al.songs, &self.search);
                }
                list
            }
            Location::Albums => self.library.as_deref().map_or_default(|index| build_albums_rows(index, &self.search)),
            Location::Album { name, artist, is_various } => {
                let mut list = Vec::new();
                if let Some(index) = self.library.as_deref()
                    && let Some(group) = index.albums.iter().find(|item| same_album(item, name, artist, *is_various))
                {
                    push_indexed_songs(&mut list, index, &group.songs, &self.search);
                }
                list
            }
            Location::Playlists => self.build_playlists_rows(),
            Location::Playlist(id) => self.build_playlist_songs(id),
        };
        sort_view_rows(&mut rows, self.order);
        self.tally = Tally::of(&rows, self.is_artist_by_album());
        self.view_rows = rows;
    }

    /// Rebuilds the library view, keeping cursor on its row.
    pub(in crate::nav::music) fn resort_library_keeping_cursor(&mut self) {
        let kept = self.view_rows.get(self.cursor.cursor()).map(|row| match row.id() {
            ViewRowId::Playlist(id) => ViewRowId::Playlist(self.playlists.lasting_id(&id).unwrap_or(id)),
            id => id,
        });
        self.rebuild_library_view();
        let total = self.view_rows.len();
        if let Some(id) = kept
            && let Some(at) = self.view_rows.iter().position(|row| row.id() == id)
        {
            self.cursor.jump(at, total, FILE_LIST_ROWS);
        } else {
            self.cursor.fit(total, FILE_LIST_ROWS);
        }
    }

    /// Playable tracks currently listed in the active library view.
    pub(in crate::nav::music) fn view_tracks(&self) -> Vec<Track> {
        self.view_rows
            .iter()
            .filter_map(|row| match row {
                ViewRow::Song { song, is_missing: false, .. } => Some(song.track.clone()),
                _ => None,
            })
            .collect()
    }

    /// Playable tracks belonging to an artist or album group.
    pub(in crate::nav::music) fn tracks_for_group(&self, kind: &GroupKind) -> Vec<Track> {
        let Some(index) = self.library.as_deref() else { return Vec::new() };
        match kind {
            GroupKind::Artist(name) | GroupKind::ArtistAll(name) => {
                artist_group(index, name).map_or_else(Vec::new, |group| index.tracks_for(&group.songs))
            }
            GroupKind::ArtistAlbum { artist, album } => artist_group(index, artist)
                .and_then(|group| group.albums.iter().find(|item| same_tag(&item.name, album)))
                .map_or_else(Vec::new, |al| index.tracks_for(&al.songs)),
            GroupKind::Album { name, artist, is_various } => index
                .albums
                .iter()
                .find(|group| same_album(group, name, artist, *is_various))
                .map_or_else(Vec::new, |group| index.tracks_for(&group.songs)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use server::music::cache::Cache;

    use super::*;

    #[test]
    fn only_the_songs_a_search_keeps_are_looked_for_on_the_card() {
        let paths = ["/music/dune.mp3", "/music/ember.mp3", "/music/dusk.mp3"];
        let (cache, asked, mut search) = (Cache::default(), RefCell::new(Vec::new()), Search::default());
        let songs = || paths.iter().map(|path| library::song_from_cache(path, &cache));
        let is_missing = |path: &str| {
            asked.borrow_mut().push(path.to_string());
            path.contains("dusk")
        };
        search.set("du");
        let rows = playlist_rows(songs(), &search, is_missing);
        let shown = rows.iter().map(|row| match row {
            ViewRow::Song { song, is_missing } => (song.track.title.as_str(), *is_missing),
            _ => panic!("not a song"),
        });
        assert_eq!(shown.collect::<Vec<_>>(), [("dune", false), ("dusk", true)]);
        assert_eq!(asked.take(), [paths[0], paths[2]]);
    }
}
