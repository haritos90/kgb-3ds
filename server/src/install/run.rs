//! Opening, feeding, closing and recording one package install.

use std::time::{Duration, Instant};

use super::crowd::Crowd;
use super::old_tickets::NewTicket;
use super::prefix::{Check, Checked, Prefix};
use super::saves::{self, Left, SaveGuard};
use super::{Counted, Installed, Installer};
use crate::cia;
use crate::failure::{Failure, Fault, Result};
use crate::period::REFRESH_POLL;
use crate::platform::{Blocks, InstallMode, InstallSink, Media};
use crate::pump::{self, Sink, Source};
use crate::state::{Active, FinishedInstall, Note, SaveNote, Transfer, Versions};
use crate::titles::dsiware;
use crate::undo::{self, Room};

/// What `close` needs once every byte has been written.
pub(super) struct Closing {
    pub title: u64,
    pub media: Media,
    pub name: String,
    pub check: Option<Check>,
    pub needs_seed: bool,
    pub save: SaveGuard,
}

/// How one queued or streamed install finished.
pub(super) struct Ended<'a> {
    pub name: &'a str,
    pub size: u64,
    pub versions: Versions,
    pub took: Duration,
    pub result: Result<Installed>,
    pub left: Left,
}

impl Installer {
    /// Logs and lists how an install ended.
    pub(super) fn record(
        &self,
        name: &str,
        size: u64,
        versions: Versions,
        took: Duration,
        failure: Option<&Fault>,
        left: Left,
    ) {
        let Left { save_backup, is_old_gone } = left;
        let save = if save_backup.is_some() { SaveNote::BackupKept } else { SaveNote::None };
        let install = FinishedInstall::new(name, size, took, failure.cloned());
        self.record_install(FinishedInstall { versions, save, save_backup, is_old_gone, ..install });
    }

    /// Lists a finished install; `stale` says the list lags.
    pub(super) fn record_installed(
        &self,
        name: &str,
        size: u64,
        versions: Versions,
        took: Duration,
        stale: Option<Fault>,
    ) {
        let install = FinishedInstall::new(name, size, took, None);
        self.record_install(FinishedInstall { versions, warning: stale, ..install });
    }

    /// Logs and lists an install as `ended` says it finished.
    #[optimize(size)]
    pub(super) fn record_ended(&self, ended: Ended<'_>, crowd: &Crowd) {
        let Ended { name, size, versions, took, result, left } = ended;
        match result {
            Ok(installed) => {
                let dsiware = self.crowded(crowd, &installed, versions);
                let needs_seed = installed.needs_seed && !crowd.is_silent();
                let install = FinishedInstall::new(name, size, took, None);
                self.record_install(FinishedInstall {
                    versions,
                    warning: installed.stale,
                    dsiware,
                    needs_seed,
                    save: installed.save,
                    save_backup: installed.save_backup,
                    ..install
                });
            }
            Err(fault) => self.record(name, size, versions, took, Some(&fault), left),
        }
        self.tell_later(crowd);
    }

    /// Logs and lists an install its sender sent straight in.
    pub(super) fn record_sent(&self, transfer: &Transfer, installed: &Installed) {
        let (size, took) = (transfer.done(), transfer.started().elapsed());
        let (versions, peer) = (transfer.versions(), transfer.peer());
        let name = transfer.job().package().unwrap_or_default();
        let (warning, dsiware, needs_seed) = (installed.stale.clone(), installed.dsiware, installed.needs_seed);
        let (save, save_backup) = (installed.save, installed.save_backup.clone());
        let base = FinishedInstall::new(name, size, took, None);
        self.record_install(FinishedInstall {
            versions,
            warning,
            peer,
            dsiware,
            needs_seed,
            save,
            save_backup,
            ..base
        });
    }

