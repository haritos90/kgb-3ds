//! Copy, move and delete as cancellable jobs.

mod asides;
mod copying;
mod details;
mod erase;
mod listing;
mod placing;
mod removal;
mod replacing;
#[cfg(test)]
pub(crate) mod tripwire;

use crate::failure::{Failure, Fault};
use std::io;
use std::net::IpAddr;
use std::ops::Add;
use std::sync::Arc;

use crate::card;
pub use crate::card::BESIDE_FROM;
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::state::{self, Active, JobEnd, Kind, Note, Reach, State, Subject, Transfer, UploadClaim};
use crate::storage::{self as storages, Clashes, OnClash};
use crate::undo::{self, Cluster, Item, Room};

use self::placing::{Placed, Placing};
use self::removal::Remover;

/// Room a copy leaves free on its target.
pub(crate) const FREE_RESERVE_BYTES: u64 = 4 << 20;

pub use self::asides::recover;
pub use self::copying::crosses;
pub(crate) use self::copying::{Ends, clear_spare, copy, copy_contents, copy_over, merge, move_across};
pub use self::details::{
    Ask, Detail, DetailRead, Details, Recent, Wanted, read as read_details,
    read_cancellable as read_details_cancellable,
};
pub use self::erase::{estimate, is_long};
pub use self::listing::{Listed, Progress, Request, list};
pub(crate) use self::replacing::{Arrival, Replacing, note, replace};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Copy,
    Move,
    Delete,
}

impl Job {
    pub fn kind(self) -> Kind {
        match self {
            Job::Copy => Kind::Copy,
            Job::Move => Kind::Move,
            Job::Delete => Kind::Delete,
        }
    }

    /// The line logged when one of its items fails.
    fn item_failed(self) -> fn(&str, Fault) -> Note {
        match self {
            Job::Copy => Note::copy_item_failed,
            Job::Move => Note::move_item_failed,
            Job::Delete => Note::delete_item_failed,
        }
    }

    /// Its line when the target lacks room; deletes need none.
    fn no_room(self) -> Option<fn(Subject, u64, u64) -> Note> {
        match self {
            Job::Copy => Some(Note::copy_no_room),
            Job::Move => Some(Note::move_no_room),
            Job::Delete => None,
        }
    }
}

/// What a file or a folder's contents add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Weight {
    pub bytes: u64,
    /// Files and folders inside; a lone file counts as one.
    pub items: u64,
}

impl Add for Weight {
    type Output = Weight;
    fn add(self, other: Weight) -> Weight {
        Weight { bytes: self.bytes.saturating_add(other.bytes), items: self.items.saturating_add(other.items) }
    }
}

/// Hears a file's size, or none of a folder.
type Heard<'a> = &'a mut dyn FnMut(Option<u64>);

fn weigh(fs: &dyn Fs, state: &State, path: &str, transfer: &Transfer) -> Weight {
    weigh_each(fs, state, path, transfer, &mut |_| {})
}

/// Stops early once `transfer` is cancelled.
fn weigh_each(fs: &dyn Fs, state: &State, path: &str, transfer: &Transfer, heard: Heard<'_>) -> Weight {
    match fs.stat(path) {
        Ok(entry) if entry.is_folder => {
            heard(None);
            weigh_folder(fs, state, path, transfer, heard)
        }
        Ok(entry) => {
            heard(Some(entry.size));
            Weight { bytes: entry.size, items: 1 }
        }
        Err(_) => Weight::default(),
    }
}

fn weigh_folder(fs: &dyn Fs, state: &State, path: &str, transfer: &Transfer, heard: Heard<'_>) -> Weight {
    let mut children = Vec::new();
    let listed = fs.list(path, &mut |entry| {
        children.push(entry);
        !transfer.is_cancelled()
    });
    state.log_err(listed, |cause| Note::list_failed(path, cause));
    let each = |entry: &Entry| {
        heard((!entry.is_folder).then_some(entry.size));
        if entry.is_folder {
            weigh_folder(fs, state, &paths::join(path, &entry.name), transfer, heard) + Weight { bytes: 0, items: 1 }
        } else {
            Weight { bytes: entry.size, items: 1 }
        }
    };
    children.iter().map(each).fold(Weight::default(), Add::add)
}

