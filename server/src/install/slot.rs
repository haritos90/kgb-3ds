//! The install slot and who holds it.

use std::collections::VecDeque;

use super::park::Parked;
use super::{Installer, Job, Origin};
use crate::failure::{Fault, Result};
use crate::lock::LockExt;

/// What runs while the slot is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    /// An upload installing straight from its socket.
    Direct,
    /// The queue's thread working a job.
    Queued,
    /// Work no install may meet, such as a ticket sweep.
    Apart,
}

enum Slot {
    Free,
    Held(Holder),
    /// A direct install whose upload paused; it keeps the slot.
    Parked(Box<Parked>),
}

/// The slot and the waiting jobs, under one lock.
pub(super) struct Queue {
    slot: Slot,
    pub(super) jobs: VecDeque<Job>,
    /// The link the slot's holder works, if a link.
    running_link: Option<String>,
}

impl Queue {
    pub(super) fn new() -> Queue {
        Queue { slot: Slot::Free, jobs: VecDeque::new(), running_link: None }
    }

    /// Links waiting or running.
    pub(super) fn links(&self) -> usize {
        self.jobs.iter().filter(|job| job.origin == Origin::Link).count() + usize::from(self.running_link.is_some())
    }

    /// Every link waiting or running.
    pub(super) fn each_link(&self) -> impl Iterator<Item = &str> {
        let waiting = self.jobs.iter().filter(|job| job.origin == Origin::Link).map(|job| job.path.as_str());
        waiting.chain(self.running_link.as_deref())
    }

    /// Whether nothing runs, is paused or waits.
    pub(super) fn is_idle(&self) -> bool {
        matches!(self.slot, Slot::Free) && self.jobs.is_empty()
    }

    pub(super) fn parked(&self) -> Option<&Parked> {
        if let Slot::Parked(parked) = &self.slot { Some(parked.as_ref()) } else { None }
    }

    pub(super) fn parked_mut(&mut self) -> Option<&mut Parked> {
        if let Slot::Parked(parked) = &mut self.slot { Some(parked.as_mut()) } else { None }
    }

    /// Free to held by `by`; false when something holds it.
    fn take(&mut self, by: Holder) -> bool {
        let is_free = matches!(self.slot, Slot::Free);
        if is_free {
            self.slot = Slot::Held(by);
        }
        is_free
    }

    /// Held by a direct install to parked.
    fn park(&mut self, parked: Parked) {
        debug_assert!(matches!(self.slot, Slot::Held(Holder::Direct)), "only a direct install parks");
        self.slot = Slot::Parked(Box::new(parked));
    }

    /// Parked to held by `by`, when `pick` accepts it.
    fn lift(&mut self, by: Holder, pick: impl FnOnce(&Parked) -> bool) -> Option<Parked> {
        if !self.parked().is_some_and(pick) {
            return None;
        }
        match std::mem::replace(&mut self.slot, Slot::Held(by)) {
            Slot::Parked(parked) => Some(*parked),
            _ => None,
        }
    }

    fn free(&mut self) {
        self.slot = Slot::Free;
        self.running_link = None;
    }
}

/// Holds the slot until dropped, panic included.
pub(super) struct Reservation<'a> {
    installer: &'a Installer,
    is_held: bool,
}

impl Reservation<'_> {
    /// Hands the slot to a paused install that keeps it.
    pub(super) fn park(mut self, parked: Parked) {
        self.installer.queue.locked().park(parked);
        self.is_held = false;
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.is_held {
            self.installer.queue.locked().free();
            self.installer.wake.notify_all();
        }
    }
}

/// The slot, held for work no install may meet.
pub struct Hold<'a> {
    _slot: Reservation<'a>,
}

impl Installer {
    /// Takes the slot while nothing installs or waits; installs wait.
    pub fn hold(&self) -> Option<Hold<'_>> {
        let mut queue = self.queue.locked();
        if !queue.is_idle() || self.is_closing() || !queue.take(Holder::Apart) {
            return None;
        }
        Some(Hold { _slot: Reservation { installer: self, is_held: true } })
    }

    /// Takes the slot for a direct install.
    pub(super) fn reserve(&self) -> Option<Reservation<'_>> {
        let mut queue = self.queue.locked();
        if !queue.jobs.is_empty() || self.is_closing() || !queue.take(Holder::Direct) {
            return None;
        }
        Some(Reservation { installer: self, is_held: true })
    }

    /// Whether every install has ended.
    pub fn is_idle(&self) -> bool {
        self.queue.locked().is_idle()
    }

    /// Takes the next job and the slot.
    pub(super) fn start_next<'a>(&'a self, queue: &mut Queue) -> Option<(Job, Reservation<'a>)> {
        if self.state.is_closing() || queue.jobs.is_empty() || !queue.take(Holder::Queued) {
            return None;
        }
        let job = queue.jobs.pop_front()?;
        queue.running_link = (job.origin == Origin::Link).then(|| job.path.clone());
        Some((job, Reservation { installer: self, is_held: true }))
    }

    /// Takes the paused install `pick` accepts.
    pub(super) fn take_parked(
        &self,
        by: Holder,
        pick: impl FnOnce(&Parked) -> bool,
    ) -> Option<(Parked, Reservation<'_>)> {
        let parked = self.queue.locked().lift(by, pick)?;
        Some((parked, Reservation { installer: self, is_held: true }))
    }

    /// Takes the paused install `name` that continues at `start`.
    pub(super) fn take_resumed(&self, name: &str, start: u64, total: u64) -> Result<Option<(Parked, Reservation<'_>)>> {
        let mut queue = self.queue.locked();
        let Some(parked) = queue.parked().filter(|parked| parked.live.name == name) else { return Ok(None) };
        if parked.live.active.transfer.done() != start || parked.live.total != total {
            return Err(Fault::resume_mismatch());
        }
        let parked = queue.lift(Holder::Direct, |_| true);
        Ok(parked.map(|parked| (parked, Reservation { installer: self, is_held: true })))
    }
}
