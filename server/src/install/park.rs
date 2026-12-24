//! Direct installs whose upload paused, kept for a resume.

use std::time::Instant;

use super::saves::SaveGuard;
use super::slot::{Holder, Reservation};
use super::{Installer, Live};
use crate::failure::{Failure, Fault, Result};
use crate::lock::LockExt;
use crate::period::PARKED_INSTALL_GRACE;
use crate::pump::Sink;
use crate::state::{Note, install_claim_key};

/// A direct install whose upload paused; it keeps the slot.
pub(super) struct Parked {
    pub live: Live,
    pub sink: Sink,
    pub until: Instant,
    pub lease: Option<u64>,
}

/// A paused install taken back, with the slot it held.
pub(super) struct Unparked<'a> {
    pub slot: Reservation<'a>,
    pub parked: Parked,
}

/// Whether ending a paused install is recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Report {
    Record,
    Quiet,
}

impl Installer {
    pub(super) fn park(&self, slot: Reservation<'_>, live: Live, sink: Sink, lease: Option<u64>) {
        let done = live.active.transfer.done();
        self.state.log(Note::install_paused(&live.name, done));
        slot.park(Parked { live, sink, until: Instant::now() + PARKED_INSTALL_GRACE, lease });
        // The queue's thread ends it when the time is up.
        self.wake_worker_logged();
        self.wake.notify_one();
    }

    /// Ends a paused install.
    #[optimize(size)]
    pub(super) fn expire(&self, parked: Parked, report: Report) {
        let Parked { live, sink, lease, .. } = parked;
        if let Some(lease) = lease {
            self.state.release_part_lease(&install_claim_key(&live.name), lease);
        }
        sink.cancel();
        let save_backup = live.save.kept_on_failure(&live.name);
        if report == Report::Record {
            let transfer = &live.active.transfer;
            let why =
                if transfer.is_cancelled() { Fault::cancelled() } else { Fault::from(Failure::UploadInterrupted) };
            self.record(
                &live.name,
                live.total,
                transfer.versions(),
                transfer.started().elapsed(),
                Some(&why),
                save_backup,
            );
        }
    }

    /// Wakes the queue thread to end a cancelled paused install.
    pub fn expire_cancelled(&self) {
        if self.queue.locked().parked().is_some_and(|parked| parked.live.active.transfer.is_cancelled()) {
            self.wake_worker_logged();
            self.wake.notify_one();
        }
    }

    /// Ends a paused install already marked cancelled on this worker.
    pub(crate) fn expire_cancelled_now(&self) {
        let is_cancelled = |parked: &Parked| parked.live.active.transfer.is_cancelled();
        if let Some((parked, _slot)) = self.take_parked(Holder::Direct, is_cancelled) {
            self.expire(parked, Report::Record);
        }
    }

    /// Drops a paused install; quiet drops carry any backup out.
    #[optimize(size)]
    pub(super) fn discard(&self, name: &str, report: Report) -> Option<(u64, SaveGuard)> {
        let (parked, _slot) = self.take_parked(Holder::Direct, |parked| parked.live.name == name)?;
        parked.live.active.transfer.cancel();
        if report == Report::Quiet {
            let Parked { live, sink, lease, .. } = parked;
            if let Some(lease) = lease {
                self.state.release_part_lease(&install_claim_key(&live.name), lease);
            }
            sink.cancel();
            return live.save.has_backup().then_some((live.title, live.save));
        }
        self.expire(parked, report);
        None
    }

    /// Takes over a paused install that continues at `start`.
    pub(super) fn unpark(&self, name: &str, start: u64, total: u64) -> Result<Option<Unparked<'_>>> {
        Ok(self.take_resumed(name, start, total)?.map(|(parked, slot)| Unparked { slot, parked }))
    }

    /// Bytes a paused install of `name` holds.
    pub(super) fn parked_bytes(&self, name: &str) -> Option<u64> {
        let queue = self.queue.locked();
        queue.parked().filter(|parked| parked.live.name == name).map(|parked| parked.live.active.transfer.done())
    }

    /// Refreshes a paused install's wait window on probe.
    pub(super) fn touch_parked(&self, name: &str) {
        if let Some(parked) = self.queue.locked().parked_mut().filter(|parked| parked.live.name == name) {
            parked.until = Instant::now() + PARKED_INSTALL_GRACE;
        }
    }
}
