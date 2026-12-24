//! Where a link's bytes go, kept across tries.

use std::io;
use std::sync::Arc;

use super::address::Hop;
use super::fetch::Try;
use super::part::{self, Checkpointed, Tally};
use super::proof::{Proof, Validator};
use super::record::{Landing, Record};
use super::{ICON, Incoming};
use crate::card;
use crate::cia;
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Arrival, Replacing};
use crate::install::prefix::{Checked, Prefix};
use crate::install::run::Closing;
use crate::install::saves::SaveGuard;
use crate::install::{Counted, Installed, Installer};
use crate::loader;
use crate::paths;
use crate::platform::{FileWrite, Fs, InstallSink, Media, Package};
use crate::pump::{self, Buffer, Reader, Sink};
use crate::smdh;
use crate::state::{Active, Note, SaveNote, Transfer, UploadClaim};

/// Counts what the system's installer took.
struct Counting {
    inner: Box<dyn InstallSink>,
    tally: Arc<Tally>,
}

impl InstallSink for Counting {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.tally.count(buffer.len(), self.inner.write(buffer))
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.inner.finish()
    }

    fn cancel(self: Box<Self>) {
        self.inner.cancel();
    }
}

/// The two ways a link's bytes go.
pub(super) enum Way {
    /// Into the system's installer as they arrive.
    Stream { title: u64, media: Media, save: SaveGuard },
    /// Into a part on the card, landed once whole.
    Part {
        id: String,
        landing: Landing,
        /// Keeps other writers off a launcher file's path.
        _claim: Option<UploadClaim>,
    },
}

/// A link's bytes so far, and what comes next.
pub(super) struct Going {
    pub way: Way,
    pub sink: Sink,
    pub tally: Arc<Tally>,
    /// The whole file's bytes, once known.
    pub length: Option<u64>,
    pub validator: Option<Validator>,
    /// Where the bytes held came from.
    pub hop: Option<Hop>,
    /// Watches a CIA stream or part for the seed flag.
    pub seed: Option<cia::SeedWatch>,
    /// Unwritten head bytes staged until the first pump block.
    pub pending: Option<(Buffer, usize)>,
}

impl Going {
    /// Into the system's installer, after the `held` bytes it took.
    pub fn stream(sink: Sink, held: u64, title: u64, media: Media, save: SaveGuard) -> Box<Going> {
        let tally = Tally::starting_at(held);
        let sink = match sink {
            Sink::Install(inner) => Sink::Install(Box::new(Counting { inner, tally: tally.clone() })),
            other => other,
        };
        Box::new(Going {
            way: Way::Stream { title, media, save },
            sink,
            tally,
            length: None,
            validator: None,
            hop: None,
            seed: None,
            pending: None,
        })
    }

    /// Into part `id`'s `file`, after the bytes `record` names.
    #[optimize(size)]
    pub fn part(
        fs: Arc<dyn Fs>,
        file: Box<dyn FileWrite>,
        id: &str,
        landing: Landing,
        claim: Option<UploadClaim>,
        record: Option<Record>,
    ) -> Box<Going> {
        let tally = Tally::starting_at(record.as_ref().map_or(0, |record| record.flushed));
        let length = record.as_ref().map(|kept| kept.length);
        let validator = record.as_ref().and_then(|kept| kept.validator.clone());
        let hop = record.as_ref().and_then(|kept| kept.hop);
        let writer = Checkpointed { file, fs, id: id.into(), record, tally: tally.clone(), since: 0 };
        let way = Way::Part { id: id.into(), landing, _claim: claim };
        Box::new(Going {
            way,
            sink: Sink::File(Box::new(writer)),
            tally,
            length,
            validator,
            hop,
            seed: None,
            pending: None,
        })
    }

    pub fn held(&self) -> u64 {
        self.tally.held()
    }

    pub fn is_stream(&self) -> bool {
        matches!(self.way, Way::Stream { .. })
    }

    pub fn is_whole(&self) -> bool {
        self.length == Some(self.held())
    }

    /// What a next try asks; none without proof.
    pub fn proof(&self) -> Option<Proof> {
        let (length, validator, hop) = (self.length?, self.validator.clone()?, self.hop?);
        let proof = Proof { from: self.held(), length, validator, hop };
        proof.rest().map(|_| proof)
    }

    /// Stages a read prefix buffer for the first pump block.
    pub fn stage_buffer(&mut self, buffer: Buffer, length: usize) {
        self.pending = Some((buffer, length));
    }

    /// Stages short head bytes for the first pump block.
    pub fn stage_bytes(&mut self, bytes: &[u8]) {
        let mut buffer = Buffer::default();
        buffer[..bytes.len()].copy_from_slice(bytes);
        self.pending = Some((buffer, bytes.len()));
    }
}

/// Whether a refusal passes, so a whole part stays.
pub(super) fn keeps_whole(fault: &Fault) -> bool {
    matches!(fault.failure, Failure::SdFull | Failure::NandFull | Failure::BatteryCritical)
}

impl Installer {
    /// Pumps `incoming` on into what `going` writes.
    pub(super) fn pump_into(&self, going: &mut Going, incoming: &mut Incoming<'_>, running: &Active) -> io::Result<()> {
        let sink = std::mem::replace(&mut going.sink, Sink::Lost);
        let source = &mut Checked::new(incoming, None, going.seed.as_mut(), Some(&running.transfer));
        let (pumped, sink) = match going.pending.take() {
            Some(head) => pump::upload_prefixed(self.system.as_ref(), None, &running.transfer, head, source, sink),
            None => pump::upload(self.system.as_ref(), None, &running.transfer, source, sink),
        };
        going.sink = sink;
        pumped.map(drop)
    }

