//! DS, GBA and older systems' game files.

mod eraser;
mod header;
pub(crate) mod ini;
pub mod places;

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::Arc;
use std::time::Duration;

use self::eraser::Eraser;
pub use self::header::RomKind;
pub(crate) use self::header::{DSI_ONLY, UNIT_CODE_AT};
use self::places::{Places, Saves};
use crate::banner;
use crate::card::{self, listed};
use crate::failure::{Failure, Fault};
use crate::file_type::{self, Destination};
use crate::homebrew::games::Holds;
use crate::paths;
use crate::period::REFRESH_LIMIT;
use crate::platform::{Entry, Fs};
use crate::retroarch::system::{self, System};
use crate::state::Note;
use crate::state::{Job, JobEnd, Kind, Reach, State, Subject, Transfer};
use crate::storage;
use crate::undo::{Item, Kind as UndoKind, would_keep};

/// Games kept from all folders.
const GAMES_MAX: usize = 300;
/// Subfolder levels read below a launcher's folder.
const DEPTH_MAX: usize = 3;
/// Folders read for one launcher's folder, its own included.
const FOLDERS_MAX: usize = 32;
/// Text files named as games remembered at most.
const TEXTS_MAX: usize = 100;
const SAVE_EXTENSION: &str = "sav";
/// A DS banner's icon in rows and on cards.
const SMALL_SIDE: usize = 24;
const LARGE_SIDE: usize = 48;

impl RomKind {
    /// The games a launcher's folder holds.
    pub(crate) fn of(holds: Holds) -> RomKind {
        match holds {
            Holds::DsGames | Holds::DsiWare => RomKind::Ds,
            Holds::GbaGames => RomKind::Gba,
        }
    }

    /// Whether `name` names a game of this kind.
    pub(crate) fn holds(self, name: &str) -> bool {
        let destination = file_type::destination(name);
        match self {
            RomKind::Ds => matches!(destination, Some(Destination::DsSoftware | Destination::DsiWare)),
            RomKind::Gba => destination == Some(Destination::GbaGame),
            RomKind::Retro(system) => system.holds(name),
        }
    }

    /// Whether its files have a header worth reading.
    fn has_header(self) -> bool {
        !matches!(self, RomKind::Retro(_))
    }
}

/// A launcher's games, or the cores' games.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Ds,
    Gba,
    Retro,
}

impl Shelf {
    pub fn of(kind: RomKind) -> Shelf {
        match kind {
            RomKind::Ds => Shelf::Ds,
            RomKind::Gba => Shelf::Gba,
            RomKind::Retro(_) => Shelf::Retro,
        }
    }
}

/// One scan's games, and the shelves its limit cut.
#[derive(Clone, Debug, Default)]
pub struct Scanned {
    pub roms: Vec<Arc<Rom>>,
    /// Each shelf that lost games to the limit, in order.
    pub cut: Vec<Shelf>,
    texts: Texts,
}

/// Files read as text, by path: size and time.
#[derive(Clone, Debug, Default)]
struct Texts(HashMap<String, (u64, Option<u64>)>);

impl Texts {
    /// Remembers `path`, unless the memory is full.
    fn keep(&mut self, path: String, stamp: (u64, Option<u64>)) {
        if self.0.len() < TEXTS_MAX {
            self.0.insert(path, stamp);
        }
    }
}

/// What a walk keeps: one kind, or older systems' games.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Look {
    Kind(RomKind),
    Retro,
}

impl Look {
    fn shelf(self) -> Shelf {
        match self {
            Look::Kind(kind) => Shelf::of(kind),
            Look::Retro => Shelf::Retro,
        }
    }

    /// The kind of game `path` is, when looked for.
    fn kind(self, path: &str) -> Option<RomKind> {
        match self {
            Look::Kind(kind) => kind.holds(paths::name(path)).then_some(kind),
            Look::Retro => System::of(path).map(RomKind::Retro),
        }
    }
}

/// A save file and its size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveFile {
    pub path: String,
    pub size: u64,
}

/// A game file of a system KGB lists.
#[derive(Clone, Debug, Default)]
pub struct Rom {
    pub kind: RomKind,
    pub path: String,
    pub size: u64,
    /// Seconds since 1970, when the card tells.
    pub written: Option<u64>,
    /// The header's title and game code.
    pub title: String,
    pub code: String,
    pub is_dsi_only: bool,
    /// A DS file not built with Nintendo's SDK.
    pub is_homebrew: bool,
    /// A DS banner's names; none for GBA.
    pub names: Option<banner::Names>,
    /// A DS banner's 24 pixel icon.
    pub small: Option<Arc<[u16]>>,
    pub save: Option<SaveFile>,
}

impl Rom {
    pub fn file_name(&self) -> &str {
        paths::name(&self.path)
    }

