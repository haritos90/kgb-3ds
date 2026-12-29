//! Homebrew `.3dsx` files on the card, and their newest releases.

use std::io;
use std::sync::Arc;

use crate::bytes::{u16_le, u32_le};
use crate::card::{dirs, listed, read_exact_at};
use crate::homebrew::Release;
use crate::homebrew::standing::is_same_text;
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::roms::Removal;
use crate::smdh::{self, IconSize};
use crate::state::Transfer;
use crate::titles::description;

/// The `3DSX` header with its extended part.
const HEADER_BYTES: usize = 0x2C;
const MAGIC: &[u8] = b"3DSX";
const HEADER_SIZE_AT: usize = 4;
const ICON_OFFSET_AT: usize = 0x20;
const ICON_SIZE_AT: usize = 0x24;
const EXTENSION: &str = "3dsx";
/// The extensions of a program's icon file and description file.
const SIDE: &[&str] = &["smdh", "xml"];
/// Files kept from every folder.
const FILES_MAX: usize = 300;

/// A `.3dsx` file on the card.
#[derive(Clone, Debug, Default)]
pub struct HomebrewFile {
    pub path: String,
    pub size: u64,
    /// Seconds since 1970, when the card tells.
    pub written: Option<u64>,
    /// Its icon file's short title; empty without one.
    pub title: String,
    pub publisher: String,
    /// Its long description where it adds to `title`; else empty.
    pub description: String,
    /// The small icon; see `large_icon`.
    pub small: Option<Arc<[u16]>>,
}

impl HomebrewFile {
    /// The file's name, without its folder.
    pub fn file_name(&self) -> &str {
        paths::name(&self.path)
    }

    /// The short title, else the file's name.
    pub fn name(&self) -> &str {
        if self.title.is_empty() { self.file_name() } else { &self.title }
    }
}

/// Visible `.3dsx` under `/3ds` but the app's; unchanged `known` kept.
pub fn scan(fs: &dyn Fs, language: usize, known: &[HomebrewFile], job: &Transfer) -> Vec<HomebrewFile> {
    let (folders, own): (Vec<Entry>, Vec<Entry>) =
        listed(fs, dirs::HOMEBREW).into_iter().partition(|entry| entry.is_folder);
    let folders: Vec<String> = (folders.iter())
        .filter(|entry| !entry.is_concealed())
        .map(|entry| paths::join(dirs::HOMEBREW, &entry.name))
        .filter(|folder| !folder.eq_ignore_ascii_case(dirs::APP))
        .collect();
    job.add_total(own.len() as u64);
    let mut known: Vec<&HomebrewFile> = known.iter().collect();
    known.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    let mut found = Vec::new();
    let visit = |found: &mut Vec<HomebrewFile>, path: String, entry: &Entry| -> bool {
        if job.is_cancelled() || found.len() >= FILES_MAX {
            return false;
        }
        job.add(1);
        if !entry.is_concealed() && paths::has_extension(&entry.name, &[EXTENSION]) {
            found.push(read(fs, path, entry, language, &known));
            job.found_one();
        }
        true
    };
    for entry in &own {
        if !visit(&mut found, paths::join(dirs::HOMEBREW, &entry.name), entry) {
            return found;
        }
    }
    // The total grows as the scan reaches each folder.
    for folder in &folders {
        if job.is_cancelled() || found.len() >= FILES_MAX {
            break;
        }
        let mut files = listed(fs, folder);
        files.retain(|entry| !entry.is_folder);
        job.add_total(files.len() as u64);
        for entry in &files {
            if !visit(&mut found, paths::join(folder, &entry.name), entry) {
                return found;
            }
        }
    }
    found
}

