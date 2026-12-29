//! In-memory `Fs` stand-in with fault injection for catalog tests.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

#[derive(Default)]
struct State {
    dirs: BTreeSet<String>,
    files: BTreeMap<String, Vec<u8>>,
    virtual_sizes: BTreeMap<String, u64>,
    fail_write_suffix: Option<String>,
    fail_rename_to: Option<String>,
    fail_write_on_finish: bool,
    mtimes: BTreeMap<String, u64>,
    tick: u64,
}

/// Thread-safe in-memory SD card implementing `Fs` with FAT32 rename rules.
pub(super) struct MockFs {
    state: Arc<Mutex<State>>,
    reads: AtomicUsize,
    writes: AtomicUsize,
    removes: AtomicUsize,
}

impl MockFs {
    pub(super) fn new() -> MockFs {
        let mut state = State::default();
        state.dirs.insert("/".into());
        MockFs {
            state: Arc::new(Mutex::new(state)),
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
            removes: AtomicUsize::new(0),
        }
    }

    pub(super) fn seed_file(&self, path: &str, bytes: &[u8]) {
        let mut state = self.state.lock().unwrap();
        ensure_parents(&mut state.dirs, path);
        state.tick += 1;
        let tick = state.tick;
        state.files.insert(path.into(), bytes.to_vec());
        state.mtimes.insert(path.into(), tick);
    }

    pub(super) fn seed_oversized(&self, path: &str, reported_size: u64) {
        let mut state = self.state.lock().unwrap();
        ensure_parents(&mut state.dirs, path);
        state.virtual_sizes.insert(path.into(), reported_size);
    }

    pub(super) fn fail_writes_ending(&self, suffix: Option<&str>, on_finish: bool) {
        let mut state = self.state.lock().unwrap();
        state.fail_write_suffix = suffix.map(str::to_string);
        state.fail_write_on_finish = on_finish;
    }

    pub(super) fn fail_rename_to(&self, target: Option<&str>) {
        self.state.lock().unwrap().fail_rename_to = target.map(str::to_string);
    }

    pub(super) fn exists(&self, path: &str) -> bool {
        let state = self.state.lock().unwrap();
        state.files.contains_key(path) || state.dirs.contains(path) || state.virtual_sizes.contains_key(path)
    }

    pub(super) fn all_files(&self) -> Vec<String> {
        self.state.lock().unwrap().files.keys().cloned().collect()
    }

    pub(super) fn stat_size(&self, path: &str) -> usize {
        self.state.lock().unwrap().files.get(path).map_or(0, Vec::len)
    }

    pub(super) fn read_count(&self) -> usize {
        self.reads.load(Ordering::Relaxed)
    }

    pub(super) fn write_count(&self) -> usize {
        self.writes.load(Ordering::Relaxed)
    }

    pub(super) fn reset_counts(&self) {
        self.reads.store(0, Ordering::Relaxed);
        self.writes.store(0, Ordering::Relaxed);
        self.removes.store(0, Ordering::Relaxed);
    }
}

fn ensure_parents(dirs: &mut BTreeSet<String>, path: &str) {
    let mut cur = paths::parent(path);
    while cur != "/" {
        dirs.insert(cur.into());
        cur = paths::parent(cur);
    }
}

struct MockReader {
    data: Vec<u8>,
    reported_size: u64,
    is_virtual: bool,
}

impl FileRead for MockReader {
    fn size(&self) -> u64 {
        self.reported_size
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if self.is_virtual {
            return Err(io::Error::from(io::ErrorKind::OutOfMemory));
        }
        let start = usize::try_from(offset).unwrap_or(self.data.len());
        if start >= self.data.len() {
            return Ok(0);
        }
        let take = buffer.len().min(self.data.len() - start);
        buffer[..take].copy_from_slice(&self.data[start..start + take]);
        Ok(take)
    }
}

struct MockWriter {
    state: Arc<Mutex<State>>,
    path: String,
    fail_write: bool,
    fail_finish: bool,
}

impl FileWrite for MockWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        if self.fail_write {
            return Err(io::Error::from(io::ErrorKind::WriteZero));
        }
        let mut state = self.state.lock().unwrap();
        state.files.entry(self.path.clone()).or_default().extend_from_slice(buffer);
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        if self.fail_finish {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        }
        Ok(())
    }
}

