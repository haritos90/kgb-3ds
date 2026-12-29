//! A game's versions on the card, read from its folders.

use std::cmp::Reverse;

use super::info::{INFO_BYTES_MAX, Info};
use super::layout::{data_root, info_path, locate, old_folder};
use super::{Backup, DEPTH_MAX, order_of};
use crate::card;
use crate::paths;
use crate::platform::{Entry, Fs};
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

/// The versions in `folder`, newest first.
pub(super) fn found_in(fs: &dyn Fs, folder: &str) -> Vec<Found> {
    let version = |entry: Entry| {
        let order = order_of(&entry.name)?;
        let path = paths::join(folder, &entry.name);
        Some(Found { info: read_info(fs, &path), path, order })
    };
    let folders = card::listed(fs, folder).into_iter().filter(|entry| entry.is_folder);
    let mut found: Vec<Found> = folders.filter_map(version).collect();
    found.sort_by_key(|each| Reverse(each.rank()));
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
    found.sort_by_key(|each| Reverse(each.rank()));
    found.iter().map(|each| backup_of(fs, each)).collect()
}
