//! The playing page: the song on top, its controls below.

use std::sync::Arc;

use server::config::MAX_MUSIC_VOLUME;
use server::music::player::{Command, Status, View};
use server::music::queue::Repeat as Order;
use ui::Label;
use ui::model::controls::music;
use ui::model::{Bottom, Cell, Grid, Key, PlayerPanel, Playing, Queued, Repeat, Switch, Top};
use ui::picture::Picture;

use super::list::{format_line, length};
use super::playlists::Picker;
use super::{Page, State};
use crate::language;
use crate::nav::control::Control;
use crate::nav::{Effect, Frame, Keys};

/// Ten seconds back or ahead.
const SEEK_MILLIS: i64 = 10_000;
const PERMILLE: u64 = 1000;
/// Software volume step in Options on Left/Right.
const VOLUME_STEP: u8 = 5;

/// One cell of the Options.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Favorite,
    AddToPlaylist,
    LidKeys,
    Stop,
    ShowInFiles,
    Volume,
    ScreensOff,
}

const CHOICES: [Choice; 7] = [
    Choice::Favorite,
    Choice::AddToPlaylist,
    Choice::LidKeys,
    Choice::Stop,
    Choice::ShowInFiles,
    Choice::Volume,
    Choice::ScreensOff,
];
/// One choice a row, as a list of choices.
const COLUMNS: usize = 1;

const OPTIONS_CONTROLS: [Control; 2] =
    [Control::named(&[Key::A], Label::ControlChoose), Control::named(&[Key::B], Label::ControlBack)];

/// Played part of the song, 0 to 1000.
fn permille(view: &View) -> u32 {
    view.length.filter(|length| *length > 0).map_or(0, |length| (view.elapsed.min(length) * PERMILLE / length) as u32)
}

/// Shown `(permille, elapsed)` reflecting any active drag preview.
pub(super) fn shown_time(view: &View, preview: Option<u16>) -> (u32, String) {
    if let Some(at) = preview {
        let clamped = u32::from(at.min(PERMILLE as u16));
        let elapsed = view
            .length
            .map_or_else(|| length(view.elapsed), |total| length(total.saturating_mul(u64::from(clamped)) / PERMILLE));
        return (clamped, elapsed);
    }
    (permille(view), length(view.elapsed))
}

fn repeat(order: Order) -> Repeat {
    match order {
        Order::Off => Repeat::Off,
        Order::Folder => Repeat::Folder,
        Order::Song => Repeat::Song,
    }
}

/// The song on the top screen, with the next three.
pub(super) fn top(frame: &Frame, preview: Option<u16>, cover: Option<Arc<Picture>>, is_favorite: bool) -> Top {
    let view = frame.app.music.view();
    let tracks = view.tracks.clone().unwrap_or_default();
    let track = view.now.and_then(|now| tracks.get(now));
    let queued = |at: &Option<usize>| {
        let song = tracks.get((*at)?)?;
        Some(Queued { name: song.title.clone(), length: song.millis.map_or_default(length) })
    };
    let (shown_permille, elapsed) = shown_time(&view, preview);
    Top::Playing(Playing {
        title: track.map_or_default(|track| track.title.clone()),
        detail: track.map_or_default(|track| track.detail.clone()),
        is_paused: view.status != Status::Playing,
        elapsed,
        length: view.length.map_or_default(length),
        permille: shown_permille,
        format: view.format.as_ref().map_or_default(format_line),
        shuffle: view.shuffle,
        repeat: repeat(view.repeat),
        volume: view.volume,
        cover,
        is_favorite,
        next: view.next.iter().filter_map(queued).collect(),
    })
}

