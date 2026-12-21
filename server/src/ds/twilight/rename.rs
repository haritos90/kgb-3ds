//! New names for DS game files TWiLight Menu++ cannot read.

#[cfg(test)]
mod tests;

use std::io;

use super::is_readable;
use crate::card::{self, read_exact_at};
use crate::ds::Folder;
use crate::failure::Failure;
use crate::paths;
use crate::platform::Fs;
use crate::roms::places::Places;
use crate::storage;

/// A save's folder inside the game's, TWiLight Menu++'s first choice.
const SAVES: &str = "saves";
/// The saves of every game, when its settings say so.
const MENU_SAVES: &str = "/_nds/TWiLightMenu/saves";
/// A save's ending, then numbered save slots 1 to 9.
const SAVE_ENDING: &str = ".sav";
const SAVE_SLOTS: u32 = 9;
/// Files TWiLight Menu++ finds by the game file's whole name.
const BY_NAME: [(Kind, &str, &str); 5] = [
    (Kind::Settings, "/_nds/TWiLightMenu/gamesettings", ".ini"),
    (Kind::BoxArt, "/_nds/TWiLightMenu/boxart", ".png"),
    (Kind::BoxArt, "/_nds/TWiLightMenu/boxart", ".bmp"),
    (Kind::Icon, "/_nds/TWiLightMenu/icons", ".png"),
    (Kind::Icon, "/_nds/TWiLightMenu/icons", ".bin"),
];
/// The header's title, then its game code.
const TITLE: (u64, usize) = (0, 12);
const CODE: (u64, usize) = (12, 4);
/// Names tried before giving up.
const NUMBERS_MAX: u32 = 99;

/// What a file that moves with a game is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Save,
    Settings,
    BoxArt,
    Icon,
}

/// Where a save sits, by the game's folder.
#[derive(Clone, Copy)]
enum Saves {
    Inside,
    Beside,
    Menu,
}

/// One file that may belong to a game.
#[derive(Clone, Copy)]
enum Part {
    Save(Saves, u32),
    Named(Kind, &'static str, &'static str),
    Game,
}

impl Part {
    /// Every file but the game that may belong to it.
    fn others() -> impl Iterator<Item = Part> {
        let saves = [Saves::Inside, Saves::Beside, Saves::Menu].into_iter();
        let slots = saves.flat_map(|saves| (0..=SAVE_SLOTS).map(move |slot| Part::Save(saves, slot)));
        slots.chain(BY_NAME.into_iter().map(|(kind, folder, ending)| Part::Named(kind, folder, ending)))
    }

    fn kind(self) -> Option<Kind> {
        match self {
            Part::Save(..) => Some(Kind::Save),
            Part::Named(kind, ..) => Some(kind),
            Part::Game => None,
        }
    }

    /// Its path for a game named `name` in `dir`.
    fn path(self, dir: &str, name: &str) -> String {
        match self {
            Part::Save(saves, slot) => {
                let save = save_name(name, slot);
                match saves {
                    Saves::Inside => paths::join(&paths::join(dir, SAVES), &save),
                    Saves::Beside => paths::join(dir, &save),
                    Saves::Menu => paths::join(MENU_SAVES, &save),
                }
            }
            Part::Named(_, folder, ending) => paths::join(folder, &format!("{name}{ending}")),
            Part::Game => paths::join(dir, name),
        }
    }
}

/// A save's name: every copy of the ending swapped.
fn save_name(name: &str, slot: u32) -> String {
    let ending = if slot == 0 { SAVE_ENDING.to_string() } else { format!("{SAVE_ENDING}{slot}") };
    match name.rfind('.') {
        Some(at) => name.replace(&name[at..], &ending),
        None => format!("{name}{ending}"),
    }
}

/// A game's new name and the files going with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rename {
    /// Each file's path and its new one, the game last.
    pub moves: Vec<(String, String)>,
    /// The DS games folder, when the game's folder is unreadable.
    pub folder: Option<String>,
    /// What moves besides the game, each kind once.
    pub kinds: Vec<Kind>,
}

impl Rename {
    /// The game's new name.
    pub fn name(&self) -> &str {
        self.moves.last().map_or("", |(_, to)| paths::name(to))
    }

    /// The game's path and its new one.
    pub fn game(&self) -> (&str, &str) {
        self.moves.last().map_or(("", ""), |(from, to)| (from, to))
    }

