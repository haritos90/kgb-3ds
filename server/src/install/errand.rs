//! Other modules' work, given its turn in the queue.

use std::sync::Arc;

use super::crowd::Crowd;
use super::saves::Left;
use super::{Counted, Installed, Installer, Job, Origin, Prefix};
use crate::failure::{Failure, Fault, Result};
use crate::lock::LockExt;
use crate::platform::{Fs, Package, System};
use crate::pump::Reader;
use crate::state::{Active, Announced, FinishedInstall, Note, SaveNote, State, Transfer, Versions, VersionsOf};

/// Work the install queue runs, such as a script.
pub trait Errand: Send {
    /// Does it all; one cancelled while queued is dropped.
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> Result<()>;
}

/// Lets a title of these versions land, or fails.
pub type Agree<'a> = &'a mut dyn FnMut(&Turn<'_>, u64, Versions) -> Result<()>;

/// What an errand works with while no other install runs.
pub struct Turn<'a> {
    installer: &'a Installer,
    /// Its row, listed as a running install.
    running: Active,
    /// The last package it installed, with what all raised.
    installed: Option<Installed>,
    /// Each package's own warning: its name, size and cause.
    warnings: Vec<(String, u64, Fault)>,
    left: Left,
}

/// Two packages' warnings as one; a lost save comes first.
fn joined(one: Option<Fault>, two: Option<Fault>) -> Option<Fault> {
    let (Some(one), Some(two)) = (&one, &two) else { return one.or(two) };
    let (first, last) = if one.failure == Failure::ListStale { (two, one) } else { (one, two) };
    let details: Vec<&str> = [first, last].into_iter().filter_map(|fault| fault.detail.as_deref()).collect();
    Some(Fault { failure: first.failure, detail: (!details.is_empty()).then(|| details.join(", ")) })
}

impl Installed {
    /// This package's end, with what those `before` it raised.
    fn after(self, before: Installed) -> Installed {
        Installed {
            is_restarting: self.is_restarting || before.is_restarting,
            stale: joined(before.stale, self.stale),
            dsiware: self.dsiware.max(before.dsiware),
            needs_seed: self.needs_seed || before.needs_seed,
            save: self.save.max(before.save),
            save_backup: before.save_backup.or(self.save_backup),
            ..self
        }
    }
}

impl Turn<'_> {
    pub fn system(&self) -> &dyn System {
        self.installer.system.as_ref()
    }

    pub fn fs(&self) -> &dyn Fs {
        self.installer.fs.as_ref()
    }

    pub fn shared_fs(&self) -> &Arc<dyn Fs> {
        &self.installer.fs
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

    /// Installs the CIA at `path` if `agree` lets it.
    #[optimize(size)]
    pub fn install(&mut self, path: &str, name: &str, agree: Agree<'_>) -> Result<u64> {
        let installer = self.installer;
        let system = installer.system.as_ref();
        let file = installer.fs.open(path)?;
        let size = file.size();
        let mut reader = Reader { file, offset: 0, remaining: size };
        let mut prefix = Prefix::read_as(&mut reader, Package::Cia)?;
        // The app updates only by its own signed release.
        if prefix.identity().is_ours(system) {
            return Err(Failure::RunningAppReplace.into());
        }
        prefix.refuse(system)?;
        // It came from the network and carries no signature.
        prefix.vouch(system, None)?;
        agree(self, prefix.title, prefix.versions(system))?;
        // Undo makes room only for a package let in.
        prefix.validate(system, installer.fs.as_ref(), &installer.state, Some(size))?;
        let (title, versions) = (prefix.title, prefix.versions(system));
        let transfer = &self.running.transfer;
        transfer.add_total(size);
        // A script's row tells of its app.
        if transfer.versions().of == VersionsOf::Title {
            transfer.set_versions(versions);
        }
        let earlier = transfer.dsiware();
        installer.mark_transfer(transfer, &prefix, versions);
        if transfer.dsiware().is_none() {
            transfer.set_dsiware(earlier);
        }
        let kept = &mut self.left;
        let placed = installer.consume(&mut reader, prefix, &self.running, name, Counted::Local, kept)?;
        let placed = installer.alone(placed, versions);
        self.warnings.extend(placed.stale.clone().map(|fault| (name.into(), size, fault)));
        self.installed = Some(match self.installed.take() {
            Some(before) => placed.after(before),
            None => placed,
        });
        Ok(title)
    }
}

impl Installer {
    /// Queues `errand`, in `row` or one named `name`; returns it.
    pub fn queue_errand(
        &self,
        name: &str,
        versions: Versions,
        row: Option<Announced>,
        errand: Box<dyn Errand>,
    ) -> Result<Arc<Transfer>> {
        self.wake_worker()?;
        let mut queue = self.queue.locked();
        if self.is_closing() {
            return Err(Fault::closing());
        }
        let active = row.map_or_else(|| self.state.begin_queued(name, 0), Announced::begin);
        active.transfer.set_versions(versions);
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
    #[optimize(size)]
    pub(super) fn work_errand(&self, job: Job, errand: Box<dyn Errand>) {
        let Job { name, active: queued, .. } = job;
        let running = self.state.begin_install(None, &name, 0, queued.transfer.versions());
        let waited = queued.transfer.clone();
        drop(queued);
        running.transfer.carry_cancel(&waited);
        let mut turn = Turn { installer: self, running, installed: None, warnings: Vec::new(), left: Left::default() };
        let result = if turn.running.transfer.is_cancelled() { Err(Fault::cancelled()) } else { errand.run(&mut turn) };
        let Turn { running, installed, warnings, left: Left { save_backup, is_old_gone }, .. } = turn;
        let transfer = &running.transfer;
        let (size, versions, took) = (transfer.moved(), transfer.versions(), transfer.started().elapsed());
        // The row's own line tells the first, unless it failed.
        for (package, size, fault) in warnings.into_iter().skip(result.is_ok().into()) {
            self.state.log(Note::install_stale(&package, size, fault));
        }
        let save = if save_backup.is_some() { SaveNote::BackupKept } else { SaveNote::None };
        let row = FinishedInstall::new(&name, size, took, result.err());
        let row = FinishedInstall { versions, save, save_backup, is_old_gone, ..row };
        self.record_install(match installed {
            Some(installed) => FinishedInstall {
                warning: installed.stale,
                dsiware: installed.dsiware,
                needs_seed: installed.needs_seed,
                save: row.save.max(installed.save),
                save_backup: row.save_backup.or(installed.save_backup),
                ..row
            },
            None => row,
        });
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
