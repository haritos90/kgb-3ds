//! A search's card: reads that stop once overtaken.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::failure::Failure;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// Raised once the screen wants another search.
#[derive(Clone, Default)]
pub struct Overtaken(Arc<AtomicBool>);

impl Overtaken {
    pub fn raise(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_raised(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    fn check(&self) -> io::Result<()> {
        if self.is_raised() { Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)) } else { Ok(()) }
    }
}

/// A file whose reads fail once the search is overtaken.
struct Stopping {
    file: Box<dyn FileRead>,
    overtaken: Overtaken,
}

impl FileRead for Stopping {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.overtaken.check()?;
        self.file.read_at(offset, buffer)
    }
}

/// The card as one search reads it; it writes nothing.
pub struct SearchFs {
    card: Arc<dyn Fs>,
    overtaken: Overtaken,
}

impl SearchFs {
    pub fn new(card: Arc<dyn Fs>, overtaken: Overtaken) -> SearchFs {
        SearchFs { card, overtaken }
    }
}

fn refused<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Fs for SearchFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.overtaken.check()?;
        self.card.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.overtaken.check()?;
        Ok(Box::new(Stopping { file: self.card.open(path)?, overtaken: self.overtaken.clone() }))
    }

    fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refused()
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refused()
    }

    fn mkdir(&self, _path: &str) -> io::Result<()> {
        refused()
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        refused()
    }

    fn remove_dir(&self, _path: &str) -> io::Result<()> {
        refused()
    }

    /// Passed on: it puts back a list set aside.
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.card.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        refused()
    }
}
