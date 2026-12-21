mod budget;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::host::HostFs;
use crate::music::tags::Tags;
use crate::music::{Codec, Format};
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

fn card(name: &str) -> HostFs {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/server-unit").join(name);
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    HostFs::new(&dir).unwrap()
}

struct FailingFs {
    inner: HostFs,
    fail_reads: AtomicBool,
}

impl Fs for FailingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if self.fail_reads.load(Ordering::Relaxed) && path == PLAYLISTS_FILE {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if self.fail_reads.load(Ordering::Relaxed) && path == PLAYLISTS_FILE {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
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
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn favorites_always_exists_is_pinned_first_and_is_protected() {
    let store = Playlists::default();
    let lists = store.snapshot();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].id, FAVORITES_ID);
    assert!(lists[0].is_system);

    assert_eq!(store.rename(FAVORITES_ID, "Other", &[]), Err(PlaylistError::Protected));
    assert_eq!(store.delete(FAVORITES_ID), Err(PlaylistError::Protected));
    assert_eq!(store.create("Favorites", &["Favorites"]), Err(PlaylistError::DuplicateName));
    assert_eq!(store.create("  FAVORITES  ", &[]), Err(PlaylistError::DuplicateName));
}

#[test]
fn toggle_favorite_uses_case_insensitive_fat32_matching() {
    let store = Playlists::default();
    assert!(!store.is_favorite("/music/Song.mp3"));
    assert_eq!(store.toggle_favorite("/music/Song.mp3"), Ok(true));
    assert!(store.is_favorite("/music/Song.mp3"));
    assert!(store.is_favorite("/MUSIC/song.MP3"));
    assert_eq!(store.favorites_count(), 1);

    assert_eq!(store.toggle_favorite("/MUSIC/SONG.MP3"), Ok(false));
    assert!(!store.is_favorite("/music/Song.mp3"));
    assert_eq!(store.favorites_count(), 0);
}

#[test]
fn user_playlist_crud_dedup_and_reorder() {
    let store = Playlists::default();
    assert_eq!(store.create("   ", &[]), Err(PlaylistError::EmptyName));

    let id = store.create("Road Trip", &["Favorites"]).unwrap();
    assert_eq!(store.create("road trip", &["Favorites"]), Err(PlaylistError::DuplicateName));

    assert_eq!(store.add_track(&id, "/music/a.mp3"), Ok(true));
    assert_eq!(store.add_track(&id, "/MUSIC/A.MP3"), Ok(false));
    assert_eq!(store.add_track(&id, "/music/b.mp3"), Ok(true));
    assert_eq!(store.add_track(&id, "/music/c.mp3"), Ok(true));
    assert!(store.contains(&id, "/music/B.mp3"));
    assert_eq!(store.user_playlists_holding("/music/a.mp3"), 1);

    assert_eq!(store.move_track(&id, 2, 0), Ok(true));
    assert_eq!(store.playlist(&id).unwrap().tracks, ["/music/c.mp3", "/music/a.mp3", "/music/b.mp3"]);

    assert_eq!(store.remove_track(&id, "/MUSIC/A.MP3"), Ok(true));
    assert_eq!(store.playlist(&id).unwrap().tracks, ["/music/c.mp3", "/music/b.mp3"]);

    assert_eq!(store.rename(&id, "Night Drive", &["Favorites"]), Ok(()));
    assert_eq!(store.playlist(&id).unwrap().name, "Night Drive");

    assert_eq!(store.toggle_track(&id, "/music/b.mp3"), Ok(false));
    assert_eq!(store.toggle_track(&id, "/music/b.mp3"), Ok(true));

    assert_eq!(store.delete(&id), Ok(()));
    assert!(store.playlist(&id).is_none());
    assert_eq!(store.snapshot().len(), 1);
}

