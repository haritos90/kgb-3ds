//! Backups of games' save data, and writing one back.

mod backup;
mod changed;
mod export;
mod hash;
mod index;
mod info;
mod layout;
mod migrate;
mod restore;
mod retention;
#[cfg(test)]
#[path = "saves/tests/store.rs"]
mod store_tests;
#[cfg(test)]
mod tests;
mod verify;
mod versions;

use std::io;
use std::sync::Mutex;

use crate::card;
use crate::paths;
use crate::platform::Fs;
use crate::state::{Job, Kind, Subject};
use crate::storage::saves::Game;
use crate::time;

pub use self::backup::{Options, back_up, back_up_before_install, back_up_dsiware, back_up_with};
pub use self::changed::{Checked, Outcome, Pace, Reading, Run, Verdict, back_up_changed, find_changed, read_marker};
pub use self::export::Export;
pub use self::hash::Hash;
pub use self::index::{Index, Row};
pub use self::info::{Info, Origin, SaveKind};
pub use self::layout::folder;
pub use self::migrate::{Left, Migration, migrate};
pub(crate) use self::restore::write_dsiware_file;
pub use self::restore::{checked_dsiware, restore, restore_after_install};
pub use self::retention::{delete_backup, keep_forever, prune, unkeep};
pub use self::versions::backups;

/// Folder levels a backup's size is read through.
const DEPTH_MAX: usize = 16;
/// Most backups one second can name.
const SAME_SECOND_MAX: usize = 99;
/// Starts the hidden name of a backup being written.
const PART_MARK: char = '.';

/// One save job at a time touches a game's save.
static SAVE_JOB: Mutex<()> = Mutex::new(());

/// One backup of a game's save data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: String,
    /// When it was made, by the console's clock.
    pub made: u64,
    /// Its size, without the notes beside the save.
    pub bytes: u64,
    /// What its `backup.ini` says; none for an old backup.
    pub info: Option<Box<Info>>,
}

/// What a backup came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    /// A new version, kept.
    New(Backup),
    /// The newest version holds this save already; nothing was added.
    Same(Backup),
}

impl Made {
    pub fn into_backup(self) -> Backup {
        match self {
            Made::New(backup) | Made::Same(backup) => backup,
        }
    }
}

impl Backup {
    /// Its folder's name, which names its time.
    pub fn name(&self) -> &str {
        paths::name(&self.path)
    }
}

/// The time and count a backup's name holds.
#[optimize(size)]
fn order_of(name: &str) -> Option<(u64, usize)> {
    let (stamp, count) = match name.rsplit_once('-') {
        Some((stamp, count)) if stamp.contains('-') => (stamp, count.parse().ok()?),
        _ => (name, 1),
    };
    Some((time::parse_file_stamp(stamp)?, count))
}

/// A free name in `folder` for a backup made `now`.
#[optimize(size)]
fn free_name(fs: &dyn Fs, folder: &str, now: u64) -> io::Result<String> {
    let stamp = time::file_stamp(now);
    let name = |count: usize| if count == 1 { stamp.clone() } else { format!("{stamp}-{count}") };
    for name in (1..=SAME_SECOND_MAX).map(name) {
        let both = [name.clone(), part_name(&name)];
        match both.iter().try_for_each(|each| card::refuse_taken(fs, &paths::join(folder, each))) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            free => return free.map(|()| name),
        }
    }
    Err(card::exists_already())
}

/// The hidden name `name` has while it is written.
fn part_name(name: &str) -> String {
    format!("{PART_MARK}{name}")
}

/// What the job list shows for `kind` on `game`.
fn job(kind: Kind, game: &Game) -> Job {
    Job::new(kind, Subject::Title(game.name.clone()))
}
