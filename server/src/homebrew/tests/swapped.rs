//! A card written to while its table is checked.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::card::part_path;
use crate::homebrew::signed::{IMPORT_DIR, Table};
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// Where new bytes land, until they have.
type Landing = Arc<Mutex<Option<(PathBuf, Vec<u8>)>>>;

/// Lands other bytes once a placed table was read whole.
pub(crate) struct Swapped {
    fs: HostFs,
    watched: [String; 2],
    landing: Landing,
}

impl Swapped {
    /// `table` is watched; `bytes` land at `path`.
    pub(crate) fn new(fs: HostFs, table: Table, path: PathBuf, bytes: Vec<u8>) -> Swapped {
        let watched = [format!("{IMPORT_DIR}/{}", table.name), part_path(table.kept)];
        Swapped { fs, watched, landing: Arc::new(Mutex::new(Some((path, bytes)))) }
    }
}

struct Watched {
    file: Box<dyn FileRead>,
    landing: Landing,
}

impl FileRead for Watched {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read_at(offset, buffer)?;
        if offset + n as u64 == self.file.size()
            && let Some((path, bytes)) = self.landing.locked().take()
        {
            std::fs::write(path, bytes)?;
        }
        Ok(n)
    }
}

impl Fs for Swapped {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.fs.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.fs.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.fs.open(path)?;
        if !self.watched.iter().any(|watched| watched == path) {
            return Ok(file);
        }
        Ok(Box::new(Watched { file, landing: self.landing.clone() }))
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.fs.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.fs.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.fs.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.fs.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.fs.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.fs.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.fs.space()
    }
}
