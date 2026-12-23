//! Running transfers and jobs, and their sizes as text.

mod figures;

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use figures::{Figures, LARGE_TRANSFER_BYTES, detail_size, human};

use super::eta::Eta;
use super::{Active, Counter, Job, Kind, Reach, State, Subject, Versions};
use crate::lock::LockExt;
use crate::period::RATED_AFTER;

/// Where a listed job stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Queued behind the running install or a long job.
    Waiting,
    Running,
    /// Cancelled: ending its step, removing half-made output.
    Stopping,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Waiting => "waiting",
            Phase::Running => "running",
            Phase::Stopping => "stopping",
        }
    }
}

pub struct Transfer {
    id: u32,
    job: Job,
    /// An install's versions; none for other jobs.
    versions: Mutex<Versions>,
    done: Counter,
    /// Zero when unknown.
    total: Counter,
    /// Bytes already held before this transfer started.
    base: u64,
    started: Instant,
    pub(super) eta: Mutex<Eta>,
    cancel: AtomicBool,
    /// Microseconds spent writing to the card or AM.
    writing: Counter,
    /// The device on the other end, when there is one.
    peer: Option<IpAddr>,
    /// Counts items, as moves and deletes do.
    counts_items: AtomicBool,
    /// Matches a scan found so far.
    found: AtomicU32,
    /// Items left out, such as NAND titles without a date.
    skipped: AtomicU32,
    /// Files and folders, counted beside the bytes.
    items: Items,
    /// Other card work waits until it ends.
    is_long: AtomicBool,
    /// Waits behind a long job; nothing runs yet.
    is_queued: bool,
    /// Paused, waiting for its sender to resume it.
    is_held: AtomicBool,
    /// A link's connection broke; it is asked again.
    is_reconnecting: AtomicBool,
    /// Cancelled by its own Cancel, not with others.
    is_cancelled_alone: AtomicBool,
    /// A link's download kept on the card: Cancel deletes it.
    holds_part: AtomicBool,
    /// Still downloading that part, not yet installing it.
    fills_part: AtomicBool,
    /// The package asks for a seed to start.
    needs_seed: AtomicBool,
    /// Its script waits for a person's answer.
    pub(super) is_asking: AtomicBool,
    /// DSiWare titles held past 40; zero for none.
    dsiware: AtomicU32,
    /// The undo entry of what it changed; zero for none.
    undo: AtomicU32,
    /// Who may cancel it.
    reach: Reach,
    /// Source and target paths moved or renamed.
    moved: Mutex<Vec<(String, String)>>,
    /// Card paths and folder flags removed by a delete job.
    deleted: Mutex<Vec<(String, bool)>>,
}

/// Files and folders done, of all a job will do.
#[derive(Debug, Default)]
struct Items {
    done: Counter,
    total: Counter,
    /// Folders count among them.
    has_folders: AtomicBool,
}

impl Transfer {
    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn job(&self) -> &Job {
        &self.job
    }

    pub fn versions(&self) -> Versions {
        *self.versions.locked()
    }

    /// An install's versions, once its package tells them.
    pub fn set_versions(&self, versions: Versions) {
        *self.versions.locked() = versions;
    }

    pub fn peer(&self) -> Option<IpAddr> {
        self.peer
    }

    pub fn started(&self) -> Instant {
        self.started
    }

    pub fn base(&self) -> u64 {
        self.base
    }

    pub fn is_held(&self) -> bool {
        self.is_held.load(Ordering::Relaxed)
    }

    pub(super) fn set_held(&self, is_held: bool) {
        self.is_held.store(is_held, Ordering::Relaxed);
    }

    pub fn is_reconnecting(&self) -> bool {
        self.is_reconnecting.load(Ordering::Relaxed)
    }

    pub fn set_reconnecting(&self, is_reconnecting: bool) {
        self.is_reconnecting.store(is_reconnecting, Ordering::Relaxed);
    }

    pub(super) fn set_done(&self, done: u64) {
        self.done.set(done);
    }

    /// Adds `n` bytes or steps to what is done.
    pub fn add(&self, n: usize) {
        self.add_done(n as u64);
    }

    pub fn add_done(&self, n: u64) {
        self.done.add(n);
    }

    /// Marks everything counted as done.
    pub fn complete(&self) {
        self.done.set(self.total());
    }

    pub fn done(&self) -> u64 {
        self.done.get()
    }

    /// Zero when unknown.
    pub fn total(&self) -> u64 {
        self.total.get()
    }

    pub fn add_total(&self, n: u64) {
        self.total.add(n);
    }

    pub fn set_total(&self, total: u64) {
        self.total.set(total);
    }

    /// Bytes and steps done, of the total.
    pub fn progress(&self) -> (u64, u64) {
        (self.done(), self.total())
    }

    /// Asks the work to stop.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// Cancels it alone: a link's kept download goes too.
    pub fn cancel_alone(&self) {
        self.is_cancelled_alone.store(true, Ordering::Relaxed);
        self.cancel();
    }

    pub fn is_cancelled_alone(&self) -> bool {
        self.is_cancelled_alone.load(Ordering::Relaxed)
    }

