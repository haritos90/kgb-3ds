mod progressive;
mod sorting;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::browse::DirStatsCache;
use crate::card::FOLDER_ENTRIES_MAX;
use crate::music::cache::{Cache, Cached, FLUSH_BATCH};
use crate::music::tests::{Counting, card, put, tone, wav};
use crate::platform::{FileRead, FileWrite, Fs, Space};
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

/// Lists `path`, then probes its songs, as Music does.
fn read(fs: &dyn Fs, path: &str, songs: &Cache) -> io::Result<Listing> {
    read_with(fs, path, songs, &DirStatsCache::default())
}

fn read_with(fs: &dyn Fs, path: &str, songs: &Cache, dirs: &DirStatsCache) -> io::Result<Listing> {
    let cancel = AtomicBool::new(false);
    let mut listing = read_shallow(fs, path, songs, dirs, &cancel, &|| false)?.listing;
    let ask = |song: &Song| SongProbe {
        name: song.name.clone(),
        size: song.size,
        modified: song.modified,
        codec: song.codec,
    };
    loop {
        let asks: Vec<SongProbe> = listing.songs.iter().filter(|song| !song.is_probed()).map(ask).collect();
        if asks.is_empty() {
            break;
        }
        for (name, probed) in probe_batch(fs, path, asks, songs, &cancel, None, &|| false) {
            let at = listing.songs.iter().position(|song| song.name == name).unwrap();
            match probed {
                SongProbed::Song(song) => listing.songs[at] = song,
                SongProbed::Unplayable(other) => {
                    listing.songs.remove(at);
                    listing.others.push(other);
                }
            }
        }
    }
    sort_songs(&mut listing.songs);
    Ok(listing)
}

/// Card wrapper counting `list` calls and writes to `MUSIC_FILE`.
struct TrackedFs {
    card: crate::host::HostFs,
    lists: AtomicUsize,
    cache_writes: AtomicUsize,
}

impl TrackedFs {
    fn on(name: &str) -> TrackedFs {
        TrackedFs { card: card(name), lists: AtomicUsize::new(0), cache_writes: AtomicUsize::new(0) }
    }

    fn lists(&self) -> usize {
        self.lists.load(AtomicOrdering::Relaxed)
    }

    fn cache_writes(&self) -> usize {
        self.cache_writes.load(AtomicOrdering::Relaxed)
    }
}

impl Fs for TrackedFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.lists.fetch_add(1, AtomicOrdering::Relaxed);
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
    let listing = read(&fs, "/music", &Cache::default()).unwrap();
    let folders: Vec<&str> = listing.folders.iter().map(|folder| folder.name.as_str()).collect();
    assert_eq!(folders, ["Bonus", "Empty"]);
    let titles: Vec<&str> = listing.songs.iter().map(|song| song.track.title.as_str()).collect();
    assert_eq!(titles, ["Harbour Lights", "Salt and Static", "a untagged"]);
    let details: Vec<&str> = listing.songs.iter().map(|song| song.track.detail.as_str()).collect();
    assert_eq!(details, ["Coastal Drive", "Northbound Tide", ""]);
    assert!(listing.songs.iter().all(|song| song.track.millis == Some(1000)));
    assert_eq!(listing.songs[0].track.path, "/music/z.wav");
    let others: Vec<(&str, &str)> = listing.others.iter().map(|other| (other.name.as_str(), other.format)).collect();
    assert_eq!(others, [("Night Market.m4a", "AAC"), ("broken.mp3", "MP3")]);
    assert_eq!(listing.tracks().len(), 3);
}

#[test]
fn a_missing_folder_says_so_and_an_empty_one_is_empty() {
    let fs = card("folder-missing");
    assert!(read(&fs, "/music", &Cache::default()).is_err());
    put(&fs, "/music/notes.txt", b"text");
    assert!(read(&fs, "/music", &Cache::default()).unwrap().is_empty());
}

#[test]
fn it_gives_way_before_the_folder_and_each_song_it_reads() {
    let fs = card("folder-give-way");
    let sound = wav(&tone(8000, 440.0, 0.1, 1), 8000, 1, &[]);
    put(&fs, "/music/a.wav", &sound);
    put(&fs, "/music/b.mp3", b"not a song");
    put(&fs, "/music/Live/c.wav", &sound);
    put(&fs, "/music/Night Market.m4a", b"aac");
    put(&fs, "/music/cover.jpg", b"picture");
    let (songs, dirs, cancel) = (Cache::default(), DirStatsCache::default(), AtomicBool::new(false));
    songs.load(&fs);
    dirs.load(&fs);
    let ways = std::cell::Cell::new(0);
    let give_way = || {
        ways.set(ways.get() + 1);
        false
    };
    let listing = read_shallow(&fs, "/music", &songs, &dirs, &cancel, &give_way).unwrap().listing;
    assert_eq!(ways.get(), 1, "the folder alone");
    let mut left: Vec<SongProbe> = listing
        .songs
        .iter()
        .map(|song| SongProbe { name: song.name.clone(), size: song.size, modified: song.modified, codec: song.codec })
        .collect();
    assert_eq!(left.len(), 2);
    while !left.is_empty() {
        let probed = probe_batch(&fs, "/music", left.clone(), &songs, &cancel, None, &give_way);
        left.drain(..probed.len());
    }
    assert_eq!(ways.get(), 3, "each song");
}

