//! Indexes used during a ROM scan.

use std::collections::{HashMap, HashSet};

use super::{SAVE_EXTENSION, SaveFile, TEXTS_MAX};
use crate::card::listed;
use crate::paths;
use crate::platform::{Entry, Fs};

/// Files read as text, by path: size and time.
#[derive(Clone, Debug, Default)]
pub(super) struct Texts(pub(super) Vec<(String, (u64, Option<u64>))>);

impl Texts {
    pub(super) fn find(&self, path: &str) -> Option<(u64, Option<u64>)> {
        self.0.binary_search_by(|(kept, _)| kept.as_str().cmp(path)).ok().map(|at| self.0[at].1)
    }

    /// Remembers `path`, unless the memory is full.
    pub(super) fn keep(&mut self, path: String, stamp: (u64, Option<u64>)) {
        match self.0.binary_search_by(|(kept, _)| kept.as_str().cmp(&path)) {
            Ok(at) => self.0[at].1 = stamp,
            Err(at) if self.0.len() < TEXTS_MAX => self.0.insert(at, (path, stamp)),
            Err(_) => {}
        }
    }
}

/// Save files by folder and lower-case stem; folders listed once.
#[derive(Default)]
pub(super) struct SaveIndex {
    folders: HashSet<String>,
    by_key: HashMap<String, usize>,
    files: Vec<SaveFile>,
}

impl SaveIndex {
    fn key(folder: &str, stem: &str) -> String {
        format!("{}:{folder}{stem}", folder.len())
    }

    /// Notes `folder`'s saves from `entries`, a listing already made.
    pub(super) fn note(&mut self, folder: &str, entries: &[Entry]) {
        if !self.folders.insert(folder.to_string()) {
            return;
        }
        let is_save = |entry: &&Entry| !entry.is_folder && paths::has_extension(&entry.name, &[SAVE_EXTENSION]);
        for entry in entries.iter().filter(is_save) {
            let key = Self::key(folder, &paths::stem(&entry.name).to_lowercase());
            let file = SaveFile { path: paths::join(folder, &entry.name), size: entry.size };
            if let Some(&slot) = self.by_key.get(&key) {
                self.files[slot] = file;
            } else {
                self.by_key.insert(key, self.files.len());
                self.files.push(file);
            }
        }
    }

    /// `stem`'s save in the first of `folders` holding one.
    pub(super) fn find(&mut self, fs: &dyn Fs, folders: &[String], stem: &str) -> Option<SaveFile> {
        folders.iter().find_map(|folder| {
            if !self.folders.contains(folder) {
                self.note(folder, &listed(fs, folder));
            }
            Some(self.files[*self.by_key.get(&Self::key(folder, stem))?].clone())
        })
    }
}
