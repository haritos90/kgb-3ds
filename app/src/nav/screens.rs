//! The open tab's two screens, built from the navigator.

use std::sync::Arc;
use std::time::Instant;

use server::config::Settings;
use server::state::Kind as JobKind;
use server::time;
use ui::Label;
use ui::model::{Bottom, BottomScreen, CodeTimer, Flowing, Hint, Key, Prompt, QrCode, Tab, Top, TopScreen, WebAccess};

use super::confirm::Ask;
use super::control::{self, Control};
use super::unlock::Unlock;
use super::{Code, Flow, Frame, Keys, Nav, music, shot_keys, stale, titles, typing, when_done};
use crate::app::App;
use crate::language;
use crate::period::FRAME;
use crate::platform::UpdateStage;
use crate::update;

impl Nav {
    /// Updates live seek preview; true when it changed.
    pub fn set_seek_preview(&mut self, preview: Option<u16>) -> bool {
        self.music.set_seek_preview(preview.filter(|_| self.tab == Tab::Music && self.ask.is_none()))
    }

    /// Saves dirty music metadata before exit.
    pub fn keep_music_cache(&mut self, app: &App) {
        self.follow_browse_changes(app);
        self.music.keep_cache(app);
    }

    /// Writes the Play later changes that closing cut off.
    pub fn keep_marks(&mut self, app: &App) {
        self.store.keep_marks(app);
    }

    /// Applies finished jobs once to DirStatsCache, Music and Files.
    pub(super) fn follow_browse_changes(&mut self, app: &App) {
        let changes = self.browse_done.take(app);
        for done in &changes.jobs {
            if !changes.overflowed {
                stale::apply_dir_stats(&app.dirs, done, |path| {
                    self.music.is_known_folder(path) || self.files.is_known_folder(path)
                });
            }
            self.music.on_job_ended(app, done);
            if !changes.overflowed {
                self.files.on_job_ended(done);
            }
        }
        if changes.overflowed {
            app.dirs.mark_dirty_tree("/");
            self.music.on_browse_overflow(app);
            self.files.refresh();
        }
    }

    /// During an update only X acts: it asks to cancel.
    pub(super) fn update_input(&mut self, app: &mut App, keys: &Keys, stage: UpdateStage) -> Flow {
        let is_running = stage == UpdateStage::Updating;
        // The update has the screens; only its own prompt stays.
        if !is_running || !matches!(self.ask, Some(Ask::CancelUpdate)) {
            self.ask = None;
        }
        if is_running && self.ask.is_some() {
            return self.prompt_input(app, keys);
        }
        if is_running && keys.is_pressed(Key::X) {
            self.open(Ask::CancelUpdate);
        }
        Flow::Stay
    }

    /// An update that ended takes its question along.
    pub(super) fn forget_update_ask(&mut self) {
        if matches!(self.ask, Some(Ask::CancelUpdate)) {
            self.ask = None;
        }
    }

    /// Applies a finished off-thread launch or prompt outcome.
    pub(super) fn apply_launch(&mut self, app: &App, outcome: titles::LaunchOutcome) {
        let (ask, reloaded) = titles::finish_launch(app, outcome);
        if reloaded {
            self.files.reload();
        }
        if let Some(ask) = ask
            && self.ask.is_none()
        {
            self.open(ask);
        }
    }

    /// Harvests a finished background launch outcome.
    pub(super) fn take_launch(&mut self, app: &App) {
        if let Some(outcome) = self.launching.take() {
            self.apply_launch(app, outcome);
        }
    }

    /// Whether a full-screen picture or camera covers the bar.
    pub(super) fn hides_status_bar(&self) -> bool {
        if self.plan.counting().is_some() || self.notes.is_some() {
            return false;
        }
        if self.scan.is_open() {
            return true;
        }
        self.tab == Tab::Files && !self.setup.is_asking() && self.qr.is_none() && self.files.is_viewing_picture()
    }

    /// Whether status marks are active, visible and fit the bar.
    pub(super) fn shows_status_marks_with(
        &self,
        saved: &Settings,
        now: u64,
        fits: impl FnOnce(&ui::model::Status, ui::Language) -> bool,
    ) -> bool {
        let drawn = self.drawn(saved);
        if !drawn.has_status_marks || self.hides_status_bar() {
            return false;
        }
        let probe = self.status_model(saved, true, now, None, false, 0);
        fits(&probe, drawn.language)
    }

