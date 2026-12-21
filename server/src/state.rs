//! Shared by server and app: settings, transfers, the log.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock, Weak};
use std::time::{Duration, Instant};

use crate::battery::Tracker;
use crate::config::Settings;
use crate::failure::Fault;
use crate::lock::{LockExt, RwLockExt};
use crate::message::Level;
use crate::storage::in_nand;
use crate::time::now;

mod active;
pub(crate) mod asides;
mod cancel;
mod card_reads;
mod claims;
mod devices;
mod eta;
mod finished;
mod job;
mod journal;
mod link_tickets;
mod mirror;
mod page_key;
mod press;
mod queue;
mod remote;
mod scans;
pub mod sections;
mod sessions;
mod throttle;
mod transfers;
mod undo;
mod unfinished;
mod use_rate;
mod versions;
mod weight;
mod work;

pub use active::Active;
pub use cancel::{Cancels, Reach, Which};
use claims::Claims;
pub use claims::{Claimed, UploadAsk, UploadClaim, UploadTag, install_claim_key};
use devices::Roster;
pub use devices::{Device, Heard};
pub use eta::TimeLeft;
pub use finished::{Finished, FinishedInstall, FinishedJob, JobEnd, Outcome, SaveNote, Snapshot, UpdateNote};
pub use job::{Checks, Job, Kind, Subject, running};
use journal::Journal;
pub use journal::{Line, LogPage, LogSince, Note, SAVED_HEADER, Shown};
pub(crate) use link_tickets::LINK_TICKET_QUERY;
use link_tickets::LinkTickets;
pub use link_tickets::SignInLink;
pub use mirror::{Ask, Due, MOST_WATCHERS, Watch};
pub use page_key::PagePin;
use page_key::PagePins;
pub(crate) use page_key::Typed;
pub use press::{MOST_PRESS_BYTES, MOST_PRESS_LINES, PageKey, Press, STICK_REACH, TOUCH_HEIGHT, TOUCH_WIDTH};
pub use queue::Queue;
pub use remote::Leave;
pub use scans::ScanPass;
use sessions::Sessions;
pub(crate) use sessions::{Era, Realm};
use throttle::Throttle;
pub(crate) use throttle::{Refused, Struck};
pub use transfers::{Figures, LARGE_TRANSFER_BYTES, Phase, Transfer, detail_size, human};
pub use undo::UndoSummary;
pub use unfinished::Unfinished;
pub use versions::{InstallKind, Versions};
pub use weight::Weight;
pub use work::Ended;

pub const LOG_LINES: usize = 2048;
/// Most bytes the log's lines hold beside its ring.
pub const LOG_BYTES: usize = 256 * 1024;

/// A locked 64-bit counter; the 3DS's atomics are 32-bit.
#[derive(Debug, Default)]
pub struct Counter(Mutex<u64>);

impl Counter {
    pub const fn new(value: u64) -> Counter {
        Counter(Mutex::new(value))
    }

    pub fn get(&self) -> u64 {
        *self.0.locked()
    }

    pub fn set(&self, value: u64) {
        *self.0.locked() = value;
    }

    /// Adds `n` and returns the old value.
    pub fn add(&self, n: u64) -> u64 {
        let mut value = self.0.locked();
        let old = *value;
        *value = old.wrapping_add(n);
        old
    }
}