impl State {
    /// Whether the currently playing song is in Favorites.
    pub(super) fn playing_is_favorite(&self, frame: &Frame) -> bool {
        let view = frame.app.music.view();
        let track = view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now));
        track.is_some_and(|song| self.playlists.is_favorite(&song.path))
    }

    pub(super) fn playing_bottom(&self, frame: &Frame) -> Bottom {
        if let Some(picker) = &self.playing_picker {
            return self.picker_bottom(picker);
        }
        let view = frame.app.music.view();
        let is_on = frame.settings.music_lid_keys;
        if let Some(cursor) = self.options {
            let track = view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now));
            let is_fav = track.is_some_and(|song| self.playlists.is_favorite(&song.path));
            let in_lists = track.map_or(0, |song| self.playlists.user_playlists_holding(&song.path));
            return options(is_on, view.volume, (is_fav, in_lists), cursor);
        }
        let (place, count) = view.place;
        let position = if count == 0 {
            String::new()
        } else {
            language::fill(Label::PositionOf, &[&language::count(place as u64 + 1), &language::count(count as u64)])
        };
        let (_, elapsed) = shown_time(&view, self.seek_preview);
        Bottom::Player(PlayerPanel {
            position,
            permille: permille(&view),
            elapsed,
            length: view.length.map_or_default(length),
            seeking: self.seek_preview,
            is_paused: view.status != Status::Playing,
            shuffle: view.shuffle,
            repeat: repeat(view.repeat),
            volume: view.volume,
            lid_keys: is_on,
            can_step: count > 1,
        })
    }

    pub(super) fn playing_controls(&self, frame: &Frame) -> Vec<Control> {
        if self.playing_picker.is_some() || self.options.is_some() {
            return OPTIONS_CONTROLS.to_vec();
        }
        let play = if frame.app.music.view().status == Status::Playing { &music::PAUSE } else { &music::PLAY };
        vec![
            Control::bound(play),
            Control::named(&[Key::B], Label::ControlBack),
            Control::bound(&music::PREVIOUS),
            Control::bound(&music::NEXT),
            Control::bound(&music::BACK_10),
            Control::bound(&music::AHEAD_10),
            Control::bound(&music::SHUFFLE),
            Control::bound(&music::OPTIONS),
            Control::bound(&music::REPEAT),
        ]
    }

    /// The player's keys and touches, each one command.
    pub(super) fn playing_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if let Some(picker) = self.playing_picker.take() {
            let (next, effect) = self.picker_input(frame, keys, picker);
            self.playing_picker = next;
            return effect;
        }
        if let Some(cursor) = self.options {
            return self.options_input(frame, keys, cursor);
        }
        if keys.switch == Some(0) {
            flip_lid_keys(frame);
            return Effect::None;
        }
        if keys.is_pressed(Key::B) {
            (self.page, self.awaiting_play, self.seek_preview) = (Page::List, None, None);
            return Effect::None;
        }
        if keys.is_pressed(music::OPTIONS.key) {
            (self.options, self.seek_preview) = (Some(0), None);
            return Effect::None;
        }
        if let Some(level) = keys.volume {
            self.send_volume(frame, level);
            return Effect::None;
        }
        let command = if let Some(at) = keys.seek {
            self.seek_preview = None;
            Some(Command::SeekTo(at))
        } else if keys.is_pressed(Key::A) {
            Some(Command::Toggle)
        } else if keys.up_down_edge < 0 {
            Some(Command::Previous)
        } else if keys.up_down_edge > 0 {
            Some(Command::Next)
        } else if keys.side_repeat < 0 {
            Some(Command::SeekBy(-SEEK_MILLIS))
        } else if keys.side_repeat > 0 {
            Some(Command::SeekBy(SEEK_MILLIS))
        } else if keys.is_pressed(music::SHUFFLE.key) {
            Some(Command::Shuffle)
        } else if keys.is_pressed(music::REPEAT.key) {
            Some(Command::Repeat)
        } else {
            None
        };
        if let Some(command) = command {
            frame.app.music.send(frame.app, command);
        }
        Effect::None
    }

    /// A or a tap chooses; Left/Right steps Volume; switch flips.
    fn options_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize) -> Effect {
        if keys.is_pressed(Key::B) {
            self.options = None;
            return Effect::None;
        }
        let cursor = crate::nav::files::actions::step(cursor, CHOICES.len(), COLUMNS, keys.up_down, 0);
        if CHOICES[cursor] == Choice::Volume && keys.side_repeat != 0 {
            self.options = Some(cursor);
            let current = frame.app.music.view().volume;
            let next = if keys.side_repeat < 0 {
                current.saturating_sub(VOLUME_STEP)
            } else {
                current.saturating_add(VOLUME_STEP).min(MAX_MUSIC_VOLUME)
            };
            self.send_volume(frame, next);
            return Effect::None;
        }
        let chosen = keys.row.filter(|at| *at < CHOICES.len()).or(keys.is_pressed(Key::A).then_some(cursor));
        self.options = Some(chosen.unwrap_or(cursor));
        let Some(at) = chosen else { return Effect::None };
        match CHOICES[at] {
            Choice::Favorite => {
                let view = frame.app.music.view();
                let path = view
                    .tracks
                    .as_ref()
                    .zip(view.now)
                    .and_then(|(tracks, now)| tracks.get(now))
                    .map(|track| track.path.clone());
                if let Some(path) = path {
                    self.toggle_favorite_now(frame.app, &path);
                }
                Effect::None
            }
            Choice::AddToPlaylist => {
                let view = frame.app.music.view();
                let track = view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now));
                if let Some(song) = track {
                    self.playing_picker = Some(Picker::new(song.path.clone(), song.title.clone(), true));
                }
                Effect::None
            }
            Choice::LidKeys => {
                flip_lid_keys(frame);
                Effect::None
            }
            Choice::Stop => {
                frame.app.music.send(frame.app, Command::Stop);
                self.clear_resume(frame.app);
                (self.options, self.page, self.awaiting_play, self.seek_preview) = (None, Page::List, None, None);
                Effect::None
            }
            Choice::ShowInFiles => {
                self.options = None;
                let view = frame.app.music.view();
                let path = view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now));
                path.map_or(Effect::None, |track| Effect::ShowFile(track.path.clone()))
            }
            Choice::Volume => {
                let next = if frame.app.music.view().volume > 0 {
                    0
                } else {
                    self.unmuted_volume.clamp(VOLUME_STEP, MAX_MUSIC_VOLUME)
                };
                self.send_volume(frame, next);
                Effect::None
            }
            Choice::ScreensOff => {
                self.options = None;
                Effect::ScreensOff
            }
        }
    }

    fn send_volume(&mut self, frame: &Frame, level: u8) {
        let current = frame.app.music.view().volume;
        let clamped = level.min(MAX_MUSIC_VOLUME);
        if clamped == 0 {
            if current >= VOLUME_STEP {
                self.unmuted_volume = current;
            }
        } else if clamped >= VOLUME_STEP {
            self.unmuted_volume = clamped;
        }
        frame.app.music.send(frame.app, Command::Volume(clamped));
    }
}