    /// Drops stale readings and refreshes the meter on relight.
    pub fn relit(&mut self, app: &App) {
        self.home.reset_motion();
        self.music.reset_marquee();
        self.meter.drop_stale(Instant::now());
        self.sample_meter(app, true);
    }

    /// Samples the shared meter once when any consumer needs it.
    pub(super) fn sample_meter(&mut self, app: &App, is_lit: bool) {
        self.sample_meter_with(app, is_lit, ui::screens::status_marks_fit);
    }

    /// Samples the shared meter using `fits` for bar fit.
    pub(super) fn sample_meter_with(
        &mut self,
        app: &App,
        is_lit: bool,
        fits: impl FnOnce(&ui::model::Status, ui::Language) -> bool,
    ) {
        if !is_lit && !app.state.is_watched() {
            return;
        }
        let saved = app.state.settings();
        let is_system = self.tab == Tab::System && self.system.needs_meter();
        if is_system || self.shows_status_marks_with(&saved, time::now(), fits) {
            self.meter.sample(app);
        }
    }

    /// The top status bar; marks follow unapplied Settings edits.
    pub(super) fn status_bar(&self, frame: &Frame) -> ui::model::Status {
        let has_marks = self.drawn(&frame.settings).has_status_marks;
        self.status_model(
            &frame.settings,
            has_marks,
            time::now(),
            frame.status.battery,
            frame.status.is_charging,
            frame.status.wifi,
        )
    }

    fn status_model(
        &self,
        settings: &Settings,
        has_marks: bool,
        now: u64,
        battery: Option<u8>,
        is_charging: bool,
        wifi: u8,
    ) -> ui::model::Status {
        ui::model::Status {
            version: server::VERSION.to_string(),
            date: if has_marks { String::new() } else { language::date(now, settings.date) },
            clock: language::clock(now, settings.time),
            battery,
            is_charging,
            wifi,
            is_debug: settings.is_debug,
            has_nand_access: settings.has_nand_access(),
            web: if settings.is_pin_enabled { WebAccess::Pin } else { WebAccess::Open },
            marks: has_marks.then(|| self.meter.status_marks()),
        }
    }

    /// Brings the open tab's lists and cursors up to date.
    pub(super) fn prepare(&mut self, frame: &Frame) {
        self.forget_update_ask();
        self.follow_browse_changes(frame.app);
        if self.system.take_log_saved() {
            self.files.reload();
        }
        if self.system.finish_offload(frame.app) {
            self.titles.reload();
        }
        self.take_launch(frame.app);
        self.titles.prepare_launch_as(frame.app);
        let patching_ask = self.titles.finish_game_patching(frame.app);
        match self.tab {
            Tab::Homebrew | Tab::Store => {
                self.store.enter_tab(self.tab);
                self.titles.prepare_homebrew(frame.app);
                self.titles.follow(frame.app);
                self.store.prepare(frame, &self.titles);
            }
            Tab::Home => {
                if let Some(ask) = self.home.prepare(frame)
                    && self.ask.is_none()
                {
                    self.open(ask);
                }
            }
            Tab::Titles => {
                self.titles.show_under_way(self.store.under_way(frame.app));
                if let Some(ask) = self.titles.prepare(frame)
                    && self.ask.is_none()
                {
                    self.open(ask);
                }
                self.check_ask(frame.app);
            }
            Tab::Files => {
                // Package facts name the installed titles.
                self.titles.follow(frame.app);
                if let Some(ask) = self.files.prepare(frame)
                    && self.ask.is_none()
                {
                    self.open(ask);
                }
                self.check_ask(frame.app);
            }
            Tab::Music => {
                if let Some(ask) = self.music.prepare(frame, self.titles.has_read())
                    && self.ask.is_none()
                {
                    self.open(ask);
                }
            }
            Tab::System => {
                if self.system.is_updates() {
                    self.store.sync_homebrew(&self.titles);
                }
                if let Some(ask) = self.system.prepare(frame)
                    && self.ask.is_none()
                {
                    self.open(ask);
                }
            }
        }
        if let Some(ask) = patching_ask
            && self.tab == Tab::Titles
            && self.ask.is_none()
            && !self.is_editing()
            && !self.is_in_reader()
            && self.qr.is_none()
        {
            self.open(ask);
        }
        // A finished last-links refresh updates an open chooser.
        if let Some(Ask::LinkFrom { last }) = &mut self.ask
            && frame.app.take_last_links(last)
        {
            self.ask_stamp = self.ask_stamp.wrapping_add(1);
        }
        self.follow_store_sheet(frame.app);
        // A refusal's prompt waits for the open one.
        if self.ask.is_none()
            && let Some(ask) = frame.app.refusals.take_blocked()
        {
            self.open(ask);
        }
        self.raise_release(frame.app);
    }

