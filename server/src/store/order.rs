//! A script to run, and what its sheet told.

use super::note::Origin;
use super::place;
use super::script::Plan;
use crate::paths;

/// Whether `name` is `stem` alone, or `stem` and an ending.
fn is_called(name: &str, stem: &str) -> bool {
    let ending = |head: &str| name[head.len()..].chars().next();
    let head = name.char_indices().map(|(at, _)| &name[..at]).chain([name]).find(|head| paths::is_same(head, stem));
    head.is_some_and(|head| ending(head).is_none_or(|next| !next.is_alphanumeric()))
}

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

    /// Whether `path` is another app's file, or its data.
    fn is_beside(&self, path: &str) -> bool {
        self.beside.iter().any(|file| {
            let own = paths::parent(file);
            if self.folders.iter().any(|folder| paths::is_inside(folder, own)) {
                return paths::is_inside(own, path);
            }
            // Its data beside it, where apps share the folder.
            let stem = paths::stem(paths::name(file));
            place::entry(own, path).is_some_and(|name| is_called(name, stem))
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
    /// What its sheet told goes or is replaced.
    pub gone: Vec<String>,
    /// What its sheet told of files only the archive names.
    pub agreed: Agreed,
    /// Titles that the signed table gives the app.
    pub ids: Vec<u64>,
    /// The names of its packages, by the same table.
    pub called: Vec<String>,
    /// Installed titles that its sheet knew as the app's.
    pub titles: Vec<u64>,
    /// The version its sheet read; empty when only noted.
    pub installed: String,
    /// Its sheet told of an older version.
    pub is_step_back: bool,
}
