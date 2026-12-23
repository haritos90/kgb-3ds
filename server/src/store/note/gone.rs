//! Removed runs, remembered while undo may bring them back.

use std::io;

use super::{Installed, Notes, Origin, Placed, changed, save, settle, text};
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::state::State;

/// Marks runs that undo brought back; whether any did.
#[optimize(size)]
pub(super) fn take_back(fs: &dyn Fs, runs: &mut [Installed]) -> bool {
    // What stayed for another app tells nothing.
    let has_left = |path: &str| !runs.iter().any(|run| !run.is_gone && run.placed.lists(path));
    // Undo brings all of a removal, so one file tells.
    let told = |placed: &Placed| placed.files().find(|file| has_left(&file.path)).map(|file| file.path.clone());
    let is_back = |run: &Installed| run.is_gone && told(&run.placed).is_some_and(|path| run.placed.owns(fs, &path));
    let back: Vec<bool> = runs.iter().map(is_back).collect();
    runs.iter_mut().zip(&back).for_each(|(run, is_back)| run.is_gone &= !is_back);
    back.contains(&true)
}

impl Notes {
    /// Drops what a removal took; what others hold is theirs.
    #[optimize(size)]
    pub fn removed(&self, fs: &dyn Fs, state: &State, origin: &Origin, app: &str) -> io::Result<()> {
        let _held = self.is_checked.locked();
        let before = Self::load(fs, state)?;
        let mut runs = before.clone();
        settle(&mut runs, None);
        // One removal is remembered at a time.
        runs.retain(|run| !run.is_gone);
        let mut gone: Vec<Installed> = runs.iter().filter(|run| run.is_of(origin, app)).cloned().collect();
        let mut runs = changed(runs, origin, app, fs, |run, others| {
            others.iter().for_each(|other| run.placed.give_up(other, fs));
            if run.placed.is_empty() && run.placed.folders.is_empty() {
                run.placed.moves.clear();
            }
        });
        // Its folders go on with files that stay in them.
        for run in runs.iter_mut().filter(|run| run.origin == *origin && run.app != app) {
            gone.iter().for_each(|gone| run.placed.take_folders(&gone.placed));
        }
        for run in &mut gone {
            let others = runs.iter().filter(|other| other.origin == *origin && other.app != app);
            run.is_gone = true;
            run.placed.keep_gone(fs, |path| others.clone().any(|other| other.placed.lists(path)));
        }
        gone.retain(|run| !run.is_unfinished && !run.placed.is_empty());
        runs.append(&mut gone);
        // Too large, the note does without them.
        if text(&runs).is_none() {
            runs.retain(|run| !run.is_gone);
        }
        save(fs, &before, &runs)
    }
}
