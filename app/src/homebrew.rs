//! The update checks: the app's own and the tables'.

mod claim;
mod games;
mod run;
mod tables;
mod update;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::config::{Check, Question};
use server::failure::Fault;
use server::games::check::{KeptGames, TABLE as GAMES};
use server::homebrew::check;
use server::homebrew::icons::SharedIcons;
use server::homebrew::latest::{self, Newest};
use server::homebrew::schedule::{self, Moment};
use server::homebrew::update::{self as release, Ready, declined};
use server::lock::LockExt;
use server::net::anchors::floor::FLOOR;
use server::platform::Fs;
use server::signature::{Key, Keys};
use server::state::{Checks, Counter, Reach};
use ui::Label;

use self::claim::{JobCheck, Shared, steps};
use self::games::Library;
use self::run::{AppRun, Bring, TablesRun};
use self::tables::{Order, Tables, Work};
use self::update::Latest;
use crate::app::App;
use crate::language;
use crate::period::ANSWER_WAIT;

/// What `check` is about, by its name on every screen.
pub fn name(check: Check) -> String {
    match check {
        Check::App => server::NAME.into(),
        Check::List => language::string(Label::MenuCheckHomebrew),
        Check::Games => language::string(Label::MenuCheckGames),
    }
}

/// Outcome of the latest run of one check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CheckState {
    #[default]
    Idle,
    Running,
    Ok,
    Failed(Fault),
}

/// A downloaded release with its file's size and time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub ready: Ready,
    pub size: Option<u64>,
    pub downloaded: Option<u64>,
}

impl Kept {
    /// Reads the kept package's size and time once.
    pub(super) fn read(sd: &dyn Fs, ready: Ready) -> Kept {
        let entry = sd.stat(release::PACKAGE_FILE).ok();
        Kept { ready, size: entry.as_ref().map(|entry| entry.size), downloaded: entry.and_then(|entry| entry.mtime) }
    }
}

/// One check's last success and live state.
struct Track {
    /// Unix seconds; 0 for never.
    checked: Arc<Counter>,
    /// Tried since launch.
    has_run: Arc<AtomicBool>,
    state: Arc<Mutex<CheckState>>,
    /// A worker checks it, or downloads what it found.
    is_busy: Arc<AtomicBool>,
}

impl Track {
    fn new(checked: u64) -> Track {
        Track {
            checked: Arc::new(Counter::new(checked)),
            has_run: Arc::default(),
            state: Arc::new(Mutex::new(CheckState::Idle)),
            is_busy: Arc::default(),
        }
    }
}

/// What the homebrew check brought for the screens.
#[derive(Default)]
pub struct Brought {
    /// A new table since the screens last asked.
    has_table: AtomicBool,
    pub icons: SharedIcons,
}

impl Brought {
    /// Whether a new table waits for the screens.
    pub fn has_table(&self) -> bool {
        self.has_table.load(Ordering::Acquire)
    }

    /// Notes that a new table is on the card.
    fn note_table(&self) {
        self.has_table.store(true, Ordering::Release);
    }
}

/// What the checks share with their thread.
pub struct Homebrew {
    app: Track,
    list: Track,
    games: Track,
    /// The games table on the card, as last read.
    library: Library,
    pub brought: Arc<Brought>,
    /// The tables' work, on one worker.
    tables: Tables,
    /// Wi-Fi as the last tick saw it.
    has_wifi: AtomicBool,
    started: Instant,
    /// What signs releases and the tables.
    keys: Keys,
    /// The app's newer release, downloaded and waiting.
    ready: Arc<Mutex<Option<Kept>>>,
    /// The release version answered Not now.
    declined: Arc<Mutex<Option<String>>>,
    /// Moves whenever the kept release is cleared or replaced.
    ready_turn: Arc<AtomicU32>,
    /// Serializes update folder writes off the screen thread.
    update_io: Arc<Mutex<()>>,
    /// Active off-thread writes that closing waits for.
    writes: Arc<AtomicU32>,
    /// The newest release found in this session.
    latest: Latest,
    /// The version downloading right now.
    downloading: Arc<Mutex<Option<String>>>,
    /// A check or download by hand finished with a release.
    manual_ask: Arc<AtomicBool>,
    /// The setting installed it at once this launch.
    is_install_asked: Arc<AtomicBool>,
    /// Moves whenever check or download state changes.
    stamp: Arc<AtomicU32>,
}

