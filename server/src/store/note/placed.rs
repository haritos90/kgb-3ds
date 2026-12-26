//! What one script's run put on the console.

use std::collections::{BTreeMap, HashSet};

use super::{ENTRY_BYTES, NEW, REPLACED, Stamp, escaped, folded};
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::store::place;
use crate::undo::Seen;

/// Parts a size or a title's number from the time.
pub(super) const SEEN_MARK: char = '/';

/// A file a script placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// A file the app never placed was there.
    pub is_replaced: bool,
    /// As it landed; what differs now is somebody else's.
    pub(super) seen: Seen,
    /// As the change under way will leave it.
    pub(super) coming: Option<Seen>,
    /// As it stood before the last change, for undo.
    pub(super) earlier: Option<Seen>,
}

impl File {
    /// Whether `found` is this file, unchanged.
    pub fn is(&self, found: &Entry) -> bool {
        let found = (!found.is_folder).then(|| Seen::of(found));
        found.is_some() && (found == Some(self.seen) || found == self.coming)
    }

    /// Whether `found` is this file, or it one step back.
    pub fn is_own(&self, found: &Entry) -> bool {
        self.is(found) || (!found.is_folder && self.earlier == Some(Seen::of(found)))
    }

    /// Its line in the note.
    #[optimize(size)]
    pub(super) fn line(&self) -> String {
        let kind = if self.is_replaced { REPLACED } else { NEW };
        let look = |look: Option<Seen>| {
            look.map_or_default(|Seen { size, mtime }| {
                format!("{size}{SEEN_MARK}{}", mtime.map_or_default(|seconds| seconds.to_string()))
            })
        };
        let looks = [Some(self.seen), self.coming, self.earlier].map(look).join("\t");
        format!("{kind}\t{}\t{}\n", escaped(&self.path), looks.trim_end_matches('\t'))
    }

    /// Reads a line's cells after its kind.
    #[optimize(size)]
    pub(super) fn parse(is_replaced: bool, cells: &[String]) -> Option<File> {
        let look = |cell: &String| {
            let (size, mtime) = cell.split_once(SEEN_MARK)?;
            let mtime = if mtime.is_empty() { None } else { Some(mtime.parse().ok()?) };
            Some(Seen { size: size.parse().ok()?, mtime })
        };
        let (path, seen) = (cells.first()?.clone(), look(cells.get(1)?)?);
        let [coming, earlier] = [2, 3].map(|at| cells.get(at).and_then(look));
        Some(File { path, is_replaced, seen, coming, earlier })
    }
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
        fs.stat(&self.to).is_ok() && fs.stat(&self.from).is_err()
    }
}

