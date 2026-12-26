//! Playlist persistence off-thread, Favorites toggle, and Playlist Picker.

mod check;
mod menus;
mod picker;

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use check::{CheckedPlaylist, MissingCheck, PrunedPlaylist};
pub(super) use check::{Io, find_missing_tracks, fold_key, is_missing_audio};
pub(super) use picker::Picker;
use server::failure::Failure;
use server::music::playlists::{Brief, NAME_CHARS_MAX, PlaylistError};
use server::paths;
use server::toast::Toast;
use ui::Label;
use ui::model::{LineField, MusicView};
use ui::screens::{FILE_LIST_ROWS, MENU_WINDOW};

use super::options::ListPage;
use super::reading::holds;
use super::views::{Location, ViewRow};
use super::{State, Typing};
use crate::app::App;
use crate::language;
use crate::nav::{Effect, RowCursor};
use crate::period::RETRY_PAUSE;

/// Song selected for Song Options.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct SongTarget {
    pub path: String,
    pub title: String,
    /// Playlist ID when opened inside a playlist.
    pub playlist_id: Option<String>,
    /// Missing tracks known in the opened playlist.
    pub playlist_missing: usize,
    /// Whether this selected track is missing from the card.
    pub is_missing: bool,
}

/// Playlist selected for Playlist Options.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct PlaylistTarget {
    pub id: String,
    pub name: String,
    pub songs: usize,
    pub missing: usize,
    pub is_system: bool,
}

/// The line a playlist's name is typed on.
fn name_line(name: &str) -> LineField {
    LineField::new(name, language::text(Label::KeyboardPlaylistName), NAME_CHARS_MAX)
}

fn toast_playlist_error(app: &App, toast: Toast, error: PlaylistError) {
    match error {
        PlaylistError::DuplicateName => app.refusals.because(toast, Failure::Exists),
        PlaylistError::TooManyPlaylists | PlaylistError::TooManyTracks | PlaylistError::TooLarge => {
            app.refusals.because(toast, Failure::TooLarge);
        }
        PlaylistError::EmptyName | PlaylistError::InvalidPath => app.refusals.toast(Toast::NameNotAllowed, &[]),
        PlaylistError::NotFound => app.refusals.because(toast, Failure::NotFound),
        PlaylistError::Protected => app.refusals.because(toast, Failure::AccessDenied),
        PlaylistError::Newer => app.refusals.because(toast, Failure::PlaylistsNewer),
    }
}

