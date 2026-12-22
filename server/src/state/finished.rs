//! Installs and background jobs that finished, for the Done list.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use lang::{Label, Language};

use super::{InstallKind, Job, Kind, State, Transfer, Versions};
use crate::failure::Fault;
use crate::lock::LockExt;
use crate::time;
use crate::version::Version;
use crate::{NAME, VERSION};

mod store;

pub(super) use store::Still;

/// Finished installs and jobs kept for the lists.
pub(super) const FINISHED_KEPT: usize = 32;

/// Finished list with a runtime sequence for at-most-once delivery.
pub(super) struct Ring {
    pub(super) items: VecDeque<Finished>,
    pub(super) next_seq: u64,
    /// Highest job sequence dropped when the ring filled.
    pub(super) evicted_seq: u64,
}

impl Ring {
    pub(super) fn new() -> Ring {
        Ring { items: VecDeque::with_capacity(FINISHED_KEPT), next_seq: 0, evicted_seq: 0 }
    }
}

/// How a background job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobEnd {
    /// Every step went well.
    Done,
    Cancelled,
    /// Cancelled before it began; the fault says why.
    Dropped(Fault),
    /// A step failed; its first fault says why.
    Failed(Fault),
    /// A newer build of the app is out: its version.
    Newer(String),
    /// A downloaded release waits to install.
    Ready,
    /// It went through, yet something after it failed.
    Warned(Fault),
}

/// How an ending reads beside its job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Warning,
    Failure,
    /// Stopped on request.
    Neutral,
}

/// What an install did with a save, the worst last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum SaveNote {
    /// Fresh install, ticket, or title without save data.
    #[default]
    None,
    /// Overwrote an SD title in place; save stayed untouched.
    Kept,
    /// Backed up before delete and restored after install.
    Restored,
    /// Backed up before delete; kept on the SD card.
    BackupKept,
}

impl SaveNote {
    pub fn as_str(self) -> &'static str {
        match self {
            SaveNote::None => "",
            SaveNote::Kept => "kept",
            SaveNote::Restored => "restored",
            SaveNote::BackupKept => "backup_kept",
        }
    }

    pub fn parse(word: &str) -> SaveNote {
        match word {
            "kept" => SaveNote::Kept,
            "restored" => SaveNote::Restored,
            "backup_kept" => SaveNote::BackupKept,
            _ => SaveNote::None,
        }
    }
}

/// A scan or check that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedJob {
    pub job: Job,
    pub done: u64,
    pub total: u64,
    /// Items, not bytes, were counted.
    pub counts_items: bool,
    /// Matches a scan found.
    pub found: u32,
    /// Items it left out.
    pub skipped: u32,
    pub end: JobEnd,
    /// How long it ran.
    pub took: Duration,
    /// The undo entry that brings back what it changed.
    pub undo: Option<u32>,
    /// The device on the other end, when there is one.
    pub peer: Option<IpAddr>,
    /// When it ended, seconds since the epoch.
    pub ended_at: Option<u64>,
    /// Runtime sequence assigned on finish; zero when restored.
    pub seq: u64,
    /// Source and target paths moved or renamed.
    pub moved: Vec<(String, String)>,
    /// Card paths and folder flags removed by a delete job.
    pub deleted: Vec<(String, bool)>,
}

impl FinishedJob {
    /// What `transfer` reached, as it ends by `end`.
    pub fn new(transfer: &Transfer, end: JobEnd) -> FinishedJob {
        FinishedJob {
            job: transfer.job().clone(),
            done: transfer.done(),
            total: transfer.total(),
            counts_items: transfer.counts_items(),
            found: transfer.found(),
            skipped: transfer.skipped(),
            end,
            took: transfer.started().elapsed(),
            undo: transfer.undo(),
            peer: transfer.peer(),
            ended_at: Some(time::now()),
            seq: 0,
            moved: transfer.moves(),
            deleted: transfer.deletes(),
        }
    }