    /// DS: banner name, header title, file name. Others: file stem.
    pub fn name(&self) -> &str {
        let file = self.file_name();
        if self.kind != RomKind::Ds {
            return Some(paths::stem(file)).filter(|stem| !stem.is_empty()).unwrap_or(file);
        }
        let banner = self.names.as_ref().map(|names| names.name.as_str()).filter(|name| !name.is_empty());
        let title = Some(self.title.as_str()).filter(|title| !title.is_empty());
        banner.or(title).unwrap_or(file)
    }

    /// The banner's publisher; empty without one.
    pub fn publisher(&self) -> &str {
        self.names.as_ref().map_or("", |names| names.publisher.as_str())
    }
}

/// Save files by folder and lower-case stem; folders listed once.
#[derive(Default)]
struct SaveIndex(HashMap<String, HashMap<String, SaveFile>>);

impl SaveIndex {
    /// Notes `folder`'s saves from `entries`, a listing already made.
    fn note(&mut self, folder: &str, entries: &[Entry]) {
        let is_save = |entry: &&Entry| !entry.is_folder && paths::has_extension(&entry.name, &[SAVE_EXTENSION]);
        let found = entries.iter().filter(is_save).map(|entry| {
            let stem = paths::stem(&entry.name).to_lowercase();
            (stem, SaveFile { path: paths::join(folder, &entry.name), size: entry.size })
        });
        self.0.entry(folder.to_string()).or_insert_with(|| found.collect());
    }

    /// `stem`'s save in the first of `folders` holding one.
    fn find(&mut self, fs: &dyn Fs, folders: &[String], stem: &str) -> Option<SaveFile> {
        folders.iter().find_map(|folder| {
            if !self.0.contains_key(folder) {
                self.note(folder, &listed(fs, folder));
            }
            self.0.get(folder)?.get(stem).cloned()
        })
    }
}

/// `dir`'s subfolders worth reading, past any folder of saves.
fn subfolders<'a>(saves: Option<&'a Saves>, dir: &'a str, entries: &'a [Entry]) -> impl Iterator<Item = String> + 'a {
    let is_saves = move |name: &str| saves.is_some_and(|saves| saves.is_saves_folder(name));
    let is_wanted = move |entry: &&Entry| entry.is_folder && !entry.name.starts_with('.') && !is_saves(&entry.name);
    entries.iter().filter(is_wanted).map(move |entry| paths::join(dir, &entry.name))
}

/// Header and banner of a game file not read before.
fn read(fs: &dyn Fs, kind: RomKind, path: String, entry: &Entry, language: usize) -> Rom {
    let mut rom = Rom { kind, size: entry.size, written: entry.mtime, ..Rom::default() };
    if let Some(mut file) = kind.has_header().then(|| fs.open(&path).ok()).flatten() {
        let found = header::read(file.as_mut(), kind).unwrap_or_default();
        let banner = found.banner_at.and_then(|at| header::banner(file.as_mut(), at).ok());
        rom.names = banner.as_deref().and_then(|bytes| banner::names(bytes, language));
        rom.small = banner.as_deref().and_then(|bytes| banner::icon(bytes, SMALL_SIDE)).map(Arc::from);
        (rom.title, rom.code, rom.is_dsi_only, rom.is_homebrew) =
            (found.title, found.code, found.is_dsi_only, found.is_homebrew);
    }
    Rom { path, ..rom }
}

/// One scan's progress across the launchers' folders.
struct Scan<'a> {
    fs: &'a dyn Fs,
    known: HashMap<&'a str, &'a Arc<Rom>>,
    language: usize,
    job: &'a Transfer,
    /// Folders read, with the games looked for.
    seen: HashSet<(String, Look)>,
    saves: SaveIndex,
    found: Vec<Arc<Rom>>,
    cut: Vec<Shelf>,
    /// The last scan's texts, and this one's.
    known_texts: &'a Texts,
    texts: Texts,
}

impl<'a> Scan<'a> {
    /// Cancelled, or a game met past the limit.
    fn is_over(&self) -> bool {
        self.job.is_cancelled() || !self.cut.is_empty()
    }

    /// Notes that `look`'s shelf lost a game to the limit.
    fn leave_out(&mut self, look: Look) {
        if !self.cut.contains(&look.shelf()) {
            self.cut.push(look.shelf());
        }
    }

