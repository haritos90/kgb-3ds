//! A link's whole answer: what it is, where it goes.

use std::io::{self, Read};

use super::fetch::{Heard, Try};
use super::going::{self, Going};
use super::part::{self, Kept};
use super::proof;
use super::record::{Landing, MOST_RECORD_BYTES, Record};
use super::{Address, Content, ICON, Incoming, MAGIC_BYTES, MOST_TICKET_BYTES, PROGRAM, content, read_head};
use crate::card::{self, FAT_FILE_MAX_BYTES, dirs::DOWNLOADS};
use crate::cia;
use crate::failure::{Failure, Fault, Result};
use crate::files::FREE_RESERVE_BYTES;
use crate::install::Installer;
use crate::install::prefix::{Prefix, homebrew_target};
use crate::install::saves::Left;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{FileWrite, Media, Package};
use crate::pump::Reader;
use crate::state::{Active, UploadClaim, Versions};
use crate::undo::{Room, Takes};
use crate::{smdh, title_id, undo};

/// Free room a CIA of `whole` bytes needs file-first.
pub(super) fn room_first(whole: u64, title: u64, cluster: Option<u64>) -> u64 {
    // The part, its record and the record's next copy.
    let record = undo::file_most(MOST_RECORD_BYTES as u64, cluster);
    let held = [undo::file_most(whole, cluster), record, record];
    // Plus the card install's room and margin.
    held.into_iter().chain([title, FREE_RESERVE_BYTES]).fold(0, u64::saturating_add)
}

/// Whether a CIA goes to the card first.
fn goes_to_card(whole: u64, title: u64, free: u64, cluster: Option<u64>) -> bool {
    (part::CHECKPOINT_BYTES..=FAT_FILE_MAX_BYTES).contains(&whole) && room_first(whole, title, cluster) <= free
}

/// The record a part starts with; none without a validator.
fn recorded(at: &Try<'_>, heard: &Heard<'_>, landing: Landing, length: Option<u64>) -> Option<Record> {
    Some(Record {
        link: at.shown.to_string(),
        landing,
        length: length?,
        validator: Some(proof::validator_of(heard.said)?),
        flushed: 0,
        hop: Some(heard.hop),
        is_whole_link: at.link == at.shown,
    })
}

/// Turns a full-card I/O error into `SdFull`.
fn sd_fault(error: io::Error) -> Fault {
    if error.kind() == io::ErrorKind::StorageFull { Failure::SdFull.into() } else { error.into() }
}

impl Installer {
    /// Reads a whole answer's head and readies where it goes.
    pub(super) fn begin(
        &self,
        at: &Try<'_>,
        heard: &Heard<'_>,
        incoming: &mut Incoming<'_>,
        running: &Active,
        kept: &mut Left,
    ) -> Result<Box<Going>> {
        let mut head = [0; MAGIC_BYTES];
        let read = read_head(incoming, &mut head)?;
        let head = &head[..read];
        let going = match content(head) {
            Some(Content::Package(package)) => self.begin_package(at, incoming, head, package, heard, running, kept),
            Some(Content::Homebrew(extension)) => {
                let target = self.homebrew_place(heard.from, extension)?;
                self.begin_homebrew(at, incoming, head, target, heard, running)
            }
            None => Err(Failure::UnsupportedPackage.into()),
        };
        going.map(|mut going| {
            going.hop = Some(heard.hop);
            going
        })
    }

