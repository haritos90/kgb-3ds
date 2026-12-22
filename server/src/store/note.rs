//! What each script placed, for updates and removals.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use super::details::unescape;
use crate::card::{self, dirs, metadata};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::Fs;
use crate::storage::STORE_FILE;

/// The most the file holds; the oldest runs leave.
const MOST_NOTE_BYTES: usize = 1024 * 1024;
/// Line kinds, by their first cell.
const RUN: &str = "run";
const NEW: &str = "+";
const REPLACED: &str = "*";
const FOLDER: &str = "/";
const TITLE: &str = "=";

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

    /// Whether it holds no file and no title.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.titles.is_empty()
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
    }

    /// Drops what `newer` placed again.
    fn give_up(&mut self, newer: &Placed) {
        self.files.retain(|key, _| !newer.files.contains_key(key));
        self.titles.retain(|title| !newer.titles.contains(title));
    }
}

/// One script's last run that ended well.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// The app's name in its table.
    pub app: String,
    pub script: String,
    /// The version and day the table gave then.
    pub version: String,
    pub released: String,
    /// Seconds since 1970.
    pub when: u64,
    pub placed: Placed,
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

impl Installed {
    /// Its lines, the run's own first.
    fn text(&self) -> String {
        let cells = [&self.app, &self.script, &self.version, &self.released].map(|cell| escaped(cell));
        let mut lines = vec![format!("{RUN}\t{}\t{}\n", cells.join("\t"), self.when)];
        let file =
            |file: &File| format!("{}\t{}\n", if file.is_replaced { REPLACED } else { NEW }, escaped(&file.path));
        lines.extend(self.placed.files().map(file));
        lines.extend(self.placed.folders().map(|folder| format!("{FOLDER}\t{}\n", escaped(folder))));
        lines.extend(self.placed.titles.iter().map(|title| format!("{TITLE}\t{title:016X}\n")));
        lines.concat()
    }

    fn parse(cells: &[String]) -> Option<Installed> {
        let [app, script, version, released, when] = cells else { return None };
        let [app, script, version, released] = [app, script, version, released].map(Clone::clone);
        Some(Installed { app, script, version, released, when: when.parse().ok()?, placed: Placed::default() })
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
            _ => {}
        }
    }
    runs
}

/// `runs` with `run` first, its files taken from others.
fn merged(runs: Vec<Installed>, mut run: Installed, is_there: &dyn Fn(&str) -> bool) -> Vec<Installed> {
    let (own, mut others): (Vec<Installed>, Vec<Installed>) = runs.into_iter().partition(|old| old.app == run.app);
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
    kept.insert(0, run);
    kept.append(&mut others);
    kept
}

/// Writes `runs`, the oldest left out past the bound.
fn write(fs: &dyn Fs, runs: &[Installed]) -> io::Result<()> {
    let mut text = String::new();
    for run in runs {
        let lines = run.text();
        if text.len() + lines.len() > MOST_NOTE_BYTES {
            break;
        }
        text.push_str(&lines);
    }
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, STORE_FILE, text.as_bytes())
}

/// The runs' file, changed by one thread at once.
#[derive(Default)]
pub struct Notes(Mutex<()>);

impl Notes {
    fn load(fs: &dyn Fs) -> io::Result<Vec<Installed>> {
        if metadata(fs, STORE_FILE)?.is_none() {
            return Ok(Vec::new());
        }
        let bytes = card::read_capped(fs, STORE_FILE, MOST_NOTE_BYTES as u64)?;
        Ok(parse(&String::from_utf8_lossy(&bytes)))
    }

    /// Every run noted, each app's newest first; reads the card.
    pub fn read(&self, fs: &dyn Fs) -> io::Result<Vec<Installed>> {
        let _held = self.0.locked();
        Self::load(fs)
    }

    /// Notes a run that ended well.
    pub fn add(&self, fs: &dyn Fs, run: Installed) -> io::Result<()> {
        let _held = self.0.locked();
        let runs = Self::load(fs)?;
        write(fs, &merged(runs, run, &|path| fs.stat(path).is_ok()))
    }

    /// Drops from `app`'s runs the files and folders now gone.
    pub fn prune(&self, fs: &dyn Fs, app: &str) -> io::Result<()> {
        let _held = self.0.locked();
        let before = Self::load(fs)?;
        let mut runs = before.clone();
        for run in runs.iter_mut().filter(|run| run.app == app) {
            run.placed.files.retain(|_, file| fs.stat(&file.path).is_ok());
            run.placed.folders.retain(|_, folder| fs.stat(folder).is_ok());
        }
        runs.retain(|run| run.app != app || !run.placed.is_empty());
        if runs == before { Ok(()) } else { write(fs, &runs) }
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
