//! DS and GBA games and saves, and their launchers' folders.

pub mod twilight;

use std::io;
use std::sync::Arc;

use crate::card::read_exact_at;
use crate::file_type::{self, Destination};
use crate::files;
use crate::homebrew::games::Holds;
use crate::paths;
use crate::platform::Fs;
use crate::roms::places::Places;
use crate::roms::{DSI_ONLY, RomKind, UNIT_CODE_AT};
use crate::state::{Note, Reach, State};

/// A folder a launcher reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Games,
    DsiWare,
    GameSaves,
    DsiWareSaves,
    GbaGames,
    GbaSaves,
}

impl Folder {
    /// The launcher's folder it lies in or beside.
    fn holds(self) -> Holds {
        match self {
            Folder::Games | Folder::GameSaves => Holds::DsGames,
            Folder::DsiWare | Folder::DsiWareSaves => Holds::DsiWare,
            Folder::GbaGames | Folder::GbaSaves => Holds::GbaGames,
        }
    }

    /// Where it lies, as the table and launchers say.
    pub fn path(self, places: &Places) -> Option<String> {
        let place = places.find(self.holds())?;
        let is_saves = self == self.saves();
        Some(if is_saves { place.saves.target(&place.path) } else { place.path.clone() })
    }

    /// Where the saves of games kept here go.
    fn saves(self) -> Folder {
        match self.holds() {
            Holds::DsGames => Folder::GameSaves,
            Holds::DsiWare => Folder::DsiWareSaves,
            Holds::GbaGames => Folder::GbaSaves,
        }
    }

    /// The folder `name` suggests before its header is read.
    pub fn by_name(name: &str) -> Option<Folder> {
        match file_type::destination(name)? {
            Destination::DsiWare => Some(Folder::DsiWare),
            Destination::DsSoftware => Some(Folder::Games),
            Destination::DsSave => Some(Folder::GameSaves),
            Destination::GbaGame => Some(Folder::GbaGames),
            Destination::Homebrew => None,
        }
    }
}

/// Whether `dir` is `folder` or lies inside it.
pub fn holds(folder: &str, dir: &str) -> bool {
    dir == folder || paths::is_inside(folder, dir)
}

fn is_game_destination(destination: Option<Destination>) -> bool {
    matches!(destination, Some(Destination::DsSoftware | Destination::DsiWare | Destination::GbaGame))
}

pub fn is_software(name: &str) -> bool {
    matches!(file_type::destination(name), Some(Destination::DsSoftware | Destination::DsiWare))
}

pub fn is_save(name: &str) -> bool {
    file_type::destination(name) == Some(Destination::DsSave)
}

/// A DS or GBA game or save a launcher reads.
pub fn is_placed(name: &str) -> bool {
    Folder::by_name(name).is_some()
}

/// GBA by name; DSiWare when name or header says so.
fn game_folder(fs: &dyn Fs, path: &str) -> io::Result<Folder> {
    match file_type::destination(path) {
        Some(Destination::GbaGame) => return Ok(Folder::GbaGames),
        Some(Destination::DsiWare) => return Ok(Folder::DsiWare),
        _ => {}
    }
    let mut file = fs.open(path)?;
    let mut unit = [0u8; 1];
    if file.size() > UNIT_CODE_AT {
        read_exact_at(file.as_mut(), UNIT_CODE_AT, &mut unit)?;
    }
    Ok(if unit[0] == DSI_ONLY { Folder::DsiWare } else { Folder::Games })
}

/// Saves follow the game beside them, else one placed.
fn save_folder(fs: &dyn Fs, places: &Places, path: &str) -> Option<Folder> {
    let stem = paths::stem(paths::name(path));
    let game_in = |dir: &str| {
        let mut games = file_type::extensions(|known| is_game_destination(known.destination()))
            .map(|extension| paths::join(dir, &format!("{stem}.{extension}")));
        games.find(|game| fs.stat(game).is_ok_and(|found| !found.is_folder))
    };
    let beside = game_in(paths::parent(path)).and_then(|game| game_folder(fs, &game).ok());
    let holds_game = |folder: &Folder| {
        let game = folder.path(places).and_then(|dir| game_in(&dir));
        game.is_some_and(|game| RomKind::of(folder.holds()).holds(&game))
    };
    let placed = || [Folder::DsiWare, Folder::Games, Folder::GbaGames].into_iter().find(holds_game);
    beside.or_else(placed).map(Folder::saves)
}

/// Where a game file belongs; none for others, lone saves.
pub fn folder_of(fs: &dyn Fs, places: &Places, path: &str) -> io::Result<Option<Folder>> {
    let name = paths::name(path);
    if is_game_destination(file_type::destination(name)) {
        game_folder(fs, path).map(Some)
    } else {
        Ok(is_save(name).then(|| save_folder(fs, places, path)).flatten())
    }
}

/// A game file's folder, as the table and launchers say.
pub fn target_of(fs: &dyn Fs, path: &str) -> io::Result<Option<String>> {
    let places = Places::read(fs);
    Ok(folder_of(fs, &places, path)?.and_then(|folder| folder.path(&places)))
}

/// Copies a game into its launcher's folder as a job.
pub fn copy_to_folder(fs: &dyn Fs, state: &Arc<State>, source: &str) {
    match target_of(fs, source) {
        Ok(found) => {
            let away = found.filter(|folder| !holds(folder, paths::parent(source)));
            away.into_iter().for_each(|folder| files::copy_into(fs, state, source, &folder, Reach::Anywhere));
        }
        Err(error) => {
            let name = paths::name(source);
            state.log(Note::copy_item_failed(name, &error));
        }
    }
}

#[cfg(test)]
mod tests;
