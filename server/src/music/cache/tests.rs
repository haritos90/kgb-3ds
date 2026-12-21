mod under;

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use super::format::{PATH_BYTES_MAX, decode, encode};
use super::*;
use crate::music::Codec;
use crate::music::tests::{card, put};
use crate::platform::{Entry, FileRead, FileWrite, Space};

fn song(title: &str, artist: &str, album: &str, track: Option<u32>, codec: Codec) -> Cached {
    song_disc(title, artist, album, None, track, codec)
}

fn song_disc(title: &str, artist: &str, album: &str, disc: Option<u32>, track: Option<u32>, codec: Codec) -> Cached {
    let tags = Tags { title: title.into(), artist: artist.into(), album: album.into(), track, disc, ..Tags::default() };
    Cached::Song { tags, format: Format { codec, rate: 44_100, channels: 2, kbps: 320, frames: Some(441_000) } }
}

/// Recomputes a valid trailer over `body` for negative parser tests.
fn signed(body: &str, count: usize) -> Vec<u8> {
    format!("{body}end\t{count}\t{:08x}\n", crc32fast::hash(body.as_bytes())).into_bytes()
}

/// Card wrapper failing `MUSIC_FILE` opens while `fail` is set.
struct FailingCacheFs {
    card: crate::host::HostFs,
    fail: AtomicBool,
    kind: io::ErrorKind,
}

impl Fs for FailingCacheFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if path == MUSIC_FILE && self.fail.load(AtomicOrdering::Relaxed) {
            return Err(io::Error::from(self.kind));
        }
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

#[test]
fn round_trips_playable_unplayable_and_escaped_text() {
    let fs = card("cache-round-trip");
    let first = Cache::default();
    first.load(&fs);
    assert!(!first.is_dirty(), "missing file stays clean");
    assert!(!first.save(&fs).unwrap());
    let mp3 = song_disc("Tab\tTitle\\Slash", "Line\nBreak", "Return\rAlbum", Some(2), Some(7), Codec::Mp3);
    let wav = Cached::Song {
        tags: Tags::default(),
        format: Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: None },
    };
    let flac = song("Lossless", "Tide", "Drive", Some(2), Codec::Flac);
    let ogg = song("Vorbis", "Ferry", "Harbour", Some(3), Codec::Ogg);
    let bad = Cached::Unplayable { format: "MP3" };
    let bad_flac = Cached::Unplayable { format: "FLAC" };
    let bad_ogg = Cached::Unplayable { format: "OGG" };
    first.put("/music/Harbour FM/01.mp3".into(), 1000, 1_700_000_001, mp3.clone());
    first.put("/music/raw.wav".into(), 2000, 0, wav.clone());
    first.put("/music/lossless.flac".into(), 3000, 1_700_000_003, flac.clone());
    first.put("/music/stream.ogg".into(), 4000, 1_700_000_004, ogg.clone());
    first.put("/music/broken.mp3".into(), 12, 1_700_000_002, bad.clone());
    first.put("/music/broken.flac".into(), 14, 1_700_000_005, bad_flac.clone());
    first.put("/music/broken.ogg".into(), 16, 1_700_000_006, bad_ogg.clone());
    assert!(first.is_dirty());
    assert!(first.save(&fs).unwrap());
    assert!(!first.is_dirty());
    assert!(!first.save(&fs).unwrap(), "clean cache writes nothing");

    let second = Cache::default();
    second.load(&fs);
    assert!(!second.is_dirty());
    assert_eq!(second.find("/music/Harbour FM/01.mp3", 1000, 1_700_000_001), Some(mp3));
    assert_eq!(second.find("/music/raw.wav", 2000, 0), Some(wav));
    assert_eq!(second.find("/music/lossless.flac", 3000, 1_700_000_003), Some(flac));
    assert_eq!(second.find("/music/stream.ogg", 4000, 1_700_000_004), Some(ogg));
    assert_eq!(second.find("/music/broken.mp3", 12, 1_700_000_002), Some(bad));
    assert_eq!(second.find("/music/broken.flac", 14, 1_700_000_005), Some(bad_flac));
    assert_eq!(second.find("/music/broken.ogg", 16, 1_700_000_006), Some(bad_ogg));
    assert!(!second.is_dirty(), "cache hits do not dirty the file");
}

