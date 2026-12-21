//! A folder read off the screen thread, stopped at will.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use crate::period::SLOW_LISTING;
use crate::platform::{Entry, Fs};

/// Entries read that show the progress sooner.
const MANY_ENTRIES: usize = 500;

/// Entries read so far; a cancel stops the reading.
#[derive(Debug, Default)]
pub struct Progress {
    read: AtomicUsize,
    is_cancelled: AtomicBool,
}

impl Progress {
    pub fn read(&self) -> usize {
        self.read.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    /// Whether a listing begun at `started` shows progress at `now`.
    pub fn is_slow(&self, started: Instant, now: Instant) -> bool {
        now.saturating_duration_since(started) >= SLOW_LISTING || self.read() >= MANY_ENTRIES
    }
}

/// A folder to list, and how.
pub struct Request<'a> {
    pub folder: &'a str,
    /// Whether an entry is listed, such as a hidden one.
    pub keep: &'a dyn Fn(&Entry) -> bool,
    pub most: usize,
    /// Whether an entry name counts as a playable song.
    pub is_song: fn(&str) -> bool,
}

/// What a shallow listing found.
pub struct Listed {
    pub entries: Vec<Entry>,
    /// What ended the reading early.
    pub error: Option<io::Error>,
    /// Direct entries counted in the folder.
    pub direct_items: usize,
    /// Direct non-concealed playable audio files counted.
    pub direct_songs: usize,
    /// Whether any non-concealed child folder exists.
    pub has_subfolders: bool,
    /// Whether listing stopped at the cap.
    pub is_capped: bool,
}

