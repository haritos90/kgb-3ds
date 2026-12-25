use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use server::music::cache::{Cache as SongCache, Cached};
use server::music::folder::{Listing, Unplayable};
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::paths;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::{Job, JobEnd, Kind, Reach, State, Subject};
use server::storage::MUSIC_FILE;
use server::{archive, cci};
use ui::Label;
use ui::model::{Key, Tab, Top, Touch};

use super::super::cache::{FolderCache, IDLE_FLUSH, ROWS_MAX};
use super::{ended, music, names, read_ahead, top};
use crate::language;
use crate::tests::{Bench, answered, card, wav};
use crate::whole::FsExt;

/// Card wrapper counting directory lists and file opens.
pub(super) struct SpyFs {
    inner: Arc<dyn Fs>,
    lists: AtomicUsize,
    opens: AtomicUsize,
}

impl SpyFs {
    pub(super) fn on(name: &str) -> Arc<SpyFs> {
        Arc::new(SpyFs { inner: card(name), lists: AtomicUsize::new(0), opens: AtomicUsize::new(0) })
    }

    pub(super) fn lists(&self) -> usize {
        self.lists.load(Ordering::Relaxed)
    }

    pub(super) fn opens(&self) -> usize {
        self.opens.load(Ordering::Relaxed)
    }
}

impl Fs for SpyFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.lists.fetch_add(1, Ordering::Relaxed);
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.opens.fetch_add(1, Ordering::Relaxed);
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

/// A Music bench backed by `SpyFs` with firmware and `songs`.
pub(super) fn spied_music(name: &str, songs: &[&str]) -> (Bench, Arc<SpyFs>) {
    let spy = SpyFs::on(name);
    spy.mkdirs("/3ds/kgb").unwrap();
    answered().save(spy.as_ref(), server::time::Formats::default()).unwrap();
    spy.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    for song in songs {
        let path = format!("/music/{song}");
        spy.mkdirs(paths::parent(&path)).unwrap();
        spy.write_all(&path, &wav()).unwrap();
    }
    let mut bench = Bench::on(spy.clone());
    // Unsaved caches are written once idle long enough.
    bench.hold_clock();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    (bench, spy)
}

/// Completes a job with an explicit subject.
pub(super) fn ended_job(state: &Arc<State>, job: Job) {
    state.begin(job, 0, Reach::Anywhere).end(JobEnd::Done);
}