    /// Completed instant change with no running transfer.
    pub fn done(job: Job) -> FinishedJob {
        FinishedJob::done_moved(job, Vec::new())
    }

    /// Completed instant change carrying moved or renamed pairs.
    pub fn done_moved(job: Job, moved: Vec<(String, String)>) -> FinishedJob {
        FinishedJob {
            job,
            done: 0,
            total: 0,
            counts_items: false,
            found: 0,
            skipped: 0,
            end: JobEnd::Done,
            took: Duration::ZERO,
            undo: None,
            peer: None,
            ended_at: Some(time::now()),
            seq: 0,
            moved,
            deleted: Vec::new(),
        }
    }

    /// Whether `done` and `total` are bytes.
    pub fn counts_bytes(&self) -> bool {
        self.job.kind.can_count_bytes() && !self.counts_items
    }

    /// Whether `later` reads on what this download read.
    fn is_read_on_by(&self, later: &FinishedJob) -> bool {
        later.job.kind == Kind::Download && self.job == later.job && self.peer == later.peer
    }

    /// This run with `later`'s bytes and time added.
    fn joined(self, later: FinishedJob) -> FinishedJob {
        FinishedJob {
            done: self.done + later.done,
            total: self.total + later.total,
            took: self.took + later.took,
            ..later
        }
    }

    /// A failed update check only warns.
    pub fn outcome(&self) -> Outcome {
        match self.end {
            JobEnd::Done | JobEnd::Newer(_) | JobEnd::Ready => Outcome::Success,
            JobEnd::Cancelled | JobEnd::Dropped(_) => Outcome::Neutral,
            JobEnd::Warned(_) => Outcome::Warning,
            JobEnd::Failed(_) if self.job.kind == Kind::Check => Outcome::Warning,
            JobEnd::Failed(_) => Outcome::Failure,
        }
    }
}

/// An install that ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinishedInstall {
    pub name: String,
    pub versions: Versions,
    pub size: u64,
    /// Why it did not install; a cancel is one too.
    pub failure: Option<Fault>,
    /// What went wrong after it installed.
    pub warning: Option<Fault>,
    /// How long it ran.
    pub took: Duration,
    /// The device that sent it straight in.
    pub peer: Option<IpAddr>,
    /// DSiWare titles held, when it passed the HOME Menu's room.
    pub dsiware: Option<usize>,
    /// When it ended, seconds since the epoch.
    pub ended_at: Option<u64>,
    /// The package asks for a seed to start.
    pub needs_seed: bool,
    /// What happened to an installed title's save data.
    pub save: SaveNote,
    /// Where a backup stayed on SD when not auto-restored.
    pub save_backup: Option<String>,
}

impl FinishedInstall {
    /// How the install of `name` ended; `failure` says why.
    pub fn new(name: &str, size: u64, took: Duration, failure: Option<Fault>) -> FinishedInstall {
        let versions = Versions::default();
        let (warning, dsiware, ended_at, needs_seed) = (None, None, Some(time::now()), false);
        let (save, save_backup) = (SaveNote::None, None);
        FinishedInstall {
            name: name.into(),
            versions,
            size,
            failure,
            warning,
            took,
            peer: None,
            dsiware,
            ended_at,
            needs_seed,
            save,
            save_backup,
        }
    }

    pub fn is_ok(&self) -> bool {
        self.failure.is_none()
    }

    /// Named by what it did, as its row reads.
    pub fn text(&self, language: Language) -> String {
        let title = self.versions.title(&self.name);
        let label = match self.versions.kind() {
            _ if !self.is_ok() => return title.to_string(),
            InstallKind::Install => Label::JobInstalled,
            InstallKind::Update => Label::JobInstalledUpdate,
            InstallKind::Downgrade => Label::JobInstalledDowngrade,
        };
        language.fill(label, &[title])
    }

