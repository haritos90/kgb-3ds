//! Screen models and controls for Artists, Albums, and Playlists views.

use server::music::library::{self, ScanPhase};
use server::paths;
use server::storage::Storage as Place;
use ui::Label;
use ui::model::controls::music;
use ui::model::{
    Acts, Bottom, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Key, PanelEmpty, Storage, Tone,
};
use ui::screens::FILE_LIST_ROWS;

use super::{Location, ViewRow, album_label, artist_label, playlist_label};
use crate::language;
use crate::nav::Frame;
use crate::nav::control::Control;
use crate::nav::music::State;
use crate::nav::music::list::{blank, format_kbps, length, songs_count};
use crate::nav::music::options::folder_label;

fn capped_count(label: Label, count: usize, is_capped: bool) -> String {
    if is_capped {
        let shown = format!("{}+", language::count(count as u64));
        language::counted_with(label, count, &[&shown])
    } else {
        language::counted(label, count)
    }
}

fn playlists_count(count: usize) -> String {
    language::counted(Label::CountPlaylists, count)
}

impl State {
    fn view_crumbs(&self) -> Vec<String> {
        match &self.location {
            Location::Folders => {
                let mut crumbs = vec![language::string(Place::Sd.label())];
                crumbs.extend(self.folder.split('/').filter(|part| !part.is_empty()).map(String::from));
                crumbs
            }
            Location::Artists => {
                let mut crumbs = vec![language::string(Label::ChipArtists)];
                if !self.root.is_empty() {
                    crumbs.push(folder_label(&self.root));
                }
                crumbs
            }
            Location::Artist(name) => vec![language::string(Label::ChipArtists), artist_label(name)],
            Location::ArtistAll(name) => {
                vec![language::string(Label::ChipArtists), artist_label(name), language::string(Label::MusicAllSongs)]
            }
            Location::ArtistAlbum { artist, album } => {
                vec![language::string(Label::ChipArtists), artist_label(artist), album_label(album)]
            }
            Location::Albums => {
                let mut crumbs = vec![language::string(Label::ChipAlbums)];
                if !self.root.is_empty() {
                    crumbs.push(folder_label(&self.root));
                }
                crumbs
            }
            Location::Album { name, .. } => vec![language::string(Label::ChipAlbums), album_label(name)],
            Location::Playlists => vec![language::string(Label::ChipPlaylists)],
            Location::Playlist(id) => {
                let name = self
                    .playlists
                    .playlist(id)
                    .map_or_else(String::new, |list| playlist_label(&list.name, list.is_system));
                vec![language::string(Label::ChipPlaylists), name]
            }
        }
    }

    fn scan_summary(&self, base: &str) -> String {
        let Some(scan) = &self.library_scan else {
            return language::string(Label::MusicScanning);
        };
        let is_top = matches!(self.location, Location::Artists | Location::Albums);
        let has_rows = is_top && !self.view_rows.is_empty();
        match scan.progress.phase() {
            ScanPhase::Discovering => {
                let discovered = scan.progress.discovered();
                if discovered == 0 {
                    let reading = language::string(Label::MusicScanning);
                    if has_rows { language::fill(Label::FilesSummary, &[base, &reading]) } else { reading }
                } else if has_rows {
                    language::fill(Label::FilesSummary, &[base, &songs_count(discovered)])
                } else {
                    language::fill(Label::MusicScanningSongs, &[&songs_count(discovered)])
                }
            }
            ScanPhase::Reading => {
                let total = scan.progress.total();
                if total == 0 {
                    return language::string(Label::MusicScanning);
                }
                let done = scan.progress.indexed().min(total);
                let pct = ((done * 100) / total).to_string();
                let done_text = language::count(done as u64);
                let total_text = language::count(total as u64);
                if has_rows {
                    let progress = language::fill(Label::MusicScanProgress, &[&done_text, &total_text, &pct]);
                    language::fill(Label::FilesSummary, &[base, &progress])
                } else {
                    language::counted_with(Label::MusicScanProgressSongs, total, &[&done_text, &total_text, &pct])
                }
            }
        }
    }