#[test]
fn size_or_mtime_change_misses_and_overwrites_previous_entry() {
    let cache = Cache::default();
    let old = song("Old", "A", "B", Some(1), Codec::Mp3);
    let retagged = song("Retagged", "A", "B", Some(1), Codec::Mp3);
    let resized = song("Resized", "A", "B", Some(2), Codec::Mp3);
    cache.put("/music/a.mp3".into(), 100, 1_700_000_000, old.clone());
    assert_eq!(cache.find("/music/a.mp3", 100, 1_700_000_000), Some(old));
    assert_eq!(cache.find("/music/a.mp3", 100, 1_700_000_005), None, "same size with newer mtime misses");
    assert_eq!(cache.find("/music/a.mp3", 200, 1_700_000_000), None, "different size misses");
    cache.put("/music/a.mp3".into(), 100, 1_700_000_005, retagged.clone());
    assert_eq!((cache.len(), cache.find("/music/a.mp3", 100, 1_700_000_005)), (1, Some(retagged)));
    cache.put("/music/a.mp3".into(), 200, 1_700_000_005, resized.clone());
    assert_eq!((cache.len(), cache.find("/music/a.mp3", 200, 1_700_000_005)), (1, Some(resized)));
}

#[test]
fn corrupt_truncated_old_and_unknown_version_files_recover_cleanly() {
    let fs = card("cache-corrupt");
    let valid = Cache::default();
    valid.load(&fs);
    valid.put("/music/a.mp3".into(), 500, 42, song("Harbour", "Tide", "Drive", None, Codec::Mp3));
    valid.save(&fs).unwrap();
    let good_bytes = card::read_capped(&fs, MUSIC_FILE, FILE_BYTES_MAX).unwrap();
    let good_text = String::from_utf8(good_bytes.clone()).unwrap();

    let mut bad_title_crc = good_bytes.clone();
    bad_title_crc[good_text.find("Harbour").unwrap()] ^= 1;

    let mut bad_hex_crc = good_bytes.clone();
    let hex_at = bad_hex_crc.len() - 2;
    bad_hex_crc[hex_at] = if bad_hex_crc[hex_at] == b'0' { b'1' } else { b'0' };

    let re_header = |version: u32| {
        let swapped = good_text.replacen("music\t2\n", &format!("music\t{version}\n"), 1);
        let (body, _) = swapped.split_at(swapped.strip_suffix('\n').unwrap().rfind('\n').unwrap() + 1);
        signed(body, 1)
    };
    let v1 = re_header(1);
    let v3 = re_header(3);

    let cases: [(&str, &[u8]); 7] = [
        ("truncated", &good_bytes[..good_bytes.len() / 2]),
        ("bad-title-crc", &bad_title_crc),
        ("bad-hex-crc", &bad_hex_crc),
        ("garbage", b"\xff\xfenot-utf8"),
        ("old-v1", &v1),
        ("unknown-v3", &v3),
        ("wrong-magic", b"other\t2\nend\t0\t00000000\n"),
    ];
    for (name, bad) in cases {
        put(&fs, MUSIC_FILE, bad);
        let cache = Cache::default();
        cache.load(&fs);
        assert!(cache.is_empty(), "{name}: bad file ignored");
        assert!(cache.is_dirty() && cache.should_save(), "{name}: marked for rebuild");
        cache.put("/music/rebuilt.mp3".into(), 77, 9, song("Rebuilt", "", "", None, Codec::Mp3));
        assert!(cache.save(&fs).unwrap(), "{name}: rebuilt file writes");
        let check = Cache::default();
        check.load(&fs);
        assert!(check.find("/music/rebuilt.mp3", 77, 9).is_some(), "{name}: rebuilt file reads back");
    }
}

