//! Helpers over the card's file system.

mod blocks;
pub mod former;
pub(crate) mod gathered;

use std::io;
use std::iter;
use std::sync::Mutex;

pub(crate) use blocks::Running;
pub use blocks::{BUFFER_SIZE, Buffer};
pub use gathered::Gathered;
use sha2::{Digest, Sha256};

use crate::bytes;
use crate::failure::{Failure, Fault, Result};
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Entry, FileRead, Fs};

/// What begins the stand-in for a too long name.
const DIGEST_MARK: char = '~';
/// Bytes of a name's hash its stand-in keeps.
const DIGEST_BYTES: usize = 16;
/// What an old entry is called while its successor lands.
const ASIDE_SUFFIX: &str = concat!(".", lang::app_id!(), "-old");
/// What a copy is called until it replaces its target.
const SPARE_SUFFIX: &str = concat!(".", lang::app_id!(), "-copy");
/// Beside a file while its new contents are written.
const PART_SUFFIX: &str = concat!(".", lang::app_id!(), "-part");
/// What earlier builds called that.
const OLD_PART_SUFFIX: &str = ".part";
/// What a name carries while its case changes.
const RESPELL_SUFFIX: &str = concat!(".", lang::app_id!(), "-rename");
/// The first number for a name beside, as `name (2)`.
pub const BESIDE_FROM: u32 = 2;
/// The largest file the card's FAT32 holds.
pub(crate) const FAT_FILE_MAX_BYTES: u64 = u32::MAX as u64;
/// Where the console keeps titles, saves and extra data.
pub(crate) const TITLE_DATA: &str = "/Nintendo 3DS";

/// A literal path in the app's folder, under the launcher's.
macro_rules! app_path {
    ($($rest:expr),*) => {
        concat!("/3ds/", lang::app_id!() $(, $rest)*)
    };
}
pub(crate) use app_path;

/// Held while a file makes way for its successor.
static SWAPPING: Mutex<()> = Mutex::new(());

/// Folders on the card.
pub mod dirs {
    /// Where the Homebrew Launcher looks.
    pub const HOMEBREW: &str = "/3ds";
    /// Where Luma3DS looks for FIRMs to start.
    pub const PAYLOADS: &str = "/luma/payloads";
    /// Settings, logs and the install queue.
    pub const APP: &str = app_path!();
    /// Spooled packages wait here.
    pub const QUEUE: &str = app_path!("/queue");
    /// Links' unfinished downloads, kept across runs.
    pub const DOWNLOADS: &str = app_path!("/downloads");
    /// Saved logs.
    pub const LOGS: &str = app_path!("/logs");
    /// Deleted and replaced files, kept to restore.
    pub const UNDO: &str = app_path!("/undo");
    /// Backups of games' save data, a folder per game.
    pub const SAVES: &str = app_path!("/saves");
    /// Titles' icons and ExeFS files, a folder per title.
    pub const EXPORTS: &str = app_path!("/exports");
    /// Cached store tables, bookmarks and description shards.
    pub const STORE: &str = app_path!("/store");
    /// Files and indexes of the stores added by link.
    pub const STORES: &str = app_path!("/stores");
    /// A release waiting for its answer, or the answer.
    pub const UPDATE: &str = app_path!("/update");
}

/// A helper's mark on a name it makes from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// An old entry while its successor lands.
    Aside,
    /// A copy until it is whole.
    Spare,
    /// Beside a file while its new contents are written.
    Part,
    /// A name while its case changes.
    Respell,
    /// An upload until it is whole.
    Upload,
    /// `Part` as earlier builds named it; only read.
    OldPart,
    /// `Upload` as earlier builds named it; only cleared.
    OldUpload,
}

impl Wrap {
    /// Every mark, for the guards to see through.
    pub const ALL: [Wrap; 7] =
        [Wrap::Aside, Wrap::Spare, Wrap::Part, Wrap::Respell, Wrap::Upload, Wrap::OldPart, Wrap::OldUpload];

