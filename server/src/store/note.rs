//! What each script placed, for updates and removals.

mod complete;
mod file;
mod gone;
mod offered;
mod owned;
mod placed;
mod sorted;
mod stamp;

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
pub use file::{File, Stands};
use gone::take_back;
pub use offered::Offered;
pub use owned::{Holder, Owned, every_file};
pub use placed::{Moved, Placed};
use sorted::PathMap;
pub(super) use stamp::is_after;
pub use stamp::{Came, Mark, Stamp, Whose};

/// The most the file holds.
const MOST_NOTE_BYTES: usize = 1024 * 1024;
/// The most one app of an added store lists.
const MOST_ADDED_BYTES: usize = MOST_NOTE_BYTES / 16;
/// The bytes of a folder's line beside its path.
const ENTRY_BYTES: usize = 3;
/// The most bytes that a count of files takes.
const COUNT_BYTES: usize = 23;
/// Where a file too large to read goes.
const BAD_FILE: &str = app_path!("/store-v1.bad");
/// Line kinds, by their first cell.
const RUN: &str = "run";
const UNFINISHED: &str = "part";
/// A run whose files a removal took.
const GONE: &str = "gone";
const NEW: &str = "+";
const REPLACED: &str = "*";
const FOLDER: &str = "/";
const TITLE: &str = "=";
const UNLISTED: &str = "#";
const MOVED: &str = ">";
const ARRIVING_TITLE: &str = "~";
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
    paths::fold(path)
}

/// One script's last run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Installed {
    /// It failed, was cancelled, or still runs.
    pub is_unfinished: bool,
    /// A removal took its files; undo may return them.
    pub(super) is_gone: bool,
    pub origin: Origin,
    /// The app's name in its store.
    pub app: String,
    pub script: String,
    /// The version and day given then; unfinished, not installed.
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
    /// Whether nothing is left that a removal could tell.
    fn is_void(&self) -> bool {
        let Placed { folders, moves, arriving_titles, .. } = &self.placed;
        let is_bare = folders.is_empty() && moves.is_empty() && arriving_titles.is_empty();
        self.placed.is_empty() && (is_bare || !self.is_unfinished)
    }

    /// Whether both are notes of one run.
    fn is_same_run(&self, other: &Installed) -> bool {
        self.is_of(&other.origin, &other.app) && self.script == other.script && self.when == other.when
    }

    /// Whether it is of `origin`'s app `app`.
    pub fn is_of(&self, origin: &Origin, app: &str) -> bool {
        self.origin == *origin && self.app == app
    }

    /// How it knows its title `id`, if it has that.
    pub fn mark(&self, id: u64) -> Option<Mark> {
        let (_, stamp) = self.placed.titles.iter().find(|(title, _)| *title == id)?;
        Some(Mark { when: self.when, stamp: *stamp })
    }

    /// Its lines, the run's own first.
    #[optimize(size)]
    fn text(&self) -> String {
        let cells =
            [&self.origin.cell(), &self.app, &self.script, &self.version, &self.released].map(|cell| escaped(cell));
        let kind = match self {
            Installed { is_gone: true, .. } => GONE,
            Installed { is_unfinished: true, .. } => UNFINISHED,
            _ => RUN,
        };
        let mut lines = vec![format!("{kind}\t{}\t{}\n", cells.join("\t"), self.when)];
        lines.extend(self.placed.files().map(File::line));
        lines.extend(self.placed.folders().map(|folder| format!("{FOLDER}\t{}\n", escaped(folder))));
        let title = |kind: &str, title: u64, stamp: Stamp| {
            let stamp = stamp.cell().map_or_default(|cell| format!("\t{cell}"));
            format!("{kind}\t{title:016X}{stamp}\n")
        };
        lines.extend(self.placed.titles.iter().map(|(id, stamp)| title(TITLE, *id, *stamp)));
        let moved = |moved: &Moved| format!("{MOVED}\t{}\t{}\n", escaped(&moved.from), escaped(&moved.to));
        lines.extend(self.placed.moves.iter().map(moved));
        lines.extend(self.placed.arriving_titles.iter().map(|id| title(ARRIVING_TITLE, *id, Stamp::default())));
        lines.extend((self.placed.unlisted > 0).then(|| format!("{UNLISTED}\t{}\n", self.placed.unlisted)));
        lines.concat()
    }

    #[optimize(size)]
    fn parse(kind: &str, cells: &[String]) -> Option<Installed> {
        let [origin, app, script, version, released, when] = cells else { return None };
        let [app, script, version, released] = [app, script, version, released].map(Clone::clone);
        let (origin, when) = (Origin::parse(origin)?, when.parse().ok()?);
        let (is_unfinished, is_gone) = (kind == UNFINISHED, kind == GONE);
        Some(Installed {
            is_unfinished,
            is_gone,
            origin,
            app,
            script,
            version,
            released,
            when,
            placed: Placed::default(),
        })
    }
}