    #[optimize(size)]
    pub(super) fn record_install(&self, install: FinishedInstall) {
        let (name, size) = (install.name.as_str(), install.size);
        match (&install.failure, &install.warning) {
            (None, None) => self.state.log(Note::install_done(name, size)),
            (None, Some(fault)) => self.state.log(Note::install_stale(name, size, fault.clone())),
            (Some(fault), _) if fault.is_cancelled() => self.state.log(Note::install_cancelled(name, size)),
            (Some(fault), _) => self.state.log(Note::install_failed(name, size, fault.clone())),
        }
        if let Some(held) = install.dsiware {
            self.state.log(Note::install_dsiware(name, held as u64, dsiware::HOME_MENU_LIMIT as u64));
        }
        if install.needs_seed {
            self.state.log(Note::install_needs_seed(name));
        }
        self.state.finish_install(install);
    }

    #[optimize(size)]
    pub(super) fn open(
        &self,
        prefix: &Prefix,
        active: &Active,
        name: &str,
        kept: &mut Left,
    ) -> Result<(Sink, SaveGuard)> {
        self.open_with(prefix, active, name, None, kept, &mut &[][..])
    }

    #[optimize(size)]
    pub(super) fn open_with(
        &self,
        prefix: &Prefix,
        active: &Active,
        name: &str,
        carried: Option<SaveGuard>,
        kept: &mut Left,
        source: &mut dyn Source,
    ) -> Result<(Sink, SaveGuard)> {
        // Before a backup, undo room or the old version goes.
        let ready = pump::stop_if_cancelled(&active.transfer).and_then(|()| self.system.await_install());
        if let Err(error) = ready {
            if let Some(save) = carried {
                save.kept_on_failure(name, kept);
            }
            return Err(error.into());
        }
        let (mode, mut save) = match carried {
            Some(save) => (InstallMode::Replace, save),
            None => saves::prepare(self.system.as_ref(), self.fs.as_ref(), &self.state, prefix, name)?,
        };
        let is_new = mode == InstallMode::Replace && !prefix.is_own(self.system.as_ref());
        let raw = match self.begin_in_room(prefix, active, mode, (&mut save, kept), source) {
            Ok(raw) => raw,
            Err(fault) => {
                save.kept_on_failure(name, kept);
                return Err(fault);
            }
        };
        save.ticket = if is_new { NewTicket::of(prefix) } else { None };
        let mut sink = Sink::Install(Box::new(Blocks::new(raw)));
        if let Err(error) = sink.write(&prefix.buffer[..prefix.length]) {
            sink.cancel();
            save.kept_on_failure(name, kept);
            return Err(error.into());
        }
        active.transfer.add(prefix.length);
        Ok((sink, save))
    }

    /// Starts an install, all its room made before anything goes.
    #[optimize(size)]
    fn begin_in_room(
        &self,
        prefix: &Prefix,
        active: &Active,
        mode: InstallMode,
        (save, kept): (&mut SaveGuard, &Left),
        source: &mut dyn Source,
    ) -> Result<Box<dyn InstallSink>> {
        let plan = || Room::package(&self.fs, &self.state, prefix.needs, prefix.takes, &active.transfer);
        let room = (prefix.needs > 0).then(plan).transpose().map_err(undo::sd_full)?;
        // Backup and room took time: the old version goes next.
        pump::stop_if_cancelled(&active.transfer)?;
        if source.is_gone() {
            return Err(Failure::ConnectionClosed.into());
        }
        // An earlier try may have lost it.
        let has_lost = save.begin() || kept.is_old_gone;
        let sink = self.system.begin_install(prefix.package, prefix.title, prefix.media(), mode)?;
        Ok(match room {
            Some(room) => room.installing(sink, has_lost),
            None => sink,
        })
    }

