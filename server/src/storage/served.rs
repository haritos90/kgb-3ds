//! The storages as shared: NAND and the game card read-only.

use std::borrow::Cow;
use std::io;
use std::sync::Arc;

use super::joined::Storages;
use super::shared::{InFolder, in_folder, in_nand};
use super::{Storage, holds_kept, is_undo, secret_at};
use crate::card::dirs;
use crate::failure::Failure;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::{Era, State};

/// The undo space's name inside the app's folder.
const UNDO_NAME: &str = "undo";

fn not_found() -> io::Error {
    Failure::NotFound.io(io::ErrorKind::NotFound)
}

/// Every storage over the network; NAND reads only when on.
pub struct Served {
    storages: Arc<Storages>,
    state: Arc<State>,
    /// When its reader was let into NAND.
    era: Option<Era>,
}

/// A file in NAND, read while its reader's sign-in stands.
struct InNand {
    file: Box<dyn FileRead>,
    state: Arc<State>,
    era: Era,
}

impl FileRead for InNand {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.state.check_nand(self.era)?;
        self.file.read_at(offset, buffer)
    }
}

impl Served {
    pub fn new(storages: Arc<Storages>, state: Arc<State>) -> Served {
        Served { storages, state, era: None }
    }

    /// Reads NAND until a move ends the sign-ins of `era`.
    pub(crate) fn within(self, era: Era) -> Served {
        Served { era: Some(era), ..self }
    }

    /// The storage place of `path`; closed or absent: not found.
    fn reach<'a>(&self, path: &'a str) -> io::Result<Option<InFolder<'a>>> {
        let Some(found) = in_folder(path) else {
            // Colon paths would reach a storage past its folder.
            let is_card = Storage::of(path) == Some(Storage::Sd);
            return if is_card { Ok(None) } else { Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput)) };
        };
        let storage = found.folder.storage;
        if let Some(era) = self.era.filter(|_| storage.is_nand()) {
            self.state.check_nand(era)?;
        }
        let allowed = !storage.is_nand() || self.state.settings().has_nand_access();
        if allowed && self.storages.has(storage) { Ok(Some(found)) } else { Err(not_found()) }
    }

    /// Where `path` is read; the undo space is not there.
    fn source<'a>(&self, path: &'a str) -> io::Result<Cow<'a, str>> {
        let reached = self.reach(path)?;
        if reached.is_none() && is_undo(path) {
            return Err(not_found());
        }
        Ok(reached.map_or(Cow::Borrowed(path), |found| Cow::Owned(found.storage_path())))
    }

    /// Where `path` is written: the SD card, not app files.
    fn target<'a>(&self, path: &'a str) -> io::Result<&'a str> {
        let refused = |why: Failure| Err(why.io(io::ErrorKind::PermissionDenied));
        match self.reach(path)? {
            Some(found) => refused(found.folder.refusal()),
            None if holds_kept(path) => refused(Failure::KeptReadOnly),
            None if is_undo(path) => refused(Failure::UndoPrivate),
            None => Ok(path),
        }
    }
}

impl Fs for Served {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        match self.source(path)? {
            Cow::Borrowed(card) => self.storages.stat(card),
            // A storage calls its root by the colon path.
            Cow::Owned(rooted) => Ok(Entry { name: paths::name(path).into(), ..self.storages.stat(&rooted)? }),
        }
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        // Only the app's folder holds the undo space.
        let holds_undo = paths::is_same(path, dirs::APP);
        let shown = &mut |entry: Entry| (holds_undo && paths::is_same(&entry.name, UNDO_NAME)) || each(entry);
        self.storages.list(&self.source(path)?, shown)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if let Some(why) = secret_at(path) {
            return Err(why.io(io::ErrorKind::PermissionDenied));
        }
        let file = self.storages.open(&self.source(path)?)?;
        Ok(match self.era.filter(|_| in_nand(path).is_some()) {
            Some(era) => Box::new(InNand { file, state: self.state.clone(), era }),
            None => file,
        })
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.storages.create(self.target(path)?, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.storages.append(self.target(path)?, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.storages.mkdir(self.target(path)?)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.storages.remove_file(self.target(path)?)
    }

    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.storages.shrink(self.target(path)?, size)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.storages.remove_dir(self.target(path)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.storages.rename(self.target(from)?, self.target(to)?)
    }

    fn space(&self) -> io::Result<Space> {
        self.storages.space_of(Storage::Sd)
    }

    fn cluster(&self) -> Option<u64> {
        self.storages.cluster_of(Storage::Sd)
    }

    fn titles_root(&self) -> Option<String> {
        self.storages.titles_root()
    }
}

#[cfg(test)]
mod tests;
