//! Music library views: Folders, Artists, Albums, and Playlists.

mod render;
mod rows;
mod scan;

use server::music::folder::Listing;
use server::music::library::LibrarySong;
use server::paths;
use ui::Label;
use ui::model::controls::{files, music};
use ui::model::{Key, MusicView};
use ui::screens::FILE_LIST_ROWS;

use super::State;
use super::collect::Launch;
use super::options::ListPage;
use super::playlists::{PlaylistTarget, SongTarget};
use crate::app::App;
use crate::language;
use crate::nav::{Effect, Frame, Keys, RowCursor};
pub(super) use rows::Tally;
pub(super) use scan::{LibraryFreshness, LibraryRead, LibraryScan};

/// Where the user stands inside the Music views.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) enum Location {
    #[default]
    Folders,
    Artists,
    Artist(String),
    ArtistAll(String),
    ArtistAlbum {
        artist: String,
        album: String,
    },
    Albums,
    Album {
        name: String,
        artist: String,
        is_various: bool,
    },
    Playlists,
    Playlist(String),
}

impl Location {
    pub(super) fn is_nested(&self) -> bool {
        !matches!(self, Location::Folders | Location::Artists | Location::Albums | Location::Playlists)
    }
}

/// Which artist or album group Options acts on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum GroupKind {
    Artist(String),
    ArtistAll(String),
    ArtistAlbum { artist: String, album: String },
    Album { name: String, artist: String, is_various: bool },
}

/// Target of Group Options for Artists and Albums.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct GroupTarget {
    pub title: String,
    pub count: usize,
    pub kind: GroupKind,
}

/// One visible row in Artists, Albums, or Playlists views.
#[derive(Clone)]
pub(super) enum ViewRow {
    Artist { name: String, songs: usize, albums: usize },
    Album { name: String, artist: String, is_various: bool, songs: usize },
    AllSongs { artist: String, songs: usize },
    Playlist { id: String, name: String, is_system: bool, songs: usize },
    NewPlaylist,
    Song { song: Box<LibrarySong>, is_missing: bool },
}

/// Stable row identity kept across sort and search changes.
#[derive(PartialEq, Eq)]
pub(super) enum ViewRowId {
    Artist(String),
    Album { name: String, artist: String, is_various: bool },
    AllSongs,
    Playlist(String),
    NewPlaylist,
    Song(String),
}

impl ViewRow {
    pub(super) fn id(&self) -> ViewRowId {
        match self {
            ViewRow::Artist { name, .. } => ViewRowId::Artist(name.clone()),
            ViewRow::Album { name, artist, is_various, .. } => {
                ViewRowId::Album { name: name.clone(), artist: artist.clone(), is_various: *is_various }
            }
            ViewRow::AllSongs { .. } => ViewRowId::AllSongs,
            ViewRow::Playlist { id, .. } => ViewRowId::Playlist(id.clone()),
            ViewRow::NewPlaylist => ViewRowId::NewPlaylist,
            ViewRow::Song { song, .. } => ViewRowId::Song(song.track.path.clone()),
        }
    }
}

pub(super) fn artist_label(name: &str) -> String {
    if name.is_empty() { language::string(Label::MusicUnknownArtist) } else { name.to_string() }
}

pub(super) fn album_label(name: &str) -> String {
    if name.is_empty() { language::string(Label::MusicUnknownAlbum) } else { name.to_string() }
}

pub(super) fn playlist_label(name: &str, is_system: bool) -> String {
    if is_system { language::string(Label::MusicFavorites) } else { name.to_string() }
}

impl Location {
    /// Where `view` starts.
    pub(super) fn of(view: MusicView) -> Location {
        match view {
            MusicView::Folders => Location::Folders,
            MusicView::Artists => Location::Artists,
            MusicView::Albums => Location::Albums,
            MusicView::Playlists => Location::Playlists,
        }
    }
}