    /// `root` and its subfolders, bounded in depth and count.
    #[optimize(size)]
    fn walk(&mut self, root: &str, look: Look, saves: Option<&Saves>, roots: &HashSet<&str>) {
        if !self.cut.is_empty() {
            return self.leave_out(look);
        }
        let mut queue = VecDeque::from([(root.to_string(), 0)]);
        let mut read = 0;
        while let Some((dir, depth)) = queue.pop_front() {
            if read >= FOLDERS_MAX || self.is_over() {
                break;
            }
            if !self.seen.insert((dir.clone(), look)) {
                continue;
            }
            read += 1;
            let entries = listed(self.fs, &dir);
            if depth < DEPTH_MAX {
                let deeper = subfolders(saves, &dir, &entries).filter(|sub| !roots.contains(sub.as_str()));
                queue.extend(deeper.map(|sub| (sub, depth + 1)));
            }
            self.folder(look, saves, &dir, &entries);
        }
    }

    /// The reading kept of `path`, when `entry` shows it unchanged.
    fn unchanged(&self, path: &str, entry: &Entry) -> Option<&'a Arc<Rom>> {
        self.known.get(path).copied().filter(|old| old.size == entry.size && old.written == entry.mtime)
    }

    /// The kind of game `entry` in `dir` is, if one.
    fn game(&mut self, look: Look, dir: &str, entry: &Entry) -> Option<RomKind> {
        let path = paths::join(dir, &entry.name);
        let kind = look.kind(&path)?;
        // Unchanged since listed, it was read then.
        if !matches!(kind, RomKind::Retro(_)) || self.unchanged(&path, entry).is_some() {
            return Some(kind);
        }
        let stamp = (entry.size, entry.mtime);
        let is_text = self.known_texts.0.get(&path) == Some(&stamp) || system::is_text(self.fs, &path)?;
        if is_text {
            self.texts.keep(path, stamp);
        }
        (!is_text).then_some(kind)
    }

    /// The games of one folder, with their saves.
    fn folder(&mut self, look: Look, saves: Option<&Saves>, dir: &str, entries: &[Entry]) {
        let mut files = entries.iter().filter(|entry| !entry.is_folder && !entry.is_concealed());
        if self.found.len() >= GAMES_MAX {
            // Full: one more game here makes it a cut.
            if files.any(|entry| self.game(look, dir, entry).is_some()) {
                self.leave_out(look);
            }
            return;
        }
        let games: Vec<(&Entry, RomKind)> =
            files.filter_map(|entry| Some((entry, self.game(look, dir, entry)?))).collect();
        if games.is_empty() {
            return;
        }
        self.job.add_total(games.len() as u64);
        let save_folders = saves.map_or_else(Vec::new, |saves| saves.folders(dir));
        if saves.is_some() {
            self.saves.note(dir, entries);
        }
        for (entry, kind) in games {
            if self.found.len() >= GAMES_MAX {
                self.leave_out(look);
            }
            if self.is_over() {
                break;
            }
            self.job.add(1);
            let path = paths::join(dir, &entry.name);
            let same = self.unchanged(&path, entry);
            let save = self.saves.find(self.fs, &save_folders, &paths::stem(&entry.name).to_lowercase());
            let rom = match same {
                Some(old) if old.save == save => Arc::clone(old),
                Some(old) => Arc::new(Rom { save, ..Rom::clone(old) }),
                None => Arc::new(Rom { save, ..read(self.fs, kind, path, entry, self.language) }),
            };
            self.job.found_one();
            self.found.push(rom);
        }
    }
}

/// Launchers' games, then older systems'; unchanged `known` kept.
pub fn scan(fs: &dyn Fs, places: &Places, known: &Scanned, language: usize, job: &Transfer) -> Scanned {
    let (known_texts, texts) = (&known.texts, Texts::default());
    let known = known.roms.iter().map(|rom| (rom.path.as_str(), rom)).collect();
    let (seen, saves, found, cut) = (HashSet::new(), SaveIndex::default(), Vec::new(), Vec::new());
    let mut scan = Scan { fs, known, language, job, seen, saves, found, cut, known_texts, texts };
    let mut roots: HashSet<&str> = places.iter().map(|place| place.path.as_str()).collect();
    for place in places.iter() {
        scan.walk(&place.path, Look::Kind(RomKind::of(place.holds)), Some(&place.saves), &roots);
    }
    roots.extend(System::ALL.map(System::folder));
    for folder in System::ALL.map(System::folder) {
        scan.walk(folder, Look::Retro, None, &roots);
    }
    Scanned { roms: scan.found, cut: scan.cut, texts: scan.texts }
}

/// A DS game's 48 pixel icon, from its banner.
pub fn large_icon(fs: &dyn Fs, path: &str) -> Option<Arc<[u16]>> {
    let mut file = fs.open(path).ok()?;
    let at = header::read(file.as_mut(), RomKind::Ds).ok()?.banner_at?;
    let bytes = header::banner(file.as_mut(), at).ok()?;
    banner::icon(&bytes, LARGE_SIDE).map(Arc::from)
}