pub(crate) fn weigh_all<'a>(
    fs: &dyn Fs,
    state: &State,
    sources: impl Iterator<Item = &'a String>,
    transfer: &Transfer,
) -> Weight {
    sources.map(|text| weigh(fs, state, text, transfer)).fold(Weight::default(), Add::add)
}

/// Weighs `sources`, and what their copies take, folders too.
pub(crate) fn weigh_copies<'a>(
    fs: &dyn Fs,
    state: &State,
    sources: impl Iterator<Item = &'a String>,
    transfer: &Transfer,
    cluster: Cluster,
) -> (Weight, u64) {
    let mut held = 0_u64;
    let mut heard = |size| held = held.saturating_add(cluster.all(&mut [size].into_iter()));
    let weight =
        sources.map(|text| weigh_each(fs, state, text, transfer, &mut heard)).fold(Weight::default(), Add::add);
    (weight, held)
}

/// Adding up `sources`, as the job list shows it.
pub fn measure_job(sources: &[String]) -> state::Job {
    state::Job::new(Kind::Measure, Subject::of(sources))
}

/// Adds up `sources` as a job; none when cancelled.
pub fn measure(fs: &dyn Fs, state: &Arc<State>, sources: &[String]) -> Option<Weight> {
    let active = state.begin(measure_job(sources), 0, Reach::Anywhere);
    let weight = weigh_all(fs, state, sources.iter(), &active.transfer);
    if active.transfer.is_cancelled() {
        return None;
    }
    state.log(Note::size_measured(Subject::of(sources), weight.bytes, weight.items));
    active.end(JobEnd::Done);
    Some(weight)
}

/// Copies `source` into `folder`, returning how the job ended.
#[inline(never)]
#[optimize(size)]
pub fn copy_into_checked(fs: &dyn Fs, state: &Arc<State>, source: &str, folder: &str, reach: Reach) -> JobEnd {
    if let Err(error) = card::ensure_dirs(fs, folder) {
        state.log(Note::create_failed(folder, &error));
        return JobEnd::Failed(Fault::of_io(&error));
    }
    let sources = [source.to_string()];
    run_as(begin(state, Job::Copy, &sources, reach), fs, state, Job::Copy, &sources, folder, OnClash::Fail)
}

/// Copies `source` into `folder`, made when missing, as a job.
pub fn copy_into(fs: &dyn Fs, state: &Arc<State>, source: &str, folder: &str, reach: Reach) {
    copy_into_checked(fs, state, source, folder, reach);
}

/// `job` on `sources`, as the job list shows it.
pub fn job(job: Job, sources: &[String]) -> state::Job {
    state::Job::new(job.kind(), Subject::of(sources))
}

/// Starts `job` as a transfer, named for its sources.
pub fn begin(state: &Arc<State>, job: Job, sources: &[String], reach: Reach) -> Active {
    state.begin(self::job(job, sources), 0, reach)
}

/// Starts a client's file job, listed unless `is_listed` is false.
pub(crate) fn begin_for(state: &Arc<State>, peer: IpAddr, kind: Kind, path: &str, is_listed: bool) -> Active {
    let begin = if is_listed { State::begin_from } else { State::begin_unlisted };
    begin(state, peer, state::Job::new(kind, Subject::Path(path.into())), 0, 0)
}

/// Deletes `path`, into the undo space on `card` if given.
pub(crate) fn delete(
    fs: &dyn Fs,
    card: Option<&dyn Fs>,
    state: &State,
    path: &str,
    transfer: &Transfer,
) -> io::Result<()> {
    let mut remover = Remover::new(fs, card, state, &[path.to_string()], transfer);
    let removed = remover.remove(0, path);
    if let Ok(is_folder) = removed {
        transfer.record_delete(path, is_folder);
    }
    remover.close();
    removed.map(|_| ())
}

