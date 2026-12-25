//! Archives on the card, extracted as one job.

pub mod members;
pub mod pack;
mod rar;
mod sevenz;
mod zip;

use crate::failure::{Failure, Fault};
use std::cell::{Cell, OnceCell};
use std::io;
use std::sync::Arc;

use crate::card::{self, discard, ensure_dir, read_exact_at};
use crate::file_type::Format;
use crate::files;
use crate::paths::{self, is_valid_name};
use crate::platform::{FileRead, FileWrite, Fs};
use crate::pump::{self, BUFFER_SIZE, Buffer};
use crate::state::Note;
use crate::state::{Job, JobEnd, Kind, Reach, State, Subject, Transfer};
use crate::storage::{self, Unpack};
use crate::undo::{self, Cluster, Deleting, Item, Kind as UndoKind, Room};

/// Kept free for transfers while a decoder runs.
const RESERVE_BYTES: usize = 8 << 20;
const MAX_DECODER_BYTES: usize = 48 << 20;
const BUDGET_STEP_BYTES: usize = 4 << 20;

/// The largest dictionary to advise when repacking.
const ADVISED_DICTIONARY_BYTES: u64 = 16 << 20;
/// What a 7z decoder holds besides its dictionary, at most.
const DECODER_EXTRA_BYTES: u64 = 128 * 1024;
/// The smallest size worth advising.
const ADVISED_FLOOR_BYTES: u64 = 1 << 20;

/// What an archive holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contents {
    pub files: u64,
    /// Their size once unpacked.
    pub bytes: u64,
}

/// Why the console cannot unpack an archive; sizes in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A 7z dictionary too large; `advised` would fit.
    SmallerDictionary { dictionary: u64, advised: u64 },
    /// Held in memory and too large; `advised` would fit.
    AnotherFormat { size: u64, advised: u64 },
}

impl Refusal {
    /// A dictionary the memory in `budget` cannot hold.
    fn dictionary(dictionary: u64, budget: u64) -> Refusal {
        let room = budget.saturating_sub(DECODER_EXTRA_BYTES);
        // 7-Zip offers dictionary sizes in powers of two.
        let fitting = if room == 0 { 0 } else { 1 << room.ilog2() };
        let advised = fitting.clamp(ADVISED_FLOOR_BYTES, ADVISED_DICTIONARY_BYTES);
        Refusal::SmallerDictionary { dictionary, advised }
    }

    /// An archive of `size` bytes that takes `needed` to unpack.
    fn held(size: u64, needed: u64, budget: u64) -> Refusal {
        // An archive alike, scaled down to the budget.
        let fitting = u128::from(size) * u128::from(budget) / u128::from(needed.max(1));
        let whole = u64::try_from(fitting).unwrap_or(u64::MAX) >> 20 << 20;
        Refusal::AnotherFormat { size, advised: whole.max(ADVISED_FLOOR_BYTES) }
    }
}

/// Why an extraction stopped.
#[derive(Debug)]
enum ExtractError {
    Refused(Refusal),
    Io(io::Error),
}

impl From<io::Error> for ExtractError {
    fn from(error: io::Error) -> ExtractError {
        ExtractError::Io(error)
    }
}

impl From<Refusal> for ExtractError {
    fn from(refusal: Refusal) -> ExtractError {
        ExtractError::Refused(refusal)
    }
}

/// What is learnt of an archive before extracting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inspection {
    /// None when the archive is too large to read.
    pub contents: Option<Contents>,
    /// None when the console can unpack it.
    pub refusal: Option<Refusal>,
}

/// Memory a decoder may take now, as the allocator answers.
fn budget() -> u64 {
    let fits = |bytes: &usize| Vec::<u8>::new().try_reserve_exact(bytes + RESERVE_BYTES).is_ok();
    let mut sizes = (1..=MAX_DECODER_BYTES / BUDGET_STEP_BYTES).rev().map(|steps| steps * BUDGET_STEP_BYTES);
    sizes.find(fits).unwrap_or(0) as u64
}

/// An extracted file staged into aligned whole blocks.
struct Output<'a> {
    file: &'a mut dyn FileWrite,
    transfer: &'a Transfer,
    stage: Option<Buffer>,
    held: usize,
}

