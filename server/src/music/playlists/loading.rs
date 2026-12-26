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
    /// Written by a later version; never saved over.
    Newer,
    /// Set apart; what could still be read of it.
    Damaged(Vec<Playlist>),
    List(Vec<Playlist>),
}

/// Reads the file; a damaged one is renamed first.
pub(super) fn load(fs: &dyn Fs, state: &State, most: u64) -> io::Result<Loaded> {
    let (left, cause) = match read(fs, most)? {
        Ok(loaded) => {
            if matches!(loaded, Loaded::Newer) {
                state.log(Note::playlists_newer());
            }
            return Ok(loaded);
        }
        Err(damaged) => damaged,
    };
    card::replace_with(fs, PLAYLISTS_FILE, BAD_FILE)?;
    state.log(Note::list_failed(PLAYLISTS_FILE, cause));
    state.log(Note::renamed(BAD_FILE));
    // A stopped save may leave the older file beside it.
    Ok(match read(fs, most) {
        Ok(Ok(Loaded::List(older))) => Loaded::List(older),
        _ => Loaded::Damaged(left),
    })
}

/// What a damaged file still spells, and its damage.
type Damaged = (Vec<Playlist>, Failure);

/// The file as it stands, else what it still spells.
fn read(fs: &dyn Fs, most: u64) -> io::Result<Result<Loaded, Damaged>> {
    let bytes = match card::read_kept(fs, PLAYLISTS_FILE, most) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Ok(Loaded::Missing)),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
            let is_newer = is_newer(&head(fs)?);
            return Ok(if is_newer { Ok(Loaded::Newer) } else { Err((Vec::new(), Failure::TooLarge)) });
        }
        Err(error) => return Err(error),
    };
    if is_newer(&bytes) {
        return Ok(Ok(Loaded::Newer));
    }
    Ok(decode(&bytes).map(Loaded::List).ok_or_else(|| (salvage(&bytes), Failure::InvalidData)))
}

/// The first bytes of a file too large to read.
fn head(fs: &dyn Fs) -> io::Result<[u8; HEAD_BYTES]> {
    let mut file = fs.open(PLAYLISTS_FILE)?;
    let mut head = [0; HEAD_BYTES];
    card::read_exact_at(file.as_mut(), 0, &mut head)?;
    Ok(head)
}