    /// Marks a kept download row; `fills` while downloading.
    pub fn mark_part(&self, fills: bool) {
        self.holds_part.store(true, Ordering::Relaxed);
        self.fills_part.store(fills, Ordering::Relaxed);
    }

    pub fn holds_part(&self) -> bool {
        self.holds_part.load(Ordering::Relaxed)
    }

    pub fn fills_part(&self) -> bool {
        self.fills_part.load(Ordering::Relaxed)
    }

    /// Whether the installing package asks for a seed.
    pub fn needs_seed(&self) -> bool {
        self.needs_seed.load(Ordering::Relaxed)
    }

    pub fn set_needs_seed(&self, needs_seed: bool) {
        self.needs_seed.store(needs_seed, Ordering::Relaxed);
    }

    /// DSiWare titles held once installed, when past the room.
    pub fn dsiware(&self) -> Option<usize> {
        Some(self.dsiware.load(Ordering::Relaxed) as usize).filter(|held| *held != 0)
    }

    pub fn set_dsiware(&self, held: Option<usize>) {
        self.dsiware.store(held.and_then(|n| u32::try_from(n).ok()).unwrap_or(0), Ordering::Relaxed);
    }

    /// Takes over `from`'s cancel, as the job's next row.
    pub fn carry_cancel(&self, from: &Transfer) {
        if !from.is_cancelled() {
            return;
        }
        if from.is_cancelled_alone() { self.cancel_alone() } else { self.cancel() }
    }

    /// Adds time spent writing to the card or AM.
    pub fn add_writing(&self, spent: Duration) {
        self.writing.add(u64::try_from(spent.as_micros()).unwrap_or(u64::MAX));
    }

    /// Microseconds spent writing so far.
    pub fn writing_micros(&self) -> u64 {
        self.writing.get()
    }

    /// Whether items, not bytes, tell how far it is.
    pub fn counts_items(&self) -> bool {
        self.counts_items.load(Ordering::Relaxed)
    }

    /// Whether `done` and `total` are bytes.
    pub fn counts_bytes(&self) -> bool {
        self.job.kind.can_count_bytes() && !self.counts_items()
    }

    pub fn set_counts_items(&self, counts_items: bool) {
        self.counts_items.store(counts_items, Ordering::Relaxed);
    }

    pub fn found(&self) -> u32 {
        self.found.load(Ordering::Relaxed)
    }

    pub fn found_one(&self) {
        self.found.fetch_add(1, Ordering::Relaxed);
    }

    pub fn skipped(&self) -> u32 {
        self.skipped.load(Ordering::Relaxed)
    }

    pub fn skipped_one(&self) {
        self.skipped.fetch_add(1, Ordering::Relaxed);
    }

    /// Files and folders done.
    pub fn items_done(&self) -> u64 {
        self.items.done.get()
    }

    pub fn item_done(&self) {
        self.items.done.add(1);
    }

    pub fn items_total(&self) -> u64 {
        self.items.total.get()
    }

    /// Sets how many items there are, and whether folders count.
    pub fn set_items(&self, total: u64, has_folders: bool) {
        self.items.total.set(total);
        self.items.has_folders.store(has_folders, Ordering::Relaxed);
    }

    pub fn has_folders(&self) -> bool {
        self.items.has_folders.load(Ordering::Relaxed)
    }

    pub fn is_long(&self) -> bool {
        self.is_long.load(Ordering::Relaxed)
    }

    pub fn set_long(&self, is_long: bool) {
        self.is_long.store(is_long, Ordering::Relaxed);
    }

    /// Whether it waits behind a long job.
    pub fn is_queued(&self) -> bool {
        self.is_queued
    }

    /// Whether only the console may cancel it.
    pub fn is_console_only(&self) -> bool {
        self.reach == Reach::Console
    }

    /// The undo entry that brings back what it changed.
    pub fn undo(&self) -> Option<u32> {
        Some(self.undo.load(Ordering::Relaxed)).filter(|id| *id != 0)
    }

    pub fn set_undo(&self, id: u32) {
        self.undo.store(id, Ordering::Relaxed);
    }

    /// Notes one completed rename or move pair.
    pub fn record_move(&self, from: impl Into<String>, to: impl Into<String>) {
        self.moved.locked().push((from.into(), to.into()));
    }

    /// Completed rename or move pairs recorded during this job.
    pub fn moves(&self) -> Vec<(String, String)> {
        self.moved.locked().clone()
    }

    /// Notes one completed card path deletion.
    pub fn record_delete(&self, path: impl Into<String>, is_folder: bool) {
        self.deleted.locked().push((path.into(), is_folder));
    }

    /// Completed card path deletions recorded during this job.
    pub fn deletes(&self) -> Vec<(String, bool)> {
        self.deleted.locked().clone()
    }

    /// Whether stopping it now would cut a write short.
    pub fn writes(&self) -> bool {
        let kind = self.job.kind;
        !self.is_queued
            && !self.is_held()
            && (matches!(kind, Kind::Install | Kind::Queued | Kind::Upload | Kind::Replace) || kind.is_file_work())
    }

