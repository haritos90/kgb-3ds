//! Files a script makes only to delete later.

use crate::card::discard;
use crate::paths;
use crate::platform::Fs;

/// One path a script believes its file is at.
struct Held {
    path: String,
    /// Where the file is; none once it moved on.
    aside: Option<String>,
}

/// What a script's path leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found<'a> {
    /// Its own file, waiting here.
    Aside(&'a str),
    /// Its own file, gone from there.
    Gone,
    /// Whatever the card holds.
    Card,
}

/// A run's files that wait aside.
#[derive(Default)]
pub struct Scratch {
    held: Vec<Held>,
    /// Folders made for members, dropped at the end.
    folders: Vec<String>,
}

impl Scratch {
    fn position(&self, path: &str) -> Option<usize> {
        self.held.iter().position(|held| paths::is_same(&held.path, path))
    }

    pub fn find(&self, path: &str) -> Found<'_> {
        match self.position(path).map(|at| self.held[at].aside.as_deref()) {
            Some(Some(aside)) => Found::Aside(aside),
            Some(None) => Found::Gone,
            None => Found::Card,
        }
    }

    /// Keeps the file at `aside` for `path`.
    pub fn hold(&mut self, fs: &dyn Fs, path: &str, aside: String) {
        self.drop_file(fs, path);
        match self.position(path) {
            Some(at) => self.held[at].aside = Some(aside),
            None => self.held.push(Held { path: path.into(), aside: Some(aside) }),
        }
    }

    /// Hands out the file kept for `path`.
    pub fn take(&mut self, path: &str) -> Option<String> {
        let at = self.position(path)?;
        self.held[at].aside.take()
    }

    /// Deletes the file kept for `path`, if one is.
    pub fn drop_file(&mut self, fs: &dyn Fs, path: &str) {
        if let Some(aside) = self.take(path) {
            discard(fs, &aside);
        }
    }

    /// Forgets `path`: a file of the card lies there now.
    pub fn forget(&mut self, fs: &dyn Fs, path: &str) {
        self.drop_file(fs, path);
        self.held.retain(|held| !paths::is_same(&held.path, path));
    }

    pub fn add_folder(&mut self, folder: String) {
        self.folders.push(folder);
    }

    /// Files whose delete never came, as aside and path.
    pub fn left(&self) -> Vec<(String, String)> {
        self.held.iter().filter_map(|held| Some((held.aside.clone()?, held.path.clone()))).collect()
    }

    /// Deletes everything still aside.
    pub fn clear(&mut self, fs: &dyn Fs) {
        for held in self.held.drain(..) {
            held.aside.iter().for_each(|aside| discard(fs, aside));
        }
        self.folders.drain(..).for_each(|folder| discard(fs, &folder));
    }
}
