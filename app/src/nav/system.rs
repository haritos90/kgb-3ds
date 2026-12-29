//! The System tab: live readings and a menu.

mod clocks;
mod debug;
mod draft;
mod emu_prefs;
mod folder;
mod games;
mod limits;
mod log;
mod log_reader;
mod menu;
mod pending;
pub(super) mod pick;
mod settings;
mod sweep;
pub(super) mod test_crash;
mod updates;

use server::config::{Settings, Theme};
use server::time::Formats;
use ui::model::{Bottom, Draft, Key, Place, Top, Touch};
use ui::pace::Stamp;
use ui::screens::MENU_WINDOW;

use self::menu::items;
#[cfg(test)]
pub(crate) use self::settings::{SETTINGS_HEADINGS as TEST_SETTINGS_HEADINGS, SETTINGS_ROWS};
use self::settings::{SETTINGS_HEADINGS, ShrinkCheck};
use super::{Ask, Control, Effect, Frame, Keys, Lane, diag, files};
use crate::app::App;
use crate::meter::Meter;
use crate::platform::{PadReading, UpdateStage};

pub use self::emu_prefs::{EmuPrefs, WorkGuard};
pub(super) use self::sweep::Sweep;
pub use self::updates::{CoreSourceConfig, CoreUpdates};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Menu,
    Updates,
    Settings,
    Games,
    Log,
    Debug,
    Diag,
    Clocks,
    Tickets,
    Mods,
    Limits,
}

pub struct State {
    page: Page,
    menu: Place,
    setting: Place,
    /// A setting's values, while open.
    pick: Option<Place>,
    /// The screenshot folder's chooser, while open.
    chooser: Option<Box<files::State>>,
    /// Checks undo overflow off-thread before the snapshot fills.
    shrink_lane: Lane<ShrinkCheck>,
    /// Counts Settings exits and edits to drop stale shrink checks.
    shrink_turn: u32,
    edited: Draft<Settings>,
    games: games::Games,
    defaults: Formats,
    /// The log's scroll in pixels; none follows the newest.
    log_offset: Option<i32>,
    log_file: Option<String>,
    /// The log being saved off the screen thread.
    log_saving: Lane<Option<String>>,
    /// The log in the reader, while open.
    log_reader: Option<log_reader::LogReader>,
    debug: Place,
    /// A pacing value's list, while open.
    debug_pick: Option<Place>,
    diag: diag::Diag,
    clocks: clocks::Clocks,
    /// Titles the title manager holds half installed.
    pending: pending::Pending,
    tickets: sweep::Tickets,
    mods: sweep::Mods,
    limits: limits::Limits,
    updates: updates::Updates,
}

impl State {
    pub fn new(defaults: Formats) -> Box<State> {
        Box::new(State {
            page: Page::Menu,
            menu: Place::default(),
            setting: Place::headed(&SETTINGS_HEADINGS),
            pick: None,
            chooser: None,
            shrink_lane: Lane::default(),
            shrink_turn: 0,
            edited: Draft::default(),
            games: games::Games::default(),
            defaults,
            log_offset: None,
            log_file: None,
            log_saving: Lane::default(),
            log_reader: None,
            debug: Place::headed(&debug::HEADINGS),
            debug_pick: None,
            diag: diag::Diag::default(),
            clocks: clocks::Clocks::new(),
            pending: pending::Pending::default(),
            tickets: sweep::Tickets::default(),
            mods: sweep::Mods::default(),
            limits: limits::Limits::default(),
            updates: updates::Updates::default(),
        })
    }

    pub fn is_at_menu(&self) -> bool {
        self.page == Page::Menu
    }

    /// Hands over unapplied settings; the page stays, its lists close.
    #[optimize(size)]
    pub fn leave(&mut self, app: &App) -> Option<Settings> {
        let edited = if matches!(self.page, Page::Settings | Page::Games) { self.take_edited(app) } else { None };
        self.pick = None;
        self.games.close_pick();
        self.cancel_shrink();
        self.updates.close_pick();
        self.limits.leave();
        self.chooser = None;
        self.debug_pick = None;
        // The log comes back at the line the reader showed.
        self.close_reader(app);
        if self.page == Page::Clocks {
            self.clocks.open();
        }
        // Leaving the tab ends the button test.
        if self.is_testing() {
            self.diag.stop();
            self.page = Page::Debug;
        }
        edited
    }

    /// Back to the menu, as the tab chosen again.
    pub fn go_to_menu(&mut self) {
        self.cancel_shrink();
        self.limits.leave();
        self.page = Page::Menu;
    }