impl Fs for MockFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let state = self.state.lock().unwrap();
        if state.dirs.contains(path) {
            return Ok(Entry {
                name: paths::name(path).into(),
                is_folder: true,
                size: 0,
                mtime: None,
                is_hidden: false,
            });
        }
        if let Some(&size) = state.virtual_sizes.get(path) {
            return Ok(Entry { name: paths::name(path).into(), is_folder: false, size, mtime: None, is_hidden: false });
        }
        if let Some(bytes) = state.files.get(path) {
            return Ok(Entry {
                name: paths::name(path).into(),
                is_folder: false,
                size: bytes.len() as u64,
                mtime: state.mtimes.get(path).copied(),
                is_hidden: false,
            });
        }
        Err(io::ErrorKind::NotFound.into())
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        let entries: Vec<Entry> = {
            let state = self.state.lock().unwrap();
            if !state.dirs.contains(path) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let mut found = Vec::new();
            for dir in &state.dirs {
                if dir != "/" && paths::parent(dir) == path {
                    found.push(Entry {
                        name: paths::name(dir).into(),
                        is_folder: true,
                        size: 0,
                        mtime: None,
                        is_hidden: false,
                    });
                }
            }
            for (file, bytes) in &state.files {
                if paths::parent(file) == path {
                    found.push(Entry {
                        name: paths::name(file).into(),
                        is_folder: false,
                        size: bytes.len() as u64,
                        mtime: state.mtimes.get(file).copied(),
                        is_hidden: false,
                    });
                }
            }
            found
        };
        for entry in entries {
            if !each(entry) {
                break;
            }
        }
        Ok(())
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let state = self.state.lock().unwrap();
        if let Some(&size) = state.virtual_sizes.get(path) {
            return Ok(Box::new(MockReader { data: Vec::new(), reported_size: size, is_virtual: true }));
        }
        let Some(bytes) = state.files.get(path) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        Ok(Box::new(MockReader { data: bytes.clone(), reported_size: bytes.len() as u64, is_virtual: false }))
    }

    fn create(&self, path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let (fail_write, fail_finish) = {
            let mut state = self.state.lock().unwrap();
            let parent = paths::parent(path);
            if !state.dirs.contains(parent) {
                return Err(io::ErrorKind::NotFound.into());
            }
            state.tick += 1;
            let tick = state.tick;
            state.files.insert(path.into(), Vec::new());
            state.mtimes.insert(path.into(), tick);
            let matches = state.fail_write_suffix.as_deref().is_some_and(|suffix| path.ends_with(suffix));
            (matches && !state.fail_write_on_finish, matches && state.fail_write_on_finish)
        };
        Ok(Box::new(MockWriter { state: Arc::clone(&self.state), path: path.into(), fail_write, fail_finish }))
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.dirs.contains(path) || state.files.contains_key(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let parent = paths::parent(path);
        if !state.dirs.contains(parent) {
            return Err(io::ErrorKind::NotFound.into());
        }
        state.dirs.insert(path.into());
        Ok(())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.removes.fetch_add(1, Ordering::Relaxed);
        let mut state = self.state.lock().unwrap();
        let removed_file = state.files.remove(path).is_some();
        let removed_virtual = state.virtual_sizes.remove(path).is_some();
        state.mtimes.remove(path);
        if removed_file || removed_virtual { Ok(()) } else { Err(io::ErrorKind::NotFound.into()) }
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if !state.dirs.remove(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let prefix = format!("{path}/");
        state.dirs.retain(|dir| !dir.starts_with(&prefix));
        state.files.retain(|file, _| !file.starts_with(&prefix));
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.fail_rename_to.as_deref() == Some(to) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        if state.files.contains_key(to) || state.dirs.contains(to) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let parent = paths::parent(to);
        if !state.dirs.contains(parent) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let Some(bytes) = state.files.remove(from) else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let mtime = state.mtimes.remove(from);
        state.files.insert(to.into(), bytes);
        if let Some(ts) = mtime {
            state.mtimes.insert(to.into(), ts);
        }
        Ok(())
    }

    fn space(&self) -> io::Result<Space> {
        Ok(Space { free: 64 << 20, total: 128 << 20 })
    }
}