    /// A cancelled job stays listed, stopping, until cleaned up.
    pub fn phase(&self) -> Phase {
        match self.job.kind {
            _ if self.is_cancelled() => Phase::Stopping,
            _ if self.is_queued || self.is_held() => Phase::Waiting,
            Kind::Queued => Phase::Waiting,
            _ => Phase::Running,
        }
    }

    /// Average bytes per second of this transfer.
    pub fn rate(&self) -> u64 {
        let moved = self.done.get().saturating_sub(self.base);
        (moved as f64 / self.started.elapsed().as_secs_f64().max(0.001)) as u64
    }

    /// Size and average speed, as the log shows them.
    pub fn figures(&self) -> Figures {
        let bytes = self.done.get();
        if self.started.elapsed() < RATED_AFTER || bytes.saturating_sub(self.base) < LARGE_TRANSFER_BYTES {
            return Figures { bytes, rate: None, busy: None };
        }
        let busy = self.writing.get() as f64 / 1e6 / self.started.elapsed().as_secs_f64();
        let busy = (busy > 0.0).then(|| (busy * 100.0).min(100.0).round() as u8);
        Figures { bytes, rate: Some(self.rate()), busy }
    }
}

impl State {
    /// Starts installing the package `name` between `versions`.
    pub fn begin_install(self: &Arc<Self>, peer: Option<IpAddr>, name: &str, total: u64, versions: Versions) -> Active {
        let job = Job::new(Kind::Install, Subject::Name(name.into()));
        // The installer records how it ends.
        self.list(
            Transfer { versions: Mutex::new(versions), ..self.transfer(peer, job, total, 0, Reach::Anywhere) },
            false,
        )
    }

    /// Starts a link's install that holds `held` bytes already.
    pub fn begin_resumed(self: &Arc<Self>, name: &str, total: u64, held: u64) -> Active {
        let job = Job::new(Kind::Install, Subject::Name(name.into()));
        let active = self.list(self.transfer(None, job, total, held, Reach::Anywhere), false);
        active.transfer.mark_part(true);
        active
    }

    /// Lists work waiting behind a long job.
    pub fn queue(self: &Arc<Self>, job: Job, reach: Reach) -> Active {
        self.list(Transfer { is_queued: true, ..self.transfer(None, job, 0, 0, reach) }, true)
    }

    pub(super) fn transfer(&self, peer: Option<IpAddr>, job: Job, total: u64, base: u64, reach: Reach) -> Transfer {
        Transfer {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            job,
            versions: Mutex::default(),
            done: Counter::new(base),
            total: Counter::new(total),
            base,
            started: Instant::now(),
            eta: Mutex::default(),
            cancel: AtomicBool::new(false),
            writing: Counter::new(0),
            peer,
            counts_items: AtomicBool::new(false),
            found: AtomicU32::new(0),
            skipped: AtomicU32::new(0),
            items: Items::default(),
            is_long: AtomicBool::new(false),
            is_queued: false,
            is_held: AtomicBool::new(false),
            is_reconnecting: AtomicBool::new(false),
            is_cancelled_alone: AtomicBool::new(false),
            holds_part: AtomicBool::new(false),
            fills_part: AtomicBool::new(false),
            needs_seed: AtomicBool::new(false),
            is_asking: AtomicBool::new(false),
            dsiware: AtomicU32::new(0),
            undo: AtomicU32::new(0),
            reach,
            moved: Mutex::default(),
            deleted: Mutex::default(),
        }
    }

    /// The running job other card work waits for.
    pub fn long_job(&self) -> Option<Arc<Transfer>> {
        self.transfers.locked().iter().find(|transfer| transfer.is_long()).cloned()
    }

    /// A copy of the list, to keep or to send.
    pub fn transfers(&self) -> Vec<Arc<Transfer>> {
        self.end_stale_held(Instant::now());
        self.transfers.locked().clone()
    }

    pub fn transfer_count(&self) -> usize {
        self.end_stale_held(Instant::now());
        self.transfers.locked().len()
    }

    /// Lends the running transfers; `visit` holds the list's lock.
    pub fn with_transfers<R>(&self, visit: impl FnOnce(&[Arc<Transfer>]) -> R) -> R {
        self.end_stale_held(Instant::now());
        visit(&self.transfers.locked())
    }

    pub fn is_installing(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| matches!(transfer.job.kind, Kind::Install | Kind::Queued))
    }

    /// Whether a job installs or removes titles, or waits to.
    pub fn is_changing_titles(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| transfer.job.changes_titles())
    }

    /// Whether the unused tickets' sweep runs.
    pub fn is_removing_tickets(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| transfer.job.removes_tickets())
    }

    /// Whether leaving now would cut a write short.
    pub fn is_writing(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| transfer.writes())
    }

    /// The same once closing, which starts no waiting install.
    pub fn is_writing_past_queue(&self) -> bool {
        self.transfers.locked().iter().any(|transfer| transfer.writes() && transfer.job.kind != Kind::Queued)
    }
}
