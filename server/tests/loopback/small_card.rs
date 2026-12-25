//! A card with little room, full like a real one.

use std::path::{Path, PathBuf};
use std::{fs, io};

use server::host::{HostFs, held};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

use crate::fixture::wait_until;

/// A file of this name lists, but does not open.
pub const UNREADABLE: &str = "unreadable.bin";

/// Nothing says what is at this name.
pub const UNKNOWN: &str = "unknown";

/// With this file, the next folder to go waits.
pub const HOLD: &str = "hold";
/// Its name from then on; removing it lets go.
pub const HELD: &str = "held";

/// A card of `TOTAL` bytes whose files take whole clusters.
pub struct Clustered<const TOTAL: u64, const CLUSTER: u64>(pub HostFs);

/// One with clusters so small that few tests notice.
pub type SmallCard<const TOTAL: u64> = Clustered<TOTAL, SMALL_CLUSTER>;

pub const SMALL_CLUSTER: u64 = 512;
/// The cluster of a large card.
pub const LARGE_CLUSTER: u64 = 32 << 10;

/// Bytes a small card's files under `path` hold.
pub fn used(path: &Path) -> u64 {
    held(path, SMALL_CLUSTER)
}

/// Clusters of the app's own lists that no test counts.
const OWN_LISTS: u64 = 2;

/// A file that cannot grow past the card.
struct Growing {
    inner: Box<dyn FileWrite>,
    root: PathBuf,
    total: u64,
    cluster: u64,
    at: u64,
    /// Bytes the card holds for it.
    held: u64,
}

fn refuse_past(root: &Path, more: u64, (total, cluster): (u64, u64)) -> io::Result<()> {
    if held(root, cluster) + more > total + OWN_LISTS * cluster {
        Err(io::ErrorKind::StorageFull.into())
    } else {
        Ok(())
    }
}

impl FileWrite for Growing {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let end = self.at + buffer.len() as u64;
        if end > self.held {
            let whole = |size: u64| size.next_multiple_of(self.cluster);
            refuse_past(&self.root, whole(end) - whole(self.held), (self.total, self.cluster))?;
        }
        self.inner.write(buffer)?;
        (self.at, self.held) = (end, self.held.max(end));
        Ok(())
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.inner.finish()
    }
}

impl<const TOTAL: u64, const CLUSTER: u64> Clustered<TOTAL, CLUSTER> {
    pub fn new(fs: HostFs) -> Self {
        Self(fs)
    }

    /// Refuses new files and folders once the card is full.
    fn has_room(&self) -> io::Result<()> {
        if held(self.0.root(), CLUSTER) >= TOTAL { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }

    fn growing(&self, inner: Box<dyn FileWrite>, at: u64, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        refuse_past(self.0.root(), 0, (TOTAL, CLUSTER))?;
        let (root, held) = (self.0.root().to_path_buf(), size.unwrap_or(at));
        Ok(Box::new(Growing { inner, root, total: TOTAL, cluster: CLUSTER, at, held }))
    }
}

impl<const TOTAL: u64, const CLUSTER: u64> Fs for Clustered<TOTAL, CLUSTER> {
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
        let held = self.0.root().join(HELD);
        if fs::rename(self.0.root().join(HOLD), &held).is_ok() {
            wait_until(|| !held.exists());
        }
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn cluster(&self) -> Option<u64> {
        Some(CLUSTER)
    }
    fn space(&self) -> io::Result<Space> {
        Ok(Space { free: TOTAL.saturating_sub(held(self.0.root(), CLUSTER)), total: TOTAL })
    }
}
