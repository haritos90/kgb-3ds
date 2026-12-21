use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::scan::{ScanBounds, scan_bounded};
use super::super::*;
use super::progressive::CountingFs;
use super::{card, control, tagged_wav};
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

struct FailListFs {
    inner: HostFs,
    fail_path: String,
}

impl Fs for FailListFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if path == self.fail_path {
            return Err(io::Error::other("simulated read error"));
        }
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
fn clean_walk_prunes_deleted_songs_and_skips_pruning_on_errors_or_caps() {
    let fs = CountingFs::new("library-prune-clean");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    crate::card::ensure_dirs(&fs, "/other").unwrap();
    crate::card::write_whole(&fs, "/music/keep.wav", &tagged_wav("Keep", "Ada", "Dawn", Some(1))).unwrap();
    crate::card::write_whole(&fs, "/music/gone.wav", &tagged_wav("Gone", "Ghost", "Mist", Some(1))).unwrap();
    crate::card::write_whole(&fs, "/other/stay.wav", &tagged_wav("Stay", "Out", "Side", Some(1))).unwrap();

    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    assert_eq!(scan(&fs, "/music", &cache, &control(&cancel, None, None, &|| {})).songs.len(), 2);
    assert_eq!(scan(&fs, "/other", &cache, &control(&cancel, None, None, &|| {})).songs.len(), 1);
    assert!(cache.peek("/music/gone.wav").is_some());

    // Delete externally and rescan cleanly; deleted entry is pruned.
    fs.remove_file("/music/gone.wav").unwrap();
    let saves_before = fs.saves.load(Ordering::Relaxed);
    let rescanned = scan(&fs, "/music", &cache, &control(&cancel, None, None, &|| {}));
    assert_eq!(rescanned.songs.len(), 1);
    assert!(cache.peek("/music/gone.wav").is_none(), "deleted song pruned from RAM");
    assert!(cache.peek("/other/stay.wav").is_some(), "out-of-root song kept");
    assert!(fs.saves.load(Ordering::Relaxed) > saves_before, "pruned cache saved to SD");
    assert_eq!(seed_from_cache("/music", &cache).unwrap().songs.len(), 1);

    // Reloading persisted cache never resurrects pruned songs.
    let reloaded = SongCache::default();
    reloaded.load(&fs);
    assert!(reloaded.peek("/music/gone.wav").is_none());
    assert_eq!(seed_from_cache("/music", &reloaded).unwrap().songs.len(), 1);

    // Failed folder read skips pruning so entries survive transient errors.
    let fail_fs = FailListFs { inner: card("library-prune-failed"), fail_path: "/music/Broken".into() };
    crate::card::ensure_dirs(&fail_fs, "/music/Broken").unwrap();
    crate::card::write_whole(&fail_fs, "/music/keep.wav", &tagged_wav("Keep", "Ada", "Dawn", Some(1))).unwrap();
    let keep_cache = SongCache::default();
    keep_cache.load(&fail_fs);
    let fmt = Format { codec: crate::music::Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(8_000) };
    let tags = Tags { title: "Ghost".into(), artist: "Ghost".into(), ..Tags::default() };
    keep_cache.put("/music/Broken/old.wav".into(), 100, 1, Cached::Song { tags: tags.clone(), format: fmt });
    assert_eq!(scan(&fail_fs, "/music", &keep_cache, &control(&cancel, None, None, &|| {})).songs.len(), 1);
    assert!(keep_cache.peek("/music/Broken/old.wav").is_some(), "read error kept cache entries");

    // Capped walk also skips pruning.
    let capped_bounds = ScanBounds { tracks: 1, ..ScanBounds::DEFAULT };
    let cap_fs = card("library-prune-capped");
    crate::card::ensure_dirs(&cap_fs, "/music").unwrap();
    crate::card::write_whole(&cap_fs, "/music/a.wav", &tagged_wav("A", "Ada", "Dawn", Some(1))).unwrap();
    crate::card::write_whole(&cap_fs, "/music/b.wav", &tagged_wav("B", "Bea", "Noon", Some(2))).unwrap();
    let cap_cache = SongCache::default();
    cap_cache.load(&cap_fs);
    cap_cache.put("/music/missing.wav".into(), 100, 1, Cached::Song { tags, format: fmt });
    let capped = scan_bounded(&cap_fs, "/music", &cap_cache, &control(&cancel, None, None, &|| {}), capped_bounds);
    assert!(capped.is_capped);
    assert!(cap_cache.peek("/music/missing.wav").is_some(), "capped walk skipped pruning");
}