    /// What goes before the name and after it.
    const fn marks(self) -> (&'static str, &'static str) {
        match self {
            Wrap::Aside => (".", ASIDE_SUFFIX),
            Wrap::Spare => (".", SPARE_SUFFIX),
            Wrap::Part => ("", PART_SUFFIX),
            Wrap::Respell => ("", RESPELL_SUFFIX),
            Wrap::Upload => (".", PART_SUFFIX),
            Wrap::OldPart => ("", OLD_PART_SUFFIX),
            Wrap::OldUpload => (".", OLD_PART_SUFFIX),
        }
    }

    /// The path it makes beside `path`.
    pub fn around(self, path: &str) -> String {
        let (before, after) = self.marks();
        beside(path, &spare_name(before, paths::name(path), after))
    }

    /// Each path it may leave beside `path`: marked, then bounded.
    pub fn forms(self, path: &str) -> [String; 2] {
        let (before, after) = self.marks();
        spare_names(before, paths::name(path), after).map(|name| beside(path, &name))
    }
}

/// `path` with `name` in place of its last.
fn beside(path: &str, name: &str) -> String {
    format!("{}{name}", &path[..path.len() - paths::name(path).len()])
}

/// `name` between marks, or its digest when too long.
pub fn spare_name(before: &str, name: &str, after: &str) -> String {
    let [marked, bounded] = spare_names(before, name, after);
    if paths::fits(&marked) { marked } else { bounded }
}

/// `name` between marks, then its digest there.
fn spare_names(before: &str, name: &str, after: &str) -> [String; 2] {
    [name.to_string(), digest(name)].map(|name| format!("{before}{name}{after}"))
}

/// A fixed-length stand-in for `name`, alike in any ASCII case.
fn digest(name: &str) -> String {
    // Every card folds ASCII letters; some fold no others.
    let folded = name.to_ascii_lowercase();
    format!("{DIGEST_MARK}{}", bytes::hex(&Sha256::digest(folded.as_bytes())[..DIGEST_BYTES]))
}

/// Whether `name` is the stand-in for a long name.
pub fn is_digest(name: &str) -> bool {
    let hex = name.strip_prefix(DIGEST_MARK).unwrap_or_default();
    hex.len() == 2 * DIGEST_BYTES && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `name` without its last mark or number, if any.
fn peel(name: &str) -> Option<String> {
    let name = name.trim_end_matches(['.', ' ']);
    let unmarked = |wrap: &Wrap| {
        let cut = name.len().checked_sub(wrap.marks().1.len())?;
        name.get(cut..).filter(|end| end.eq_ignore_ascii_case(wrap.marks().1)).map(|_| name[..cut].to_string())
    };
    let former = || former_unmarked(name, &NAMED).map(str::to_string);
    Wrap::ALL.iter().find_map(unmarked).or_else(former).or_else(|| paths::unnumbered(name))
}

/// Marks that carry the app's id.
const NAMED: [Wrap; 4] = [Wrap::Aside, Wrap::Spare, Wrap::Part, Wrap::Respell];

/// `name` without a former id's mark among `wraps`.
fn former_unmarked<'a>(name: &'a str, wraps: &[Wrap]) -> Option<&'a str> {
    let (rest, mark) = name.rsplit_once('.')?;
    let made = |wrap: &Wrap| {
        let tail = wrap.marks().1.get(1 + crate::ID.len()..)?;
        let (id, end) = mark.split_at_checked(mark.len().checked_sub(tail.len())?)?;
        (end.eq_ignore_ascii_case(tail) && former::is_former(id)).then_some(rest)
    };
    wraps.iter().find_map(made)
}

/// `name`, then what remains as each mark comes off.
pub fn peeled(name: &str) -> impl Iterator<Item = String> + use<> {
    iter::successors(Some(name.to_string()), |name| peel(name))
}

/// Where a copy to `path` waits until it is whole.
pub fn spare_path(path: &str) -> String {
    Wrap::Spare.around(path)
}