/// The runs `text` holds, unreadable lines skipped.
#[optimize(size)]
fn parse(text: &str) -> Vec<Installed> {
    let mut runs: Vec<Installed> = Vec::new();
    // Lines after a damaged run belong to none.
    let mut is_whole = false;
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    let flush = |runs: &mut [Installed], files: &mut Vec<(String, File)>, folders: &mut Vec<(String, String)>| {
        if let Some(run) = runs.last_mut() {
            run.placed.files.merge(PathMap::from_entries(std::mem::take(files), true), true);
            run.placed.folders.merge(PathMap::from_entries(std::mem::take(folders), false), false);
        }
    };
    for line in text.lines() {
        let (kind, rest) = line.split_once('\t').unwrap_or((line, ""));
        let Some(cells) = rest.split('\t').map(unescape).collect::<Option<Vec<String>>>() else {
            is_whole &= !matches!(kind, RUN | UNFINISHED | GONE);
            continue;
        };
        if matches!(kind, RUN | UNFINISHED | GONE) {
            flush(&mut runs, &mut files, &mut folders);
            let run = Installed::parse(kind, &cells);
            is_whole = run.is_some();
            runs.extend(run);
            continue;
        }
        let Some((placed, cell)) = runs.last_mut().filter(|_| is_whole).map(|run| &mut run.placed).zip(cells.first())
        else {
            continue;
        };
        match kind {
            NEW | REPLACED => {
                files.extend(File::parse(kind == REPLACED, &cells).map(|file| (folded(&file.path), file)));
            }
            FOLDER => folders.push((folded(cell), cell.clone())),
            TITLE => {
                let stamp = cells.get(1).map_or_default(|cell| Stamp::parse(cell));
                u64::from_str_radix(cell, 16).iter().for_each(|title| placed.join_title(*title, stamp));
            }
            UNLISTED => placed.unlisted = cell.parse().unwrap_or(0),
            ARRIVING_TITLE => placed.arriving_titles.extend(u64::from_str_radix(cell, 16)),
            MOVED => {
                placed.moves.extend(cells.get(1).map(|to| Moved { from: cell.clone(), to: to.clone() }));
            }
            _ => {}
        }
    }
    flush(&mut runs, &mut files, &mut folders);
    runs
}

/// `runs` with `run` first, its files only there.
#[optimize(size)]
fn merged(runs: Vec<Installed>, mut run: Installed, fs: &dyn Fs) -> Vec<Installed> {
    let (own, mut others): (Vec<Installed>, Vec<Installed>) =
        runs.into_iter().partition(|old| old.is_of(&run.origin, &run.app));
    let release = (run.version.clone(), run.released.clone());
    let is_alike = |old: &Installed| (&old.version, &old.released) == (&release.0, &release.1);
    // The app's own earlier file was no foreign one.
    for file in run.placed.files.values_mut() {
        file.is_replaced &= !own.iter().any(|old| old.placed.is_new(&file.path));
        // A run that did not end leaves this to them.
        let olds = own.iter().filter(|_| !run.is_unfinished && file.earlier.is_none());
        let mut lines = olds.filter_map(|old| Some((old, old.placed.file(&file.path)?)));
        if let Some((old, line)) = lines.find(|(_, line)| line.earlier.is_some()) {
            (file.earlier, file.is_reinstalled) = (line.earlier, line.is_reinstalled && is_alike(old));
        }
    }
    let mut kept = Vec::new();
    for mut old in own {
        // An unfinished run changes nothing of what is installed.
        if run.is_unfinished && !old.is_unfinished {
            old.placed.share(&run.placed, fs);
            kept.push(old);
            continue;
        }
        if old.script != run.script {
            old.placed.give_up(&run.placed, fs);
        }
        if old.script == run.script || old.is_void() {
            // What an earlier release installed proves nothing of this one.
            if !is_alike(&old) {
                old.placed.titles.iter_mut().for_each(|(_, stamp)| stamp.stay());
                old.placed.files.values_mut().for_each(|file| file.is_reinstalled = false);
            }
            run.placed.take_over(old.placed, fs);
        } else {
            kept.push(old);
        }
    }
    for other in &mut others {
        if other.origin == run.origin {
            // Apps of one store both keep a file they place.
            other.placed.share(&run.placed, fs);
            other.placed.give_up_titles(&run.placed, fs);
        } else {
            // What stands there now is this run's.
            other.placed.give_up(&run.placed, fs);
        }
    }
    others.retain(|other| {
        if other.is_void() {
            run.placed.take_folders(&other.placed);
        }
        !other.is_void()
    });
    if !run.is_void() {
        kept.insert(0, run);
    }
    kept.append(&mut others);
    kept
}