pub struct State {
    settings: RwLock<Settings>,
    /// Moves on each change of `settings`.
    settings_stamp: AtomicU32,
    /// Changed over the network and not saved yet.
    unsaved: AtomicBool,
    started: Instant,
    connections: AtomicU32,
    received: Counter,
    sent: Counter,
    installs_ok: AtomicU32,
    installs_failed: AtomicU32,
    /// Jobs that ended well or badly, for the LED.
    ended_ok: AtomicU32,
    ended_failed: AtomicU32,
    listening: Mutex<Option<String>>,
    /// Set once a launch, reboot or power off is accepted.
    closing: AtomicBool,
    /// A client connected.
    accepted: AtomicBool,
    /// A request arrived whole: the sockets can receive.
    heard: AtomicBool,
    transfers: Mutex<Vec<Arc<Transfer>>>,
    /// Paused uploads, still listed, waiting for their resume.
    held: Mutex<Vec<active::Held>>,
    next_id: AtomicU32,
    /// The version an update of this app brings.
    update_to: Mutex<Option<u16>>,
    log: Mutex<Journal>,
    finished: Mutex<finished::Ring>,
    /// Moves on each change of `finished`, under its lock.
    finished_stamp: AtomicU32,
    /// The stamp the Done file holds.
    finished_kept: AtomicU32,
    /// Held while the Done file is written.
    finished_write: Mutex<()>,
    /// When the finished list last moved, and was last written.
    finished_still: Mutex<finished::Still>,
    /// Links' downloads kept on the card, newest first.
    unfinished: Mutex<Vec<Unfinished>>,
    last_links: Mutex<Option<String>>,
    claims: Mutex<Claims>,
    released: Condvar,
    /// Server accept flag poked when part files are abandoned.
    reap_wake: Mutex<Option<Weak<AtomicBool>>>,
    sessions: Sessions,
    /// Moves when PIN access starts again: sessions and tickets end.
    access: AtomicU32,
    /// Moves with the NAND PIN: NAND proofs and sessions end.
    nand_pins: AtomicU32,
    page_key: PagePins,
    tickets: LinkTickets,
    /// Wrong PINs by address, for the whole app run.
    throttle: Throttle,
    /// Console NAND changes are open: the NAND PIN was typed.
    nand_unlocked: AtomicBool,
    devices: Roster,
    /// Held while the undo space changes.
    undo: Mutex<()>,
    undo_snapshot: Mutex<Option<Arc<[UndoSummary]>>>,
    /// Coordinates active replace set-asides, sweeps and journal saves.
    asides: asides::Asides,
    remote: remote::Remote,
    mirror: mirror::Mirror,
    presses: press::Presses,
    card_reads: Mutex<card_reads::CardReads>,
    scan: Mutex<scans::Scan>,
    /// Signalled as each card reading ends.
    card_read: Condvar,
    /// Times the battery's drops, as the status row reads it.
    battery: Mutex<Tracker>,
}

impl State {
    /// Notes the version an update of this app brings.
    pub fn aim_update(&self, version: Option<u16>) {
        if version.is_some() {
            *self.update_to.locked() = version;
        }
    }

    /// The title version an update of this app brings.
    pub fn update_target(&self) -> Option<u16> {
        *self.update_to.locked()
    }

    pub fn new(settings: Settings) -> Arc<State> {
        Arc::new(State {
            settings: RwLock::new(settings),
            unsaved: AtomicBool::new(false),
            started: Instant::now(),
            connections: AtomicU32::new(0),
            received: Counter::new(0),
            sent: Counter::new(0),
            installs_ok: AtomicU32::new(0),
            installs_failed: AtomicU32::new(0),
            ended_ok: AtomicU32::new(0),
            ended_failed: AtomicU32::new(0),
            listening: Mutex::new(None),
            closing: AtomicBool::new(false),
            accepted: AtomicBool::new(false),
            heard: AtomicBool::new(false),
            transfers: Mutex::new(Vec::new()),
            held: Mutex::default(),
            next_id: AtomicU32::new(1),
            update_to: Mutex::new(None),
            log: Mutex::new(Journal::new(LOG_LINES, LOG_BYTES)),
            finished: Mutex::new(finished::Ring::new()),
            finished_stamp: AtomicU32::new(0),
            finished_kept: AtomicU32::new(0),
            finished_write: Mutex::new(()),
            finished_still: Mutex::new(finished::Still::new(Instant::now())),
            unfinished: Mutex::new(Vec::new()),
            last_links: Mutex::new(None),
            settings_stamp: AtomicU32::new(0),
            claims: Mutex::default(),
            released: Condvar::new(),
            reap_wake: Mutex::default(),
            sessions: Sessions::default(),
            access: AtomicU32::new(0),
            nand_pins: AtomicU32::new(0),
            page_key: PagePins::default(),
            tickets: LinkTickets::default(),
            throttle: Throttle::default(),
            nand_unlocked: AtomicBool::new(false),
            devices: Roster::default(),
            undo: Mutex::new(()),
            undo_snapshot: Mutex::new(None),
            asides: asides::Asides::default(),
            remote: remote::Remote::default(),
            mirror: mirror::Mirror::default(),
            presses: press::Presses::default(),
            card_reads: Mutex::default(),
            scan: Mutex::default(),
            card_read: Condvar::new(),
            battery: Mutex::default(),
        })
    }

