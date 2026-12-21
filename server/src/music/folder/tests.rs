mod progressive;
mod sorting;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::music::cache::FLUSH_BATCH;
use crate::music::tests::{Counting, card, put, tone, wav};
use crate::platform::{FileRead, FileWrite, Space};
use crate::storage::MUSIC_FILE;

/// Sets `path`'s modification time to `secs` since Unix epoch.
fn set_mtime(fs: &crate::host::HostFs, path: &str, secs: u64) {
    let real = fs.root().join(path.trim_start_matches('/'));
    std::fs::File::options()
        .write(true)
        .open(real)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .unwrap();
}

/// Card wrapper counting `list` calls and writes to `MUSIC_FILE`.
struct TrackedFs {
    card: crate::host::HostFs,
    lists: AtomicUsize,
    cache_writes: AtomicUsize,
    listed_paths: std::sync::Mutex<Vec<String>>,
}

impl TrackedFs {
    fn on(name: &str) -> TrackedFs {
        TrackedFs {
            card: card(name),
            lists: AtomicUsize::new(0),
            cache_writes: AtomicUsize::new(0),
            listed_paths: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn lists(&self) -> usize {
        self.lists.load(AtomicOrdering::Relaxed)
    }

    fn cache_writes(&self) -> usize {
        self.cache_writes.load(AtomicOrdering::Relaxed)
    }

    fn take_listed(&self) -> Vec<String> {
        std::mem::take(&mut *self.listed_paths.lock().unwrap())
    }
}

impl Fs for TrackedFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.lists.fetch_add(1, AtomicOrdering::Relaxed);
        self.listed_paths.lock().unwrap().push(path.to_string());
        self.card.list(path, each)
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
        if to == MUSIC_FILE {
            self.cache_writes.fetch_add(1, AtomicOrdering::Relaxed);
        }
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

#[test]
fn folders_then_songs_by_track_then_files_that_do_not_play() {
    let fs = card("folder-read");
    let second: &[(&[u8; 4], &str)] = &[(b"INAM", "Salt and Static"), (b"IART", "Northbound Tide"), (b"ITRK", "2")];
    let first: &[(&[u8; 4], &str)] = &[(b"INAM", "Harbour Lights"), (b"IPRD", "Coastal Drive"), (b"ITRK", "1")];
    let sound = tone(8000, 440.0, 1.0, 1);
    put(&fs, "/music/b.wav", &wav(&sound, 8000, 1, second));
    put(&fs, "/music/z.wav", &wav(&sound, 8000, 1, first));
    put(&fs, "/music/a untagged.wav", &wav(&sound, 8000, 1, &[]));
    put(&fs, "/music/broken.mp3", b"not a song");
    put(&fs, "/music/Night Market.m4a", b"aac");
    put(&fs, "/music/cover.jpg", b"picture");
    put(&fs, "/music/._b.wav", b"resource fork");
    put(&fs, "/music/Bonus/c.wav", &wav(&sound, 8000, 1, &[]));
    put(&fs, "/music/Bonus/notes.txt", b"text");
    put(&fs, "/music/Empty/notes.txt", b"text");
    let listing = read(&fs, "/music", &|| {}).unwrap();
    let folders: Vec<(&str, usize)> =
        listing.folders.iter().map(|folder| (folder.name.as_str(), folder.songs())).collect();
    assert_eq!(folders, [("Bonus", 1), ("Empty", 0)]);
    let titles: Vec<&str> = listing.songs.iter().map(|song| song.track.title.as_str()).collect();
    assert_eq!(titles, ["Harbour Lights", "Salt and Static", "a untagged"]);
    let details: Vec<&str> = listing.songs.iter().map(|song| song.track.detail.as_str()).collect();
    assert_eq!(details, ["Coastal Drive", "Northbound Tide", ""]);
    assert!(listing.songs.iter().all(|song| song.track.millis == Some(1000)));
    assert_eq!(listing.songs[0].track.path, "/music/z.wav");
    let others: Vec<(&str, &str)> = listing.others.iter().map(|other| (other.name.as_str(), other.format)).collect();
    assert_eq!(others, [("broken.mp3", "MP3"), ("Night Market.m4a", "AAC")]);
    assert_eq!(listing.tracks().len(), 3);
    assert_eq!(listing.song_count(), 4);
}

#[test]
fn a_missing_folder_says_so_and_an_empty_one_is_empty() {
    let fs = card("folder-missing");
    assert!(read(&fs, "/music", &|| {}).is_err());
    put(&fs, "/music/notes.txt", b"text");
    assert!(read(&fs, "/music", &|| {}).unwrap().is_empty());
}

#[test]
fn it_gives_way_before_each_song_and_each_folder_it_reads() {
    let fs = card("folder-give-way");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&fs, "/music/a.wav", &sound);
    put(&fs, "/music/b.mp3", b"not a song");
    put(&fs, "/music/Live/c.wav", &sound);
    put(&fs, "/music/Night Market.m4a", b"aac");
    put(&fs, "/music/cover.jpg", b"picture");
    let ways = std::cell::Cell::new(0);
    read(&fs, "/music", &|| ways.set(ways.get() + 1)).unwrap();
    assert_eq!(ways.get(), 3, "two songs and a folder");
}

#[test]
fn a_folder_past_the_cap_opens_and_lists_the_cap_alone() {
    let fs = Counting::on("folder-cap");
    put(&fs.card, "/music/cover.jpg", b"picture");
    for n in 0..FOLDER_ENTRIES_MAX {
        put(&fs.card, &format!("/music/{n:04}.wav"), b"not a song");
    }
    let rows = |listing: &Listing| listing.folders.len() + listing.songs.len() + listing.others.len();
    let at_cap = read(&fs, "/music", &|| {}).unwrap();
    assert_eq!((fs.opens(), rows(&at_cap)), (FOLDER_ENTRIES_MAX, FOLDER_ENTRIES_MAX), "nothing cut");
    put(&fs.card, &format!("/music/{FOLDER_ENTRIES_MAX:04}.wav"), b"not a song");
    let past = read(&fs, "/music", &|| {}).unwrap();
    assert_eq!((fs.opens(), rows(&past)), (2 * FOLDER_ENTRIES_MAX, FOLDER_ENTRIES_MAX), "one cut");
}

#[test]
fn nested_subfolders_count_recursively_and_respect_depth_cap() {
    let fs = card("folder-nested-counts");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&fs, "/music/root.wav", &sound);
    put(&fs, "/music/Radios/Coastal/Station A/a.wav", &sound);
    put(&fs, "/music/Radios/Coastal/Station A/b.wav", &sound);
    put(&fs, "/music/Radios/Coastal/Station B/c.wav", &sound);
    put(&fs, "/music/Radios/Inland/d.wav", &sound);
    put(&fs, "/music/Radios/.hidden/ignored.wav", &sound);
    put(&fs, "/music/Radios/Empty/notes.txt", b"none");
    put(&fs, "/music/EmptyTree/A/B/notes.txt", b"none");