/// A WAV file carrying a fixed-length INFO title tag.
fn tagged_wav(title: &str) -> Vec<u8> {
    let samples = [0i16; 400];
    let data: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(8000u32.to_le_bytes());
    fmt.extend(16000u32.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    let mut list = b"INFO".to_vec();
    let mut value = title.as_bytes().to_vec();
    value.push(0);
    list.extend(b"INAM");
    list.extend((value.len() as u32).to_le_bytes());
    list.extend(&value);
    if value.len() % 2 == 1 {
        list.push(0);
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

#[test]
fn nested_folders_show_recursive_header_totals_and_are_not_empty() {
    let mut bench = music(
        "music-nested-header",
        &[
            "Radios/direct.wav",
            "Radios/Coastal/Station A/a.wav",
            "Radios/Coastal/Station B/b.wav",
            "Radios/Inland/c.wav",
        ],
    );
    bench.app.sd.mkdirs("/music/Empty").unwrap();
    bench.app.sd.write_all("/music/Empty/notes.txt", b"none").unwrap();
    ended(&bench.app.state, Kind::NewFolder, "/music/Empty");

    let Top::Files(root) = top(&mut bench) else { panic!("root with subfolders must not be empty") };
    assert_eq!(root.summary, language::counted(Label::CountSongs, 4));
    let meta: Vec<(&str, &str)> = root.rows.rows.iter().map(|row| (row.name.as_str(), row.meta.as_str())).collect();
    assert_eq!(meta, [("Empty", "0 songs"), ("Radios", "4 songs")]);

    bench.press(Key::Down);
    bench.press(Key::A);
    let Top::Files(radios) = top(&mut bench) else { panic!("not Radios list") };
    assert_eq!(radios.summary, language::counted(Label::CountSongs, 4), "direct plus nested songs");
    let meta: Vec<(&str, &str)> =
        radios.rows.rows.iter().take(2).map(|row| (row.name.as_str(), row.meta.as_str())).collect();
    assert_eq!(meta, [("Coastal", "2 songs"), ("Inland", "1 song")]);

    bench.press(Key::A);
    let Top::Files(coastal) = top(&mut bench) else { panic!("not Coastal list") };
    assert_eq!(coastal.summary, language::counted(Label::CountSongs, 2));
}

#[test]
fn folder_cache_revisits_parent_and_child_with_zero_card_reads() {
    let (mut bench, spy) = spied_music("music-folder-cache-revisit", &["Alpha/a.wav", "Beta/b.wav"]);
    assert_eq!(names(&mut bench), ["Alpha", "Beta"]);
    assert!(bench.nav.music.folders.has("/music"));
    assert!(spy.stat(MUSIC_FILE).is_err(), "no song probed at root yet");

    // First entry caches Alpha without immediate disk rewrite.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);
    assert!(bench.nav.music.folders.has("/music/Alpha"));
    assert!(spy.stat(MUSIC_FILE).is_err(), "single probed song stays debounced in memory");

    // Revisit parent and child with zero card I/O.
    let (lists_before, opens_before) = (spy.lists(), spy.opens());
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["Alpha", "Beta"]);
    assert_eq!(bench.nav.music.cursor.cursor(), 0, "cursor returns to Alpha");
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);
    assert_eq!((spy.lists(), spy.opens()), (lists_before, opens_before), "cached revisit does zero SD I/O");

    // An idle tick past IDLE_FLUSH persists the debounced cache off-thread.
    let now = Instant::now();
    bench.screens_at(now);
    bench.screens_at(now + IDLE_FLUSH + Duration::from_secs(1));
    assert!(spy.stat(MUSIC_FILE).is_ok(), "idle flush writes persistent cache");
}

#[test]
fn targeted_invalidation_keeps_sibling_folders_and_evicts_changed_songs() {
    let (mut bench, spy) = spied_music("music-targeted-invalidation", &["Alpha/a.wav", "Beta/b.wav"]);
    // Visit Alpha and Beta so all three folders stay cached.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["b"]);
    assert_eq!(bench.nav.music.folders.len(), 3);

    // Replace Alpha/a.wav with same-size bytes carrying a new title.
    let first = tagged_wav("First Title!");
    let second = tagged_wav("Other Title!");
    assert_eq!(first.len(), second.len());
    spy.write_all("/music/Alpha/a.wav", &first).unwrap();
    ended(&bench.app.state, Kind::Replace, "/music/Alpha/a.wav");
    bench.screens();
    assert!(bench.nav.music.folders.has("/music"), "ancestor kept via delta cache");
    assert!(!bench.nav.music.folders.has("/music/Alpha"), "changed folder evicted");
    assert!(bench.nav.music.folders.has("/music/Beta"), "unrelated sibling kept");

    // Going up lands on Beta, which still hits cache.
    bench.press(Key::B);
    bench.screens();
    assert_eq!(bench.nav.music.cursor.cursor(), 1, "cursor returns to Beta");
    let (lists_before, opens_before) = (spy.lists(), spy.opens());
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["b"]);
    assert_eq!((spy.lists(), spy.opens()), (lists_before, opens_before), "Beta stayed cached");

    // Re-entering Alpha reads the new title and caches it.
    bench.press(Key::B);
    bench.press(Key::Up);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["First Title!"]);

    // Same-size Replace still evicts the cached song metadata.
    spy.write_all("/music/Alpha/a.wav", &second).unwrap();
    ended(&bench.app.state, Kind::Replace, "/music/Alpha/a.wav");
    bench.screens();
    assert_eq!(names(&mut bench), ["Other Title!"]);

    // Copy clears folder cache and song metadata.
    bench.press(Key::B);
    assert_eq!(names(&mut bench), ["Alpha", "Beta"]);
    let copied = tagged_wav("CopiedTitle!");
    assert_eq!(copied.len(), second.len());
    spy.write_all("/music/Alpha/a.wav", &copied).unwrap();
    ended(&bench.app.state, Kind::Copy, "/downloads/a.wav");
    bench.screens();
    assert!(!bench.nav.music.folders.has("/music/Alpha"));
    assert!(!bench.nav.music.folders.has("/music/Beta"));
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["CopiedTitle!"], "Copy invalidates stale same-size song metadata");
}