fn read(fs: &dyn Fs, path: String, entry: &Entry, language: usize, known: &[&HomebrewFile]) -> HomebrewFile {
    let written = entry.mtime.or_else(|| fs.stat(&path).ok().and_then(|found| found.mtime));
    let same = known
        .binary_search_by(|old| old.path.as_str().cmp(path.as_str()))
        .ok()
        .map(|at| known[at])
        .filter(|old| old.size == entry.size && old.written == written);
    if let Some(old) = same {
        return old.clone();
    }
    let icon = read_icon(fs, &path).ok().flatten();
    let names = icon.as_deref().and_then(|bytes| smdh::names(bytes, language));
    let described = names.as_ref().and_then(|found| description::added(&found.name, &found.long_name));
    let (title, publisher) = names.map_or_default(|found| (found.name, found.publisher));
    let small = icon.as_deref().and_then(|bytes| smdh::icon(bytes, IconSize::Small)).map(Arc::from);
    HomebrewFile {
        path,
        size: entry.size,
        written,
        title,
        publisher,
        description: described.unwrap_or_default(),
        small,
    }
}

/// A program's own folder below `/3ds`, if it has one.
pub fn folder_of(path: &str) -> Option<&str> {
    let folder = paths::parent(path);
    let is_own = paths::is_same(paths::parent(folder), dirs::HOMEBREW);
    is_own.then_some(folder)
}

/// Whether `file` would be the icon or description of `program`.
pub fn is_side(file: &str, program: &str) -> bool {
    let place = |path: &str| paths::join(paths::parent(path), paths::stem(paths::name(path)));
    paths::has_extension(file, SIDE) && paths::is_same(&place(file), &place(program))
}

/// The icon and description files named like the program.
pub fn side_files(fs: &dyn Fs, path: &str) -> Vec<Removal> {
    let folder = paths::parent(path);
    let files = listed(fs, folder).into_iter().filter(|entry| !entry.is_folder);
    let beside = files.map(|entry| Removal { path: paths::join(folder, &entry.name), size: entry.size });
    beside.filter(|file| is_side(&file.path, path)).collect()
}

/// Whether `path` is a homebrew program's file.
pub fn is_program(path: &str) -> bool {
    paths::has_extension(path, &[EXTENSION])
}

/// Whether `path` is a program named as the app is.
pub fn is_app(path: &str) -> bool {
    paths::is_same(paths::stem(paths::name(path)), crate::ID)
}

/// The large icon of the `.3dsx` at `path`.
pub fn large_icon(fs: &dyn Fs, path: &str) -> Option<Arc<[u16]>> {
    let bytes = read_icon(fs, path).ok().flatten()?;
    smdh::icon(&bytes, IconSize::Large).map(Arc::from)
}

/// The icon file after a `.3dsx` header, if any.
pub fn read_icon(fs: &dyn Fs, path: &str) -> io::Result<Option<Vec<u8>>> {
    let mut file = fs.open(path)?;
    let mut head = [0u8; HEADER_BYTES];
    read_exact_at(file.as_mut(), 0, &mut head)?;
    let Some(at) = icon_offset(&head) else { return Ok(None) };
    smdh::read_at(file.as_mut(), at).map(Some)
}

/// Where the icon file starts, when the header names one.
fn icon_offset(head: &[u8]) -> Option<u64> {
    let is_extended = head.starts_with(MAGIC) && usize::from(u16_le(head, HEADER_SIZE_AT)?) >= HEADER_BYTES;
    let size = u32_le(head, ICON_SIZE_AT)? as usize;
    (is_extended && size >= smdh::SIZE).then_some(u64::from(u32_le(head, ICON_OFFSET_AT)?))
}

/// Whether `release` lists `name` in the homebrew folder.
pub fn lists_file(release: &Release, name: &str) -> bool {
    release.homebrew_names().any(|known| is_same_text(known, name))
}

/// By the file's name, else by its short title.
pub fn release_of_file(releases: &[Release], file: &HomebrewFile) -> Option<usize> {
    let name = file.file_name();
    let by_file = releases.iter().position(|release| lists_file(release, name));
    let by_title =
        || releases.iter().position(|release| !file.title.is_empty() && is_same_text(&release.name, &file.title));
    by_file.or_else(by_title)
}

#[cfg(test)]
pub(crate) mod tests;
