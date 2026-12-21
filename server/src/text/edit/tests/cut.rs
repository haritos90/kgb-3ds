//! Saves cut at each change the card is asked for.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{OLD, PATH, card, read};
use crate::host::HostFs;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::{Reach, State};
use crate::text::edit::{Draft, Over, Saved, open, save};
use crate::undo;

const NEW: &str = "scale = 3\r\nfilter = smooth\r\nshow_fps = false\r\n";

/// How the chosen change fails.
#[derive(Clone, Copy, Debug)]
enum Cut {
    /// It alone fails, with this kind.
    Once(io::ErrorKind),
    /// It and every change after fail, as when power goes.
    Gone,
}

/// Counts changes asked of a card; fails the chosen one.
struct Counter {
    changes: AtomicUsize,
    cut: Option<(usize, Cut)>,
}

impl Counter {
    fn change(&self) -> io::Result<()> {
        let n = self.changes.fetch_add(1, Ordering::SeqCst) + 1;
        match self.cut {
            Some((at, Cut::Once(kind))) if n == at => Err(kind.into()),
            Some((at, Cut::Gone)) if n >= at => Err(io::ErrorKind::BrokenPipe.into()),
            _ => Ok(()),
        }
    }
}

struct Cutting {
    inner: HostFs,
    counter: Arc<Counter>,
}

/// A file being written; a cut write lands half.
struct Writing {
    inner: Box<dyn FileWrite>,
    counter: Arc<Counter>,
}

impl FileWrite for Writing {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.counter.change().or_else(|cut| self.inner.write(&buffer[..buffer.len() / 2]).and(Err(cut)))?;
        self.inner.write(buffer)
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.counter.change()?;
        self.inner.finish()
    }
}

impl Fs for Cutting {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn mtime(&self, path: &str) -> Option<u64> {
        self.inner.mtime(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.counter.change()?;
        Ok(Box::new(Writing { inner: self.inner.create(path, size)?, counter: self.counter.clone() }))
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.counter.change()?;
        Ok(Box::new(Writing { inner: self.inner.append(path, size)?, counter: self.counter.clone() }))
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.counter.change()?;
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.counter.change()?;
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.counter.change()?;
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.counter.change()?;
        self.inner.rename(from, to)
    }
    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.counter.change()?;
        self.inner.shrink(path, size)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
    fn cluster(&self) -> Option<u64> {
        self.inner.cluster()
    }
}

/// Every file under `folder` with its bytes.
fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.display().to_string(), std::fs::read(&path).unwrap()));
        }
    }
    found
}

/// A save over `OLD`, cut; the card, result and changes.
fn cut_save(name: &str, cut: Option<(usize, Cut)>) -> (std::path::PathBuf, Arc<State>, Result<Saved, String>, usize) {
    let (root, inner, state) = card(name, OLD);
    let counter = Arc::new(Counter { changes: AtomicUsize::new(0), cut });
    let fs = Cutting { inner, counter: counter.clone() };
    let opened = open(&fs, &state, PATH).unwrap();
    let draft = Draft { path: PATH, text: NEW, has_bom: false, seen: opened.seen, reach: Reach::Anywhere };
    let saved = save(&fs, &state, &draft, Over::Unchanged).map_err(|fault| format!("{fault:?}"));
    (root, state, saved, counter.changes.load(Ordering::SeqCst))
}

fn has_line(state: &State, part: &str) -> bool {
    let text = |line: &crate::state::Line| line.text(lang::Language::DEFAULT.locale());
    state.with_log_since(0, |mut fresh| fresh.lines.any(|line| text(line).contains(part)))
}

/// Changes a whole save asks of the card.
fn changes(name: &str) -> usize {
    let (_, _, saved, changes) = cut_save(name, None);
    assert!(matches!(saved, Ok(Saved::Done { undo: Some(_), .. })), "{saved:?}");
    assert!(changes >= 4, "{changes}");
    changes
}

#[test]
fn a_failed_change_leaves_the_old_file_or_the_new_one_whole() {
    let kinds = [io::ErrorKind::StorageFull, io::ErrorKind::PermissionDenied, io::ErrorKind::ReadOnlyFilesystem];
    for at in 1..=changes("cut-once") {
        for kind in kinds {
            let name = format!("cut-once-{at}-{kind:?}");
            let (root, state, saved, _) = cut_save(&name, Some((at, Cut::Once(kind))));
            let now = read(&root, PATH);
            match &saved {
                Ok(Saved::Done { undo: Some(id), .. }) => {
                    assert_eq!(now, NEW.as_bytes(), "{name}");
                    undo::restore(&HostFs::new(&root).unwrap(), &state, *id).unwrap();
                    assert_eq!(read(&root, PATH), OLD, "{name}: not undone");
                }
                Ok(Saved::Done { undo: None, .. }) => {
                    assert_eq!(now, NEW.as_bytes(), "{name}");
                    let is_kept = files(&root).iter().any(|(_, found)| found == OLD);
                    assert!(is_kept || has_line(&state, "for undo:"), "{name}: dropped without a word");
                }
                Ok(Saved::Changed { .. }) => panic!("{name}: changed"),
                Err(_) => assert_eq!(now, OLD, "{name}: {saved:?}"),
            }
            let part = card::part_path(PATH);
            assert!(!root.join(&part[1..]).exists(), "{name}: the part file is left");
        }
    }
}

#[test]
fn power_lost_at_any_change_loses_neither_version() {
    for at in 1..=changes("cut-gone") {
        let name = format!("cut-gone-{at}");
        let (root, _, saved, _) = cut_save(&name, Some((at, Cut::Gone)));
        let all = files(&root);
        let holds = |bytes: &[u8]| all.iter().any(|(_, found)| found == bytes);
        let at_path = root.join(&PATH[1..]);
        if at_path.exists() {
            let now = read(&root, PATH);
            assert!(now == OLD || now == NEW.as_bytes(), "{name}: half written: {now:?}");
        } else {
            assert!(holds(NEW.as_bytes()), "{name}: the new version is lost");
        }
        assert!(holds(OLD), "{name}: the old version is lost; {saved:?}");
    }
}