    let at_cap = (1..=COUNT_DEPTH_MAX).map(|n| format!("d{n}")).collect::<Vec<_>>().join("/");
    put(&fs, &format!("/music/{at_cap}/inside.wav"), &sound);
    put(&fs, &format!("/music/{at_cap}/d9/too_deep.wav"), &sound);

    let ways = std::cell::Cell::new(0);
    let top = read(&fs, "/music", &|| ways.set(ways.get() + 1)).unwrap();
    let folders: Vec<(&str, usize)> = top.folders.iter().map(|folder| (folder.name.as_str(), folder.songs())).collect();
    assert_eq!(folders, [("d1", 1), ("EmptyTree", 0), ("Radios", 4)]);
    assert_eq!(top.song_count(), 6, "one direct plus five nested");
    assert!(ways.get() >= 15, "gives way before every nested folder");

    let radios = read(&fs, "/music/Radios", &|| {}).unwrap();
    let radio_folders: Vec<(&str, usize)> =
        radios.folders.iter().map(|folder| (folder.name.as_str(), folder.songs())).collect();
    assert_eq!(radio_folders, [("Coastal", 3), ("Empty", 0), ("Inland", 1)]);
    assert_eq!(radios.song_count(), 4);
}

#[test]
fn cached_read_skips_unchanged_songs_and_reprobes_changed_size_or_mtime() {
    let fs = Counting::on("folder-cached-read");
    let sound = tone(8000, 440.0, 0.2, 1);
    let tagged = wav(&sound, 8000, 1, &[(b"INAM", "Harbour Old"), (b"IART", "Tide"), (b"ITRK", "2")]);
    let retagged = wav(&sound, 8000, 1, &[(b"INAM", "Harbour New"), (b"IART", "Tide"), (b"ITRK", "2")]);
    assert_eq!(tagged.len(), retagged.len());
    put(&fs.card, "/music/a.wav", &tagged);
    set_mtime(&fs.card, "/music/a.wav", 1_700_000_000);
    put(&fs.card, "/music/broken.mp3", b"not a song");

    let cache = Cache::default();
    let first = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(fs.opens(), 3, "missing cache open plus two probed songs");
    assert_eq!(first.songs[0].track.title, "Harbour Old");

    let before = fs.opens();
    let second = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(fs.opens(), before, "in-memory cache hits skip all opens");
    assert_eq!(second, first);

    // Flush simulates exit; restart opens only the cache file.
    assert!(cache.flush(&fs).unwrap());
    let restarted = Cache::default();
    let before_restart = fs.opens();
    let third = read_cached(&fs, "/music", &restarted, &|| {}).unwrap();
    assert_eq!(fs.opens(), before_restart + 1, "only music-v1 opened on restart");
    assert_eq!(third, first);

    // Identical byte size with newer mtime automatically re-probes.
    put(&fs.card, "/music/a.wav", &retagged);
    set_mtime(&fs.card, "/music/a.wav", 1_700_000_010);
    let before_retag = fs.opens();
    let fourth = read_cached(&fs, "/music", &restarted, &|| {}).unwrap();
    assert_eq!(fs.opens(), before_retag + 1, "same-size mtime bump re-opened");
    assert_eq!(fourth.songs[0].track.title, "Harbour New");

    // Changed byte size re-probes only the updated song.
    let longer = tone(8000, 440.0, 0.4, 1);
    let updated = wav(&longer, 8000, 1, &[(b"INAM", "Harbour Remix"), (b"ITRK", "1")]);
    put(&fs.card, "/music/a.wav", &updated);
    let before_update = fs.opens();
    let fifth = read_cached(&fs, "/music", &restarted, &|| {}).unwrap();
    assert_eq!(fs.opens(), before_update + 1, "only changed song re-opened");
    assert_eq!((fifth.songs[0].track.title.as_str(), fifth.songs[0].number), ("Harbour Remix", Some(1)));
}