#[test]
fn a_folder_past_the_cap_opens_and_lists_the_cap_alone() {
    let fs = Counting::on("folder-cap");
    put(&fs.card, "/music/cover.jpg", b"picture");
    for n in 0..FOLDER_ENTRIES_MAX {
        put(&fs.card, &format!("/music/{n:04}.wav"), b"not a song");
    }
    let (songs, dirs, cancel) = (Cache::default(), DirStatsCache::default(), AtomicBool::new(false));
    let read = || read_shallow(&fs, "/music", &songs, &dirs, &cancel, &|| false).unwrap();
    let at_cap = read();
    assert_eq!((at_cap.listing.songs.len(), at_cap.is_capped), (FOLDER_ENTRIES_MAX, false), "nothing cut");
    put(&fs.card, &format!("/music/{FOLDER_ENTRIES_MAX:04}.wav"), b"not a song");
    let past = read();
    assert_eq!((past.listing.songs.len(), past.is_capped), (FOLDER_ENTRIES_MAX, true), "one cut");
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

    let (cache, dirs) = (Cache::default(), DirStatsCache::default());
    dirs.load(&fs);
    let opened = fs.opens();
    let read = |cache: &Cache| read_with(&fs, "/music", cache, &dirs).unwrap();
    let first = read(&cache);
    assert_eq!(fs.opens(), opened + 3, "missing cache open plus two probed songs");
    assert_eq!(first.songs[0].track.title, "Harbour Old");

    let before = fs.opens();
    let second = read(&cache);
    assert_eq!(fs.opens(), before, "in-memory cache hits skip all opens");
    assert_eq!(second, first);

    // Flush simulates exit; restart opens only the cache file.
    assert!(cache.flush(&fs).unwrap());
    let restarted = Cache::default();
    let before_restart = fs.opens();
    let third = read(&restarted);
    assert_eq!(fs.opens(), before_restart + 1, "only music-v1 opened on restart");
    assert_eq!(third, first);

    // Identical byte size with newer mtime automatically re-probes.
    put(&fs.card, "/music/a.wav", &retagged);
    set_mtime(&fs.card, "/music/a.wav", 1_700_000_010);
    let before_retag = fs.opens();
    let fourth = read(&restarted);
    assert_eq!(fs.opens(), before_retag + 1, "same-size mtime bump re-opened");
    assert_eq!(fourth.songs[0].track.title, "Harbour New");

    // Changed byte size re-probes only the updated song.
    let longer = tone(8000, 440.0, 0.4, 1);
    let updated = wav(&longer, 8000, 1, &[(b"INAM", "Harbour Remix"), (b"ITRK", "1")]);
    put(&fs.card, "/music/a.wav", &updated);
    let before_update = fs.opens();
    let fifth = read(&restarted);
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
    read(&fs, "/music/small", &cache).unwrap();
    assert_eq!(fs.cache_writes(), 0, "small folder read must not rewrite cache file");
    assert_eq!(cache.pending_writes(), 3);

    read(&fs, "/music/big", &cache).unwrap();
    assert_eq!(fs.cache_writes(), 1, "crossing FLUSH_BATCH writes once");
    assert!(!cache.is_dirty() && cache.pending_writes() == 0);

    put(&fs.card, "/music/small/extra.wav", &sound);
    read(&fs, "/music/small", &cache).unwrap();
    assert_eq!(fs.cache_writes(), 1, "single extra probe waits for flush");
    assert!(cache.is_dirty());
    assert!(cache.flush(&fs).unwrap());
    assert_eq!(fs.cache_writes(), 2, "flush persists remaining dirty entry");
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
    let _ = read(&fs, "/music", &cache).unwrap();
    assert!(cache.find("/music/a.wav", old.len() as u64, mtime).is_none(), "stale probe must not poison cache");

    put(&fs.card, "/music/a.wav", &new);
    let mtime = fs.card.stat("/music/a.wav").unwrap().mtime.unwrap_or(0);
    let refreshed = read(&fs, "/music", &cache).unwrap();
    assert_eq!(refreshed.songs[0].track.title, "New Title!");
    assert!(cache.find("/music/a.wav", new.len() as u64, mtime).is_some());
}