    /// A CIA to a part if room allows, else streamed.
    #[expect(clippy::too_many_arguments, reason = "takes the HTTP answer state, package kind and backup sink")]
    #[optimize(size)]
    fn begin_package(
        &self,
        at: &Try<'_>,
        incoming: &mut Incoming<'_>,
        head: &[u8],
        package: Package,
        heard: &Heard<'_>,
        running: &Active,
        kept: &mut Left,
    ) -> Result<Box<Going>> {
        let (length, validator) = (incoming.ends_at, proof::validator_of(heard.said));
        if package == Package::Ticket && length.is_some_and(|length| length > MOST_TICKET_BYTES) {
            return Err(Failure::TooLarge.into());
        }
        let mut prefix = Prefix::read_as(&mut head.chain(&mut *incoming), package)?;
        let system = self.system.as_ref();
        // A site's word never frees room from the undo space.
        prefix.validate_free(system, self.fs.as_ref(), &self.state, length, 0)?;
        prefix.vouch(system, None)?;
        self.state.aim_update(prefix.update_target(system));
        let whole = length.unwrap_or(prefix.total);
        if package == Package::Cia {
            incoming.ends_at = Some(whole);
        } else {
            incoming.most = Some((MOST_TICKET_BYTES, Failure::TooLarge));
        }
        running.transfer.set_total(whole);
        let versions = prefix.versions(system);
        running.transfer.set_versions(versions);
        self.mark_transfer(&running.transfer, &prefix, versions);
        let seed = prefix.seed.take();
        let title = if prefix.media() == Media::Sd { whole } else { 0 };
        let (free, cluster) = (undo::spare(self.fs.as_ref(), &self.state)?, self.fs.cluster());
        if package == Package::Cia && goes_to_card(whole, title, free, cluster) {
            let record = recorded(at, heard, Landing::Install, Some(whole));
            running.transfer.mark_part(true);
            let mut going = self.open_part(at.id, Landing::Install, None, record, Some(whole))?;
            going.stage_buffer(prefix.buffer, prefix.length);
            going.seed = seed;
            return Ok(going);
        }
        let (held, title, media) = (prefix.length as u64, prefix.title, prefix.media());
        let (sink, save) = self.open(&prefix, running, at.name, kept)?;
        let mut going = Going::stream(sink, held, title, media, save);
        let length = if package == Package::Cia { Some(whole) } else { length };
        going.length = length;
        going.validator = validator;
        going.seed = seed;
        Ok(going)
    }

    /// Where a link's launcher file lands, by its name.
    fn homebrew_place(&self, link: &Address, extension: &str) -> Result<String> {
        let file = link.file_name().unwrap_or_default();
        let program = homebrew_target(self.fs.as_ref(), &format!("{}.{PROGRAM}", paths::stem(&file)))?;
        Ok(format!("{}.{extension}", paths::stem(&program)))
    }

    /// A `.3dsx` or `.smdh` to a part, placed once whole.
    #[optimize(size)]
    fn begin_homebrew(
        &self,
        at: &Try<'_>,
        incoming: &mut Incoming<'_>,
        head: &[u8],
        target: String,
        heard: &Heard<'_>,
        running: &Active,
    ) -> Result<Box<Going>> {
        let length = incoming.ends_at;
        let claim = self.state.claim(&target, None, false).ok_or(Failure::UploadInProgress)?;
        let fs = self.fs.as_ref();
        card::spares_fit(fs, &target, &part::data_path(at.id), card::metadata(fs, &target)?.is_some())?;
        let bound = if target.ends_with(ICON) { smdh::SIZE as u64 } else { FAT_FILE_MAX_BYTES };
        if length.is_some_and(|length| length > bound) {
            return Err(Failure::TooLarge.into());
        }
        // Free room alone; the reserve keeps the replaced file.
        let free = undo::spare(fs, &self.state)?.saturating_sub(FREE_RESERVE_BYTES);
        let most = if free < bound { (free, Failure::SdFull) } else { (bound, Failure::TooLarge) };
        if length.unwrap_or(head.len() as u64) > most.0 {
            return Err(most.1.into());
        }
        incoming.most = Some(most);
        running.transfer.set_total(length.unwrap_or(0));
        let landing = Landing::Place(target);
        let record = recorded(at, heard, landing.clone(), length);
        running.transfer.mark_part(true);
        let mut going = self.open_part(at.id, landing, Some(claim), record, length)?;
        going.stage_bytes(head);
        Ok(going)
    }

    /// Starts part `id` afresh, its record before it.
    fn open_part(
        &self,
        id: &str,
        landing: Landing,
        claim: Option<UploadClaim>,
        record: Option<Record>,
        length: Option<u64>,
    ) -> Result<Box<Going>> {
        let fs = self.fs.as_ref();
        card::ensure_dirs(fs, DOWNLOADS)?;
        part::remove(fs, id);
        let opened = match &record {
            Some(record) => part::write_record(fs, id, record),
            None => Ok(()),
        };
        let file =
            opened.and_then(|()| self.part_file(id, 0, length.unwrap_or(0))).inspect_err(|_| part::remove(fs, id))?;
        Ok(Going::part(self.fs.clone(), file, id, landing, claim, record))
    }