impl<'a> Output<'a> {
    fn new(file: &'a mut dyn FileWrite, transfer: &'a Transfer) -> Output<'a> {
        Output { file, transfer, stage: None, held: 0 }
    }

    fn write_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        pump::stop_if_cancelled(self.transfer)?;
        self.file.write(bytes)?;
        self.transfer.add(bytes.len());
        Ok(())
    }

    fn write(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        pump::stop_if_cancelled(self.transfer)?;
        while !bytes.is_empty() {
            if self.held == 0 && bytes.len() >= BUFFER_SIZE {
                self.write_raw(&bytes[..BUFFER_SIZE])?;
                bytes = &bytes[BUFFER_SIZE..];
                continue;
            }
            let stage = self.stage.get_or_insert_default();
            let take = bytes.len().min(BUFFER_SIZE - self.held);
            stage[self.held..self.held + take].copy_from_slice(&bytes[..take]);
            self.held += take;
            bytes = &bytes[take..];
            if self.held == BUFFER_SIZE {
                self.flush()?;
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.held == 0 {
            return Ok(());
        }
        pump::stop_if_cancelled(self.transfer)?;
        if let Some(stage) = self.stage.as_ref() {
            self.file.write(&stage[..self.held])?;
            self.transfer.add(self.held);
            self.held = 0;
        }
        Ok(())
    }

    /// Writes everything `from` yields.
    fn fill(&mut self, from: &mut dyn io::Read) -> io::Result<()> {
        loop {
            pump::stop_if_cancelled(self.transfer)?;
            let stage = self.stage.get_or_insert_default();
            match from.read(&mut stage[self.held..])? {
                0 => return Ok(()),
                n => {
                    self.held += n;
                    if self.held == BUFFER_SIZE {
                        self.flush()?;
                    }
                }
            }
        }
    }
}

/// Where an archive's entries go.
trait Target {
    fn transfer(&self) -> &Transfer;
    /// Whether the entry `name` is unpacked at all.
    fn wants(&self, _name: &str) -> io::Result<bool> {
        Ok(true)
    }
    /// Readies room for wanted files' sizes and folders; their bytes.
    fn begin(&self, entries: &[Option<u64>]) -> io::Result<u64>;
    fn folder(&self, name: &str) -> io::Result<()>;
    /// Writes one file through `fill`; a failure leaves none.
    fn file(&self, name: &str, size: u64, fill: &mut dyn FnMut(&mut Output) -> io::Result<()>) -> io::Result<()>;
}

/// Whether `out` takes the entry `name`, unless cancelled.
fn wants(out: &dyn Target, name: &str) -> io::Result<bool> {
    pump::stop_if_cancelled(out.transfer())?;
    out.wants(name)
}

/// Sizes as archives state them, which may pass any bound.
fn sum(sizes: impl Iterator<Item = u64>) -> u64 {
    sizes.fold(0, u64::saturating_add)
}

/// Reads `from` to its end; what it yields is dropped.
fn pass(from: &mut dyn io::Read, transfer: &Transfer) -> io::Result<()> {
    let mut buffer = Buffer::default();
    loop {
        pump::stop_if_cancelled(transfer)?;
        if from.read(&mut buffer)? == 0 {
            return Ok(());
        }
    }
}

/// Fills the file `made` at `to`; a failure leaves none.
fn write_file(
    fs: &dyn Fs,
    to: &str,
    made: io::Result<Box<dyn FileWrite + '_>>,
    transfer: &Transfer,
    fill: &mut dyn FnMut(&mut Output) -> io::Result<()>,
) -> io::Result<()> {
    let written = made.and_then(|mut file| {
        let mut output = Output::new(file.as_mut(), transfer);
        fill(&mut output)?;
        output.flush()?;
        file.finish()
    });
    if written.is_err() {
        discard(fs, to);
    }
    written
}

/// The folder that entries land in.
struct Destination<'a> {
    fs: &'a dyn Fs,
    /// The card with its undo space, which `fs` may hide.
    sd: &'a dyn Fs,
    state: &'a State,
    root: &'a str,
    /// Holds the entries until the archive is through.
    spare: String,
    transfer: &'a Transfer,
    /// Made for the archive; else existing files stay.
    is_new: bool,
    /// Files written whole so far.
    kept: Cell<u64>,
    /// For all entries on the card; planned as unpacking begins.
    room: OnceCell<Option<Room<'a>>>,
}