    /// Sets the accept flag poked when part files are abandoned.
    pub(crate) fn set_reap_wake(&self, wake: Option<Weak<AtomicBool>>) {
        *self.reap_wake.locked() = wake;
    }

    pub(super) fn wake_reaper(&self) {
        if let Some(flag) = self.reap_wake.locked().as_ref().and_then(Weak::upgrade) {
            flag.store(true, Ordering::Release);
        }
    }

    /// Holds the undo space for one change at a time.
    pub fn undo_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.undo.locked()
    }

    /// Coordinates active replace set-asides, sweeps and journal saves.
    pub(crate) fn asides(&self) -> &asides::Asides {
        &self.asides
    }

    #[inline(never)]
    pub fn settings(&self) -> Settings {
        *self.settings.read_locked()
    }

    /// Replaces the settings.
    pub fn set_settings(&self, settings: Settings) {
        self.edit_settings(|current| *current = settings);
    }

    /// Edits under the lock; the new settings when changed.
    pub fn edit_settings(&self, edit: impl FnOnce(&mut Settings)) -> Option<Settings> {
        let (before, after) = {
            let mut current = self.settings.write_locked();
            let before = *current;
            edit(&mut current);
            (before, *current)
        };
        if before.nand_access_pin() != after.nand_access_pin() {
            // First: a sign-in judged before then admits nothing.
            self.nand_pins.fetch_add(1, Ordering::AcqRel);
            self.end_nand_sessions();
            self.throttle.forget_nand_proofs();
        }
        if before.is_pin_enabled != after.is_pin_enabled {
            self.forget_page_pins();
            self.move_access();
        }
        if before != after {
            self.settings_stamp.fetch_add(1, Ordering::Relaxed);
        }
        (before != after).then_some(after)
    }

    /// Moves whenever the settings change.
    pub fn settings_stamp(&self) -> u32 {
        self.settings_stamp.load(Ordering::Relaxed)
    }

    /// Edits the settings over the network; the app saves them.
    pub fn change_settings(&self, edit: impl FnOnce(&mut Settings)) {
        self.edit_settings(edit);
        self.unsaved.store(true, Ordering::Release);
    }

    /// True once after the network changed the settings.
    pub fn take_unsaved(&self) -> bool {
        self.unsaved.swap(false, Ordering::AcqRel)
    }

    /// How long the server has run.
    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    /// When the server started.
    pub fn started(&self) -> Instant {
        self.started
    }

    pub fn connections(&self) -> u32 {
        self.connections.load(Ordering::Relaxed)
    }

    pub fn connection_opened(&self) {
        self.connections.fetch_add(1, Ordering::Relaxed);
    }

    pub fn connection_closed(&self) {
        self.connections.fetch_sub(1, Ordering::Relaxed);
    }

    /// Bytes received from every device.
    pub fn received_bytes(&self) -> u64 {
        self.received.get()
    }

    /// Bytes sent to every device.
    pub fn sent_bytes(&self) -> u64 {
        self.sent.get()
    }

    pub fn installs_ok(&self) -> u32 {
        self.installs_ok.load(Ordering::Relaxed)
    }

    pub fn installs_failed(&self) -> u32 {
        self.installs_failed.load(Ordering::Relaxed)
    }

    /// The address the server listens on, while it does.
    pub fn listening(&self) -> Option<String> {
        self.listening.locked().clone()
    }

    pub fn set_listening(&self, address: Option<String>) {
        *self.listening.locked() = address;
    }

    /// Whether a launch, reboot or power off was accepted.
    pub fn is_closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// Starts closing; false when it already was.
    pub fn begin_closing(&self) -> bool {
        !self.closing.swap(true, Ordering::AcqRel)
    }

    /// Takes the closing back after a refusal.
    pub fn reopen(&self) {
        self.closing.store(false, Ordering::Release);
    }

    pub fn note_accepted(&self) {
        self.accepted.store(true, Ordering::Relaxed);
    }

    /// Whether a client ever connected.
    pub fn has_accepted(&self) -> bool {
        self.accepted.load(Ordering::Relaxed)
    }

    pub fn note_heard(&self) {
        self.heard.store(true, Ordering::Relaxed);
    }

    /// Whether a request ever arrived whole.
    pub fn has_heard(&self) -> bool {
        self.heard.load(Ordering::Relaxed)
    }

    /// Drops the NAND cookie and lock; cancels reads inside NAND.
    fn end_nand_sessions(&self) {
        self.sessions.end_all(Realm::Nand);
        self.nand_unlocked.store(false, Ordering::Relaxed);
        let transfers = self.transfers.locked();
        let is_in_nand = |transfer: &&Arc<Transfer>| transfer.job().path().and_then(in_nand).is_some();
        transfers.iter().filter(is_in_nand).for_each(|transfer| transfer.cancel());
    }

    /// Opens console NAND changes when `typed` is the NAND PIN.
    pub fn unlock_nand(&self, typed: &str) -> bool {
        // Held, so a new PIN cannot slip in between.
        let settings = self.settings.read_locked();
        let is_pin = settings.nand_access_pin().is_some_and(|pin| pin.matches(typed));
        if is_pin {
            self.nand_unlocked.store(true, Ordering::Relaxed);
        }
        is_pin
    }

    /// Wrong PINs by address; a server started again keeps them.
    pub(crate) fn throttle(&self) -> &Throttle {
        &self.throttle
    }

    /// Whether the console may change NAND without the PIN.
    pub fn is_nand_unlocked(&self) -> bool {
        self.nand_unlocked.load(Ordering::Relaxed) && self.settings().has_nand_access()
    }

    /// Adds a line that a view shows; others are dropped.
    pub fn log(&self, note: Note) {
        if self.settings.read_locked().wants(note.message.level()) {
            self.log.locked().push(Line::new(now(), note));
        }
    }

    /// Whether a view shows verbose lines, so they are made.
    pub fn wants_verbose(&self) -> bool {
        self.settings.read_locked().wants(Level::Verbose)
    }

    /// Logs why `result` failed, in the line `note` makes.
    pub fn log_err<T>(&self, result: io::Result<T>, note: impl FnOnce(Fault) -> Note) -> Option<T> {
        result.map_err(|error| self.log(note(Fault::of_io(&error)))).ok()
    }

    /// How many lines the log screen shows.
    pub fn log_len(&self) -> usize {
        let level = self.settings().system_log_level();
        self.log.locked().count(level)
    }

    /// Lends `rows` log screen lines from `first`, or the newest.
    pub fn with_log_page<R>(&self, first: Option<usize>, rows: usize, visit: impl FnOnce(LogPage<'_>) -> R) -> R {
        let level = self.settings().system_log_level();
        visit(self.log.locked().page(level, first, rows))
    }

    /// Lends the lines logged after `seq`.
    pub fn with_log_since<R>(&self, seq: u64, visit: impl FnOnce(LogSince<'_>) -> R) -> R {
        visit(self.log.locked().since(seq))
    }

    /// A link to `url` that signs one browser in once.
    pub fn sign_in_link(
        &self,
        url: &str,
        random: impl FnOnce(&mut [u8]) -> io::Result<()>,
        now: Instant,
    ) -> io::Result<SignInLink> {
        let settings = self.settings();
        if !settings.is_pin_enabled {
            return Ok(SignInLink::plain(url));
        }
        let life = settings.link_life;
        Ok(SignInLink::with(url, self.tickets.make(self.access(), life.after(), random, now)?, life))
    }

    /// Ends every link's ticket.
    pub fn end_links(&self) {
        self.tickets.clear();
    }

    /// How long `link` still signs a browser in.
    pub fn link_left(&self, link: &SignInLink, now: Instant) -> Option<Duration> {
        match (link.ticket(), self.settings().is_pin_enabled) {
            (None, false) => Some(Duration::MAX),
            (Some(code), true) => self.tickets.left(self.access(), code, now),
            _ => None,
        }
    }

    /// Whether `code` was live in `judged`; spent either way.
    pub(crate) fn spend_link_ticket(&self, judged: Era, code: &str) -> bool {
        self.tickets.spend(judged.access, code, Instant::now())
    }
}

#[cfg(test)]
mod tests;