/// Turns the lid keys over and saves the setting.
fn flip_lid_keys(frame: &Frame) {
    frame.app.update_settings(|settings| settings.music_lid_keys = !settings.music_lid_keys);
}

/// Such as "100%", or "muted" at zero.
fn volume_text(volume: u8) -> String {
    if volume == 0 {
        language::string(Label::MusicMuted)
    } else {
        language::fill(Label::PercentSmall, &[&volume.min(MAX_MUSIC_VOLUME).to_string()])
    }
}

/// Now Playing options grid.
fn options(is_on: bool, volume: u8, (is_fav, in_lists): (bool, usize), cursor: usize) -> Bottom {
    let cell = |choice: &Choice| {
        let (label, value, opens_more, switch) = match choice {
            Choice::Favorite => {
                let text = if is_fav { Label::ActionRemoveFavorite } else { Label::ActionAddFavorite };
                (text, String::new(), false, None)
            }
            Choice::AddToPlaylist => {
                let value = if in_lists > 0 { language::count(in_lists as u64) } else { String::new() };
                (Label::ActionAddToPlaylist, value, true, None)
            }
            Choice::LidKeys => {
                (Label::SettingMusicLidKeys, String::new(), false, Some(Switch { is_on, default: None }))
            }
            Choice::Stop => (Label::ActionStop, String::new(), false, None),
            Choice::ShowInFiles => (Label::ActionShowInFiles, String::new(), false, None),
            Choice::Volume => (Label::FactVolume, volume_text(volume), false, None),
            Choice::ScreensOff => (Label::ActionScreensOff, String::new(), false, None),
        };
        Cell { label: language::string(label), value, is_enabled: true, is_current: false, opens_more, switch }
    };
    Bottom::Grid(Grid {
        title: language::string(Label::HeadOptions),
        note: String::new(),
        columns: COLUMNS,
        cells: CHOICES.iter().map(cell).collect(),
        cursor,
    })
}