/// Ends claims to titles a cut-off run may have replaced.
#[optimize(size)]
fn settle(runs: &mut Vec<Installed>, under_way: Option<&Installed>) {
    let is_under_way = |run: &Installed| under_way.is_some_and(|now| run.is_same_run(now));
    let mut ended = Vec::new();
    for run in runs.iter_mut().filter(|run| !is_under_way(run)) {
        ended.append(&mut run.placed.arriving_titles);
    }
    if !ended.is_empty() {
        runs.iter_mut().for_each(|run| run.placed.titles.retain(|(title, _)| !ended.contains(title)));
        runs.retain(|run| is_under_way(run) || !run.is_void());
    }
}

/// Shortens added stores' runs until those meant take `most` bytes.
#[optimize(size)]
fn shorten(runs: &mut [Installed], most: usize, is_meant: impl Fn(&Installed) -> bool) {
    let meant = |(at, run): (usize, &Installed)| is_meant(run).then(|| (run.is_unfinished, run.text().len(), at));
    let mut sizes: Vec<(bool, usize, usize)> = runs.iter().enumerate().filter_map(meant).collect();
    let mut sum: usize = sizes.iter().map(|(_, size, _)| size).sum();
    // What is installed stays listed longest.
    sizes.sort_unstable_by(|one, other| other.cmp(one));
    // A folder tells more than a file.
    for (may_drop_folders, (.., at)) in
        [false, true].into_iter().flat_map(|may| sizes.iter().map(move |run| (may, run)))
    {
        let run = &mut runs[*at];
        if sum > most && !run.origin.is_signed() {
            let before = run.text().len();
            run.placed.shorten(sum - most + COUNT_BYTES, may_drop_folders);
            sum = sum - before + run.text().len();
        }
    }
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

/// Every run noted, each app's newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Noted {
    /// The last run of each script that ended well.
    pub installed: Vec<Installed>,
    /// Runs that did not, and the one under way.
    pub unfinished: Vec<Installed>,
}

impl Noted {
    #[optimize(size)]
    fn new(runs: Vec<Installed>) -> Noted {
        let (mut installed, mut unfinished) = (Vec::new(), Vec::new());
        for run in runs {
            if run.is_gone {
                continue;
            }
            if run.is_unfinished {
                unfinished.push(run);
            } else {
                installed.push(run);
            }
        }
        Noted { installed, unfinished }
    }

    /// The notes as they stand; none when unreadable.
    pub fn seen(fs: &dyn Fs) -> Noted {
        let bytes = card::read_kept(fs, STORE_FILE, MOST_NOTE_BYTES as u64).unwrap_or_default();
        let mut runs = parse(&String::from_utf8_lossy(&bytes));
        take_back(fs, &mut runs);
        settle(&mut runs, None);
        Noted::new(runs)
    }

    pub fn all(&self) -> impl Iterator<Item = &Installed> + Clone {
        self.unfinished.iter().chain(&self.installed)
    }

    /// Whether the file at `path` is another store's than `origin`.
    pub fn is_file_of_another(&self, origin: &Origin, path: &str) -> bool {
        let is_own = || self.all().any(|run| run.origin == *origin && run.placed.lists(path));
        let mut others = self.all().filter(|run| run.origin != *origin);
        // A folder with files only counted may hold others too.
        others.clone().any(|run| run.placed.lists(path)) || (others.any(|run| run.placed.holds(path)) && !is_own())
    }
}

/// The runs' file, changed by one thread at once.
#[derive(Default)]
pub struct Notes {
    /// Whether this start looked at what a cut left.
    is_checked: Mutex<bool>,
}

