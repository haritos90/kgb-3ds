mod progressive;
mod prune;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::scan::{ScanBounds, scan_bounded};
use super::*;
use crate::host::HostFs;
use crate::music::tags::Tags;
use crate::music::{Codec, Format};
use crate::platform::{Entry, Fs};

fn control<'a>(
    cancel: &'a AtomicBool,
    progress: Option<&'a LibraryProgress>,
    audio_active: Option<&'a AtomicBool>,
    give_way: &'a dyn Fn(),
) -> ScanControl<'a> {
    ScanControl { cancel, progress, dirs: None, audio_active, give_way, on_progress: &|| {}, is_closing: &|| false }
}

fn card(name: &str) -> HostFs {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/server-unit").join(name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    HostFs::new(&dir).unwrap()
}

fn tagged_wav(title: &str, artist: &str, album: &str, track: Option<u32>) -> Vec<u8> {
    let data = vec![0u8; 800];
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(8000u32.to_le_bytes());
    fmt.extend(16000u32.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());

    let mut list = b"INFO".to_vec();
    let track_str = track.map_or_default(|n| n.to_string());
    let fields: [(&[u8; 4], &str); 4] = [(b"INAM", title), (b"IART", artist), (b"IPRD", album), (b"ITRK", &track_str)];
    for (id, text) in fields {
        if text.is_empty() {
            continue;
        }
        let mut value = text.as_bytes().to_vec();
        value.push(0);
        list.extend(id);
        list.extend((value.len() as u32).to_le_bytes());
        list.extend(&value);
        if value.len() % 2 == 1 {
            list.push(0);
        }
    }
    let mut body = b"WAVE".to_vec();
    for (id, chunk) in [(*b"fmt ", fmt.as_slice()), (*b"LIST", list.as_slice()), (*b"data", data.as_slice())] {
        body.extend(id);
        body.extend((chunk.len() as u32).to_le_bytes());
        body.extend(chunk);
    }
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

fn song(path: &str, title: &str, artist: &str, album: &str, disc: Option<u32>, number: Option<u32>) -> LibrarySong {
    song_aa(path, title, artist, "", album, disc, number)
}

fn song_aa(
    path: &str,
    title: &str,
    artist: &str,
    album_artist: &str,
    album: &str,
    disc: Option<u32>,
    number: Option<u32>,
) -> LibrarySong {
    let tags = Tags {
        title: title.into(),
        artist: artist.into(),
        album_artist: album_artist.into(),
        album: album.into(),
        track: number,
        disc,
    };
    make_song(path, paths::name(path).to_string(), 100, tags, None)
}

#[test]
fn groups_artists_and_albums_case_insensitively_with_unknown_last_and_disc_order() {
    let list = vec![
        song("/music/d2t1.mp3", "Disc Two Track One", "Northbound Tide", "Coastal Drive", Some(2), Some(1)),
        song("/music/d1t2.mp3", "Second Song", "northbound tide", "coastal drive", Some(1), Some(2)),
        song("/music/d1t1.mp3", "First Song", "Northbound Tide", "Coastal Drive", Some(1), Some(1)),
        song("/music/ep.mp3", "Harbour", "Northbound Tide", "Bonus EP", Some(1), Some(1)),
        song("/music/comp1.mp3", "Guest One", "Solo Voice", "Soundtrack", Some(1), Some(2)),
        song("/music/comp2.mp3", "Guest Two", "Northbound Tide", "Soundtrack", Some(1), Some(1)),
        song("/music/raw.wav", "Untagged", "", "", None, None),
    ];
    let index = build(list, false);

    // Artists sorted naturally, unknown artist last.
    let artist_names: Vec<&str> = index.artists.iter().map(|group| group.name.as_str()).collect();
    assert_eq!(artist_names, ["Northbound Tide", "Solo Voice", ""]);

    let tide = &index.artists[0];
    let tide_albums: Vec<&str> = tide.albums.iter().map(|al| al.name.as_str()).collect();
    assert_eq!(tide_albums, ["Bonus EP", "Coastal Drive", "Soundtrack"]);
    let coastal_titles: Vec<&str> = tide.albums[1].songs.iter().map(|&i| index.songs[i].track.title.as_str()).collect();
    assert_eq!(coastal_titles, ["First Song", "Second Song", "Disc Two Track One"]);

    // Albums sorted naturally, unknown album last; Soundtrack detects various artists.
    let album_names: Vec<&str> = index.albums.iter().map(|group| group.name.as_str()).collect();
    assert_eq!(album_names, ["Bonus EP", "Coastal Drive", "Soundtrack", ""]);
    assert_eq!((index.albums[1].artist.as_str(), index.albums[1].is_various), ("Northbound Tide", false));
    assert_eq!((index.albums[2].artist.as_str(), index.albums[2].is_various), ("", true));
    let ost_titles: Vec<&str> = index.albums[2].songs.iter().map(|&i| index.songs[i].track.title.as_str()).collect();
    assert_eq!(ost_titles, ["Guest Two", "Guest One"]);
}

#[test]
fn off_thread_scan_probes_populates_cache_and_honors_cancel() {
    let fs = card("library-scan");
    crate::card::ensure_dirs(&fs, "/music/Disc1").unwrap();
    crate::card::ensure_dirs(&fs, "/music/Disc2").unwrap();
    crate::card::ensure_dirs(&fs, "/music/.hidden").unwrap();
    crate::card::write_whole(&fs, "/music/Disc1/01.wav", &tagged_wav("Morning", "Sea Band", "Waves", Some(1))).unwrap();
    crate::card::write_whole(&fs, "/music/Disc2/02.wav", &tagged_wav("Evening", "Sea Band", "Waves", Some(2))).unwrap();
    crate::card::write_whole(&fs, "/music/Disc1/._01.wav", &tagged_wav("Ghost", "X", "Y", Some(1))).unwrap();
    crate::card::write_whole(&fs, "/music/.hidden/skip.wav", &tagged_wav("Skip", "X", "Y", Some(1))).unwrap();
    crate::card::write_whole(&fs, "/music/Disc1/bad.wav", b"not-a-wav").unwrap();

    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let progress = LibraryProgress::default();
    let index = scan(&fs, "/music", &cache, &control(&cancel, Some(&progress), None, &|| {}));
    assert_eq!(index.songs.len(), 2);
    assert_eq!(progress.discovered(), 3);
    assert_eq!(progress.total(), 3);
    assert_eq!(progress.indexed(), 3);
    assert_eq!(progress.phase(), ScanPhase::Reading);
    assert_eq!(progress.folders(), 3, "root plus Disc1 and Disc2");
    assert!(!index.is_capped);
    assert_eq!(index.artists.len(), 1);
    assert_eq!(index.artists[0].name, "Sea Band");
    assert_eq!(index.albums.len(), 1);
    assert_eq!(index.albums[0].name, "Waves");
    assert_eq!(cache.len(), 3, "two playable plus one bad cached");

    // Cancelling early returns empty index cleanly.
    let hits = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let stop_walk = || {
        if hits.fetch_add(1, Ordering::Relaxed) >= 1 {
            stop.store(true, Ordering::Relaxed);
        }
    };
    let aborted = scan(&fs, "/music", &cache, &control(&stop, None, None, &stop_walk));
    assert!(aborted.songs.is_empty());

    // song_from_cache hydrates from cache without card I/O.
    let format = Format { codec: Codec::Mp3, rate: 44_100, channels: 2, kbps: 192, frames: Some(44_100 * 10) };
    let tags = Tags {
        title: "Star".into(),
        artist: "Sky".into(),
        album_artist: "Skyline".into(),
        album: "Night".into(),
        track: Some(3),
        disc: None,
    };
    cache.put("/music/star.mp3".into(), 50, 1, Cached::Song { tags, format });
    let hydrated = song_from_cache("/MUSIC/STAR.MP3", &cache);
    assert_eq!(hydrated.track.title, "Star");
    assert_eq!(hydrated.artist, "Sky");
    assert_eq!(hydrated.album_artist, "Skyline");
    assert_eq!(hydrated.album, "Night");
    assert_eq!(hydrated.format, Some(format));
}

#[test]
fn library_scan_persists_real_mtime_when_list_omits_mtime() {
    use crate::platform::{FileRead, FileWrite, Space};

    struct NoListMtimeFs {
        card: HostFs,
        ts: u64,
        mtime_calls: AtomicUsize,
    }

    impl Fs for NoListMtimeFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.card.stat(path)
        }
        fn mtime(&self, _path: &str) -> Option<u64> {
            self.mtime_calls.fetch_add(1, Ordering::Relaxed);
            Some(self.ts)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.card.list(path, &mut |mut entry| {
                entry.mtime = None;
                each(entry)
            })
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.card.open(path)
        }
        fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.card.create(path, size)
        }
        fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            self.card.append(path, size)
        }
        fn mkdir(&self, path: &str) -> io::Result<()> {
            self.card.mkdir(path)
        }
        fn remove_file(&self, path: &str) -> io::Result<()> {
            self.card.remove_file(path)
        }
        fn remove_dir(&self, path: &str) -> io::Result<()> {
            self.card.remove_dir(path)
        }
        fn rename(&self, from: &str, to: &str) -> io::Result<()> {
            self.card.rename(from, to)
        }
        fn space(&self) -> io::Result<Space> {
            self.card.space()
        }
    }

    let base = card("library-real-mtime");
    let wav = tagged_wav("Harbour", "Sea Band", "Waves", Some(1));
    crate::card::ensure_dirs(&base, "/music").unwrap();
    crate::card::write_whole(&base, "/music/01.wav", &wav).unwrap();
    let real_ts = 1_720_000_123u64;
    let fs = NoListMtimeFs { card: base, ts: real_ts, mtime_calls: AtomicUsize::new(0) };

    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let ctl = control(&cancel, None, None, &|| {});
    let index = scan(&fs, "/music", &cache, &ctl);
    assert_eq!(index.songs.len(), 1);
    assert_eq!(fs.mtime_calls.load(Ordering::Relaxed), 1);
    assert!(cache.find("/music/01.wav", wav.len() as u64, real_ts).is_some());
    assert!(cache.find("/music/01.wav", wav.len() as u64, real_ts + 99).is_none());

    // Second scan hits cache with zero extra mtime calls.
    let second = scan(&fs, "/music", &cache, &ctl);
    assert_eq!(second.songs.len(), 1);
    assert_eq!(fs.mtime_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn scan_marks_is_capped_on_combined_folder_file_limit_and_depth_limit() {
    let fs = card("library-caps");
    crate::card::ensure_dirs(&fs, "/music/A").unwrap();
    crate::card::ensure_dirs(&fs, "/music/B").unwrap();
    let wav = tagged_wav("Tone", "Artist", "Album", Some(1));
    crate::card::write_whole(&fs, "/music/01.wav", &wav).unwrap();
    crate::card::write_whole(&fs, "/music/02.wav", &wav).unwrap();
    crate::card::write_whole(&fs, "/music/03.wav", &wav).unwrap();

    // 2 folders and 3 files exceed cap of 4.
    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let opts = control(&cancel, None, None, &|| {});
    let bounds = ScanBounds { depth: 4, tracks: 100, dirs: 100, folder_entries: 4, ..ScanBounds::DEFAULT };
    let capped = scan_bounded(&fs, "/music", &cache, &opts, bounds);
    assert!(capped.is_capped, "combined folder plus file cap sets is_capped");

    // Exact match (5 == 5) is not capped.
    let exact_bounds = ScanBounds { folder_entries: 5, ..bounds };
    let exact = scan_bounded(&fs, "/music", &cache, &opts, exact_bounds);
    assert!(!exact.is_capped, "exact entry count is not capped");

    // Skipping a subfolder at depth == 1 sets is_capped.
    let deep_fs = card("library-depth-cap");
    crate::card::ensure_dirs(&deep_fs, "/music/L1/L2").unwrap();
    crate::card::write_whole(&deep_fs, "/music/L1/a.wav", &wav).unwrap();
    crate::card::write_whole(&deep_fs, "/music/L1/L2/b.wav", &wav).unwrap();
    let deep_bounds = ScanBounds { depth: 2, tracks: 100, dirs: 100, folder_entries: 100, ..ScanBounds::DEFAULT };
    let deep = scan_bounded(&deep_fs, "/music", &SongCache::default(), &opts, deep_bounds);
    assert_eq!(deep.songs.len(), 1);
    assert!(deep.is_capped, "skipped subfolder at depth limit sets is_capped");
}

#[test]
fn audio_active_skips_all_cache_saves_and_leaves_dirty_for_deferred_flush() {
    use crate::platform::{FileRead, FileWrite, Space};
    use crate::storage::MUSIC_FILE;

    struct SaveCounterFs {
        inner: HostFs,
        saves: AtomicUsize,
    }
    impl Fs for SaveCounterFs {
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

    let inner = card("library-audio-safe-save");
    crate::card::ensure_dirs(&inner, "/music").unwrap();
    let wav = tagged_wav("Beat", "DJ", "Mix", Some(1));
    // 40 files exceeds save_stride (32) and flush batch (32).
    for i in 0..40 {
        crate::card::write_whole(&inner, &format!("/music/t{i:02}.wav"), &wav).unwrap();
    }
    let bounds = ScanBounds { save_stride: 32, ..ScanBounds::DEFAULT };

    // Audio active: zero TSV saves run, leaving cache dirty.
    let fs = SaveCounterFs { inner, saves: AtomicUsize::new(0) };
    let cache = SongCache::default();
    let cancel = AtomicBool::new(false);
    let audio_active = AtomicBool::new(true);
    let progress = LibraryProgress::default();
    let opts = control(&cancel, Some(&progress), Some(&audio_active), &|| {});
    let index = scan_bounded(&fs, "/music", &cache, &opts, bounds);
    assert_eq!(index.songs.len(), 40);
    assert_eq!(progress.indexed(), 40);
    assert_eq!(fs.saves.load(Ordering::Relaxed), 0, "zero TSV saves while audio plays");
    assert!(cache.is_dirty(), "cache remains dirty for deferred idle flush");
    assert!(cache.flush(&fs).unwrap(), "deferred flush writes cleanly once silent");
    assert_eq!(fs.saves.load(Ordering::Relaxed), 1);
    assert!(!cache.is_dirty());

    // Audio silent: triggers periodic and final saves cleanly.
    let silent_inner = card("library-silent-save");
    crate::card::ensure_dirs(&silent_inner, "/music").unwrap();
    for i in 0..40 {
        crate::card::write_whole(&silent_inner, &format!("/music/t{i:02}.wav"), &wav).unwrap();
    }
    let silent_fs = SaveCounterFs { inner: silent_inner, saves: AtomicUsize::new(0) };
    let silent_cache = SongCache::default();
    let silent_audio = AtomicBool::new(false);
    let silent_progress = LibraryProgress::default();
    let saw_silent_mid = AtomicBool::new(false);
    let check_silent = || {
        if silent_progress.indexed() < 40 && silent_fs.saves.load(Ordering::Relaxed) > 0 {
            saw_silent_mid.store(true, Ordering::Relaxed);
        }
    };
    let silent_opts = control(&cancel, Some(&silent_progress), Some(&silent_audio), &check_silent);
    let silent_index = scan_bounded(&silent_fs, "/music", &silent_cache, &silent_opts, bounds);
    assert_eq!(silent_index.songs.len(), 40);
    assert!(saw_silent_mid.load(Ordering::Relaxed), "silent scan flushes mid-scan at stride");
    assert!(silent_fs.saves.load(Ordering::Relaxed) >= 2, "silent scan performs periodic and final saves");
    assert!(!silent_cache.is_dirty(), "silent scan leaves cache clean");
}

#[test]
fn album_artist_unifies_guest_tracks_separates_homonyms_and_marks_compilations() {
    let list = vec![
        // Guest feature track stays unified under Sea Band.
        song_aa("/music/sea/01.mp3", "Tide", "Sea Band", "Sea Band", "Waves", Some(1), Some(1)),
        song_aa("/music/sea/02.mp3", "Duet", "Sea Band feat. Guest", "Sea Band", "Waves", Some(1), Some(2)),
        // Partially tagged sibling without album_artist still joins Sea Band.
        song_aa("/music/sea/03.mp3", "Encore", "Sea Band", "", "Waves", Some(1), Some(3)),
        // Distinct artists sharing the album name Greatest Hits stay separate.
        song_aa("/music/b/01.mp3", "Hit B", "Band B", "Band B", "Greatest Hits", Some(1), Some(1)),
        song_aa("/music/a/01.mp3", "Hit A", "Band A", "Band A", "Greatest Hits", Some(1), Some(1)),
        song_aa("/music/a/02.mp3", "Remix A", "Band A feat. DJ", "Band A", "Greatest Hits", Some(1), Some(2)),
        // Explicit Various Artists compilation marks is_various.
        song_aa("/music/va/01.mp3", "Track One", "Singer One", "Various Artists", "Summer Mix", Some(1), Some(1)),
        song_aa("/music/va/02.mp3", "Track Two", "Singer Two", "Various Artists", "Summer Mix", Some(1), Some(2)),
        // Compilation without album_artist also marks is_various.
        song("/music/ost/01.mp3", "Theme A", "Composer A", "Score", Some(1), Some(1)),
        song("/music/ost/02.mp3", "Theme B", "Composer B", "Score", Some(1), Some(2)),
    ];
    let index = build(list, false);

    // Artists group by album_artist, avoiding 1-song guest artist splits.
    let artists: Vec<&str> = index.artists.iter().map(|group| group.name.as_str()).collect();
    assert_eq!(artists, ["Band A", "Band B", "Composer A", "Composer B", "Sea Band", "Various Artists"]);
    let sea = index.artists.iter().find(|group| group.name == "Sea Band").unwrap();
    assert_eq!(sea.songs.len(), 3);
    assert_eq!(sea.albums.len(), 1);
    assert_eq!(index.songs[1].track.detail, "Sea Band feat. Guest · Waves");

    // Albums separate Band A and Band B Greatest Hits deterministically.
    let albums: Vec<(&str, &str, bool, usize)> = index
        .albums
        .iter()
        .map(|group| (group.name.as_str(), group.artist.as_str(), group.is_various, group.songs.len()))
        .collect();
    assert_eq!(
        albums,
        [
            ("Greatest Hits", "Band A", false, 2),
            ("Greatest Hits", "Band B", false, 1),
            ("Score", "", true, 2),
            ("Summer Mix", "", true, 2),
            ("Waves", "Sea Band", false, 3),
        ]
    );
}

#[test]
fn partially_tagged_compilation_merges_without_absorbing_solo_homonym() {
    let list = vec![
        // Partially tagged compilation mixes untagged and Various Artists tracks.
        song_aa("/music/mix/02.mp3", "Second", "Singer Two", "", "Summer Mix", Some(1), Some(2)),
        song_aa("/music/mix/03.mp3", "Third", "Singer Three", "", "Summer Mix", Some(1), Some(3)),
        song_aa("/music/mix/01.mp3", "First", "Singer One", "Various Artists", "Summer Mix", Some(1), Some(1)),
        // Solo untagged homonym stays separate from Various Artists compilation.
        song_aa("/music/classic/va.mp3", "Comp Cut", "Guest Voice", "Various Artists", "Classic", Some(1), Some(1)),
        song_aa("/music/classic/solo.mp3", "Solo Cut", "Solo Band", "", "Classic", Some(1), Some(1)),
    ];
    let index = build(list, false);

    let albums: Vec<(&str, &str, bool, usize)> = index
        .albums
        .iter()
        .map(|group| (group.name.as_str(), group.artist.as_str(), group.is_various, group.songs.len()))
        .collect();
    assert_eq!(albums, [("Classic", "Solo Band", false, 1), ("Classic", "", true, 1), ("Summer Mix", "", true, 3)]);

    let mix_titles: Vec<&str> = index.albums[2].songs.iter().map(|&i| index.songs[i].track.title.as_str()).collect();
    assert_eq!(mix_titles, ["First", "Second", "Third"]);
}