#[test]
fn debounced_cache_saves_batch_writes_and_flush_persists_remainder() {
    let fs = TrackedFs::on("folder-debounced-save");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    for n in 0..3 {
        put(&fs.card, &format!("/music/small/s{n}.wav"), &sound);
    }
    for n in 0..FLUSH_BATCH {
        put(&fs.card, &format!("/music/big/b{n:02}.wav"), &sound);
    }
    let cache = Cache::default();
    read_cached(&fs, "/music/small", &cache, &|| {}).unwrap();
    assert_eq!(fs.cache_writes(), 0, "small folder read must not rewrite cache file");
    assert_eq!(cache.pending_writes(), 3);

    read_cached(&fs, "/music/big", &cache, &|| {}).unwrap();
    assert_eq!(fs.cache_writes(), 1, "crossing FLUSH_BATCH writes once");
    assert!(!cache.is_dirty() && cache.pending_writes() == 0);

    put(&fs.card, "/music/small/extra.wav", &sound);
    read_cached(&fs, "/music/small", &cache, &|| {}).unwrap();
    assert_eq!(fs.cache_writes(), 1, "single extra probe waits for flush");
    assert!(cache.is_dirty());
    assert!(cache.flush(&fs).unwrap());
    assert_eq!(fs.cache_writes(), 2, "flush persists remaining dirty entry");
}

#[test]
fn cached_subfolder_counts_avoid_rewalks_and_invalidate_on_forget() {
    let fs = TrackedFs::on("folder-cached-counts");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&fs.card, "/music/Radios/Coastal/Station A/a.wav", &sound);
    put(&fs.card, "/music/Radios/Inland/b.wav", &sound);
    put(&fs.card, "/music/Rock/c.wav", &sound);

    let cache = Cache::default();
    let first = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    let folders: Vec<(&str, usize)> =
        first.folders.iter().map(|folder| (folder.name.as_str(), folder.songs())).collect();
    assert_eq!(folders, [("Radios", 2), ("Rock", 1)]);
    assert!(fs.lists() >= 5, "initial read walks nested subfolders");

    // Re-reading /music or drilling into Radios skips recursive walks.
    let before = fs.lists();
    let second = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(fs.lists(), before + 1, "only /music listed on re-entry");
    assert_eq!(second, first);

    let before_radios = fs.lists();
    let radios = read_cached(&fs, "/music/Radios", &cache, &|| {}).unwrap();
    assert_eq!(fs.lists(), before_radios + 1, "Coastal and Inland served from count cache");
    assert_eq!(radios.song_count(), 2);

    // Persisted counts survive restart without re-walking on boot.
    assert!(cache.flush(&fs).unwrap());
    let restarted = Cache::default();
    let before_boot = fs.lists();
    let booted = read_cached(&fs, "/music", &restarted, &|| {}).unwrap();
    assert_eq!(fs.lists(), before_boot + 1, "boot skips recursive walks via persisted counts");
    assert_eq!(booted, first);

    // Forgetting a deep song evicts ancestors, keeping Rock cached.
    put(&fs.card, "/music/Radios/Coastal/Station A/d.wav", &sound);
    restarted.forget("/music/Radios/Coastal/Station A/d.wav");
    fs.take_listed();
    let updated = read_cached(&fs, "/music", &restarted, &|| {}).unwrap();
    let listed = fs.take_listed();
    let counts: Vec<(&str, usize)> =
        updated.folders.iter().map(|folder| (folder.name.as_str(), folder.songs())).collect();
    assert_eq!(counts, [("Radios", 3), ("Rock", 1)]);
    assert!(!listed.iter().any(|path| path == "/music/Rock"), "unrelated sibling Rock stayed cached: {listed:?}");
}

