//! Tabs, lists and prompts: input to actions, state to screens.

mod across;
mod asking;
mod beacon;
mod code;
mod confirm;
mod control;
mod ctx;
mod cursor;
mod diag;
mod fact_page;
mod files;
mod flow;
mod home;
mod jobs;
mod kept;
mod keys;
mod lane;
mod leaving;
mod link;
mod music;
mod nand;
mod notes;
mod pace;
mod page;
mod reader;
mod refusals;
mod release;
mod restart;
mod scan;
mod screens;
mod setup;
mod stale;
mod store;
mod system;
#[cfg(test)]
pub(crate) mod tests;
mod titles;
mod typing;
mod unlock;
mod when_done;
mod withheld;

use std::sync::Arc;
use std::time::Instant;

use server::config::{Settings, Theme};
use server::time::Formats;
use ui::model::controls::{self, EXIT};
use ui::model::{BottomScreen, Key, Prompt, Tab, TopScreen, Touch};
use ui::slide::Turn;

pub use self::beacon::Beacon;
use self::code::Code;
use self::confirm::Ask;
use self::control::Control;
pub use self::control::light;
pub use self::ctx::Frame;
use self::cursor::{RowCursor, cycle};
use self::flow::Effect;
pub use self::flow::{Flow, TextInput};
pub use self::keys::{Filtered, Keys, LoneKeys, shot_keys};
pub use self::lane::{Lane, SIGNALS, Signals, mark_finished};
pub use self::pace::retry_refused;
pub use self::refusals::Refusals;
pub(crate) use self::store::platforms as store_platforms;
#[cfg(test)]
pub(crate) use self::store::tests::RETRO_TURN_TEST;
pub use self::system::{CoreSourceConfig, CoreUpdates, EmuPrefs};
pub use self::titles::NotedJumps;
use self::when_done::Plan;
pub use self::withheld::{Judged, starred};
use crate::app::App;
use crate::meter::Meter;
use crate::platform::{PadReading, UpdateStage};
use crate::remote::Source;
use crate::update;
use crate::view::View;

/// Where `tab` sits in the row of tabs.
fn place(tab: Tab) -> usize {
    Tab::ALL.iter().position(|each| *each == tab).unwrap_or(0)
}

pub struct Nav {
    tab: Tab,
    /// The last change of tab, until the screens take it.
    turn: Option<Turn>,
    ask: Option<Ask>,
    /// The prompt's tick row the pad is on.
    ask_row: usize,
    /// Moves whenever `ask` may have changed.
    ask_stamp: u32,
    /// When the keys changed hands; choices wait a moment.
    ask_since: Instant,
    /// Presses begun before that are still to be dropped.
    is_ask_fresh: bool,
    /// The question came from a typed text, not yet used.
    is_ask_typed: bool,
    /// Each worker still queueing links holds a copy.
    linking: Arc<()>,
    /// What took the first tab's keys last.
    holder: asking::Holder,
    /// The prompt last shown, with what it was built from.
    shown_prompt: Option<(asking::Makings, Arc<Prompt>)>,
    qr: Option<Code>,
    /// The keyboard's text is a link to install.
    is_typing_link: bool,
    /// The keys and the one line they type, while open.
    typing: Option<Box<typing::Typing>>,
    home: Box<home::State>,
    titles: Box<titles::State>,
    files: Box<files::State>,
    music: Box<music::State>,
    store: Box<store::State>,
    system: Box<system::State>,
    /// Shared load, traffic and memory history for screens.
    meter: Meter,
    /// An update of the app, which takes over both screens.
    update: update::Progress,
    /// Release notes over both screens, while open.
    notes: Option<notes::Notes>,
    /// The camera's screen over both, while open.
    scan: scan::Scanning,
    seen: stale::Seen,
    browse_done: stale::BrowseDone,
    /// The first tab's arrows move from here, stepping each frame.
    started: Instant,
    /// What follows once every job ends.
    plan: Plan,
    /// What waits for the editor's text.
    waiting: leaving::Waiting,
    /// Moves when a tick changed lists the screens show.
    news: u32,
    /// The questions this start asks until answered.
    setup: setup::Setup,
    /// The release whose question this launch settled.
    settled_release: Option<String>,
    /// Prepares and confirms launches off the screen thread.
    launching: titles::Launching,
}

const _: () = assert!(size_of::<Nav>() <= 2560);

