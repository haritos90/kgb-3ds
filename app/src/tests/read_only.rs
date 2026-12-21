//! A card that reads but refuses every change.

use std::io;
use std::sync::Arc;

use server::host::HostFs;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

use super::bench::root;

/// A card that reads but refuses every change.
pub struct ReadOnly(pub HostFs);

fn refused<T>() -> io::Result<T> {
    Err(io::ErrorKind::PermissionDenied.into())
}

impl Fs for ReadOnly {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refused()
    }
    fn append(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refused()
    }
    fn mkdir(&self, _: &str) -> io::Result<()> {
        refused()
    }
    fn remove_file(&self, _: &str) -> io::Result<()> {
        refused()
    }
    fn remove_dir(&self, _: &str) -> io::Result<()> {
        refused()
    }
    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        refused()
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

impl ReadOnly {
    /// The card `name` left by `card`, refusing changes now.
    pub fn card(name: &str) -> Arc<dyn Fs> {
        Arc::new(ReadOnly(HostFs::new(root(name)).unwrap()))
    }
}