#[test]
fn failed_subfolder_list_never_caches_zero_or_poisons_parent_count() {
    struct FailingListFs {
        card: crate::host::HostFs,
        blocked: &'static str,
        fail: AtomicBool,
        bump_child: AtomicBool,
    }

    impl Fs for FailingListFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.card.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            if path == self.blocked && self.fail.load(AtomicOrdering::Relaxed) {
                return Err(io::Error::from(io::ErrorKind::ResourceBusy));
            }
            let bump = self.bump_child.load(AtomicOrdering::Relaxed);
            self.card.list(path, &mut |mut entry| {
                if bump && entry.name == "Coastal" {
                    entry.mtime = Some(entry.mtime.unwrap_or(0) + 10);
                }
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

    let base = card("folder-failed-count");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&base, "/music/Radios/direct.wav", &sound);
    put(&base, "/music/Radios/Coastal/a.wav", &sound);
    put(&base, "/music/Radios/Coastal/b.wav", &sound);
    let radios_mtime = base.stat("/music/Radios").unwrap().mtime.unwrap_or(0);
    let coastal_mtime = base.stat("/music/Radios/Coastal").unwrap().mtime.unwrap_or(0);

    // Failed child list inside count_in must not cache bogus zero.
    let fs = FailingListFs {
        card: base,
        blocked: "/music/Radios/Coastal",
        fail: AtomicBool::new(true),
        bump_child: AtomicBool::new(false),
    };
    let cache = Cache::default();
    let _ = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(cache.find_folder_count("/music/Radios", radios_mtime), None, "partial parent count not cached");
    assert_eq!(cache.find_folder_count("/music/Radios/Coastal", coastal_mtime), None, "failed child not cached");

    // Once healthy, reading /music caches the true count (3).
    fs.fail.store(false, AtomicOrdering::Relaxed);
    let healthy = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(healthy.folders[0].songs(), 3);
    let expected = FolderCount { songs: 3, is_capped: false };
    assert_eq!(cache.find_folder_count("/music/Radios", radios_mtime), Some(expected));

    // Failed child walk inside read_with must not overwrite parent count.
    fs.bump_child.store(true, AtomicOrdering::Relaxed);
    fs.fail.store(true, AtomicOrdering::Relaxed);
    let partial = read_cached(&fs, "/music/Radios", &cache, &|| {}).unwrap();
    assert_eq!(partial.folders[0].songs(), 0);
    assert_eq!(cache.find_folder_count("/music/Radios", radios_mtime), Some(expected), "parent count kept intact");
}

#[test]
fn concurrent_forget_during_probe_does_not_poison_cache() {
    struct RacingFs {
        card: crate::host::HostFs,
        cache: Arc<Cache>,
        fired: AtomicBool,
    }

    impl Fs for RacingFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.card.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.card.list(path, each)
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            let file = self.card.open(path)?;
            if path == "/music/a.wav" && !self.fired.swap(true, AtomicOrdering::Relaxed) {
                self.cache.forget(path);
            }
            Ok(file)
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

    let card = card("folder-concurrent-forget");
    let sound = tone(8000, 440.0, 0.2, 1);
    let old = wav(&sound, 8000, 1, &[(b"INAM", "Old Title!")]);
    let new = wav(&sound, 8000, 1, &[(b"INAM", "New Title!")]);
    assert_eq!(old.len(), new.len());
    put(&card, "/music/a.wav", &old);
    let mtime = card.stat("/music/a.wav").unwrap().mtime.unwrap_or(0);

    let cache = Arc::new(Cache::default());
    let fs = RacingFs { card, cache: cache.clone(), fired: AtomicBool::new(false) };
    let _ = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert!(cache.find("/music/a.wav", old.len() as u64, mtime).is_none(), "stale probe must not poison cache");

    put(&fs.card, "/music/a.wav", &new);
    let mtime = fs.card.stat("/music/a.wav").unwrap().mtime.unwrap_or(0);
    let refreshed = read_cached(&fs, "/music", &cache, &|| {}).unwrap();
    assert_eq!(refreshed.songs[0].track.title, "New Title!");
    assert!(cache.find("/music/a.wav", new.len() as u64, mtime).is_some());
}