impl Nav {
    /// What a start shows; settled questions are not asked.
    pub fn starting(app: &App) -> Nav {
        // A question its setting already settles is never asked.
        if !app.is_settings_unread {
            app.update_settings(Settings::settle_questions);
        }
        app.state.serve_card_reads();
        let nav = Nav::new(app, &app.state.settings(), !app.is_settings_unread, app.plat.default_formats());
        app.note_views(nav.views());
        nav
    }

    /// Lists as `settings` left them; asks unless `may_ask` fails.
    #[optimize(size)]
    fn new(app: &App, settings: &Settings, may_ask: bool, defaults: Formats) -> Nav {
        let views = app.read_views();
        Nav {
            tab: Tab::Home,
            turn: None,
            ask: None,
            ask_row: 0,
            ask_stamp: 0,
            ask_since: Instant::now(),
            is_ask_fresh: false,
            is_ask_typed: false,
            linking: Arc::default(),
            holder: asking::Holder::Tab,
            shown_prompt: None,
            qr: None,
            is_typing_link: false,
            typing: None,
            home: Box::new(home::State::new()),
            titles: titles::State::new(settings.titles),
            files: files::State::new(settings.files),
            music: music::State::viewed(&views),
            store: store::State::viewed(&views),
            system: system::State::new(defaults),
            meter: Meter::default(),
            update: update::Progress::default(),
            notes: None,
            scan: scan::Scanning::default(),
            seen: stale::Seen::starting(app),
            browse_done: stale::BrowseDone::starting(app),
            started: Instant::now(),
            plan: Plan::default(),
            waiting: leaving::Waiting::default(),
            news: 0,
            setup: setup::Setup::new(settings, may_ask),
            settled_release: None,
            launching: titles::Launching::default(),
        }
    }

    /// Once a second: the speed sample, and stale lists.
    pub fn tick(&mut self, app: &App, is_lit: bool) {
        if !self.holds_text() {
            app.install_when_free();
        }
        self.take_launch(app);
        let has_launch_as = self.titles.prepare_launch_as(app);
        if self.system.finish_offload(app) {
            self.titles.reload();
        }
        self.sample_meter(app, is_lit);
        self.home.sample(app);
        self.files.pump(app);
        self.follow_browse_changes(app);
        let changes = self.seen.take(app);
        let has_news = changes.has_installed || !changes.ended.is_empty() || changes.has_changer();
        if changes.has_changer() {
            self.titles.reload_homebrew();
            app.plat.recheck_games();
        }
        // Only a finished install can change the titles.
        if changes.has_installed {
            self.titles.reload();
            self.files.reload();
            app.clear_installed_update();
        }
        if self.tab == Tab::System && (changes.has_installed || !changes.ended.is_empty()) {
            self.system.refresh_pending();
        }
        if app.homebrew.library().take_new() {
            app.plat.reread_facts();
            app.state.shelf().forget_games();
            self.store.reload_games();
        }
        let has_releases = app.homebrew.take_new();
        if has_releases {
            self.titles.reload_table();
        }
        let is_asked_anew = self.refresh_ask(app);
        self.titles.prepare_homebrew(app);
        let was_outdated = self.titles.outdated_homebrew();
        self.titles.follow(app);
        let has_outdated = self.titles.outdated_homebrew() != was_outdated;
        let has_resume = self.music.keep_ready(app, self.titles.has_read(), is_lit && self.tab == Tab::Music);
        self.news = self.news.wrapping_add(u32::from(
            has_news || has_releases || is_asked_anew || has_outdated || has_resume || has_launch_as,
        ));
        self.titles.prepare_unseen(app);
        self.store.tick(app, &self.titles);
    }

    fn enter(&mut self, tab: Tab, app: &mut App) {
        self.leave_line(app);
        let edited = self.system.leave(app);
        if self.tab == Tab::Titles && tab != Tab::Titles {
            self.titles.cancel_sheet();
        }
        if matches!(self.tab, Tab::Store | Tab::Homebrew) && tab != self.tab {
            self.store.leave_tab(self.tab);
        }
        // The System tab chosen again goes back to its menu.
        if tab == Tab::System && self.tab == Tab::System {
            self.system.go_to_menu();
        }
        // The Music tab chosen again jumps between Playing and List.
        if tab == Tab::Music && self.tab == Tab::Music {
            self.music.toggle_page(app);
        }
        self.apply_edited(app, edited.as_ref());
        self.keep_views(app);
        self.tab = tab;
        match tab {
            Tab::Home => self.home.enter(),
            Tab::Files => self.files.enter(),
            Tab::Titles | Tab::Homebrew | Tab::Store => {
                self.titles.visit();
                self.store.enter_tab(tab);
            }
            Tab::System => {
                self.system.refresh_pending();
                if self.system.needs_meter() {
                    self.meter.sample(app);
                }
            }
            Tab::Music => {}
        }
    }

