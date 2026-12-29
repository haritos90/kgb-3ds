//! A game's versions on the card, read from its folders.

use super::info::{INFO_BYTES_MAX, Info};
use super::layout::{data_root, info_path, locate, old_folder};
use super::{Backup, DEPTH_MAX, order_of};
use crate::card;
use crate::paths;
use crate::platform::Fs;
use crate::storage::saves::Game;

/// A version folder, as read.
pub(super) struct Found {
    pub path: String,
    /// The time and count its name holds.
    order: (u64, usize),
    pub info: Option<Box<Info>>,
}

impl Found {
    /// The sequence first, the name's time after.
    fn rank(&self) -> (u64, (u64, usize)) {
        (self.info.as_ref().map_or(0, |info| info.seq), self.order)
    }
}

#[inline(never)]
#[optimize(size)]
pub(super) fn read_info(fs: &dyn Fs, version: &str) -> Option<Box<Info>> {
    let bytes = card::read_kept(fs, &info_path(version), INFO_BYTES_MAX).ok()?;
    Info::parse(&String::from_utf8_lossy(&bytes)).map(Box::new)
}

#[optimize(size)]
fn sort_newest(found: &mut [Found]) {
    for i in 1..found.len() {
        let mut at = i;
        while at > 0 && found[at - 1].rank() < found[at].rank() {
            found.swap(at - 1, at);
            at -= 1;
        }
    }
}

/// The versions in `folder`, newest first.
#[optimize(size)]
pub(super) fn found_in(fs: &dyn Fs, folder: &str) -> Vec<Found> {
    let mut found = Vec::new();
    for entry in card::listed(fs, folder) {
        if !entry.is_folder {
            continue;
        }
        let Some(order) = order_of(&entry.name) else { continue };
        let path = paths::join(folder, &entry.name);
        found.push(Found { info: read_info(fs, &path), path, order });
    }
    sort_newest(&mut found);
    found
}

/// `found` with the size of its save.
pub(super) fn backup_of(fs: &dyn Fs, found: &Found) -> Backup {
    let root = data_root(fs, &found.path).unwrap_or_else(|_| found.path.clone());
    let bytes = card::tree_bytes(fs, &root, DEPTH_MAX).unwrap_or(0);
    Backup { made: found.order.0, bytes, path: found.path.clone(), info: found.info.clone() }
}

/// `game`'s backups, newest first, in both layouts.
#[optimize(size)]
pub fn backups(fs: &dyn Fs, game: &Game) -> Vec<Backup> {
    let old = old_folder(game).map_or_default(|folder| found_in(fs, &folder));
    let mut found = found_in(fs, &locate(fs, game));
    found.extend(old);
    sort_newest(&mut found);
    found.iter().map(|each| backup_of(fs, each)).collect()
}
