//! The space's changes as jobs, for page and console.

use std::io;
use std::net::IpAddr;
use std::sync::Arc;

use super::record::Entry;
use super::restore::{Pick, Restored, restore_with};
use super::shed::{Warned, forget_with};
use crate::failure::{Failure, Fault};
use crate::platform::{Fs, Titles};
use crate::state::{Active, Job, JobEnd, Kind, Note, Reach, State, Subject};

/// Lists an undo-space job, for `peer` when over the network.
fn begin(state: &Arc<State>, peer: Option<IpAddr>, job: Job) -> Active {
    match peer {
        Some(peer) => state.begin_from(peer, job, 0, 0),
        None => state.begin(job, 0, Reach::Anywhere),
    }
}

/// How a job on the space ended.
#[optimize(size)]
fn ending<T>(done: &io::Result<T>) -> JobEnd {
    done.as_ref().map_or_else(|error| JobEnd::Failed(Fault::of_io(error)), |_| JobEnd::Done)
}

/// Restores entry `id` as `peer`'s job; `titles` reinstalls tickets.
#[optimize(size)]
pub fn restore_job(
    fs: &dyn Fs,
    state: &Arc<State>,
    titles: &dyn Titles,
    id: u32,
    peer: Option<IpAddr>,
) -> io::Result<Restored> {
    picked_job(fs, state, Some(titles), Pick::Id(id), peer).1
}

/// Brings back what `pick` names; whether a job began.
#[inline(never)]
#[optimize(size)]
fn picked_job(
    fs: &dyn Fs,
    state: &Arc<State>,
    titles: Option<&dyn Titles>,
    pick: Pick,
    peer: Option<IpAddr>,
) -> (bool, io::Result<Restored>) {
    // Waits before the lock, which the page's list needs.
    let _shut = state.keep_keyboard_shut();
    let mut started: Option<(Active, Subject)> = None;
    let done = restore_with(fs, state, titles, pick, &mut |entry| {
        let subject = entry.subject();
        let active = begin(state, peer, Job::new(Kind::Undo, subject.clone()));
        let transfer = active.transfer.clone();
        started = Some((active, subject));
        Some(transfer)
    });
    let Some((active, subject)) = started else { return (false, done) };
    if let Some(kept) = done.as_ref().ok().and_then(|restored| restored.kept) {
        active.transfer.set_undo(kept);
    }
    let end = match &done {
        Ok(restored) => restored.failed.first().map_or(JobEnd::Done, |(_, fault)| JobEnd::Failed(fault.clone())),
        Err(error) => {
            state.log(Note::undo_failed(subject, error));
            JobEnd::Failed(Fault::of_io(error))
        }
    };
    active.end(end);
    (true, done)
}

/// Brings back the newest change in `folder`, if any.
#[optimize(size)]
pub fn restore_in_job(fs: &dyn Fs, state: &Arc<State>, folder: &str) -> io::Result<Option<Restored>> {
    match picked_job(fs, state, None, Pick::NewestIn(folder), None) {
        (_, Ok(done)) => Ok(Some(done)),
        (false, Err(error)) if Failure::carried(&error) == Some(Failure::UndoGone) => {
            state.log(Note::undo_nothing(folder));
            Ok(None)
        }
        (false, Err(error)) => {
            state.log(Note::undo_failed(Subject::Path(folder.into()), &error));
            Err(error)
        }
        // The job logged why it ended.
        (true, Err(error)) => Err(error),
    }
}

/// Deletes entry `id` for good, as `peer`'s job.
#[inline(never)]
#[optimize(size)]
pub fn forget_job(fs: &dyn Fs, state: &Arc<State>, id: u32, peer: Option<IpAddr>, warned: Warned) -> io::Result<Entry> {
    let _shut = state.keep_keyboard_shut();
    let mut active = None;
    let forgotten = forget_with(fs, state, id, warned, &mut |entry| {
        active = Some(begin(state, peer, Job::new(Kind::Delete, entry.subject())));
    });
    // A refusal was logged with the entry's name.
    let is_refused = |error: &io::Error| Failure::carried(error) == Some(Failure::UndoHoldsTickets);
    let forgotten = forgotten.inspect_err(|error| {
        if !is_refused(error) {
            state.log(Note::undo_save_failed(error));
        }
    });
    if let Some(active) = active {
        active.end(ending(&forgotten));
    }
    forgotten
}