    #[optimize(size)]
    pub(super) fn close(&self, sink: Sink, active: &Active, closing: Closing, kept: &mut Left) -> Result<Installed> {
        let Closing { title, media, name, check, needs_seed, save } = closing;
        let refused = pump::stop_if_cancelled(&active.transfer).map_err(Fault::from);
        if let Err(fault) = refused.and_then(|()| check.map_or(Ok(()), Check::verify)) {
            sink.cancel();
            save.kept_on_failure(&name, kept);
            return Err(fault);
        }
        if let Err(error) = sink.finish() {
            save.kept_on_failure(&name, kept);
            return Err(error.into());
        }
        let restarting = self.system.replaces_itself() && self.system.own_title().is_some_and(|(id, _)| id == title);
        let outcome = save.finish(self.system.as_ref(), self.fs.as_ref(), &self.state, &name);
        let stale = if restarting { None } else { self.await_refresh(title, media) };
        Ok(Installed {
            title,
            media,
            is_restarting: restarting,
            stale: outcome.warning.or(stale),
            dsiware: None,
            needs_seed,
            save: outcome.note,
            save_backup: outcome.save_backup,
        })
    }

    /// Waits for the card reading; says if the list lags.
    pub(super) fn await_listing(&self) -> Option<Fault> {
        self.state.await_listed(self.refresh_limit)
    }

    /// Waits for the title's reading; says if the list lags.
    fn await_refresh(&self, title: u64, media: Media) -> Option<Fault> {
        let until = Instant::now() + self.refresh_limit;
        while self.system.is_reading_title(title, media) && Instant::now() < until {
            std::thread::sleep(REFRESH_POLL);
        }
        self.system.is_reading_title(title, media).then(|| Failure::ListStale.into())
    }

    /// Installs a whole package; a cancel outranks any failure.
    pub(super) fn consume(
        &self,
        reader: &mut dyn Source,
        prefix: Prefix,
        active: &Active,
        name: &str,
        counted: Counted,
        kept: &mut Left,
    ) -> Result<Installed> {
        self.consume_with(reader, prefix, active, name, counted, None, kept)
    }

    /// Like `consume`, reusing a backup carried from a parked upload.
    #[expect(clippy::too_many_arguments, reason = "takes reader, prefix, active, naming, counting and backup")]
    #[optimize(size)]
    pub(super) fn consume_with(
        &self,
        reader: &mut dyn Source,
        prefix: Prefix,
        active: &Active,
        name: &str,
        counted: Counted,
        carried: Option<SaveGuard>,
        kept: &mut Left,
    ) -> Result<Installed> {
        match self.feed(reader, prefix, active, name, counted, carried, kept) {
            Err(_) if active.transfer.is_cancelled() => Err(Fault::cancelled()),
            result => result,
        }
    }

    #[expect(clippy::too_many_arguments, reason = "feeds one package stream with optional carried save guard")]
    #[optimize(size)]
    fn feed(
        &self,
        reader: &mut dyn Source,
        mut prefix: Prefix,
        active: &Active,
        name: &str,
        counted: Counted,
        carried: Option<SaveGuard>,
        kept: &mut Left,
    ) -> Result<Installed> {
        let mut check = Check::of(&prefix);
        let mut seed = prefix.seed.take();
        if seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) {
            active.transfer.set_needs_seed(true);
        }
        let (sink, save) = self.open_with(&prefix, active, name, carried, kept, reader)?;
        let (title, media) = (prefix.title, prefix.media());
        drop(prefix);
        let traffic = (counted == Counted::Network).then_some(self.state.as_ref());
        let source = &mut Checked::new(reader, check.as_mut(), seed.as_mut(), Some(&active.transfer));
        let (result, sink) = pump::upload(self.system.as_ref(), traffic, &active.transfer, source, sink);
        if let Err(error) = result {
            sink.cancel();
            save.kept_on_failure(name, kept);
            return Err(error.into());
        }
        let needs_seed = seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) || active.transfer.needs_seed();
        self.close(sink, active, Closing { title, media, name: name.into(), check, needs_seed, save }, kept)
    }
}