#[test]
fn crc32_round_trip_and_corrupt_rebuild_and_transient_error_safety() {
    let fs = card("playlists-roundtrip");
    let store = Playlists::default();
    store.load(&fs);
    assert!(store.is_loaded());

    store.toggle_favorite("/music/Star\tTrack.mp3").unwrap();
    let trip = store.create("Road\\Trip", &[]).unwrap();
    store.add_track(&trip, "/music/01.flac").unwrap();
    assert!(store.save(&fs).unwrap());
    assert!(!store.is_dirty());

    // Fresh store reads saved Favorites and user playlist accurately.
    let reloaded = Playlists::default();
    reloaded.load(&fs);
    assert!(reloaded.is_favorite("/MUSIC/STAR\tTRACK.MP3"));
    let lists = reloaded.snapshot();
    assert_eq!(lists.len(), 2);
    assert!(lists[0].is_system && lists[0].id == FAVORITES_ID);
    assert_eq!(lists[1].name, "Road\\Trip");
    assert_eq!(lists[1].tracks, ["/music/01.flac"]);

    // Transient read error preserves disk and replays pre-load edits.
    let faulty = FailingFs { inner: card("playlists-transient"), fail_reads: AtomicBool::new(false) };
    let initial = Playlists::default();
    initial.load(&faulty);
    let kept = initial.create("Kept", &[]).unwrap();
    initial.add_track(&kept, "/music/kept.mp3").unwrap();
    initial.save(&faulty).unwrap();

    faulty.fail_reads.store(true, Ordering::Relaxed);
    let resilient = Playlists::default();
    resilient.load(&faulty);
    assert!(!resilient.is_loaded());
    resilient.toggle_favorite("/music/new_fav.mp3").unwrap();
    assert!(!resilient.save(&faulty).unwrap(), "unloaded store must not overwrite disk");

    faulty.fail_reads.store(false, Ordering::Relaxed);
    assert!(resilient.flush(&faulty).unwrap());
    let merged = Playlists::default();
    merged.load(&faulty);
    assert!(merged.is_favorite("/music/new_fav.mp3"));
    assert!(merged.snapshot().iter().any(|list| list.name == "Kept" && list.tracks == ["/music/kept.mp3"]));

    // Corrupt checksum rebuilds cleanly with Favorites preserved.
    let corrupt_fs = card("playlists-corrupt");
    card::ensure_dirs(&corrupt_fs, dirs::APP).unwrap();
    card::write_whole(&corrupt_fs, PLAYLISTS_FILE, b"playlists\t1\np\tfavorites\ts\t\nend\t1\t00000000\n").unwrap();
    let rebuilt = Playlists::default();
    rebuilt.load(&corrupt_fs);
    assert!(rebuilt.is_loaded() && rebuilt.is_dirty());
    assert_eq!(rebuilt.snapshot().len(), 1);
    assert!(rebuilt.save(&corrupt_fs).unwrap());
}

#[test]
fn bounds_and_track_hydration_work_without_card_io() {
    let store = Playlists::default();
    for i in 1..PLAYLISTS_MAX {
        assert!(store.create(&format!("List {i}"), &[]).is_ok());
    }
    assert_eq!(store.create("Overflow", &[]), Err(PlaylistError::TooManyPlaylists));

    let id = store.snapshot()[1].id.clone();
    for i in 0..TRACKS_MAX {
        assert_eq!(store.add_track(&id, &format!("/music/s{i:04}.mp3")), Ok(true));
    }
    assert_eq!(store.add_track(&id, "/music/overflow.mp3"), Err(PlaylistError::TooManyTracks));
    assert_eq!(store.add_track(&id, "relative/bad.mp3"), Err(PlaylistError::InvalidPath));

    let cache = SongCache::default();
    let format = Format { codec: Codec::Mp3, rate: 44_100, channels: 2, kbps: 320, frames: Some(44_100 * 180) };
    let tags = Tags {
        title: "Harbour Lights".into(),
        artist: "Northbound Tide".into(),
        album: "Coastal Drive".into(),
        track: Some(1),
        disc: Some(1),
        ..Tags::default()
    };
    cache.put("/music/01.mp3".into(), 1000, 10, Cached::Song { tags, format });

    let hydrated = hydrate_track("/MUSIC/01.MP3", &cache);
    assert_eq!(hydrated.title, "Harbour Lights");
    assert_eq!(hydrated.detail, "Northbound Tide · Coastal Drive");
    assert_eq!(hydrated.millis, Some(180_000));

    let fallback = hydrate_track("/music/uncached_song.wav", &cache);
    assert_eq!(fallback.title, "uncached_song");
    assert_eq!(fallback.detail, "");
    assert_eq!(fallback.millis, None);
}