/// Renames `from` to `to`, holding both against uploads.
pub fn rename(fs: &dyn Fs, state: &Arc<State>, from: &str, to: &str) -> io::Result<()> {
    let _held = hold_move(state, from, to)?;
    fs.rename(from, to)
}

/// Holds both ends of a move; a respelled name once.
pub(crate) fn hold_move(state: &Arc<State>, from: &str, to: &str) -> io::Result<(UploadClaim, Option<UploadClaim>)> {
    let source = (!paths::is_same(from, to)).then(|| hold(state, from)).transpose()?;
    Ok((hold(state, to)?, source))
}

/// Holds `path` against uploads while a job changes it.
pub(crate) fn hold(state: &Arc<State>, path: &str) -> io::Result<UploadClaim> {
    // A start-up sweep claims paths too; this waits for it.
    state.asides().enter_active(path);
    let claim = state.claim(path, None, false);
    state.asides().leave_active(path);
    claim.ok_or_else(|| Failure::UploadRunning.io(io::ErrorKind::ResourceBusy))
}

/// Runs `job`; failed sources and taken names are logged.
pub fn run(fs: &dyn Fs, state: &Arc<State>, job: Job, sources: &[String], target: &str, reach: Reach) {
    run_as(begin(state, job, sources, reach), fs, state, job, sources, target, OnClash::Fail);
}

/// Logs a stopped job with what it kept.
fn log_cancelled(state: &State, job: Job, what: Subject, size: u64, placed: Placed, sources: usize) {
    match job {
        Job::Copy => state.log(Note::copy_cancelled(what, size, placed.files)),
        Job::Move => state.log(Note::move_cancelled(what, placed.moved, sources as u64)),
        Job::Delete => state.log(Note::delete_cancelled(what)),
    }
}

/// Deletes `sources` as `active` into the undo space only.
pub fn delete_kept(active: Active, fs: &dyn Fs, state: &Arc<State>, sources: &[String]) {
    delete_all(active, fs, state, sources, true);
}

/// Deletes `sources` as `active`, kept for undo when they fit.
fn delete_all(active: Active, fs: &dyn Fs, state: &Arc<State>, sources: &[String], is_kept_only: bool) -> JobEnd {
    let transfer = &active.transfer;
    let mut remover = if is_kept_only {
        Remover::kept_only(fs, state, sources, transfer)
    } else {
        Remover::new(fs, Some(fs), state, sources, transfer)
    };
    let (mut failed, mut first) = (0, None);
    for (i, source) in sources.iter().enumerate() {
        if transfer.is_cancelled() {
            break;
        }
        let removed = hold(state, source).and_then(|_held| remover.remove(i, source));
        let Err(error) = removed.map(|is_folder| transfer.record_delete(source.as_str(), is_folder)) else {
            continue;
        };
        if transfer.is_cancelled() {
            break;
        }
        failed += 1;
        let fault = Fault::of_io(&error);
        state.log(Note::delete_item_failed(paths::name(source), fault.clone()));
        first.get_or_insert(fault);
    }
    remover.close();
    let what = Subject::of(sources);
    let end = match (transfer.is_cancelled(), first) {
        (true, _) => {
            state.log(Note::delete_cancelled(what));
            JobEnd::Cancelled
        }
        (false, first) => {
            log_ended(state, Job::Delete, what, 0, failed, Clashes::default());
            first.map_or(JobEnd::Done, JobEnd::Failed)
        }
    };
    active.end(end.clone());
    end
}

