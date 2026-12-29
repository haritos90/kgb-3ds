//! The app's state: the server, its settings, the card.

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use server::browse::DirStatsCache;
use server::card::dirs;
use server::config::restart;
use server::config::{Found, PORTS, Settings};
use server::ds::twilight;
use server::failure::{Failure, Fault};
use server::net::Server;
use server::platform::{Fs, System, Titles, Worker};
use server::signature::{KEYS, Key, Keys};
use server::state::Note as LogNote;
use server::state::{SignInLink, State, Which};
use server::storage::Storage;
use server::storage::joined::Storages;
use server::storage::saves::Saves;
use server::store::sources::Sources;
use server::time;
use server::toast::Toast;

use crate::homebrew::Homebrew;
use crate::lights::Presence;
use crate::music::Music;
use crate::nav::{CoreSourceConfig, CoreUpdates, EmuPrefs, Lane, NotedJumps, Refusals, SIGNALS, Signals};
use crate::note::Note;
use crate::period::{SERVER_RESTART_PAUSE, SERVER_START_AGAIN};
use crate::platform::{Behind, Platform};
use crate::remote::Source;
use crate::whole::FsExt;

mod installer;
mod serving;
mod settings;
mod settling;
mod store;

use installer::{InstallerSlot, LastLinks};
pub use store::StoreOpener;
use store::{StoreSlot, StoresWork};

/// What a server job off the screen thread ended with.
enum Outcome {
    /// The new server, or why none started.
    Started(io::Result<Box<Started>>),
    /// The old server's threads let go.
    Stopped,
}

/// A server that started, and what with.
struct Started {
    server: Server,
    port: u16,
    settings: Settings,
}

/// What starting a server needs, taken off the screen thread.
struct Launch {
    plat: Arc<dyn Platform>,
    sd: Arc<dyn Fs>,
    storages: Arc<Storages>,
    state: Arc<State>,
    installer: InstallerSlot,
    key: Key,
    settings: Settings,
}