    /// What the open page offers: one list for both screens.
    #[inline(never)]
    pub(super) fn controls(&self, frame: &Frame) -> Vec<Control> {
        if self.typing.is_some() {
            return typing::controls();
        }
        match self.tab {
            Tab::Home => self.home.controls(frame, &self.plan),
            Tab::Titles => self.titles.controls(frame),
            Tab::Files => self.files.controls(frame),
            Tab::Music => self.music.controls(frame),
            Tab::Homebrew | Tab::Store => self.store.controls(frame),
            Tab::System => self.system.controls(frame, self.store.homebrew_updates(&self.titles)),
        }
    }

    #[optimize(speed)]
    pub(super) fn top(
        &self,
        frame: &Frame,
        bar: ui::model::Status,
        controls: &[Control],
        prompt: Option<&Prompt>,
    ) -> TopScreen {
        let mut body = match self.qr.as_ref().and_then(Code::seconds) {
            Some(seconds) => Top::Code(CodeTimer { seconds }),
            None => self.sheet_top().unwrap_or_else(|| self.tab_top(frame)),
        };
        if let Some(focus) = self.ask.as_ref().and_then(Ask::focus) {
            body.set_focus(focus);
        }
        let hints = if self.qr.is_some() {
            vec![Hint::fixed(&[Key::B], language::text(Label::ControlClose))]
        } else if matches!(self.ask, Some(Ask::Unlock(_))) {
            Unlock::hints()
        } else if let Some(prompt) = prompt {
            self.prompt_hints(prompt)
        } else {
            control::hints(controls)
        };
        let tabs = self.qr.is_none() && !self.system.is_testing() && !self.is_editing();
        TopScreen { status: bar, body, hints, has_tabs: tabs, screenshot: self.screenshot_keys(frame), held: None }
    }

    /// The open tab's top screen.
    #[optimize(speed)]
    fn tab_top(&self, frame: &Frame) -> Top {
        match self.tab {
            Tab::Home => self.plan.card().unwrap_or_else(|| self.home.top(frame)),
            Tab::Titles => self.titles.top(frame),
            Tab::Files => self.files.top(frame),
            Tab::Music => self.music.top(frame),
            Tab::Homebrew | Tab::Store => self.store.top(frame),
            Tab::System => {
                let updates = self.store.homebrew_updates(&self.titles);
                let outdated = if self.system.needs_homebrew_outdated(frame.app, updates) {
                    self.store.homebrew_outdated(&self.titles)
                } else {
                    Vec::new()
                };
                self.system.top(frame, &self.meter, updates, &outdated)
            }
        }
    }

    /// The keys that save a screenshot, except testing.
    pub(super) fn screenshot_keys(&self, frame: &Frame) -> Option<[Key; 2]> {
        let keys = frame.settings.screenshot_keys.on(frame.app.plat.is_new_3ds());
        (!self.system.is_testing()).then(|| shot_keys(keys))
    }