impl Notes {
    #[optimize(size)]
    fn load(fs: &dyn Fs, state: &State) -> io::Result<Vec<Installed>> {
        let Some(size) = card::put_back(fs, STORE_FILE)?.map(|found| found.size) else { return Ok(Vec::new()) };
        // Nothing this app wrote is that large.
        if size > MOST_NOTE_BYTES as u64 {
            state.log(Note::list_failed(STORE_FILE, Failure::TooLarge));
            if metadata(fs, BAD_FILE)?.is_some() {
                card::remove(fs, BAD_FILE)?;
            }
            fs.rename(STORE_FILE, BAD_FILE)?;
            state.log(Note::renamed(BAD_FILE));
            return Ok(Vec::new());
        }
        let bytes = card::read_capped(fs, STORE_FILE, MOST_NOTE_BYTES as u64)?;
        let mut runs = parse(&String::from_utf8_lossy(&bytes));
        // Later changes to that one file must not hide them.
        if take_back(fs, &mut runs) {
            state.log_err(write(fs, &runs), |cause| Note::create_failed(STORE_FILE, cause));
        }
        Ok(runs)
    }

    /// Every run noted; reads the card.
    #[optimize(size)]
    pub fn read(&self, fs: &dyn Fs, state: &State) -> io::Result<Noted> {
        let mut is_checked = self.is_checked.locked();
        let before = Self::load(fs, state)?;
        let mut runs = before.clone();
        settle(&mut runs, None);
        // No run is under way before the first reading.
        if !std::mem::replace(&mut *is_checked, true) {
            runs.iter_mut().filter(|run| run.is_unfinished).for_each(|run| run.placed.prune(fs));
            runs.retain(|run| !run.is_unfinished || !run.is_void());
            state.log_err(save(fs, &before, &runs), |cause| Note::create_failed(STORE_FILE, cause));
        }
        Ok(Noted::new(runs))
    }

    /// Notes what a run placed, beside every other run.
    #[optimize(size)]
    pub fn add(&self, fs: &dyn Fs, state: &State, mut run: Installed) -> io::Result<()> {
        let _held = self.is_checked.locked();
        let before = Self::load(fs, state)?;
        let mut runs = before.clone();
        settle(&mut runs, Some(&run));
        // Installed anew, its removal is past.
        runs.retain(|old| !old.is_gone || run.placed.is_empty() || !old.is_of(&run.origin, &run.app));
        let own = runs.iter().filter(|old| old.is_of(&run.origin, &run.app));
        own.for_each(|old| run.placed.follow(&old.placed));
        // A moved file is no app's, whatever store noted it.
        runs.iter_mut().for_each(|old| old.placed.leave(&run.placed, fs));
        if !run.is_unfinished && run.placed.is_empty() {
            let runs = changed(runs, &run.origin, &run.app, fs, |old, _| {
                if old.script == run.script && old.is_unfinished && old.placed.is_empty() {
                    old.placed = Placed::default();
                }
            });
            return save(fs, &before, &runs);
        }
        let (origin, app) = (run.origin.clone(), run.app.clone());
        let mut runs = merged(runs, run, fs);
        shorten(&mut runs, MOST_ADDED_BYTES, |run| !origin.is_signed() && run.is_of(&origin, &app));
        if text(&runs).is_none() {
            runs.retain(|run| !run.is_gone);
            // The signed apps' files come last.
            shorten(&mut runs, MOST_NOTE_BYTES, |_| true);
            if text(&runs).is_none() {
                runs[0].placed.unlist();
            }
        }
        save(fs, &before, &runs)
    }
}

/// Prunes the runs of an app, then `change`s them.
#[optimize(size)]
fn changed(
    mut runs: Vec<Installed>,
    origin: &Origin,
    app: &str,
    fs: &dyn Fs,
    change: impl Fn(&mut Installed, &[Placed]),
) -> Vec<Installed> {
    let others: Vec<Placed> = runs.iter().filter(|run| !run.is_of(origin, app)).map(|run| run.placed.clone()).collect();
    for run in runs.iter_mut().filter(|run| run.is_of(origin, app) && !run.is_gone) {
        run.placed.prune(fs);
        change(run, &others);
    }
    runs.retain(|run| !run.is_of(origin, app) || !run.is_void());
    runs
}

/// Writes `runs` unless they are what stands there.
fn save(fs: &dyn Fs, before: &[Installed], runs: &[Installed]) -> io::Result<()> {
    if runs == before { Ok(()) } else { write(fs, runs) }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