    pub fn outcome(&self) -> Outcome {
        match (&self.failure, &self.warning) {
            (None, None) if self.dsiware.is_none() && !self.needs_seed => Outcome::Success,
            (None, _) => Outcome::Warning,
            (Some(fault), _) if fault.is_cancelled() => Outcome::Neutral,
            (Some(_), _) => Outcome::Failure,
        }
    }
}

/// A Done list line: an install or a job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finished {
    Install(FinishedInstall),
    Job(FinishedJob),
}

impl Finished {
    fn as_install(&self) -> Option<&FinishedInstall> {
        if let Finished::Install(install) = self { Some(install) } else { None }
    }

    /// When it ended, seconds since the epoch.
    pub fn ended_at(&self) -> Option<u64> {
        match self {
            Finished::Install(install) => install.ended_at,
            Finished::Job(ended) => ended.ended_at,
        }
    }

    /// Whether `ended` repeats this row's background work.
    fn is_repeated_by(&self, ended: &FinishedJob) -> bool {
        ended.job.kind.repeats() && matches!(self, Finished::Job(earlier) if earlier.job == ended.job)
    }
}

/// The finished list as it stood.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub stamp: u32,
    /// Highest job sequence dropped when the ring filled.
    pub evicted_seq: u64,
    /// Oldest first.
    pub items: Vec<Finished>,
}

/// What an update leaves for the version it installs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateNote {
    /// The open tab's name; its place in older notes.
    pub tab: String,
    /// The version replaced; none in the oldest notes.
    pub from: Option<String>,
    /// The package's bytes; zero in older notes.
    pub size: u64,
    /// How long the install ran.
    pub took: Duration,
    /// The device that sent the package.
    pub peer: Option<IpAddr>,
}

impl UpdateNote {
    /// The note this version leaves, with its update's facts.
    pub fn leaving(tab: &str, install: Option<&FinishedInstall>) -> UpdateNote {
        UpdateNote {
            tab: tab.to_string(),
            from: Some(VERSION.into()),
            size: install.map_or(0, |install| install.size),
            took: install.map_or_default(|install| install.took),
            peer: install.and_then(|install| install.peer),
        }
    }

    /// Tab, version, bytes, milliseconds and sender, a line each.
    pub fn parse(text: &str) -> UpdateNote {
        let mut lines = text.lines().map(str::trim);
        let mut next = || lines.next().filter(|line| !line.is_empty());
        let tab = next().unwrap_or_default().to_string();
        let from = next().map(str::to_string);
        let size = next().and_then(|line| line.parse().ok()).unwrap_or(0);
        let took = Duration::from_millis(next().and_then(|line| line.parse().ok()).unwrap_or(0));
        let peer = next().and_then(|line| line.parse().ok());
        UpdateNote { tab, from, size, took, peer }
    }

    /// The note as `parse` reads it.
    pub fn text(&self) -> String {
        let (from, peer) = (self.from.as_deref().unwrap_or_default(), self.peer.map_or_default(|ip| ip.to_string()));
        format!("{}\n{from}\n{}\n{}\n{peer}\n", self.tab, self.size, self.took.as_millis())
    }

    /// The update as the Done list shows it.
    pub fn install(&self) -> FinishedInstall {
        let from = self.from.as_deref().and_then(Version::parse);
        let versions = Versions { from, to: Version::parse(VERSION), ..Versions::default() };
        FinishedInstall { versions, peer: self.peer, ..FinishedInstall::new(NAME, self.size, self.took, None) }
    }
}

/// A download joins the newest one when it reads on.
fn merged(finished: &mut VecDeque<Finished>, ended: FinishedJob) -> FinishedJob {
    let is_download = |item: &Finished| matches!(item, Finished::Job(job) if job.job.kind == Kind::Download);
    let newest = finished.iter().rposition(is_download);
    let is_read_on = |at: &usize| matches!(&finished[*at], Finished::Job(earlier) if earlier.is_read_on_by(&ended));
    match newest.filter(is_read_on).and_then(|at| finished.remove(at)) {
        Some(Finished::Job(earlier)) => earlier.joined(ended),
        _ => ended,
    }
}

