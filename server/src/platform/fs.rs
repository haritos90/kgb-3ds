//! Files on the card and what they report.

use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_folder: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: Option<u64>,
    /// Marked hidden on the card.
    pub is_hidden: bool,
}

impl Entry {
    /// Marked hidden on the card, or named from a dot.
    pub fn is_concealed(&self) -> bool {
        self.is_hidden || self.name.starts_with('.')
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

pub trait FileRead: Send {
    fn size(&self) -> u64;
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize>;
}

pub trait FileWrite: Send {
    /// Appends all of `buffer`, or may be called again.
    fn write(&mut self, buffer: &[u8]) -> io::Result<()>;
    /// Puts what was written on the card; stays open.
    fn sync(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    fn finish(self: Box<Self>) -> io::Result<()>;
}

/// Paths are absolute, normalized and relative to the SD root.
pub trait Fs: Send + Sync {
    fn stat(&self, path: &str) -> io::Result<Entry>;
    /// The modification time alone; none when unknown.
    fn mtime(&self, path: &str) -> Option<u64> {
        self.stat(path).ok().and_then(|entry| entry.mtime)
    }
    /// Stops early when `each` returns false.
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()>;
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>>;
    /// Creates or truncates; `size` preallocates, a drop trims the rest.
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>>;
    /// Writes after the current end; `size` preallocates like `create`.
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>>;
    fn mkdir(&self, path: &str) -> io::Result<()>;
    fn remove_file(&self, path: &str) -> io::Result<()>;
    /// Cuts a file to `size` bytes; may be unsupported.
    fn shrink(&self, _path: &str, _size: u64) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Recursive.
    fn remove_dir(&self, path: &str) -> io::Result<()>;
    /// Fails when `to` exists.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;
    fn space(&self) -> io::Result<Space>;
    /// Bytes per cluster; none when unknown.
    fn cluster(&self) -> Option<u64> {
        None
    }
    /// Where the console keeps its own titles; none when untold.
    fn titles_root(&self) -> Option<String> {
        None
    }
}
