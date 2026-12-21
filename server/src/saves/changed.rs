//! Finding the games whose save changed, and backing those up.

use std::io;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::backup::{Options, back_up_with};
use super::hash::Hash;
use super::index::Index;
use super::info::Origin;
use super::{Backup, Made};
use crate::failure::Failure;
use crate::platform::{Fs, Media, SAVE_HEADER_BYTES, Titles};
use crate::state::State;
use crate::storage::saves::Game;

/// What reading a game's change marker came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reading {
    Marker(Hash),
    /// This console cannot read it; the save may have changed.
    NotAvailable,
    Failed(io::ErrorKind),
}

/// The marker of `game`'s save, a hash of its header.
#[optimize(size)]
pub fn read_marker(system: &dyn Titles, game: &Game) -> Reading {
    match system.save_header(game.id, Media::Sd) {
        Ok(bytes) if bytes.len() == SAVE_HEADER_BYTES => Reading::Marker(Hash::of(&Sha256::digest(&bytes))),
        Ok(_) => Reading::Failed(io::ErrorKind::UnexpectedEof),
        Err(error) if error.kind() == io::ErrorKind::Unsupported => Reading::NotAvailable,
        Err(error) => Reading::Failed(error.kind()),
    }
}

/// How a run yields to transfers and stops.
pub trait Pace {
    /// Whether a transfer runs, so the run waits.
    fn is_held(&self) -> bool;
    /// Waits a moment.
    fn rest(&self);
    fn is_stopped(&self) -> bool;
}

/// What the check found for one game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The marker is the one the index holds.
    Unchanged,
    /// A marker the index does not hold.
    Changed(Hash),
    /// The marker cannot be read here; it may have changed.
    NotAvailable,
    Failed(io::ErrorKind),
    /// The run stopped before this game.
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub game: Game,
    pub verdict: Verdict,
}

/// What reading `game`'s marker says against `index`.
fn verdict(system: &dyn Titles, index: &Index, game: &Game) -> Verdict {
    match read_marker(system, game) {
        Reading::Marker(marker) if index.row(game).is_some_and(|row| row.fingerprint.as_ref() == Some(&marker)) => {
            Verdict::Unchanged
        }
        Reading::Marker(marker) => Verdict::Changed(marker),
        Reading::NotAvailable => Verdict::NotAvailable,
        Reading::Failed(kind) => Verdict::Failed(kind),
    }
}

/// Compares chosen games' markers with the index; counts to `progress`.
#[optimize(size)]
pub fn find_changed(
    system: &dyn Titles,
    index: &Index,
    games: &[Game],
    pace: &dyn Pace,
    progress: &mut dyn FnMut(usize, usize),
) -> Vec<Checked> {
    let chosen: Vec<&Game> = games.iter().filter(|game| index.is_chosen(game)).collect();
    let mut found = Vec::new();
    for (done, game) in chosen.iter().enumerate() {
        progress(done, chosen.len());
        let verdict = if pace.is_stopped() { Verdict::Stopped } else { verdict(system, index, game) };
        found.push(Checked { game: (*game).clone(), verdict });
    }
    progress(chosen.len(), chosen.len());
    found
}

/// How a run backs up.
pub struct Run<'a> {
    /// The console's name, for the notes.
    pub device: &'a str,
    /// Versions a game keeps; none keeps all.
    pub keep: Option<usize>,
}

/// What backing up one changed game came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A new version was kept.
    Made,
    /// The newest version held this save already.
    Same,
    Failed(io::ErrorKind),
    /// The run stopped before or during this game.
    Stopped,
}

/// Waits while held; whether the run may go on.
fn wait_turn(pace: &dyn Pace) -> bool {
    while pace.is_held() {
        if pace.is_stopped() {
            return false;
        }
        pace.rest();
    }
    !pace.is_stopped()
}

/// Notes in `index` what the newest version of `game` says.
fn note(index: &mut Index, game: &Game, backup: &Backup, marker: &Hash) {
    if let Some(info) = &backup.info {
        index.record(game, info);
    }
    index.record_fingerprint(game, marker.clone());
}

/// Backs up the changed games, waiting between them while held.
#[optimize(size)]
pub fn back_up_changed(
    system: &dyn Titles,
    sd: &dyn Fs,
    state: &Arc<State>,
    index: &mut Index,
    checked: &[Checked],
    run: &Run,
    pace: &dyn Pace,
) -> Vec<(u64, Outcome)> {
    // The caller stores `index`.
    let mut done = Vec::new();
    let mut is_going = true;
    for item in checked {
        let Verdict::Changed(marker) = &item.verdict else { continue };
        is_going = is_going && wait_turn(pace);
        let outcome = if is_going {
            let options =
                Options { origin: Origin::Auto, device: run.device, fingerprint: Some(marker.clone()), keep: run.keep };
            match back_up_with(system, sd, state, &item.game, &options) {
                Ok(Made::New(backup)) => {
                    note(index, &item.game, &backup, marker);
                    Outcome::Made
                }
                Ok(Made::Same(backup)) => {
                    note(index, &item.game, &backup, marker);
                    Outcome::Same
                }
                Err(error) if Failure::carried(&error) == Some(Failure::Cancelled) => Outcome::Stopped,
                Err(error) => Outcome::Failed(error.kind()),
            }
        } else {
            Outcome::Stopped
        };
        is_going = is_going && outcome != Outcome::Stopped;
        done.push((item.game.id, outcome));
    }
    done
}