impl Homebrew {
    /// Reads the check times and any release kept on `sd`.
    pub fn new(sd: &dyn Fs, start: Instant, now: u64, keys: Keys) -> Homebrew {
        let ready = release::tidy(sd, &keys.release, server::VERSION).map(|ready| Kept::read(sd, ready));
        let declined = ready.as_ref().and_then(|_| declined::read(sd));
        let (games, list_checked) = (KeptGames::read(sd), check::last_checked(sd));
        check::TABLE.lift(sd, now, &keys.table, &FLOOR);
        GAMES.lift(sd, now, &keys.games, &FLOOR);
        let brought = Arc::new(Brought { icons: SharedIcons::read(sd), ..Brought::default() });
        let library = Library::of(&games);
        Homebrew {
            app: Track::new(latest::last_checked(sd)),
            list: Track::new(list_checked),
            games: Track::new(games.checked),
            tables: Tables::new(TablesRun { brought: brought.clone(), library: library.clone() }),
            library,
            brought,
            has_wifi: AtomicBool::new(false),
            started: start,
            keys,
            ready: Arc::new(Mutex::new(ready)),
            declined: Arc::new(Mutex::new(declined)),
            ready_turn: Arc::default(),
            update_io: Arc::default(),
            writes: Arc::default(),
            latest: Latest::default(),
            downloading: Arc::default(),
            manual_ask: Arc::default(),
            is_install_asked: Arc::default(),
            stamp: Arc::default(),
        }
    }

    /// The downloaded release that waits to install.
    pub fn ready(&self) -> Option<Ready> {
        self.ready.locked().as_ref().map(|kept| kept.ready.clone())
    }

    /// The downloaded release with its cached size and time.
    pub fn kept(&self) -> Option<Kept> {
        self.ready.locked().clone()
    }

    /// Whether `version` was answered Not now.
    pub fn is_declined(&self, version: &str) -> bool {
        self.declined.locked().as_deref() == Some(version)
    }

    /// Caches `version` as declined and returns the ready turn.
    pub(super) fn decline(&self, version: &str) -> Option<u32> {
        let ready = self.ready.locked();
        if ready.as_ref().is_none_or(|kept| kept.ready.version != version) {
            return None;
        }
        *self.declined.locked() = Some(version.to_string());
        Some(self.ready_turn.load(Ordering::Acquire))
    }

    /// Clears the kept release and returns the new ready turn.
    pub(super) fn clear_ready(&self) -> u32 {
        let mut ready = self.ready.locked();
        let mut declined = self.declined.locked();
        *ready = None;
        *declined = None;
        self.manual_ask.store(false, Ordering::Release);
        let turn = self.ready_turn.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        drop((declined, ready));
        self.bump();
        turn
    }

    /// Whether an off-thread update card write still runs.
    pub fn is_writing(&self) -> bool {
        self.writes.load(Ordering::Acquire) > 0
    }

    /// The downloaded release is gone from the card.
    pub fn forget_ready(&self) {
        self.clear_ready();
    }

    /// Whether a downloaded release waits to install.
    pub fn has_ready(&self) -> bool {
        self.ready.locked().is_some()
    }

    /// The newest release found in this session.
    pub fn latest(&self) -> Option<Newest> {
        self.latest.get()
    }

    /// The newer release found, unless it is on the card.
    pub fn missing(&self) -> Option<Newest> {
        let newest = self.latest().filter(|newest| newest.latest.is_newer_than(server::VERSION))?;
        let has_it = self.ready.locked().as_ref().is_some_and(|kept| kept.ready.version == newest.latest.version);
        (!has_it).then_some(newest)
    }

