use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use super::super::*;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

struct CallingThreadGuard {
    inner: HostFs,
    blocked: ThreadId,
    calls: Arc<AtomicUsize>,
}

impl CallingThreadGuard {
    fn check(&self, op: &str) {
        self.calls.fetch_add(1, Ordering::Relaxed);
        assert_ne!(thread::current().id(), self.blocked, "sync Fs::{op} on calling thread");
    }
}

impl Fs for CallingThreadGuard {
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.check("list");
        self.inner.list(path, each)
    }

    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.check("stat");
        self.inner.stat(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.check("open");
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.check("create");
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.check("append");
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.check("mkdir");
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.check("remove_file");
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.check("remove_dir");
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.check("rename");
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.check("space");
        self.inner.space()
    }
}

fn fresh(name: &str) -> io::Result<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root)?;
    Ok(root)
}

#[test]
fn start_trusting_makes_zero_fs_calls_when_threads_are_full() {
    let root = fresh("start-no-fs").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let fs: Arc<dyn Fs> = Arc::new(CallingThreadGuard {
        inner: HostFs::new(&root).unwrap(),
        blocked: thread::current().id(),
        calls: calls.clone(),
    });
    let mut system = HostSystem::default();
    system.has_no_threads = true;
    let state = State::new(Settings::default());
    let installer = Installer::start_trusting(Arc::new(system), fs, state, RELEASE_KEY).unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    installer.stop();
}

#[test]
fn start_trusting_creates_folders_and_cleans_leftovers_off_thread() {
    let root = fresh("start-off-thread").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let fs: Arc<dyn Fs> = Arc::new(CallingThreadGuard {
        inner: HostFs::new(&root).unwrap(),
        blocked: thread::current().id(),
        calls: calls.clone(),
    });
    let state = State::new(Settings::default());
    let installer = Installer::start_trusting(Arc::new(HostSystem::default()), fs, state, RELEASE_KEY).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !root.join("3ds/kgb/queue").is_dir() {
        assert!(Instant::now() < deadline, "install folders were never created");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(calls.load(Ordering::Relaxed) > 0);
    installer.stop();

    let root = fresh("start-leftovers-off-thread").unwrap();
    std::fs::create_dir_all(root.join("3ds/kgb/queue")).unwrap();
    std::fs::write(root.join("3ds/kgb/queue/old.cia"), b"stale").unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let fs: Arc<dyn Fs> =
        Arc::new(CallingThreadGuard { inner: HostFs::new(&root).unwrap(), blocked: thread::current().id(), calls });
    let state = State::new(Settings::default());
    let installer = Installer::start_trusting(Arc::new(HostSystem::default()), fs, state.clone(), RELEASE_KEY).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while root.join("3ds/kgb/queue/old.cia").exists() || state.log_len() == 0 {
        assert!(Instant::now() < deadline, "leftover spool was never removed");
        thread::sleep(Duration::from_millis(5));
    }
    installer.stop();
}

struct FailFirstMkdir {
    inner: HostFs,
    fail: AtomicBool,
}

impl Fs for FailFirstMkdir {
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        if self.fail.swap(false, Ordering::AcqRel) {
            return Err(io::Error::other("transient"));
        }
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

#[test]
fn prepare_retries_after_a_transient_folder_error() {
    let root = fresh("prepare-retry").unwrap();
    let fs: Arc<dyn Fs> = Arc::new(FailFirstMkdir { inner: HostFs::new(&root).unwrap(), fail: AtomicBool::new(true) });
    let mut system = HostSystem::default();
    system.has_no_threads = true;
    let state = State::new(Settings::default());
    let installer = Installer::start_trusting(Arc::new(system), fs, state, RELEASE_KEY).unwrap();
    installer.prepare();
    assert!(!*installer.is_prepared.locked());
    assert!(!root.join("3ds/kgb/queue").is_dir());
    installer.prepare();
    assert!(*installer.is_prepared.locked());
    assert!(root.join("3ds/kgb/queue").is_dir());
    installer.stop();
}
