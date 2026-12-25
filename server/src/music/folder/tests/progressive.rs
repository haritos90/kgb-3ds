use std::sync::atomic::AtomicBool;

use super::*;
use crate::browse::{DirStats, DirStatsCache};
use crate::music::tests::{put, tone, wav};

/// Probes every ask, in as many batches as needed.
fn probe_all(
    fs: &dyn Fs,
    asks: &[SongProbe],
    songs: &Cache,
    audio_active: Option<&AtomicBool>,
) -> Vec<(String, SongProbed)> {
    let mut found = Vec::new();
    while found.len() < asks.len() {
        let rest = asks[found.len()..].to_vec();
        found.extend(probe_batch(fs, "/music", rest, songs, &AtomicBool::new(false), audio_active, &|| false));
    }
    found
}

#[test]
fn shallow_read_lists_only_once_hydrates_cache_and_leaves_unmeasured_pending() {
    let fs = TrackedFs::on("folder-shallow-read");
    let sound = tone(8000, 440.0, 0.2, 1);
    put(&fs.card, "/music/a.wav", &wav(&sound, 8000, 1, &[(b"INAM", "Harbour")]));
    put(&fs.card, "/music/b.wav", &wav(&sound, 8000, 1, &[(b"INAM", "Coastal")]));
    put(&fs.card, "/music/broken.mp3", b"not a song");
    put(&fs.card, "/music/Sub/deep.wav", &wav(&sound, 8000, 1, &[]));

    let songs = Cache::default();
    let dirs = DirStatsCache::default();
    songs.load(&fs);
    dirs.load(&fs);

    // Pre-populate b.wav and keep a.wav and Sub uncached.
    let b_stat = fs.stat("/music/b.wav").unwrap();
    let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: Some(1600) };
    let tags = Tags { title: "Coastal".into(), track: Some(1), ..Tags::default() };
    songs.put("/music/b.wav".into(), b_stat.size, b_stat.mtime.unwrap_or(0), Cached::Song { tags, format });

    let cancel = AtomicBool::new(false);
    let before = fs.lists();
    let read = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    assert!(!read.is_cancelled);
    assert_eq!(fs.lists(), before + 1, "Phase 0 runs exactly one shallow fs.list");

    // Unmeasured Sub is Pending, never zero songs.
    assert_eq!(read.listing.folders.len(), 1);
    assert_eq!(read.listing.folders[0].state, FolderSongs::Pending);
    assert!(read.listing.folders[0].needs_walk);

    // Cached song sorts first; unprobed song uses filename stem.
    assert_eq!(read.listing.songs.len(), 3);
    assert_eq!(read.listing.songs[0].track.title, "Coastal");
    assert!(read.listing.songs[0].is_probed());
    assert_eq!(read.listing.songs[1].track.title, "a");
    assert!(!read.listing.songs[1].is_probed());

    // Probing micro-batch fills unprobed songs and classifies corrupt files.
    let asks: Vec<SongProbe> = read
        .listing
        .songs
        .iter()
        .filter(|song| !song.is_probed())
        .map(|song| SongProbe { name: song.name.clone(), size: song.size, modified: song.modified, codec: song.codec })
        .collect();
    let probed = probe_all(&fs, &asks, &songs, None);
    assert_eq!(probed.len(), 2);
    assert!(matches!(&probed[0], (name, SongProbed::Song(song)) if name == "a.wav" && song.track.title == "Harbour"));
    assert!(
        matches!(&probed[1], (name, SongProbed::Unplayable(other)) if name == "broken.mp3" && other.format == "MP3")
    );

    // Cached DirStats hydrates Sub immediately with zero child lists.
    let epoch = dirs.epoch();
    let sub_stats = DirStats {
        direct_songs: 1,
        recursive_songs: 1,
        direct_items: 1,
        is_capped: false,
        is_complete: true,
        is_dirty: false,
    };
    dirs.put_walked("/music/Sub".into(), sub_stats, epoch);
    let before = fs.lists();
    let second = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    assert_eq!(fs.lists(), before + 1);
    assert_eq!(second.listing.folders[0].state, FolderSongs::Counted { songs: 1, is_capped: false });
    assert!(!second.listing.folders[0].needs_walk);
    assert!(!second.listing.needs_enrichment());
    assert_eq!(dirs.find("/music").map(|stats| (stats.recursive_songs, stats.is_complete)), Some((4, true)));
}

#[test]
fn shallow_read_and_probe_batch_stop_immediately_when_cancelled() {
    let fs = TrackedFs::on("folder-shallow-cancel");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&fs.card, "/music/a.wav", &sound);
    put(&fs.card, "/music/b.wav", &sound);
    let songs = Cache::default();
    let dirs = DirStatsCache::default();
    songs.load(&fs);
    dirs.load(&fs);

    let cancel = AtomicBool::new(true);
    let before = fs.lists();
    let read = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    assert!(read.is_cancelled && fs.lists() == before);

    let asks = vec![
        SongProbe { name: "a.wav".into(), size: sound.len() as u64, modified: 0, codec: Codec::Wav },
        SongProbe { name: "b.wav".into(), size: sound.len() as u64, modified: 0, codec: Codec::Wav },
    ];
    let probed = probe_batch(&fs, "/music", asks, &songs, &cancel, None, &|| false);
    assert!(probed.is_empty());
}