/// Adds `item`, dropping the oldest when full.
fn keep(ring: &mut Ring, item: Finished) {
    if ring.items.len() == FINISHED_KEPT
        && let Some(Finished::Job(dropped)) = ring.items.pop_front()
    {
        ring.evicted_seq = ring.evicted_seq.max(dropped.seq);
    }
    ring.items.push_back(item);
}

impl State {
    /// Lists an install; every install keeps its own row.
    pub fn finish_install(&self, install: FinishedInstall) {
        let counter = if install.is_ok() { &self.installs_ok } else { &self.installs_failed };
        counter.fetch_add(1, Ordering::Relaxed);
        self.count_end(Kind::Install, install.outcome());
        let mut finished = self.finished.locked();
        keep(&mut finished, Finished::Install(install));
        self.finished_stamp.fetch_add(1, Ordering::Relaxed);
    }

    /// Lists an ended job; repeating work replaces its last run.
    pub fn finish_job(&self, mut job: FinishedJob) {
        self.count_end(job.job.kind, job.outcome());
        let mut finished = self.finished.locked();
        finished.next_seq += 1;
        job.seq = finished.next_seq;
        finished.items.retain(|item| !item.is_repeated_by(&job));
        let job = merged(&mut finished.items, job);
        keep(&mut finished, Finished::Job(job));
        self.finished_stamp.fetch_add(1, Ordering::Relaxed);
    }

    /// Jobs whose undo entries left stop offering them.
    #[inline(never)]
    pub fn forget_undo(&self, ids: &[u32]) {
        let mut finished = self.finished.locked();
        let is_changed = finished.items.iter_mut().fold(false, |is_changed, item| match item {
            Finished::Job(job) if job.undo.is_some_and(|id| ids.contains(&id)) => {
                job.undo = None;
                true
            }
            _ => is_changed,
        });
        if is_changed {
            self.finished_stamp.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Moves whenever the finished list changes.
    pub fn finished_stamp(&self) -> u32 {
        self.finished_stamp.load(Ordering::Relaxed)
    }

    /// Installs and jobs that finished, oldest first.
    pub fn finished(&self) -> Vec<Finished> {
        self.finished.locked().items.iter().cloned().collect()
    }

    /// The finished list and its stamp, when changed since `seen`.
    pub fn finished_since(&self, seen: Option<u32>) -> Option<Snapshot> {
        let finished = self.finished.locked();
        let stamp = self.finished_stamp.load(Ordering::Relaxed);
        (seen != Some(stamp)).then(|| Snapshot {
            stamp,
            evicted_seq: finished.evicted_seq,
            items: finished.items.iter().cloned().collect(),
        })
    }

    /// Finished installs, oldest first.
    pub fn finished_installs(&self) -> Vec<FinishedInstall> {
        self.finished.locked().items.iter().filter_map(Finished::as_install).cloned().collect()
    }

    /// Lists the update restarted from; counts its sender's bytes.
    pub fn resume_update(&self, note: &UpdateNote) {
        let mut update = note.install();
        // The run before kept its own row of this update.
        let is_same = |item: &Finished| {
            let install = item.as_install();
            install.is_some_and(|earlier| {
                earlier.is_ok() && earlier.versions.to.is_some() && earlier.versions.to == update.versions.to
            })
        };
        let mut finished = self.finished.locked();
        if let Some(at) = finished.items.iter().rposition(is_same)
            && let Some(Finished::Install(earlier)) = finished.items.remove(at)
        {
            update.ended_at = earlier.ended_at.or(update.ended_at);
        }
        drop(finished);
        self.finish_install(update);
        if let Some(peer) = note.peer {
            self.seen(peer);
            self.received(Some(peer), note.size);
        }
    }
}

#[cfg(test)]
mod tests;
