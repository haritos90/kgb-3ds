//! What deleting a `.3dsx` takes along, and what stays.

use std::io;

use super::homebrew::{self, HomebrewFile};
use crate::card::metadata;
use crate::failure::Result;
use crate::homebrew::Release;
use crate::paths;
use crate::platform::{Fs, Titles};
use crate::roms;
use crate::state::{Note, State};
use crate::store::note::{Noted, Notes};
use crate::store::removal::Removal;
use crate::store::{place, words};

/// The files that go with a program, and what stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// Its icon and description files.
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

/// What the Store's scripts placed.
fn noted(fs: &dyn Fs, state: &State) -> io::Result<Noted> {
    Notes::default().read(fs, state)
}

impl Taken {
    /// Reads what goes with the program at `path`, of `app`.
    pub fn read(fs: &dyn Fs, system: &dyn Titles, state: &State, path: &str, app: Option<&Release>) -> Taken {
        let listed = app.map_or_else(|| Ok(Taken::default()), |app| Taken::of_app(fs, system, state, path, app));
        // Files that could not be looked up stay.
        let mut taken = listed.unwrap_or_else(|fault| {
            state.log(Note::list_failed(path, fault));
            Taken::default()
        });
        let beside = homebrew::side_files(fs, path).into_iter().filter(|file| !taken.names(&file.path)).collect();
        taken.beside = beside;
        taken
    }

    /// The files `app` lists beside the program at `path`.
    fn of_app(fs: &dyn Fs, system: &dyn Titles, state: &State, path: &str, app: &Release) -> Result<Taken> {
        let files: Vec<&str> = app.files.iter().map(String::as_str).collect();
        let removal = Removal::listed(fs, system, &noted(fs, state)?, &words::named(&app.name), &files, &[])?;
        let mut taken = Taken::default();
        for file in files.into_iter().filter_map(|file| place::file(file).ok()) {
            if paths::is_same(&file, path) || taken.names(&file) {
                continue;
            }
            let leaving = removal.files.iter().find(|leaving| paths::is_same(&leaving.path, &file));
            match leaving.filter(|_| !homebrew::is_app(&file)) {
                Some(leaving) => taken.listed.push(roms::Removal { path: file, size: leaving.size }),
                None if metadata(fs, &file)?.is_some_and(|found| !found.is_folder) => taken.left.push(file),
                None => {}
            }
        }
        Ok(taken)
    }

    /// Whether the table's part of it holds `path`.
    fn names(&self, path: &str) -> bool {
        let goes = self.listed.iter().map(|file| &file.path);
        goes.chain(&self.left).any(|file| paths::is_same(file, path))
    }

    /// Every file that goes along with the program.
    pub fn files(&self) -> impl Iterator<Item = &roms::Removal> {
        self.beside.iter().chain(&self.listed)
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