impl Destination<'_> {
    /// Makes folder `path` in the archive's room, unless there.
    fn make_folder(&self, path: &str) -> io::Result<()> {
        let Some(room) = self.room.get().and_then(Option::as_ref) else { return ensure_dir(self.fs, path) };
        match card::metadata(self.fs, path)? {
            None => room.folder(self.fs, path),
            Some(found) if found.is_folder => Ok(()),
            Some(_) => Err(card::exists_already()),
        }
    }

    /// Where `name` waits and lands; refuses an escape.
    fn place(&self, name: &str) -> io::Result<[String; 2]> {
        pump::stop_if_cancelled(self.transfer)?;
        let parts: Vec<&str> = name.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
        let Some((last, folders)) = parts.split_last().filter(|_| parts.iter().all(|part| is_valid_name(part))) else {
            return Err(Failure::ArchiveNameRefused.invalid());
        };
        let to = parts.iter().fold(self.root.to_string(), |path, part| paths::join(&path, part));
        // Only the undo space's own code writes inside it.
        if storage::is_undo(&to) {
            return Err(Failure::UndoPrivate.io(io::ErrorKind::PermissionDenied));
        }
        let mut path = self.spare.clone();
        for folder in folders {
            path = paths::join(&path, folder);
            self.make_folder(&path)?;
        }
        Ok([paths::join(&path, last), to])
    }

    /// Lands the whole files; a new folder is renamed once.
    fn settle(&self) -> io::Result<()> {
        if self.is_new { self.fs.rename(&self.spare, self.root) } else { files::merge(self.fs, &self.spare, self.root) }
    }
}

impl Target for Destination<'_> {
    fn transfer(&self) -> &Transfer {
        self.transfer
    }

    /// Plans room for all entries; makes the spare folder.
    #[optimize(size)]
    fn begin(&self, entries: &[Option<u64>]) -> io::Result<u64> {
        let total = sum(entries.iter().copied().flatten());
        let held = Cluster::of(self.sd).all(&mut entries.iter().copied().chain([None]));
        self.room.set(Room::at(self.sd, self.state, self.root, held, 0)?).ok();
        self.transfer.set_total(total);
        self.make_folder(&self.spare)?;
        Ok(total)
    }

    fn folder(&self, name: &str) -> io::Result<()> {
        self.make_folder(&self.place(name)?[0])
    }

    fn file(&self, name: &str, size: u64, fill: &mut dyn FnMut(&mut Output) -> io::Result<()>) -> io::Result<()> {
        let [spare, to] = self.place(name)?;
        if !self.is_new {
            card::refuse_taken(self.fs, &to)?;
        }
        let room = self.room.get().and_then(Option::as_ref);
        write_file(self.fs, &spare, undo::create(self.fs, room, &spare, size), self.transfer, fill)?;
        self.kept.set(self.kept.get() + 1);
        Ok(())
    }
}

/// Unpacks what `out` wants of `file`; returns its bytes.
#[optimize(size)]
fn unpack(file: Box<dyn FileRead>, format: Format, out: &dyn Target, budget: u64) -> Result<u64, ExtractError> {
    match format {
        Format::Zip => zip::extract(file, out).map_err(ExtractError::Io),
        Format::SevenZip => sevenz::extract(file, out, budget),
        Format::Rar => rar::extract(file, out, budget),
    }
}

/// Bytes written into `out`.
fn run(archive: &str, out: &Destination, budget: u64) -> Result<u64, ExtractError> {
    let format = Format::of(archive).ok_or_else(|| Failure::NotAnArchive.invalid())?;
    if out.is_new {
        card::refuse_taken(out.fs, out.root)?;
    }
    let extracted = unpack(out.fs.open(archive)?, format, out, budget);
    // A stopped archive keeps its whole files, if any.
    let settled = if extracted.is_ok() || out.kept.get() > 0 { out.settle() } else { Ok(()) };
    discard(out.fs, &out.spare);
    let bytes = extracted?;
    Ok(settled.map(|()| bytes)?)
}

