use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::super::scan::{ScanBounds, scan_bounded};
use super::super::*;
use super::{card, control, tagged_wav};
use crate::browse::DirStatsCache;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::music::{Codec, Format};
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::storage::{DIRS_FILE, MUSIC_FILE};

pub(super) struct CountingFs {
    inner: HostFs,
    pub(super) opens: AtomicUsize,
    pub(super) saves: AtomicUsize,
}

impl CountingFs {
    pub(super) fn new(name: &str) -> CountingFs {
        CountingFs { inner: card(name), opens: AtomicUsize::new(0), saves: AtomicUsize::new(0) }
    }
}

impl Fs for CountingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if path != MUSIC_FILE && path != DIRS_FILE {
            self.opens.fetch_add(1, Ordering::Relaxed);
        }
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
        if to == MUSIC_FILE {
            self.saves.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn two_phase_scan_streams_seed_discovery_snapshots_and_skips_reprobe_when_warm() {
    let fs = CountingFs::new("library-two-phase-stream");
    for album in 0..10 {
        let dir = format!("/music/Album{album:02}");
        crate::card::ensure_dirs(&fs, &dir).unwrap();
        for track in 1..=3u32 {
            let wav = tagged_wav(
                &format!("Song {album}-{track}"),
                &format!("Artist {album:02}"),
                &format!("Album {album:02}"),
                Some(track),
            );
            crate::card::write_whole(&fs, &format!("{dir}/t{track:02}.wav"), &wav).unwrap();
        }
    }
    crate::card::write_whole(&fs, "/music/Album00/notes.txt", b"liner notes").unwrap();

    // Cold scan publishes discovery, Phase 2 snapshots, and DirStats.
    let cache = SongCache::default();
    let dirs = DirStatsCache::default();
    let cancel = AtomicBool::new(false);
    let progress = LibraryProgress::default();
    let snapshots = Mutex::new(Vec::<(ScanPhase, usize, usize, usize)>::new());
    let on_progress = || {
        let count = progress.try_take_snapshot().map_or(0, |(_, idx)| idx.songs.len());
        snapshots.locked().push((progress.phase(), progress.discovered(), progress.indexed(), count));
    };
    let control = ScanControl {
        cancel: &cancel,
        progress: Some(&progress),
        dirs: Some(&dirs),
        audio_active: None,
        give_way: &|| {},
        on_progress: &on_progress,
        is_closing: &|| false,
    };
    let bounds = ScanBounds { first_snapshot: 4, snapshot_stride: 10, discover_stride: 4, ..ScanBounds::DEFAULT };
    let index = scan_bounded(&fs, "/music", &cache, &control, bounds);
    assert_eq!(index.songs.len(), 30);
    assert_eq!(progress.discovered(), 30);
    assert_eq!(progress.total(), 30);
    assert_eq!(progress.indexed(), 30);
    assert_eq!(fs.opens.load(Ordering::Relaxed), 30);

    let events = snapshots.locked().clone();
    assert!(events.iter().any(|(phase, disc, ..)| *phase == ScanPhase::Discovering && *disc > 0), "{events:?}");
    let snap_counts: Vec<usize> = events.iter().filter(|(.., count)| *count > 0).map(|(.., count)| *count).collect();
    assert!(snap_counts.contains(&4), "first cold snapshot at 4: {snap_counts:?}");
    assert!(snap_counts.len() >= 3, "multiple progressive snapshots published: {snap_counts:?}");

    // Phase 1 populated DirStatsCache bottom-up including non-audio direct items.
    let album00 = dirs.find("/music/Album00").expect("Album00 stats cached");
    assert_eq!(
        (album00.direct_songs, album00.recursive_songs, album00.direct_items, album00.is_complete),
        (3, 3, 4, true)
    );
    let root_stats = dirs.find("/music").expect("root stats cached");
    assert_eq!(
        (root_stats.direct_songs, root_stats.recursive_songs, root_stats.direct_items, root_stats.is_complete),
        (0, 30, 10, true)
    );

    // Reloaded cache publishes warm seed and opens zero songs.
    let opens_before = fs.opens.load(Ordering::Relaxed);
    let cold_cache = SongCache::default();
    let warm_progress = LibraryProgress::default();
    let saw_seed_before_walk = AtomicBool::new(false);
    let warm_on_progress = || {
        if warm_progress.folders() == 0
            && warm_progress.try_take_snapshot().is_some_and(|(_, idx)| idx.songs.len() == 30)
        {
            saw_seed_before_walk.store(true, Ordering::Relaxed);
        }
    };
    let warm_control = ScanControl {
        cancel: &cancel,
        progress: Some(&warm_progress),
        dirs: Some(&dirs),
        audio_active: None,
        give_way: &|| {},
        on_progress: &warm_on_progress,
        is_closing: &|| false,
    };
    let second = scan(&fs, "/music", &cold_cache, &warm_control);
    assert_eq!(second.songs.len(), 30);
    assert!(saw_seed_before_walk.load(Ordering::Relaxed), "seed snapshot published before folder walk");
    assert_eq!(fs.opens.load(Ordering::Relaxed), opens_before, "warm scan performs zero song opens");
}

#[test]
fn mid_scan_cancel_persists_probed_songs_unless_closing_and_avoids_reprobe() {
    let fs = CountingFs::new("library-cancel-saves-progress");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    for i in 0..10u32 {
        let wav = tagged_wav(&format!("Track {i:02}"), "Band", "Disk", Some(i + 1));
        crate::card::write_whole(&fs, &format!("/music/s{i:02}.wav"), &wav).unwrap();
    }

    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let progress = LibraryProgress::default();
    let cancel_after_five = || {
        if progress.indexed() >= 5 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let control = ScanControl {
        cancel: &cancel,
        progress: Some(&progress),
        dirs: None,
        audio_active: None,
        give_way: &cancel_after_five,
        on_progress: &|| {},
        is_closing: &|| false,
    };
    let aborted = scan(&fs, "/music", &cache, &control);
    assert!(aborted.songs.is_empty(), "cancelled scan returns empty final index");
    assert_eq!(fs.opens.load(Ordering::Relaxed), 5);
    assert!(fs.saves.load(Ordering::Relaxed) >= 1, "cancel flushed probed entries to disk");
    assert!(!cache.is_dirty());

    // Next scan reloads 5 songs and probes remaining 5.
    let reloaded = SongCache::default();
    let run_cancel = AtomicBool::new(false);
    let next_control = ScanControl {
        cancel: &run_cancel,
        progress: None,
        dirs: None,
        audio_active: None,
        give_way: &|| {},
        on_progress: &|| {},
        is_closing: &|| false,
    };
    let finished = scan(&fs, "/music", &reloaded, &next_control);
    assert_eq!(finished.songs.len(), 10);
    assert_eq!(fs.opens.load(Ordering::Relaxed), 10, "only remaining 5 songs were probed");

    // Closing flag suppresses cancel save so shutdown never blocks.
    let closing_fs = CountingFs::new("library-cancel-closing");
    crate::card::ensure_dirs(&closing_fs, "/music").unwrap();
    for i in 0..6u32 {
        let wav = tagged_wav(&format!("T{i}"), "Band", "Disk", Some(i + 1));
        crate::card::write_whole(&closing_fs, &format!("/music/t{i}.wav"), &wav).unwrap();
    }
    let closing_cache = SongCache::default();
    let closing_cancel = AtomicBool::new(false);
    let closing_progress = LibraryProgress::default();
    let stop_at_three = || {
        if closing_progress.indexed() >= 3 {
            closing_cancel.store(true, Ordering::Relaxed);
        }
    };
    let closing_control = ScanControl {
        cancel: &closing_cancel,
        progress: Some(&closing_progress),
        dirs: None,
        audio_active: None,
        give_way: &stop_at_three,
        on_progress: &|| {},
        is_closing: &|| true,
    };
    assert!(scan(&closing_fs, "/music", &closing_cache, &closing_control).songs.is_empty());
    assert_eq!(closing_fs.saves.load(Ordering::Relaxed), 0, "closing skips cancel save");
    assert!(closing_cache.is_dirty(), "probed entries stay in RAM cache");
}

#[test]
fn concurrent_dir_epoch_bump_prevents_stale_dir_stats_write() {
    let fs = CountingFs::new("library-dir-epoch");
    crate::card::ensure_dirs(&fs, "/music/Sub").unwrap();
    let wav = tagged_wav("Solo", "Ada", "Dawn", Some(1));
    crate::card::write_whole(&fs, "/music/Sub/01.wav", &wav).unwrap();

    let cache = SongCache::default();
    let dirs = DirStatsCache::default();
    cache.load(&fs);
    dirs.load(&fs);
    let cancel = AtomicBool::new(false);
    let bumped = AtomicBool::new(false);
    let bump_mid_walk = || {
        if !bumped.swap(true, Ordering::Relaxed) {
            dirs.mark_dirty_tree("/music/Sub");
        }
    };
    let control = ScanControl {
        cancel: &cancel,
        progress: None,
        dirs: Some(&dirs),
        audio_active: None,
        give_way: &bump_mid_walk,
        on_progress: &|| {},
        is_closing: &|| false,
    };
    let index = scan(&fs, "/music", &cache, &control);
    assert_eq!(index.songs.len(), 1);
    assert!(dirs.find("/music/Sub").is_none(), "epoch bump blocked stale DirStats write");
}

#[test]
fn scan_reprobes_cache_entries_whose_codec_disagrees_with_extension() {
    let fs = card("library-codec-mismatch");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    let wav_a = tagged_wav("Morning", "Sea Band", "Waves", Some(1));
    let wav_b = tagged_wav("Evening", "Sea Band", "Waves", Some(2));
    crate::card::write_whole(&fs, "/music/a.wav", &wav_a).unwrap();
    crate::card::write_whole(&fs, "/music/b.wav", &wav_b).unwrap();
    crate::card::write_whole(&fs, "/music/c.wav", &wav_a).unwrap();
    let stat_a = fs.stat("/music/a.wav").unwrap();
    let stat_b = fs.stat("/music/b.wav").unwrap();
    let stat_c = fs.stat("/music/c.wav").unwrap();

    // Seed matching size/mtime entries with wrong MP3 codec.
    let cache = SongCache::default();
    let wrong_fmt = Format { codec: Codec::Mp3, rate: 44_100, channels: 2, kbps: 128, frames: Some(4_410) };
    let wrong_tags = Tags { title: "Stale".into(), artist: "Wrong".into(), ..Tags::default() };
    cache.put(
        "/music/a.wav".into(),
        stat_a.size,
        stat_a.mtime.unwrap_or(0),
        Cached::Song { tags: wrong_tags, format: wrong_fmt },
    );
    cache.put("/music/b.wav".into(), stat_b.size, stat_b.mtime.unwrap_or(0), Cached::Unplayable { format: "mp3" });
    cache.put(
        "/music/c.wav".into(),
        stat_c.size,
        stat_c.mtime.unwrap_or(0),
        Cached::Unplayable { format: Codec::Wav.name() },
    );

    let cancel = AtomicBool::new(false);
    let index = scan(&fs, "/music", &cache, &control(&cancel, None, None, &|| {}));
    assert_eq!(index.songs.len(), 2);
    assert_eq!(index.artists.len(), 1);
    assert_eq!(index.artists[0].name, "Sea Band");
    assert_eq!(index.albums.len(), 1);
    assert_eq!(index.albums[0].name, "Waves");
    let album_titles: Vec<&str> = index.albums[0].songs.iter().map(|&i| index.songs[i].track.title.as_str()).collect();
    assert_eq!(album_titles, ["Morning", "Evening"]);

    // Mismatched entries refresh to WAV; matching unplayable stays skipped.
    for (path, stat, title) in [("/music/a.wav", stat_a, "Morning"), ("/music/b.wav", stat_b, "Evening")] {
        let Some(Cached::Song { tags, format }) = cache.find(path, stat.size, stat.mtime.unwrap_or(0)) else {
            panic!("expected refreshed cache entry for {path}");
        };
        assert_eq!((format.codec, tags.title.as_str()), (Codec::Wav, title));
    }
    assert_eq!(
        cache.find("/music/c.wav", stat_c.size, stat_c.mtime.unwrap_or(0)),
        Some(Cached::Unplayable { format: Codec::Wav.name() })
    );
}

#[test]
fn cached_songs_are_told_before_a_scan_gives_way() {
    let fs = CountingFs::new("library-seed-first");
    crate::card::ensure_dirs(&fs, "/music").unwrap();
    crate::card::write_whole(&fs, "/music/a.wav", &tagged_wav("Alpha", "Ada", "Dawn", Some(1))).unwrap();
    let (cache, cancel) = (SongCache::default(), AtomicBool::new(false));
    let told = AtomicBool::new(false);
    let is_first = AtomicBool::new(true);
    let progress = LibraryProgress::default();
    let dirs = DirStatsCache::default();
    let tell = || told.store(true, Ordering::Relaxed);
    let give_way = || {
        is_first.fetch_and(told.load(Ordering::Relaxed), Ordering::Relaxed);
    };
    let control = |dirs| ScanControl {
        cancel: &cancel,
        progress: Some(&progress),
        dirs: Some(dirs),
        audio_active: None,
        give_way: &give_way,
        on_progress: &tell,
        is_closing: &|| false,
    };
    scan(&fs, "/music", &cache, &control(&dirs));
    // Songs in memory, folders not read yet.
    told.store(false, Ordering::Relaxed);
    is_first.store(true, Ordering::Relaxed);
    scan(&fs, "/music", &cache, &control(&DirStatsCache::default()));
    assert!(is_first.load(Ordering::Relaxed), "it gave way first");
}
