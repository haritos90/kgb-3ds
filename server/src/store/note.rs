//! What each script placed, for updates and removals.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use super::details::unescape;
use crate::card::{self, app_path, dirs, metadata};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::state::{Note, State};
use crate::storage::STORE_FILE;

/// The most the file holds.
const MOST_NOTE_BYTES: usize = 1024 * 1024;
/// Where a file too large to read goes.
const BAD_FILE: &str = app_path!("/store-v1.bad");
/// Line kinds, by their first cell.
const RUN: &str = "run";
const NEW: &str = "+";
const REPLACED: &str = "*";
const FOLDER: &str = "/";
const TITLE: &str = "=";
const UNLISTED: &str = "#";
/// Starts an added store's identity; the signed table has none.
const ADDED: char = '@';

/// The store an app comes from; none speaks for another's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// The signed table.
    #[default]
    Table,
    /// An added store, by an identity that never changes.
    Added(String),
}

impl Origin {
    /// Whether the app's own key vouches for the store.
    pub fn is_signed(&self) -> bool {
        *self == Origin::Table
    }

    fn cell(&self) -> String {
        match self {
            Origin::Table => String::new(),
            Origin::Added(store) => format!("{ADDED}{store}"),
        }
    }

    fn parse(cell: &str) -> Option<Origin> {
        match cell.strip_prefix(ADDED) {
            Some(store) => Some(Origin::Added(store.into())),
            None => cell.is_empty().then_some(Origin::Table),
        }
    }
}

/// `path` as the card compares it.
pub(super) fn folded(path: &str) -> String {
    paths::folded(path).collect()
}

/// A file a script placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// A file the app never placed was there.
    pub is_replaced: bool,
}

/// What a script placed; outer folders come before inner ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// By path, as the card compares it.
    files: BTreeMap<String, File>,
    folders: BTreeMap<String, String>,
    titles: Vec<u64>,
    /// Files it placed beside these, too many to list.
    unlisted: usize,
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
    fn unlist(&mut self) {
        self.unlisted += std::mem::take(&mut self.files).len();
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
        let key = folded(path);
        let is_kept =
            |kept: &String| kept.strip_prefix(&key).is_none_or(|rest| !(rest.is_empty() || rest.starts_with('/')));
        self.files.retain(|kept, _| is_kept(kept));
        self.folders.retain(|kept, _| is_kept(kept));
    }

    /// Follows a rename; a landed file counts as placed.
    pub fn moved(&mut self, from: &str, to: &str, is_replacing: bool, is_folder: bool) {
        if !is_folder {
            self.forget(from);
            return self.add_file(to, is_replacing);
        }
        let remap = |path: String| paths::remap_prefix(&path, from, to).unwrap_or(path);
        let files = std::mem::take(&mut self.files).into_values().map(|file| File { path: remap(file.path), ..file });
        self.files = files.map(|file| (folded(&file.path), file)).collect();
        let folders = std::mem::take(&mut self.folders).into_values().map(remap);
        self.folders = folders.map(|folder| (folded(&folder), folder)).collect();
    }

    /// Takes over from `older` what is still on the card.
    fn take_over(&mut self, older: Placed, is_there: &dyn Fn(&str) -> bool) {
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
        // Files it could not list may be there still.
        self.unlisted = self.unlisted.max(older.unlisted.saturating_sub(self.files.len()));
    }

    /// Drops what `other` placed too.
    fn give_up(&mut self, other: &Placed) {
        self.files.retain(|_, file| !other.holds(&file.path));
        self.titles.retain(|title| !other.titles.contains(title));
    }
}

/// One script's last run that ended well.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    pub origin: Origin,
    /// The app's name in its store.
    pub app: String,
    pub script: String,
    /// The version and day the table gave then.
    pub version: String,
    pub released: String,
    /// Seconds since 1970.
    pub when: u64,
    pub placed: Placed,
}

pub(super) fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

impl Installed {
    /// Whether it is of `origin`'s app `app`.
    pub fn is_of(&self, origin: &Origin, app: &str) -> bool {
        self.origin == *origin && self.app == app
    }

    /// Its lines, the run's own first.
    fn text(&self) -> String {
        let cells =
            [&self.origin.cell(), &self.app, &self.script, &self.version, &self.released].map(|cell| escaped(cell));
        let mut lines = vec![format!("{RUN}\t{}\t{}\n", cells.join("\t"), self.when)];
        let file =
            |file: &File| format!("{}\t{}\n", if file.is_replaced { REPLACED } else { NEW }, escaped(&file.path));
        lines.extend(self.placed.files().map(file));
        lines.extend(self.placed.folders().map(|folder| format!("{FOLDER}\t{}\n", escaped(folder))));
        lines.extend(self.placed.titles.iter().map(|title| format!("{TITLE}\t{title:016X}\n")));
        lines.extend((self.placed.unlisted > 0).then(|| format!("{UNLISTED}\t{}\n", self.placed.unlisted)));
        lines.concat()
    }

    fn parse(cells: &[String]) -> Option<Installed> {
        let [origin, app, script, version, released, when] = cells else { return None };
        let [app, script, version, released] = [app, script, version, released].map(Clone::clone);
        let (origin, when) = (Origin::parse(origin)?, when.parse().ok()?);
        Some(Installed { origin, app, script, version, released, when, placed: Placed::default() })
    }
}

