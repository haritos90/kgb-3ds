//! What deleting a `.3dsx` takes along, and what stays.

use std::io;
use std::iter::once;

use super::homebrew::{self, HomebrewFile};
use crate::card::metadata;
use crate::failure::Result;
use crate::homebrew::Release;
use crate::paths;
use crate::platform::{Fs, Titles};
use crate::roms;
use crate::state::{Note, State};
use crate::store::note::{Installed, Moved, Noted, Origin};
use crate::store::removal::{Leaving, Removal};
use crate::store::{place, words};

/// Kinds of files that are a program each.
const PROGRAMS: &[&str] = &["3dsx", "nds", "dsi", "cia", "firm"];

/// The files that go with a program, and what stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// Icon and description files of every program that goes.
    pub beside: Vec<roms::Removal>,
    /// Others the signed table lists for its app.
    pub listed: Vec<roms::Removal>,
    /// Paths the table lists that stay on the card.
    pub left: Vec<String>,
}

/// The app that names `file`; none for a name shared.
pub fn app_of<'a>(
    releases: &'a [Release],
    file: &HomebrewFile,
    mut programs: impl Iterator<Item = &'a HomebrewFile>,
) -> Option<&'a Release> {
    let name = file.file_name();
    let mut naming = releases.iter().filter(|release| homebrew::lists_file(release, name));
    let app = naming.next()?;
    let is_copy = |other: &HomebrewFile| other.path != file.path && paths::is_same(other.file_name(), name);
    // Another copy still needs the app's files.
    (naming.next().is_none() && !programs.any(is_copy)).then_some(app)
}

/// Whether a script moved a file to `path`.
fn is_moved(fs: &dyn Fs, runs: &Noted, path: &str) -> bool {
    let is_there = |path: &str| fs.stat(path).is_ok();
    let holds = |moved: &Moved| paths::is_same(&moved.to, path) || paths::is_inside(&moved.to, path);
    let left = |run: &Installed| {
        !run.placed.holds(path) && run.placed.moves().iter().any(|moved| holds(moved) && moved.stands(&is_there))
    };
    runs.all().any(left)
}

impl Taken {
    /// What goes with `app`'s program; other apps list `others`.
    pub fn read(
        fs: &dyn Fs,
        system: &dyn Titles,
        state: &State,
        path: &str,
        app: Option<&Release>,
        others: &[String],
        noted: impl FnOnce() -> io::Result<Noted>,
    ) -> Taken {
        let of_app = |app| Taken::of_app(fs, system, &noted()?, path, app, others);
        let listed = app.map_or_else(|| Ok(Taken::default()), of_app);
        // Files that could not be looked up stay.
        let mut taken = listed.unwrap_or_else(|fault| {
            state.log(Note::list_failed(path, fault));
            Taken::default()
        });
        let beside = homebrew::side_files(fs, path).into_iter().filter(|file| !taken.names(&file.path)).collect();
        let others = std::mem::replace(&mut taken.beside, beside);
        taken.beside.extend(others);
        taken
    }

    /// The files `app` lists, and what of them stays.
    fn of_app(
        fs: &dyn Fs,
        system: &dyn Titles,
        runs: &Noted,
        path: &str,
        app: &Release,
        others: &[String],
    ) -> Result<Taken> {
        let name = words::named(&app.name);
        let is_own = |run: &&Installed| run.is_of(&Origin::Table, &name);
        let is_noted = |file: &str| runs.all().filter(is_own).any(|run| run.placed.lists(file));
        // Another program may be in use without this one.
        let is_other =
            |file: &str| !paths::is_same(file, path) && paths::has_extension(file, PROGRAMS) && !is_noted(file);
        let staying: Vec<String> = (app.files.iter().filter_map(|file| place::file(file).ok()))
            .filter(|file| is_other(file) && fs.stat(file).is_ok())
            .collect();
        let is_beside = |file: &str| {
            !homebrew::is_side(file, path) && staying.iter().any(|program| homebrew::is_side(file, program))
        };
        let is_shared = |file: &str| others.iter().any(|other| paths::is_same(other, file));
        let stays = |file: &str| is_other(file) || is_beside(file) || is_shared(file);
        // A person's file that a script moved stays too.
        let going = |files: &[&str]| -> Result<Vec<roms::Removal>> {
            let removal = Removal::listed(fs, system, runs, &name, files, &[])?;
            let may_go = |path: &str| !homebrew::is_app(path) && !is_moved(fs, runs, path) && !stays(path);
            let files = removal.files.into_iter().filter(|file| may_go(&file.path));
            Ok(files.map(|Leaving { path, size, .. }| roms::Removal { path, size }).collect())
        };
        let files: Vec<&str> = app.files.iter().map(String::as_str).collect();
        let goes = going(&files)?;
        let mut taken = Taken::default();
        for file in files.into_iter().filter_map(|file| place::file(file).ok()) {
            if paths::is_same(&file, path) || taken.names(&file) {
                continue;
            }
            match goes.iter().find(|going| paths::is_same(&going.path, &file)) {
                Some(going) => taken.listed.push(going.clone()),
                None if metadata(fs, &file)?.is_some_and(|found| !found.is_folder) => taken.left.push(file),
                None => {}
            }
        }
        let programs = taken.listed.iter().filter(|file| homebrew::is_program(&file.path));
        let beside: Vec<roms::Removal> = programs
            .flat_map(|program| homebrew::side_files(fs, &program.path))
            .filter(|file| !taken.names(&file.path))
            .collect();
        taken.beside = going(&beside.iter().map(|file| file.path.as_str()).collect::<Vec<_>>())?;
        Ok(taken)
    }

    /// Whether the table's part of it holds `path`.
    fn names(&self, path: &str) -> bool {
        let goes = self.listed.iter().map(|file| &file.path);
        goes.chain(&self.left).any(|file| paths::is_same(file, path))
    }

    /// Own folders of the listed programs, `path`'s first.
    pub fn folders<'a>(&'a self, path: &'a str) -> Vec<&'a str> {
        let others = self.listed.iter().map(|file| file.path.as_str()).filter(|path| homebrew::is_program(path));
        let mut folders: Vec<&str> = Vec::new();
        for folder in once(path).chain(others).filter_map(homebrew::folder_of) {
            if !folders.iter().any(|known| paths::is_same(known, folder)) {
                folders.push(folder);
            }
        }
        folders
    }

    /// Every file that goes along with the program.
    pub fn files(&self) -> impl Iterator<Item = &roms::Removal> {
        self.beside.iter().chain(&self.listed)
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
