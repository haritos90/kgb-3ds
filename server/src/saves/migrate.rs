//! Moving the folders backups were first kept in.

use std::io;

use super::layout::{existing, folder, games_root, old_folder};
use super::{PART_MARK, order_of};
use crate::card;
use crate::platform::Fs;
use crate::storage::saves::Game;

/// Names a file manager leaves in a folder.
const JUNK: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

/// Why an old folder stayed where it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// It holds more than backups.
    Foreign,
    /// The game has a folder by its ID already.
    Taken,
    /// The card refused the move.
    Failed(io::ErrorKind),
}

/// What moving the old folders did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Migration {
    /// Each old folder and the folder it became.
    pub moved: Vec<(String, String)>,
    pub left: Vec<(String, Left)>,
}

/// Whether `name` is a backup, its half, or file-manager junk.
fn is_ours(name: &str, is_folder: bool) -> bool {
    let is_backup = |name: &str| order_of(name).is_some();
    let is_half = |name: &str| name.strip_prefix(PART_MARK).is_some_and(is_backup);
    if is_folder { is_backup(name) || is_half(name) } else { JUNK.contains(&name) || name.starts_with("._") }
}

/// Whether everything in `old` is a backup's or junk.
fn holds_only_backups(fs: &dyn Fs, old: &str) -> bool {
    let mut is_all = true;
    let read = fs.list(old, &mut |entry| {
        is_all &= is_ours(&entry.name, entry.is_folder);
        is_all
    });
    read.is_ok() && is_all
}

/// Renames `old` to the game's ID folder, or leaves it.
fn move_one(fs: &dyn Fs, game: &Game, old: &str) -> Result<String, Left> {
    if !holds_only_backups(fs, old) {
        return Err(Left::Foreign);
    }
    if !existing(fs, game).is_empty() {
        return Err(Left::Taken);
    }
    let to = folder(game);
    let failed = |error: io::Error| Left::Failed(error.kind());
    card::ensure_dirs(fs, &games_root()).map_err(failed)?;
    fs.rename(old, &to).map_err(failed)?;
    Ok(to)
}

/// Moves each installed game's old folder to its ID folder.
pub fn migrate(fs: &dyn Fs, games: &[Game]) -> Migration {
    // Only renames; a folder that cannot move stays whole.
    let mut done = Migration::default();
    for game in games {
        let Some(old) = old_folder(game) else { continue };
        if !card::metadata(fs, &old).is_ok_and(|found| found.is_some_and(|entry| entry.is_folder)) {
            continue;
        }
        match move_one(fs, game, &old) {
            Ok(to) => done.moved.push((old, to)),
            Err(left) => done.left.push((old, left)),
        }
    }
    done
}