    #[optimize(speed)]
    pub(super) fn bottom(&self, frame: &Frame, prompt: Option<Arc<Prompt>>) -> BottomScreen {
        if let Some(code) = &self.qr {
            return BottomScreen {
                tab: self.tab,
                body: Bottom::Qr(QrCode { link: code.address().to_string() }),
                prompt: None,
                flow: None,
                held: None,
            };
        }
        if let Some(Ask::Unlock(unlock)) = &self.ask {
            return BottomScreen { tab: self.tab, body: unlock.bottom(), prompt: None, flow: None, held: None };
        }
        let body = match self.tab {
            _ if let Some(typing) = &self.typing => Bottom::Keyboard(typing.board.clone()),
            Tab::Home => self.home.bottom(frame, &self.plan),
            Tab::Titles => self.titles.bottom(frame),
            Tab::Files => self.files.bottom(frame),
            Tab::Music => self.music.bottom(frame),
            Tab::Homebrew | Tab::Store => self.store.bottom(frame),
            Tab::System => self.system.bottom(frame, &self.meter, self.store.homebrew_updates(&self.titles)),
        };
        BottomScreen { tab: self.tab, body, prompt, flow: self.flow(frame), held: None }
    }

    /// Full-screen overlay taking over both screens, if active.
    #[inline(never)]
    pub(super) fn overlay_screens(
        &mut self,
        frame: &Frame,
        bar: &ui::model::Status,
    ) -> Option<(TopScreen, BottomScreen)> {
        if let Some(screens) = self.takeover_screens(frame, bar) {
            return Some(screens);
        }
        if let Some(reader) = &mut self.notes {
            return Some(reader.screens(bar.clone(), self.tab));
        }
        if let Some(screens) = self.scan_screens(frame, bar) {
            return Some(screens);
        }
        if self.setup.is_asking() {
            return self.setup.screens(frame, bar.clone(), self.screenshot_keys(frame));
        }
        None
    }

    /// Full-screen update or countdown takeover, if active.
    #[inline(never)]
    pub(super) fn takeover_screens(
        &mut self,
        frame: &Frame,
        bar: &ui::model::Status,
    ) -> Option<(TopScreen, BottomScreen)> {
        let updating = self
            .update
            .phase(frame.app, self.update_stage(frame.app))
            .map(|phase| update::screens(&phase, bar.clone(), self.tab));
        let counting = || self.plan.counting().and_then(|left| when_done::countdown(left, bar.clone(), self.tab));
        let (top, bottom) = updating.or_else(counting)?;
        let is_running = frame.app.plat.update_stage() == UpdateStage::Updating;
        let is_asked = is_running && matches!(self.ask, Some(Ask::CancelUpdate));
        let prompt = self.prompt(frame.app.state.is_writing()).filter(|_| is_asked);
        let hints = prompt.as_deref().map_or(top.hints, |prompt| control::prompt_hints(prompt, None));
        Some((TopScreen { hints, screenshot: self.screenshot_keys(frame), ..top }, BottomScreen { prompt, ..bottom }))
    }

    /// Active overflowing Music mini-player identity, if visible.
    pub(super) fn active_marquee_key(&self, app: &App) -> Option<music::MarqueeKey> {
        if app.state.screens() != Some(true)
            || self.tab != Tab::Music
            || self.ask.is_some()
            || self.typing.is_some()
            || self.qr.is_some()
            || self.notes.is_some()
            || self.scan.is_open()
            || self.setup.is_asking()
            || self.update_stage(app) != UpdateStage::Idle
            || self.plan.counting().is_some()
        {
            return None;
        }
        self.music.active_marquee_key(app)
    }

    /// Whether the visible Music mini-player title scrolls.
    pub(super) fn has_mini_marquee(&self, app: &App) -> bool {
        self.active_marquee_key(app).is_some()
    }

    /// What moves on the touch screen: arrows, note, marquee.
    fn flow(&self, frame: &Frame) -> Option<Flowing> {
        if frame.app.state.screens() != Some(true) {
            return None;
        }
        let has_jobs = frame.app.state.with_transfers(|jobs| jobs.iter().any(|job| job.job().kind != JobKind::Queued));
        let has_song = frame.app.music.view().keeps_awake();
        let marquee = self.music.marquee_steps(frame.now);
        let has_marquee = marquee.is_some();
        if !(has_jobs || has_song || has_marquee) {
            return None;
        }
        let steps = frame.now.saturating_duration_since(self.started).as_millis() / FRAME.as_millis();
        let steps = u32::try_from(steps).unwrap_or_default();
        let marquee_steps = marquee.unwrap_or(0);
        Some(Flowing { steps, has_jobs, has_song, has_marquee, marquee_steps })
    }
}