/// Whether `name` is one a copy has until whole.
pub fn is_spare(name: &str) -> bool {
    name.strip_prefix('.').is_some_and(|name| name.ends_with(SPARE_SUFFIX))
}

/// Where new contents wait until they replace `path`.
pub fn part_path(path: &str) -> String {
    Wrap::Part.around(path)
}
/// What cut writes leave beside `path`, earlier builds' last.
pub fn part_paths(path: &str) -> [String; 2] {
    [Wrap::Part, Wrap::OldPart].map(|wrap| wrap.around(path))
}
/// Where the old `path` waits while its replacement lands.
pub fn aside_path(path: &str) -> String {
    Wrap::Aside.around(path)
}
/// Fails where `part`, or a replace's set-aside, cannot exist.
pub fn spares_fit(fs: &dyn Fs, path: &str, part: &str, replaces: bool) -> io::Result<()> {
    let aside = replaces.then(|| aside_path(path));
    [Some(part.to_string()), aside].iter().flatten().try_for_each(|spare| metadata(fs, spare).map(drop))
}
/// Whether `path` is what replacing `file` leaves beside it.
pub fn is_left_by(path: &str, file: &str) -> bool {
    let is_former_aside = || {
        let name = paths::name(path).strip_prefix('.').and_then(|name| former_unmarked(name, &[Wrap::Aside]));
        name.is_some_and(|name| paths::is_same(name, paths::name(file)))
            && paths::is_same(paths::parent(path), paths::parent(file))
    };
    let mut left = [Wrap::Part, Wrap::Aside, Wrap::OldPart].into_iter().flat_map(|wrap| wrap.forms(file));
    left.any(|beside| paths::is_same(path, &beside)) || is_former_aside()
}

/// Why `path` opens as neither a file nor folder.
pub fn opens_as_neither(as_file: io::Error, as_folder: io::Error) -> io::Error {
    // Only both together say that nothing is there.
    if as_file.kind() == io::ErrorKind::NotFound { as_folder } else { as_file }
}