impl Launch {
    /// Tries the preferred port, then the others while taken.
    #[inline(never)]
    #[optimize(size)]
    fn start(self) -> io::Result<Started> {
        let installer = self.installer.open(self.plat.clone(), self.sd.clone(), self.state.clone(), self.key)?;
        let preferred = self.settings.port;
        let ports = std::iter::once(preferred).chain(PORTS.iter().copied().filter(|port| *port != preferred));
        let mut taken = None;
        for port in ports {
            let (system, storages, state, installer) =
                (self.plat.clone() as Arc<dyn System>, self.storages.clone(), self.state.clone(), installer.clone());
            match Server::start(system, storages, state, installer, port) {
                Ok(server) => {
                    self.plat.stay_connected(true);
                    return Ok(Started { server, port, settings: self.settings });
                }
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => taken = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(taken.unwrap_or_else(|| io::ErrorKind::AddrInUse.into()))
    }
}

/// What Files and the server reach; NAND while on.
fn storages(plat: &Arc<dyn Platform>, sd: &Arc<dyn Fs>, state: &State, has_nand: bool) -> Arc<Storages> {
    let saves = Arc::new(Saves::new(plat.clone() as Arc<dyn Titles>));
    let card = Storages::new(sd.clone()).with_game_card(plat.game_card_files()).with_saves(saves);
    if !has_nand {
        return Arc::new(card);
    }
    let open = |storage: Storage| -> Option<Arc<dyn Fs>> {
        let opened = plat.open_storage(storage);
        state.log_err(opened, |cause| LogNote::nand_open_failed(storage.label(), cause))
    };
    Arc::new(card.with_nand(open(Storage::CtrNand), open(Storage::TwlNand)))
}

pub struct App {
    pub plat: Arc<dyn Platform>,
    pub sd: Arc<dyn Fs>,
    /// What Files and the server reach; NAND read-only.
    pub storages: Arc<Storages>,
    pub state: Arc<State>,
    pub server: Option<Server>,
    pub should_serve: bool,
    pub note: Note,
    pub next_start: Option<Instant>,
    /// The settings the running server started with.
    pub served_settings: Option<Settings>,
    /// What the running server restarts into once jobs end.
    waiting: Option<Settings>,
    /// Why the running server restarts once no transfer runs.
    renewal: Option<Note>,
    /// The homebrew check and its schedule.
    pub homebrew: Homebrew,
    /// The install queue, started at its first use.
    installer: InstallerSlot,
    /// The Store's engine, opened at its first use.
    store: StoreSlot,
    /// The stores added by link.
    pub stores: Arc<Sources>,
    stores_work: StoresWork,
    /// Refreshes cached last links off the screen thread.
    last_links: LastLinks,
    /// Starts or stops a server, one at a time.
    serving: Lane<Outcome>,
    /// A halted server that no worker let go yet.
    leaving: Option<Server>,
    /// Saves settings off the screen thread.
    saver: settings::Saver,
    /// Removes abandoned upload part files off-thread.
    reaping: Lane<()>,
    /// Opens NAND storages off-thread when NAND access turns on.
    nand_open: settings::NandOpen,
    /// The log already says what is on.
    is_told: bool,
    /// The settings file was unreadable; no question saves over it.
    pub is_settings_unread: bool,
    /// What refused presses say on screen.
    pub refusals: Refusals,
    /// The player, started by the first song.
    pub music: Music,
    /// Shared persistent directory song and item counts cache.
    pub dirs: Arc<DirStatsCache>,
    /// Core jumps noted in `plays-v1` while waiting to leave.
    pub noted_jumps: NotedJumps,
    /// Emulator preferences kept in `/3ds/kgb/emu.ini`.
    pub emu_prefs: EmuPrefs,
    /// Signed core template source configuration.
    pub core_source: Box<CoreSourceConfig>,
    /// Off-thread core template checks and batch updates.
    pub core_updates: CoreUpdates,
    /// Single-flight gate for retro ROM install workers.
    pub retro_install_busy: Arc<AtomicBool>,
    /// How jobs wake the screen loop.
    pub signals: &'static Signals,
}

const _: () = assert!(size_of::<App>() <= 2048);

impl App {
    /// Loads the settings; the server starts with the first tick.
    pub fn new(plat: Arc<dyn Platform>, sd: Arc<dyn Fs>) -> App {
        App::trusting(plat, sd, KEYS)
    }

    /// Like `new`, with `keys` signing releases and the table.
    pub fn trusting(plat: Arc<dyn Platform>, sd: Arc<dyn Fs>, keys: Keys) -> App {
        let made = sd.mkdirs(dirs::APP);
        let (state, found, set_pin) = settings::stored(plat.as_ref(), sd.as_ref());
        let settings = state.settings();
        let is_settings_unread = matches!(found, Found::Unreadable(_));
        state.set_battery_capacity(plat.battery_mah());
        // Before the first scan, so its statistics are noted.
        plat.set_verbose(state.wants_verbose());
        let storages = storages(&plat, &sd, &state, settings.has_nand_access());
        let homebrew = Homebrew::new(sd.as_ref(), Instant::now(), time::now(), keys);
        let stores = store::sources(&plat, &sd, &state);
        let emu_prefs = EmuPrefs::load(sd.as_ref(), &state);
        let app = App {
            plat,
            sd,
            storages,
            state,
            server: None,
            should_serve: settings.has_autostart,
            note: Note::Stopped,
            next_start: None,
            served_settings: None,
            waiting: None,
            renewal: None,
            homebrew,
            installer: InstallerSlot::default(),
            store: StoreSlot::default(),
            stores,
            stores_work: StoresWork::default(),
            last_links: LastLinks::default(),
            serving: Lane::default(),
            leaving: None,
            saver: settings::Saver::default(),
            reaping: Lane::default(),
            nand_open: settings::NandOpen::default(),
            is_told: false,
            is_settings_unread,
            refusals: Refusals::default(),
            music: Music::from_settings(&settings),
            dirs: Arc::default(),
            noted_jumps: NotedJumps::default(),
            emu_prefs,
            core_source: Box::new(CoreSourceConfig::production()),
            core_updates: CoreUpdates::default(),
            retro_install_busy: Arc::default(),
            signals: &SIGNALS,
        };
        for problem in app.plat.problems() {
            app.state.log(problem.clone());
        }
        app.state.log_err(made, |cause| LogNote::mkdir_failed(dirs::APP, cause));
        app.keep_stored(found, set_pin);
        twilight::removed(app.sd.as_ref()).into_iter().for_each(|note| app.state.log(note));
        twilight::put_back(app.sd.as_ref()).into_iter().for_each(|note| app.state.log(note));
        if !settings.has_autostart {
            app.state.log(LogNote::autostart_off());
        }
        app
    }

    fn start(&mut self) {
        if !self.plat.has_random() {
            self.note = Note::NoRandom;
            self.next_start = Some(Instant::now() + SERVER_START_AGAIN);
            return;
        }
        self.renewal = None;
        let launch = Launch {
            plat: self.plat.clone(),
            sd: self.sd.clone(),
            storages: self.storages.clone(),
            state: self.state.clone(),
            installer: self.installer.clone(),
            key: self.homebrew.key(),
            settings: self.state.settings(),
        };
        if !self.serving.start_as(self, Worker::Server, move || Outcome::Started(launch.start().map(Box::new))) {
            self.start_failed(&Failure::NoThread.io(io::ErrorKind::Other));
            self.next_start = Some(Instant::now() + SERVER_START_AGAIN);
        }
    }

    /// Takes what background server and keep jobs ended with.
    fn settle(&mut self) {
        self.saver.take();
        self.emu_prefs.settle();
        self.core_updates.settle();
        self.reaping.take();
        self.pump_nand_open();
        match self.serving.take() {
            Some(Outcome::Started(Ok(started))) => self.serve(*started),
            Some(Outcome::Started(Err(error))) => {
                self.start_failed(&error);
                self.next_start = Some(Instant::now() + SERVER_START_AGAIN);
            }
            Some(Outcome::Stopped) | None => {}
        }
        self.pass_leaving();
    }

    /// Serves with a new server; one no longer wanted stops.
    fn serve(&mut self, Started { server, port, settings }: Started) {
        if !self.should_serve {
            server.halt();
            self.let_go(server);
            return;
        }
        let preferred = settings.port;
        self.note = if port == preferred { Note::Serving } else { Note::PortBusy(preferred) };
        self.state.log(LogNote::listening(u64::from(port)));
        self.log_what_is_on();
        self.served_settings = Some(settings);
        self.server = Some(server);
        // Settings changed while it started.
        if restart::needs_restart(&settings, &self.state.settings()) {
            self.stop(Note::SettingsChanged);
        }
    }

    /// After the port: sign-in hints each start, the rest once.
    fn log_what_is_on(&mut self) {
        let settings = self.state.settings();
        if settings.is_pin_enabled {
            self.state.log(LogNote::sign_in_hint());
        }
        if settings.apps_password().is_some() {
            self.state.log(LogNote::app_password_hint());
        }
        if std::mem::replace(&mut self.is_told, true) {
            return;
        }
        if settings.is_debug {
            self.state.log(LogNote::debug_stated());
        }
        if settings.has_nand_access() {
            self.state.log(LogNote::nand_access_stated());
        }
        if settings.screens_off.after().is_some() {
            self.state.log(LogNote::screens_off_after(settings.screens_off.label()));
        }
    }

    /// Whether background server, NAND or save work finished.
    pub fn has_server_news(&self) -> bool {
        self.serving.has_result()
            || self.saver.needs_tick()
            || self.emu_prefs.needs_tick()
            || self.core_updates.has_result()
            || self.nand_open.has_result()
    }

    /// Notes a failed start; a new cause is logged once.
    fn start_failed(&mut self, error: &io::Error) {
        let note = Note::StartFailed(Fault::of_io(error));
        if self.note != note {
            self.state.log(LogNote::start_failed(error));
        }
        self.note = note;
    }

    pub fn stop(&mut self, why: Note) {
        if let Some(server) = self.server.take() {
            server.halt();
            self.state.log(LogNote::server_stopped(&why.text()));
            self.let_go(server);
        }
        self.note = why;
    }

    /// Stops the server, to start again a moment after `from`.
    pub fn restart(&mut self, why: Note, from: Instant) {
        self.stop(why);
        self.next_start = Some(from + SERVER_RESTART_PAUSE);
    }

    /// Back on screen: a sleep may have deafened the sockets.
    pub fn returned(&mut self, away: Duration, behind: Behind, now: Instant) {
        self.state.woke(now);
        if behind.may_have_slept(away) {
            self.renewal = Some(Note::Restarting);
        }
    }

    /// Stops for good; running work is cancelled and may end.
    pub fn shut_down(&mut self) {
        self.music.quit();
        // The next start takes what still waits.
        let unsaved = self.saver.take_unsaved(&self.state);
        if let Some(waiting) = self.waiting.take() {
            let settings = restart::restarted(&self.state.settings(), &waiting);
            self.state.set_settings(settings);
            self.save(&settings);
        } else if unsaved {
            self.save(&self.state.settings());
        }
        self.nand_open.cancel();
        self.should_serve = false;
        self.state.begin_closing();
        self.stop(Note::Exit);
        // Without a free worker, closing itself lets it go.
        self.leaving = None;
        self.cancel_work(Which::Every, Source::Console);
        self.state.stop_card_reads();
        self.noted_jumps.flush(self.sd.as_ref(), &self.state);
        self.emu_prefs.flush(self.sd.as_ref(), &self.state);
    }

    /// Removes idle abandoned part files off the screen thread.
    pub fn reap_abandoned(&self) {
        self.reaping.take();
        if !self.reaping.is_free() || !self.state.has_idle_abandoned() {
            return;
        }
        let (storages, state) = (self.storages.clone(), self.state.clone());
        if self.reaping.start_as(self, Worker::Keep, move || state.reap_abandoned(storages.as_ref())) {
            self.reaping.take();
        }
    }

    /// Cancels `which`; a page leaves the console's own jobs running.
    fn cancel_work(&self, which: Which, source: Source) {
        let cancels = match source {
            Source::Console => self.state.cancel_from_console(which),
            Source::Page => self.state.cancel_from_network(which),
        };
        if cancels.skipped > 0 {
            self.refusals.toast(Toast::ConsoleOnly, &[]);
        }
        if let Some(installer) = self.running_installer() {
            installer.expire_cancelled();
        }
    }

    /// As `cancel_work`, dropping what the cancelled jobs left.
    pub fn cancel(&self, which: Which, source: Source) {
        self.cancel_work(which, source);
        self.reap_abandoned();
    }

    /// Starts the server, or stops a running one.
    pub fn toggle(&mut self) {
        self.should_serve = !self.should_serve;
        self.next_start = None;
        if !self.should_serve {
            self.stop(Note::Stopped);
        }
    }

    /// How the server stands by what the user asked for.
    pub fn presence(&self) -> Presence {
        if !self.should_serve {
            Presence::Unwanted
        } else if self.server.is_some() {
            Presence::Here
        } else if self.serving.is_free() {
            Presence::Away
        } else {
            Presence::Coming
        }
    }

    /// Once a second and on a press: the server, devices.
    pub fn tick(&mut self, has_wifi: bool) {
        self.settle();
        self.noted_jumps.pump(self);
        self.emu_prefs.pump(self);
        self.state.prune_devices();
        self.reap_abandoned();
        self.save_unsaved();
        self.plat.set_verbose(self.state.wants_verbose());
        if self.server.is_some() && (!self.should_serve || !has_wifi) {
            self.stop(if has_wifi { Note::Stopped } else { Note::WaitingForWifi });
        }
        if self.server.is_some() && !self.plat.has_random() {
            self.stop(Note::NoRandom);
        }
        if self.server.as_ref().is_some_and(|server| !server.is_alive()) {
            // The pause counts from after the stop.
            self.stop(Note::Restarting);
            self.next_start = Some(Instant::now() + SERVER_RESTART_PAUSE);
        }
        let is_free = |_: &mut Note| self.server.is_some() && self.state.transfer_count() == 0;
        if let Some(why) = self.renewal.take_if(is_free) {
            self.restart(why, Instant::now());
        }
        // A waiting restart goes ahead once nothing runs.
        if let Some(waiting) = self.waiting.filter(|_| self.server.is_none() || self.state.transfer_count() == 0) {
            self.restart_into(&waiting);
        }
        if self.server.is_none() && self.should_serve {
            if !has_wifi {
                self.note = Note::WaitingForWifi;
            } else if self.serving.is_free()
                && self.leaving.is_none()
                && self.nand_open.is_idle()
                && self.next_start.is_none_or(|due| Instant::now() >= due)
            {
                self.next_start = None;
                self.start();
            }
        }
    }

    /// The server's address on `host`; empty without either.
    pub fn address(&self, host: &str) -> String {
        match self.server.as_ref().map(Server::port).filter(|_| !host.is_empty()) {
            Some(80) => format!("http://{host}"),
            Some(port) => format!("http://{host}:{port}"),
            None => String::new(),
        }
    }

    /// Opens the web page signed in once when scanned.
    pub fn link(&self, url: &str, now: Instant) -> io::Result<SignInLink> {
        self.state.sign_in_link(url, |bytes| self.plat.secret(bytes), now)
    }
}

#[cfg(test)]
mod tests;
