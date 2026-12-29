//! Each title's tickets kept in the undo space, then deleted.

use std::io;
use std::sync::Arc;

use super::{Unused, Uses};
use crate::failure::{Failure, Fault};
use crate::platform::{Fs, Titles};
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer};
use crate::title_id;
use crate::titles::ticket_db::TICKET_BYTES_MAX;
use crate::titles::tickets::{Expected, is_whole};
use crate::undo::{self, Item, Keeping};

/// How a sweep ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub removed: usize,
    /// Left: a ticket of their title did not read whole.
    pub unreadable: usize,
    /// Left: their game came into use since the survey.
    pub in_use: usize,
    /// Keeping, deleting or checking them failed.
    pub failed: usize,
    /// Left for a later sweep: no room for their copies.
    pub later: usize,
}

/// Why the sweep ended before its last title.
enum Stop {
    Cancelled,
    Failed(Fault),
}

/// Why a title's tickets all stayed.
enum Left {
    Unreadable,
    Failed(io::Error),
}

/// One title: the chosen tickets, and each listed ID's item.
struct Turn {
    title: u64,
    chosen: Vec<Unused>,
    slots: Vec<(u64, usize)>,
}

/// The sweep's running state.
struct Sweep<'a> {
    system: &'a dyn Titles,
    state: &'a State,
    keeping: Keeping<'a>,
    transfer: &'a Transfer,
    removed: Removed,
    first: Option<Fault>,
}

impl Sweep<'_> {
    /// Logs `error` against `title`; the job ends failed.
    fn fail(&mut self, title: u64, error: &io::Error) {
        self.state.log(Note::ticket_remove_failed(&title_id::hex(title).to_string(), error));
        self.first.get_or_insert(Fault::of_io(error));
    }

    /// Skips `turn`'s chosen tickets, counted in `count`.
    fn skip(&mut self, turn: &Turn, count: fn(&mut Removed) -> &mut usize) {
        *count(&mut self.removed) += turn.chosen.len();
        self.transfer.add(turn.chosen.len());
    }

    /// Copies every ticket `present` lists into the space.
    #[inline(never)]
    #[optimize(size)]
    fn copy_all(&mut self, turn: &Turn, present: &[(u64, usize)]) -> Result<(), Left> {
        let info = self.system.tickets(&[turn.title]);
        for (id, at) in present {
            let listed =
                info.iter().find(|ticket| ticket.id == *id).and_then(|ticket| ticket.raw.filter(|_| ticket.is_stored));
            let Some(raw) = listed else { return Err(Left::Unreadable) };
            let expected = Expected { title: turn.title, id: *id, console: raw.console, account: raw.account };
            // A chosen ticket must still be what was asked about.
            let is_changed =
                |chosen: &Unused| chosen.id == *id && (chosen.console, chosen.account) != (raw.console, raw.account);
            if turn.chosen.iter().any(is_changed) {
                return Err(Left::Unreadable);
            }
            let copy = self.system.ticket_copy(turn.title, *id).ok().filter(|copy| is_whole(copy, expected));
            let copy = copy.ok_or(Left::Unreadable)?;
            self.keeping.write(*at, &copy.bytes).map_err(Left::Failed)?;
        }
        Ok(())
    }

    /// Deletes ticket `id`, then checks what the console still lists.
    #[inline(never)]
    #[optimize(size)]
    fn delete(&mut self, turn: &Turn, id: u64, present: &[(u64, usize)], gone: &mut Vec<u64>) -> Result<(), Stop> {
        let deleted = self.system.delete_ticket(turn.title, id);
        let after = match self.system.ticket_ids(turn.title) {
            Ok(after) => after,
            Err(error) => {
                // What is left is unknown: every copy stays.
                gone.extend(present.iter().map(|(each, _)| *each));
                if deleted.is_ok() {
                    self.removed.removed += 1;
                } else {
                    self.removed.failed += 1;
                }
                self.fail(turn.title, &error);
                return Err(Stop::Failed(Fault::of_io(&error)));
            }
        };
        let is_gone = !after.contains(&id);
        if is_gone {
            gone.push(id);
        }
        match deleted {
            Ok(()) if is_gone => self.removed.removed += 1,
            Ok(()) => {
                self.removed.failed += 1;
                self.fail(turn.title, &Failure::TicketNotDeleted.io(io::ErrorKind::Other));
            }
            Err(error) => {
                self.removed.failed += 1;
                self.fail(turn.title, &error);
            }
        }
        let taken: Vec<u64> = present
            .iter()
            .map(|(each, _)| *each)
            .filter(|each| !after.contains(each) && !gone.contains(each))
            .collect();
        if taken.is_empty() {
            return Ok(());
        }
        // Their copies are kept: Undo installs them again.
        gone.extend(taken);
        let error = Failure::TicketsTakenAlong.io(io::ErrorKind::Other);
        self.fail(turn.title, &error);
        Err(Stop::Failed(Fault::of_io(&error)))
    }

    /// One title: checked again, every ticket kept, the chosen deleted.
    #[inline(never)]
    #[optimize(size)]
    fn turn(&mut self, turn: &Turn) -> Result<(), Stop> {
        if self.transfer.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        match Uses::read(self.system) {
            Ok(uses) if uses.has_game(self.system, turn.title) => {
                self.skip(turn, |removed| &mut removed.in_use);
                return Ok(());
            }
            Ok(_) => {}
            Err(error) => {
                self.fail(turn.title, &error);
                self.skip(turn, |removed| &mut removed.failed);
                return Ok(());
            }
        }
        let listed = match self.system.ticket_ids(turn.title) {
            Ok(listed) => listed,
            Err(error) => {
                self.fail(turn.title, &error);
                self.skip(turn, |removed| &mut removed.failed);
                return Ok(());
            }
        };
        // A ticket new since the plan comes from an install.
        if listed.iter().any(|id| turn.slots.iter().all(|(planned, _)| planned != id)) {
            self.skip(turn, |removed| &mut removed.in_use);
            return Ok(());
        }
        let present: Vec<(u64, usize)> = turn.slots.iter().filter(|(id, _)| listed.contains(id)).copied().collect();
        if let Err(left) = self.copy_all(turn, &present) {
            present.iter().for_each(|(_, at)| self.keeping.unwrite(*at));
            match left {
                Left::Unreadable => self.skip(turn, |removed| &mut removed.unreadable),
                Left::Failed(error) => {
                    self.fail(turn.title, &error);
                    self.skip(turn, |removed| &mut removed.failed);
                }
            }
            return Ok(());
        }
        let mut gone = Vec::new();
        let mut ended = Ok(());
        for chosen in &turn.chosen {
            if present.iter().any(|(id, _)| *id == chosen.id) {
                if self.transfer.is_cancelled() {
                    ended = Err(Stop::Cancelled);
                    break;
                }
                ended = self.delete(turn, chosen.id, &present, &mut gone);
            }
            self.transfer.add(1);
            if ended.is_err() {
                break;
            }
        }
        // Copies of tickets still on the console go.
        present.iter().filter(|(id, _)| !gone.contains(id)).for_each(|(_, at)| self.keeping.unwrite(*at));
        ended
    }
}

