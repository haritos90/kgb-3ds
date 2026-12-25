//! Installed games' save data as folders, never changed.

use std::io;
use std::sync::Arc;

use super::{SAVES_ROOT, below, is_plain};
use crate::failure::Failure;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Media, SaveArchive, Space, Title, Titles};
use crate::title_id::{self, Kind};

/// `path` inside the saves, from its `/`; none elsewhere.
fn within(path: &str) -> Option<&str> {
    below(path, SAVES_ROOT)
}

/// The refusal of every change in the saves.
pub(super) fn read_only() -> io::Error {
    Failure::SavesReadOnly.io(io::ErrorKind::PermissionDenied)
}

fn not_found() -> io::Error {
    Failure::NotFound.io(io::ErrorKind::NotFound)
}

fn folder(name: &str) -> Entry {
    Entry { name: name.to_string(), is_folder: true, size: 0, mtime: None, is_hidden: false }
}

/// Whether `title` is a game installed on the SD card.
pub fn keeps_save(title: &Title) -> bool {
    Kind::of(title.id) == Kind::Game && title.media == Some(Media::Sd)
}

/// A game with save data, by its folder name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: u64,
    /// Its name as shown, else its ID.
    pub name: String,
    /// The card's form of its name, made unique.
    pub folder: String,
}

/// Its name as the card takes it, else its ID.
fn card_name(title: &Title) -> String {
    Some(paths::clean_name(&title.name)).filter(|name| paths::is_valid_name(name)).unwrap_or_else(|| hex(title.id))
}

fn hex(id: u64) -> String {
    title_id::hex(id).to_string()
}

/// The games among `titles`; a shared name takes the ID.
pub fn games(titles: &[Title]) -> Vec<Game> {
    let kept: Vec<&Title> = titles.iter().filter(|title| keeps_save(title)).collect();
    let names: Vec<String> = kept.iter().map(|title| card_name(title)).collect();
    let is_shared = |name: &str| names.iter().filter(|other| paths::is_same(other, name)).count() > 1;
    let game = |(title, name): (&&Title, &String)| {
        let tagged = format!("{name} ({})", hex(title.id));
        let tagged = if paths::is_valid_name(&tagged) { tagged } else { hex(title.id) };
        let folder = if is_shared(name) { tagged } else { name.clone() };
        let shown = if title.name.is_empty() { hex(title.id) } else { title.name.clone() };
        Game { id: title.id, name: shown, folder }
    };
    kept.iter().zip(&names).map(game).collect()
}

/// Game `id` as the saves name it; read if unlisted.
pub fn find(titles: &dyn Titles, id: u64) -> io::Result<Game> {
    let mut found = None;
    let mut pick = |all: &[Title]| found = games(all).into_iter().find(|game| game.id == id);
    if !titles.listed_on_sd(&mut pick) {
        titles.with_titles(&mut pick)?;
    }
    found.ok_or_else(|| Failure::UnknownTitle.io(io::ErrorKind::NotFound))
}

/// A path inside the saves.
enum Place<'a> {
    Top,
    In { archive: Box<dyn SaveArchive>, within: &'a str, folder: &'a str },
}

/// A file read with its archive open until done.
struct Held {
    file: Box<dyn FileRead>,
    /// Closed after the file, as fields drop in order.
    _archive: Box<dyn SaveArchive>,
}

impl FileRead for Held {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read_at(offset, buffer)
    }
}

/// Each game's save archive, opened for one call and closed.
pub struct Saves {
    titles: Arc<dyn Titles>,
}

impl Saves {
    pub fn new(titles: Arc<dyn Titles>) -> Saves {
        Saves { titles }
    }

    /// The games listed now; none while the list is read.
    fn listed(&self) -> Vec<Game> {
        let mut found = Vec::new();
        self.titles.listed_on_sd(&mut |all| found = games(all));
        found
    }

    fn open_save(&self, game: &Game) -> io::Result<Box<dyn SaveArchive>> {
        self.titles.open_save(game.id, Media::Sd)
    }

    fn place<'a>(&self, path: &'a str) -> io::Result<Place<'a>> {
        let inner = within(path).ok_or_else(|| Failure::AccessDenied.io(io::ErrorKind::PermissionDenied))?;
        if !is_plain(inner) {
            return Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput));
        }
        let rest = inner.strip_prefix('/').unwrap_or(inner);
        if rest.is_empty() {
            return Ok(Place::Top);
        }
        let (folder, below) = rest.find('/').map_or((rest, "/"), |at| (&rest[..at], &rest[at..]));
        let game = self.listed().into_iter().find(|game| paths::is_same(&game.folder, folder)).ok_or_else(not_found)?;
        Ok(Place::In { archive: self.open_save(&game)?, within: below, folder })
    }
}

impl Fs for Saves {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        match self.place(path)? {
            Place::Top => Ok(folder(paths::name(path))),
            Place::In { within: "/", folder: name, .. } => Ok(folder(name)),
            Place::In { archive, within, .. } => archive.stat(within),
        }
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        match self.place(path)? {
            Place::Top => {
                // Only a game whose archive opens has save data.
                let found = self.listed().into_iter().filter(|game| self.open_save(game).is_ok());
                for game in found {
                    if !each(folder(&game.folder)) {
                        break;
                    }
                }
                Ok(())
            }
            Place::In { archive, within, .. } => archive.list(within, each),
        }
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        match self.place(path)? {
            Place::Top => Err(Failure::NotAFile.io(io::ErrorKind::IsADirectory)),
            Place::In { archive, within, .. } => Ok(Box::new(Held { file: archive.open(within)?, _archive: archive })),
        }
    }

    fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn shrink(&self, _path: &str, _size: u64) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_dir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn space(&self) -> io::Result<Space> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
pub(crate) mod tests;