/// Extracting `archive`, as the job list shows it.
pub fn job(archive: &str) -> Job {
    Job::new(Kind::Extract, Subject::Name(paths::name(archive).into()))
}

#[optimize(size)]
fn extract_with_budget(
    fs: &dyn Fs,
    sd: &dyn Fs,
    state: &Arc<State>,
    archive: &str,
    budget: u64,
    how: Unpack,
    reach: Reach,
) {
    let (name, folder) = (paths::name(archive), paths::parent(archive));
    let root = how.destination(archive);
    let active = state.begin(job(archive), 0, reach);
    let transfer = &active.transfer;
    let copies = state.copies_in(sd, folder);
    // Short: the names inside grow by its length.
    let spare = card::spare_path(&paths::join(folder, "zip"));
    let spare = card::free_beside(fs, &spare, false, 1).unwrap_or(spare);
    let is_new = how.is_into_folder;
    let out =
        Destination { fs, sd, state, root: &root, spare, transfer, is_new, kept: Cell::new(0), room: OnceCell::new() };
    let extracted = run(archive, &out, budget);
    let kept = out.kept.get();
    drop(out);
    copies.end(extracted.is_ok());
    let is_whole = extracted.is_ok() && !active.transfer.is_cancelled();
    let end = match &extracted {
        _ if active.transfer.is_cancelled() => JobEnd::Cancelled,
        Ok(_) => JobEnd::Done,
        Err(ExtractError::Refused(_)) => JobEnd::Failed(Failure::ArchiveTooLarge.into()),
        Err(ExtractError::Io(error)) => JobEnd::Failed(Fault::of_io(error)),
    };
    match extracted {
        _ if active.transfer.is_cancelled() => state.log(Note::extract_cancelled(name, kept)),
        Ok(bytes) => state.log(Note::extract_done(name, bytes)),
        Err(ExtractError::Refused(Refusal::SmallerDictionary { dictionary, advised })) => {
            state.log(Note::extract_dictionary_too_large(name, dictionary, advised));
        }
        Err(ExtractError::Refused(Refusal::AnotherFormat { .. })) => state.log(Note::extract_too_large(name)),
        Err(ExtractError::Io(error)) => state.log(Note::extract_failed(name, &error)),
    }
    if how.deletes_after && is_whole {
        match remove_archive(fs, state, archive, &active.transfer) {
            Ok(()) => state.log(Note::delete_done(Subject::Name(name.into()))),
            Err(error) => state.log(Note::delete_item_failed(name, &error)),
        }
    }
    active.end(end);
}

/// Deletes an extracted archive; into undo when it fits.
fn remove_archive(fs: &dyn Fs, state: &State, archive: &str, transfer: &Transfer) -> io::Result<()> {
    let items = vec![Item::stored(UndoKind::Deleted, archive, false, fs.stat(archive)?.size)];
    let mut deleting = Deleting::plan(fs, state, items);
    let deleted = deleting.delete(0, archive);
    deleting.close(transfer);
    deleted
}

/// Extracts `archive` on `fs`; `sd` takes the app's list.
pub fn extract(fs: &dyn Fs, sd: &dyn Fs, state: &Arc<State>, archive: &str, how: Unpack, reach: Reach) {
    extract_with_budget(fs, sd, state, archive, budget(), how, reach);
}

fn inspect_with_budget(fs: &dyn Fs, archive: &str, budget: u64) -> io::Result<Inspection> {
    let format = Format::of(archive).ok_or_else(|| Failure::NotAnArchive.invalid())?;
    let file = fs.open(archive)?;
    match format {
        Format::Zip => zip::inspect(file),
        Format::SevenZip => sevenz::inspect(file, budget),
        Format::Rar => rar::inspect(file, budget),
    }
}

/// What `archive` holds, and whether it unpacks here.
pub fn inspect(fs: &dyn Fs, archive: &str) -> io::Result<Inspection> {
    inspect_with_budget(fs, archive, budget())
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
