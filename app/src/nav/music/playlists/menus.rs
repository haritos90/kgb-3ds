//! Song, Group, and Playlist Options menus on the Music tab.

use server::music::playlists::{FAVORITES_ID, hydrate_track};
use server::music::queue::Track;
use server::music::resume::ResumeSource;
use server::paths;
use server::toast::Toast;
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key, MusicView};
use ui::screens::FILE_LIST_ROWS;

use super::{Picker, PlaylistTarget, SongTarget, toast_playlist_error};
use crate::language;
use crate::nav::files::actions;
use crate::nav::music::State;
use crate::nav::music::collect::Launch;
use crate::nav::music::list::{songs_count, summary_songs_text};
use crate::nav::music::options::ListPage;
use crate::nav::music::views::{GroupTarget, ViewRow, playlist_label};
use crate::nav::{Ask, Effect, Frame, Keys};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SongChoice {
    Favorite,
    AddToPlaylist,
    RemoveFromPlaylist,
    MoveUp,
    MoveDown,
    RemoveMissing,
    PlayAll,
    ShuffleAll,
    Sort,
    ShowInFiles,
    MusicFolder,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlaylistChoice {
    PlayAll,
    ShuffleAll,
    RemoveMissing,
    Rename,
    Delete,
    NewPlaylist,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GroupChoice {
    PlayAll,
    ShuffleAll,
    Sort,
    MusicFolder,
}

const GROUP_CHOICES: [GroupChoice; 4] =
    [GroupChoice::PlayAll, GroupChoice::ShuffleAll, GroupChoice::Sort, GroupChoice::MusicFolder];

fn song_choices(target: &SongTarget) -> Vec<SongChoice> {
    let mut list = vec![SongChoice::Favorite, SongChoice::AddToPlaylist];
    if let Some(id) = target.playlist_id.as_deref() {
        if id != FAVORITES_ID {
            list.push(SongChoice::RemoveFromPlaylist);
        }
        list.push(SongChoice::MoveUp);
        list.push(SongChoice::MoveDown);
        if target.playlist_missing > 0 {
            list.push(SongChoice::RemoveMissing);
        }
    }
    list.push(SongChoice::PlayAll);
    list.push(SongChoice::ShuffleAll);
    list.push(SongChoice::Sort);
    if !target.is_missing {
        list.push(SongChoice::ShowInFiles);
    }
    if target.playlist_id.is_none() {
        list.push(SongChoice::MusicFolder);
    }
    list
}

fn playlist_choices(target: &PlaylistTarget) -> Vec<PlaylistChoice> {
    let mut list = vec![PlaylistChoice::PlayAll, PlaylistChoice::ShuffleAll];
    if target.missing > 0 {
        list.push(PlaylistChoice::RemoveMissing);
    }
    if !target.is_system {
        list.push(PlaylistChoice::Rename);
        list.push(PlaylistChoice::Delete);
    }
    list.push(PlaylistChoice::NewPlaylist);
    list
}

fn plain_cell(label: String, value: String, is_enabled: bool, opens_more: bool) -> Cell {
    Cell { label, value, is_enabled, is_current: false, opens_more, switch: None }
}

impl State {
    pub(in crate::nav::music) fn open_song_options(&mut self, target: SongTarget) {
        self.list_page = ListPage::SongOptions { target, cursor: 0 };
    }

    /// Refreshes open Playlist or Song Options after missing check ends.
    pub(super) fn refresh_options_missing(&mut self, playlist_id: &str) {
        let missing = self.playlist_missing_count(playlist_id);
        let song_missing = match &self.list_page {
            ListPage::SongOptions { target, .. } if target.playlist_id.as_deref() == Some(playlist_id) => {
                Some(self.is_playlist_track_missing(playlist_id, &target.path))
            }
            _ => None,
        };
        match &mut self.list_page {
            ListPage::PlaylistOptions { target, cursor } if target.id == playlist_id => {
                let kept = playlist_choices(target).get(*cursor).copied();
                target.missing = missing;
                let next = playlist_choices(target);
                *cursor = kept
                    .and_then(|choice| next.iter().position(|item| *item == choice))
                    .unwrap_or_else(|| (*cursor).min(next.len().saturating_sub(1)));
            }
            ListPage::SongOptions { target, cursor } if target.playlist_id.as_deref() == Some(playlist_id) => {
                let kept = song_choices(target).get(*cursor).copied();
                target.playlist_missing = missing;
                if let Some(is_missing) = song_missing {
                    target.is_missing = is_missing;
                }
                let next = song_choices(target);
                *cursor = kept
                    .and_then(|choice| next.iter().position(|item| *item == choice))
                    .unwrap_or_else(|| (*cursor).min(next.len().saturating_sub(1)));
            }
            _ => {}
        }
    }

    fn song_context_summary(&self) -> (String, bool) {
        if self.music_view == MusicView::Folders {
            let (total, any_pending, any_capped) = self.listing.as_deref().map_or((0, false, false), |listing| {
                (listing.song_count(), listing.has_pending_folders(), listing.has_capped_folders())
            });
            return (summary_songs_text(total, any_pending, any_capped), total > 0 || any_pending);
        }
        let count = self.view_rows.iter().filter(|row| matches!(row, ViewRow::Song { is_missing: false, .. })).count();
        (songs_count(count), count > 0)
    }

    /// Current index and track count for `path` inside playlist `id`.
    fn live_playlist_position(&self, id: &str, path: &str) -> Option<(usize, usize)> {
        let list = self.playlists.playlist(id)?;
        let idx = list.tracks.iter().position(|entry| paths::is_same(entry, path))?;
        Some((idx, list.tracks.len()))
    }

    pub(in crate::nav::music) fn song_options_bottom(&self, target: &SongTarget, cursor: usize) -> Bottom {
        let choices = song_choices(target);
        let is_fav = self.playlists.is_favorite(&target.path);
        let in_lists = self.playlists.user_playlists_holding(&target.path);
        let (count_text, has_songs) = self.song_context_summary();
        let live_pos = target.playlist_id.as_deref().and_then(|id| self.live_playlist_position(id, &target.path));
        let can_reorder = live_pos.is_some() && self.order.is_default() && !self.is_searching();
        let (index, len) = live_pos.unwrap_or((0, 0));
        let cell = |choice: &SongChoice| match choice {
            SongChoice::Favorite => {
                let label = if is_fav { Label::ActionRemoveFavorite } else { Label::ActionAddFavorite };
                plain_cell(language::string(label), String::new(), true, false)
            }
            SongChoice::AddToPlaylist => {
                let value = if in_lists > 0 { language::count(in_lists as u64) } else { String::new() };
                plain_cell(language::string(Label::ActionAddToPlaylist), value, true, true)
            }
            SongChoice::RemoveFromPlaylist => {
                plain_cell(language::string(Label::ActionRemoveFromPlaylist), String::new(), live_pos.is_some(), false)
            }
            SongChoice::MoveUp => {
                plain_cell(language::string(Label::ActionMoveUp), String::new(), can_reorder && index > 0, false)
            }
            SongChoice::MoveDown => plain_cell(
                language::string(Label::ActionMoveDown),
                String::new(),
                can_reorder && index + 1 < len,
                false,
            ),
            SongChoice::RemoveMissing => plain_cell(
                language::string(Label::ActionRemoveMissing),
                language::count(target.playlist_missing as u64),
                target.playlist_missing > 0,
                false,
            ),
            SongChoice::PlayAll => {
                plain_cell(language::string(Label::ActionPlayAll), count_text.clone(), has_songs, false)
            }
            SongChoice::ShuffleAll => {
                plain_cell(language::string(Label::ActionShuffleAll), count_text.clone(), has_songs, false)
            }
            SongChoice::Sort => plain_cell(language::string(Label::ActionSort), self.order.short_label(), true, true),
            SongChoice::ShowInFiles => {
                plain_cell(language::string(Label::ActionShowInFiles), String::new(), true, false)
            }
            SongChoice::MusicFolder => {
                plain_cell(language::string(Label::SettingMusicFolder), self.root.clone(), true, true)
            }
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadOptions),
            note: target.title.clone(),
            columns: 1,
            cells: choices.iter().map(cell).collect(),
            cursor,
        })
    }

    pub(in crate::nav::music) fn song_options_input(
        &mut self,
        frame: &Frame,
        keys: &Keys,
        target: SongTarget,
        cursor: usize,
    ) -> Effect {
        if keys.is_pressed(Key::B) {
            self.list_page = ListPage::Browse;
            return Effect::None;
        }
        let live_pos = target.playlist_id.as_deref().and_then(|id| self.live_playlist_position(id, &target.path));
        if target.playlist_id.is_some() && live_pos.is_none() {
            self.list_page = ListPage::Browse;
            return Effect::None;
        }
        let choices = song_choices(&target);
        let cursor = actions::step(cursor, choices.len(), 1, keys.up_down, 0);
        let (_, has_songs) = self.song_context_summary();
        let can_reorder = live_pos.is_some() && self.order.is_default() && !self.is_searching();
        let (index, len) = live_pos.unwrap_or((0, 0));
        let is_enabled = |i: &usize| match choices.get(*i) {
            Some(SongChoice::RemoveFromPlaylist) => live_pos.is_some(),
            Some(SongChoice::MoveUp) => can_reorder && index > 0,
            Some(SongChoice::MoveDown) => can_reorder && index + 1 < len,
            Some(SongChoice::PlayAll | SongChoice::ShuffleAll) => has_songs,
            Some(_) => true,
            None => false,
        };
        let chosen = keys.row.filter(is_enabled).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_enabled));
        let Some(at) = chosen else {
            self.list_page = ListPage::SongOptions { target, cursor };
            return Effect::None;
        };
        match choices[at] {
            SongChoice::Favorite => {
                self.toggle_favorite_now(frame.app, &target.path);
                self.list_page = ListPage::Browse;
            }
            SongChoice::AddToPlaylist => {
                self.list_page = ListPage::PlaylistPicker(Picker::new(target.path, target.title, false));
            }
            SongChoice::RemoveFromPlaylist => {
                if let Some(id) = &target.playlist_id {
                    match self.playlists.remove_track(id, &target.path) {
                        Ok(true) => {
                            self.flush_playlists_soon(frame.app);
                            self.resort_library_keeping_cursor();
                        }
                        Ok(false) => {}
                        Err(error) => toast_playlist_error(frame.app, Toast::NotChanged, error),
                    }
                }
                self.list_page = ListPage::Browse;
            }
            SongChoice::MoveUp | SongChoice::MoveDown => {
                let is_up = choices[at] == SongChoice::MoveUp;
                let Some((id, (from, len))) = target.playlist_id.as_deref().zip(live_pos) else {
                    self.list_page = ListPage::Browse;
                    return Effect::None;
                };
                let to = if is_up { from.checked_sub(1) } else { (from + 1 < len).then_some(from + 1) };
                if let Some(to) = to
                    && self.playlists.move_track(id, from, to).unwrap_or(false)
                {
                    self.flush_playlists_soon(frame.app);
                    self.rebuild_library_view();
                    self.cursor.follow(to, self.view_rows.len(), FILE_LIST_ROWS);
                }
                self.list_page = ListPage::SongOptions { target, cursor: at };
            }
            SongChoice::RemoveMissing => {
                if let Some(id) = &target.playlist_id {
                    self.remove_missing_from_playlist(frame.app, id);
                }
                self.list_page = ListPage::Browse;
            }
            SongChoice::PlayAll | SongChoice::ShuffleAll => {
                let shuffle = choices[at] == SongChoice::ShuffleAll;
                self.list_page = ListPage::Browse;
                if self.music_view == MusicView::Folders {
                    self.start_collect(frame.app, self.folder.clone(), shuffle, frame.now);
                } else {
                    let tracks = self.view_tracks();
                    let source = self.location.resume_source();
                    self.launch_tracks(frame.app, tracks, Launch::all(shuffle, source), frame.now);
                }
            }
            SongChoice::Sort => {
                self.list_page = ListPage::Sort { cursor: self.order.sort.index(), from_options: false };
            }
            SongChoice::ShowInFiles => {
                self.list_page = ListPage::Browse;
                return Effect::ShowFile(target.path);
            }
            SongChoice::MusicFolder => self.choose_folder(frame),
        }
        Effect::None
    }

    pub(in crate::nav::music) fn group_options_bottom(&self, target: &GroupTarget, cursor: usize) -> Bottom {
        let count_text = songs_count(target.count);
        let has_songs = target.count > 0;
        let cell = |choice: &GroupChoice| match choice {
            GroupChoice::PlayAll => {
                plain_cell(language::string(Label::ActionPlayAll), count_text.clone(), has_songs, false)
            }
            GroupChoice::ShuffleAll => {
                plain_cell(language::string(Label::ActionShuffleAll), count_text.clone(), has_songs, false)
            }
            GroupChoice::Sort => plain_cell(language::string(Label::ActionSort), self.order.short_label(), true, true),
            GroupChoice::MusicFolder => {
                plain_cell(language::string(Label::SettingMusicFolder), self.root.clone(), true, true)
            }
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadOptions),
            note: target.title.clone(),
            columns: 1,
            cells: GROUP_CHOICES.iter().map(cell).collect(),
            cursor,
        })
    }

    pub(in crate::nav::music) fn group_options_input(
        &mut self,
        frame: &Frame,
        keys: &Keys,
        target: GroupTarget,
        cursor: usize,
    ) -> Effect {
        if keys.is_pressed(Key::B) {
            self.list_page = ListPage::Browse;
            return Effect::None;
        }
        let cursor = actions::step(cursor, GROUP_CHOICES.len(), 1, keys.up_down, 0);
        let has_songs = target.count > 0;
        let is_enabled = |i: &usize| match GROUP_CHOICES.get(*i) {
            Some(GroupChoice::PlayAll | GroupChoice::ShuffleAll) => has_songs,
            Some(GroupChoice::Sort | GroupChoice::MusicFolder) => true,
            None => false,
        };
        let chosen = keys.row.filter(is_enabled).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_enabled));
        let Some(at) = chosen else {
            self.list_page = ListPage::GroupOptions { target, cursor };
            return Effect::None;
        };
        match GROUP_CHOICES[at] {
            GroupChoice::PlayAll | GroupChoice::ShuffleAll => {
                let shuffle = GROUP_CHOICES[at] == GroupChoice::ShuffleAll;
                let tracks = self.tracks_for_group(&target.kind);
                let source = target.kind.resume_source();
                self.list_page = ListPage::Browse;
                self.launch_tracks(frame.app, tracks, Launch::all(shuffle, source), frame.now);
            }
            GroupChoice::Sort => {
                self.list_page = ListPage::Sort { cursor: self.order.sort.index(), from_options: false };
            }
            GroupChoice::MusicFolder => self.choose_folder(frame),
        }
        Effect::None
    }

    pub(in crate::nav::music) fn playlist_options_bottom(target: &PlaylistTarget, cursor: usize) -> Bottom {
        let choices = playlist_choices(target);
        let playable = target.songs.saturating_sub(target.missing);
        let count_text = songs_count(playable);
        let has_songs = playable > 0;
        let cell = |choice: &PlaylistChoice| match choice {
            PlaylistChoice::PlayAll => {
                plain_cell(language::string(Label::ActionPlayAll), count_text.clone(), has_songs, false)
            }
            PlaylistChoice::ShuffleAll => {
                plain_cell(language::string(Label::ActionShuffleAll), count_text.clone(), has_songs, false)
            }
            PlaylistChoice::RemoveMissing => plain_cell(
                language::string(Label::ActionRemoveMissing),
                language::count(target.missing as u64),
                target.missing > 0,
                false,
            ),
            PlaylistChoice::Rename => plain_cell(language::string(Label::ActionRename), String::new(), true, false),
            PlaylistChoice::Delete => plain_cell(language::string(Label::ActionDelete), String::new(), true, false),
            PlaylistChoice::NewPlaylist => {
                plain_cell(language::string(Label::ActionNewPlaylist), String::new(), true, false)
            }
        };
        Bottom::Grid(Grid {
            title: language::string(Label::HeadOptions),
            note: playlist_label(&target.name, target.is_system),
            columns: 1,
            cells: choices.iter().map(cell).collect(),
            cursor,
        })
    }

    pub(in crate::nav::music) fn playlist_options_input(
        &mut self,
        frame: &Frame,
        keys: &Keys,
        target: PlaylistTarget,
        cursor: usize,
    ) -> Effect {
        if keys.is_pressed(Key::B) {
            self.list_page = ListPage::Browse;
            return Effect::None;
        }
        let choices = playlist_choices(&target);
        let cursor = actions::step(cursor, choices.len(), 1, keys.up_down, 0);
        let has_songs = target.songs > target.missing;
        let is_enabled = |i: &usize| match choices.get(*i) {
            Some(PlaylistChoice::PlayAll | PlaylistChoice::ShuffleAll) => has_songs,
            Some(PlaylistChoice::RemoveMissing) => target.missing > 0,
            Some(_) => true,
            None => false,
        };
        let chosen = keys.row.filter(is_enabled).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_enabled));
        let Some(at) = chosen else {
            self.list_page = ListPage::PlaylistOptions { target, cursor };
            return Effect::None;
        };
        self.list_page = ListPage::Browse;
        match choices[at] {
            PlaylistChoice::PlayAll | PlaylistChoice::ShuffleAll => {
                let shuffle = choices[at] == PlaylistChoice::ShuffleAll;
                let tracks: Vec<Track> = self.playlists.playlist(&target.id).map_or_default(|list| {
                    list.tracks
                        .iter()
                        .filter(|path| !self.is_playlist_track_missing(&target.id, path))
                        .map(|path| hydrate_track(path, &self.songs))
                        .collect()
                });
                self.launch_tracks(
                    frame.app,
                    tracks,
                    Launch::all(shuffle, ResumeSource::Playlist(target.id)),
                    frame.now,
                );
                Effect::None
            }
            PlaylistChoice::RemoveMissing => {
                self.remove_missing_from_playlist(frame.app, &target.id);
                Effect::None
            }
            PlaylistChoice::Rename => self.ask_rename_playlist(target.id, &target.name),
            PlaylistChoice::Delete => {
                Effect::Ask(Ask::DeletePlaylist { id: target.id, name: target.name, songs: target.songs })
            }
            PlaylistChoice::NewPlaylist => self.ask_new_playlist(None, false),
        }
    }
}