#[test]
fn transient_load_io_error_preserves_on_disk_cache_until_recovered() {
    for kind in [io::ErrorKind::OutOfMemory, io::ErrorKind::ResourceBusy] {
        let base = card(&format!("cache-transient-{kind:?}"));
        let seeded = Cache::default();
        seeded.load(&base);
        seeded.put("/music/1.mp3".into(), 10, 1, song("One", "", "", None, Codec::Mp3));
        seeded.put("/music/2.mp3".into(), 20, 2, song("Two", "", "", None, Codec::Mp3));
        seeded.save(&base).unwrap();
        let before = card::read_capped(&base, MUSIC_FILE, FILE_BYTES_MAX).unwrap();

        let fs = FailingCacheFs { card: base, fail: AtomicBool::new(true), kind };
        let cache = Cache::default();
        cache.load(&fs);
        assert!(!cache.is_loaded(), "{kind:?}: transient error must not mark loaded");

        // Probing while unloaded must never overwrite the disk cache.
        cache.put("/music/3.mp3".into(), 30, 3, song("Three", "", "", None, Codec::Mp3));
        assert!(!cache.should_save());
        assert!(!cache.save(&fs).unwrap(), "{kind:?}: save refuses to wipe unloaded cache");
        assert!(!cache.flush(&fs).unwrap(), "{kind:?}: flush still refuses while error persists");
        assert_eq!(card::read_capped(&fs.card, MUSIC_FILE, FILE_BYTES_MAX).unwrap(), before);

        // Once cleared, flush reloads, merges and saves all three.
        fs.fail.store(false, AtomicOrdering::Relaxed);
        assert!(cache.flush(&fs).unwrap(), "{kind:?}: flush recovers once card answers");
        assert!(cache.is_loaded() && !cache.is_dirty());

        let reloaded = Cache::default();
        reloaded.load(&fs.card);
        assert!(reloaded.find("/music/1.mp3", 10, 1).is_some());
        assert!(reloaded.find("/music/2.mp3", 20, 2).is_some());
        assert!(reloaded.find("/music/3.mp3", 30, 3).is_some());
    }
}

#[test]
fn capacity_bound_evicts_least_recently_used_and_preserves_order() {
    let fs = card("cache-lru");
    let cache = Cache::with_limit(3);
    cache.load(&fs);
    let entry = |title: &str| song(title, "", "", None, Codec::Mp3);
    cache.put("/music/1.mp3".into(), 1, 1, entry("1"));
    cache.put("/music/2.mp3".into(), 2, 2, entry("2"));
    cache.put("/music/3.mp3".into(), 3, 3, entry("3"));
    assert!(cache.find("/music/1.mp3", 1, 1).is_some());
    cache.put("/music/4.mp3".into(), 4, 4, entry("4"));
    assert_eq!(cache.len(), 3);
    assert!(cache.find("/music/2.mp3", 2, 2).is_none(), "oldest untouched evicted");
    assert!(cache.find("/music/1.mp3", 1, 1).is_some());
    assert!(cache.find("/music/3.mp3", 3, 3).is_some());
    assert!(cache.find("/music/4.mp3", 4, 4).is_some());
    cache.save(&fs).unwrap();

    let reloaded = Cache::with_limit(3);
    reloaded.load(&fs);
    assert!(reloaded.find("/music/1.mp3", 1, 1).is_some());
    assert!(reloaded.find("/music/4.mp3", 4, 4).is_some());
    reloaded.put("/music/5.mp3".into(), 5, 5, entry("5"));
    assert_eq!(reloaded.len(), 3);
    assert!(reloaded.find("/music/3.mp3", 3, 3).is_none());
    assert!(reloaded.find("/music/5.mp3", 5, 5).is_some());
}

#[test]
fn forget_evicts_targeted_paths_even_before_first_load() {
    let fs = card("cache-forget");
    let first = Cache::default();
    first.load(&fs);
    let entry = |title: &str| song(title, "", "", None, Codec::Mp3);
    first.put("/music/Radios/a.mp3".into(), 10, 1, entry("A"));
    first.put("/music/Radios/Sub/b.mp3".into(), 20, 2, entry("B"));
    first.put("/music/Rock/c.mp3".into(), 30, 3, entry("C"));
    first.save(&fs).unwrap();

    let second = Cache::default();
    second.forget("/music/Radios/Sub/b.mp3");
    second.forget("/Music/radios");
    second.forget("/music/Radios/a.mp3");
    assert_eq!(second.inner.locked().forgotten.len(), 1, "subsumed scopes deduplicated");
    second.load(&fs);
    assert!(second.find("/music/Radios/a.mp3", 10, 1).is_none());
    assert!(second.find("/music/Radios/Sub/b.mp3", 20, 2).is_none());
    assert!(second.find("/music/Rock/c.mp3", 30, 3).is_some());
    assert!(second.is_dirty(), "forgotten loaded rows dirty the cache");

    second.forget("/music/Rock/c.mp3");
    assert!(second.is_empty());
}

