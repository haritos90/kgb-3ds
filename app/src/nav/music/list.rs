//! The list: folders, songs by title, then unplayable files.

use server::music::Format;
use server::music::folder::{FolderSongs, Listing, Song, Subfolder, Unplayable};
use server::music::queue::Track;
use server::music::resume::ResumeSource;
use server::paths;
use server::storage::Storage as Place;
use ui::Label;
use ui::model::controls::{files, music};
use ui::model::{
    Acts, Bottom, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Key, MusicView, Storage, Tone,
};
use ui::screens::FILE_LIST_ROWS;

use super::collect::Launch;
use super::options::{ListPage, ListView};
use super::playlists::SongTarget;
use super::{State, Typing};
use crate::language;
use crate::nav::control::Control;
use crate::nav::{Effect, Frame, Keys, RowCursor, TextInput};

const MILLIS_PER_SECOND: u64 = 1000;
const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3600;
const HZ_PER_KHZ: u32 = 1000;

/// One row of the visible list.
#[derive(Clone, Copy)]
pub(super) enum Row<'a> {
    Folder(&'a Subfolder),
    /// The song and its position in the visible queue.
    Song(usize, &'a Song),
    Other(&'a Unplayable),
}

/// Stable row identity kept across sort and search changes.
#[derive(PartialEq, Eq)]
pub(super) enum RowId {
    Folder(String),
    Song(String),
    Other(String),
}

impl Row<'_> {
    pub(super) fn id(self) -> RowId {
        match self {
            Row::Folder(folder) => RowId::Folder(folder.name.clone()),
            Row::Song(_, song) => RowId::Song(song.name.clone()),
            Row::Other(other) => RowId::Other(other.name.clone()),
        }
    }
}

/// Row `at` in `view`: folders, then songs, then the rest.
fn row<'a>(listing: &'a Listing, view: &ListView, at: usize) -> Option<Row<'a>> {
    let songs = at.checked_sub(view.folders.len());
    let others = songs.and_then(|pos| pos.checked_sub(view.songs.len()));
    match (view.folders.get(at), songs, others) {
        (Some(&i), _, _) => listing.folders.get(i).map(Row::Folder),
        (None, Some(pos), None) => {
            view.songs.get(pos).and_then(|&i| listing.songs.get(i)).map(|song| Row::Song(pos, song))
        }
        (None, _, Some(pos)) => view.others.get(pos).and_then(|&i| listing.others.get(i)).map(Row::Other),
        (None, None, None) => None,
    }
}

