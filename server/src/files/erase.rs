//! Deleting: its cost, and steps that show progress.

use std::io;
use std::time::Duration;

use super::Weight;
use crate::paths;
use crate::period::LONG_DELETE;
use crate::platform::Fs;
use crate::pump;
use crate::state::{State, Transfer};

/// A big file shrinks this much per step shown.
pub const SHRINK_STEP_BYTES: u64 = 64 << 20;
/// Freeing a file or folder: entry and FAT update.
const ITEM_COST_MILLIS: u64 = 40;
/// Freeing a mebibyte of clusters.
const MEBIBYTE_COST_MILLIS: u64 = 5;
const MEBIBYTE_SHIFT: u32 = 20;

/// How long deleting `weight` takes on the card.
pub fn estimate(weight: Weight) -> Duration {
    let items = weight.items.saturating_mul(ITEM_COST_MILLIS);
    let sizes = (weight.bytes >> MEBIBYTE_SHIFT).saturating_mul(MEBIBYTE_COST_MILLIS);
    Duration::from_millis(items.saturating_add(sizes))
}

/// Whether deleting `weight` is worth a word first.
pub fn is_long(weight: Weight) -> bool {
    estimate(weight) >= LONG_DELETE
}

/// Whether big files make the job count bytes.
pub(super) fn counts_bytes(weight: Weight) -> bool {
    weight.bytes >= SHRINK_STEP_BYTES
}

/// What deleting one source removes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Source {
    /// Its folder counts among the items.
    pub weight: Weight,
    pub is_folder: bool,
}

/// What deleting each of `sources` removes.
pub(super) fn weigh_sources(fs: &dyn Fs, state: &State, sources: &[String], transfer: &Transfer) -> Vec<Source> {
    let source = |path: &String| {
        let dir = fs.stat(path).is_ok_and(|entry| entry.is_folder);
        let weight = super::weigh(fs, state, path, transfer) + Weight { bytes: 0, items: u64::from(dir) };
        Source { weight, is_folder: dir }
    };
    sources.iter().map(source).collect()
}

/// Deletes paths for one job, counting on its transfer.
pub(super) struct Eraser<'a> {
    pub transfer: &'a Transfer,
    counts_bytes: bool,
}

