//! Marks, clipboard and typing of the Files tab.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};

use server::files::Weight;
use server::platform::Entry;

/// Items waiting to be pasted.
pub struct Clipboard {
    pub paths: Vec<String>,
    /// Whether each item in `paths` is a folder.
    pub is_folder: Vec<bool>,
    /// Pasting moves them instead of copying.
    pub is_moving: bool,
}

impl Clipboard {
    /// Such as "FBI.cia" or "3 items".
    pub fn label(&self) -> String {
        super::kinds::name_or_count(&self.paths)
    }
}

/// What the system keyboard was opened for.
pub enum Typing {
    NewFolder,
    NewFile,
    /// The path being renamed.
    Rename(String),
    /// A folder to open by its path.
    GoTo,
    /// The words the folder is narrowed by.
    Search,
    /// Where the Convert page puts its CIA.
    ConvertFolder,
    /// The CIA's file name on the Convert page.
    ConvertName,
}

/// What Properties measures; no weight while it runs.
pub struct Measured {
    pub paths: Vec<String>,
    pub weight: Option<Weight>,
}

#[derive(Default)]
pub struct Manager {
    /// Names marked in the folder on screen.
    pub marked: BTreeSet<String>,
    pub clipboard: Option<Clipboard>,
    pub typing: Option<Typing>,
    /// Filled by the job that Properties starts.
    pub measured: Arc<Mutex<Option<Measured>>>,
}

impl Manager {
    /// The marked entries, else the one at `cursor`.
    pub fn targets<'a>(&self, entries: &'a [Entry], cursor: usize) -> Vec<&'a Entry> {
        if self.marked.is_empty() {
            return entries.get(cursor).into_iter().collect();
        }
        entries.iter().filter(|entry| self.marked.contains(&entry.name)).collect()
    }

    /// Marks or unmarks the entry at `cursor`.
    pub fn toggle(&mut self, entries: &[Entry], cursor: usize) {
        if let Some(entry) = entries.get(cursor)
            && !self.marked.remove(&entry.name)
        {
            self.marked.insert(entry.name.clone());
        }
    }

    /// Forgets marks whose entries are gone.
    pub fn keep_marks(&mut self, entries: &[Entry]) {
        if self.marked.is_empty() {
            return;
        }
        let listed: HashSet<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        self.marked.retain(|name| listed.contains(name.as_str()));
    }
}