#[test]
fn background_probing_persists_real_mtime_when_list_omits_mtime() {
    struct NoListMtimeFs {
        card: crate::host::HostFs,
        ts: u64,
        mtime_calls: AtomicUsize,
        opens: AtomicUsize,
    }

    impl Fs for NoListMtimeFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.card.stat(path)
        }
        fn mtime(&self, _path: &str) -> Option<u64> {
            self.mtime_calls.fetch_add(1, AtomicOrdering::Relaxed);
            Some(self.ts)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.card.list(path, &mut |mut entry| {
                entry.mtime = None;
                each(entry)
            })
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            self.opens.fetch_add(1, AtomicOrdering::Relaxed);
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

    let base = card("folder-real-mtime-persist");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[(b"INAM", "Compass")]);
    put(&base, "/music/a.wav", &sound);
    put(&base, "/music/b.wav", &sound);
    let size = sound.len() as u64;
    let real_ts = 1_712_345_678u64;
    let fs = NoListMtimeFs { card: base, ts: real_ts, mtime_calls: AtomicUsize::new(0), opens: AtomicUsize::new(0) };

    let songs = Cache::default();
    let dirs = DirStatsCache::default();
    songs.load(&fs);
    dirs.load(&fs);
    let cancel = AtomicBool::new(false);

    // Phase 0 shallow read never calls fs.mtime.
    let shallow = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    assert_eq!(fs.mtime_calls.load(AtomicOrdering::Relaxed), 0);
    assert_eq!(shallow.listing.songs[0].modified, 0);

    // Phase 1 probe stores real mtime once per file.
    let asks = vec![SongProbe { name: "a.wav".into(), size, modified: 0, codec: Codec::Wav }];
    let probed = probe_batch(&fs, "/music", asks, &songs, &cancel, None, &|| false);
    assert_eq!(probed.len(), 1);
    assert_eq!(fs.mtime_calls.load(AtomicOrdering::Relaxed), 1);
    assert!(songs.find("/music/a.wav", size, real_ts).is_some(), "stored exact real ts");
    assert!(songs.find("/music/a.wav", size, 0).is_some(), "list mtime: None hits stored real ts");
    assert!(songs.find("/music/a.wav", size, real_ts + 50).is_none(), "different real mtime misses");

    // Cached shallow read does zero opens or mtime calls.
    let mtimes_before = fs.mtime_calls.load(AtomicOrdering::Relaxed);
    let opens_before = fs.opens.load(AtomicOrdering::Relaxed);
    let second = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    assert_eq!(fs.mtime_calls.load(AtomicOrdering::Relaxed), mtimes_before);
    assert_eq!(fs.opens.load(AtomicOrdering::Relaxed), opens_before);
    assert!(second.listing.songs.iter().any(|song| song.name == "a.wav" && song.is_probed()));

    // Synchronous read_cached persists real mtime for b.wav only.
    let mtimes_before = fs.mtime_calls.load(AtomicOrdering::Relaxed);
    let full = read_cached(&fs, "/music", &songs, &|| {}).unwrap();
    assert_eq!(full.songs.len(), 2);
    assert_eq!(fs.mtime_calls.load(AtomicOrdering::Relaxed), mtimes_before + 1);
    assert!(songs.find("/music/b.wav", size, real_ts).is_some());
    assert!(songs.find("/music/b.wav", size, real_ts + 50).is_none());
}

#[test]
fn probe_batch_skips_cache_save_while_audio_active_and_saves_when_silent() {
    use crate::music::cache::FLUSH_BATCH;
    use crate::storage::MUSIC_FILE;

    let fs = TrackedFs::on("folder-probe-audio-defer");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[(b"INAM", "Pulse")]);
    let mut asks = Vec::new();
    for i in 0..(FLUSH_BATCH + 2) {
        let name = format!("t{i:02}.wav");
        put(&fs.card, &format!("/music/{name}"), &sound);
        let stat = fs.stat(&format!("/music/{name}")).unwrap();
        asks.push(SongProbe { name, size: stat.size, modified: stat.mtime.unwrap_or(0), codec: Codec::Wav });
    }

    // Active audio skips mid-enrich cache save and keeps dirty flag.
    let songs = Cache::default();
    songs.load(&fs);
    let audio_active = AtomicBool::new(true);
    let probed = probe_all(&fs, &asks, &songs, Some(&audio_active));
    assert!(!probed.is_empty());
    assert!(songs.is_dirty(), "probed songs stay dirty in RAM");
    assert!(fs.stat(MUSIC_FILE).is_err(), "no TSV write while audio plays");

    // Silent batch persists cache once pending writes reach flush batch.
    let silent_fs = TrackedFs::on("folder-probe-silent-save");
    for ask in &asks {
        put(&silent_fs.card, &format!("/music/{}", ask.name), &sound);
    }
    let silent_songs = Cache::default();
    silent_songs.load(&silent_fs);
    let silent_audio = AtomicBool::new(false);
    let silent_asks: Vec<SongProbe> = asks
        .into_iter()
        .map(|mut ask| {
            let stat = silent_fs.stat(&format!("/music/{}", ask.name)).unwrap();
            ask.modified = stat.mtime.unwrap_or(0);
            ask
        })
        .collect();
    let silent_probed = probe_all(&silent_fs, &silent_asks, &silent_songs, Some(&silent_audio));
    assert!(!silent_probed.is_empty());
    assert!(silent_fs.stat(MUSIC_FILE).is_ok(), "silent probe persists cache when threshold met");
}