#[test]
fn save_enforces_byte_budget_and_file_too_large_marks_dirty() {
    let fs = card("cache-byte-budget");
    let budget = 290;
    let cache = Cache::with_bounds(10, budget);
    cache.load(&fs);
    for n in 0..8u64 {
        let path = format!("/music/album/track_{n:02}.mp3");
        cache.put(
            path,
            100 + n,
            50 + n,
            song(&format!("Title {n}"), "Artist", "Album", Some(n as u32 + 1), Codec::Mp3),
        );
    }
    assert!(cache.save(&fs).unwrap());
    let written = card::read_capped(&fs, MUSIC_FILE, FILE_BYTES_MAX).unwrap();
    assert!(written.len() <= budget, "written {} exceeded {budget}", written.len());

    let reloaded = Cache::default();
    reloaded.load(&fs);
    assert!(!reloaded.is_empty() && reloaded.len() < 8, "kept newest rows within budget");
    assert!(reloaded.find("/music/album/track_07.mp3", 107, 57).is_some(), "newest row kept");
    assert!(reloaded.find("/music/album/track_00.mp3", 100, 50).is_none(), "oldest row dropped");

    let oversized = vec![b'x'; FILE_BYTES_MAX as usize + 1];
    put(&fs, MUSIC_FILE, &oversized);
    let recovering = Cache::default();
    recovering.load(&fs);
    assert!(recovering.is_empty());
    assert!(recovering.is_dirty(), "oversized file marked dirty for rewrite");
    assert!(recovering.save(&fs).unwrap());
    let after = card::read_capped(&fs, MUSIC_FILE, FILE_BYTES_MAX).unwrap();
    assert!(after.len() < 128, "rebuilt cleanly within budget");
}

#[test]
fn paths_past_limit_or_relative_are_rejected_without_truncation() {
    let fs = card("cache-path-limit");
    let cache = Cache::default();
    cache.load(&fs);
    let at_limit = format!("/{}", "a".repeat(PATH_BYTES_MAX - 1));
    let over_limit = format!("/{}", "b".repeat(PATH_BYTES_MAX));
    let truncated_prefix = over_limit[..PATH_BYTES_MAX].to_string();
    let entry = song("T", "", "", None, Codec::Mp3);
    cache.put(at_limit.clone(), 10, 1, entry.clone());
    cache.put(over_limit.clone(), 20, 2, entry.clone());
    cache.put("music/relative.mp3".into(), 30, 3, entry.clone());
    assert_eq!(cache.len(), 1);
    assert!(cache.find(&at_limit, 10, 1).is_some());
    assert!(cache.find(&over_limit, 20, 2).is_none());
    assert!(cache.find(&truncated_prefix, 20, 2).is_none());
    cache.save(&fs).unwrap();

    let reloaded = Cache::default();
    reloaded.load(&fs);
    assert_eq!(reloaded.len(), 1);
    assert!(reloaded.find(&at_limit, 10, 1).is_some());
    assert!(reloaded.find(&truncated_prefix, 20, 2).is_none());
}

#[test]
fn fat32_case_insensitive_keys_match_and_deduplicate() {
    let fs = card("cache-fat32-case");
    let first = Cache::default();
    first.load(&fs);
    let old = song("Old", "", "", None, Codec::Mp3);
    let updated = song("New", "", "", None, Codec::Mp3);
    first.put("/music/Radios/01.mp3".into(), 100, 10, old.clone());
    assert_eq!(first.find("/MUSIC/radios/01.mp3", 100, 10), Some(old));
    first.put("/MUSIC/radios/01.mp3".into(), 100, 10, updated.clone());
    assert_eq!(first.len(), 1, "case variant updates in place");
    assert_eq!(first.find("/music/Radios/01.mp3", 100, 10), Some(updated.clone()));
    first.save(&fs).unwrap();

    let second = Cache::default();
    let fresher = song("Fresher", "", "", None, Codec::Mp3);
    second.put("/music/RADIOS/01.mp3".into(), 100, 10, fresher.clone());
    second.load(&fs);
    assert_eq!(second.len(), 1);
    assert_eq!(second.find("/music/radios/01.mp3", 100, 10), Some(fresher));
}