    /// All or none: a failure turns back those done.
    pub fn apply(&self, fs: &dyn Fs) -> Result<(), Stuck> {
        for (at, (from, to)) in self.moves.iter().enumerate() {
            let moved = card::ensure_dirs(fs, paths::parent(to)).and_then(|()| fs.rename(from, to));
            if let Err(error) = moved {
                let back = |pair: &&(String, String)| fs.rename(&pair.1, &pair.0).is_err();
                let left = self.moves[..at].iter().rev().filter(back).cloned().collect();
                return Err(Stuck { path: from.clone(), error, left });
            }
        }
        Ok(())
    }
}

/// Why a rename stopped; what stayed renamed.
#[derive(Debug)]
pub struct Stuck {
    pub path: String,
    pub error: io::Error,
    /// Renames that could not be turned back.
    pub left: Vec<(String, String)>,
}

/// `text` without the letters TWiLight Menu++ cannot read.
fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut has_dropped = false;
    for letter in text.chars() {
        if !is_readable(letter) {
            has_dropped = true;
            continue;
        }
        // A dropped letter between blanks leaves one blank.
        if letter == ' ' && has_dropped && out.ends_with(' ') {
            continue;
        }
        has_dropped = false;
        out.push(letter);
    }
    out
}

/// `name` made readable; `fallback` when no letter is left.
fn readable_name(name: &str, fallback: &str) -> String {
    let stem = paths::stem(name);
    let stem = if stem.is_empty() { name } else { stem };
    let ending = readable(&name[stem.len()..]);
    let kept = readable(stem);
    let kept = kept.trim_matches(' ');
    let stem = if kept.is_empty() { fallback } else { kept };
    format!("{stem}{}", ending.trim_end_matches(' '))
}

/// The header's title, else its game code, as a name.
fn header_name(fs: &dyn Fs, path: &str) -> String {
    let field = |(at, length): (u64, usize)| {
        let mut bytes = vec![0; length];
        let read = fs.open(path).and_then(|mut file| read_exact_at(file.as_mut(), at, &mut bytes));
        let is_kept = |letter: &char| letter.is_ascii_alphanumeric() || *letter == ' ';
        let text: String = bytes.iter().map(|byte| char::from(*byte)).filter(is_kept).collect();
        read.ok().map(|()| text.trim().to_string()).filter(|text| !text.is_empty())
    };
    field(TITLE).or_else(|| field(CODE)).unwrap_or_else(|| "game".into())
}

/// Plans the rename of the game at `path`, read only.
pub fn plan(fs: &dyn Fs, path: &str) -> Result<Rename, Failure> {
    plan_into(fs, path, Folder::Games.path(&Places::read(fs)).as_deref())
}

/// Like `plan`; an unreadable folder's game goes to `games`.
fn plan_into(fs: &dyn Fs, path: &str, games: Option<&str>) -> Result<Rename, Failure> {
    let failed = |error: io::Error| Failure::of_io(&error);
    let (dir, name) = (paths::parent(path), paths::name(path));
    let is_whole = |text: &str| text.chars().all(is_readable);
    let target = match games {
        _ if is_whole(dir) => dir,
        Some(games) if is_whole(games) => games,
        _ => return Err(Failure::GamePathUnwritable),
    };
    // No move may start or end in the undo space.
    if storage::holds_undo(path) || storage::is_undo(target) {
        return Err(Failure::UndoPrivate);
    }
    let new = readable_name(name, &header_name(fs, path));
    if target == dir && new == name {
        return Err(Failure::GamePathUnwritable);
    }
    let mut found = Vec::new();
    for part in Part::others() {
        if card::metadata(fs, &part.path(dir, name)).map_err(failed)?.is_some_and(|entry| !entry.is_folder) {
            found.push(part);
        }
    }
    found.push(Part::Game);
    for number in 1..=NUMBERS_MAX {
        let candidate = if number == 1 { new.clone() } else { paths::numbered(&new, false, number) };
        let moving: Vec<(Part, (String, String))> = found
            .iter()
            .map(|part| (*part, (part.path(dir, name), part.path(target, &candidate))))
            .filter(|(_, (from, to))| !paths::is_same(from, to))
            .collect();
        let taken = moving.iter().map(|(_, (_, to))| card::metadata(fs, to).map(|found| found.is_some()));
        if !taken.collect::<io::Result<Vec<bool>>>().map_err(failed)?.contains(&true) {
            let mut kinds: Vec<Kind> = moving.iter().filter_map(|(part, _)| part.kind()).collect();
            kinds.dedup();
            let folder = (target != dir).then(|| target.to_string());
            return Ok(Rename { moves: moving.into_iter().map(|(_, pair)| pair).collect(), folder, kinds });
        }
    }
    Err(Failure::Exists)
}
