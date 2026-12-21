//! Copies a title's icon and ExeFS files to the card.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::{Arc, Mutex};

use crate::card::{self, dirs};
use crate::failure::{Failure, Fault};
use crate::files::{Arrival, FREE_RESERVE_BYTES, Replacing, replace};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{ExefsPart, FileRead, Fs, Media, Titles};
use crate::pump::stop_if_cancelled;
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject, Transfer, detail_size};
use crate::title_id;
use crate::undo;

/// The most one file may hold; it is read whole.
pub const FILE_MAX_BYTES: u64 = 16 << 20;
/// The icon's name as the Icon choice writes it.
pub const ICON_FILE: &str = "icon.smdh";

/// One export at a time writes the folders.
static EXPORT_JOB: Mutex<()> = Mutex::new(());

/// What an export writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The icon as `.smdh`.
    pub icon: bool,
    /// Every ExeFS file, by its own name.
    pub exefs: bool,
}

impl Wanted {
    pub fn is_empty(self) -> bool {
        !self.icon && !self.exefs
    }
}

/// The title an export reads, named as Activity shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: u64,
    pub media: Media,
    pub name: String,
}

/// One file to write: where from, and its name.
#[derive(Clone, Copy)]
struct Planned {
    part: ExefsPart,
    file: &'static str,
}

/// A planned file, open, its size known.
struct Opened {
    planned: Planned,
    file: Box<dyn FileRead>,
}

/// A file written beside its place, to land there.
struct Landing {
    part: String,
    path: String,
}

/// Where title `id`'s exports go.
#[optimize(size)]
pub fn folder(id: u64) -> String {
    paths::join(dirs::EXPORTS, &title_id::hex(id).to_string())
}

/// The files `wanted` names, in writing order.
#[optimize(size)]
fn planned(wanted: Wanted) -> Vec<Planned> {
    let icon = wanted.icon.then_some(Planned { part: ExefsPart::Icon, file: ICON_FILE });
    let exefs = ExefsPart::ALL.into_iter().filter(|_| wanted.exefs);
    icon.into_iter().chain(exefs.map(|part| Planned { part, file: part.name() })).collect()
}

/// Exports `wanted` of `source` as a job; the bytes written.
#[optimize(size)]
pub fn export(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &Arc<State>,
    source: &Source,
    wanted: Wanted,
) -> io::Result<u64> {
    let _alone = EXPORT_JOB.locked();
    let active = state.begin(Job::new(Kind::Export, Subject::Title(source.name.clone())), 0, Reach::Anywhere);
    let written = write_out(system, sd, state, source, wanted, &active.transfer);
    let end = match &written {
        Ok(bytes) => {
            state.log(Note::title_exported(&source.name, *bytes));
            JobEnd::Done
        }
        Err(_) if active.transfer.is_cancelled() => {
            state.log(Note::title_export_cancelled(&source.name));
            JobEnd::Cancelled
        }
        Err(error) => {
            state.log(Note::title_export_failed(&source.name, error));
            JobEnd::Failed(Fault::of_io(error))
        }
    };
    active.end(end);
    written
}

/// Opens each planned file, leaving out those the title lacks.
#[optimize(size)]
fn open_all(system: &dyn Titles, source: &Source, wanted: Wanted) -> io::Result<Vec<Opened>> {
    let mut first_error = None;
    let opened: Vec<Opened> = planned(wanted)
        .into_iter()
        .filter_map(|planned| match system.open_exefs(source.id, source.media, planned.part) {
            Ok(file) => Some(Opened { planned, file }),
            Err(error) => {
                first_error.get_or_insert(error);
                None
            }
        })
        .collect();
    // Nothing opened: the title itself could not be read.
    match first_error.filter(|_| opened.is_empty()) {
        Some(error) => Err(error),
        None => Ok(opened),
    }
}

/// Sizes first, then parts beside their places, then landing.
#[optimize(size)]
fn write_out(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &State,
    source: &Source,
    wanted: Wanted,
    transfer: &Transfer,
) -> io::Result<u64> {
    let opened = open_all(system, source, wanted)?;
    if let Some(over) = opened.iter().find(|one| one.file.size() > FILE_MAX_BYTES) {
        let detail = format!("{} {}", over.planned.part.name(), detail_size(over.file.size()));
        return Err(Failure::ExefsTooLarge.io_with(io::ErrorKind::FileTooLarge, detail));
    }
    let total: u64 = opened.iter().map(|one| one.file.size()).sum();
    transfer.add_total(total);
    let needed = total.saturating_add(FREE_RESERVE_BYTES);
    if undo::make_room(sd, state, needed).is_ok_and(|free| free < needed) {
        return Err(Failure::SdFull.io(io::ErrorKind::StorageFull));
    }
    let folder = folder(source.id);
    card::ensure_dirs(sd, &folder)?;
    let mut landings = Vec::new();
    let written = opened.into_iter().try_for_each(|mut one| {
        stop_if_cancelled(transfer)?;
        let bytes = read_whole(one.file.as_mut())?;
        let path = paths::join(&folder, one.planned.file);
        let landing = Landing { part: card::part_path(&path), path };
        let mut out = sd.create(&landing.part, Some(bytes.len() as u64))?;
        landings.push(landing);
        out.write(&bytes)?;
        out.finish()?;
        transfer.add_done(bytes.len() as u64);
        Ok(())
    });
    if let Err(error) = written {
        landings.iter().for_each(|landing| card::discard(sd, &landing.part));
        return Err(error);
    }
    // A cancel between landings would leave a mixed set.
    let landing = state.unlisted(transfer.job().clone());
    let at = Replacing { fs: sd, card: Some(sd), state, transfer: &landing, moved_from: None };
    let landed = landings.iter().try_for_each(|landing| replace(&at, &landing.path, Arrival::Renamed(&landing.part)));
    // Landed parts are gone; the rest would stay as clutter.
    if landed.is_err() {
        landings.iter().for_each(|landing| card::discard(sd, &landing.part));
    }
    landed.map(|()| total)
}

/// `file` in one whole read, the only kind refused nowhere.
#[optimize(size)]
fn read_whole(file: &mut dyn FileRead) -> io::Result<Vec<u8>> {
    let length = usize::try_from(file.size()).map_err(|_| Failure::ExefsTooLarge.io(io::ErrorKind::FileTooLarge))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    bytes.resize(length, 0);
    if file.read_at(0, &mut bytes)? != length {
        return Err(Failure::InvalidSize.io(io::ErrorKind::UnexpectedEof));
    }
    Ok(bytes)
}
