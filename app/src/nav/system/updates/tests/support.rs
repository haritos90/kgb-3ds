use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use server::platform::{Entry, FileRead, FileWrite, Fs, Media, Named, Space};
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};

use crate::tests::{Served, package, row, site, stand_in, table_signer, table_site};

/// Wraps `Fs` and counts every card read or stat.
pub(super) struct CountingFs {
    pub(super) inner: Arc<dyn Fs>,
    pub(super) reads: Arc<AtomicUsize>,
}

impl Fs for CountingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.space()
    }
}

/// Minimal title source for listing homebrew titles in tests.
pub(super) struct Installed(pub(super) Vec<Build>);

impl TitleSource for Installed {
    fn builds(&self) -> io::Result<Vec<Build>> {
        Ok(self.0.clone())
    }
    fn build(&self, id: u64, media: Media) -> Option<Build> {
        self.0.iter().copied().find(|build| build.id == id && build.media == media)
    }
    fn named(&self, _: &Build) -> io::Result<Named> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn details(&self, _: &Build) -> Details {
        Details::default()
    }
}

/// The table's row of an app that is not installed.
pub(super) fn other() -> String {
    row("Paddle", "v1.0.0", "", "%3DSX%/Paddle.3dsx")
}

/// Serves both KGB release `version` and the table of `rows`.
pub(super) fn full_site(version: &str, rows: &str) -> Served {
    let mut served = site(version, &package(), &stand_in());
    served.extend(table_site(rows, &table_signer()));
    served
}