    /// Part `id`'s file from `start`, in free room alone.
    #[optimize(size)]
    fn part_file(&self, id: &str, start: u64, coming: u64) -> io::Result<Box<dyn FileWrite>> {
        let room = Room::shared(&self.fs, &self.state, coming, 0, Takes::Nothing)?;
        room.file(self.fs.as_ref(), &part::data_path(id), start, coming)
    }

    /// The kept part a job goes on from, if any.
    #[optimize(size)]
    pub(super) fn take_up(&self, at: &Try<'_>, running: &mut Active) -> Result<Option<Box<Going>>> {
        let _owned = self.downloads.locked();
        self.state.take_unfinished(at.id);
        let fs = self.fs.as_ref();
        let Some(kept) = part::inspect(fs, at.id, at.shown) else { return Ok(None) };
        let (claim, versions, dsiware, seed) = match &kept.record.landing {
            Landing::Install => match self.check_kept(at.id, &kept.record, kept.safe) {
                Ok(Some(KeptHead { versions, dsiware, seed })) => (None, versions, dsiware, seed),
                // An unreadable head proves nothing: it starts again.
                Ok(None) => {
                    part::remove(fs, at.id);
                    return Ok(None);
                }
                Err(fault) => {
                    if !going::keeps_whole(&fault) {
                        part::remove(fs, at.id);
                    }
                    return Err(fault);
                }
            },
            Landing::Place(target) => {
                let extension = target.rsplit_once('.').map_or("", |(_, extension)| extension);
                let link = Address::parse(at.link)?;
                // A file now landing elsewhere starts again.
                if self.homebrew_place(&link, extension).ok().as_ref() != Some(target) {
                    part::remove(fs, at.id);
                    return Ok(None);
                }
                let claim = Some(self.state.claim(target, None, false).ok_or(Failure::UploadInProgress)?);
                (claim, Versions::default(), None, None)
            }
        };
        let Kept { record, safe, .. } = part::cut(fs, at.id, kept).map_err(sd_fault)?;
        let file = self.part_file(at.id, safe, record.length - safe).map_err(sd_fault)?;
        let resumed = self.state.begin_resumed(at.name, record.length, safe);
        resumed.transfer.carry_cancel(&running.transfer);
        resumed.transfer.set_versions(versions);
        resumed.transfer.set_dsiware(dsiware);
        if seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) {
            resumed.transfer.set_needs_seed(true);
        }
        *running = resumed;
        let landing = record.landing.clone();
        let mut going = Going::part(self.fs.clone(), file, at.id, landing, claim, Some(record));
        going.seed = seed;
        Ok(Some(going))
    }

    /// Refuses a kept CIA like a fresh download's head.
    fn check_kept(&self, id: &str, record: &Record, safe: u64) -> Result<Option<KeptHead>> {
        let path = part::data_path(id);
        let file = self.fs.open(&path)?;
        let mut reader = Reader { file, offset: 0, remaining: safe };
        let Ok(mut prefix) = Prefix::read_as(&mut reader, Package::Cia) else { return Ok(None) };
        let system = self.system.as_ref();
        let coming = record.length - safe;
        prefix.validate_free(system, self.fs.as_ref(), &self.state, Some(record.length), coming)?;
        if prefix.media() == Media::Nand && coming > undo::spare(self.fs.as_ref(), &self.state)? {
            return Err(Failure::SdFull.into());
        }
        prefix.vouch(system, None)?;
        self.state.aim_update(prefix.update_target(system));
        let versions = prefix.versions(system);
        let dsiware = self.dsiware_past(prefix.title, versions);
        let seed = (!title_id::is_dsiware(prefix.title))
            .then(|| cia::SeedWatch::resume(self.fs.as_ref(), &path, safe))
            .flatten();
        Ok(Some(KeptHead { versions, dsiware, seed }))
    }
}

/// What a kept CIA's head told before resuming.
struct KeptHead {
    versions: Versions,
    dsiware: Option<usize>,
    seed: Option<cia::SeedWatch>,
}

#[cfg(test)]
mod tests;
