//! What a run was allowed, before it and by answers.

use std::collections::HashSet;

use super::note::folded;
use super::place;
use super::script::Plan;
use crate::failure::Result;
use crate::paths;
use crate::platform::Fs;
use crate::pump;
use crate::state::Transfer;

/// What the person agreed to so far.
pub struct Consent<'a> {
    /// Start-up and system paths named before the run.
    named: Vec<&'a str>,
    /// Folders asked about, and whether they may go.
    folders: Vec<(String, bool)>,
    /// Folders that were to stay, whatever fills them later.
    kept: Vec<String>,
    /// Files of others it may change, folded.
    files: HashSet<String>,
    /// Those that it was told will go for good.
    lost: HashSet<String>,
}

impl<'a> Consent<'a> {
    pub fn new(plan: &'a Plan) -> Consent<'a> {
        Consent {
            named: plan.guarded(),
            folders: Vec::new(),
            kept: Vec::new(),
            files: HashSet::new(),
            lost: HashSet::new(),
        }
    }

    /// Whether changing `path` needs a question; an extraction fills `into`.
    pub fn is_unnamed(&self, into: Option<&str>, path: &str) -> bool {
        let is_named = |path: &str| self.named.iter().any(|named| paths::is_same(named, path));
        // A folder speaks only for what is extracted into it.
        let is_covered = || {
            into.is_some_and(|folder| is_named(folder) && paths::is_inside(folder, path))
                && !place::is_named_alone(path)
        };
        place::is_guarded(path) && !is_named(path) && !is_covered()
    }

    /// Keeps the answer about `folders`.
    pub fn answered(&mut self, folders: Vec<String>, may_go: bool) {
        if !may_go {
            self.kept.extend(folders.iter().cloned());
        }
        self.folders.extend(folders.into_iter().map(|folder| (folder, may_go)));
    }

    pub fn is_answered(&self, folder: &str) -> bool {
        self.folders.iter().any(|(known, _)| paths::is_same(known, folder))
    }

    /// Whether `folder` was to stay.
    pub fn is_refused(&self, folder: &str) -> bool {
        self.folders.iter().any(|(known, may_go)| !may_go && paths::is_same(known, folder))
    }

    /// Whether `path` lies in a folder that was to stay.
    pub fn is_kept(&self, path: &str) -> bool {
        self.kept.iter().any(|folder| paths::is_inside(folder, path))
    }

    /// Whether `file` of others, folded, may change.
    pub fn may_change(&self, file: &str) -> bool {
        self.files.contains(file)
    }

    /// Lets `files` of others, folded, change.
    pub fn allow(&mut self, files: impl IntoIterator<Item = String>) {
        self.files.extend(files);
    }

    /// Lets the `files`, folded, go for good.
    pub fn allow_loss(&mut self, files: HashSet<String>) {
        self.lost.extend(files);
    }

    /// Whether the file at `path` may go for good.
    pub fn may_lose(&self, path: &str) -> bool {
        self.lost.contains(&folded(path))
    }

    /// Whether `folder` may go; a Yes holds for one removal.
    pub fn take(&mut self, folder: &str) -> bool {
        let is_yes = |(known, may_go): &(String, bool)| *may_go && paths::is_same(known, folder);
        self.folders.iter().position(is_yes).map(|at| self.folders.swap_remove(at)).is_some()
    }

    /// Forgets answers about folders whose contents `path` changes.
    pub fn filled(&mut self, path: &str) {
        let is_other = |folder: &str| !paths::is_inside(folder, path) && !paths::is_inside(path, folder);
        self.folders.retain(|(folder, _)| !paths::is_same(folder, path) && is_other(folder));
    }
}

/// Files in `folder` that `picks` takes, named below `roots`.
pub fn picked_in(
    fs: &dyn Fs,
    transfer: &Transfer,
    folder: &str,
    roots: &[&str],
    picks: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let (mut found, mut below) = (Vec::new(), vec![String::new()]);
    while let Some(inner) = below.pop() {
        pump::stop_if_cancelled(transfer)?;
        fs.list(&format!("{folder}{inner}"), &mut |entry| {
            let path = format!("{inner}/{}", entry.name);
            let at = roots.iter().map(|root| format!("{root}{path}"));
            found.extend(at.filter(|at| !entry.is_folder && picks(at)));
            if entry.is_folder {
                below.push(path);
            }
            true
        })?;
    }
    found.sort_unstable();
    Ok(found)
}