/// What a script placed; outer folders come before inner ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// By path, as the card compares it.
    pub(super) files: BTreeMap<String, File>,
    pub(super) folders: BTreeMap<String, String>,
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
        let taken = older.folders.iter().filter(|(key, _)| around.contains(key.as_str()));
        let taken: Vec<String> = taken.map(|(_, folder)| folder.clone()).collect();
        taken.iter().for_each(|folder| self.add_folder(folder));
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
        self.file(path).is_some_and(|file| fs.stat(path).is_ok_and(|found| file.is(&found)))
    }

    /// The same, or as it stood one step back.
    pub fn owns(&self, fs: &dyn Fs, path: &str) -> bool {
        self.file(path).is_some_and(|file| fs.stat(path).is_ok_and(|found| file.is_own(&found)))
    }

    /// Whether it placed a program or a title.
    pub fn has_program(&self) -> bool {
        !self.titles.is_empty() || self.files().any(|file| place::is_program(&file.path))
    }

    /// A file that proves it, and whether one step back.
    #[optimize(size)]
    pub fn proof(&self, fs: &dyn Fs) -> Option<(&File, bool)> {
        // Beside a program, no other file tells.
        let has_program = self.has_program();
        let telling = || self.files().filter(|file| !has_program || place::is_program(&file.path));
        let new = telling().find(|file| self.stands(fs, &file.path)).map(|file| (file, false));
        new.or_else(|| telling().find(|file| self.owns(fs, &file.path)).map(|file| (file, true)))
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
        self.files.insert(key, File { path: path.into(), is_replaced, seen, coming: None, earlier: None });
        // What stood there before is covered.
        self.moves.retain(|moved| !paths::is_same(&moved.to, path));
    }

    /// Adds a file of the app's other run.
    pub fn join_file(&mut self, file: &File) {
        self.files.entry(folded(&file.path)).or_insert_with(|| file.clone());
    }

    /// Tells of a file before it lands.
    pub fn announce_file(&mut self, path: &str, is_replacing: bool, coming: Seen) {
        let new = || File { path: path.into(), is_replaced: is_replacing, seen: coming, coming: None, earlier: None };
        self.files.entry(folded(path)).and_modify(|file| file.coming = Some(coming)).or_insert_with(new);
    }

    pub fn add_folder(&mut self, path: &str) {
        self.folders.entry(folded(path)).or_insert_with(|| path.into());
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
    #[optimize(size)]
    pub fn announce_move(&mut self, from: &str, to: &str, is_replacing: bool, is_folder: bool) {
        if let Some(seen) = self.file(from).map(|file| file.seen).filter(|_| !is_folder) {
            return self.announce_file(to, is_replacing, seen);
        }
        let (files, folders) = (self.files.clone(), self.folders.clone());
        self.moved(from, to, is_replacing, is_folder);
        // What it leaves behind stands until then.
        self.files.extend(files);
        folders.into_values().for_each(|folder| self.add_folder(&folder));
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
            for file in older.files() {
                if let Some(path) = paths::remap_prefix(&file.path, &from, &to) {
                    self.announce_file(&path, file.is_replaced, file.seen);
                }
            }
            for folder in older.folders().filter_map(|folder| paths::remap_prefix(folder, &from, &to)) {
                self.add_folder(&folder);
            }
        }
    }

    /// Takes over from `older` what is still on the card.
    #[optimize(size)]
    pub(super) fn take_over(&mut self, older: Placed, fs: &dyn Fs) {
        for (key, mut file) in older.files {
            let own = self.files.get_mut(&key);
            // Two alike need no look at the card.
            if own.as_ref().is_some_and(|own| own.seen == file.seen) {
                continue;
            }
            let Ok(found) = fs.stat(&file.path) else { continue };
            match own {
                None => drop(self.files.insert(key, file)),
                // The older one stands until its place is taken.
                Some(own) if own.coming.is_none() && file.is(&found) && !own.is(&found) => {
                    (file.coming, file.seen) = (Some(own.seen), Seen::of(&found));
                    *own = file;
                }
                Some(_) => {}
            }
        }
        for (key, folder) in older.folders {
            if fs.stat(&folder).is_ok() {
                self.folders.entry(key).or_insert(folder);
            }
        }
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
            let Ok(found) = fs.stat(&own.path) else { return true };
            // Announced over a file that was its own.
            let is_followed = own.coming.is_some() || own.is_own(&found);
            let has_landed = new.is_some_and(|new| new.is(&found));
            let coming = match new {
                Some(new) if has_landed => new.coming,
                Some(new) if own.is_own(&found) => Some(new.coming.unwrap_or(new.seen)),
                _ => None,
            };
            if own.is(&found) || (has_landed && is_followed) {
                own.seen = Seen::of(&found);
            }
            if is_followed && coming.is_some() {
                own.earlier = Some(Seen::of(&found));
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
        let is_same = |file: &File| fs.stat(&file.path).is_ok_and(|found| file.is_own(&found));
        self.files.retain(|_, file| !place::is_program(&file.path) || is_same(file));
    }

    /// Keeps the files `taken` from the card, or `is_shared`.
    pub(super) fn keep_gone(&mut self, fs: &dyn Fs, taken: &HashSet<String>, is_shared: impl Fn(&str) -> bool) {
        self.files.retain(|key, file| match fs.stat(&file.path) {
            Ok(found) => file.is_own(&found) && is_shared(&file.path),
            Err(_) => taken.contains(key),
        });
        (self.titles, self.moves, self.unlisted) = (Vec::new(), Vec::new(), 0);
    }

    /// Drops what no longer stands as it was.
    pub(super) fn prune(&mut self, fs: &dyn Fs) {
        self.files.retain(|_, file| fs.stat(&file.path).is_ok_and(|found| file.is_own(&found)));
        self.folders.retain(|_, folder| fs.stat(folder).is_ok());
        self.moves.retain(|moved| moved.stands(fs));
    }
}
