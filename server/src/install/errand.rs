//! Other modules' work, given its turn in the queue.

use std::sync::Arc;

use super::crowd::Crowd;
use super::run::Ended;
use super::{Counted, Installed, Installer, Job, Origin, Prefix};
use crate::failure::{Fault, Result};
use crate::lock::LockExt;
use crate::platform::{Fs, Package, System};
use crate::pump::Reader;
use crate::state::{Active, Note, State, Transfer, Versions};

/// Work the install queue runs, such as a script.
pub trait Errand: Send {
    /// Does it all; one cancelled while queued is dropped.
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> Result<()>;
}

/// What an errand works with while no other install runs.
pub struct Turn<'a> {
    installer: &'a Installer,
    /// Its row, listed as a running install.
    running: Active,
    /// The last package it installed.
    installed: Option<Installed>,
    save_backup: Option<String>,
}

impl Turn<'_> {
    pub fn system(&self) -> &dyn System {
        self.installer.system.as_ref()
    }

    pub fn fs(&self) -> &dyn Fs {
        self.installer.fs.as_ref()
    }

    pub fn state(&self) -> &Arc<State> {
        &self.installer.state
    }

    pub fn transfer(&self) -> &Arc<Transfer> {
        &self.running.transfer
    }

    /// Whether the queue stops, and the errand should too.
    pub fn is_closing(&self) -> bool {
        self.installer.is_closing()
    }

    /// A path for `name` that the next start clears.
    pub fn scratch(&self, name: &str) -> String {
        self.installer.queue_file(name)
    }

    /// Installs the CIA at `path`; returns its title.
    pub fn install(&mut self, path: &str, name: &str) -> Result<u64> {
        let installer = self.installer;
        let system = installer.system.as_ref();
        let file = installer.fs.open(path)?;
        let size = file.size();
        let mut reader = Reader { file, offset: 0, remaining: size };
        let mut prefix = Prefix::read_as(&mut reader, Package::Cia)?;
        prefix.validate(system, installer.fs.as_ref(), &installer.state, Some(size))?;
        // It came from the network and carries no signature.
        prefix.vouch(system, None)?;
        let (title, versions) = (prefix.title, prefix.versions(system));
        let transfer = &self.running.transfer;
        transfer.add_total(size);
        transfer.set_versions(versions);
        installer.mark_transfer(transfer, &prefix, versions);
        let kept = &mut self.save_backup;
        self.installed = Some(installer.consume(&mut reader, prefix, &self.running, name, Counted::Local, kept)?);
        Ok(title)
    }
}

impl Installer {
    /// Queues `errand`, listed as `name`; returns its waiting row.
    pub fn queue_errand(&self, name: &str, errand: Box<dyn Errand>) -> Result<Arc<Transfer>> {
        self.wake_worker()?;
        let mut queue = self.queue.locked();
        if self.is_closing() {
            return Err(Fault::closing());
        }
        let active = self.state.begin_queued(name, 0);
        let transfer = active.transfer.clone();
        queue.jobs.push_back(Job {
            path: String::new(),
            name: name.into(),
            origin: Origin::Errand,
            active,
            release: None,
            crowd: Crowd::alone(),
            errand: Some(errand),
        });
        self.wake.notify_one();
        drop(queue);
        self.state.log(Note::install_queued(name));
        Ok(transfer)
    }

    /// Runs a queued errand and records how it ended.
    pub(super) fn work_errand(&self, job: Job, errand: Box<dyn Errand>) {
        let Job { name, active: queued, crowd, .. } = job;
        let running = self.state.begin_install(None, &name, 0, Versions::default());
        let waited = queued.transfer.clone();
        drop(queued);
        running.transfer.carry_cancel(&waited);
        let mut turn = Turn { installer: self, running, installed: None, save_backup: None };
        let result = if turn.running.transfer.is_cancelled() { Err(Fault::cancelled()) } else { errand.run(&mut turn) };
        let Turn { running, installed, save_backup, .. } = turn;
        let transfer = &running.transfer;
        let (size, versions, took) = (transfer.done(), transfer.versions(), transfer.started().elapsed());
        let result = match (result, installed) {
            (Ok(()), Some(installed)) => Ok(installed),
            (Ok(()), None) => return self.record(&name, size, versions, took, None, save_backup),
            (Err(fault), _) => Err(fault),
        };
        self.record_ended(Ended { name: &name, size, versions, took, result, save_backup }, &crowd);
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