#[inline(never)]
pub fn metadata(fs: &dyn Fs, path: &str) -> io::Result<Option<Entry>> {
    match fs.stat(path) {
        Ok(entry) => Ok(Some(entry)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}
pub fn parent_exists(fs: &dyn Fs, path: &str) -> Result<()> {
    if !metadata(fs, paths::parent(path))?.is_some_and(|entry| entry.is_folder) {
        return Err(Fault::from(Failure::ParentMissing));
    }
    Ok(())
}
/// The error for a name that is taken.
pub fn exists_already() -> io::Error {
    Failure::Exists.io(io::ErrorKind::AlreadyExists)
}
/// Fails where `path` is taken, or does not read.
#[inline(never)]
pub fn refuse_taken(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if metadata(fs, path)?.is_some() { Err(exists_already()) } else { Ok(()) }
}
/// The first free name beside `path`, numbered from `first`.
pub fn free_beside(fs: &dyn Fs, path: &str, is_folder: bool, first: u32) -> io::Result<String> {
    let is_free = |beside: &str| metadata(fs, beside).is_ok_and(|found| found.is_none());
    paths::free_numbered(path, is_folder, first, is_free).ok_or_else(exists_already)
}
/// Makes a folder unless one is there; a file fails.
pub fn ensure_dir(fs: &dyn Fs, path: &str) -> io::Result<()> {
    match metadata(fs, path)? {
        Some(found) if found.is_folder => Ok(()),
        Some(_) => Err(exists_already()),
        None => match fs.mkdir(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if metadata(fs, path)?.is_some_and(|found| found.is_folder) { Ok(()) } else { Err(exists_already()) }
            }
            Err(error) => Err(error),
        },
    }
}
/// Makes `path` and each missing folder above it.
pub fn ensure_dirs(fs: &dyn Fs, path: &str) -> io::Result<()> {
    let mut ends = path.match_indices('/').skip(1).map(|(at, _)| at).chain([path.len()]);
    ends.try_for_each(|end| ensure_dir(fs, &path[..end]))
}
/// Lands a new entry on `path`, then drops the old.
pub fn replace(
    fs: &dyn Fs,
    path: &str,
    land: impl FnOnce() -> io::Result<()>,
    drop_old: impl Fn(&str) -> io::Result<()>,
    stranded: impl FnOnce(&str, io::Error),
) -> io::Result<()> {
    if metadata(fs, path)?.is_none() {
        return land();
    }
    let aside = Wrap::Aside.around(path);
    // Left by a stop between landing and dropping.
    if metadata(fs, &aside)?.is_some() {
        drop_old(&aside)?;
    }
    fs.rename(path, &aside)?;
    if let Err(failed) = land() {
        // Unable to go back, the old stays beside.
        if let Err(stuck) = fs.rename(&aside, path) {
            stranded(&aside, stuck);
        }
        return Err(failed);
    }
    drop_old(&aside)
}
/// Puts the file `part` in the place of `path`.
pub fn replace_with(fs: &dyn Fs, part: &str, path: &str) -> io::Result<()> {
    let _alone = SWAPPING.locked();
    replace(fs, path, || fs.rename(part, path), |old| remove(fs, old), |_, _| {})
}
/// What is at `path`, an old one put back first.
pub fn put_back(fs: &dyn Fs, path: &str) -> io::Result<Option<Entry>> {
    let _alone = SWAPPING.locked();
    if let Some(found) = metadata(fs, path)? {
        return Ok(Some(found));
    }
    // The power went between the two renames of a replace.
    let aside = aside_path(path);
    let old = metadata(fs, &aside)?;
    if old.is_some() {
        fs.rename(&aside, path)?;
    }
    Ok(old)
}
/// Writes `bytes` beside `path`, then puts them in its place.
pub fn write_whole(fs: &dyn Fs, path: &str, bytes: &[u8]) -> io::Result<()> {
    let part = write_part(fs, path, &[bytes])?;
    replace_with(fs, &part, path)
}
/// Writes `pieces` in turn beside `path`; the part file's path.
pub fn write_part(fs: &dyn Fs, path: &str, pieces: &[&[u8]]) -> io::Result<String> {
    let part = part_path(path);
    let size = pieces.iter().map(|piece| piece.len() as u64).sum();
    let mut file = fs.create(&part, Some(size))?;
    if let [whole] = pieces {
        file.write(whole)?;
    } else {
        let mut gathered = Gathered::new(file.as_mut());
        pieces.iter().try_for_each(|piece| gathered.write(piece))?;
        gathered.finish()?;
    }
    file.finish()?;
    Ok(part)
}
/// Renames to another case; `noted` hears a digest stepping stone.
pub fn respell(fs: &dyn Fs, from: &str, to: &str, noted: impl FnOnce(&str)) -> io::Result<()> {
    let spare = Wrap::Respell.around(from);
    // Only the log can say whose a digest's leftover is.
    if spare != Wrap::Respell.forms(from)[0] {
        noted(&spare);
    }
    fs.rename(from, &spare)?;
    fs.rename(&spare, to).or_else(|failed| fs.rename(&spare, from).and(Err(failed)))
}

pub fn remove(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if fs.stat(path)?.is_folder { fs.remove_dir(path) } else { fs.remove_file(path) }
}

/// Removes a file or a folder with all it holds.
pub(crate) fn remove_tree(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if !fs.stat(path)?.is_folder {
        return fs.remove_file(path);
    }
    let mut names = Vec::new();
    fs.list(path, &mut |entry| {
        names.push(entry.name);
        true
    })?;
    names.iter().try_for_each(|name| remove_tree(fs, &paths::join(path, name)))?;
    fs.remove_dir(path)
}

/// Removes a folder that holds nothing; a fuller one stays.
pub(crate) fn remove_empty(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if count(fs, path, 1)? == 0 { fs.remove_dir(path) } else { Ok(()) }
}

/// Most entries listed or counted in one folder.
pub const FOLDER_ENTRIES_MAX: usize = 2000;

/// Entries directly inside `folder`, counted up to `most`.
pub fn count(fs: &dyn Fs, folder: &str, most: usize) -> io::Result<usize> {
    let mut found = 0;
    fs.list(folder, &mut |_| {
        found += 1;
        found < most
    })?;
    Ok(found)
}

/// Fills `buffer` from `at` by `read`; `short` ends it early.
pub(crate) fn fill_at(
    mut read: impl FnMut(u64, &mut [u8]) -> io::Result<usize>,
    at: u64,
    buffer: &mut [u8],
    short: fn() -> io::Error,
) -> io::Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        match read(at + filled as u64, &mut buffer[filled..])? {
            0 => return Err(short()),
            n => filled += n,
        }
    }
    Ok(())
}

