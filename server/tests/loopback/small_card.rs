//! A card with little room, full like a real one.

use std::path::{Path, PathBuf};
use std::{fs, io};

use server::host::HostFs;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// A file of this name lists, but does not open.
pub const UNREADABLE: &str = "unreadable.bin";

/// Nothing says what is at this name.
pub const UNKNOWN: &str = "unknown";

/// A card whose free room is `TOTAL` less its files.
pub struct SmallCard<const TOTAL: u64>(pub HostFs);

/// Bytes the files under `path` hold.
pub fn used(path: &Path) -> u64 {
    let each = |entry: fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => used(&entry.path()),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    };
    fs::read_dir(path).map_or(0, |list| list.filter_map(Result::ok).map(each).sum())
}

/// Bytes of the app's own lists that no test counts.
const OWN_LISTS: u64 = 1024;

/// A file that cannot grow past the card.
struct Growing {
    inner: Box<dyn FileWrite>,
    root: PathBuf,
    total: u64,
    at: u64,
    /// Bytes the card holds for it.
    held: u64,
}

fn refuse_past(root: &Path, more: u64, total: u64) -> io::Result<()> {
    if used(root) + more > total + OWN_LISTS { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
}

impl FileWrite for Growing {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let end = self.at + buffer.len() as u64;
        if end > self.held {
            refuse_past(&self.root, end - self.held, self.total)?;
        }
        self.inner.write(buffer)?;
        (self.at, self.held) = (end, self.held.max(end));
        Ok(())
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.inner.finish()
    }
}

impl<const TOTAL: u64> SmallCard<TOTAL> {
    /// Refuses new files and folders once the card is full.
    fn has_room(&self) -> io::Result<()> {
        if used(self.0.root()) >= TOTAL { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }

    fn growing(&self, inner: Box<dyn FileWrite>, at: u64, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refuse_past(self.0.root(), 0, TOTAL)?;
        let held = size.unwrap_or(at);
        Ok(Box::new(Growing { inner, root: self.0.root().to_path_buf(), total: TOTAL, at, held }))
    }
}

impl<const TOTAL: u64> Fs for SmallCard<TOTAL> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if path.ends_with(UNKNOWN) { Err(io::ErrorKind::PermissionDenied.into()) } else { self.0.stat(path) }
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if path.ends_with(UNREADABLE) { Err(io::ErrorKind::PermissionDenied.into()) } else { self.0.open(path) }
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.has_room()?;
        self.0.create(path, size).and_then(|file| self.growing(file, 0, size))
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let at = self.0.stat(path)?.size;
        self.0.append(path, size).and_then(|file| self.growing(file, at, size))
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.has_room()?;
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn cluster(&self) -> Option<u64> {
        Some(512)
    }
    fn space(&self) -> io::Result<Space> {
        Ok(Space { free: TOTAL.saturating_sub(used(self.0.root())), total: TOTAL })
    }
}