    /// Outcome of the latest try of `check`.
    pub fn check_state(&self, check: Check) -> CheckState {
        self.track(check).state.locked().clone()
    }

    /// Whether a worker has `check`, or downloads its find.
    pub fn is_busy(&self, check: Check) -> bool {
        self.track(check).is_busy.load(Ordering::Acquire)
    }

    /// The release version downloading right now.
    pub fn downloading(&self) -> Option<String> {
        self.downloading.locked().clone()
    }

    /// Whether a check or download by hand waits to ask.
    pub fn has_manual_ask(&self) -> bool {
        self.manual_ask.load(Ordering::Acquire)
    }

    /// Claims the waiting question from a manual download.
    pub fn take_manual_ask(&self) -> bool {
        self.manual_ask.swap(false, Ordering::AcqRel)
    }

    /// Moves whenever check or download state changes.
    pub fn stamp(&self) -> u32 {
        self.stamp.load(Ordering::Acquire)
    }

    pub(super) fn bump(&self) {
        self.stamp.fetch_add(1, Ordering::AcqRel);
    }

    /// What signs the app's releases.
    pub fn key(&self) -> Key {
        self.keys.release
    }

    fn track(&self, check: Check) -> &Track {
        match check {
            Check::App => &self.app,
            Check::List => &self.list,
            Check::Games => &self.games,
        }
    }

    /// When `check` last succeeded; none before one.
    pub fn last_checked(&self, check: Check) -> Option<u64> {
        Some(self.track(check).checked.get()).filter(|at| *at != 0)
    }

    /// Whether a new homebrew table came since the last call.
    pub fn take_new(&self) -> bool {
        self.brought.has_table.swap(false, Ordering::AcqRel)
    }

    /// The games table on the card.
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Whether Wi-Fi was up at the last tick.
    pub fn has_wifi(&self) -> bool {
        self.has_wifi.load(Ordering::Relaxed)
    }

    /// Whether any check or download runs.
    pub fn is_running(&self) -> bool {
        Check::ALL.into_iter().any(|check| self.is_busy(check))
    }
}

/// Tracks an active off-thread update write until dropped.
pub(super) struct WriteGuard(Arc<AtomicU32>);

impl WriteGuard {
    pub(super) fn enter(writes: &Arc<AtomicU32>) -> WriteGuard {
        writes.fetch_add(1, Ordering::AcqRel);
        WriteGuard(writes.clone())
    }
}

impl Drop for WriteGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
impl Homebrew {
    /// Marks every check running for a UI test.
    pub(crate) fn mark_checking(&self) {
        Check::ALL.into_iter().for_each(|check| self.mark_running(check));
    }

    /// Marks `check` running for a UI test.
    pub(crate) fn mark_running(&self, check: Check) {
        let track = self.track(check);
        track.is_busy.store(true, Ordering::Release);
        *track.state.locked() = CheckState::Running;
        self.bump();
    }

    /// Marks `version` as downloading for a UI test.
    pub(crate) fn mark_downloading(&self, version: &str) {
        self.app.is_busy.store(true, Ordering::Release);
        *self.downloading.locked() = Some(version.into());
        self.bump();
    }
}

#[cfg(test)]
pub(crate) mod tests;

impl App {
    /// Runs every update check at once, by hand.
    pub fn check_updates(&self) {
        self.check_by_hand(Checks::ALL);
        for source in self.stores.list().iter() {
            // One gone since has nothing to check.
            drop(self.stores.refresh(source.id, Reach::Anywhere));
        }
        self.work_stores();
        self.check_cores(false);
    }

    /// Runs those of `checks` by hand that are free.
    pub fn check_by_hand(&self, checks: Checks) {
        self.start_checks(checks, true);
    }