    /// The theme to draw; an edited one shows at once.
    pub fn theme(&self, settings: &Settings) -> Theme {
        self.system.edited_theme().unwrap_or(settings.theme)
    }

    /// The settings to draw with; edits show at once.
    pub fn drawn<'a>(&'a self, settings: &'a Settings) -> &'a Settings {
        self.system.edited_settings().unwrap_or(settings)
    }

    /// Applies edited settings at once, as the app closes.
    pub fn apply(&mut self, app: &mut App) {
        if let Some(settings) = self.system.take_edited(app) {
            app.apply(&settings);
        }
        self.music.snapshot_resume(app);
        self.keep_views(app);
    }

    fn handle_keys(&mut self, app: &mut App, view: &View, keys: &Keys) -> Flow {
        if keys.source == Source::Console && keys.has_other(EXIT.key) {
            self.music.stay_open();
        }
        let stage = self.update_stage(app);
        if stage != UpdateStage::Idle {
            return self.update_input(app, keys, stage);
        }
        self.forget_update_ask();
        if self.plan.counting().is_some() {
            return self.plan.countdown_input(keys).map_or(Flow::Stay, |leave| confirm::leave_now(app, leave));
        }
        if let Some(reader) = &mut self.notes {
            return match reader.input(keys) {
                reader::Outcome::Closed => {
                    self.notes = None;
                    Flow::Stay
                }
                reader::Outcome::Moved => Flow::Stay,
                reader::Outcome::Resized(size) => {
                    reader::keep(app, size);
                    Flow::Stay
                }
                reader::Outcome::Still => Flow::Still,
            };
        }
        if let Some(flow) = self.scan_input(app, keys) {
            return flow;
        }
        if self.setup.is_asking() {
            self.setup.input(app, view.status.sd, keys);
            return Flow::Stay;
        }
        if self.qr.is_some() {
            if keys.is_touched() || !keys.only(&[Key::Up, Key::Down, Key::Left, Key::Right]) {
                self.qr = None;
                app.state.end_links();
            }
            return Flow::Stay;
        }
        if self.ask.is_some() {
            return self.prompt_input(app, keys);
        }
        if let Some(flow) = self.line_input(app, keys) {
            return flow;
        }
        if self.tab == Tab::Home
            && let Some(effect) = self.plan.input(keys, app.restart_waits())
        {
            return self.act_on(app, effect, keys.source);
        }
        // The editor's START steps keyboards, or asks before leaving.
        if keys.is_pressed(EXIT.key) && !self.is_editing() {
            return self.exit(app, keys.source);
        }
        if self.tab == Tab::Home && !self.home.has_options() {
            if keys.is_pressed(controls::home::SCREENS_OFF.key) {
                return Flow::Dark;
            }
            if keys.is_when_done() && app.state.transfer_count() > 0 {
                return self.act_on(app, Effect::WhenDone, keys.source);
            }
        }
        let is_filled = self.is_in_reader() || self.is_editing();
        let turned = (keys.turn != 0 && !is_filled).then(|| cycle(&Tab::ALL, self.tab, keys.turn));
        if let Some(tab) = turned.or(keys.tab) {
            let re_system = tab == Tab::System && !self.system.is_at_menu();
            let re_music = tab == Tab::Music && self.music.can_toggle(app);
            if tab != self.tab || re_system || re_music {
                let by = if turned.is_some() { keys.turn } else { 0 };
                self.turn = Some(Turn { from: self.tab(), to: place(tab), by });
                self.enter(tab, app);
            }
            return Flow::Stay;
        }
        let effect = self.tab_input(&Frame::new(app, view), keys);
        self.act_on(app, effect, keys.source)
    }

