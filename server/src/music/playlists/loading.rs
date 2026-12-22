//! Reading the saved playlists: whole, damaged or a later version's.

use std::io;

use super::Playlist;
use super::format::{HEAD_BYTES, decode, is_newer, salvage};
use crate::card;
use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::{Note, State};
use crate::storage::PLAYLISTS_FILE;

/// What a damaged file is renamed to.
pub(super) const BAD_FILE: &str = card::app_path!("/playlists-v1.bad");

/// What the card gives the store to start with.
pub(super) enum Loaded {
    Missing,
    /// The file stays unread, for another try.
    Failed,
    /// Written by a later version; never saved over.
    Newer,
    /// Set apart; what could still be read of it.
    Damaged(Vec<Playlist>),
    List(Vec<Playlist>),
}

/// Reads the file; a damaged one is renamed first.
pub(super) fn load(fs: &dyn Fs, state: &State, most: u64) -> Loaded {
    let (left, cause) = match read(fs, most) {
        Ok(loaded) => {
            if matches!(loaded, Loaded::Newer) {
                state.log(Note::playlists_newer());
            }
            return loaded;
        }
        Err(damaged) => damaged,
    };
    if card::replace_with(fs, PLAYLISTS_FILE, BAD_FILE).is_err() {
        return Loaded::Failed;
    }
    state.log(Note::list_failed(PLAYLISTS_FILE, cause));
    state.log(Note::renamed(BAD_FILE));
    // A stopped save may leave the older file beside it.
    match read(fs, most) {
        Ok(Loaded::List(older)) => Loaded::List(older),
        _ => Loaded::Damaged(left),
    }
}

/// The file as it stands, else what it still spells.
fn read(fs: &dyn Fs, most: u64) -> Result<Loaded, (Vec<Playlist>, Failure)> {
    let bytes = match card::read_kept(fs, PLAYLISTS_FILE, most) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Loaded::Missing),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
            return match head(fs) {
                Ok(head) if is_newer(&head) => Ok(Loaded::Newer),
                Ok(_) => Err((Vec::new(), Failure::TooLarge)),
                Err(_) => Ok(Loaded::Failed),
            };
        }
        Err(_) => return Ok(Loaded::Failed),
    };
    if is_newer(&bytes) {
        return Ok(Loaded::Newer);
    }
    decode(&bytes).map(Loaded::List).ok_or_else(|| (salvage(&bytes), Failure::InvalidData))
}

/// The first bytes of a file too large to read.
fn head(fs: &dyn Fs) -> io::Result<[u8; HEAD_BYTES]> {
    let mut file = fs.open(PLAYLISTS_FILE)?;
    let mut head = [0; HEAD_BYTES];
    card::read_exact_at(file.as_mut(), 0, &mut head)?;
    Ok(head)
}