/// Lists `request.folder` shallowly; stops early once cancelled.
pub fn list(fs: &dyn Fs, request: &Request, progress: &Progress) -> Listed {
    let mut entries = Vec::new();
    let mut direct_items = 0usize;
    let mut direct_songs = 0usize;
    let mut has_subfolders = false;
    let listed = fs.list(request.folder, &mut |entry| {
        if direct_items < request.most {
            direct_items += 1;
        }
        if !entry.is_concealed() {
            if entry.is_folder {
                has_subfolders = true;
            } else if (request.is_song)(&entry.name) {
                direct_songs += 1;
            }
        }
        if (request.keep)(&entry) {
            entries.push(entry);
            progress.read.store(entries.len(), Ordering::Relaxed);
        }
        entries.len() < request.most && !progress.is_cancelled()
    });
    let is_capped = entries.len() >= request.most || direct_items >= request.most;
    Listed { entries, error: listed.err(), direct_items, direct_songs, has_subfolders, is_capped }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use super::*;
    use crate::platform::{FileRead, FileWrite, Space};

    const MOST: usize = 2000;

    /// A folder of `count` entries; the first `dirs` are folders.
    #[derive(Default)]
    struct Folder {
        count: usize,
        dirs: usize,
        /// Cancels before handing out this entry.
        cancel_at: Option<(usize, Arc<Progress>)>,
        fail_at: Option<usize>,
        mtimes: AtomicUsize,
        child_lists: AtomicUsize,
    }

    fn unsupported<T>() -> io::Result<T> {
        Err(io::ErrorKind::Unsupported.into())
    }

    impl Fs for Folder {
        fn stat(&self, _: &str) -> io::Result<Entry> {
            unsupported()
        }
        fn mtime(&self, path: &str) -> Option<u64> {
            self.mtimes.fetch_add(1, Ordering::Relaxed);
            Some(path.len() as u64)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            if path != "/big" {
                self.child_lists.fetch_add(1, Ordering::Relaxed);
            }
            // Every folder inside holds three entries.
            let count = if path == "/big" { self.count } else { 3 };
            for i in 0..count {
                if let Some((at, progress)) = &self.cancel_at
                    && *at == i
                {
                    progress.cancel();
                }
                if self.fail_at == Some(i) {
                    return Err(io::ErrorKind::Other.into());
                }
                let entry = Entry {
                    name: format!("{i:04}"),
                    is_folder: i < self.dirs,
                    size: 1,
                    mtime: None,
                    is_hidden: i == 1,
                };
                if !each(entry) {
                    break;
                }
            }
            Ok(())
        }
        fn open(&self, _: &str) -> io::Result<Box<dyn FileRead>> {
            unsupported()
        }
        fn create(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            unsupported()
        }
        fn append(&self, _: &str, _: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            unsupported()
        }
        fn mkdir(&self, _: &str) -> io::Result<()> {
            unsupported()
        }
        fn remove_file(&self, _: &str) -> io::Result<()> {
            unsupported()
        }
        fn remove_dir(&self, _: &str) -> io::Result<()> {
            unsupported()
        }
        fn rename(&self, _: &str, _: &str) -> io::Result<()> {
            unsupported()
        }
        fn space(&self) -> io::Result<Space> {
            unsupported()
        }
    }

    fn all(_: &Entry) -> bool {
        true
    }

    fn no_song(_: &str) -> bool {
        false
    }

    fn request() -> Request<'static> {
        Request { folder: "/big", keep: &all, most: MOST, is_song: no_song }
    }

    #[test]
    fn a_cancel_stops_the_reading_midway() {
        let progress = Arc::new(Progress::default());
        let fs = Folder { count: 1500, cancel_at: Some((100, progress.clone())), ..Folder::default() };
        let listed = list(&fs, &request(), &progress);
        assert!(progress.is_cancelled() && listed.entries.len() == 101 && progress.read() == 101);
        assert!(listed.error.is_none());
    }

    #[test]
    fn small_folders_list_shallowly_without_blocking_on_inline_details() {
        let started = Instant::now();
        let progress = Progress::default();
        let fs = Folder { count: 5, dirs: 2, ..Folder::default() };
        let listed = list(&fs, &request(), &progress);
        assert_eq!(listed.entries.len(), 5);
        assert_eq!(listed.direct_items, 5);
        assert!(listed.has_subfolders && !listed.is_capped);
        assert!(listed.entries.iter().all(|entry| entry.mtime.is_none()));
        assert_eq!(fs.mtimes.load(Ordering::Relaxed), 0, "no inline mtime reads");
        assert_eq!(fs.child_lists.load(Ordering::Relaxed), 0, "no inline child folder reads");
        assert!(!progress.is_slow(started, started + SLOW_LISTING.saturating_sub(Duration::from_millis(1))));
    }

    #[test]
    fn larger_folders_also_leave_their_details_for_background_batches() {
        let fs = Folder { count: 30, ..Folder::default() };
        let listed = list(&fs, &request(), &Progress::default());
        assert_eq!(listed.entries.len(), 30);
        assert!(listed.entries.iter().all(|entry| entry.mtime.is_none()));
        assert_eq!(fs.mtimes.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn progress_shows_past_a_time_or_many_entries() {
        let started = Instant::now();
        let progress = Progress::default();
        progress.read.store(MANY_ENTRIES - 1, Ordering::Relaxed);
        assert!(!progress.is_slow(started, started + SLOW_LISTING.saturating_sub(Duration::from_millis(1))));
        assert!(progress.is_slow(started, started + SLOW_LISTING));
        progress.read.store(MANY_ENTRIES, Ordering::Relaxed);
        assert!(progress.is_slow(started, started));
    }

    #[test]
    fn hidden_entries_stay_out_and_the_most_holds() {
        let fs = Folder { count: 50, ..Folder::default() };
        let shown = |entry: &Entry| !entry.is_hidden;
        let progress = Progress::default();
        let listed = list(&fs, &Request { keep: &shown, most: 10, ..request() }, &progress);
        assert_eq!(listed.entries.len(), 10);
        assert!(listed.is_capped);
        assert!(listed.entries.iter().all(|entry| entry.name != "0001") && progress.read() == 10);
    }

    #[test]
    fn a_failure_keeps_what_was_read() {
        let fs = Folder { count: 100, fail_at: Some(40), ..Folder::default() };
        let listed = list(&fs, &request(), &Progress::default());
        assert_eq!((listed.entries.len(), listed.error.map(|error| error.kind())), (40, Some(io::ErrorKind::Other)));
    }
}