    fn view_summary(&self) -> String {
        let is_capped = self.library.as_deref().is_some_and(|index| index.is_capped);
        let base = match &self.location {
            Location::Artists => capped_count(Label::CountArtists, self.view_rows.len(), is_capped),
            Location::Albums => capped_count(Label::CountAlbums, self.view_rows.len(), is_capped),
            Location::Playlists => {
                let count = self.view_rows.iter().filter(|row| matches!(row, ViewRow::Playlist { .. })).count();
                playlists_count(count)
            }
            Location::Artist(name)
                if self.library.as_deref().is_some_and(|index| {
                    index
                        .artists
                        .iter()
                        .find(|item| library::tag_key(&item.name) == library::tag_key(name))
                        .is_some_and(|group| group.albums.len() >= 2)
                }) =>
            {
                let count = self.view_rows.iter().filter(|row| matches!(row, ViewRow::Album { .. })).count();
                capped_count(Label::CountAlbums, count, is_capped)
            }
            Location::Playlist(_) => songs_count(self.view_rows.len()),
            _ => capped_count(Label::CountSongs, self.view_rows.len(), is_capped),
        };
        if self.is_library_busy() {
            return self.scan_summary(&base);
        }
        if self.order.is_default() || matches!(self.location, Location::Playlists) {
            base
        } else {
            language::fill(Label::FilesSummary, &[&base, &self.order.short_label()])
        }
    }

    fn view_entry(&self, row: &ViewRow, playing: Option<&str>) -> FileEntry {
        match row {
            ViewRow::Artist { name, songs, .. } => FileEntry {
                kind: FileKind::Artist,
                name: artist_label(name),
                meta: songs_count(*songs),
                date: String::new(),
                is_marked: false,
            },
            ViewRow::Album { name, songs, .. } => FileEntry {
                kind: FileKind::Album,
                name: album_label(name),
                meta: songs_count(*songs),
                date: String::new(),
                is_marked: false,
            },
            ViewRow::AllSongs { songs, .. } => FileEntry {
                kind: FileKind::Audio,
                name: language::string(Label::MusicAllSongs),
                meta: songs_count(*songs),
                date: String::new(),
                is_marked: false,
            },
            ViewRow::Playlist { name, is_system, songs, .. } => FileEntry {
                kind: if *is_system { FileKind::Favorite } else { FileKind::Playlist },
                name: playlist_label(name, *is_system),
                meta: songs_count(*songs),
                date: String::new(),
                is_marked: false,
            },
            ViewRow::NewPlaylist => FileEntry {
                kind: FileKind::NewPlaylist,
                name: language::string(Label::ActionNewPlaylist),
                meta: String::new(),
                date: String::new(),
                is_marked: false,
            },
            ViewRow::Song { song, is_missing, .. } => {
                let is_now = !*is_missing && playing.is_some_and(|now| paths::is_same(now, &song.track.path));
                let kind = if *is_missing {
                    FileKind::Other
                } else if is_now {
                    FileKind::Playing
                } else {
                    FileKind::Audio
                };
                let meta = if *is_missing {
                    language::string(Label::MusicMissing)
                } else {
                    song.track
                        .millis
                        .map_or_else(|| if song.size > 0 { language::size(song.size) } else { String::new() }, length)
                };
                let is_marked = self.playlists.is_favorite(&song.track.path);
                FileEntry { kind, name: song.track.title.clone(), meta, date: String::new(), is_marked }
            }
        }
    }

    pub(in crate::nav::music) fn view_list(&self, frame: &Frame) -> FileList {
        let playing = State::playing_path(frame);
        let total = self.view_rows.len();
        let rows = self.cursor.list(total, FILE_LIST_ROWS, |at| {
            self.view_rows.get(at).map_or_else(blank, |row| self.view_entry(row, playing.as_deref()))
        });
        let storage = frame.status.sd.map(|space| Storage { free: space.free, total: space.total });
        FileList {
            crumbs: self.view_crumbs(),
            summary: self.view_summary(),
            summary_tone: Tone::Muted,
            is_busy: self.is_library_busy(),
            storage,
            focus: self.list_focus(),
            search: self.search.text().to_string(),
            has_ticks: false,
            rows,
        }
    }