/// Such as "3:42", or "1:02:05" past an hour.
pub fn length(millis: u64) -> String {
    let seconds = millis / MILLIS_PER_SECOND;
    let (hours, minutes) = (seconds / SECONDS_PER_HOUR, seconds % SECONDS_PER_HOUR / SECONDS_PER_MINUTE);
    let seconds = seconds % SECONDS_PER_MINUTE;
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Such as "44.1 kHz", "48 kHz", or "22.05 kHz".
fn format_khz(rate: u32) -> String {
    let places = match rate % HZ_PER_KHZ {
        0 => 0,
        frac if frac % 100 == 0 => 1,
        frac if frac % 10 == 0 => 2,
        _ => 3,
    };
    let value = language::decimal(f64::from(rate) / f64::from(HZ_PER_KHZ), places);
    language::fill(Label::ValueKhz, &[&value])
}

/// Codec, bitrate, sample rate, and channels.
pub fn format_line(format: &Format) -> String {
    let mut parts = vec![format.codec.name().to_string()];
    if format.kbps > 0 {
        parts.push(format_kbps(format.kbps));
    }
    if format.rate > 0 {
        parts.push(format_khz(format.rate));
    }
    let line = language::current().join(Label::DetailPair, &parts);
    match format.channels {
        1 => language::fill(Label::ValueMono, &[&line]),
        2 => language::fill(Label::ValueStereo, &[&line]),
        _ => line,
    }
}

/// Such as "320 kb/s".
pub(super) fn format_kbps(kbps: u32) -> String {
    language::fill(Label::ValueKbps, &[&kbps.to_string()])
}

/// A row past the listing; never drawn while it reads.
pub(super) fn blank() -> FileEntry {
    FileEntry { kind: FileKind::Other, name: String::new(), meta: String::new(), date: String::new(), is_marked: false }
}

pub(super) fn songs_count(count: usize) -> String {
    language::counted(Label::CountSongs, count)
}

/// Formats a subfolder's recursive song count for rows and cards.
pub(super) fn folder_songs_text(state: FolderSongs) -> String {
    match state {
        FolderSongs::Pending | FolderSongs::Failed | FolderSongs::Counting { songs: 0, .. } => {
            language::PENDING.to_string()
        }
        FolderSongs::Counting { songs, is_capped } => {
            let shown = if is_capped {
                format!("{}+", language::count(songs as u64))
            } else {
                format!("{}{}", language::count(songs as u64), language::PENDING)
            };
            language::counted_with(Label::CountSongs, songs, &[&shown])
        }
        FolderSongs::Counted { songs, is_capped } => {
            if is_capped {
                let shown = format!("{}+", language::count(songs as u64));
                language::counted_with(Label::CountSongs, songs, &[&shown])
            } else {
                songs_count(songs)
            }
        }
    }
}

/// Formats a total song count with pending or capped marks.
pub(super) fn summary_songs_text(total: usize, any_pending: bool, any_capped: bool) -> String {
    if total == 0 && any_pending {
        return language::PENDING.to_string();
    }
    if any_capped {
        let shown = format!("{}+", language::count(total as u64));
        return language::counted_with(Label::CountSongs, total, &[&shown]);
    }
    songs_count(total)
}

impl State {
    pub(super) fn row(&self, at: usize) -> Option<Row<'_>> {
        row(self.listing.as_deref()?, &self.view, at)
    }

    pub(super) fn is_searching(&self) -> bool {
        self.search.is_active()
    }

    /// Recomputes the filtered & sorted view of `self.listing`.
    pub(super) fn rebuild_view(&mut self) {
        self.view = match self.listing.as_deref() {
            Some(listing) => ListView::build(listing, &self.search, self.order),
            None => ListView::default(),
        };
    }

    /// Rebuilds the view, keeping the cursor on its row.
    pub(super) fn resort_keeping_cursor(&mut self) {
        if self.music_view != MusicView::Folders {
            self.resort_library_keeping_cursor();
            return;
        }
        let kept = self.row(self.cursor.cursor()).map(Row::id);
        self.rebuild_view();
        let total = self.rows();
        if let Some(id) = kept
            && let Some(at) = (0..total).find(|&i| self.row(i).is_some_and(|entry| entry.id() == id))
        {
            self.cursor.jump(at, total, FILE_LIST_ROWS);
        } else {
            self.cursor.fit(total, FILE_LIST_ROWS);
        }
    }

    /// Opens the system keyboard for Music list search.
    pub(super) fn ask_search(&mut self) -> Effect {
        self.typing = Some(Typing::Search);
        Effect::Type(TextInput { hint: language::text(Label::KeyboardSearch), initial: self.search.text().to_string() })
    }

    /// Applies `text` as filter and jumps to row zero.
    pub(super) fn search_for(&mut self, text: &str) {
        self.search.set(text);
        if self.music_view == MusicView::Folders {
            self.rebuild_view();
        } else {
            self.rebuild_library_view();
        }
        self.cursor = RowCursor::default();
        self.list_page = ListPage::Browse;
    }

    /// Clears the active search; true when a search was active.
    pub(super) fn clear_search(&mut self) -> bool {
        if self.music_view != MusicView::Folders {
            let was_on = self.search.clear();
            if was_on {
                self.resort_library_keeping_cursor();
            }
            return was_on;
        }
        let kept = self.row(self.cursor.cursor()).map(Row::id);
        let was_on = self.search.clear();
        if was_on {
            self.rebuild_view();
            let total = self.rows();
            if let Some(id) = kept
                && let Some(at) = (0..total).find(|&i| self.row(i).is_some_and(|entry| entry.id() == id))
            {
                self.cursor.jump(at, total, FILE_LIST_ROWS);
            } else {
                self.cursor.fit(total, FILE_LIST_ROWS);
            }
        }
        was_on
    }

    /// Header magnifier clears an active search, else opens search.
    pub(super) fn search_touched(&mut self) -> Effect {
        if self.clear_search() { Effect::None } else { self.ask_search() }
    }

    /// The song playing now, by its path.
    pub(super) fn playing_path(frame: &Frame) -> Option<String> {
        frame.app.music.live_path()
    }

    /// Whether `song` in this folder matches the live track.
    fn is_playing_song(&self, playing: Option<&str>, song: &Song) -> bool {
        playing.is_some_and(|now| paths::is_same(now, &paths::join(&self.folder, &song.name)))
    }

    fn entry(&self, row: Row<'_>, playing: Option<&str>) -> FileEntry {
        let (kind, name, meta, is_marked) = match row {
            Row::Folder(folder) => (FileKind::Folder, folder.name.clone(), folder_songs_text(folder.state), false),
            Row::Song(_, song) => {
                let path = paths::join(&self.folder, &song.name);
                let kind = if self.is_playing_song(playing, song) { FileKind::Playing } else { FileKind::Audio };
                let meta = if song.is_probed() {
                    song.track.millis.map_or_else(|| language::size(song.size), length)
                } else {
                    language::PENDING.to_string()
                };
                let is_fav = self.playlists.is_favorite(&path);
                (kind, song.track.title.clone(), meta, is_fav)
            }
            Row::Other(other) => (FileKind::Other, other.name.clone(), other.format.to_string(), false),
        };
        FileEntry { kind, name, meta, date: String::new(), is_marked }
    }

    pub(super) fn visible_song_summary(&self) -> (usize, bool, bool) {
        let Some(listing) = self.listing.as_deref() else { return (0, false, false) };
        if !self.is_searching() {
            return (listing.song_count(), listing.has_pending_folders(), listing.has_capped_folders());
        }
        let mut nested = 0usize;
        let mut any_pending = false;
        let mut any_capped = false;
        for &i in &self.view.folders {
            if let Some(folder) = listing.folders.get(i) {
                nested = nested.saturating_add(folder.songs());
                any_pending |= !folder.state.is_counted();
                any_capped |= folder.is_capped();
            }
        }
        (self.view.songs.len().saturating_add(nested), any_pending, any_capped)
    }

    pub(super) fn list_focus(&self) -> Focus {
        match self.list_page {
            ListPage::Browse => Focus::None,
            ListPage::Options { .. }
            | ListPage::SongOptions { .. }
            | ListPage::GroupOptions { .. }
            | ListPage::PlaylistOptions { .. }
            | ListPage::PlaylistPicker(_) => Focus::Item,
            ListPage::Sort { .. } => Focus::List,
        }
    }

    pub(super) fn list(&self, frame: &Frame) -> FileList {
        let mut crumbs = vec![language::string(Place::Sd.label())];
        crumbs.extend(self.folder.split('/').filter(|part| !part.is_empty()).map(String::from));
        let playing = State::playing_path(frame);
        let total = self.rows();
        let rows = self.cursor.list(total, FILE_LIST_ROWS, |at| {
            self.row(at).map_or_else(blank, |row| self.entry(row, playing.as_deref()))
        });
        let (total_songs, any_pending, any_capped) = self.visible_song_summary();
        let count = summary_songs_text(total_songs, any_pending, any_capped);
        let summary = if self.order.is_default() {
            count
        } else {
            language::fill(Label::FilesSummary, &[&count, &self.order.short_label()])
        };
        let storage = frame.status.sd.map(|space| Storage { free: space.free, total: space.total });
        FileList {
            crumbs,
            summary,
            summary_tone: Tone::Muted,
            is_busy: self.is_enriching(),
            storage,
            focus: self.list_focus(),
            search: self.search.text().to_string(),
            has_ticks: false,
            rows,
        }
    }

    fn info(&self, row: Row<'_>) -> FileInfo {
        let fact =
            |label: Label, value: String, tone: Tone| Fact { label: language::string(label), value, tone, mark: None };
        let (kind, name, detail, facts) = match row {
            Row::Folder(folder) => (FileKind::Folder, folder.name.clone(), folder_songs_text(folder.state), Vec::new()),
            Row::Song(_, song) => {
                let mut facts = Vec::new();
                if let Some(format) = song.format {
                    if let Some(millis) = song.track.millis {
                        facts.push(fact(Label::FactLength, length(millis), Tone::Plain));
                    }
                    facts.push(fact(Label::FactFormat, format.codec.name().to_string(), Tone::Plain));
                    if format.kbps > 0 {
                        facts.push(fact(Label::FactBitRate, format_kbps(format.kbps), Tone::Plain));
                    }
                } else {
                    facts.push(fact(Label::FactLength, language::PENDING.to_string(), Tone::Muted));
                    facts.push(fact(Label::FactFormat, song.codec.name().to_string(), Tone::Plain));
                }
                (FileKind::Audio, song.track.title.clone(), song.track.detail.clone(), facts)
            }
            Row::Other(other) => {
                let refused = language::fill(Label::ValueNotSupported, &[other.format]);
                let facts = vec![
                    fact(Label::FactFormat, refused, Tone::Warn),
                    fact(Label::FactSize, language::size(other.size), Tone::Plain),
                ];
                (FileKind::Other, other.name.clone(), String::new(), facts)
            }
        };
        let position = language::fill(
            Label::PositionOf,
            &[&language::count(self.cursor.cursor() as u64 + 1), &language::count(self.rows() as u64)],
        );
        FileInfo { kind, name, position, detail, facts, preview: None }
    }

    /// The selected row's card; under it, the tappable mini-player bar.
    pub(super) fn panel(&self, frame: &Frame) -> Bottom {
        let row = self.row(self.cursor.cursor());
        let playing = State::playing_path(frame);
        let is_playing_selected =
            matches!(row, Some(Row::Song(_, song)) if self.is_playing_song(playing.as_deref(), song));
        let primary = match row {
            Some(Row::Folder(_)) => Some(language::string(Label::ControlOpen)),
            Some(Row::Song(..)) if is_playing_selected => Some(language::string(Label::ControlPlaying)),
            Some(Row::Song(..) | Row::Other(_)) => Some(language::string(music::PLAY.label)),
            None => None,
        };
        Bottom::FilePanel(FilePanel {
            item: row.map(|row| self.info(row)),
            can_go_up: self.is_inside() || self.is_searching(),
            primary,
            is_primary_on: !matches!(row, Some(Row::Other(_))),
            status: String::new(),
            status_tone: Tone::Accent,
            mini_player: self.mini_player(frame),
            acts: Acts::Songs(self.music_view),
            clipboard: String::new(),
            is_searched: self.is_searching(),
            empty: ui::model::PanelEmpty::Folder,
        })
    }

    pub(super) fn list_controls(&self, frame: &Frame) -> Vec<Control> {
        let mut controls = Vec::new();
        let playing = State::playing_path(frame);
        match self.row(self.cursor.cursor()) {
            Some(Row::Folder(_)) => controls.push(Control::named(&[Key::A], Label::ControlOpen)),
            Some(Row::Song(_, song)) if self.is_playing_song(playing.as_deref(), song) => {
                controls.push(Control::named(&[Key::A], Label::ControlPlaying));
            }
            Some(Row::Song(..)) => controls.push(Control::bound(&music::PLAY)),
            Some(Row::Other(_)) | None => {}
        }
        if self.is_searching() {
            controls.push(Control::named(&[Key::B], Label::ControlClearSearch));
        } else if self.is_inside() {
            controls.push(Control::named(&[Key::B], Label::ControlBack));
        }
        controls.push(Control::chord(&[Key::L, Key::R], Label::ControlSearch));
        controls
    }

    /// Handles list movement, views, open, play, search, sort, options.
    pub(super) fn list_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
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
                self.go_up(frame.now);
            }
            return Effect::None;
        }
        if keys.is_search {
            return self.search_touched();
        }
        if keys.is_chord {
            return self.ask_search();
        }
        if keys.is_pressed(files::OPTIONS.key) {
            if let Some(Row::Song(_, song)) = self.row(self.cursor.cursor()) {
                let path = paths::join(&self.folder, &song.name);
                let title = song.track.title.clone();
                self.open_song_options(SongTarget {
                    path,
                    title,
                    playlist_id: None,
                    playlist_missing: 0,
                    is_missing: false,
                });
            } else {
                self.list_page = ListPage::Options { cursor: 0 };
            }
            return Effect::None;
        }
        if keys.is_pressed(music::SORT.key) {
            self.open_sort();
            return Effect::None;
        }
        let total = self.rows();
        self.cursor.step(keys.up_down, total, FILE_LIST_ROWS);
        if !keys.is_pressed(Key::A) {
            return Effect::None;
        }
        match self.row(self.cursor.cursor()) {
            Some(Row::Folder(folder)) => {
                let inside = paths::join(&self.folder, &folder.name);
                self.open(inside, None, frame.now);
            }
            Some(Row::Song(at, _)) => self.play(frame, at),
            Some(Row::Other(_)) | None => {}
        }
        Effect::None
    }

    /// Plays visible song `at` and opens Playing immediately.
    fn play(&mut self, frame: &Frame, at: usize) {
        let Some(listing) = self.listing.clone() else { return };
        let Some(&song_index) = self.view.songs.get(at) else { return };
        let path = paths::join(&self.folder, &listing.songs[song_index].name);
        if State::playing_path(frame).as_deref().is_some_and(|now| paths::is_same(now, &path)) {
            self.open_playing(frame.now);
            return;
        }
        let tracks: Vec<Track> =
            self.view.songs.iter().filter_map(|&i| listing.songs.get(i)).map(|song| song.track.clone()).collect();
        self.launch_tracks(frame.app, tracks, Launch::at(at, ResumeSource::Folder(self.folder.clone())), frame.now);
    }
}