    /// Hands the input to the page on screen.
    fn tab_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        match self.tab {
            Tab::Home => self.home.input(frame, keys, self.is_guarded()),
            Tab::Titles => self.titles.input(frame, keys),
            Tab::Files => self.files.input(frame, keys),
            Tab::Music => self.music.input(frame, keys),
            Tab::Homebrew | Tab::Store => self.store.input(frame, keys),
            Tab::System => self.system.input(frame, keys, self.store.homebrew_updates(&self.titles)),
        }
    }

    fn act_on(&mut self, app: &mut App, effect: Effect, source: Source) -> Flow {
        match effect {
            Effect::None => {}
            Effect::Ask(ask) => self.open(confirm::guard(app, ask)),
            Effect::PrepareLaunch(prep) => {
                if let Some(outcome) = self.launching.prepare(app, prep) {
                    self.apply_launch(app, outcome);
                }
            }
            Effect::Qr(code) => self.qr = Some(code),
            Effect::Type(line) => self.open_line(line),
            Effect::Search => self.open_search(),
            Effect::ToggleServer => app.toggle(),
            Effect::WhenDone => self.plan.choose(app.restart_waits()),
            Effect::ApplySettings => {
                let edited = self.system.take_edited(app);
                self.apply_edited(app, edited.as_ref());
                self.keep_views(app);
            }
            Effect::DropRestart => app.cancel_restart(),
            Effect::FilesChanged => self.files.reload(),
            Effect::ShowFile(path) => self.show_file(app, &path),
            Effect::ShowInHomebrew(name) => self.show_in_homebrew(app, name),
            Effect::ShowHomebrewUpdates => self.show_homebrew_updates(app),
            Effect::ShowInStore(id) => self.show_in_store(app, id),
            Effect::PlayAudio { folder, files, first } => self.play_audio(app, &folder, &files, first),
            Effect::Screenshot => return Flow::Screenshot,
            Effect::ScreensOff => return Flow::Dark,
            Effect::Notes => self.notes = Some(notes::Notes::carried(reader::size(&app.state.settings()))),
            Effect::Still => return Flow::Still,
            Effect::Exit => return self.exit(app, source),
        }
        Flow::Stay
    }

    /// Where the open tab sits in the row.
    fn tab(&self) -> usize {
        place(self.tab)
    }

    /// The change of tab since last asked, for the slide.
    pub fn take_turn(&mut self) -> Option<Turn> {
        self.turn.take()
    }

    /// Whether a column on screen follows held keys every frame.
    pub fn steers(&self, app: &App) -> bool {
        let is_bare = self.ask.is_none() && self.qr.is_none() && self.plan.counting().is_none();
        let is_filled = self.notes.is_some() || self.is_in_reader() || self.is_editing();
        is_filled && is_bare && self.typing.is_none() && self.update_stage(app) == UpdateStage::Idle
    }

    /// Whether text or the log fills one column; tabs wait.
    fn is_in_reader(&self) -> bool {
        (self.tab == Tab::Files && self.files.is_in_reader()) || (self.tab == Tab::System && self.system.is_in_reader())
    }

    /// Whether text is being typed; it takes the tabs' keys.
    fn is_editing(&self) -> bool {
        self.typing.is_some() || (self.tab == Tab::Files && self.files.is_editing())
    }

    /// Whether the countdown before a power action shows.
    pub fn is_counting(&self) -> bool {
        self.plan.counting().is_some()
    }

    /// Whether the button test has the controls.
    pub fn is_testing(&self) -> bool {
        self.system.is_testing()
    }

    /// Feeds the button test.
    pub fn test(&mut self, app: &App, sample: &PadReading, touch: Option<Touch>) {
        self.system.test(app, sample, touch);
    }

    /// Motion sensors run only while the button test shows.
    pub fn follow_motion(&self, app: &App, is_lit: bool) {
        app.plat.set_motion(self.is_testing() && is_lit);
    }

    /// Both screens of this frame.
    #[optimize(speed)]
    pub fn screens(&mut self, frame: &Frame) -> (TopScreen, BottomScreen) {
        self.meter.drop_stale(Instant::now());
        let bar = self.status_bar(frame);
        if let Some(screens) = self.overlay_screens(frame, &bar) {
            self.music.reset_marquee();
            return screens;
        }
        self.prepare(frame);
        self.follow_holder(frame.app);
        self.music.sync_marquee(self.active_marquee_key(frame.app), frame.now);
        let controls = self.controls(frame);
        let prompt = self.prompt(frame.app.state.is_writing());
        let top = self.top(frame, bar, &controls, prompt.as_deref());
        (top, self.bottom(frame, prompt))
    }
}