#[test]
fn concurrent_forget_epoch_blocks_stale_put() {
    let cache = Cache::default();
    let old = song("Old", "", "", None, Codec::Mp3);
    let fresh = song("Fresh", "", "", None, Codec::Mp3);
    let before = cache.epoch();
    cache.forget("/music/a.mp3");
    assert_ne!(cache.epoch(), before);
    cache.put_if_current("/music/a.mp3".into(), 100, 1, old, before);
    assert!(cache.find("/music/a.mp3", 100, 1).is_none(), "stale probe skipped");

    let after = cache.epoch();
    cache.put_if_current("/music/a.mp3".into(), 100, 1, fresh.clone(), after);
    assert_eq!(cache.find("/music/a.mp3", 100, 1), Some(fresh));
}

#[test]
fn debounced_writes_and_folder_counts_round_trip_and_invalidate_ancestors() {
    let fs = card("cache-counts-debounce");
    let cache = Cache::default();
    cache.load(&fs);
    for n in 0..FLUSH_BATCH - 1 {
        cache.put(format!("/music/s{n}.mp3"), 10, 1, song(&format!("S{n}"), "", "", None, Codec::Mp3));
        assert!(!cache.should_save(), "below batch threshold at {n}");
    }
    let epoch = cache.epoch();
    let radios = FolderCount { songs: 4, is_capped: false };
    let coastal = FolderCount { songs: 2, is_capped: false };
    let big = FolderCount { songs: 2000, is_capped: true };
    let radio_trap = FolderCount { songs: 1, is_capped: false };
    cache.put_folder_count_if_current("/music/Radios".into(), 100, radios, epoch);
    assert!(cache.should_save(), "reached FLUSH_BATCH writes");
    cache.put_folder_count_if_current("/music/Radios/Coastal".into(), 101, coastal, epoch);
    cache.put_folder_count_if_current("/music/Big".into(), 102, big, epoch);
    cache.put_folder_count_if_current("/music/Radio".into(), 103, radio_trap, epoch);
    assert!(cache.save(&fs).unwrap());
    assert!(!cache.should_save() && cache.pending_writes() == 0);

    // Persisted counts reload and respect mtime + pre-load ancestor invalidation.
    let reloaded = Cache::default();
    reloaded.forget("/music/Radios/Coastal/new.mp3");
    reloaded.load(&fs);
    assert_eq!(reloaded.find_folder_count("/music/Radios", 100), None, "ancestor evicted");
    assert_eq!(reloaded.find_folder_count("/music/Radios/Coastal", 101), None, "parent evicted");
    assert_eq!(reloaded.find_folder_count("/music/Big", 102), Some(big), "sibling kept");
    assert_eq!(reloaded.find_folder_count("/music/Big", 999), None, "mtime change misses");
    assert_eq!(reloaded.find_folder_count("/music/Radio", 103), Some(radio_trap), "prefix trap kept");

    // Reconciling a stale child updates it and drops its ancestor.
    let epoch = reloaded.epoch();
    reloaded.put_folder_count_if_current("/music/Radios".into(), 100, radios, epoch);
    reloaded.put_folder_count_if_current("/music/Radios/Coastal".into(), 101, coastal, epoch);
    let updated = FolderCount { songs: 3, is_capped: false };
    reloaded.reconcile_folder_count("/music/Radios/Coastal", updated, epoch);
    assert_eq!(reloaded.find_folder_count("/music/Radios/Coastal", 101), Some(updated));
    assert_eq!(reloaded.find_folder_count("/music/Radios", 100), None, "ancestor cleared on reconcile");
}

#[test]
fn tsv_edge_cases_cover_empty_escaped_paths_crlf_and_lone_backslash() {
    let empty = encode(&[], FILE_BYTES_MAX as usize);
    let rows = decode(empty.as_bytes(), ENTRIES_MAX).unwrap();
    assert!(rows.is_empty());

    let tricky_path = "/music/a\tb\\c\nd\re.mp3";
    let tricky = Row {
        path: tricky_path.into(),
        modified: 77,
        kind: RowKind::Entry { size: 42, entry: Cached::Unplayable { format: "MP3" } },
    };
    let encoded = encode(&[tricky], FILE_BYTES_MAX as usize);
    let decoded = decode(encoded.as_bytes(), ENTRIES_MAX).unwrap();
    assert_eq!(decoded.len(), 1);
    assert_eq!((decoded[0].path.as_str(), decoded[0].modified), (tricky_path, 77));

    let crlf_body = "music\t2\r\nu\t/music/a.mp3\t10\t0\tMP3\r\n";
    let crlf = format!("{crlf_body}end\t1\t{:08x}\r\n", crc32fast::hash(crlf_body.as_bytes()));
    assert!(decode(crlf.as_bytes(), ENTRIES_MAX).is_none());
    let crlf_unix_tail = signed(crlf_body, 1);
    assert!(decode(&crlf_unix_tail, ENTRIES_MAX).is_none());

    let lone_slash = signed("music\t2\nu\t/music/a\\\t10\t0\tMP3\n", 1);
    assert!(decode(&lone_slash, ENTRIES_MAX).is_none());

    let zero_disc = signed("music\t2\ns\t/music/a.mp3\t10\t0\tMP3\t44100\t2\t320\t\t0\t1\tT\tA\tB\n", 1);
    assert!(decode(&zero_disc, ENTRIES_MAX).is_none());
    let zero_track = signed("music\t2\ns\t/music/a.mp3\t10\t0\tMP3\t44100\t2\t320\t\t1\t0\tT\tA\tB\n", 1);
    assert!(decode(&zero_track, ENTRIES_MAX).is_none());
}