#[test]
fn preload_create_collision_remaps_ids_and_preserves_disk_playlists() {
    let fs = card("playlists-replay-remap");
    let seed = Playlists::default();
    seed.load(&fs);
    let disk_id = seed.create("Kept", &[]).unwrap();
    assert_eq!(disk_id, "u-1");
    seed.add_track(&disk_id, "/music/kept.mp3").unwrap();
    seed.save(&fs).unwrap();

    // Unloaded store creates provisional IDs colliding with disk u-1.
    let pending = Playlists::default();
    let fresh = pending.create("Fresh", &[]).unwrap();
    assert_eq!(fresh, "u-1");
    pending.add_track(&fresh, "/music/fresh.mp3").unwrap();
    pending.rename(&fresh, "Morning", &[]).unwrap();

    let temp = pending.create("Temp", &[]).unwrap();
    pending.add_track(&temp, "/music/temp.mp3").unwrap();
    pending.delete(&temp).unwrap();

    // Clashing name with disk Kept must not delete disk Kept.
    let clash = pending.create("Kept", &[]).unwrap();
    pending.add_track(&clash, "/music/wrong.mp3").unwrap();
    pending.delete(&clash).unwrap();

    pending.load(&fs);
    let lists = pending.snapshot();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[1].id, "u-1");
    assert_eq!(lists[1].name, "Kept");
    assert_eq!(lists[1].tracks, ["/music/kept.mp3"]);
    assert_eq!(lists[2].name, "Morning");
    assert_eq!(lists[2].tracks, ["/music/fresh.mp3"]);
}

#[test]
fn max_u64_id_case_variant_favorites_and_max_bytes_stay_safe() {
    // Max u64 user ID on disk never overflows next_id.
    let fs = card("playlists-max-u64");
    let max_id = format!("u-{}", u64::MAX);
    let body = format!("playlists\t1\np\tfavorites\ts\t\np\t{max_id}\tu\tHigh\n");
    let full = format!("{body}end\t2\t{:08x}\n", crc32fast::hash(body.as_bytes()));
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    card::write_whole(&fs, PLAYLISTS_FILE, full.as_bytes()).unwrap();

    let store = Playlists::default();
    store.load(&fs);
    assert_eq!(store.snapshot().len(), 2);
    let added = store.create("After", &[]).unwrap();
    assert_ne!(added, max_id);

    // Case-variant user ID "Favorites" is rejected by decoder.
    let bad_body = "playlists\t1\np\tfavorites\ts\t\np\tFavorites\tu\tFake\n";
    let bad = format!("{bad_body}end\t2\t{:08x}\n", crc32fast::hash(bad_body.as_bytes()));
    assert!(decode(bad.as_bytes()).is_none());

    // Custom max_bytes cap is honoured during load().
    let tiny = Playlists::with_max_bytes(16);
    tiny.load(&fs);
    assert!(tiny.is_loaded() && tiny.is_dirty());
    assert_eq!(tiny.snapshot().len(), 1);
}

#[test]
fn remap_prefix_handles_files_folders_case_insensitivity_and_dedup() {
    let store = Playlists::default();
    let list = store.create("Road", &[]).unwrap();
    store.toggle_favorite("/music/AlbumA/01.mp3").unwrap();
    store.toggle_favorite("/music/AlbumA/Disc 2/02.mp3").unwrap();
    store.toggle_favorite("/music/AlbumA2/keep.mp3").unwrap();
    store.add_track(&list, "/MUSIC/ALBuma/01.mp3").unwrap();
    store.add_track(&list, "/music/AlbumB/01.mp3").unwrap();
    store.add_track(&list, "/music/other.mp3").unwrap();

    // Folder rename remaps nested paths and deduplicates colliding targets.
    let changed = store.remap_prefix("/music/albuma", "/music/AlbumB");
    assert_eq!(changed, 3);
    assert!(store.is_dirty());
    assert!(store.is_favorite("/music/AlbumB/01.mp3"));
    assert!(store.is_favorite("/music/AlbumB/Disc 2/02.mp3"));
    assert!(!store.is_favorite("/music/AlbumA/01.mp3"));
    assert!(store.is_favorite("/music/AlbumA2/keep.mp3"), "sibling prefix stays untouched");
    assert_eq!(store.playlist(&list).unwrap().tracks, ["/music/AlbumB/01.mp3", "/music/other.mp3"]);

    // Case-insensitive single file rename remaps cleanly.
    assert_eq!(store.remap_prefix("/MUSIC/OTHER.MP3", "/music/renamed.mp3"), 1);
    assert_eq!(store.playlist(&list).unwrap().tracks, ["/music/AlbumB/01.mp3", "/music/renamed.mp3"]);
}

