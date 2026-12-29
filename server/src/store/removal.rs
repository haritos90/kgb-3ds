//! What removing an app takes: shown first, then deleted.

use std::collections::HashSet;
use std::sync::Arc;

use super::note::{Installed, Moved, Noted, Origin, Placed, folded};
use super::place;
use crate::card::{self, metadata};
use crate::failure::Result;
use crate::files;
use crate::paths::{is_junk, join};
use crate::platform::{Entry, Fs, Title, Titles};
use crate::state::{Note, Reach, State};
use crate::title_id::media_for;
use crate::titles::is_removable;
use crate::undo::{self, Item, Kind};

/// A file a removal takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaving {
    pub path: String,
    /// A file the app never placed was there.
    pub is_replaced: bool,
    pub size: u64,
}

/// Everything a removal touches, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Removal {
    pub origin: Origin,
    pub app: String,
    pub files: Vec<Leaving>,
    /// Folders the app's scripts made that will be empty.
    pub folders: Vec<String>,
    /// Titles to uninstall under Titles; no removal takes them.
    pub titles: Vec<u64>,
    /// Files left: the console, or this app, starts from them.
    pub left: Vec<String>,
    /// Files its scripts placed that somebody changed; they stay.
    pub changed: Vec<String>,
    /// Files that stay for its store's other apps: app, path.
    pub shared: Vec<(String, String)>,
    /// Files its scripts placed that no note lists.
    pub unlisted: usize,
    /// What its scripts moved but never placed; it stays.
    pub moved: Vec<Moved>,
}

/// What no removal of `origin`'s app `app` may take.
struct Held<'a> {
    fs: &'a dyn Fs,
    others: Vec<&'a Installed>,
}

/// Whether the console, or `program`, starts from `path`.
fn is_start_file(path: &str, program: Option<&String>) -> bool {
    place::is_start_file(path) || program.is_some_and(|own| place::may_name(path, own))
}

/// The file at `path`, if one is there.
fn standing(fs: &dyn Fs, path: &str) -> Result<Option<Entry>> {
    Ok(metadata(fs, path)?.filter(|found| !found.is_folder))
}

impl<'a> Held<'a> {
    fn new(fs: &'a dyn Fs, runs: &'a Noted, origin: &Origin, app: &str) -> Held<'a> {
        Held { fs, others: runs.all().filter(|run| !run.is_of(origin, app)).collect() }
    }

    fn has_file(&self, path: &str) -> bool {
        self.others.iter().any(|run| run.placed.holds(path))
    }

    /// The one that placed the file now at `path`.
    fn placer(&self, path: &str) -> Option<&Installed> {
        self.others.iter().find(|run| run.placed.owns(self.fs, path)).copied()
    }

    fn has_title(&self, title: u64) -> bool {
        self.others.iter().any(|run| run.placed.has_title(title))
    }
}

/// Those of `folders`, outer first, that are empty without `files`.
#[optimize(size)]
fn emptied(fs: &dyn Fs, folders: Vec<String>, files: &[Leaving]) -> Result<Vec<String>> {
    let mut going: HashSet<String> = files.iter().map(|file| folded(&file.path)).collect();
    let mut emptied = Vec::new();
    for folder in folders.into_iter().rev() {
        if !metadata(fs, &folder)?.is_some_and(|found| found.is_folder) {
            continue;
        }
        let mut is_empty = true;
        fs.list(&folder, &mut |entry| {
            is_empty = going.contains(&folded(&join(&folder, &entry.name)));
            is_empty
        })?;
        if is_empty {
            going.insert(folded(&folder));
            emptied.push(folder);
        }
    }
    emptied.reverse();
    Ok(emptied)
}

impl Removal {
    /// Adds the file `found`, which no other run holds.
    fn add(&mut self, found: &Entry, path: &str, is_replaced: bool, program: Option<&String>) {
        if is_start_file(path, program) {
            self.left.push(path.into());
        } else {
            self.files.push(Leaving { path: path.into(), is_replaced, size: found.size });
        }
    }

    /// Names the ones of `titles` that Titles would uninstall.
    #[optimize(size)]
    fn add_titles(&mut self, system: &dyn Titles, titles: &[u64], held: &Held<'_>) {
        let own = system.own_title().map(|(id, _)| id);
        let may_go = |id: &&u64| {
            let title = Title { id: **id, media: Some(media_for(**id)), ..Title::default() };
            is_removable(&title, own)
                && !held.has_title(title.id)
                && system.installed_version(title.id, media_for(title.id)).is_some()
        };
        self.titles.extend(titles.iter().filter(may_go));
    }