    fn view_info(&self, row: &ViewRow) -> FileInfo {
        let fact =
            |label: Label, value: String| Fact { label: language::string(label), value, tone: Tone::Plain, mark: None };
        let (kind, name, detail, facts) = match row {
            ViewRow::Artist { name, songs, albums } => (
                FileKind::Artist,
                artist_label(name),
                songs_count(*songs),
                vec![
                    fact(Label::FactAlbums, language::count(*albums as u64)),
                    fact(Label::FactSongs, language::count(*songs as u64)),
                ],
            ),
            ViewRow::Album { name, artist, is_various, songs } => {
                let detail = if *is_various { language::string(Label::MusicVariousArtists) } else { artist.clone() };
                (
                    FileKind::Album,
                    album_label(name),
                    detail,
                    vec![fact(Label::FactSongs, language::count(*songs as u64))],
                )
            }
            ViewRow::AllSongs { artist, songs } => (
                FileKind::Audio,
                language::string(Label::MusicAllSongs),
                artist_label(artist),
                vec![fact(Label::FactSongs, language::count(*songs as u64))],
            ),
            ViewRow::Playlist { name, is_system, songs, .. } => (
                if *is_system { FileKind::Favorite } else { FileKind::Playlist },
                playlist_label(name, *is_system),
                songs_count(*songs),
                vec![fact(Label::FactSongs, language::count(*songs as u64))],
            ),
            ViewRow::NewPlaylist => {
                (FileKind::NewPlaylist, language::string(Label::ActionNewPlaylist), String::new(), Vec::new())
            }
            ViewRow::Song { song, is_missing, .. } => {
                if *is_missing {
                    let missing = language::string(Label::MusicMissing);
                    let facts = vec![Fact {
                        label: language::string(Label::FactFormat),
                        value: missing.clone(),
                        tone: Tone::Warn,
                        mark: None,
                    }];
                    (FileKind::Other, song.track.title.clone(), missing, facts)
                } else {
                    let mut facts = Vec::new();
                    if let Some(millis) = song.track.millis {
                        facts.push(fact(Label::FactLength, length(millis)));
                    }
                    if let Some(format) = &song.format {
                        facts.push(fact(Label::FactFormat, format.codec.name().to_string()));
                        if format.kbps > 0 {
                            facts.push(fact(Label::FactBitRate, format_kbps(format.kbps)));
                        }
                    }
                    (FileKind::Audio, song.track.title.clone(), song.track.detail.clone(), facts)
                }
            }
        };
        let position = language::fill(
            Label::PositionOf,
            &[&language::count(self.cursor.cursor() as u64 + 1), &language::count(self.view_rows.len() as u64)],
        );
        FileInfo { kind, name, position, detail, facts, preview: None }
    }

    pub(in crate::nav::music) fn view_panel(&self, frame: &Frame) -> Bottom {
        let row = self.view_rows.get(self.cursor.cursor());
        let playing = State::playing_path(frame);
        let is_playing_selected = matches!(
            row,
            Some(ViewRow::Song { song, is_missing: false, .. })
                if playing.as_deref().is_some_and(|now| paths::is_same(now, &song.track.path))
        );
        let is_missing_selected = matches!(row, Some(ViewRow::Song { is_missing: true, .. }));
        let primary = match row {
            Some(
                ViewRow::Artist { .. } | ViewRow::Album { .. } | ViewRow::AllSongs { .. } | ViewRow::Playlist { .. },
            ) => Some(language::string(Label::ControlOpen)),
            Some(ViewRow::NewPlaylist) => Some(language::string(Label::ControlNew)),
            Some(ViewRow::Song { .. }) if is_playing_selected => Some(language::string(Label::ControlPlaying)),
            Some(ViewRow::Song { .. }) => Some(language::string(music::PLAY.label)),
            None => None,
        };
        let acts = if self.location == Location::Playlists {
            Acts::SongsUnsorted(self.music_view)
        } else {
            Acts::Songs(self.music_view)
        };
        Bottom::FilePanel(FilePanel {
            item: row.map(|row| self.view_info(row)),
            can_go_up: self.location.is_nested() || self.is_searching(),
            primary,
            is_primary_on: row.is_some() && !is_missing_selected,
            status: String::new(),
            status_tone: Tone::Accent,
            mini_player: self.mini_player(frame),
            acts,
            clipboard: String::new(),
            is_searched: self.is_searching(),
            empty: if self.is_library_busy() { PanelEmpty::Loading } else { PanelEmpty::Folder },
        })
    }

    pub(in crate::nav::music) fn view_controls(&self, frame: &Frame) -> Vec<Control> {
        let mut controls = Vec::new();
        let playing = State::playing_path(frame);
        match self.view_rows.get(self.cursor.cursor()) {
            Some(
                ViewRow::Artist { .. } | ViewRow::Album { .. } | ViewRow::AllSongs { .. } | ViewRow::Playlist { .. },
            ) => {
                controls.push(Control::named(&[Key::A], Label::ControlOpen));
            }
            Some(ViewRow::NewPlaylist) => controls.push(Control::named(&[Key::A], Label::ControlNew)),
            Some(ViewRow::Song { is_missing: true, .. }) | None => {}
            Some(ViewRow::Song { song, .. })
                if playing.as_deref().is_some_and(|now| paths::is_same(now, &song.track.path)) =>
            {
                controls.push(Control::named(&[Key::A], Label::ControlPlaying));
            }
            Some(ViewRow::Song { .. }) => controls.push(Control::bound(&music::PLAY)),
        }
        if self.is_searching() {
            controls.push(Control::named(&[Key::B], Label::ControlClearSearch));
        } else if self.location.is_nested() {
            controls.push(Control::named(&[Key::B], Label::ControlBack));
        }
        controls.push(Control::chord(&[Key::L, Key::R], Label::ControlSearch));
        controls
    }
}
