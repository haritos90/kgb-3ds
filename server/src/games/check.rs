//! The games check: the signed table, kept with its index.

use std::io;

use super::{Found, TABLE_MAX_BYTES, find, glance, making};
use crate::card::app_path;
use crate::failure::Fault;
use crate::homebrew::check::{Failure, Outcome, Published};
use crate::homebrew::fetch::GAMES_BASE;
use crate::homebrew::signed::{Keeper, Table, Verified};
use crate::homebrew::update::{Get, Take, not_saved};
use crate::net::anchors::floor::Floor;
use crate::platform::Fs;
use crate::signature::Key;
use crate::state::{Note, Transfer};
use crate::storage::{GAMES_FILE, GAMES_HASH_FILE, GAMES_HASH_SIGNATURE_FILE};

/// The games table, as published and as kept.
pub const TABLE: Table = Table {
    base: GAMES_BASE,
    name: "games.tsv",
    hash_name: "games.sha256",
    kept: GAMES_FILE,
    kept_hash: GAMES_HASH_FILE,
    kept_signature: GAMES_HASH_SIGNATURE_FILE,
    checked: app_path!("/games.checked"),
    max_bytes: TABLE_MAX_BYTES,
};
/// The hash, the table, the index.
pub const STEPS: u64 = 3;

/// The check's line in the log.
pub fn note(outcome: Outcome) -> Note {
    match outcome {
        Outcome::Updated(games) => Note::games_updated(games as u64),
        Outcome::Unchanged(games) => Note::games_unchanged(games as u64),
        Outcome::Imported(games) => Note::games_imported(games as u64),
    }
}

/// A failed check's line in the log.
pub fn failure_note(failure: &Failure) -> Note {
    Note::games_check_failed(failure.fault())
}

/// Keeps a signed table, the card's or the published, indexed.
pub fn check(
    fs: &dyn Fs,
    now: u64,
    key: &Key,
    // Signed times lift it.
    floor: &Floor,
    get: &mut Get<'_>,
    // Its steps and its cancel.
    job: &Transfer,
    // Hears why a card table was refused.
    warn: &mut dyn FnMut(Note),
) -> Result<Outcome, Failure> {
    let mut stepping = |url: &str, take: &mut Take<'_>| {
        let got = get(url, take)?;
        if url.ends_with(TABLE.hash_name) || url.ends_with(TABLE.name) {
            job.add(1);
        }
        Ok(got)
    };
    TABLE.check(fs, now, key, floor, &mut stepping, &mut Games { fs, job, warn })
}

/// Whether a table waits on the card.
pub fn has_import(fs: &dyn Fs) -> bool {
    TABLE.has_import(fs)
}

/// Makes the kept table's index again; its count of games.
pub fn reindex(fs: &dyn Fs, job: &Transfer) -> Result<usize, Failure> {
    making::rebuild(fs, Some(job)).map(|catalogue| catalogue.rows()).map_err(unindexed)
}

/// The kept table: when it was checked, and its games.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeptGames {
    /// Seconds since 1970; 0 for never.
    pub checked: u64,
    pub games: usize,
    /// Its index is missing, or made for another table.
    pub needs_index: bool,
}

impl KeptGames {
    /// Reads the check's time and the index's first bytes.
    pub fn read(fs: &dyn Fs) -> KeptGames {
        TABLE.mend(fs);
        let checked = || TABLE.last_checked(fs).unwrap_or(0);
        match glance(fs) {
            Ok(Found::Ready(catalogue)) => {
                KeptGames { checked: checked(), games: catalogue.rows(), needs_index: false }
            }
            Ok(Found::Unindexed) => KeptGames { checked: checked(), games: 0, needs_index: true },
            Ok(Found::NoTable) | Err(_) => KeptGames::default(),
        }
    }
}

/// Why a table got no index.
fn unindexed(error: io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::Interrupted => Failure::Unreachable(Fault::cancelled()),
        io::ErrorKind::InvalidData => Published::Table.unreadable(),
        io::ErrorKind::FileTooLarge => Failure::Unreadable(error.into()),
        _ => not_saved(error),
    }
}

/// Keeps the games table only with its index.
struct Games<'a> {
    fs: &'a dyn Fs,
    job: &'a Transfer,
    warn: &'a mut dyn FnMut(Note),
}

impl Keeper for Games<'_> {
    fn keep(&mut self, table: &Verified) -> Result<usize, Failure> {
        let _building = making::alone();
        let made = making::make(self.fs, &table.path, Some(self.job)).map_err(unindexed)?;
        let games = made.rows();
        // The rows read are the bytes signed.
        let read = if games == 0 { Err(Published::Table.unreadable()) } else { table.check(&made.sha256()) };
        let placed = read.and_then(|()| TABLE.place(self.fs, table));
        if let Err(failure) = placed {
            made.discard(self.fs);
            return Err(failure);
        }
        made.place(self.fs).map_err(unindexed)?;
        Ok(games)
    }

    fn count(&mut self) -> Result<usize, Failure> {
        match find(self.fs).map_err(not_saved)? {
            Found::Ready(catalogue) => Ok(catalogue.rows()),
            Found::Unindexed | Found::NoTable => reindex(self.fs, self.job),
        }
    }

    fn refuse(&mut self, why: Fault) {
        (self.warn)(Note::games_check_failed(why));
    }
}

#[cfg(test)]
mod tests;