    /// What an app left here, unfinished runs included.
    #[optimize(size)]
    pub fn noted(fs: &dyn Fs, system: &dyn Titles, runs: &Noted, origin: &Origin, app: &str) -> Result<Removal> {
        let mut placed = Placed::default();
        let mut removal = Removal { origin: origin.clone(), app: app.into(), ..Removal::default() };
        let own = || runs.all().filter(|run| run.is_of(origin, app));
        for run in own() {
            removal.moved.extend(run.placed.moves().iter().cloned());
            removal.unlisted += run.placed.unlisted();
            run.placed.files().for_each(|file| placed.join_file(file));
            run.placed.folders().for_each(|folder| placed.add_folder(folder));
            run.placed.titles().for_each(|title| placed.add_title(title));
        }
        let (held, program) = (Held::new(fs, runs, origin, app), system.own_program());
        removal.add_titles(system, &placed.titles().collect::<Vec<u64>>(), &held);
        // Anyone can edit the note: its paths are checked.
        for file in placed.files().filter(|file| place::file(&file.path).is_ok_and(|path| path == file.path)) {
            let Some(found) = standing(fs, &file.path)? else { continue };
            // A failed run may name what never landed.
            let mut lines = own().filter_map(|run| run.placed.file(&file.path));
            if let Some(other) = held.placer(&file.path) {
                removal.shared.extend((other.origin == *origin).then(|| (other.app.clone(), file.path.clone())));
            } else if lines.any(|line| line.is_own(&found)) {
                removal.add(&found, &file.path, file.is_replaced, program.as_ref());
            } else {
                removal.changed.push(file.path.clone());
            }
        }
        // Two runs may tell of one file.
        let is_sound = |path: &str| place::file(path).is_ok_and(|sound| sound == path);
        removal.moved.retain(|moved| {
            is_sound(&moved.from) && is_sound(&moved.to) && !placed.owns(fs, &moved.to) && moved.stands(fs)
        });
        let folders = placed.folders().filter(|folder| place::folder(folder).is_ok_and(|path| path == *folder));
        removal.folders = emptied(fs, folders.map(Into::into).collect(), &removal.files)?;
        Ok(removal)
    }

    /// What the signed table's row of `app` names.
    #[optimize(size)]
    pub fn listed(
        fs: &dyn Fs,
        system: &dyn Titles,
        runs: &Noted,
        app: &str,
        files: &[&str],
        titles: &[u64],
    ) -> Result<Removal> {
        let mut removal = Removal { app: app.into(), ..Removal::default() };
        let (held, program) = (Held::new(fs, runs, &Origin::Table, app), system.own_program());
        removal.add_titles(system, titles, &held);
        let is_own = |path: &str| runs.all().any(|run| run.is_of(&Origin::Table, app) && run.placed.lists(path));
        for path in files.iter().filter_map(|path| place::file(path).ok()).filter(|path| !held.has_file(path)) {
            // What a script only moved there is the person's.
            let Some(found) = standing(fs, &path)? else { continue };
            let moved = runs.all().find_map(|run| run.placed.nearest(&path));
            match moved.filter(|_| !is_own(&path)) {
                Some(moved) if removal.moved.contains(moved) => {}
                Some(moved) => removal.moved.push(moved.clone()),
                None => removal.add(&found, &path, false, program.as_ref()),
            }
        }
        Ok(removal)
    }

    /// What is still its own by `runs`, read since.
    #[optimize(size)]
    pub(super) fn without_others(&self, fs: &dyn Fs, runs: &Noted) -> Removal {
        let held = Held::new(fs, runs, &self.origin, &self.app);
        let own = || runs.all().filter(|run| run.is_of(&self.origin, &self.app)).map(|run| &run.placed);
        let is_own = |path: &str| own().any(|placed| placed.owns(fs, path));
        let is_foreign = |path: &str| own().any(|placed| placed.lists(path)) || held.has_file(path);
        let mut files = Vec::new();
        for file in &self.files {
            if held.placer(&file.path).is_none() && (is_own(&file.path) || !is_foreign(&file.path)) {
                files.push(file.clone());
            }
        }
        Removal { files, ..self.clone() }
    }

    /// Whether nothing goes; something may stay.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.folders.is_empty() && self.titles.is_empty()
    }

    /// Whether nothing goes and nothing it could name stays.
    pub fn is_gone(&self) -> bool {
        self.is_empty()
            && self.shared.is_empty()
            && [&self.left, &self.changed].iter().all(|stay| stay.is_empty())
            && self.moved.is_empty()
            && self.unlisted == 0
    }

    /// Whether undo keeps every file that goes.
    pub fn is_kept(&self, state: &State) -> bool {
        let item = |file: &Leaving| Item::stored(Kind::Deleted, &file.path, false, file.size);
        // Undo never keeps a Mac's metadata; the rest decides.
        let kept: Vec<Item> = self.files.iter().filter(|file| !is_junk(&file.path)).map(item).collect();
        self.files.is_empty() || (!kept.is_empty() && undo::would_keep(undo::limit_now(state), &kept))
    }

    /// Deletes the files as one job, then emptied folders.
    #[optimize(size)]
    pub(super) fn run(&self, fs: &dyn Fs, state: &Arc<State>, reach: Reach, may_lose: bool) {
        let sources: Vec<String> = self.files.iter().map(|file| file.path.clone()).collect();
        if !sources.is_empty() && may_lose {
            files::run(fs, state, files::Job::Delete, &sources, "", reach);
        } else if !sources.is_empty() {
            let (junk, sources): (Vec<String>, Vec<String>) = sources.into_iter().partition(|path| is_junk(path));
            files::delete_kept(files::begin(state, files::Job::Delete, &sources, reach), fs, state, &sources);
            for path in junk {
                state.log_err(fs.remove_file(&path), |cause| Note::remove_failed(&path, cause));
            }
        }
        // Inner folders come after the ones that hold them.
        for folder in self.folders.iter().rev() {
            if metadata(fs, folder).is_ok_and(|found| found.is_some_and(|found| found.is_folder)) {
                state.log_err(card::remove_empty(fs, folder), |cause| Note::remove_failed(folder, cause));
            }
        }
    }
}
