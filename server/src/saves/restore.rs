//! Writes a backup over a game's save, kept first.

use std::io;
use std::sync::Arc;

use super::backup::{ARCHIVE_ROOT, Options, copy_out, copy_stream};
use super::changed::{Reading, read_marker};
use super::hash::tree_hash;
use super::index::Index;
use super::info::{Origin, SaveKind};
use super::layout::save_path;
use super::verify::{checked, checked_kind};
use super::{Backup, Made, SAVE_JOB, job};
use crate::card;
use crate::failure::{Failure, Fault};
use crate::files::{self, Ends};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Fs, Media, SaveArchive, SaveFormat, Titles};
use crate::state::{JobEnd, Kind, Note, Reach, State, Transfer};
use crate::storage::saves::Game;

/// Restores `backup` as a job; the save's copy made first.
#[optimize(size)]
pub fn restore(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &Arc<State>,
    game: &Game,
    backup: &Backup,
) -> io::Result<Backup> {
    let _alone = SAVE_JOB.locked();
    let active = state.begin(job(Kind::Restore, game), 0, Reach::Anywhere);
    let transfer = &active.transfer;
    let restored = keep_and_write(system, sd, state, game, backup, transfer);
    if restored.is_ok() {
        note_marker(system, sd, game);
    }
    let end = match &restored {
        Ok(_) => JobEnd::Done,
        Err(_) if transfer.is_cancelled() => JobEnd::Cancelled,
        Err(error) => JobEnd::Failed(Fault::of_io(error)),
    };
    active.end(end);
    restored
}

/// Formats a reinstalled 3DS save and writes `backup` back.
#[optimize(size)]
pub fn restore_after_install(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &State,
    game: &Game,
    backup: &Backup,
    format: SaveFormat,
) -> io::Result<()> {
    let _alone = SAVE_JOB.locked();
    let from = checked(sd, game, &backup.path, None)?;
    system.format_save(game.id, Media::Sd, format)?;
    write(system, sd, game, &from, None)?;
    match system.delete_secure_value(game.id) {
        Ok(true) => state.log(Note::secure_value_deleted(&game.name)),
        Ok(false) => {}
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
        Err(error) => return Err(error),
    }
    note_marker(system, sd, game);
    Ok(())
}

/// Checks a DSiWare backup and returns its save folder.
#[optimize(size)]
pub fn checked_dsiware(sd: &dyn Fs, game: &Game, backup: &Backup) -> io::Result<String> {
    let _alone = SAVE_JOB.locked();
    checked_kind(sd, game, &backup.path, SaveKind::DsiWare, None)
}

const DSIWARE_TARGET_PREFIX: &str = "/:twlnand/title/00030004/";
const DSIWARE_TARGET_FILES: [&str; 3] = ["public.sav", "private.sav", "banner.sav"];

/// True only for a DSiWare save on TWL NAND.
fn is_allowed_dsiware_target(path: &str) -> bool {
    let Some(rest) = path.strip_prefix(DSIWARE_TARGET_PREFIX) else { return false };
    let Some((low, tail)) = rest.split_once("/data/") else { return false };
    let is_low = low.len() == 8 && low.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    is_low && DSIWARE_TARGET_FILES.contains(&tail)
}

/// Writes one backed-up DSiWare save file onto TWL NAND.
#[optimize(size)]
pub(crate) fn write_dsiware_file(
    sd: &dyn Fs,
    twl: &dyn Fs,
    from: &str,
    to: &str,
    expected_size: u64,
) -> io::Result<()> {
    if !is_allowed_dsiware_target(to) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let _alone = SAVE_JOB.locked();
    let target = twl.stat(to)?;
    if target.is_folder || target.size != expected_size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut reader = sd.open(from)?;
    if reader.size() != expected_size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut writer = twl.create(to, Some(expected_size))?;
    copy_stream(reader.as_mut(), writer.as_mut(), expected_size)?;
    writer.finish()
}

/// Keeps the save, writes `backup`, else puts the save back.
#[optimize(size)]
fn keep_and_write(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &State,
    game: &Game,
    backup: &Backup,
    transfer: &Transfer,
) -> io::Result<Backup> {
    let from =
        checked(sd, game, &backup.path, Some(transfer)).inspect_err(|error| stopped(state, game, transfer, error))?;
    let before = Options { origin: Origin::BeforeRestore, device: "", fingerprint: None, keep: None };
    let kept = copy_out(system, sd, state, game, transfer, &before)
        .map(Made::into_backup)
        .map_err(|error| unkept(system, game, transfer, error))
        .inspect_err(|error| stopped(state, game, transfer, error))?;
    transfer.add_total(backup.bytes);
    let written = write(system, sd, game, &from, Some(transfer)).and_then(|()| system.delete_secure_value(game.id));
    let error = match written {
        Ok(was_set) => {
            state.log(Note::save_restored(&game.name, backup.name()));
            if was_set {
                state.log(Note::secure_value_deleted(&game.name));
            }
            return Ok(kept);
        }
        Err(error) => error,
    };
    stopped(state, game, transfer, &error);
    // Nothing cancels putting the old save back.
    match write(system, sd, game, &save_path(&kept.path), None) {
        Ok(()) => state.log(Note::save_put_back(&game.name)),
        Err(back) => state.log(Note::save_put_back_failed(&game.name, &kept.path, &back)),
    }
    Err(error)
}

/// `error`, or that the save itself cannot be read.
#[optimize(size)]
fn unkept(system: &dyn Titles, game: &Game, transfer: &Transfer, error: io::Error) -> io::Error {
    if transfer.is_cancelled() {
        return error;
    }
    let archive = system.open_save(game.id, Media::Sd);
    match archive.and_then(|archive| tree_hash(archive.as_ref(), ARCHIVE_ROOT, Some(transfer))) {
        Err(cause) if !transfer.is_cancelled() => Failure::SaveUnreadable.io_with(cause.kind(), cause.to_string()),
        _ => error,
    }
}

/// Notes the restored save's marker where the index tracks it.
fn note_marker(system: &dyn Titles, sd: &dyn Fs, game: &Game) {
    let Reading::Marker(marker) = read_marker(system, game) else { return };
    let Some(mut index) = Index::stored(sd).filter(|index| index.row(game).is_some()) else { return };
    index.record_fingerprint(game, marker);
    // A cache: a lost write costs one extra copy.
    index.store(sd).ok();
}

/// Logs why the restore stopped.
#[optimize(size)]
fn stopped(state: &State, game: &Game, transfer: &Transfer, error: &io::Error) {
    if transfer.is_cancelled() {
        state.log(Note::save_restore_cancelled(&game.name));
    } else {
        state.log(Note::save_restore_failed(&game.name, error));
    }
}

/// Empties the save, writes the folder `from` into it, commits.
#[optimize(size)]
fn write(system: &dyn Titles, sd: &dyn Fs, game: &Game, from: &str, transfer: Option<&Transfer>) -> io::Result<()> {
    let archive = system.open_save(game.id, Media::Sd)?;
    empty(archive.as_ref())?;
    files::copy_contents(Ends { source: sd, target: archive.as_ref(), room: None }, from, ARCHIVE_ROOT, transfer)?;
    archive.commit()
}

/// Removes everything in the save's root.
#[optimize(size)]
fn empty(archive: &dyn SaveArchive) -> io::Result<()> {
    let mut names = Vec::new();
    archive.list(ARCHIVE_ROOT, &mut |entry| {
        names.push(entry.name);
        true
    })?;
    names.iter().try_for_each(|name| card::remove(archive, &paths::join(ARCHIVE_ROOT, name)))
}