#[test]
fn remove_path_or_prefix_and_prune_missing_clean_favorites_and_playlists() {
    let store = Playlists::default();
    let list = store.create("Mix", &[]).unwrap();
    for path in ["/music/Sub/a.mp3", "/music/Sub/Nested/b.mp3", "/music/Sub2/c.mp3", "/music/keep.mp3"] {
        store.toggle_favorite(path).unwrap();
        store.add_track(&list, path).unwrap();
    }

    // Deleting /music/Sub removes nested tracks but spares /music/Sub2.
    assert_eq!(store.remove_path_or_prefix("/MUSIC/SUB"), 4);
    assert_eq!(store.playlist(FAVORITES_ID).unwrap().tracks, ["/music/Sub2/c.mp3", "/music/keep.mp3"]);
    assert!(!store.is_favorite("/music/Sub/a.mp3") && store.is_favorite("/music/Sub2/c.mp3"));

    // Prune missing removes absent paths without holding lock during callback.
    let pruned = store.prune_missing(&list, |path| {
        assert!(store.is_favorite("/music/keep.mp3"), "lock stays free during exists callback");
        path == "/music/keep.mp3"
    });
    assert_eq!(pruned, 1);
    assert_eq!(store.playlist(&list).unwrap().tracks, ["/music/keep.mp3"]);
    assert_eq!(store.prune_missing(FAVORITES_ID, |path| path == "/music/keep.mp3"), 1);
    assert!(!store.is_favorite("/music/Sub2/c.mp3"));
}

#[test]
fn preload_remap_and_delete_replay_on_load_and_noop_stays_clean() {
    let fs = card("playlists-preload-replay");
    let seed = Playlists::default();
    let list_id = seed.create("Road", &[]).unwrap();
    seed.toggle_favorite("/music/AlbumA/01.mp3").unwrap();
    seed.toggle_favorite("/music/drop.mp3").unwrap();
    seed.add_track(&list_id, "/music/AlbumA/01.mp3").unwrap();
    seed.add_track(&list_id, "/music/drop.mp3").unwrap();
    seed.flush(&fs).unwrap();

    // Matching pre-load ops replay on load and mark dirty.
    let replayed = Playlists::default();
    assert_eq!(replayed.remap_prefix("/music/AlbumA", "/music/AlbumB"), 0);
    assert_eq!(replayed.remove_path_or_prefix("/music/drop.mp3"), 0);
    replayed.load(&fs);
    assert!(replayed.needs_flush(), "matching pre-load replay marks dirty");
    assert!(replayed.is_favorite("/music/AlbumB/01.mp3"));
    assert!(!replayed.is_favorite("/music/drop.mp3"));
    assert_eq!(replayed.playlist(&list_id).unwrap().tracks, ["/music/AlbumB/01.mp3"]);

    // Non-matching pre-load ops replay cleanly without marking dirty.
    let untouched = Playlists::default();
    untouched.remap_prefix("/music/Other", "/music/Moved");
    untouched.remove_path_or_prefix("/music/missing.mp3");
    untouched.load(&fs);
    assert!(!untouched.needs_flush(), "non-matching pre-load ops stay clean");
    assert_eq!(untouched.playlist(&list_id).unwrap().tracks, ["/music/AlbumA/01.mp3", "/music/drop.mp3"]);

    // No-op folder-prefix remap leaves loaded store clean.
    assert_eq!(untouched.remap_prefix("/music/AlbumA", "/music/AlbumA"), 0);
    assert!(!untouched.needs_flush(), "identity folder remap stays clean");
}
