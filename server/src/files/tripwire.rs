//! A host card stopping jobs as a named file appears.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::card;
use crate::host::HostFs;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::State;

pub(crate) struct Tripwire {
    pub inner: HostFs,
    pub state: Arc<State>,
    /// The name whose making cancels every job.
    pub at: &'static str,
}

impl Fs for Tripwire {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let made = self.inner.create(path, size)?;
        if paths::name(path) == self.at {
            self.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        }
        Ok(made)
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
        self.inner.space()
    }
}

/// A card operation a snag may catch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op<'a> {
    Stat(&'a str),
    List(&'a str),
    Open(&'a str),
    Create(&'a str),
    /// From, then to.
    Rename(&'a str, &'a str),
    /// A file or a folder.
    Remove(&'a str),
    Mkdir(&'a str),
    Space,
}

/// What a snag does to an operation it caught.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Every listed job is cancelled; the operation goes on.
    Cancel,
    /// The operation is refused.
    Fail,
    /// Its first path is removed, then the operation tried.
    Gone,
    /// The operation goes on, then its file loses its bytes.
    Empty,
    /// A new file stands at full size, unwritten; then refused.
    Cut,
}

/// What a snag does at each operation, if anything.
pub(crate) type Moment = Box<dyn Fn(Op) -> Option<Act> + Send + Sync>;

/// A host card that cancels or fails at chosen operations.
pub(crate) struct Snag {
    pub inner: HostFs,
    pub state: Arc<State>,
    pub at: Moment,
}

/// The power goes as `name` is written; nothing works after.
pub(crate) fn power_lost_at(name: &'static str) -> Moment {
    let is_off = AtomicBool::new(false);
    Box::new(move |op| {
        if is_off.load(Ordering::Relaxed) {
            return Some(Act::Fail);
        }
        let is_cut = matches!(op, Op::Create(path) if paths::name(path).contains(name));
        is_off.store(is_cut, Ordering::Relaxed);
        is_cut.then_some(Act::Cut)
    })
}

/// The power goes at the write numbered `at`, from nothing.
pub(crate) fn power_lost_at_write(at: usize) -> Moment {
    let writes = AtomicUsize::new(0);
    Box::new(move |op| {
        let is_write = matches!(op, Op::Create(_) | Op::Rename(..) | Op::Remove(_) | Op::Mkdir(_));
        let before = writes.fetch_add(usize::from(is_write), Ordering::Relaxed);
        let is_cut = is_write && before == at && matches!(op, Op::Create(_));
        (before + usize::from(is_write) > at).then_some(if is_cut { Act::Cut } else { Act::Fail })
    })
}

impl Snag {
    /// Acts on `op` before it runs; the caller empties.
    fn catch(&self, op: Op, path: &str) -> io::Result<Option<Act>> {
        match (self.at)(op) {
            Some(Act::Cancel) => {
                self.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
                Ok(None)
            }
            Some(Act::Fail) => Err(io::ErrorKind::PermissionDenied.into()),
            Some(Act::Gone) => card::remove(&self.inner, path).map(|()| None),
            act => Ok(act),
        }
    }
}

impl Fs for Snag {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.catch(Op::Stat(path), path)?;
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.catch(Op::List(path), path)?;
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let act = self.catch(Op::Open(path), path)?;
        let opened = self.inner.open(path)?;
        if act == Some(Act::Empty) {
            self.inner.shrink(path, 0)?;
        }
        Ok(opened)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let act = self.catch(Op::Create(path), path)?;
        let mut made = self.inner.create(path, size)?;
        if act == Some(Act::Cut) {
            made.write(&vec![0; size.unwrap_or_default() as usize])?;
            made.finish()?;
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(made)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.catch(Op::Mkdir(path), path)?;
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.catch(Op::Remove(path), path)?;
        self.inner.remove_file(path)
    }
    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.inner.shrink(path, size)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.catch(Op::Remove(path), path)?;
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.catch(Op::Rename(from, to), from)?;
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.catch(Op::Space, "/")?;
        self.inner.space()
    }
}
