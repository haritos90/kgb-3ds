//! A script to run, and what its sheet told.

use super::note::Origin;
use super::place;
use super::script::Plan;
use crate::paths;

/// Folders the sheet named, which an archive may write over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agreed {
    /// The app's own folders, holding files no store placed.
    pub folders: Vec<String>,
    /// Files that show other apps on the card.
    pub beside: Vec<String>,
}

impl Agreed {
    /// Whether the sheet told of `path`; never a guarded file.
    pub(super) fn covers(&self, path: &str) -> bool {
        self.folders.iter().any(|folder| paths::is_inside(folder, path))
            && !place::is_guarded(path)
            && !self.is_beside(path)
    }

    /// Whether `path` is another app's, or in its folder.
    fn is_beside(&self, path: &str) -> bool {
        self.beside.iter().any(|file| {
            let own = paths::parent(file);
            let is_own = self.folders.iter().any(|folder| paths::is_inside(folder, own));
            paths::is_same(file, path) || (is_own && paths::is_inside(own, path))
        })
    }
}

/// A script to run, as its app's page offers it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub origin: Origin,
    /// The app's name in its store.
    pub app: String,
    pub script: String,
    /// The version and day the table gives.
    pub version: String,
    pub released: String,
    pub plan: Plan,
    /// Files and folders of others that its sheet named.
    pub named: Vec<String>,
    /// What its sheet told goes, moved first or not.
    pub gone: Vec<String>,
    /// What its sheet told of files only the archive names.
    pub agreed: Agreed,
    /// Titles that the signed table gives the app.
    pub ids: Vec<u64>,
    /// The names of its packages, by the same table.
    pub called: Vec<String>,
    /// Its sheet told of an older version.
    pub is_step_back: bool,
}