#[test]
fn zero_mtime_matches_real_mtime_on_same_size_while_nonzero_mismatch_invalidates() {
    let cache = Cache::default();
    let zero_stored = song("From Music", "Band", "Disk", Some(1), Codec::Mp3);
    let real_stored = song("From Probe", "Band", "Disk", Some(2), Codec::Flac);

    // Stored modified = 0 hits real non-zero mtime.
    cache.put("/music/zero.mp3".into(), 1024, 0, zero_stored.clone());
    assert_eq!(cache.find("/music/zero.mp3", 1024, 1_700_000_500), Some(zero_stored));
    assert_eq!(cache.find("/music/zero.mp3", 2048, 1_700_000_500), None, "size mismatch still misses");

    // Stored real mtime hits modified = 0 lookup.
    cache.put("/music/real.flac".into(), 4096, 1_000, real_stored.clone());
    assert_eq!(cache.find("/music/real.flac", 4096, 0), Some(real_stored.clone()));
    assert_eq!(cache.find("/music/real.flac", 8192, 0), None, "size mismatch still misses");

    // Distinct non-zero mtimes still invalidate re-tagged files.
    assert_eq!(cache.find("/music/real.flac", 4096, 1_000), Some(real_stored));
    assert_eq!(cache.find("/music/real.flac", 4096, 2_000), None, "non-zero mtime change invalidates");
}

#[test]
fn album_artist_round_trips_and_legacy_rows_without_column_load() {
    let fs = card("cache-album-artist");
    let first = Cache::default();
    first.load(&fs);
    let tags = Tags {
        title: "Guest Song".into(),
        artist: "Sea Band feat. Guest".into(),
        album_artist: "Sea\tBand\\Live".into(),
        album: "Waves".into(),
        track: Some(2),
        disc: Some(1),
    };
    let format = Format { codec: Codec::Mp3, rate: 44_100, channels: 2, kbps: 320, frames: Some(441_000) };
    let tagged = Cached::Song { tags, format };
    first.put("/music/02.mp3".into(), 500, 77, tagged.clone());
    assert!(first.save(&fs).unwrap());

    let reloaded = Cache::default();
    reloaded.load(&fs);
    assert_eq!(reloaded.find("/music/02.mp3", 500, 77), Some(tagged));

    // Legacy 13-column and empty 14-column rows both decode cleanly.
    let legacy = signed(
        "music\t2\ns\t/music/old.mp3\t10\t5\tMP3\t44100\t2\t192\t\t1\t2\tT\tA\tB\n\
         s\t/music/empty.mp3\t12\t6\tMP3\t44100\t2\t192\t\t1\t3\tT2\tA2\tB2\t\n",
        2,
    );
    let rows = decode(&legacy, ENTRIES_MAX).unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let RowKind::Entry { entry: Cached::Song { tags, .. }, .. } = row.kind else { panic!("expected song") };
        assert!(tags.album_artist.is_empty());
    }
    let extra = signed("music\t2\ns\t/music/x.mp3\t10\t0\tMP3\t44100\t2\t320\t\t1\t1\tT\tA\tB\tAA\tX\n", 1);
    let bad_esc = signed("music\t2\ns\t/music/x.mp3\t10\t0\tMP3\t44100\t2\t320\t\t1\t1\tT\tA\tB\tAA\\\n", 1);
    assert!(decode(&extra, ENTRIES_MAX).is_none() && decode(&bad_esc, ENTRIES_MAX).is_none());
}
