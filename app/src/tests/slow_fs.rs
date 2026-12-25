//! A card wrapper whose slow calls pause on demand.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use server::lock::LockExt;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};

use super::{Held, Pause, is_silent};

/// What a test does as a worker calls.
type Watch = Box<dyn Fn() + Send + Sync>;

/// A latch tests close to hold worker calls.
pub struct Gate {
    watch: Mutex<Option<Watch>>,
    calls: AtomicUsize,
    pause: Pause,
    held: Mutex<Option<Held>>,
}

impl Gate {
    /// Starts open so setup runs without waiting.
    pub fn open() -> Gate {
        Gate { watch: Mutex::default(), calls: AtomicUsize::new(0), pause: Pause::default(), held: Mutex::default() }
    }

    /// Runs `watch` at each call from now on.
    pub fn watch(&self, watch: impl Fn() + Send + Sync + 'static) {
        *self.watch.locked() = Some(Box::new(watch));
    }

    /// Holds future callers until `release`.
    pub fn close(&self) {
        self.held.locked().get_or_insert_with(|| self.pause.hold());
    }

    /// Lets waiting and future callers proceed.
    pub fn release(&self) {
        let held = self.held.locked().take();
        drop(held);
    }

    /// Whether `wait` neither returns nor calls until this opens.
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    pub fn holds(&self, wait: impl FnOnce()) -> bool {
        let (sender, signs) = mpsc::channel();
        let returned = sender.clone();
        self.watch(move || _ = sender.send(()));
        thread::scope(|scope| {
            let opener = scope.spawn(move || {
                let is_held = is_silent(&signs);
                self.release();
                is_held
            });
            wait();
            // The opener may have heard enough.
            returned.send(()).ok();
            opener.join().unwrap()
        })
    }

    /// Counts a call and waits while closed.
    pub fn pass(&self) {
        self.calls.fetch_add(1, Ordering::AcqRel);
        if let Some(watch) = self.watch.locked().as_ref() {
            watch();
        }
        self.pause.pass();
    }

    /// Number of calls that have reached this gate.
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

/// Card wrapper that can hold space, open, write, remove.
pub struct SlowFs {
    inner: Arc<dyn Fs>,
    pub space_gate: Gate,
    pub space_value: Mutex<Option<io::Result<Space>>>,
    pub open_gate: Gate,
    pub write_gate: Gate,
    pub remove_gate: Gate,
    /// The file that cannot be opened, if one.
    pub broken: Mutex<Option<&'static str>>,
    /// Calls the card refuses: `create`, `remove_file`.
    pub refused: Mutex<Vec<&'static str>>,
}

impl SlowFs {
    pub fn new(inner: Arc<dyn Fs>) -> Arc<SlowFs> {
        Arc::new(SlowFs {
            inner,
            space_gate: Gate::open(),
            space_value: Mutex::new(None),
            open_gate: Gate::open(),
            write_gate: Gate::open(),
            remove_gate: Gate::open(),
            broken: Mutex::default(),
            refused: Mutex::default(),
        })
    }

    pub fn set_space(&self, value: Space) {
        *self.space_value.locked() = Some(Ok(value));
    }

    fn refuse(&self, call: &str) -> io::Result<()> {
        if self.refused.locked().contains(&call) { Err(io::ErrorKind::StorageFull.into()) } else { Ok(()) }
    }
}

impl Fs for SlowFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.open_gate.pass();
        if *self.broken.locked() == Some(path) {
            return Err(io::Error::other("card error"));
        }
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.write_gate.pass();
        self.refuse("create")?;
        self.inner.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.remove_gate.pass();
        self.refuse("remove_file")?;
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.space_gate.pass();
        let scripted = self.space_value.locked().as_ref().map(|res| match res {
            Ok(space) => Ok(*space),
            Err(error) => Err(io::Error::new(error.kind(), error.to_string())),
        });
        scripted.unwrap_or_else(|| self.inner.space())
    }
}