/// Logs a job that ran through; `failed` items did not.
fn log_ended(state: &State, job: Job, what: Subject, size: u64, failed: u64, clashes: Clashes) {
    let met = !clashes.is_empty();
    state.log(match job {
        Job::Copy if failed == 0 && met => Note::copy_done_clashes(what, size, clashes),
        Job::Copy if failed == 0 => Note::copy_done(what, size),
        Job::Copy if met => Note::copy_partly_failed_clashes(what, size, failed, clashes),
        Job::Copy => Note::copy_partly_failed(what, size, failed),
        Job::Move if failed == 0 && met => Note::move_done_clashes(what, clashes),
        Job::Move if failed == 0 => Note::move_done(what),
        Job::Move if met => Note::move_partly_failed_clashes(what, failed, clashes),
        Job::Move => Note::move_partly_failed(what, failed),
        Job::Delete if failed == 0 => Note::delete_done(what),
        Job::Delete => Note::delete_partly_failed(what, failed),
    });
}

/// What a job counts: bytes, or items for renames alone.
struct Measure<'a> {
    total: u64,
    counts_items: bool,
    /// The copies' room, when they go to the card.
    room: Option<Room<'a>>,
}

/// Logs that `job` leaves `sources` where they are.
fn log_refused<'a>(state: &State, job: Job, sources: impl IntoIterator<Item = &'a String>, fault: &Fault) {
    let failed = job.item_failed();
    sources.into_iter().for_each(|source| state.log(failed(paths::name(source), fault.clone())));
}

/// Only a move across storages copies.
fn is_copied(job: Job, source: &str, target: &str) -> bool {
    job == Job::Copy || crosses(source, target)
}

/// Room for `bytes` in `target`, and what is free.
#[inline(never)]
#[optimize(size)]
fn room_in<'a>(fs: &'a dyn Fs, state: &'a State, target: &str, bytes: u64) -> io::Result<(Option<Room<'a>>, u64)> {
    match Room::at(fs, state, target, bytes, FREE_RESERVE_BYTES) {
        Ok(Some(room)) => Ok((Some(room), u64::MAX)),
        Ok(None) => Ok((None, fs.space()?.free)),
        // Other jobs may count on some of it.
        Err(error) if undo::is_full(&error) => Ok((None, fs.space()?.free.min(bytes))),
        Err(error) => Err(error),
    }
}

/// Weighs what `job` places; logs what keeps it from starting.
#[optimize(size)]
fn plan<'a>(
    fs: &'a dyn Fs,
    state: &'a Arc<State>,
    job: Job,
    sources: &[&String],
    target: &str,
    transfer: &Transfer,
    what: &Subject,
) -> Result<Measure<'a>, Fault> {
    let copied = || sources.iter().copied().filter(|source| is_copied(job, source, target));
    // Copies cut short must not take the room.
    for source in copied() {
        let to = placing::destination(source, target);
        // A failure stops that item in its turn.
        hold(state, &to).and_then(|_held| clear_spare(fs, &to)).ok();
    }
    let (weight, held) = weigh_copies(fs, state, copied(), transfer, Cluster::of(fs));
    // Copying counts bytes; renames count items.
    let counts_items = job == Job::Move && weight.bytes == 0;
    let total = if counts_items { sources.len() as u64 } else { weight.bytes };
    transfer.set_total(total);
    transfer.set_counts_items(counts_items);
    let mut room = None;
    if held > 0 {
        let needed = held.saturating_add(FREE_RESERVE_BYTES);
        let planned = room_in(fs, state, target, held).map_err(Fault::from);
        let (planned, free) = planned.inspect_err(|fault| log_refused(state, job, sources.iter().copied(), fault))?;
        room = planned;
        if let Some(no_room) = job.no_room().filter(|_| needed > free) {
            state.log(no_room(what.clone(), held, free));
            return Err(Failure::StorageFull.into());
        }
    }
    Ok(Measure { total, counts_items, room })
}