#[test]
fn undo_rename_copy_convert_move_extract_and_batch_items_invalidate_song_cache() {
    let (mut bench, spy) = spied_music("music-song-invalidation", &["Alpha/a.wav", "Beta/b.wav"]);
    let titles = [
        "Title Alpha1",
        "Title Alpha2",
        "Title Alpha3",
        "Title Alpha4",
        "Title Alpha5",
        "Title Alpha6",
        "Title Alpha7",
        "Title Alpha8",
    ];
    let waves: Vec<Vec<u8>> = titles.iter().map(|title| tagged_wav(title)).collect();
    assert!(waves.iter().all(|bytes| bytes.len() == waves[0].len()));
    let size = waves[0].len() as u64;

    // Populate Alpha and Beta in the song metadata cache.
    spy.write_all("/music/Alpha/a.wav", &waves[0]).unwrap();
    spy.write_all("/music/Beta/b.wav", &waves[0]).unwrap();
    let beta_mtime = spy.mtime("/music/Beta/b.wav").unwrap_or(0);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), [titles[0]]);
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), [titles[0]]);
    bench.press(Key::B);
    bench.press(Key::Up);
    bench.press(Key::A);

    // Rename naming a sibling invalidates the whole folder, not Beta.
    spy.write_all("/music/Alpha/a.wav", &waves[1]).unwrap();
    ended(&bench.app.state, Kind::Rename, "/music/Alpha/source.wav");
    bench.screens();
    assert_eq!(names(&mut bench), [titles[1]]);
    assert!(bench.nav.music.songs.find("/music/Beta/b.wav", size, beta_mtime).is_some(), "Beta song cache kept");

    // Cross-folder Undo invalidates root song cache.
    spy.write_all("/music/Alpha/a.wav", &waves[2]).unwrap();
    ended(&bench.app.state, Kind::Undo, "/downloads/a.wav");
    bench.screens();
    assert_eq!(names(&mut bench), [titles[2]]);
    assert!(bench.nav.music.songs.find("/music/Beta/b.wav", size, beta_mtime).is_none(), "Undo evicted root cache");

    // Batch Delete with Subject::Items invalidates root song cache.
    spy.write_all("/music/Alpha/a.wav", &waves[3]).unwrap();
    ended_job(&bench.app.state, Job::new(Kind::Delete, Subject::Items(2)));
    bench.screens();
    assert_eq!(names(&mut bench), [titles[3]]);

    // Move invalidates root song cache when destination is unknown.
    spy.write_all("/music/Alpha/a.wav", &waves[4]).unwrap();
    ended(&bench.app.state, Kind::Move, "/downloads/a.wav");
    bench.screens();
    assert_eq!(names(&mut bench), [titles[4]]);

    // Extract uses Subject::Name and invalidates root song cache.
    spy.write_all("/music/Alpha/a.wav", &waves[5]).unwrap();
    ended_job(&bench.app.state, archive::job("/downloads/songs.zip"));
    bench.screens();
    assert_eq!(names(&mut bench), [titles[5]]);

    // Copy invalidates root song cache when destination is unknown.
    spy.write_all("/music/Alpha/a.wav", &waves[6]).unwrap();
    ended(&bench.app.state, Kind::Copy, "/downloads/a.wav");
    bench.screens();
    assert_eq!(names(&mut bench), [titles[6]]);

    // Convert uses Subject::Name and invalidates root song cache.
    spy.write_all("/music/Alpha/a.wav", &waves[7]).unwrap();
    ended_job(&bench.app.state, cci::job("sample.3ds"));
    bench.screens();
    assert_eq!(names(&mut bench), [titles[7]]);
}