/// Each chosen title's tickets as listed now, within `room` copies.
#[inline(never)]
#[optimize(size)]
fn plan(system: &dyn Titles, tickets: &[Unused], room: usize) -> (Vec<Turn>, Vec<Item>, Vec<(u64, io::Error)>) {
    let mut by_title: Vec<(u64, Vec<Unused>)> = Vec::new();
    for ticket in tickets {
        match by_title.binary_search_by_key(&ticket.title, |(title, _)| *title) {
            Ok(at) => by_title[at].1.push(*ticket),
            Err(at) => by_title.insert(at, (ticket.title, vec![*ticket])),
        }
    }
    let (mut turns, mut items, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for (title, chosen) in by_title {
        let ids = match system.ticket_ids(title) {
            Ok(ids) => ids,
            Err(error) => {
                failed.push((title, error));
                continue;
            }
        };
        if items.len() + ids.len() > room {
            break;
        }
        let size = |id: u64| {
            chosen.iter().find(|ticket| ticket.id == id).map_or(TICKET_BYTES_MAX as u32, |ticket| ticket.size)
        };
        let mut slots = Vec::new();
        for id in ids {
            slots.push((id, items.len()));
            items.push(Item::ticket(title, u64::from(size(id))));
        }
        turns.push(Turn { title, chosen, slots });
    }
    (turns, items, failed)
}

/// Logs a refusal; nothing was removed.
fn refused(state: &State, error: io::Error) -> io::Error {
    state.log(Note::tickets_not_removed(&error));
    error
}

/// Ticket copies the space can still take.
fn room(card: &dyn Fs, state: &State) -> io::Result<usize> {
    Ok(undo::TICKETS_MAX.saturating_sub(undo::tickets_kept(card, state)?))
}

/// How many chosen tickets one sweep takes; the rest wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub now: usize,
    pub later: usize,
}