#[test]
fn phase_one_publishes_cleared_or_partial_snapshot_before_phase_two_probing() {
    let fmt = Format { codec: crate::music::Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(8_000) };

    // Case 1: deleted seed clears after Phase 1 before probing.
    let fs = CountingFs::new("library-phase1-clear-seed");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    crate::card::write_whole(&fs, "/music/new.wav", &tagged_wav("Fresh", "Nova", "Rise", Some(1))).unwrap();
    let cache = SongCache::default();
    cache.load(&fs);
    let stale_tags = Tags { title: "Old".into(), artist: "Gone".into(), ..Tags::default() };
    cache.put("/music/deleted.wav".into(), 100, 1, Cached::Song { tags: stale_tags, format: fmt });

    let cancel = AtomicBool::new(false);
    let progress = LibraryProgress::default();
    let reading_snapshots = Mutex::new(Vec::<(usize, usize, usize)>::new());
    let on_progress = || {
        if progress.phase() == ScanPhase::Reading
            && let Some((_, idx)) = progress.try_take_snapshot()
        {
            reading_snapshots.locked().push((fs.opens.load(Ordering::Relaxed), progress.indexed(), idx.songs.len()));
        }
    };
    let ctrl = ScanControl {
        cancel: &cancel,
        progress: Some(&progress),
        dirs: None,
        audio_active: None,
        give_way: &|| {},
        on_progress: &on_progress,
        is_closing: &|| false,
    };
    let done = scan(&fs, "/music", &cache, &ctrl);
    assert_eq!(done.songs.len(), 1);
    let seen = reading_snapshots.locked().clone();
    assert_eq!(seen.first().copied(), Some((0, 0, 0)), "stale seed cleared before first open: {seen:?}");

    // Case 2: cold scan publishes empty Phase 1 snapshot.
    let cold_fs = CountingFs::new("library-phase1-clear-unseeded");
    crate::card::ensure_dirs(&cold_fs, "/music").unwrap();
    crate::card::write_whole(&cold_fs, "/music/new.wav", &tagged_wav("Fresh", "Nova", "Rise", Some(1))).unwrap();
    let cold_cache = SongCache::default();
    let cold_progress = LibraryProgress::default();
    let cold_seen = Mutex::new(Vec::<(usize, usize, u32)>::new());
    let cold_on_progress = || {
        if cold_progress.phase() == ScanPhase::Reading
            && let Some((rev, idx)) = cold_progress.try_take_snapshot()
        {
            cold_seen.locked().push((cold_fs.opens.load(Ordering::Relaxed), idx.songs.len(), rev));
        }
    };
    let cold_ctrl = ScanControl {
        cancel: &cancel,
        progress: Some(&cold_progress),
        dirs: None,
        audio_active: None,
        give_way: &|| {},
        on_progress: &cold_on_progress,
        is_closing: &|| false,
    };
    assert_eq!(scan(&cold_fs, "/music", &cold_cache, &cold_ctrl).songs.len(), 1);
    let cold_events = cold_seen.locked().clone();
    assert_eq!(cold_events.first().copied(), Some((0, 0, 1)), "unseeded Phase 1 cleared stale UI: {cold_events:?}");

    // Case 3: partial cache publishes hydrated songs before probing.
    let part_fs = CountingFs::new("library-phase1-partial");
    crate::card::ensure_dirs(&part_fs, "/music").unwrap();
    crate::card::write_whole(&part_fs, "/music/c1.wav", &tagged_wav("Cached1", "Ada", "Dawn", Some(1))).unwrap();
    crate::card::write_whole(&part_fs, "/music/c2.wav", &tagged_wav("Cached2", "Bea", "Noon", Some(2))).unwrap();
    let part_cache = SongCache::default();
    assert_eq!(scan(&part_fs, "/music", &part_cache, &control(&cancel, None, None, &|| {})).songs.len(), 2);
    crate::card::write_whole(&part_fs, "/music/u1.wav", &tagged_wav("New1", "Cid", "Dusk", Some(3))).unwrap();
    crate::card::write_whole(&part_fs, "/music/u2.wav", &tagged_wav("New2", "Dee", "Eve", Some(4))).unwrap();
    let opens_base = part_fs.opens.load(Ordering::Relaxed);
    let part_progress = LibraryProgress::default();
    let pre_probe_snapshot = Mutex::new(None::<(usize, usize)>);
    let part_on_progress = || {
        if part_progress.phase() == ScanPhase::Reading
            && part_fs.opens.load(Ordering::Relaxed) == opens_base
            && let Some((_, idx)) = part_progress.try_take_snapshot()
        {
            *pre_probe_snapshot.locked() = Some((part_progress.indexed(), idx.songs.len()));
        }
    };
    let part_ctrl = ScanControl {
        cancel: &cancel,
        progress: Some(&part_progress),
        dirs: None,
        audio_active: None,
        give_way: &|| {},
        on_progress: &part_on_progress,
        is_closing: &|| false,
    };
    let full = scan(&part_fs, "/music", &part_cache, &part_ctrl);
    assert_eq!(full.songs.len(), 4);
    assert_eq!(part_fs.opens.load(Ordering::Relaxed) - opens_base, 2, "only uncached files opened");
    assert_eq!(
        *pre_probe_snapshot.locked(),
        Some((2, 2)),
        "hydrated cached snapshot published before Phase 2 opened uncached files"
    );
}

#[test]
fn mid_scan_cancel_while_playing_skips_sd_cache_save() {
    let fs = CountingFs::new("library-cancel-while-playing");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    for index in 0..6u32 {
        let wav = tagged_wav(&format!("Track {index}"), "Band", "Disk", Some(index + 1));
        crate::card::write_whole(&fs, &format!("/music/t{index}.wav"), &wav).unwrap();
    }
    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let audio_active = AtomicBool::new(true);
    let progress = LibraryProgress::default();
    let stop_at_three = || {
        if progress.indexed() >= 3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let ctrl = ScanControl {
        cancel: &cancel,
        progress: Some(&progress),
        dirs: None,
        audio_active: Some(&audio_active),
        give_way: &stop_at_three,
        on_progress: &|| {},
        is_closing: &|| false,
    };
    assert!(scan(&fs, "/music", &cache, &ctrl).songs.is_empty());
    assert_eq!(fs.opens.load(Ordering::Relaxed), 3);
    assert_eq!(fs.saves.load(Ordering::Relaxed), 0, "playing suppresses cancel SD save");
    assert!(cache.is_dirty(), "probed songs stay cached in RAM");
}