    /// Shared handles of a run.
    fn run_handles(&self, is_manual: bool) -> Shared {
        Shared {
            plat: self.plat.clone(),
            sd: self.sd.clone(),
            state: self.state.clone(),
            keys: self.homebrew.keys,
            has_wifi: self.homebrew.has_wifi.load(Ordering::Relaxed),
            is_manual,
            is_told: Arc::default(),
            refusals: self.refusals.clone(),
            stamp: self.homebrew.stamp.clone(),
        }
    }

    /// Shared handles to download a release.
    fn bring_handles(&self, shared: Shared) -> Bring {
        let homebrew = &self.homebrew;
        Bring {
            shared,
            latest: homebrew.latest.clone(),
            ready: homebrew.ready.clone(),
            declined: homebrew.declined.clone(),
            ready_turn: homebrew.ready_turn.clone(),
            update_io: homebrew.update_io.clone(),
            downloading: homebrew.downloading.clone(),
            manual_ask: homebrew.manual_ask.clone(),
            is_install_asked: homebrew.is_install_asked.clone(),
        }
    }

    /// Starts the free ones of `due`, the tables last.
    fn start_checks(&self, due: Checks, is_manual: bool) {
        let (homebrew, shared) = (&self.homebrew, self.run_handles(is_manual));
        let claim = |check| {
            let mut job = JobCheck::claim(homebrew, Some(check).filter(|check| due.has(*check))?)?;
            // Listed at once, so one cancel stops them all.
            if shared.has_wifi {
                job.list(&self.state, steps(check));
                // A refused start is not tried again.
                homebrew.track(check).has_run.store(true, Ordering::Relaxed);
            }
            Some(job)
        };
        let app = claim(Check::App);
        let order = |job| Order { job, work: Work::Check, shared: shared.clone() };
        let orders: Vec<_> = [Check::List, Check::Games].into_iter().filter_map(claim).map(order).collect();
        homebrew.tables.hold(orders, app.is_some().then(|| self.state.now() + ANSWER_WAIT));
        let Some(job) = app else { return homebrew.tables.start() };
        let run = AppRun {
            job,
            downloads: self.state.settings().app_check.downloads() && self.can_update(),
            bring: self.bring_handles(shared),
            tables: homebrew.tables.clone(),
        };
        run.start();
    }

    /// Once a second: notes Wi-Fi, starts what is due.
    pub fn tick_homebrew(&self, has_wifi: bool, now: Instant) {
        self.homebrew.has_wifi.store(has_wifi, Ordering::Relaxed);
        self.index_games();
        // The app's answer is slow, or nobody else starts them.
        if self.homebrew.tables.is_due(now) {
            self.homebrew.tables.start();
        }
        if let Some(due) = self.due_checks(has_wifi, now) {
            self.start_checks(due, false);
        }
        self.tick_stores(&self.moment(Check::List, has_wifi, now));
    }

    /// Whether a check runs, or would start with Wi-Fi.
    pub fn wants_network(&self, now: Instant) -> bool {
        let is_fetching = || self.stores.list().iter().any(|source| self.stores.is_fetching(source.id));
        self.homebrew.is_running()
            || !self.core_updates.is_free()
            || is_fetching()
            || self.due_checks(true, now).is_some()
    }

    /// The checks that are due: each launch, once settled.
    fn due_checks(&self, has_wifi: bool, now: Instant) -> Option<Checks> {
        let is_due = |check: Check| {
            self.state.settings().is_checked_at_start(check)
                && !self.homebrew.is_busy(check)
                && schedule::is_due(&self.moment(check, has_wifi, now))
        };
        Checks::of(is_due)
    }

    fn moment(&self, check: Check, has_wifi: bool, now: Instant) -> Moment {
        let (homebrew, track) = (&self.homebrew, self.homebrew.track(check));
        // Only the app's own check waits for its question.
        let is_asking = check == Check::App && self.is_asking(Question::AppCheck);
        Moment {
            uptime: now.saturating_duration_since(homebrew.started).as_secs(),
            has_run: track.has_run.load(Ordering::Relaxed),
            has_wifi,
            is_held: self.state.is_writing() || is_asking,
        }
    }
}
