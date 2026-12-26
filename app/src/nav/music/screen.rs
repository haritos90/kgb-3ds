//! Top-level Music tab screen dispatch: input, controls, top, and bottom.

use std::time::Instant;

use server::music::player::Status;
use ui::Label;
use ui::lang::capitalized;
use ui::model::controls::music;
use ui::model::{Acts, Bottom, FilePanel, Key, Line, MiniPlayer, MusicView, Notice, Tone, Top};

use super::list::length;
use super::notices::{actions, cancel, notice, work_notice};
use super::options::{ListPage, MODAL_CONTROLS};
use super::{CHOOSE, MarqueeKey, Page, State, TRY_AGAIN, playing};
use crate::app::App;
use crate::language;
use crate::nav::control::Control;
use crate::nav::{Effect, Frame, Keys};
use crate::period::FRAME;

impl State {
    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if self.chooser.is_some() {
            return self.chooser_input(frame, keys);
        }
        if frame.app.music.refusal().is_some() {
            if keys.is_pressed(Key::A) && frame.app.music.try_again(frame.app) {
                self.open_playing(frame.now);
            }
            return Effect::None;
        }
        self.follow_load(frame.app, true);
        // Keys pressed on rows from before the load choose nothing.
        if self.playlist_io.has_undrawn {
            return Effect::None;
        }
        if self.page == Page::Playing {
            return self.playing_input(frame, keys);
        }
        // While busy, B cancels and other keys wait.
        if self.collecting_info.is_some() {
            if keys.is_pressed(Key::B) {
                self.cancel_collect();
            }
            return Effect::None;
        }
        if self.resume.is_starting() {
            if keys.is_pressed(Key::B) {
                self.cancel_resume_start();
            }
            return Effect::None;
        }
        if self.opening.is_some() {
            if keys.is_pressed(Key::B) {
                self.opening = None;
                self.cancel_in_flight();
            }
            return Effect::None;
        }
        if self.music_view == MusicView::Folders && self.listing.is_none() {
            return Effect::None;
        }
        if self.music_view == MusicView::Folders && self.is_empty() {
            if keys.is_playing() || keys.is_pressed(music::NOW_PLAYING.key) {
                self.open_live_or_resume(frame);
            } else if let Some(view) = self.switched_view(keys) {
                self.switch_view(view, frame);
            } else if keys.is_pressed(Key::A) {
                self.choose_folder(frame);
            }
            return Effect::None;
        }
        let page = std::mem::take(&mut self.list_page);
        match page {
            ListPage::Browse if self.music_view == MusicView::Folders => self.list_input(frame, keys),
            ListPage::Browse => self.view_input(frame, keys),
            ListPage::Options { cursor } => self.list_options_input(frame, keys, cursor),
            ListPage::SongOptions { target, cursor } => self.song_options_input(frame, keys, target, cursor),
            ListPage::GroupOptions { target, cursor } => self.group_options_input(frame, keys, target, cursor),
            ListPage::PlaylistOptions { target, cursor } => self.playlist_options_input(frame, keys, target, cursor),
            ListPage::PlaylistPicker(picker) => {
                let (next, effect) = self.picker_input(frame, keys, picker);
                self.list_page = next.map_or(ListPage::Browse, ListPage::PlaylistPicker);
                effect
            }
            ListPage::Sort { cursor, from_options } => self.sort_input(keys, cursor, from_options),
        }
    }

    pub fn controls(&self, frame: &Frame) -> Vec<Control> {
        if let Some(chooser) = &self.chooser {
            return chooser.choose_controls();
        }
        if frame.app.music.refusal().is_some() {
            return TRY_AGAIN.to_vec();
        }
        match self.page {
            Page::Playing => self.playing_controls(frame),
            Page::List
                if self.slow_collecting().is_some()
                    || self.resume.slow().is_some()
                    || self.slow_opening().is_some() =>
            {
                vec![Control::named(&[Key::B], Label::ControlCancel)]
            }
            Page::List if self.music_view == MusicView::Folders && self.listing.is_none() => Vec::new(),
            Page::List if self.music_view == MusicView::Folders && self.is_empty() => self.empty_controls(frame),
            Page::List => match &self.list_page {
                ListPage::Browse if self.music_view == MusicView::Folders => self.list_controls(frame),
                ListPage::Browse => self.view_controls(frame),
                ListPage::Options { .. }
                | ListPage::SongOptions { .. }
                | ListPage::GroupOptions { .. }
                | ListPage::PlaylistOptions { .. }
                | ListPage::PlaylistPicker(_)
                | ListPage::Sort { .. } => MODAL_CONTROLS.to_vec(),
            },
        }
    }

    pub fn top(&self, frame: &Frame) -> Top {
        if let Some(chooser) = &self.chooser {
            return chooser.top(frame);
        }
        if let Some(refusal) = frame.app.music.refusal() {
            let lines = vec![
                Line::new(capitalized(&refusal.record(language::current())), Tone::Warn),
                Line::new(language::string(Label::NoticeNoSoundFix), Tone::Muted),
                Line::new(language::string(Label::NoticeNoSoundPath), Tone::Muted),
            ];
            return notice(Label::NoticeNoSound, lines, Label::ButtonTryAgain);
        }
        match self.page {
            Page::Playing => {
                let active = State::playing_path(frame);
                let cover = self.covers.current(active.as_deref());
                playing::top(frame, self.seek_preview, cover, self.playing_is_favorite(frame))
            }
            Page::List if let Some(info) = self.slow_collecting() => {
                Top::Notice(work_notice(&info.folder, Label::MusicCollecting, cancel()))
            }
            Page::List if let Some(info) = self.resume.slow() => {
                Top::Notice(work_notice(&info.folder, Label::MusicCollecting, cancel()))
            }
            Page::List if self.slow_opening().is_some() => {
                let folder = self.slow_opening().map_or(self.folder.as_str(), |opening| opening.folder.as_str());
                Top::Notice(work_notice(folder, Label::FilesReading, cancel()))
            }
            Page::List if self.music_view == MusicView::Folders && self.listing.is_none() => {
                Top::Notice(work_notice(&self.folder, Label::FilesReading, Vec::new()))
            }
            Page::List if self.music_view == MusicView::Folders && self.is_empty() => {
                let lines = vec![
                    Line::new(language::fill(Label::NoticeNoMusicWhere, &[&self.root]), Tone::Muted),
                    Line::new(language::string(Label::NoticeNoMusicFormats), Tone::Muted),
                ];
                notice(Label::NoticeNoMusic, lines, Label::ButtonChooseFolder)
            }
            Page::List if self.music_view == MusicView::Folders => Top::Files(self.list(frame)),
            Page::List => Top::Files(self.view_list(frame)),
        }
    }

    pub fn bottom(&self, frame: &Frame) -> Bottom {
        if let Some(chooser) = &self.chooser {
            return chooser.choose_bottom(frame);
        }
        if frame.app.music.refusal().is_some() {
            return actions(&[Label::ButtonTryAgain]);
        }
        match self.page {
            Page::Playing => self.playing_bottom(frame),
            Page::List
                if self.slow_collecting().is_some()
                    || self.resume.slow().is_some()
                    || self.slow_opening().is_some() =>
            {
                Bottom::Notice(Notice {
                    title: String::new(),
                    lines: Vec::new(),
                    progress: None,
                    actions: cancel(),
                    pressed: None,
                })
            }
            Page::List if self.music_view == MusicView::Folders && self.listing.is_none() => actions(&[]),
            Page::List if self.music_view == MusicView::Folders && self.is_empty() => self.empty_panel(frame),
            Page::List => match &self.list_page {
                ListPage::Browse if self.music_view == MusicView::Folders => self.panel(frame),
                ListPage::Browse => self.view_panel(frame),
                ListPage::Options { cursor } => self.list_options_bottom(*cursor),
                ListPage::SongOptions { target, cursor } => self.song_options_bottom(target, *cursor),
                ListPage::GroupOptions { target, cursor } => self.group_options_bottom(target, *cursor),
                ListPage::PlaylistOptions { target, cursor } => State::playlist_options_bottom(target, *cursor),
                ListPage::PlaylistPicker(picker) => self.picker_bottom(picker),
                ListPage::Sort { cursor, .. } => self.sort_bottom(*cursor),
            },
        }
    }

    /// Opens live playback, else starts any saved resume session.
    pub(super) fn open_live_or_resume(&mut self, frame: &Frame) {
        if frame.app.music.view().is_live() {
            self.page = Page::Playing;
            self.list_page = ListPage::Browse;
        } else if self.resume.saved().is_some() {
            self.start_resume(frame.app, frame.now);
        }
    }

    fn empty_controls(&self, frame: &Frame) -> Vec<Control> {
        let mut controls = CHOOSE.to_vec();
        if frame.app.music.view().is_live() {
            controls.push(Control::listed(&[music::NOW_PLAYING.key], Label::ControlPlaying));
        } else if self.resume.saved().is_some() {
            controls.push(Control::listed(&[music::NOW_PLAYING.key], Label::ActionResume));
        }
        controls
    }

    /// Structured mini-player data: live song, else saved resume.
    pub(super) fn mini_player_for(&self, app: &App) -> Option<MiniPlayer> {
        let view = app.music.view();
        if let Some(track) =
            view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now)).filter(|_| view.is_live())
        {
            let detail = if !track.detail.is_empty() {
                track.detail.clone()
            } else if let Some(total) = view.length.or(track.millis) {
                format!("{} / {}", length(view.elapsed), length(total))
            } else {
                length(view.elapsed)
            };
            return Some(MiniPlayer {
                title: track.title.clone(),
                detail,
                is_playing: view.status == Status::Playing,
                is_resume: false,
            });
        }
        self.resume.saved().map(|saved| {
            let time = length(saved.elapsed_ms);
            let detail = if saved.artist.is_empty() {
                time
            } else {
                language::current().join(Label::DetailPair, &[saved.artist.clone(), time])
            };
            MiniPlayer { title: saved.title.clone(), detail, is_playing: false, is_resume: true }
        })
    }

    /// Structured mini-player data for the current frame.
    pub(super) fn mini_player(&self, frame: &Frame) -> Option<MiniPlayer> {
        self.mini_player_for(frame.app)
    }

    /// Whether the mini-player plaque is currently shown on screen.
    fn shows_mini_player(&self, app: &App) -> bool {
        if self.chooser.is_some() || self.typing.is_some() || app.music.refusal().is_some() || self.page != Page::List {
            return false;
        }
        if self.slow_collecting().is_some() || self.resume.slow().is_some() || self.slow_opening().is_some() {
            return false;
        }
        if self.music_view == MusicView::Folders {
            self.listing.is_some() && (self.is_empty() || self.list_page == ListPage::Browse)
        } else {
            self.list_page == ListPage::Browse
        }
    }

    /// Shown overflowing plaque identity, if currently visible.
    pub fn active_marquee_key(&self, app: &App) -> Option<MarqueeKey> {
        if !self.shows_mini_player(app) {
            return None;
        }
        let view = app.music.view();
        if let Some(track) =
            view.tracks.as_ref().zip(view.now).and_then(|(tracks, now)| tracks.get(now)).filter(|_| view.is_live())
        {
            let mini =
                MiniPlayer { title: track.title.clone(), detail: String::new(), is_playing: false, is_resume: false };
            return ui::screens::mini_player_overflows(&mini, language::current()).then_some(MarqueeKey {
                path: track.path.clone(),
                title: track.title.clone(),
                is_resume: false,
            });
        }
        self.resume.saved().and_then(|saved| {
            let mini =
                MiniPlayer { title: saved.title.clone(), detail: String::new(), is_playing: false, is_resume: true };
            ui::screens::mini_player_overflows(&mini, language::current()).then_some(MarqueeKey {
                path: saved.track_path.clone(),
                title: saved.title.clone(),
                is_resume: true,
            })
        })
    }

    /// Keeps the current marquee origin, or starts fresh on change.
    pub fn sync_marquee(&mut self, key: Option<MarqueeKey>, now: Instant) {
        match key {
            Some(key) => {
                if !self.marquee.as_ref().is_some_and(|(shown, _)| *shown == key) {
                    self.marquee = Some((key, now));
                }
            }
            None => self.marquee = None,
        }
    }

    /// Resets the marquee origin back to zero.
    pub fn reset_marquee(&mut self) {
        self.marquee = None;
    }

    /// Frames elapsed since the active overflowing plaque appeared.
    pub fn marquee_steps(&self, now: Instant) -> Option<u32> {
        self.marquee.as_ref().map(|(_, since)| {
            let steps = now.saturating_duration_since(*since).as_millis() / FRAME.as_millis();
            u32::try_from(steps).unwrap_or_default()
        })
    }

    fn empty_panel(&self, frame: &Frame) -> Bottom {
        Bottom::FilePanel(FilePanel {
            item: None,
            can_go_up: false,
            primary: Some(language::string(Label::ButtonChooseFolder)),
            is_primary_on: true,
            status: String::new(),
            status_tone: Tone::Accent,
            mini_player: self.mini_player(frame),
            acts: Acts::SongsEmpty,
            clipboard: String::new(),
            is_searched: false,
            empty: ui::model::PanelEmpty::Folder,
        })
    }
}