    /// Invalidates any in-flight undo-shrink check.
    pub(super) fn cancel_shrink(&mut self) {
        self.shrink_turn = self.shrink_turn.wrapping_add(1);
        self.shrink_lane.take();
    }

    /// The settings of now with the page's edits; none unedited.
    #[optimize(size)]
    pub fn take_edited(&mut self, app: &App) -> Option<Settings> {
        self.games.apply_edited(app);
        let edit = self.edited.take()?;
        Some(draft::applied(&edit, &app.wanted(&app.state.settings())))
    }

    /// The theme being edited, shown before it is applied.
    pub fn edited_theme(&self) -> Option<Theme> {
        self.edited.edited().map(|settings| settings.theme)
    }

    /// The settings being edited, shown before they are applied.
    pub fn edited_settings(&self) -> Option<&Settings> {
        self.edited.edited()
    }

    /// Whether the open page reads the shared meter.
    pub fn needs_meter(&self) -> bool {
        match self.page {
            Page::Menu => true,
            Page::Diag => self.diag.is_monitoring(),
            Page::Updates
            | Page::Settings
            | Page::Games
            | Page::Log
            | Page::Debug
            | Page::Clocks
            | Page::Tickets
            | Page::Mods
            | Page::Limits => false,
        }
    }

    /// Whether the button test has the controls.
    pub fn is_testing(&self) -> bool {
        self.page == Page::Diag && self.diag.is_testing()
    }

    /// Whether Diagnostics shows this console's identifiers.
    pub fn shows_ids(&self) -> bool {
        self.diag.shows_ids()
    }

    /// Harvests finished HOME offload; true if titles changed.
    pub fn finish_offload(&mut self, app: &App) -> bool {
        self.limits.finish_offload(app)
    }

    /// Whether the open page reads the console all the time.
    pub fn is_moving(&self, app: &App) -> bool {
        matches!(self.page, Page::Debug | Page::Diag | Page::Clocks)
            || (self.page == Page::Log && !self.log_saving.is_free())
            || (self.page == Page::Limits && (self.limits.is_busy() || self.limits.is_behind(app, true)))
            || (matches!(self.page, Page::Menu | Page::Tickets | Page::Mods) && self.limits.is_behind(app, false))
            || self.is_choosing_moving()
    }

    /// What the open page shows beyond every tab.
    pub fn stamp(&self, app: &App, shown: Stamp, updates: crate::nav::store::HomebrewUpdates) -> Stamp {
        match self.page {
            // Uptime to the second, devices and update state.
            Page::Menu => shown
                .with(app.state.uptime().as_secs())
                .with(app.state.device_count() as u64)
                .with(u64::from(app.homebrew.stamp()))
                .with(u64::from(app.plat.titles_stamp())),
            Page::Limits => self.limits.stamp(shown.with(u64::from(app.plat.titles_stamp()))),
            Page::Settings | Page::Games => {
                shown.with(u64::from(app.plat.titles_stamp())).with(u64::from(app.emu_prefs.stamp()))
            }
            Page::Updates => shown
                .with(u64::from(app.homebrew.stamp()))
                .with(u64::from(app.core_updates.stamp()))
                .with(u64::from(app.plat.titles_stamp()))
                .with_hashed(&updates),
            Page::Log | Page::Debug | Page::Diag | Page::Clocks | Page::Tickets | Page::Mods => shown,
        }
    }

    /// Feeds the button test, which an update also ends.
    pub fn test(&mut self, app: &App, sample: &PadReading, touch: Option<Touch>) {
        if app.plat.update_stage() != UpdateStage::Idle {
            self.diag.stop();
        }
        if !self.diag.is_testing() || !self.diag.sample(sample, touch) {
            self.page = Page::Debug;
        }
    }

    /// Whether the Updates page is open.
    pub fn is_updates(&self) -> bool {
        self.page == Page::Updates
    }

    /// Hands the input to the page on screen.
    #[optimize(size)]
    pub fn input(&mut self, frame: &Frame, keys: &Keys, updates: crate::nav::store::HomebrewUpdates) -> Effect {
        match self.page {
            Page::Menu => self.menu_input(frame, keys),
            Page::Updates => match self.updates.input(frame, keys, self.defaults, updates) {
                updates::Outcome::Stay => Effect::None,
                updates::Outcome::Close => {
                    self.page = Page::Menu;
                    Effect::None
                }
                updates::Outcome::Effect(effect) => effect,
            },
            Page::Settings => self.settings_input(frame, keys),
            Page::Games => {
                if !self.games.input(frame, keys) {
                    self.page = Page::Settings;
                }
                Effect::None
            }
            Page::Log => self.log_input(frame, keys),
            Page::Debug => self.debug_input(frame, keys),
            Page::Diag => {
                if !self.diag.input(keys) {
                    self.page = Page::Debug;
                }
                Effect::None
            }
            Page::Clocks => {
                if !self.clocks.input(frame, keys) {
                    self.page = Page::Debug;
                }
                Effect::None
            }
            Page::Tickets | Page::Mods if keys.is_pressed(Key::B) => {
                self.page = Page::Menu;
                Effect::None
            }
            Page::Tickets => self.tickets.input(frame.app, keys),
            Page::Mods => self.mods.input(frame, keys),
            Page::Limits => {
                if !self.limits.input(frame, keys) {
                    self.page = Page::Menu;
                }
                Effect::None
            }
        }
    }

