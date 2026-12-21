//! Which versions a game keeps, and how one is removed.

use std::io;
use std::sync::Arc;

use super::info::{FOREVER, INFO_BYTES_MAX, with_word};
use super::layout::{info_path, locate};
use super::versions::{Found, found_in, read_info};
use super::{Backup, SAVE_JOB, backups, part_name};
use crate::card;
use crate::failure::{Failure, Fault};
use crate::files::{self, Job};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::state::{JobEnd, Note, Reach, State, Subject};
use crate::storage::saves::Game;

/// The versions beyond the newest `keep` that nothing keeps.
fn doomed(found: &[Found], keep: usize) -> Vec<&Found> {
    // Old versions have no notes: none counts or goes.
    let noted = found.iter().filter(|found| found.info.is_some());
    let is_kept = |found: &&Found| found.info.as_ref().is_some_and(|info| info.is_kept);
    // The newest version is never among them.
    noted.skip(keep.max(1)).filter(|found| !is_kept(found)).collect()
}

/// Hides `version`, then deletes it, so it never lingers listed.
fn remove_version(fs: &dyn Fs, version: &str) -> io::Result<()> {
    let hidden = paths::join(paths::parent(version), &part_name(paths::name(version)));
    fs.rename(version, &hidden)?;
    card::remove(fs, &hidden)
}

/// Removes versions beyond the newest `keep`; how many went.
#[optimize(size)]
pub fn prune(fs: &dyn Fs, state: &State, game: &Game, keep: usize) -> usize {
    let found = found_in(fs, &locate(fs, game));
    let mut removed = 0;
    for version in doomed(&found, keep) {
        match remove_version(fs, &version.path) {
            Ok(()) => {
                removed += 1;
                state.log(Note::delete_done(Subject::Path(version.path.clone())));
            }
            Err(error) => state.log(Note::delete_item_failed(paths::name(&version.path), Fault::of_io(&error))),
        }
    }
    removed
}

/// Deletes a version as a job, undoable when it fits.
#[optimize(size)]
pub fn delete_backup(sd: &dyn Fs, state: &Arc<State>, game: &Game, backup: &Backup) -> io::Result<()> {
    let _alone = SAVE_JOB.locked();
    if !backups(sd, game).iter().any(|each| each.path == backup.path) {
        return Err(Failure::NotFound.io(io::ErrorKind::NotFound));
    }
    let active = files::begin(state, Job::Delete, std::slice::from_ref(&backup.path), Reach::Anywhere);
    let removed = files::delete(sd, Some(sd), state, &backup.path, &active.transfer);
    let end = match &removed {
        Ok(()) => {
            state.log(Note::delete_done(Subject::Path(backup.path.clone())));
            JobEnd::Done
        }
        Err(_) if active.transfer.is_cancelled() => JobEnd::Cancelled,
        Err(error) => {
            let fault = Fault::of_io(error);
            state.log(Note::delete_item_failed(backup.name(), fault.clone()));
            JobEnd::Failed(fault)
        }
    };
    active.end(end);
    removed
}

/// Keeps `backup` through every clean-up.
pub fn keep_forever(sd: &dyn Fs, backup: &Backup) -> io::Result<Backup> {
    set_kept(sd, backup, true)
}

/// Lets `backup` go in a clean-up again.
pub fn unkeep(sd: &dyn Fs, backup: &Backup) -> io::Result<Backup> {
    set_kept(sd, backup, false)
}

/// Rewrites the `keep` line of a version's notes.
#[optimize(size)]
fn set_kept(sd: &dyn Fs, backup: &Backup, is_kept: bool) -> io::Result<Backup> {
    let _alone = SAVE_JOB.locked();
    // An old version has no notes to hold the mark.
    let mut info =
        read_info(sd, &backup.path).ok_or_else(|| Failure::InvalidRequest.io(io::ErrorKind::InvalidInput))?;
    let path = info_path(&backup.path);
    let bytes = card::read_capped(sd, &path, INFO_BYTES_MAX)?;
    let text = with_word(&String::from_utf8_lossy(&bytes), "keep", is_kept.then_some(FOREVER));
    card::write_whole(sd, &path, text.as_bytes())?;
    info.is_kept = is_kept;
    Ok(Backup { info: Some(info), ..backup.clone() })
}
