//! What one script's run put on the console.

use std::collections::{BTreeMap, HashSet};

use super::{ENTRY_BYTES, escaped, folded};
use crate::paths;

/// A file a script placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// A file the app never placed was there.
    pub is_replaced: bool,
}

/// A file or folder a script moved but never placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

impl Moved {
    /// Whether it still stands where the script left it.
    pub fn stands(&self, is_there: &dyn Fn(&str) -> bool) -> bool {
        is_there(&self.to) && !is_there(&self.from)
    }
}

/// What a script placed; outer folders come before inner ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// By path, as the card compares it.
    pub(super) files: BTreeMap<String, File>,
    pub(super) folders: BTreeMap<String, String>,
    pub(super) titles: Vec<u64>,
    /// Files it placed beside these, too many to list.
    pub(super) unlisted: usize,
    /// What was not its own, and where that went.
    pub(super) moves: Vec<Moved>,
    /// Where a change under way may have put another's file.
    pub(super) arriving: Vec<String>,
    /// Another app's titles it is about to replace.
    pub(super) arriving_titles: Vec<u64>,
}

impl Placed {
    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.files.values()
    }

    /// Folders it made.
    pub fn folders(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.folders.values().map(String::as_str)
    }

    /// Titles its packages installed.
    pub fn titles(&self) -> &[u64] {
        &self.titles
    }

    /// Files it placed beside `files`, too many to list.
    pub fn unlisted(&self) -> usize {
        self.unlisted
    }

    /// What it moved that it never placed.
    pub fn moves(&self) -> &[Moved] {
        &self.moves
    }

    /// Whether it holds no file and no title.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.titles.is_empty() && (self.unlisted == 0 || self.folders.is_empty())
    }

    /// Whether `path` is one of its files, listed or not.
    pub fn holds(&self, path: &str) -> bool {
        self.files.contains_key(&folded(path))
            || (self.unlisted > 0 && self.folders().any(|folder| paths::is_inside(folder, path)))
    }

    /// Counts its files instead of listing them.
    pub(super) fn unlist(&mut self) {
        self.unlisted += std::mem::take(&mut self.files).len();
    }

    /// Only counts its last files, to save `over` bytes.
    pub(super) fn shorten(&mut self, over: usize, may_drop_folders: bool) {
        let mut saved = 0;
        while saved < over
            && let Some((_, file)) = self.files.pop_last()
        {
            saved += escaped(&file.path).len() + ENTRY_BYTES;
            self.unlisted += 1;
        }
        if !may_drop_folders {
            return;
        }
        // Outer folders come first, and stay longest.
        while saved < over
            && let Some((_, folder)) = self.folders.pop_last()
        {
            saved += escaped(&folder).len() + ENTRY_BYTES;
        }
        if saved < over {
            self.moves.clear();
        }
    }

    /// Takes the folders of `older` around its own files.
    pub(super) fn take_folders(&mut self, older: &Placed) {
        let mut around: HashSet<&str> = HashSet::new();
        for path in self.files.keys() {
            let mut folder = paths::parent(path);
            while folder.len() > 1 && around.insert(folder) {
                folder = paths::parent(folder);
            }
        }
        let taken = older.folders.iter().filter(|(key, _)| around.contains(key.as_str()));
        let taken: Vec<String> = taken.map(|(_, folder)| folder.clone()).collect();
        taken.iter().for_each(|folder| self.add_folder(folder));
    }

    /// Whether it lists `path` as its file.
    pub fn lists(&self, path: &str) -> bool {
        self.files.contains_key(&folded(path))
    }

    /// The nearest thing it moved that is or holds `path`.
    pub fn nearest(&self, path: &str) -> Option<&Moved> {
        let holds = |moved: &&Moved| paths::is_same(&moved.to, path) || paths::is_inside(&moved.to, path);
        self.moves.iter().filter(holds).max_by_key(|moved| moved.to.len())
    }

    /// Whether what stands at `path` was only moved there.
    pub(super) fn has_moved(&self, path: &str) -> bool {
        !self.lists(path) && self.nearest(path).is_some()
    }

    /// Where the file at `path` was before the run.
    pub fn came_from(&self, path: &str) -> String {
        let back = self.nearest(path).and_then(|moved| paths::remap_prefix(path, &moved.to, &moved.from));
        back.unwrap_or_else(|| path.into())
    }

    /// Whether it made `path` where no other file was.
    pub fn is_new(&self, path: &str) -> bool {
        self.files.get(&folded(path)).is_some_and(|file| !file.is_replaced)
    }

    /// Notes a file; one placed before keeps what it said.
    pub fn add_file(&mut self, path: &str, is_replacing: bool) {
        let key = folded(path);
        let is_new = self.files.get(&key).map_or(!is_replacing, |file| !file.is_replaced);
        self.files.insert(key, File { path: path.into(), is_replaced: !is_new });
        // What stood there before is covered.
        self.moves.retain(|moved| !paths::is_same(&moved.to, path));
    }

    pub fn add_folder(&mut self, path: &str) {
        self.folders.entry(folded(path)).or_insert_with(|| path.into());
    }

    pub fn add_title(&mut self, title: u64) {
        if !self.titles.contains(&title) {
            self.titles.push(title);
        }
    }

    /// Drops `path` and all inside.
    pub fn forget(&mut self, path: &str) {
        self.forget_all(&HashSet::from([folded(path)]));
    }

    /// Drops all `gone`, folded, and what is inside.
    pub(super) fn forget_all(&mut self, gone: &HashSet<String>) {
        let is_inside = |kept: &str| kept.match_indices('/').any(|(at, _)| gone.contains(&kept[..at]));
        let is_kept = |kept: &String| !gone.contains(kept) && !is_inside(kept);
        self.files.retain(|kept, _| is_kept(kept));
        self.folders.retain(|kept, _| is_kept(kept));
        self.moves.retain(|moved| is_kept(&folded(&moved.to)));
    }

    /// Follows a rename; only its own file counts as placed.
    pub fn moved(&mut self, from: &str, to: &str, is_replacing: bool, is_folder: bool) {
        let key = folded(from);
        let is_own = self.files.contains_key(&key) || self.folders.contains_key(&key);
        if is_own && !is_folder {
            self.forget(from);
            return self.add_file(to, is_replacing);
        }
        // Nothing else stands at `to` now.
        self.forget(to);
        let remap = |path: String| paths::remap_prefix(&path, from, to).unwrap_or(path);
        let files = std::mem::take(&mut self.files).into_values().map(|file| File { path: remap(file.path), ..file });
        self.files = files.map(|file| (folded(&file.path), file)).collect();
        let folders = std::mem::take(&mut self.folders).into_values().map(remap);
        self.folders = folders.map(|folder| (folded(&folder), folder)).collect();
        let is_known = self.moves.iter().any(|moved| paths::is_same(&moved.to, from));
        self.moves.iter_mut().for_each(|moved| moved.to = remap(std::mem::take(&mut moved.to)));
        if !is_own && !is_known {
            self.moves.push(Moved { from: from.into(), to: to.into() });
        }
        self.moves.retain(|moved| !paths::is_same(&moved.from, &moved.to));
    }

    /// Tells of a move before it is made.
    pub fn announce_move(&mut self, from: &str, to: &str, is_folder: bool) {
        let (files, folders) = (self.files.clone(), self.folders.clone());
        self.moved(from, to, false, is_folder);
        self.arriving.extend((!self.lists(to)).then(|| to.into()));
        // What it leaves behind stands until then.
        files.into_values().for_each(|file| self.add_file(&file.path, file.is_replaced));
        folders.into_values().for_each(|folder| self.add_folder(&folder));
    }

    /// Tells of another app's file before it is covered.
    pub fn announce_file(&mut self, path: &str) {
        self.arriving.push(path.into());
    }

    /// Tells of another app's title before it is replaced.
    pub fn announce_title(&mut self, title: u64) {
        self.arriving_titles.push(title);
    }

    /// Keeps as its own what `older` placed and this moved.
    pub(super) fn follow(&mut self, older: &Placed) {
        for Moved { from, to } in self.moves.clone() {
            let key = folded(&from);
            if older.files.contains_key(&key) || older.folders.contains_key(&key) {
                self.moves.retain(|moved| moved.to != to);
            }
            for file in older.files() {
                if let Some(path) = paths::remap_prefix(&file.path, &from, &to) {
                    self.add_file(&path, file.is_replaced);
                }
            }
            for folder in older.folders().filter_map(|folder| paths::remap_prefix(folder, &from, &to)) {
                self.add_folder(&folder);
            }
        }
    }

    /// Takes over from `older` what is still on the card.
    pub(super) fn take_over(&mut self, older: Placed, is_there: &dyn Fn(&str) -> bool) {
        for (key, file) in older.files {
            if !self.files.contains_key(&key) && is_there(&file.path) {
                self.files.insert(key, file);
            }
        }
        for (key, folder) in older.folders {
            if is_there(&folder) {
                self.folders.entry(key).or_insert(folder);
            }
        }
        older.titles.into_iter().for_each(|title| self.add_title(title));
        for moved in older.moves {
            let is_taken = self.holds(&moved.to) || self.moves.iter().any(|own| paths::is_same(&own.to, &moved.to));
            if !is_taken && moved.stands(is_there) {
                self.moves.push(moved);
            }
        }
        // Files it could not list may be there still.
        self.unlisted = self.unlisted.max(older.unlisted.saturating_sub(self.files.len()));
    }

    /// Drops the paths onto which `other` moved something.
    pub(super) fn leave(&mut self, other: &Placed, is_there: &dyn Fn(&str) -> bool) {
        let is_covered =
            |path: &str| !other.lists(path) && other.nearest(path).is_some_and(|moved| moved.stands(is_there));
        self.files.retain(|_, file| !is_covered(&file.path));
    }

    /// Drops what `other` lists; what it only counted, it lost.
    pub(super) fn give_up(&mut self, other: &Placed) {
        self.files.retain(|_, file| !other.lists(&file.path));
        self.titles.retain(|title| !other.titles.contains(title));
        self.moves.retain(|moved| !other.lists(&moved.to));
    }

    /// Drops what is no longer on the card.
    pub(super) fn prune(&mut self, is_there: &dyn Fn(&str) -> bool) {
        self.files.retain(|_, file| is_there(&file.path));
        self.folders.retain(|_, folder| is_there(folder));
        self.moves.retain(|moved| moved.stands(is_there));
    }
}