impl State {
    /// Switches between Folders, Artists, Albums, and Playlists views.
    pub(super) fn switch_view(&mut self, view: MusicView, frame: &Frame) {
        if self.music_view == view && !self.location.is_nested() {
            return;
        }
        self.cancel_collect();
        if self.music_view == MusicView::Folders && view != MusicView::Folders {
            self.cancel_enrich();
        }
        self.playlist_io.cancel_check();
        self.cancel_resume_start();
        self.music_view = view;
        self.location = Location::of(view);
        self.search.clear();
        self.cursor = RowCursor::default();
        self.list_page = ListPage::Browse;
        if view == MusicView::Folders {
            self.progress.needs_resort |= self.listing.as_deref().is_some_and(Listing::has_unprobed_songs);
            // The library scan may have counted these folders.
            self.progress.needs_sync = true;
            self.rebuild_view();
            self.cursor.fit(self.rows(), FILE_LIST_ROWS);
        } else {
            if self.is_library_view() {
                self.seed_library_from_cache();
            }
            self.rebuild_library_view();
            self.cursor.fit(self.view_rows.len(), FILE_LIST_ROWS);
            self.keep_library(frame.app, self.title_scan == super::TitleScan::Done, true);
        }
    }

    /// Navigates up one level within Artists, Albums, or Playlists.
    fn view_go_up(&mut self) {
        let (next, select_id) = match self.location.clone() {
            Location::Artist(name) => (Location::Artists, Some(ViewRowId::Artist(name))),
            Location::ArtistAll(name) => (Location::Artist(name), Some(ViewRowId::AllSongs)),
            Location::ArtistAlbum { artist, album } => {
                let id = ViewRowId::Album { name: album, artist: artist.clone(), is_various: false };
                (Location::Artist(artist), Some(id))
            }
            Location::Album { name, artist, is_various } => {
                (Location::Albums, Some(ViewRowId::Album { name, artist, is_various }))
            }
            Location::Playlist(id) => {
                self.playlist_io.cancel_check();
                (Location::Playlists, Some(ViewRowId::Playlist(id)))
            }
            Location::Folders | Location::Artists | Location::Albums | Location::Playlists => return,
        };
        self.location = next;
        self.search.clear();
        self.cursor = RowCursor::default();
        self.rebuild_library_view();
        let total = self.view_rows.len();
        if let Some(target) = select_id
            && let Some(at) = self.view_rows.iter().position(|row| row.id() == target)
        {
            self.cursor.follow(at, total, FILE_LIST_ROWS);
        } else {
            self.cursor.fit(total, FILE_LIST_ROWS);
        }
    }

    /// Plays the selected library song and opens Playing.
    fn play_view_song(&mut self, frame: &Frame, row_index: usize) {
        let Some(ViewRow::Song { song, is_missing, .. }) = self.view_rows.get(row_index) else { return };
        if *is_missing {
            return;
        }
        let path = song.track.path.clone();
        if State::playing_path(frame).as_deref().is_some_and(|now| paths::is_same(now, &path)) {
            self.open_playing(frame.now);
            return;
        }
        let mut tracks = Vec::new();
        let mut first = 0usize;
        for (i, row) in self.view_rows.iter().enumerate() {
            if let ViewRow::Song { song, is_missing: false, .. } = row {
                if i == row_index {
                    first = tracks.len();
                }
                tracks.push(song.track.clone());
            }
        }
        let source = self.location.resume_source();
        self.launch_tracks(frame.app, tracks, Launch::at(first, source), frame.now);
    }

