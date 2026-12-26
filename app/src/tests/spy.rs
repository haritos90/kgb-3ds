//! An `Fs` wrapper recording each call's operation, path and thread.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use server::lock::LockExt;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use ui::Label;
use ui::model::Table;

use super::Pause;
use crate::platform::{Fact, Fixed, Panels, Slow};

/// Placeholder slow readings for `Fake`.
pub(super) fn unread_slow() -> Slow {
    let cluster = Fact { label: Label::DiagSdCluster, value: String::new(), is_identifier: false };
    Slow {
        titles: String::new(),
        tickets: String::new(),
        cluster,
        storage: Table { head: Vec::new(), rows: Vec::new() },
    }
}

/// Placeholder fixed readings for `Fake`.
pub(super) fn unread_fixed() -> Fixed {
    let dash = |label, is_identifier| Fact { label, value: crate::language::UNKNOWN.into(), is_identifier };
    let kernel = vec![dash(Label::DiagKernelVersion, false), dash(Label::DiagInitialVersion, true)];
    let system = vec![dash(Label::DiagModel, false), dash(Label::DiagRegion, true)];
    let panels = Panels { upper: "", lower: "" };
    let (sound, made, mcu, pmic_vendor, battery_vendor) = Default::default();
    Fixed { kernel, system, panels, sound, made, mcu, pmic_vendor, battery_vendor }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsCall {
    pub op: &'static str,
    pub path: String,
    pub thread: ThreadId,
}

struct PauseHook {
    op: &'static str,
    path: String,
    hit: Arc<AtomicBool>,
    pause: Pause,
}

/// A new file that notes where each write starts.
struct SpyFile {
    inner: Box<dyn FileWrite>,
    at: usize,
    starts: Arc<Mutex<Vec<usize>>>,
}

impl FileWrite for SpyFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.starts.locked().push(self.at);
        self.at += bytes.len();
        self.inner.write(bytes)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.inner.sync()
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.inner.finish()
    }
}

pub struct SpyFs {
    inner: Arc<dyn Fs>,
    calls: Mutex<Vec<FsCall>>,
    starts: Arc<Mutex<Vec<usize>>>,
    pause: Mutex<Option<PauseHook>>,
    /// Lists without times, as the console does.
    pub hides_times: AtomicBool,
    /// Gives no time when asked, as a game card does.
    pub lacks_times: AtomicBool,
}

impl SpyFs {
    pub fn new(inner: Arc<dyn Fs>) -> Arc<SpyFs> {
        Arc::new(SpyFs {
            inner,
            calls: Mutex::default(),
            starts: Arc::default(),
            pause: Mutex::default(),
            hides_times: AtomicBool::new(false),
            lacks_times: AtomicBool::new(false),
        })
    }

    /// Calls matching `(op, path)` note a hit, then wait.
    pub fn pause_on(&self, op: &'static str, path: &str) -> (Arc<AtomicBool>, Pause) {
        let (hit, pause) = (Arc::new(AtomicBool::new(false)), Pause::default());
        *self.pause.locked() = Some(PauseHook { op, path: path.into(), hit: hit.clone(), pause: pause.clone() });
        (hit, pause)
    }

    pub fn clear(&self) {
        self.calls.locked().clear();
    }

    pub fn calls(&self) -> Vec<FsCall> {
        self.calls.locked().clone()
    }

    /// Where in its new file each write started.
    pub fn starts(&self) -> Vec<usize> {
        self.starts.locked().clone()
    }

    fn note(&self, op: &'static str, path: &str) {
        self.calls.locked().push(FsCall { op, path: path.into(), thread: std::thread::current().id() });
        let pause = {
            let hook = self.pause.locked();
            hook.as_ref().filter(|hook| hook.op == op && hook.path == path).map(|hook| {
                hook.hit.store(true, Ordering::Release);
                hook.pause.clone()
            })
        };
        if let Some(pause) = pause {
            pause.pass();
        }
    }
}

impl Fs for SpyFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.note("stat", path);
        self.inner.stat(path)
    }

    fn mtime(&self, path: &str) -> Option<u64> {
        self.stat(path).ok().and_then(|entry| entry.mtime).filter(|_| !self.lacks_times.load(Ordering::Relaxed))
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.note("list", path);
        let hides_times = self.hides_times.load(Ordering::Relaxed);
        self.inner.list(path, &mut |entry| each(if hides_times { Entry { mtime: None, ..entry } } else { entry }))
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.note("open", path);
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.note("create", path);
        let inner = self.inner.create(path, size)?;
        Ok(Box::new(SpyFile { inner, at: 0, starts: self.starts.clone() }))
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.note("append", path);
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.note("mkdir", path);
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.note("remove_file", path);
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.note("remove_dir", path);
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.note("rename", from);
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.note("space", "/");
        self.inner.space()
    }
}