/// Why `job` takes none of `sources`, if it may not.
fn refusal(job: Job, sources: &[String], target: &str) -> Option<Failure> {
    // Another path would let anybody read the secrets.
    if let Some(secret) = storages::secret_among(sources).filter(|_| job != Job::Delete) {
        return Some(secret);
    }
    // Only the undo space's own code changes it.
    let reaches_undo = job != Job::Delete && storages::places_in_undo(sources, target);
    (reaches_undo || sources.iter().any(|source| storages::holds_undo(source))).then_some(Failure::UndoPrivate)
}

/// Runs `job` as `active`; `on_clash` says what taken names get.
#[optimize(size)]
pub fn run_as(
    active: Active,
    fs: &dyn Fs,
    state: &Arc<State>,
    job: Job,
    sources: &[String],
    target: &str,
    on_clash: OnClash,
) -> JobEnd {
    if let Some(failure) = refusal(job, sources, target) {
        log_refused(state, job, sources, &failure.into());
        let end = JobEnd::Failed(failure.into());
        active.end(end.clone());
        return end;
    }
    if job == Job::Delete {
        return delete_all(active, fs, state, sources, false);
    }
    let what = Subject::of(sources);
    let transfer = &active.transfer;
    // Names to skip are left out before anything is weighed.
    let skips = |source: &&String| on_clash == OnClash::Skip && placing::is_taken(fs, job, source, target);
    let (skipped, placed): (Vec<&String>, Vec<&String>) = sources.iter().partition(skips);
    let measure = match plan(fs, state, job, &placed, target, transfer, &what) {
        Ok(measure) => measure,
        Err(fault) => {
            let end = JobEnd::Failed(fault);
            active.end(end.clone());
            return end;
        }
    };
    let copies = placed.iter().any(|source| is_copied(job, source, target)).then(|| state.copies_in(fs, target));
    let (room, placed_none) = (measure.room.as_ref(), Placed::default());
    let mut placing =
        Placing { fs, state, job, target, on_clash, transfer, room, placed: placed_none, moves: Vec::new() };
    placing.placed.clashes.skipped = skipped.len() as u64;
    let (mut failed, mut first) = (0, None);
    for source in placed {
        if transfer.is_cancelled() {
            break;
        }
        let result = placing.place(source);
        if measure.counts_items {
            transfer.add(1);
        }
        if let Err(error) = result {
            if transfer.is_cancelled() {
                break;
            }
            failed += 1;
            let fault = Fault::of_io(&error);
            state.log(job.item_failed()(paths::name(source), fault.clone()));
            first.get_or_insert(fault);
        }
    }
    let Placing { placed, moves, .. } = placing;
    if transfer.is_cancelled() {
        log_cancelled(state, job, what, measure.total, placed, sources.len());
    } else {
        log_ended(state, job, what, measure.total, failed, placed.clashes);
    }
    note(&Replacing { fs, card: Some(fs), state, transfer, moved_from: None }, moves);
    if let Some(copies) = copies {
        copies.end(first.is_none() && !transfer.is_cancelled());
    }
    let end = match first {
        _ if transfer.is_cancelled() => JobEnd::Cancelled,
        Some(fault) => JobEnd::Failed(fault),
        None => JobEnd::Done,
    };
    active.end(end.clone());
    end
}

/// Lists renames made at once, as one undo change.
pub fn note_renames(fs: &dyn Fs, state: &Arc<State>, renames: &[(String, String)]) {
    // The last names the change.
    let Some((named, _)) = renames.last() else { return };
    let active = state.begin(state::Job::new(Kind::Rename, Subject::Path(named.clone())), 0, Reach::Anywhere);
    for (from, to) in renames {
        active.transfer.record_move(from.as_str(), to.as_str());
    }
    let is_folder = |to: &str| fs.stat(to).is_ok_and(|entry| entry.is_folder);
    let moved = renames.iter().map(|(from, to)| Item::moved(from, to, is_folder(to))).collect();
    note(&Replacing { fs, card: Some(fs), state, transfer: &active.transfer, moved_from: None }, moved);
    active.end(JobEnd::Done);
}

#[cfg(test)]
mod tests;