/// The runs `text` holds, unreadable lines skipped.
fn parse(text: &str) -> Vec<Installed> {
    let mut runs: Vec<Installed> = Vec::new();
    // Lines after a damaged run belong to none.
    let mut is_whole = false;
    for line in text.lines() {
        let (kind, rest) = line.split_once('\t').unwrap_or((line, ""));
        let Some(cells) = rest.split('\t').map(unescape).collect::<Option<Vec<String>>>() else {
            is_whole &= kind != RUN;
            continue;
        };
        if kind == RUN {
            let run = Installed::parse(&cells);
            is_whole = run.is_some();
            runs.extend(run);
            continue;
        }
        let Some((placed, cell)) = runs.last_mut().filter(|_| is_whole).map(|run| &mut run.placed).zip(cells.first())
        else {
            continue;
        };
        match kind {
            NEW => placed.add_file(cell, false),
            REPLACED => placed.add_file(cell, true),
            FOLDER => placed.add_folder(cell),
            TITLE => u64::from_str_radix(cell, 16).iter().for_each(|title| placed.add_title(*title)),
            UNLISTED => placed.unlisted = cell.parse().unwrap_or(0),
            _ => {}
        }
    }
    runs
}

/// `runs` with `run` first, its files only there.
fn merged(runs: Vec<Installed>, mut run: Installed, is_there: &dyn Fn(&str) -> bool) -> Vec<Installed> {
    let (own, mut others): (Vec<Installed>, Vec<Installed>) =
        runs.into_iter().partition(|old| old.is_of(&run.origin, &run.app));
    // The app's own earlier file was no foreign one.
    for file in run.placed.files.values_mut() {
        file.is_replaced &= !own.iter().any(|old| old.placed.is_new(&file.path));
    }
    let mut kept = Vec::new();
    for mut old in own {
        if old.script != run.script {
            old.placed.give_up(&run.placed);
        }
        if old.script == run.script || old.placed.is_empty() {
            run.placed.take_over(old.placed, is_there);
        } else {
            kept.push(old);
        }
    }
    // What another store noted is not this one's to change.
    for other in others.iter_mut().filter(|other| other.origin == run.origin) {
        other.placed.give_up(&run.placed);
    }
    others.retain(|other| other.origin != run.origin || !other.placed.is_empty());
    kept.insert(0, run);
    kept.append(&mut others);
    kept
}

/// The file `runs` make, unless it would be too large.
fn text(runs: &[Installed]) -> Option<String> {
    Some(runs.iter().map(Installed::text).collect::<String>()).filter(|text| text.len() <= MOST_NOTE_BYTES)
}

/// Writes `runs`; too many leave the file alone.
fn write(fs: &dyn Fs, runs: &[Installed]) -> io::Result<()> {
    let text = text(runs).ok_or_else(|| Failure::TooLarge.io(io::ErrorKind::FileTooLarge))?;
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, STORE_FILE, text.as_bytes())
}

/// The runs' file, changed by one thread at once.
#[derive(Default)]
pub struct Notes(Mutex<()>);

impl Notes {
    fn load(fs: &dyn Fs, state: &State) -> io::Result<Vec<Installed>> {
        let Some(found) = metadata(fs, STORE_FILE)? else { return Ok(Vec::new()) };
        // Nothing this app wrote is that large.
        if found.size > MOST_NOTE_BYTES as u64 {
            state.log(Note::list_failed(STORE_FILE, Failure::TooLarge));
            if metadata(fs, BAD_FILE)?.is_some() {
                card::remove(fs, BAD_FILE)?;
            }
            fs.rename(STORE_FILE, BAD_FILE)?;
            state.log(Note::renamed(BAD_FILE));
            return Ok(Vec::new());
        }
        let bytes = card::read_capped(fs, STORE_FILE, MOST_NOTE_BYTES as u64)?;
        Ok(parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Every run noted, each app's newest first; reads the card.
    pub fn read(&self, fs: &dyn Fs, state: &State) -> io::Result<Vec<Installed>> {
        let _held = self.0.locked();
        Self::load(fs, state)
    }

    /// Notes a run that ended well, beside every other.
    pub fn add(&self, fs: &dyn Fs, state: &State, run: Installed) -> io::Result<()> {
        let _held = self.0.locked();
        let mut runs = merged(Self::load(fs, state)?, run, &|path| fs.stat(path).is_ok());
        if text(&runs).is_none() {
            runs[0].placed.unlist();
        }
        write(fs, &runs)
    }

    /// Drops from an app's runs what is gone.
    pub fn prune(&self, fs: &dyn Fs, state: &State, origin: &Origin, app: &str) -> io::Result<()> {
        self.change(fs, state, origin, app, |_, _| {})
    }

    /// Like `prune`, after a removal: what others hold is theirs.
    pub fn removed(&self, fs: &dyn Fs, state: &State, origin: &Origin, app: &str) -> io::Result<()> {
        self.change(fs, state, origin, app, |placed, others| others.iter().for_each(|other| placed.give_up(other)))
    }

    fn change(
        &self,
        fs: &dyn Fs,
        state: &State,
        origin: &Origin,
        app: &str,
        change: impl Fn(&mut Placed, &[Placed]),
    ) -> io::Result<()> {
        let _held = self.0.locked();
        let before = Self::load(fs, state)?;
        let others: Vec<Placed> =
            before.iter().filter(|run| !run.is_of(origin, app)).map(|run| run.placed.clone()).collect();
        let mut runs = before.clone();
        for run in runs.iter_mut().filter(|run| run.is_of(origin, app)) {
            run.placed.files.retain(|_, file| fs.stat(&file.path).is_ok());
            run.placed.folders.retain(|_, folder| fs.stat(folder).is_ok());
            change(&mut run.placed, &others);
        }
        runs.retain(|run| !run.is_of(origin, app) || !run.placed.is_empty());
        if runs == before { Ok(()) } else { write(fs, &runs) }
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
