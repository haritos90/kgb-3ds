//! What one script's run put on the console.

use std::collections::HashSet;

use super::sorted::PathMap;
use super::{ENTRY_BYTES, File, Stamp, Stands, escaped, folded};
use crate::platform::{Entry, Fs};
use crate::store::place;
use crate::titles::launcher;
use crate::undo::Seen;
use crate::{firm, paths};

/// Metadata of `path`, when the card has it.
#[inline(never)]
fn stat(fs: &dyn Fs, path: &str) -> Option<Entry> {
    fs.stat(path).ok()
}

/// A file or folder a script moved but never placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

impl Moved {
    /// Whether it still stands where the script left it.
    pub fn stands(&self, fs: &dyn Fs) -> bool {
        stat(fs, &self.to).is_some() && stat(fs, &self.from).is_none()
    }
}

/// What a script placed; outer folders come before inner ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// By path, as the card compares it.
    pub(super) files: PathMap<File>,
    pub(super) folders: PathMap<String>,
    /// By ID, each as it looked once installed.
    pub(super) titles: Vec<(u64, Stamp)>,
    /// Files it placed beside these, too many to list.
    pub(super) unlisted: usize,
    /// What was not its own, and where that went.
    pub(super) moves: Vec<Moved>,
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
    pub fn titles(&self) -> impl Iterator<Item = u64> {
        self.titles.iter().map(|(title, _)| *title)
    }

    pub fn has_title(&self, title: u64) -> bool {
        self.titles().any(|own| own == title)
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
        self.lists(path) || self.counts(path)
    }

    /// Whether `path` may be one of the files not listed.
    pub(in crate::store) fn counts(&self, path: &str) -> bool {
        self.unlisted > 0 && !self.lists(path) && self.folders().any(|folder| paths::is_inside(folder, path))
    }

    /// Counts its files instead of listing them.
    pub(super) fn unlist(&mut self) {
        self.unlisted += std::mem::take(&mut self.files).len();
    }

    /// Only counts its last files, to save `over` bytes.
    #[optimize(size)]
    pub(super) fn shorten(&mut self, over: usize, may_drop_folders: bool) {
        let mut saved = 0;
        for file in self.files.values_mut().filter(|file| file.earlier.is_some()) {
            if saved >= over {
                break;
            }
            let before = file.line().len();
            file.earlier = None;
            saved += before - file.line().len();
        }
        while saved < over
            && let Some((_, file)) = self.files.pop_last()
        {
            saved += file.line().len();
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
    #[optimize(size)]
    pub(super) fn take_folders(&mut self, older: &Placed) {
        let mut around: HashSet<&str> = HashSet::new();
        for path in self.files.keys() {
            let mut folder = paths::parent(path);
            while folder.len() > 1 && around.insert(folder) {
                folder = paths::parent(folder);
            }
        }
        let taken: Vec<(String, String)> = older
            .folders
            .iter()
            .filter(|(key, _)| around.contains(key.as_str()))
            .map(|(key, folder)| (key.clone(), folder.clone()))
            .collect();
        self.folders.merge(PathMap::from_entries(taken, false), false);
    }

    /// Its line of the file at `path`.
    pub fn file(&self, path: &str) -> Option<&File> {
        self.files.get(&folded(path))
    }

    /// Whether it lists `path` as its file.
    pub fn lists(&self, path: &str) -> bool {
        self.file(path).is_some()
    }

    /// Whether the file at `path` is the one it placed.
    pub fn stands(&self, fs: &dyn Fs, path: &str) -> bool {
        self.file(path).is_some_and(|file| stat(fs, path).is_some_and(|found| file.is(&found)))
    }

    /// The same, or as it stood one step back.
    pub fn owns(&self, fs: &dyn Fs, path: &str) -> bool {
        self.file(path).is_some_and(|file| stat(fs, path).is_some_and(|found| file.is_own(&found)))
    }

    /// Whether it placed a program or a title.
    pub fn has_program(&self) -> bool {
        !self.titles.is_empty() || self.files().any(|file| place::is_program(&file.path))
    }

    /// Its files at paths that `is_meant`, as each stands there.
    pub fn there(&self, fs: &dyn Fs, is_meant: impl Fn(&str) -> bool) -> impl Iterator<Item = (&File, Stands)> {
        let files = self.files().filter(move |file| is_meant(&file.path));
        files.filter_map(|file| Some((file, file.stands(&stat(fs, &file.path)?))))
    }

    /// A file that proves it, and whether one step back.
    #[optimize(size)]
    pub fn proof(&self, fs: &dyn Fs) -> Option<(&File, bool)> {
        // Beside a program, no other file tells.
        let has_program = self.has_program();
        let telling = |path: &str| !has_program || place::is_program(path);
        let of = |wanted| self.there(fs, telling).find(|(_, stands)| *stands == wanted);
        let new = of(Stands::AsLeft).map(|(file, _)| (file, false));
        new.or_else(|| of(Stands::Back).map(|(file, _)| (file, true)))
    }

    /// Its programs that may name their version, as each stands.
    pub fn versioned(&self, fs: &dyn Fs) -> Vec<(&File, Stands)> {
        self.there(fs, |path| firm::is_firm(path) || launcher::is_launcher(path)).collect()
    }

    /// The nearest thing it moved that is or holds `path`.
    pub fn nearest(&self, path: &str) -> Option<&Moved> {
        let holds = |moved: &&Moved| paths::is_same(&moved.to, path) || paths::is_inside(&moved.to, path);
        self.moves.iter().filter(holds).max_by_key(|moved| moved.to.len())
    }

    /// Where the file at `path` was before the run.
    pub fn came_from(&self, path: &str) -> String {
        let back = self.nearest(path).and_then(|moved| paths::remap_prefix(path, &moved.to, &moved.from));
        back.unwrap_or_else(|| path.into())
    }

    /// Whether it made `path` where no other file was.
    pub fn is_new(&self, path: &str) -> bool {
        self.file(path).is_some_and(|file| !file.is_replaced)
    }

    /// Notes a file; one placed before keeps `is_replaced`.
    pub fn add_file(&mut self, path: &str, is_replacing: bool, seen: Seen) {
        let key = folded(path);
        let is_replaced = self.files.get(&key).map_or(is_replacing, |file| file.is_replaced);
        self.files.insert(key, File::new(path, is_replaced, seen));
        // What stood there before is covered.
        self.moves.retain(|moved| !paths::is_same(&moved.to, path));
    }

    /// Notes landed files in bulk; earlier ones keep `is_replaced`.
    #[inline(never)]
    pub(in crate::store) fn add_files(&mut self, entries: &[(&str, bool, Seen)]) {
        if entries.is_empty() {
            return;
        }
        let added: Vec<(String, File)> = entries
            .iter()
            .map(|&(path, is_replacing, seen)| {
                let key = folded(path);
                let is_replaced = self.files.get(&key).map_or(is_replacing, |file| file.is_replaced);
                (key, File::new(path, is_replaced, seen))
            })
            .collect();
        let batch = PathMap::from_entries(added, true);
        if !self.moves.is_empty() {
            self.moves.retain(|moved| !batch.contains_key(&folded(&moved.to)));
        }
        self.files.merge(batch, true);
    }

    /// Adds a file of the app's other run.
    pub fn join_file(&mut self, file: &File) {
        self.files.insert_if_missing(folded(&file.path), || file.clone());
    }

    /// Joins another run's files, folders, and titles.
    #[inline(never)]
    pub(in crate::store) fn join_from(&mut self, other: &Placed) {
        self.files.merge(other.files.clone(), false);
        self.folders.merge(other.folders.clone(), false);
        other.titles().for_each(|title| self.add_title(title));
    }

    /// Tells of a file before it lands.
    pub fn announce_file(&mut self, path: &str, is_replacing: bool, coming: Seen) {
        let new = || File::new(path, is_replacing, coming);
        self.files.upsert(folded(path), |file| file.coming = Some(coming), new);
    }

    /// Tells of files in bulk before they land.
    #[inline(never)]
    pub(in crate::store) fn announce_files(&mut self, entries: &[(&str, bool, Seen)]) {
        let mut added = Vec::new();
        for &(path, is_replacing, coming) in entries {
            let key = folded(path);
            if let Some(file) = self.files.find_mut(&key) {
                file.coming = Some(coming);
            } else {
                added.push((key, File::new(path, is_replacing, coming)));
            }
        }
        if !added.is_empty() {
            self.files.merge(PathMap::from_entries(added, true), false);
        }
    }

    pub fn add_folder(&mut self, path: &str) {
        self.folders.insert_if_missing(folded(path), || path.into());
    }

    /// Adds folders in bulk, keeping existing paths on collision.
    #[inline(never)]
    pub(in crate::store) fn add_folders(&mut self, paths: &[&str]) {
        if paths.is_empty() {
            return;
        }
        let added: Vec<(String, String)> = paths.iter().map(|&path| (folded(path), path.into())).collect();
        self.folders.merge(PathMap::from_entries(added, false), false);
    }

    pub fn add_title(&mut self, title: u64) {
        self.join_title(title, Stamp::default());
    }

    /// Adds a title of the app's other run.
    pub(super) fn join_title(&mut self, title: u64, stamp: Stamp) {
        if !self.has_title(title) {
            self.titles.push((title, stamp));
        }
    }

    /// Notes a title just installed, whatever it was before.
    pub fn land_title(&mut self, title: u64, stamp: Stamp) {
        self.join_title(title, stamp);
        self.titles.iter_mut().filter(|(own, _)| *own == title).for_each(|(_, look)| *look = stamp);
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
    #[optimize(size)]
    pub fn moved(&mut self, from: &str, to: &str, is_replacing: bool, is_folder: bool) {
        let key = folded(from);
        if let Some(seen) = self.files.get(&key).map(|file| file.seen).filter(|_| !is_folder) {
            self.forget(from);
            return self.add_file(to, is_replacing, seen);
        }
        let is_own = self.folders.contains_key(&key);
        // Nothing else stands at `to` now.
        self.forget(to);
        let remap = |path: &mut String| {
            let next = paths::remap_prefix(path, from, to)?;
            *path = next;
            Some(folded(path))
        };
        self.files.rekey(|file| remap(&mut file.path));
        self.folders.rekey(remap);
        let is_known = self.moves.iter().any(|moved| paths::is_same(&moved.to, from));
        for moved in &mut self.moves {
            if let Some(next) = paths::remap_prefix(&moved.to, from, to) {
                moved.to = next;
            }
        }
        if !is_own && !is_known {
            self.moves.push(Moved { from: from.into(), to: to.into() });
        }
        self.moves.retain(|moved| !paths::is_same(&moved.from, &moved.to));
    }

    /// Tells of a move before it is made.
    #[optimize(size)]
    pub fn announce_move(&mut self, from: &str, to: &str, is_replacing: bool, is_folder: bool) {
        if let Some(seen) = self.file(from).map(|file| file.seen).filter(|_| !is_folder) {
            return self.announce_file(to, is_replacing, seen);
        }
        let (files, folders) = (self.files.clone(), self.folders.clone());
        self.moved(from, to, is_replacing, is_folder);
        // What it leaves behind stands until then.
        self.files.merge(files, true);
        self.folders.merge(folders, false);
    }

    /// Tells of another app's title before it is replaced.
    pub fn announce_title(&mut self, title: u64) {
        self.arriving_titles.push(title);
    }

    /// Keeps as its own what `older` placed and this moved.
    #[optimize(size)]
    pub(super) fn follow(&mut self, older: &Placed) {
        for Moved { from, to } in self.moves.clone() {
            if older.lists(&from) || older.folders.contains_key(&folded(&from)) {
                self.moves.retain(|moved| moved.to != to);
            }
            let files: Vec<(String, bool, Seen)> = older
                .files()
                .filter_map(|file| Some((paths::remap_prefix(&file.path, &from, &to)?, file.is_replaced, file.seen)))
                .collect();
            let file_refs: Vec<(&str, bool, Seen)> =
                files.iter().map(|(path, replaced, seen)| (path.as_str(), *replaced, *seen)).collect();
            self.announce_files(&file_refs);
            let folders: Vec<String> =
                older.folders().filter_map(|folder| paths::remap_prefix(folder, &from, &to)).collect();
            let folder_refs: Vec<&str> = folders.iter().map(String::as_str).collect();
            self.add_folders(&folder_refs);
        }
    }

    /// Takes over from `older` what is still on the card.
    #[optimize(size)]
    pub(super) fn take_over(&mut self, mut older: Placed, fs: &dyn Fs) {
        older.files.retain(|key, file| {
            let own = self.files.find_mut(key);
            // Two alike need no look at the card.
            if own.as_ref().is_some_and(|own| own.seen == file.seen) {
                return false;
            }
            let Some(found) = stat(fs, &file.path) else { return false };
            match own {
                None => true,
                // The older one stands until its place is taken.
                Some(own) if own.coming.is_none() && file.is(&found) && !own.is(&found) => {
                    (file.coming, file.seen) = (Some(own.seen), Seen::of(&found));
                    std::mem::swap(own, file);
                    false
                }
                Some(_) => false,
            }
        });
        self.files.merge(older.files, false);
        older.folders.retain(|key, folder| !self.folders.contains_key(key) && stat(fs, folder).is_some());
        self.folders.merge(older.folders, false);
        older.titles.into_iter().for_each(|(title, stamp)| self.join_title(title, stamp));
        for moved in older.moves {
            let is_taken = self.holds(&moved.to) || self.moves.iter().any(|own| paths::is_same(&own.to, &moved.to));
            if !is_taken && moved.stands(fs) {
                self.moves.push(moved);
            }
        }
        // Files it could not list may be there still.
        self.unlisted = self.unlisted.max(older.unlisted.saturating_sub(self.files.len()));
    }

    /// Drops the paths onto which `other` moved something.
    pub(super) fn leave(&mut self, other: &Placed, fs: &dyn Fs) {
        let is_covered = |path: &str| !other.lists(path) && other.nearest(path).is_some_and(|moved| moved.stands(fs));
        self.files.retain(|_, file| !is_covered(&file.path));
    }

    /// Follows the files that `other` puts over its own.
    #[optimize(size)]
    pub(super) fn share(&mut self, other: &Placed, fs: &dyn Fs) {
        self.files.retain(|key, own| {
            let new = other.files.get(key).filter(|new| (new.seen, new.coming) != (own.seen, own.coming));
            if new.is_none() && own.coming.is_none() {
                return true;
            }
            let Some(found) = stat(fs, &own.path) else { return true };
            // Announced over a file that was its own.
            let is_followed = own.coming.is_some() || own.is_own(&found);
            let has_landed = new.is_some_and(|new| new.is(&found));
            let coming = match new {
                Some(new) if has_landed => new.coming,
                Some(new) if own.is_own(&found) => Some(new.coming.unwrap_or(new.seen)),
                _ => None,
            };
            if is_followed && coming.is_some() {
                own.is_reinstalled = own.stands(&found) == Stands::AsLeft;
                own.earlier = Some(Seen::of(&found));
            }
            if own.is(&found) || (has_landed && is_followed) {
                own.seen = Seen::of(&found);
            }
            own.coming = coming;
            !has_landed || is_followed
        });
    }

    /// Drops what `other` put there, not what it counted.
    pub(super) fn give_up(&mut self, other: &Placed, fs: &dyn Fs) {
        self.files.retain(|_, file| !other.owns(fs, &file.path));
        self.give_up_titles(other, fs);
    }

    /// Drops the titles and moves that `other` replaced.
    pub(super) fn give_up_titles(&mut self, other: &Placed, fs: &dyn Fs) {
        self.titles.retain(|(title, _)| !other.has_title(*title));
        self.moves.retain(|moved| !other.owns(fs, &moved.to));
    }

    /// Drops its programs that changed.
    pub fn drop_changed_programs(&mut self, fs: &dyn Fs) {
        let is_same = |file: &File| stat(fs, &file.path).is_some_and(|found| file.is_own(&found));
        self.files.retain(|_, file| !place::is_program(&file.path) || is_same(file));
    }

    /// Keeps the files `taken` from the card, or `is_shared`.
    pub(super) fn keep_gone(&mut self, fs: &dyn Fs, taken: &HashSet<String>, is_shared: impl Fn(&str) -> bool) {
        self.files.retain(|key, file| match stat(fs, &file.path) {
            Some(found) => file.is_own(&found) && is_shared(&file.path),
            None => taken.contains(key),
        });
        (self.titles, self.moves, self.unlisted) = (Vec::new(), Vec::new(), 0);
    }

    /// Drops what no longer stands as it was.
    pub(super) fn prune(&mut self, fs: &dyn Fs) {
        self.files.retain(|_, file| stat(fs, &file.path).is_some_and(|found| file.is_own(&found)));
        self.folders.retain(|_, folder| stat(fs, folder).is_some());
        self.moves.retain(|moved| moved.stands(fs));
    }
}
