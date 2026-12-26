//! Panics if armed main-thread code touches card or console I/O.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, ThreadId};

use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// Tracks the main thread and panics on armed blocking calls.
#[derive(Clone)]
pub struct MainThreadGuard {
    main: ThreadId,
    armed: Arc<AtomicBool>,
}

impl Default for MainThreadGuard {
    fn default() -> MainThreadGuard {
        MainThreadGuard::new()
    }
}

impl MainThreadGuard {
    /// Captures the current thread as the guarded main UI thread.
    pub fn new() -> MainThreadGuard {
        MainThreadGuard { main: thread::current().id(), armed: Arc::new(AtomicBool::new(false)) }
    }

    /// Arms main-thread checks after startup finishes.
    pub fn arm(&self) {
        self.armed.store(true, Ordering::Release);
    }

    /// Disarms checks before teardown or shutdown assertions.
    pub fn disarm(&self) {
        self.armed.store(false, Ordering::Release);
    }

    /// Panics when called on the main thread while armed.
    pub fn check(&self, what: &str) {
        assert!(
            !(self.armed.load(Ordering::Acquire) && thread::current().id() == self.main),
            "blocking call on main UI thread: {what}"
        );
    }
}

struct GuardedRead {
    inner: Box<dyn FileRead>,
    guard: MainThreadGuard,
    path: String,
}

impl FileRead for GuardedRead {
    fn size(&self) -> u64 {
        self.guard.check(&format!("FileRead::size({})", self.path));
        self.inner.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.guard.check(&format!("FileRead::read_at({})", self.path));
        self.inner.read_at(offset, buffer)
    }
}

struct GuardedWrite {
    inner: Box<dyn FileWrite>,
    guard: MainThreadGuard,
    path: String,
}

impl FileWrite for GuardedWrite {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.guard.check(&format!("FileWrite::write({})", self.path));
        self.inner.write(buffer)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.guard.check(&format!("FileWrite::sync({})", self.path));
        self.inner.sync()
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.guard.check(&format!("FileWrite::finish({})", self.path));
        self.inner.finish()
    }
}

/// Adapts a shared `Arc<dyn Fs>` to the `Fs` trait.
pub struct SharedFs(pub Arc<dyn Fs>);

impl Fs for SharedFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }

    fn mtime(&self, path: &str) -> Option<u64> {
        self.0.mtime(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }

    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.0.shrink(path, size)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }

    fn cluster(&self) -> Option<u64> {
        self.0.cluster()
    }

    fn titles_root(&self) -> Option<String> {
        self.0.titles_root()
    }
}

/// Filesystem wrapper panicking on armed main-thread calls.
pub struct GuardedFs<F: Fs> {
    inner: F,
    guard: MainThreadGuard,
}

impl<F: Fs> GuardedFs<F> {
    pub fn new(inner: F, guard: MainThreadGuard) -> GuardedFs<F> {
        GuardedFs { inner, guard }
    }
}

impl GuardedFs<SharedFs> {
    /// Wraps an existing shared filesystem with `guard`.
    pub fn wrapping(inner: Arc<dyn Fs>, guard: MainThreadGuard) -> Arc<dyn Fs> {
        Arc::new(GuardedFs::new(SharedFs(inner), guard))
    }
}

impl<F: Fs> Fs for GuardedFs<F> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.guard.check(&format!("Fs::stat({path})"));
        self.inner.stat(path)
    }

    fn mtime(&self, path: &str) -> Option<u64> {
        self.guard.check(&format!("Fs::mtime({path})"));
        self.inner.mtime(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.guard.check(&format!("Fs::list({path})"));
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.guard.check(&format!("Fs::open({path})"));
        let inner = self.inner.open(path)?;
        Ok(Box::new(GuardedRead { inner, guard: self.guard.clone(), path: path.to_string() }))
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.guard.check(&format!("Fs::create({path})"));
        let inner = self.inner.create(path, size)?;
        Ok(Box::new(GuardedWrite { inner, guard: self.guard.clone(), path: path.to_string() }))
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.guard.check(&format!("Fs::append({path})"));
        let inner = self.inner.append(path, size)?;
        Ok(Box::new(GuardedWrite { inner, guard: self.guard.clone(), path: path.to_string() }))
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.guard.check(&format!("Fs::mkdir({path})"));
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.guard.check(&format!("Fs::remove_file({path})"));
        self.inner.remove_file(path)
    }

    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.guard.check(&format!("Fs::shrink({path})"));
        self.inner.shrink(path, size)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.guard.check(&format!("Fs::remove_dir({path})"));
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.guard.check(&format!("Fs::rename({from} -> {to})"));
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.guard.check("Fs::space()");
        self.inner.space()
    }

    fn cluster(&self) -> Option<u64> {
        self.guard.check("Fs::cluster()");
        self.inner.cluster()
    }

    fn titles_root(&self) -> Option<String> {
        self.guard.check("Fs::titles_root()");
        self.inner.titles_root()
    }
}
