//! What each script placed, for updates and removals.

mod offered;
mod owned;
mod placed;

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
pub use offered::Offered;
pub use owned::{Holder, Owned, every_file};
pub(super) use placed::seen;
pub use placed::{File, Moved, Placed};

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
    // The same for plain letters, and much faster.
    if path.is_ascii() { path.to_ascii_lowercase() } else { paths::folded(path).collect() }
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
        let title = |kind: &'static str| move |title: &u64| format!("{kind}\t{title:016X}\n");
        lines.extend(self.placed.titles.iter().map(title(TITLE)));
        let moved = |moved: &Moved| format!("{MOVED}\t{}\t{}\n", escaped(&moved.from), escaped(&moved.to));
        lines.extend(self.placed.moves.iter().map(moved));
        lines.extend(self.placed.arriving_titles.iter().map(title(ARRIVING_TITLE)));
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
    for line in text.lines() {
        let (kind, rest) = line.split_once('\t').unwrap_or((line, ""));
        let Some(cells) = rest.split('\t').map(unescape).collect::<Option<Vec<String>>>() else {
            is_whole &= !matches!(kind, RUN | UNFINISHED | GONE);
            continue;
        };
        if matches!(kind, RUN | UNFINISHED | GONE) {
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
                let file = File::parse(kind == REPLACED, &cells);
                placed.files.extend(file.map(|file| (folded(&file.path), file)));
            }
            FOLDER => placed.add_folder(cell),
            TITLE => u64::from_str_radix(cell, 16).iter().for_each(|title| placed.add_title(*title)),
            UNLISTED => placed.unlisted = cell.parse().unwrap_or(0),
            ARRIVING_TITLE => placed.arriving_titles.extend(u64::from_str_radix(cell, 16)),
            MOVED => {
                placed.moves.extend(cells.get(1).map(|to| Moved { from: cell.clone(), to: to.clone() }));
            }
            _ => {}
        }
    }
    runs
}

/// Marks runs that undo brought back; whether any did.
#[optimize(size)]
fn take_back(fs: &dyn Fs, runs: &mut [Installed]) -> bool {
    // What stayed for another app tells nothing.
    let has_left = |path: &str| !runs.iter().any(|run| !run.is_gone && run.placed.lists(path));
    // Undo brings all of a removal, so one file tells.
    let told = |placed: &Placed| placed.files().find(|file| has_left(&file.path)).map(|file| file.path.clone());
    let is_back = |run: &Installed| run.is_gone && told(&run.placed).is_some_and(|path| run.placed.stands(fs, &path));
    let back: Vec<bool> = runs.iter().map(is_back).collect();
    runs.iter_mut().zip(&back).for_each(|(run, is_back)| run.is_gone &= !is_back);
    back.contains(&true)
}

/// `runs` with `run` first, its files only there.
#[optimize(size)]
fn merged(runs: Vec<Installed>, mut run: Installed, fs: &dyn Fs) -> Vec<Installed> {
    let (own, mut others): (Vec<Installed>, Vec<Installed>) =
        runs.into_iter().partition(|old| old.is_of(&run.origin, &run.app));
    // The app's own earlier file was no foreign one.
    for file in run.placed.files.values_mut() {
        file.is_replaced &= !own.iter().any(|old| old.placed.is_new(&file.path));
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
        runs.iter_mut().for_each(|run| run.placed.titles.retain(|title| !ended.contains(title)));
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
    fn new(runs: Vec<Installed>) -> Noted {
        let there = runs.into_iter().filter(|run| !run.is_gone);
        let (unfinished, installed) = there.partition(|run| run.is_unfinished);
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

    /// Whether the title now is another store's than `origin`.
    pub fn is_title_of_another(&self, origin: &Origin, title: u64) -> bool {
        self.all().any(|run| run.origin != *origin && run.placed.titles.contains(&title))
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
        runs.retain(|old| !old.is_gone || !old.is_of(&run.origin, &run.app));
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
    for run in runs.iter_mut().filter(|run| run.is_of(origin, app)) {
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
