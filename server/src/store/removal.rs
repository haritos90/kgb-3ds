//! What removing an app takes: shown first, then deleted.

use std::sync::Arc;

use super::note::{File, Installed, Placed};
use super::place;
use crate::card::{self, metadata};
use crate::failure::Result;
use crate::files;
use crate::platform::{Fs, Titles};
use crate::state::{Note, Reach, State};
use crate::title_id::media_for;

/// Everything a removal touches, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    pub app: String,
    pub files: Vec<File>,
    /// Folders the app's scripts made; full ones stay.
    pub folders: Vec<String>,
    /// Titles to uninstall under Titles; no removal takes them.
    pub titles: Vec<u64>,
    /// Files left, as the console starts from them.
    pub left: Vec<String>,
}

impl Removal {
    /// Adds the file at `path` if it may go.
    fn add(&mut self, fs: &dyn Fs, file: File) -> Result<()> {
        if metadata(fs, &file.path)?.is_none_or(|found| found.is_folder) {
            return Ok(());
        }
        if place::is_start_file(&file.path) {
            self.left.push(file.path);
        } else {
            self.files.push(file);
        }
        Ok(())
    }

    /// Names the installed ones of `titles`.
    fn add_titles(&mut self, system: &dyn Titles, titles: &[u64]) {
        let is_installed = |title: &&u64| system.installed_version(**title, media_for(**title)).is_some();
        self.titles.extend(titles.iter().filter(is_installed));
    }

    /// What `runs` of one app left on the console.
    pub fn noted(fs: &dyn Fs, system: &dyn Titles, runs: &[Installed]) -> Result<Removal> {
        let mut placed = Placed::default();
        for run in runs {
            run.placed.files().for_each(|file| placed.add_file(&file.path, file.is_replaced));
            run.placed.folders().for_each(|folder| placed.add_folder(folder));
            run.placed.titles().iter().for_each(|title| placed.add_title(*title));
        }
        let app = runs.first().map_or_default(|run| run.app.clone());
        let mut removal = Removal { app, ..Removal::default() };
        removal.add_titles(system, placed.titles());
        // Anyone can edit the note: its paths are checked.
        for file in placed.files().filter(|file| place::file(&file.path).is_ok_and(|path| path == file.path)) {
            removal.add(fs, file.clone())?;
        }
        let folders = placed.folders().filter(|folder| place::folder(folder).is_ok_and(|path| path == *folder));
        removal.folders = folders.map(Into::into).collect();
        Ok(removal)
    }

    /// What an app's table row names, folder words included.
    pub fn listed(fs: &dyn Fs, system: &dyn Titles, app: &str, files: &[&str], titles: &[u64]) -> Result<Removal> {
        let mut removal = Removal { app: app.into(), ..Removal::default() };
        removal.add_titles(system, titles);
        for path in files.iter().filter_map(|path| place::file(path).ok()) {
            removal.add(fs, File { path, is_replaced: false })?;
        }
        Ok(removal)
    }

    /// Whether no file goes and no title is named.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.titles.is_empty()
    }

    /// Deletes the files as one job, then emptied folders.
    pub(super) fn run(&self, fs: &dyn Fs, state: &Arc<State>, reach: Reach) {
        let sources: Vec<String> = self.files.iter().map(|file| file.path.clone()).collect();
        if !sources.is_empty() {
            files::run(fs, state, files::Job::Delete, &sources, "", reach);
        }
        // Inner folders come after the ones that hold them.
        for folder in self.folders.iter().rev() {
            if metadata(fs, folder).is_ok_and(|found| found.is_some_and(|found| found.is_folder)) {
                state.log_err(card::remove_empty(fs, folder), |cause| Note::remove_failed(folder, cause));
            }
        }
    }
}