    pub(super) fn view_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_playing() || keys.is_pressed(music::NOW_PLAYING.key) {
            self.open_live_or_resume(frame);
            return Effect::None;
        }
        if let Some(view) = self.switched_view(keys) {
            self.switch_view(view, frame);
            return Effect::None;
        }
        if keys.is_pressed(Key::B) {
            if !self.clear_search() {
                self.view_go_up();
            }
            return Effect::None;
        }
        if keys.is_search {
            return self.search_touched();
        }
        if keys.is_chord {
            return Effect::Search;
        }
        if keys.is_pressed(files::OPTIONS.key) {
            return self.open_view_options(frame.app);
        }
        if keys.is_pressed(music::SORT.key) && self.location != Location::Playlists {
            self.open_sort();
            return Effect::None;
        }
        let total = self.view_rows.len();
        self.cursor.step(keys.up_down, total, FILE_LIST_ROWS);
        if !keys.is_pressed(Key::A) {
            return Effect::None;
        }
        let at = self.cursor.cursor();
        match self.view_rows.get(at).cloned() {
            Some(ViewRow::Artist { name, .. }) => self.enter_location(Location::Artist(name)),
            Some(ViewRow::AllSongs { artist, .. }) => self.enter_location(Location::ArtistAll(artist)),
            Some(ViewRow::Album { name, artist, is_various, .. }) => match self.location.clone() {
                Location::Artist(group_artist) => {
                    self.enter_location(Location::ArtistAlbum { artist: group_artist, album: name });
                }
                _ => self.enter_location(Location::Album { name, artist, is_various }),
            },
            Some(ViewRow::Playlist { id, .. }) => self.enter_location(Location::Playlist(id)),
            Some(ViewRow::NewPlaylist) => return self.ask_new_playlist(None, false),
            Some(ViewRow::Song { .. }) => self.play_view_song(frame, at),
            None => {}
        }
        Effect::None
    }

    fn enter_location(&mut self, next: Location) {
        if self.location != next {
            self.playlist_io.cancel_check();
        }
        self.location = next;
        self.search.clear();
        self.cursor = RowCursor::default();
        self.list_page = ListPage::Browse;
        self.rebuild_library_view();
        self.cursor.fit(self.view_rows.len(), FILE_LIST_ROWS);
    }

    /// Target view requested by chip tap or Left/Right key.
    pub(super) fn switched_view(&self, keys: &Keys) -> Option<MusicView> {
        let turned = (keys.side != 0).then(|| crate::nav::cycle(&MusicView::ALL, self.music_view, keys.side));
        keys.chip.and_then(|i| MusicView::ALL.get(i).copied()).or(turned)
    }

    fn check_playlist_if_idle(&mut self, app: &App, id: &str) {
        self.take_playlist_check();
        if self.title_scan == super::TitleScan::Done && !app.state.is_writing() {
            self.start_playlist_check(app, id);
            self.take_playlist_check();
        }
    }

    fn open_view_options(&mut self, app: &App) -> Effect {
        let at = self.cursor.cursor();
        match self.view_rows.get(at).cloned() {
            Some(ViewRow::Song { song, mut is_missing }) => {
                let (playlist_id, playlist_missing) = match self.location.clone() {
                    Location::Playlist(id) => {
                        self.check_playlist_if_idle(app, &id);
                        let missing = self.playlist_missing_count(&id);
                        is_missing = self.is_playlist_track_missing(&id, &song.track.path);
                        (Some(id), missing)
                    }
                    _ => (None, 0),
                };
                self.open_song_options(SongTarget {
                    path: song.track.path,
                    title: song.track.title,
                    playlist_id,
                    playlist_missing,
                    is_missing,
                });
            }
            Some(ViewRow::Artist { name, songs, .. }) => {
                let target = GroupTarget { title: artist_label(&name), count: songs, kind: GroupKind::Artist(name) };
                self.list_page = ListPage::GroupOptions { target, cursor: 0 };
            }
            Some(ViewRow::AllSongs { artist, songs }) => {
                let target =
                    GroupTarget { title: artist_label(&artist), count: songs, kind: GroupKind::ArtistAll(artist) };
                self.list_page = ListPage::GroupOptions { target, cursor: 0 };
            }
            Some(ViewRow::Album { name, artist, is_various, songs }) => {
                let kind = match &self.location {
                    Location::Artist(group_artist) => {
                        GroupKind::ArtistAlbum { artist: group_artist.clone(), album: name.clone() }
                    }
                    _ => GroupKind::Album { name: name.clone(), artist, is_various },
                };
                let target = GroupTarget { title: album_label(&name), count: songs, kind };
                self.list_page = ListPage::GroupOptions { target, cursor: 0 };
            }
            Some(ViewRow::Playlist { id, name, is_system, songs }) => {
                self.check_playlist_if_idle(app, &id);
                let missing = self.playlist_missing_count(&id);
                let target = PlaylistTarget { id, name, songs, missing, is_system };
                self.list_page = ListPage::PlaylistOptions { target, cursor: 0 };
            }
            Some(ViewRow::NewPlaylist) => return self.ask_new_playlist(None, false),
            None => match self.location.clone() {
                Location::Playlists => return self.ask_new_playlist(None, false),
                Location::Playlist(id) => {
                    self.check_playlist_if_idle(app, &id);
                    if let Some(list) = self.playlists.playlist(&id) {
                        let missing = self.playlist_missing_count(&list.id);
                        let target = PlaylistTarget {
                            id: list.id,
                            name: list.name,
                            songs: list.tracks.len(),
                            missing,
                            is_system: list.is_system,
                        };
                        self.list_page = ListPage::PlaylistOptions { target, cursor: 0 };
                    }
                }
                _ => {
                    self.list_page = ListPage::Options { cursor: 3 };
                }
            },
        }
        Effect::None
    }
}