impl<'a> Eraser<'a> {
    pub fn new(transfer: &'a Transfer, weight: Weight) -> Eraser<'a> {
        Eraser { transfer, counts_bytes: counts_bytes(weight) }
    }

    pub fn is_counting_bytes(&self) -> bool {
        self.counts_bytes
    }

    /// The job's total, in the unit it counts.
    pub fn total(&self, weight: Weight) -> u64 {
        if self.counts_bytes { weight.bytes } else { weight.items }
    }

    /// Counts `weight` as done without erasing it.
    pub fn skip(&self, weight: Weight) {
        self.count_bytes(weight.bytes);
        (0..weight.items).for_each(|_| self.count_item());
    }

    /// Removes a file or folder; returns true for folders.
    pub fn erase(&mut self, fs: &dyn Fs, path: &str) -> io::Result<bool> {
        pump::stop_if_cancelled(self.transfer)?;
        let entry = fs.stat(path)?;
        if entry.is_folder {
            self.erase_folder(fs, path)?;
        } else {
            self.erase_file(fs, path, entry.size)?;
        }
        Ok(entry.is_folder)
    }

    fn erase_folder(&mut self, fs: &dyn Fs, path: &str) -> io::Result<()> {
        let mut names = Vec::new();
        fs.list(path, &mut |entry| {
            names.push(entry.name);
            true
        })?;
        names.iter().try_for_each(|name| self.erase(fs, &paths::join(path, name)).map(|_| ()))?;
        fs.remove_dir(path)?;
        self.count_item();
        Ok(())
    }

    /// Shrinks in steps, then removes the rest; a stop waits.
    fn erase_file(&mut self, fs: &dyn Fs, path: &str, size: u64) -> io::Result<()> {
        let mut left = size;
        while left > SHRINK_STEP_BYTES {
            match fs.shrink(path, left - SHRINK_STEP_BYTES) {
                Ok(()) => left -= SHRINK_STEP_BYTES,
                Err(error) if error.kind() == io::ErrorKind::Unsupported => break,
                Err(error) => return Err(error),
            }
            self.count_bytes(SHRINK_STEP_BYTES);
        }
        fs.remove_file(path)?;
        self.count_bytes(left);
        self.count_item();
        Ok(())
    }

    fn count_bytes(&self, bytes: u64) {
        if self.counts_bytes {
            self.transfer.add_done(bytes);
        }
    }

    fn count_item(&self) {
        self.transfer.item_done();
        if !self.counts_bytes {
            self.transfer.add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::config::Settings;
    use crate::files::{Job, begin, run, run_as};
    use crate::host::HostFs;
    use crate::platform::{Entry, FileRead, FileWrite, Space};
    use crate::state::{Finished, JobEnd, Reach, State};
    use crate::storage::OnClash;

    const BIG_BYTES: u64 = 200 << 20;

    fn card(name: &str) -> (PathBuf, HostFs, Arc<State>) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/erase-unit").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("games/deep")).unwrap();
        std::fs::File::create(root.join("games/big.cci")).unwrap().set_len(BIG_BYTES).unwrap();
        std::fs::write(root.join("games/deep/small.txt"), b"small").unwrap();
        (root.clone(), HostFs::new(&root).unwrap(), State::new(Settings::default()))
    }

    fn last(state: &State) -> String {
        state.with_log_since(0, |mut fresh| {
            fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
        })
    }

    fn ending(state: &State) -> Vec<JobEnd> {
        state
            .finished()
            .iter()
            .filter_map(|finished| if let Finished::Job(job) = finished { Some(job.end.clone()) } else { None })
            .collect()
    }

    /// A card that cancels after its first step.
    struct Stopping {
        inner: HostFs,
        transfer: Arc<Transfer>,
    }

    impl Fs for Stopping {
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
        fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
            self.inner.shrink(path, size)?;
            self.transfer.cancel();
            Ok(())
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
    fn small_deletes_are_quick_and_big_ones_are_long() {
        let one = |bytes: u64| Weight { bytes, items: 1 };
        assert!(!is_long(one(55 << 20)));
        assert!(is_long(one(870 << 20)));
        assert!(is_long(Weight { bytes: 0, items: 30 }));
        assert!(!is_long(Weight::default()));
        assert!(estimate(Weight { bytes: u64::MAX, items: u64::MAX }) > LONG_DELETE);
    }

    #[test]
    fn a_big_file_goes_in_steps_and_counts_every_byte() {
        let (root, fs, state) = card("steps");
        let active = begin(&state, Job::Delete, &["/games/big.cci".into()], Reach::Anywhere);
        let transfer = active.transfer.clone();
        run_as(active, &fs, &state, Job::Delete, &["/games/big.cci".into()], "", OnClash::Fail);
        assert!(!root.join("games/big.cci").exists());
        assert_eq!(transfer.done(), BIG_BYTES);
        assert_eq!(transfer.total(), BIG_BYTES);
        assert!(!transfer.counts_items());
        assert_eq!((transfer.items_done(), transfer.items_total()), (1, 1));
        assert!(!transfer.has_folders() && transfer.is_long());
        assert_eq!(ending(&state), [JobEnd::Done]);
    }

    #[test]
    fn a_stop_finishes_the_file_then_leaves_the_rest() {
        let (root, fs, state) = card("stop");
        let sources = ["/games/big.cci".to_string(), "/games/deep".to_string()];
        let active = begin(&state, Job::Delete, &sources, Reach::Anywhere);
        let fs = Stopping { inner: fs, transfer: active.transfer.clone() };
        run_as(active, &fs, &state, Job::Delete, &sources, "", OnClash::Fail);
        assert!(!root.join("games/big.cci").exists() && root.join("games/deep/small.txt").exists());
        assert_eq!(ending(&state), [JobEnd::Cancelled]);
        assert!(last(&state).ends_with("cancelled"), "{}", last(&state));
    }

    #[test]
    fn a_folder_goes_file_by_file_counting_items() {
        let (root, fs, state) = card("folder");
        std::fs::remove_file(root.join("games/big.cci")).unwrap();
        let active = begin(&state, Job::Delete, &["/games".into()], Reach::Anywhere);
        let transfer = active.transfer.clone();
        run_as(active, &fs, &state, Job::Delete, &["/games".into()], "", OnClash::Fail);
        assert!(!root.join("games").exists());
        assert!(transfer.counts_items());
        assert_eq!((transfer.done(), transfer.total()), (3, 3));
        assert_eq!(transfer.items_done(), 3);
        assert!(transfer.has_folders() && !transfer.is_long());
    }

    #[test]
    fn a_missing_source_fails_alone() {
        let (root, fs, state) = card("missing");
        run(&fs, &state, Job::Delete, &["/gone".into(), "/games/deep".into()], "", Reach::Anywhere);
        assert!(!root.join("games/deep").exists() && root.join("games/big.cci").exists());
        let [JobEnd::Failed(fault)] = &ending(&state)[..] else { panic!("one failed job") };
        assert_eq!(fault.failure, crate::failure::Failure::NotFound);
    }
}