    /// Installs or places what `going` holds whole.
    #[optimize(size)]
    pub(super) fn complete(
        &self,
        going: Box<Going>,
        at: &Try<'_>,
        running: &mut Active,
        kept: &mut Option<String>,
    ) -> Result<Installed> {
        let held = going.held();
        let Going { way, sink, validator, hop, seed, .. } = *going;
        let (id, landing) = match way {
            Way::Stream { title, media, save } => {
                let needs_seed = seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) || running.transfer.needs_seed();
                let closing = Closing { title, media, name: at.name.into(), check: None, needs_seed, save };
                return self.close(sink, running, closing, kept);
            }
            Way::Part { id, landing, _claim } => (id, landing),
        };
        let (finished, landed) = match sink.finish().map_err(Fault::from) {
            Ok(()) => (
                true,
                match &landing {
                    Landing::Install => self.install_part(&id, at.name, running, kept),
                    Landing::Place(target) => self.place_part(&id, target, running),
                },
            ),
            Err(fault) => (false, Err(fault)),
        };
        let is_kept = match &landed {
            Ok(_) => false,
            Err(_) if self.is_closing() => true,
            Err(fault) if fault.is_cancelled() => !running.transfer.is_cancelled_alone(),
            Err(fault) => keeps_whole(fault),
        };
        let fs = self.fs.as_ref();
        let has_record = part::read_record(fs, &id).is_some();
        if !is_kept || (!finished && !has_record) {
            part::remove(fs, &id);
        } else if !has_record {
            // Listed like any kept part, though it cannot go on.
            let (link, is_whole_link) = (at.shown.to_string(), at.link == at.shown);
            let record = Record { link, landing, length: held, validator, flushed: held, hop, is_whole_link };
            let saved = part::write_record(fs, &id, &record);
            if saved.is_err() {
                part::remove(fs, &id);
            }
            self.state.log_err(saved, |cause| Note::save_failed(&id, cause));
        }
        landed
    }

    /// Installs a whole part from the card, its own row.
    fn install_part(&self, id: &str, name: &str, running: &mut Active, kept: &mut Option<String>) -> Result<Installed> {
        let file = self.fs.open(&part::data_path(id))?;
        let size = file.size();
        let mut reader = Reader { file, offset: 0, remaining: size };
        let mut prefix = Prefix::read_as(&mut reader, Package::Cia)?;
        prefix.validate_free(self.system.as_ref(), self.fs.as_ref(), &self.state, Some(size), 0)?;
        prefix.vouch(self.system.as_ref(), None)?;
        self.state.aim_update(prefix.update_target(self.system.as_ref()));
        let versions = prefix.versions(self.system.as_ref());
        let installing = self.state.begin_install(None, name, size, versions);
        self.mark_transfer(&installing.transfer, &prefix, versions);
        if running.transfer.needs_seed() {
            installing.transfer.set_needs_seed(true);
        }
        installing.transfer.carry_cancel(&running.transfer);
        installing.transfer.mark_part(false);
        *running = installing;
        self.consume(&mut reader, prefix, running, name, Counted::Local, kept)
    }

    /// Moves a whole part onto `target`, the old to undo.
    fn place_part(&self, id: &str, target: &str, running: &Active) -> Result<Installed> {
        let (fs, part) = (self.fs.as_ref(), part::data_path(id));
        let checked = match fs.stat(&part)?.size {
            _ if !target.ends_with(ICON) => loader::check_program(fs, &part).map_err(Fault::from),
            size if size == smdh::SIZE as u64 => Ok(()),
            _ => Err(Failure::ConnectionClosed.into()),
        };
        checked?;
        card::ensure_dirs(fs, paths::parent(target))?;
        let at = Replacing { fs, card: Some(fs), state: &self.state, transfer: &running.transfer, moved_from: None };
        files::replace(&at, target, Arrival::Renamed(&part))?;
        self.state.log(Note::homebrew_placed(target));
        Ok(Installed {
            title: 0,
            media: Media::Sd,
            is_restarting: false,
            stale: self.await_listing(),
            dsiware: None,
            needs_seed: false,
            save: SaveNote::None,
            save_backup: None,
        })
    }

    /// Ends `going` short: a stream is undone, a part judged.
    pub(super) fn end_short(&self, going: Box<Going>, transfer: &Transfer, name: &str, kept: &mut Option<String>) {
        let Going { way, mut sink, .. } = *going;
        let Way::Part { id, .. } = way else {
            sink.cancel();
            if let Way::Stream { save, .. } = way {
                *kept = save.kept_on_failure(name);
            }
            return;
        };
        // Only its own Cancel removes; any other stop keeps.
        let is_kept = !transfer.is_cancelled_alone() || self.is_closing();
        let can_go_on = part::read_record(self.fs.as_ref(), &id).is_some_and(|record| record.validator.is_some());
        if is_kept && can_go_on {
            if let Sink::File(file) = &mut sink {
                self.state.log_err(file.sync(), |cause| Note::save_failed(&part::record_path(&id), cause));
            }
            return;
        }
        drop(sink);
        part::remove(self.fs.as_ref(), &id);
    }
}
