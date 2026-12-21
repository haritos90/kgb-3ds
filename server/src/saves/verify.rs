//! A backup, checked before it is written over a save.

use std::io;

use super::hash::tree_hash;
use super::info::SaveKind;
use super::layout::{data_root, save_path};
use super::versions::read_info;
use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::Transfer;
use crate::storage::saves::Game;

/// The folder to restore from; refuses a damaged version.
#[optimize(size)]
pub(super) fn checked(fs: &dyn Fs, game: &Game, version: &str, transfer: Option<&Transfer>) -> io::Result<String> {
    checked_kind(fs, game, version, SaveKind::Game3ds, transfer)
}

/// Like `checked`, requiring `kind` in `backup.ini`.
#[optimize(size)]
pub(super) fn checked_kind(
    fs: &dyn Fs,
    game: &Game,
    version: &str,
    kind: SaveKind,
    transfer: Option<&Transfer>,
) -> io::Result<String> {
    let root = data_root(fs, version)?;
    if root == version {
        // An old backup has nothing to check.
        return Ok(root);
    }
    let damaged = || Failure::BackupDamaged.invalid();
    let info = read_info(fs, version).ok_or_else(damaged)?;
    if info.id != game.id || info.kind != kind {
        return Err(damaged());
    }
    let found = tree_hash(fs, &save_path(version), transfer).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => damaged(),
        _ => error,
    })?;
    if found == info.content { Ok(root) } else { Err(damaged()) }
}
