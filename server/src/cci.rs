//! Cartridge images made into CIAs, or installed straight from them.

pub mod certs;
mod package;
pub mod source;
mod stream;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;

use self::package::Plan;
use self::source::{ImageFile, Source};
use self::stream::CiaStream;
use crate::failure::{Failure, Fault};
use crate::files;
use crate::install::{Identity, Installer};
use crate::paths;
use crate::platform::Fs;
use crate::smdh;
use crate::state::Note;
use crate::state::{Job, JobEnd, Kind, Reach, State, Subject, Transfer};
use crate::undo::{self, Room};
use crate::{card, card::FAT_FILE_MAX_BYTES, card::discard};

pub const CIA_EXTENSION: &str = ".cia";

/// Where the converted CIA goes.
#[derive(Clone, Copy)]
pub enum Output<'a> {
    /// A new file at this path.
    File(&'a str),
    /// Straight into the installer, as the console `chosen` it.
    Install { installer: &'a Installer, name: &'a str, chosen: Option<Identity> },
}

/// What is known of an image before converting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The game's name, from its icon file.
    pub name: Option<String>,
    /// The CIA's size.
    pub bytes: u64,
    /// What the CIA installs.
    pub package: Identity,
}

/// The facts of the image at `path`, names in `language`.
pub fn inspect(fs: &dyn Fs, path: &str, language: usize) -> io::Result<Facts> {
    let mut image = ImageFile::open(fs.open(path)?)?;
    let plan = Plan::new(&mut image)?;
    let names = image.cartridge().icon.as_deref().and_then(|icon| smdh::names(icon, language));
    let name = names.map(|names| names.name).filter(|name| !name.trim().is_empty());
    Ok(Facts { name, bytes: plan.total(), package: identity(&plan) })
}

/// What the CIA of `plan` installs.
fn identity(plan: &Plan) -> Identity {
    Identity { title: plan.title, version: Some(plan.version) }
}

/// The CIA's name: the game's, else the image's stem.
pub fn file_name(game: Option<&str>, image: &str) -> String {
    let stem = paths::stem(paths::name(image));
    let named =
        game.map(paths::clean_name).filter(|name| !name.is_empty()).map(|name| format!("{name}{CIA_EXTENSION}"));
    // The stem is cut so the ending fits.
    let most = paths::MAX_NAME_UNITS - paths::units(CIA_EXTENSION);
    named
        .filter(|name| paths::is_valid_name(name))
        .unwrap_or_else(|| format!("{}{CIA_EXTENSION}", paths::cut(stem, most)))
}

/// Converting the image named `image`, as its job is listed.
pub fn job(image: &str) -> Job {
    Job::new(Kind::Convert, Subject::Name(image.into()))
}

/// Why `bytes` of CIA file do not fit in `free`.
pub fn file_refusal(bytes: u64, free: u64) -> Option<Failure> {
    if bytes > FAT_FILE_MAX_BYTES { Some(Failure::CiaTooLarge) } else { (free < bytes).then_some(Failure::SdFull) }
}

/// Room for a file, or a refusal before any pass.
#[optimize(size)]
fn planned_room<'a>(fs: &'a dyn Fs, state: &'a State, plan: &Plan, output: Output) -> io::Result<Option<Room<'a>>> {
    let refused = |failure: Failure| Err(failure.io(io::ErrorKind::StorageFull));
    match output {
        Output::File(path) if card::metadata(fs, path)?.is_some() => Err(card::exists_already()),
        Output::File(_) if plan.total() > FAT_FILE_MAX_BYTES => refused(Failure::CiaTooLarge),
        Output::File(_) => Room::plan(fs, state, plan.total(), 0).map(Some).map_err(undo::sd_full),
        // An installer makes its own.
        Output::Install { .. } if undo::has_room(fs, state, plan.header.content)? => Ok(None),
        Output::Install { .. } => refused(Failure::SdFull),
    }
}