/// The game code in `path`'s header; empty when unreadable.
pub fn game_code(fs: &dyn Fs, path: &str) -> String {
    let kind = [RomKind::Gba, RomKind::Ds].into_iter().find(|kind| kind.holds(paths::name(path)));
    let header = kind.and_then(|kind| fs.open(path).and_then(|mut file| header::read(file.as_mut(), kind)).ok());
    header.map_or_else(String::new, |header| header.code)
}

/// A file an uninstall removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub path: String,
    pub size: u64,
}

/// One job `name` deletes `files`, then `folder` if empty.
pub fn remove(fs: &dyn Fs, state: &Arc<State>, name: &str, files: &[Removal], folder: Option<&str>) -> io::Result<()> {
    remove_waiting(fs, state, name, files, folder, REFRESH_LIMIT)
}

/// Like `remove`, for `folders`; only into undo when `is_kept_only`.
pub fn remove_all(
    fs: &dyn Fs,
    state: &Arc<State>,
    name: &str,
    files: &[Removal],
    folders: &[&str],
    is_kept_only: bool,
) -> io::Result<()> {
    remove_as(fs, state, name, files, folders, REFRESH_LIMIT, is_kept_only)
}

/// Whether an undo space of `limit` keeps `files` together.
pub fn undo_keeps(limit: u64, files: &[Removal]) -> bool {
    would_keep(limit, &items(files))
}

fn items(files: &[Removal]) -> Vec<Item> {
    files.iter().map(|file| Item::stored(UndoKind::Deleted, &file.path, false, file.size)).collect()
}

/// Removes `folder` when nothing is left in it.
fn tidy(fs: &dyn Fs, state: &State, folder: &str) -> io::Result<()> {
    if card::count(fs, folder, 1)? > 0 {
        return Ok(());
    }
    fs.remove_dir(folder)?;
    state.log(Note::title_uninstalled(paths::name(folder)));
    Ok(())
}

/// `remove`, waiting `limit` for the list.
fn remove_waiting(
    fs: &dyn Fs,
    state: &Arc<State>,
    name: &str,
    files: &[Removal],
    folder: Option<&str>,
    limit: Duration,
) -> io::Result<()> {
    remove_as(fs, state, name, files, folder.as_slice(), limit, false)
}

/// `remove_all`, waiting `limit` for the list.
fn remove_as(
    fs: &dyn Fs,
    state: &Arc<State>,
    name: &str,
    files: &[Removal],
    folders: &[&str],
    limit: Duration,
    is_kept_only: bool,
) -> io::Result<()> {
    if let Some(kept) = files.iter().find(|file| storage::holds_undo(&file.path)) {
        let error = Failure::UndoPrivate.io(io::ErrorKind::PermissionDenied);
        state.log(Note::title_uninstall_failed(paths::name(&kept.path), &error));
        return Err(error);
    }
    let total = files.iter().map(|file| file.size).sum();
    let job = state.begin(Job::new(Kind::Uninstall, Subject::Title(name.into())), total, Reach::Anywhere);
    let mut eraser = match Eraser::plan(fs, state, items(files), is_kept_only) {
        Ok(eraser) => eraser,
        Err(error) => {
            state.log(Note::title_uninstall_failed(name, &error));
            job.end(JobEnd::Failed(Fault::of_io(&error)));
            return Err(error);
        }
    };
    let mut failure = None;
    for (at, file) in files.iter().enumerate().take_while(|_| !job.transfer.is_cancelled()) {
        match eraser.erase(at, &file.path) {
            Ok(()) => {
                job.transfer.add_done(file.size);
                state.log(Note::title_uninstalled(paths::name(&file.path)));
            }
            Err(error) => {
                state.log(Note::title_uninstall_failed(paths::name(&file.path), &error));
                failure.get_or_insert(error);
            }
        }
    }
    // Only a folder every file has left may go.
    let is_whole = failure.is_none() && !job.transfer.is_cancelled();
    for folder in folders.iter().filter(|_| is_whole) {
        if let Err(error) = tidy(fs, state, folder) {
            state.log(Note::title_uninstall_failed(paths::name(folder), &error));
            failure.get_or_insert(error);
        }
    }
    eraser.close(&job.transfer);
    // The homebrew list is read again within the job.
    let should_wait = !job.transfer.is_cancelled() && failure.is_none() && !state.is_closing();
    let stale = should_wait.then(|| state.await_listed(limit)).flatten();
    let end = match (&failure, stale) {
        (Some(error), _) => JobEnd::Failed(Fault::of_io(error)),
        (None, _) if job.transfer.is_cancelled() => JobEnd::Cancelled,
        (None, Some(fault)) => {
            state.log(Note::title_uninstall_stale(name, fault.clone()));
            JobEnd::Warned(fault)
        }
        (None, None) => JobEnd::Done,
    };
    job.end(end);
    failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests;