pub(crate) fn read_exact_at(file: &mut dyn FileRead, at: u64, buffer: &mut [u8]) -> io::Result<()> {
    fill_at(|offset, into| file.read_at(offset, into), at, buffer, || io::ErrorKind::UnexpectedEof.into())
}

/// The whole file; refused when over `most` bytes.
pub fn read_capped(fs: &dyn Fs, path: &str, most: u64) -> io::Result<Vec<u8>> {
    let mut file = fs.open(path)?;
    let size = file.size();
    let length = usize::try_from(size).ok().filter(|_| size <= most);
    let Some(length) = length else { return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge)) };
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    bytes.resize(length, 0);
    read_exact_at(file.as_mut(), 0, &mut bytes)?;
    Ok(bytes)
}

/// `read_capped` for what `write_whole` wrote, put back when set aside.
pub fn read_kept(fs: &dyn Fs, path: &str, most: u64) -> io::Result<Vec<u8>> {
    let read = read_capped(fs, path, most);
    let is_missing = read.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    if is_missing && put_back(fs, path)?.is_some() { read_capped(fs, path, most) } else { read }
}

/// Removes what `write_whole` wrote, first the one set aside.
pub fn remove_kept(fs: &dyn Fs, path: &str) -> io::Result<()> {
    let _alone = SWAPPING.locked();
    let aside = aside_path(path);
    if metadata(fs, &aside)?.is_some() {
        remove(fs, &aside)?;
    }
    fs.remove_file(path)
}

/// Makes an empty file; fails when the name is taken.
pub fn create_empty(fs: &dyn Fs, path: &str) -> io::Result<()> {
    if metadata(fs, path)?.is_some() {
        return Err(exists_already());
    }
    fs.create(path, None)?.finish()
}

/// Removes what a failed job left half-made.
pub(crate) fn discard(fs: &dyn Fs, path: &str) {
    // Nothing can be done if this fails.
    let _ = remove(fs, path);
}

/// Bytes of the files in `path`, `depth` folder levels down.
pub(crate) fn tree_bytes(fs: &dyn Fs, path: &str, depth: usize) -> io::Result<u64> {
    let mut entries: Vec<Entry> = Vec::new();
    fs.list(path, &mut |entry| {
        entries.push(entry);
        true
    })?;
    let bytes = |entry: &Entry| match entry.is_folder {
        true if depth > 0 => tree_bytes(fs, &paths::join(path, &entry.name), depth - 1).unwrap_or(0),
        true => 0,
        false => entry.size,
    };
    Ok(entries.iter().map(bytes).sum())
}

/// A folder's entries; an unreadable one has none.
pub(crate) fn listed(fs: &dyn Fs, folder: &str) -> Vec<Entry> {
    let mut found = Vec::new();
    let read = fs.list(folder, &mut |entry| {
        found.push(entry);
        found.len() < FOLDER_ENTRIES_MAX
    });
    read.map_or_default(|()| found)
}

#[cfg(test)]
mod tests;