    /// Keeps the page's cursor on screen; may raise a prompt.
    #[optimize(size)]
    pub fn prepare(&mut self, frame: &Frame) -> Option<Ask> {
        self.pending.prepare(frame.app);
        self.tickets.prepare(frame.app, self.page == Page::Tickets);
        self.mods.prepare(frame.app, self.page == Page::Mods);
        if matches!(self.page, Page::Menu | Page::Tickets | Page::Mods | Page::Limits) || self.limits.is_busy() {
            self.limits.prepare(frame.app, self.page == Page::Limits);
        }
        match self.page {
            Page::Menu => self.menu.fit(items(frame).len(), MENU_WINDOW),
            Page::Updates => self.updates.prepare(frame.app),
            Page::Settings => {
                self.games.prepare(frame.app);
                return self.take_shrink(frame).or_else(|| self.chooser_prepare(frame));
            }
            Page::Games => self.games.prepare(frame.app),
            Page::Log | Page::Debug | Page::Tickets | Page::Mods | Page::Limits => {}
            Page::Diag => self.diag.prepare(frame),
            Page::Clocks => self.clocks.prepare(frame),
        }
        None
    }

    #[optimize(size)]
    pub fn controls(&self, frame: &Frame, updates: crate::nav::store::HomebrewUpdates) -> Vec<Control> {
        match self.page {
            Page::Menu => self.menu_controls(frame),
            Page::Updates => self.updates.controls(frame, updates),
            Page::Settings => self.setting_controls(frame),
            Page::Games => self.games.controls(frame),
            Page::Log => log::CONTROLS.to_vec(),
            Page::Debug => self.debug_controls(),
            Page::Diag => self.diag.controls(),
            Page::Clocks => self.clocks.controls(),
            Page::Tickets => self.tickets.controls(),
            Page::Mods => self.mods.controls(),
            Page::Limits => self.limits.controls(),
        }
    }

    /// Whether the Updates page currently shows the outdated homebrew list.
    pub fn needs_homebrew_outdated(&self, app: &App, updates: crate::nav::store::HomebrewUpdates) -> bool {
        self.page == Page::Updates && self.updates.shows_homebrew_outdated(app, updates)
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn top(
        &self,
        frame: &Frame,
        meter: &Meter,
        updates: crate::nav::store::HomebrewUpdates,
        outdated_apps: &[crate::nav::store::OutdatedApp],
    ) -> Top {
        match self.page {
            Page::Menu | Page::Tickets | Page::Mods => self.menu_top(frame, meter),
            Page::Updates => self.updates.top(frame, self.defaults, updates, outdated_apps),
            Page::Settings => self.setting_top(frame),
            Page::Games => self.games.top(frame),
            Page::Log => self.log_top(frame),
            Page::Debug => debug::top(frame),
            Page::Diag => self.diag.top(frame, meter),
            Page::Clocks => self.clocks.top(frame),
            Page::Limits => self.limits.top(),
        }
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn bottom(&self, frame: &Frame, meter: &Meter, updates: crate::nav::store::HomebrewUpdates) -> Bottom {
        match self.page {
            Page::Menu => self.menu_bottom(frame),
            Page::Updates => self.updates.bottom(frame, self.defaults, updates),
            Page::Settings => self.setting_bottom(frame),
            Page::Games => self.games.bottom(frame),
            Page::Log => self.log_bottom(frame),
            Page::Debug => self.debug_bottom(frame),
            Page::Diag => self.diag.bottom(frame, meter),
            Page::Clocks => self.clocks.bottom(frame),
            Page::Tickets => self.tickets.bottom(),
            Page::Mods => self.mods.bottom(),
            Page::Limits => self.limits.bottom(),
        }
    }

    /// Counts the pending titles again, off the screen thread.
    pub fn refresh_pending(&mut self) {
        self.pending.refresh();
    }

    /// Removes the pending titles as a job.
    pub fn clear_pending(&mut self, app: &App) {
        self.pending.clear(app);
    }
}