/// `tickets` split by `turns`; unlisted titles count in neither.
fn shared(tickets: &[Unused], turns: &[Turn], unlisted: &[(u64, io::Error)]) -> Share {
    let now = turns.iter().map(|turn| turn.chosen.len()).sum();
    let is_unlisted = |ticket: &&Unused| unlisted.iter().any(|(title, _)| *title == ticket.title);
    Share { now, later: tickets.len() - now - tickets.iter().filter(is_unlisted).count() }
}

/// What one sweep of `tickets` takes now, as `remove` plans.
pub fn share(system: &dyn Titles, card: &dyn Fs, state: &State, tickets: &[Unused]) -> io::Result<Share> {
    let (turns, _, unlisted) = plan(system, tickets, room(card, state)?);
    Ok(shared(tickets, &turns, &unlisted))
}

/// Removes `tickets` in one job, if the space keeps them.
#[inline(never)]
#[optimize(size)]
pub fn remove(system: &dyn Titles, card: &dyn Fs, state: &Arc<State>, tickets: &[Unused]) -> io::Result<Removed> {
    // Waits before the Undo lock, which the page's list needs.
    let _shut = state.keep_keyboard_shut();
    if state.is_changing_titles() {
        return Err(refused(state, Failure::TransfersRunning.io(io::ErrorKind::ResourceBusy)));
    }
    let room = room(card, state).map_err(|error| refused(state, error))?;
    let (turns, items, unlisted) = plan(system, tickets, room);
    let later = shared(tickets, &turns, &unlisted).later;
    if items.is_empty() {
        let full = || Failure::TicketCopiesFull.io(io::ErrorKind::StorageFull);
        let first = unlisted.into_iter().next().filter(|_| later == 0);
        return Err(refused(state, first.map_or_else(full, |(_, error)| error)));
    }
    let keeping = match Keeping::plan(card, state, undo::limit_now(state), items) {
        Ok(Some(keeping)) => keeping,
        Ok(None) => return Err(refused(state, Failure::UndoNeeded.io(io::ErrorKind::StorageFull))),
        Err(error) => return Err(refused(state, error)),
    };
    let job = Job::new(Kind::Delete, Subject::UnusedTickets);
    let taken = tickets.len() - later;
    let Some(job) = state.begin_unless(job, taken as u64, Reach::Anywhere, Job::changes_titles) else {
        state.log_err(keeping.close(None), Note::undo_save_failed);
        return Err(refused(state, Failure::TransfersRunning.io(io::ErrorKind::ResourceBusy)));
    };
    job.transfer.set_counts_items(true);
    let (removed, first, stop) = {
        let removed = Removed { later, ..Removed::default() };
        let mut sweep = Sweep { system, state, keeping, transfer: &job.transfer, removed, first: None };
        for (title, error) in &unlisted {
            sweep.fail(*title, error);
            sweep.removed.failed += tickets.iter().filter(|ticket| ticket.title == *title).count();
        }
        let stop = turns.iter().try_for_each(|turn| sweep.turn(turn)).err();
        let Sweep { keeping, removed, first, .. } = sweep;
        keeping.close_logged(&job.transfer);
        (removed, first, stop)
    };
    if removed.unreadable > 0 {
        state.log(Note::tickets_kept_unreadable(removed.unreadable as u64));
    }
    if removed.in_use > 0 {
        state.log(Note::tickets_kept_in_use(removed.in_use as u64));
    }
    if removed.later > 0 {
        state.log(Note::tickets_kept_later(removed.later as u64));
    }
    let end = match stop {
        Some(Stop::Cancelled) => {
            state.log(Note::tickets_remove_cancelled(removed.removed as u64, taken as u64));
            JobEnd::Cancelled
        }
        Some(Stop::Failed(fault)) => JobEnd::Failed(fault),
        None => first.map_or(JobEnd::Done, JobEnd::Failed),
    };
    if removed.removed > 0 && !matches!(end, JobEnd::Cancelled) {
        state.log(Note::tickets_removed(removed.removed as u64));
    }
    job.end(end);
    Ok(removed)
}
