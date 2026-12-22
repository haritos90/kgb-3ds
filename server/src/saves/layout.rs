//! Where a game's versions are kept on the card.

use std::io;

use super::info::INFO_FILE;
use crate::card::{self, dirs};
use crate::paths;
use crate::platform::Fs;
use crate::storage::saves::Game;
use crate::title_id;

/// The folder of every 3DS game's backups.
pub(super) const GAMES_FOLDER: &str = "3ds";
/// The folder of every DSiWare title's backups.
pub(super) const DSIWARE_FOLDER: &str = "dsiware";
/// Where a version keeps the save's files, beside its `backup.ini`.
pub(super) const SAVE_FOLDER: &str = "save";
/// Hex digits of a title ID.
const ID_DIGITS: usize = 16;
/// Max UTF-16 code units a 3DS SD path can hold.
const PATH_UNITS_MAX: usize = 255;
/// Headroom for DSiWare version folder and save filename.
const DSIWARE_TAIL_UNITS: usize = 48;
/// Folders of the saves root that are not a game's.
const RESERVED: [&str; 4] = [GAMES_FOLDER, "gba", "ds", DSIWARE_FOLDER];

/// Where every 3DS game's folder lies.
pub(super) fn games_root() -> String {
    paths::join(dirs::SAVES, GAMES_FOLDER)
}

/// Where every DSiWare title's folder lies.
pub(super) fn dsiware_root() -> String {
    paths::join(dirs::SAVES, DSIWARE_FOLDER)
}

/// The ID a game folder's name starts with.
pub(super) fn id_of(name: &str) -> Option<u64> {
    let rest = name.get(ID_DIGITS..)?;
    title_id::parse(name.get(..ID_DIGITS)?).filter(|_| rest.is_empty() || rest.starts_with(' '))
}

/// `<ID> <name>`, or the ID alone.
fn store_name(game: &Game) -> String {
    let id = title_id::hex(game.id).to_string();
    let name = paths::clean_name(&game.name);
    let named = format!("{id} {name}");
    if name == id || !paths::is_valid_name(&named) { id } else { named }
}

/// The folder a game gets when it has none.
pub fn folder(game: &Game) -> String {
    paths::join(&games_root(), &store_name(game))
}

/// The names of `game`'s folders under `root`, sorted.
fn existing_in(fs: &dyn Fs, root: &str, id: u64) -> Vec<String> {
    let listed = card::listed(fs, root).into_iter();
    let mut names: Vec<String> =
        listed.filter(|entry| entry.is_folder && id_of(&entry.name) == Some(id)).map(|entry| entry.name).collect();
    names.sort();
    names
}

/// The names of `game`'s folders by ID, sorted.
pub(super) fn existing(fs: &dyn Fs, game: &Game) -> Vec<String> {
    existing_in(fs, &games_root(), game.id)
}

/// The title's folder under `root` by ID, else new.
fn locate_in(fs: &dyn Fs, root: &str, game: &Game) -> String {
    let own = store_name(game);
    let names = existing_in(fs, root, game.id);
    let found = names.iter().find(|name| paths::is_same(name, &own)).or(names.first());
    paths::join(root, found.unwrap_or(&own))
}

/// The game's folder by its ID, else a new one.
pub(super) fn locate(fs: &dyn Fs, game: &Game) -> String {
    locate_in(fs, &games_root(), game)
}

/// The DSiWare title's folder by its ID, else new.
pub(super) fn locate_dsiware(fs: &dyn Fs, game: &Game) -> String {
    let root = dsiware_root();
    let path = locate_in(fs, &root, game);
    if path.encode_utf16().count() + DSIWARE_TAIL_UNITS <= PATH_UNITS_MAX {
        return path;
    }
    paths::join(&root, &title_id::hex(game.id).to_string())
}

/// The folder `game` had before backups went by ID.
pub(super) fn old_folder(game: &Game) -> Option<String> {
    let is_reserved = RESERVED.iter().any(|name| paths::is_same(name, &game.folder));
    (!is_reserved).then(|| paths::join(dirs::SAVES, &game.folder))
}

/// The `backup.ini` of the version folder `version`.
pub(super) fn info_path(version: &str) -> String {
    paths::join(version, INFO_FILE)
}

/// The folder of a version that holds the save.
pub(super) fn save_path(version: &str) -> String {
    paths::join(version, SAVE_FOLDER)
}

/// Where a version keeps the save's files.
pub(super) fn data_root(fs: &dyn Fs, version: &str) -> io::Result<String> {
    let is_new = card::put_back(fs, &info_path(version))?.is_some();
    Ok(if is_new { save_path(version) } else { version.to_string() })
}