/// A hashed plan and the bytes before its contents.
struct Hashed<'a> {
    plan: Plan,
    stub: Vec<u8>,
    room: Option<Room<'a>>,
}

/// Pass one; refused before it when the result cannot fit.
#[optimize(size)]
fn hashed<'a>(
    fs: &'a dyn Fs,
    state: &'a State,
    source: &mut dyn Source,
    chain: &[u8],
    output: Output,
    transfer: &Transfer,
) -> io::Result<Hashed<'a>> {
    let plan = Plan::new(source)?;
    if let Output::Install { installer, chosen, .. } = output {
        installer.admit(identity(&plan), chosen).map_err(|fault| fault.failure.io(io::ErrorKind::PermissionDenied))?;
    }
    let room = planned_room(fs, state, &plan, output)?;
    let written = if matches!(output, Output::File(_)) { plan.total() } else { 0 };
    transfer.set_total(plan.header.content + written);
    let hashes = stream::hash(source, &plan, transfer)?;
    let stub = plan.stub(chain, &hashes)?;
    Ok(Hashed { plan, stub, room })
}

/// Pass two into a new file, named once whole.
#[optimize(size)]
fn write(
    fs: &dyn Fs,
    state: &State,
    source: &mut dyn Source,
    hashed: Hashed<'_>,
    path: &str,
    transfer: &Transfer,
) -> io::Result<u64> {
    let Hashed { plan, stub, room } = hashed;
    let mut stream = CiaStream::new(source, &plan, stub);
    let copies = state.copies_in(fs, paths::parent(path));
    let spare = card::spare_path(path);
    let written = files::clear_spare(fs, path).and_then(|()| {
        let room = room.ok_or_else(|| Failure::SdFull.io(io::ErrorKind::StorageFull))?;
        let mut file = room.open(fs, &spare, 0, plan.total())?;
        stream.write_to(file.as_mut(), transfer)?;
        file.finish()?;
        fs.rename(&spare, path)
    });
    if written.is_err() {
        discard(fs, &spare);
    }
    copies.end(written.is_ok());
    written.map(|()| plan.total())
}

/// Converts `source` as a job named `name`; logs the end.
#[optimize(size)]
pub fn run(fs: &dyn Fs, state: &Arc<State>, source: &mut dyn Source, name: &str, chain: &[u8], output: Output) {
    let active = state.begin(job(name), 0, Reach::Anywhere);
    let written = match (hashed(fs, state, source, chain, output, &active.transfer), output) {
        (Ok(Hashed { plan, stub, .. }), Output::Install { installer, name: cia, .. }) => {
            // The installer lists and logs its own part.
            active.hand_over();
            installer.install_from(&mut CiaStream::new(source, &plan, stub), cia, plan.total());
            return;
        }
        (Ok(hashed), Output::File(path)) => write(fs, state, source, hashed, path, &active.transfer),
        (Err(error), _) => Err(error),
    };
    // A file written whole stays, however late the cancel.
    match written {
        Ok(bytes) => {
            state.log(Note::convert_done(name, bytes));
            active.end(JobEnd::Done);
        }
        Err(_) if active.transfer.is_cancelled() => {
            state.log(Note::convert_cancelled(name));
            active.end(JobEnd::Cancelled);
        }
        Err(error) => {
            state.log(Note::convert_failed(name, &error));
            active.end(JobEnd::Failed(Fault::of_io(&error)));
        }
    }
}

/// Converts the image file at `path` as a job.
pub fn convert_image(fs: &dyn Fs, state: &Arc<State>, path: &str, chain: &[u8], output: Output) {
    let name = paths::name(path);
    match fs.open(path).and_then(ImageFile::open) {
        Ok(mut image) => run(fs, state, &mut image, name, chain, output),
        Err(error) => state.log(Note::convert_failed(name, &error)),
    }
}