#[test]
fn folder_cache_bounds_entries_by_lru_and_rows_max() {
    let mut cache = FolderCache::with_limit(2);
    let empty = Arc::new(Listing::default());
    cache.keep("/music/a".into(), empty.clone());
    cache.keep("/music/b".into(), empty.clone());
    assert!(cache.find("/music/a").is_some(), "touch a so b is oldest");
    cache.keep("/music/c".into(), empty);
    assert_eq!(cache.len(), 2);
    assert!(cache.has("/music/a") && !cache.has("/music/b") && cache.has("/music/c"));

    // Cumulative rows past ROWS_MAX evict oldest cached folders.
    let mut bounded = FolderCache::default();
    let per_folder = 2_000;
    let big = Arc::new(Listing {
        others: (0..per_folder).map(|n| Unplayable { name: format!("{n}.flac"), size: 1, format: "FLAC" }).collect(),
        ..Listing::default()
    });
    let count = ROWS_MAX / per_folder + 2;
    for n in 0..count {
        bounded.keep(format!("/music/dir{n}"), big.clone());
    }
    assert_eq!(bounded.len(), ROWS_MAX / per_folder);
    assert!(!bounded.has("/music/dir0") && !bounded.has("/music/dir1"));
    assert!(bounded.has(&format!("/music/dir{}", count - 1)));
}

#[test]
fn dirty_song_cache_flushes_on_clean_exit() {
    let (mut bench, spy) = spied_music("music-flush-exit", &["Alpha/a.wav", "Beta/b.wav"]);
    let first = tagged_wav("First Title!");
    let second = tagged_wav("Other Title!");
    assert_eq!(first.len(), second.len());
    let size = first.len() as u64;
    spy.write_all("/music/Alpha/a.wav", &first).unwrap();

    // Visit Alpha (persists music-v1), then switch to Beta.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["First Title!"]);
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["b"]);

    // Replace Alpha/a.wav while Beta stays shown (no Alpha read runs).
    spy.write_all("/music/Alpha/a.wav", &second).unwrap();
    ended(&bench.app.state, Kind::Replace, "/music/Alpha/a.wav");
    bench.nav.keep_music_cache(&bench.app);

    // Reloading music-v1 after restart sees Alpha/a.wav evicted and Beta/b.wav kept.
    let alpha_mtime = spy.mtime("/music/Alpha/a.wav").unwrap_or(0);
    let beta_mtime = spy.mtime("/music/Beta/b.wav").unwrap_or(0);
    let restarted = SongCache::default();
    restarted.load(spy.as_ref());
    assert!(restarted.find("/music/Alpha/a.wav", size, alpha_mtime).is_none(), "forgotten song flushed to disk");
    assert!(restarted.find("/music/Beta/b.wav", wav().len() as u64, beta_mtime).is_some(), "unchanged song kept");
}

#[test]
fn broad_file_jobs_evict_out_of_root_cached_playlist_tracks() {
    let (mut bench, spy) = spied_music("music-out-of-root-forget", &["Alpha/a.wav"]);
    spy.mkdirs("/other").unwrap();
    let sample = tagged_wav("Outside Hit!");
    spy.write_all("/other/track.wav", &sample).unwrap();
    let fmt = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(400) };
    let seed_outside = |bench: &Bench| {
        let tags = Tags { title: "Outside Hit!".into(), ..Tags::default() };
        bench.nav.music.songs.put(
            "/other/track.wav".into(),
            sample.len() as u64,
            0,
            Cached::Song { tags, format: fmt },
        );
    };

    for job in [
        Job::new(Kind::Copy, Subject::Path("/downloads/x.wav".into())),
        archive::job("/downloads/pack.zip"),
        Job::new(Kind::Undo, Subject::Path("/downloads/x.wav".into())),
        Job::new(Kind::Delete, Subject::Items(2)),
        Job::new(Kind::Rename, Subject::None),
        Job::new(Kind::Rename, Subject::Items(2)),
    ] {
        seed_outside(&bench);
        assert!(bench.nav.music.songs.peek("/other/track.wav").is_some());
        ended_job(&bench.app.state, job);
        bench.screens();
        assert!(bench.nav.music.songs.peek("/other/track.wav").is_none(), "broad job evicted out-of-root song");
    }

    // Eviction persists to disk so restarts drop stale out-of-root tags.
    seed_outside(&bench);
    bench.nav.music.songs.flush(spy.as_ref()).unwrap();
    ended_job(&bench.app.state, archive::job("/downloads/pack2.zip"));
    bench.nav.keep_music_cache(&bench.app);
    let restarted = SongCache::default();
    restarted.load(spy.as_ref());
    assert!(restarted.peek("/other/track.wav").is_none(), "out-of-root eviction flushed across restart");
}
