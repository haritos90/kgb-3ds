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
mod asking;
mod cancel;
mod card_reads;
mod claims;
mod clocks;
mod counter;
mod devices;
mod eta;
mod extensions;
mod finished;
mod job;
mod journal;
mod link_tickets;
mod mirror;
mod nand_lock;
mod pins;
mod press;
mod programs;
mod queue;
mod remote;
mod rooms;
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
pub use claims::{Claimed, UploadAsk, UploadClaim, UploadTag, install_claim_key};
use claims::{Claims, PartList};
pub use counter::Counter;
use devices::Roster;
pub use devices::{Device, Heard};
pub use eta::{Countdown, Jump, TimeLeft};
pub use finished::{Finished, FinishedInstall, FinishedJob, JobEnd, Listed, Outcome, SaveNote, Snapshot, UpdateNote};
pub use job::{Checks, Job, Kind, Subject, running};
use journal::Journal;
pub use journal::{Line, LogPage, LogSince, Note, SAVED_HEADER, Shown};
pub(crate) use link_tickets::LINK_TICKET_QUERY;
use link_tickets::LinkTickets;
pub use link_tickets::SignInLink;
pub use mirror::{Ask, Due, MOST_WATCHERS, Watch};
use nand_lock::NandLock;
use pins::Pins;
pub use pins::ShownPin;
pub(crate) use pins::Typed;
pub use press::{MOST_PRESS_BYTES, MOST_PRESS_LINES, PageKey, Press, STICK_REACH, TOUCH_HEIGHT, TOUCH_WIDTH};
use programs::Programs;
pub use queue::Queue;
pub use remote::Leave;
pub(crate) use rooms::{Rooms, Short};
pub use scans::ScanPass;
use sessions::Sessions;
pub(crate) use sessions::{Era, Realm};
use throttle::Throttle;
pub(crate) use throttle::{Proven, Refused, Struck};
pub use transfers::{Figures, LARGE_TRANSFER_BYTES, Phase, Transfer, detail_size, human};
pub use undo::UndoSummary;
pub use unfinished::Unfinished;
pub use versions::{InstallKind, Versions, VersionsOf};
pub use weight::Weight;
pub use work::Ended;

pub const LOG_LINES: usize = 2048;
/// Most bytes the log's lines hold beside its ring.
pub const LOG_BYTES: usize = 256 * 1024;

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
    /// Clients that stayed connected and silent.
    unheard: AtomicU32,
    /// Bytes of a client arrived: the sockets can receive.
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
    /// The kept list of part files on the card.
    part_list: PartList,
    /// Server accept flag poked when part files are abandoned.
    reap_wake: Mutex<Option<Weak<AtomicBool>>>,
    sessions: Sessions,
    /// Moves when PIN access starts again: sessions and tickets end.
    access: AtomicU32,
    /// Moves with NAND access: NAND proofs and sessions end.
    nand_access: AtomicU32,
    pins: Pins,
    programs: Mutex<Programs>,
    tickets: LinkTickets,
    /// Wrong PINs by address, for the whole app run.
    throttle: Throttle,
    nand_lock: NandLock,
    #[cfg(not(target_os = "horizon"))]
    held_clock: Mutex<Option<Instant>>,
    /// When both clocks last agreed.
    agreed: Mutex<clocks::Moment>,
    devices: Roster,
    /// Held while undo changes; entries from its id on stay.
    undo: Mutex<Option<u32>>,
    undo_snapshot: Mutex<Option<Arc<[UndoSummary]>>>,
    /// Card room that running jobs count on; locked after `undo`.
    rooms: Mutex<Rooms>,
    /// Locked after `undo` and before `rooms`.
    making: Mutex<()>,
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
    extensions: extensions::Extensions,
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
            unheard: AtomicU32::new(0),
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
            part_list: PartList::default(),
            reap_wake: Mutex::default(),
            sessions: Sessions::default(),
            access: AtomicU32::new(0),
            nand_access: AtomicU32::new(0),
            pins: Pins::default(),
            programs: Mutex::default(),
            tickets: LinkTickets::default(),
            throttle: Throttle::default(),
            nand_lock: NandLock::default(),
            #[cfg(not(target_os = "horizon"))]
            held_clock: Mutex::default(),
            agreed: Mutex::new(clocks::Moment::new(Instant::now(), now())),
            devices: Roster::default(),
            undo: Mutex::default(),
            undo_snapshot: Mutex::new(None),
            rooms: Mutex::default(),
            making: Mutex::default(),
            asides: asides::Asides::default(),
            remote: remote::Remote::default(),
            mirror: mirror::Mirror::default(),
            presses: press::Presses::default(),
            card_reads: Mutex::default(),
            scan: Mutex::default(),
            card_read: Condvar::new(),
            battery: Mutex::default(),
            extensions: extensions::Extensions::default(),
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
    pub fn undo_lock(&self) -> std::sync::MutexGuard<'_, Option<u32>> {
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
        if before.has_nand_access() != after.has_nand_access() {
            self.spend_pins(Realm::Nand);
            // Then: a sign-in judged before now admits nothing.
            self.nand_access.fetch_add(1, Ordering::AcqRel);
            self.end_nand_sessions();
            self.throttle.forget_nand_proofs();
        }
        if before.is_pin_enabled != after.is_pin_enabled {
            self.forget_page_pins();
            // A NAND PIN still taken would sign in anew.
            self.spend_pins(Realm::Nand);
            self.move_access();
        }
        if before != after {
            self.settings_stamp.fetch_add(1, Ordering::Relaxed);
        }
        (before != after).then_some(after)
    }

    /// Moves whenever NAND access goes on or off.
    pub fn nand_turn(&self) -> u32 {
        self.nand_access.load(Ordering::Acquire)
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

    pub fn note_unheard(&self) {
        self.unheard.fetch_add(1, Ordering::Relaxed);
    }

    /// Clients that proved silent since last asked.
    pub fn take_unheard(&self) -> u32 {
        self.unheard.swap(0, Ordering::Relaxed)
    }

    pub fn note_heard(&self) {
        self.heard.store(true, Ordering::Relaxed);
    }

    /// Whether bytes of a client arrived since last asked.
    pub fn take_heard(&self) -> bool {
        self.heard.swap(false, Ordering::Relaxed)
    }

    /// Drops the NAND cookie and lock; cancels reads inside NAND.
    fn end_nand_sessions(&self) {
        self.sessions.end_all(Realm::Nand);
        self.nand_lock.shut();
        self.cancel_nand_reads();
    }

    /// Cancels the listed ones; `check_nand` ends every other.
    fn cancel_nand_reads(&self) {
        let transfers = self.transfers.locked();
        let is_in_nand = |transfer: &&Arc<Transfer>| transfer.job().path().and_then(in_nand).is_some();
        transfers.iter().filter(is_in_nand).for_each(|transfer| transfer.cancel());
    }

    /// Wrong PINs by address; a server started again keeps them.
    pub(crate) fn throttle(&self) -> &Throttle {
        &self.throttle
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