impl State {
    /// Loads, checks, and flushes playlists off-thread once card is ready.
    pub(super) fn keep_playlists(&mut self, app: &App, is_scanned: bool, is_shown: bool, now: Instant) {
        self.playlist_io.loading.take();
        self.playlist_io.saving.take();
        self.take_playlist_prune(app);
        self.take_playlist_check();
        if let Some(error) = self.playlists.take_refused() {
            let toast = match error {
                PlaylistError::TooLarge => Toast::PlaylistsNotSaved,
                PlaylistError::DuplicateName | PlaylistError::TooManyPlaylists => Toast::NotCreated,
                _ => Toast::NotChanged,
            };
            toast_playlist_error(app, toast, error);
        }
        if self.playlists.revision() != self.view_revision && self.music_view == MusicView::Playlists {
            self.resort_library_keeping_cursor();
        }
        let can_io = is_scanned && !app.state.is_writing() && !app.state.is_closing();
        if can_io && !self.playlists.is_loaded() && self.playlist_io.loading.is_free() {
            let due = self.playlist_io.last_load_try.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_PAUSE);
            if due {
                self.playlist_io.last_load_try = Some(now);
                let (fs, state, playlists) = (app.sd.clone(), app.state.clone(), self.playlists.clone());
                self.playlist_io.loading.start(app, move || playlists.load(fs.as_ref(), &state));
            }
        }
        if can_io && self.playlists.needs_flush() && self.playlist_io.saving.is_free() {
            let due = self.playlist_io.last_save_try.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_PAUSE);
            if due {
                self.playlist_io.last_save_try = Some(now);
                let (fs, state, playlists) = (app.sd.clone(), app.state.clone(), self.playlists.clone());
                self.playlist_io.saving.start(app, move || {
                    playlists.flush(fs.as_ref(), &state).ok();
                });
            }
        }
        if can_io && is_shown && self.music_view == MusicView::Playlists {
            if let Some(id) = self.playlist_check_target() {
                self.start_playlist_check(app, &id);
                self.take_playlist_check();
            } else if self.playlist_io.check_target.is_some() {
                self.playlist_io.cancel_check();
            }
        }
    }

    fn playlist_check_target(&self) -> Option<String> {
        if self.music_view != MusicView::Playlists {
            return None;
        }
        match &self.list_page {
            ListPage::PlaylistOptions { target, .. } => return Some(target.id.clone()),
            ListPage::SongOptions { target, .. } => {
                if let Some(id) = &target.playlist_id {
                    return Some(id.clone());
                }
            }
            _ => {}
        }
        match &self.location {
            Location::Playlist(id) => Some(id.clone()),
            Location::Playlists => match self.view_rows.get(self.cursor.cursor()) {
                Some(ViewRow::Playlist { id, .. }) => Some(id.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn take_playlist_check(&mut self) {
        let Some(done) = self.playlist_io.checking.take() else { return };
        if self.playlist_io.check_in_flight != Some(done.id) {
            return;
        }
        self.playlist_io.check_in_flight = None;
        self.playlist_io.check_target = None;
        self.playlist_io.check_cancel = None;
        let Some(missing) = done.missing else { return };
        if done.revision != self.playlists.revision() {
            return;
        }
        let playlist_id = done.playlist_id;
        let matches_open =
            self.music_view == MusicView::Playlists && self.location == Location::Playlist(playlist_id.clone());
        self.playlist_io.put_checked(CheckedPlaylist {
            playlist_id: playlist_id.clone(),
            revision: done.revision,
            missing,
        });
        if matches_open {
            self.resort_library_keeping_cursor();
        }
        self.refresh_options_missing(&playlist_id);
    }

    fn take_playlist_prune(&mut self, app: &App) {
        let Some(done) = self.playlist_io.pruning.take() else { return };
        let matches = self.playlist_io.prune_in_flight == Some(done.id);
        if matches {
            self.playlist_io.prune_in_flight = None;
            self.playlist_io.prune_cancel = None;
        }
        if done.is_cancelled {
            return;
        }
        if matches && done.revision == self.playlists.revision() {
            self.playlist_io.put_checked(CheckedPlaylist {
                playlist_id: done.playlist_id,
                revision: done.revision,
                missing: HashSet::new(),
            });
        }
        if done.pruned > 0 {
            self.flush_playlists_soon(app);
            if self.music_view == MusicView::Playlists {
                self.resort_library_keeping_cursor();
            }
        }
    }

    pub(super) fn start_playlist_check(&mut self, app: &App, id: &str) {
        if app.state.is_closing() {
            return;
        }
        let revision = self.playlists.revision();
        let wants = (id.to_string(), revision);
        if self.playlist_io.touch_checked(id, revision) {
            if self.playlist_io.check_target.as_ref().is_some_and(|target| *target != wants) {
                self.playlist_io.cancel_check();
            }
            return;
        }
        let Some(brief) = self.playlists.brief(id) else { return };
        if brief.tracks == 0 {
            if self.playlist_io.check_target.as_ref().is_some_and(|target| *target != wants) {
                self.playlist_io.cancel_check();
            }
            return;
        }
        if !self.playlist_io.checking.is_free() {
            if self.playlist_io.check_target.as_ref() != Some(&wants) {
                self.playlist_io.cancel_check();
            }
            return;
        }
        let Some(list) = self.playlists.playlist(id) else { return };
        self.playlist_io.cancel_check();
        self.playlist_io.next_check = self.playlist_io.next_check.wrapping_add(1);
        let check_id = self.playlist_io.next_check;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (fs, state, audio_active) = (app.sd.clone(), app.state.clone(), app.music.audio_active_flag());
        let (playlist_id, tracks) = (id.to_string(), list.tracks);
        let started = self.playlist_io.checking.start(app, move || {
            let missing = find_missing_tracks(fs.as_ref(), &state, &tracks, &stop, Some(&audio_active), true);
            MissingCheck { id: check_id, playlist_id, revision, missing }
        });
        if started {
            self.playlist_io.check_in_flight = Some(check_id);
            self.playlist_io.check_target = Some(wants);
            self.playlist_io.check_cancel = Some(cancel);
        }
    }

    /// The lists a song can be added to.
    fn user_lists(&self) -> Vec<Brief> {
        self.playlists.briefs().into_iter().filter(|list| !list.is_system).collect()
    }

    /// Whether `path` in playlist `id` is known missing from card.
    pub(super) fn is_playlist_track_missing(&self, id: &str, path: &str) -> bool {
        if let Some(checked) = self.playlist_io.checked_for(id, self.playlists.revision()) {
            return checked.missing.contains(&fold_key(path));
        }
        if let Some(index) = self.library.as_deref()
            && !index.is_capped
            && !self.library_freshness.is_stale()
            && !self.root.is_empty()
            && holds(&self.root, path)
        {
            return !index.songs.iter().any(|song| paths::is_same(&song.track.path, path));
        }
        false
    }

    /// Count of tracks in playlist `id` known missing from card.
    pub(super) fn playlist_missing_count(&self, id: &str) -> usize {
        self.playlists
            .playlist(id)
            .map_or(0, |list| list.tracks.iter().filter(|path| self.is_playlist_track_missing(id, path)).count())
    }

    /// Removes missing tracks from playlist `id` and persists off-thread.
    pub(super) fn remove_missing_from_playlist(&mut self, app: &App, id: &str) {
        let rev = self.playlists.revision();
        let fresh_missing = self.playlist_io.checked_for(id, rev).map(|checked| checked.missing.clone());
        if let Some(missing) = fresh_missing {
            let pruned = self.playlists.prune_missing(id, |path| !missing.contains(&fold_key(path)));
            self.playlist_io.put_checked(CheckedPlaylist {
                playlist_id: id.to_string(),
                revision: self.playlists.revision(),
                missing: HashSet::new(),
            });
            if pruned > 0 {
                self.flush_playlists_soon(app);
                if self.music_view == MusicView::Playlists {
                    self.resort_library_keeping_cursor();
                }
            }
            return;
        }
        if app.state.is_closing() || !self.playlist_io.pruning.is_free() {
            return;
        }
        let Some(list) = self.playlists.playlist(id) else { return };
        if list.tracks.is_empty() {
            return;
        }
        self.playlist_io.next_check = self.playlist_io.next_check.wrapping_add(1);
        let prune_id = self.playlist_io.next_check;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (fs, state, audio_active) = (app.sd.clone(), app.state.clone(), app.music.audio_active_flag());
        let (playlists, target, tracks) = (self.playlists.clone(), id.to_string(), list.tracks);
        let started = self.playlist_io.pruning.start(app, move || {
            let Some(missing) = find_missing_tracks(fs.as_ref(), &state, &tracks, &stop, Some(&audio_active), false)
            else {
                return PrunedPlaylist {
                    id: prune_id,
                    playlist_id: target,
                    revision: playlists.revision(),
                    pruned: 0,
                    is_cancelled: true,
                };
            };
            let pruned = playlists.prune_missing(&target, |path| !missing.contains(&fold_key(path)));
            PrunedPlaylist {
                id: prune_id,
                playlist_id: target,
                revision: playlists.revision(),
                pruned,
                is_cancelled: false,
            }
        });
        if started {
            self.playlist_io.prune_in_flight = Some(prune_id);
            self.playlist_io.prune_cancel = Some(cancel);
        }
        self.take_playlist_prune(app);
    }

    /// Triggers an immediate off-thread save when card is idle.
    pub(super) fn flush_playlists_soon(&mut self, app: &App) {
        self.playlist_io.last_save_try = None;
        if app.state.is_closing()
            || app.state.is_writing()
            || !self.playlist_io.loading.is_free()
            || !self.playlists.needs_flush()
            || !self.playlist_io.saving.is_free()
        {
            return;
        }
        let (fs, state, playlists) = (app.sd.clone(), app.state.clone(), self.playlists.clone());
        self.playlist_io.saving.start(app, move || {
            playlists.flush(fs.as_ref(), &state).ok();
        });
    }

    /// Toggles `path` in Favorites and persists off-thread.
    pub(super) fn toggle_favorite_now(&mut self, app: &App, path: &str) {
        match self.playlists.toggle_favorite(path) {
            Ok(_) => {
                self.flush_playlists_soon(app);
                if self.music_view == MusicView::Playlists {
                    self.resort_library_keeping_cursor();
                }
            }
            Err(error) => toast_playlist_error(app, Toast::NotChanged, error),
        }
    }

    /// Opens the keys to name a new playlist.
    pub(super) fn ask_new_playlist(&mut self, add_song: Option<String>, from_playing: bool) -> Effect {
        self.typing = Some(Typing::NewPlaylist { add_song, from_playing });
        Effect::Type(name_line(""))
    }

    /// Opens the keys to rename an existing user playlist.
    fn ask_rename_playlist(&mut self, id: String, current: &str) -> Effect {
        self.typing = Some(Typing::RenamePlaylist { id });
        Effect::Type(name_line(current))
    }

    /// Finishes creating a playlist after keyboard entry.
    pub(super) fn finish_new_playlist(&mut self, app: &App, name: &str, add_song: Option<String>, from_playing: bool) {
        let reserved = [language::text(Label::MusicFavorites)];
        let id = match self.playlists.create(name, &reserved) {
            Ok(id) => id,
            Err(error) => {
                toast_playlist_error(app, Toast::NotCreated, error);
                return;
            }
        };
        if let Some(path) = add_song
            && let Err(error) = self.playlists.add_track(&id, &path)
        {
            toast_playlist_error(app, Toast::NotChanged, error);
        }
        self.flush_playlists_soon(app);
        if self.music_view == MusicView::Playlists {
            self.rebuild_library_view();
            if self.location == Location::Playlists
                && let Some(pos) = self
                    .view_rows
                    .iter()
                    .position(|row| matches!(row, ViewRow::Playlist { id: row_id, .. } if *row_id == id))
            {
                self.cursor.follow(pos, self.view_rows.len(), FILE_LIST_ROWS);
            } else {
                self.cursor.fit(self.view_rows.len(), FILE_LIST_ROWS);
            }
        }
        // Highlight the newly created playlist in any open picker.
        let user_lists = self.user_lists();
        if let Some(idx) = user_lists.iter().position(|list| list.id == id) {
            let total = 1 + user_lists.len();
            if from_playing {
                if let Some(picker) = &mut self.playing_picker {
                    picker.place.jump(1 + idx, total, MENU_WINDOW);
                }
            } else if let ListPage::PlaylistPicker(picker) = &mut self.list_page {
                picker.place.jump(1 + idx, total, MENU_WINDOW);
            }
        }
    }

    /// Finishes renaming a user playlist after keyboard entry.
    pub(super) fn finish_rename_playlist(&mut self, app: &App, id: &str, name: &str) {
        let reserved = [language::text(Label::MusicFavorites)];
        if let Err(error) = self.playlists.rename(id, name, &reserved) {
            toast_playlist_error(app, Toast::NotRenamed, error);
            return;
        }
        self.flush_playlists_soon(app);
        if self.music_view == MusicView::Playlists {
            self.resort_library_keeping_cursor();
        }
    }

    /// Deletes a user playlist after confirmation prompt.
    pub fn confirm_delete_playlist(&mut self, app: &App, id: &str) {
        if let Err(error) = self.playlists.delete(id) {
            toast_playlist_error(app, Toast::NotChanged, error);
            return;
        }
        self.flush_playlists_soon(app);
        if self.location == Location::Playlist(id.to_string()) {
            self.playlist_io.cancel_check();
            self.location = Location::Playlists;
            self.search.clear();
            self.cursor = RowCursor::default();
        }
        if self.music_view == MusicView::Playlists {
            self.rebuild_library_view();
            self.cursor.fit(self.view_rows.len(), FILE_LIST_ROWS);
        }
    }
}
