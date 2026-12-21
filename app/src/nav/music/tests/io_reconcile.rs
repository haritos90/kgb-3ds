use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use server::card::dirs;
use server::music::player::Command;
use server::music::resume::{self, Resume, ResumeSource};
use server::paths;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::storage::{DIRS_FILE, MUSIC_FILE, MUSIC_RESUME_FILE};
use server::time::Formats;
use ui::model::{Key, Tab, Top, Touch};

use super::super::cache::IDLE_FLUSH;
use super::caching::spied_music;
use super::{ended, music, names, read_ahead};
use crate::tests::{Bench, Gate, answered, card, settled, wav};
use crate::whole::FsExt;

/// Card wrapper injecting a transient `stat` error on one path.
pub(super) struct StatErrorFs {
    pub(super) inner: Arc<dyn Fs>,
    pub(super) target: String,
    pub(super) fail: AtomicBool,
    pub(super) kind: io::ErrorKind,
}

impl Fs for StatErrorFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if self.fail.load(Ordering::Relaxed) && paths::is_same(path, &self.target) {
            return Err(io::Error::from(self.kind));
        }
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
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// Card wrapper blocking `stat` on one path behind a gate.
pub(super) struct StatGateFs {
    pub(super) inner: Arc<dyn Fs>,
    pub(super) target: String,
    pub(super) gate: Arc<Gate>,
}

impl Fs for StatGateFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if paths::is_same(path, &self.target) {
            self.gate.pass();
        }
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
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn flush_idle_defers_songs_and_dirs_while_audio_active_then_flushes_when_paused() {
    let (mut bench, spy) = spied_music("music-idle-flush-audio-defer", &["Alpha/a.wav"]);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);
    assert!(bench.nav.music.songs.needs_flush(), "probed song cache is dirty");
    assert!(bench.app.dirs.needs_flush(), "dir stats cache is dirty");
    assert!(spy.stat(MUSIC_FILE).is_err());
    assert!(spy.stat(DIRS_FILE).is_err());

    // Start playback so audio_active_flag() stays true.
    bench.press(Key::A);
    settled(&bench.app);
    assert!(bench.app.music.audio_active_flag().load(Ordering::Relaxed));

    // Advance past IDLE_FLUSH while playing: neither multi-MiB cache writes.
    let now = Instant::now();
    bench.screens_at(now);
    bench.screens_at(now + IDLE_FLUSH + Duration::from_secs(2));
    assert!(spy.stat(MUSIC_FILE).is_err(), "songs cache deferred while playing");
    assert!(spy.stat(DIRS_FILE).is_err(), "dirs cache deferred while playing");
    assert!(bench.nav.music.songs.needs_flush());
    assert!(bench.app.dirs.needs_flush());

    // Pause audio so audio_active turns false: idle flush persists both.
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    assert!(!bench.app.music.audio_active_flag().load(Ordering::Relaxed));
    bench.screens_at(now + IDLE_FLUSH + Duration::from_secs(3));
    assert!(spy.stat(MUSIC_FILE).is_ok(), "songs cache flushed after pause");
    assert!(spy.stat(DIRS_FILE).is_ok(), "dirs cache flushed after pause");
    bench.app.music.quit();
}

#[test]
fn transient_stat_error_preserves_playlists_and_resume_while_not_found_and_folder_clear() {
    let inner = card("music-transient-stat-safe");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music/FolderTrack.wav").unwrap();
    inner.write_all("/music/good.wav", &wav()).unwrap();

    // Transient error on good.wav must never mark or prune it.
    let faulty = Arc::new(StatErrorFs {
        inner: inner.clone(),
        target: "/music/good.wav".into(),
        fail: AtomicBool::new(true),
        kind: io::ErrorKind::Other,
    });
    let saved = Resume {
        track_path: "/music/good.wav".into(),
        title: "Good".into(),
        artist: String::new(),
        elapsed_ms: 4_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(inner.as_ref(), &saved).unwrap();

    let mut bench = Bench::on(faulty.clone());
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();

    // Boot load_verified saw ErrorKind::Other: resume file stays intact on SD.
    assert!(inner.stat(MUSIC_RESUME_FILE).is_ok(), "transient error preserves resume file");
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/good.wav"));

    // Transient error keeps track; NotFound and folder mark missing.
    let list_id = bench.nav.music.playlists.create("Safe", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/good.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/missing.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/FolderTrack.wav").unwrap();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert!(!bench.nav.music.is_playlist_track_missing(&list_id, "/music/good.wav"));
    assert!(bench.nav.music.is_playlist_track_missing(&list_id, "/music/missing.wav"));
    assert!(bench.nav.music.is_playlist_track_missing(&list_id, "/music/FolderTrack.wav"));
    assert_eq!(bench.nav.music.playlist_missing_count(&list_id), 2);

    // Pruning without cached check also preserves transient-error track.
    bench.nav.music.playlist_io.invalidate_checked();
    bench.nav.music.remove_missing_from_playlist(&bench.app, &list_id);
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/good.wav"]);

    // Directory path at resume track_path clears resume file cleanly.
    let dir_resume = Resume { track_path: "/music/FolderTrack.wav".into(), ..saved.clone() };
    resume::save(inner.as_ref(), &dir_resume).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none(), "folder resume path is discarded");
    assert!(inner.stat(MUSIC_RESUME_FILE).is_err(), "folder resume file is cleared");

    // NotFound at resume track_path also clears resume file cleanly.
    let missing_resume = Resume { track_path: "/music/missing.wav".into(), ..saved };
    resume::save(inner.as_ref(), &missing_resume).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none(), "NotFound resume path is discarded");
    assert!(inner.stat(MUSIC_RESUME_FILE).is_err(), "NotFound resume file is cleared");
}

#[test]
fn leaving_playlist_cancels_in_flight_check_without_poisoning_state() {
    let inner = card("music-playlist-check-cancel");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music").unwrap();
    inner.write_all("/music/a.wav", &wav()).unwrap();
    inner.write_all("/music/b.wav", &wav()).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/a.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    read_ahead(&mut bench);
    let list_id = bench.nav.music.playlists.create("Long", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/a.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/gone.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(3));
    bench.screens();

    // Open playlist with async worker paused inside stat.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();
    bench.press(Key::Down);
    bench.press(Key::A);
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "playlist check never reached stat");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancel = bench.nav.music.playlist_io.check_cancel_flag().expect("active check cancel flag");
    assert!(!cancel.load(Ordering::Relaxed));

    // Leaving playlist flips cancel immediately and discards partial check.
    bench.press(Key::B);
    assert!(cancel.load(Ordering::Relaxed), "leaving playlist cancelled in-flight check");
    // Move cursor off Long before draining cancelled check.
    bench.press(Key::Up);
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.playlist_io.is_check_free() {
        assert!(Instant::now() < deadline, "cancelled playlist check never exited");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!bench.nav.music.playlist_io.has_checked(), "cancelled check never poisoned checked state");

    // Re-entering playlist runs a fresh complete check cleanly.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert!(bench.nav.music.playlist_io.has_checked());
    assert_eq!(bench.nav.music.playlist_missing_count(&list_id), 1);
}

#[test]
fn finished_ring_overflow_invalidates_dirs_songs_covers_library_playlists_resume_and_files() {
    let mut bench = music("music-ring-overflow-sweep", &["AlbumA/a.wav", "AlbumB/b.wav"]);
    // Populate folders, songs, library, playlists check, resume, and Files listing.
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);
    bench.press(Key::B);
    bench.screens();
    assert!(bench.nav.music.folders.has("/music/AlbumA"));
    assert!(!bench.nav.music.songs.is_empty());
    assert!(!bench.app.dirs.find("/music/AlbumA").unwrap().is_dirty);

    // Populate Artists library index.
    bench.tap(Touch::Filter(1));
    bench.screens();
    assert!(!bench.nav.music.library_freshness.is_stale());

    // Populate playlist missing check.
    let list_id = bench.nav.music.playlists.create("Watch", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/AlbumA/a.wav").unwrap();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert!(bench.nav.music.playlist_io.has_checked());

    // Populate covers cache for AlbumA/a.wav.
    bench.nav.music.covers.sync(&bench.app, Some("/music/AlbumA/a.wav"), "/music");
    assert_eq!(bench.nav.music.covers.track_cache_len(), 1);
    assert_eq!(bench.nav.music.covers.folder_cache_len(), 1);

    // Populate idle resume pointing at AlbumA/a.wav.
    let saved = Resume {
        track_path: "/music/AlbumA/a.wav".into(),
        title: "a".into(),
        artist: String::new(),
        elapsed_ms: 2_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_some());

    // Visit Files at root and place an untracked marker file.
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench.app.sd.write_all("/pre-marker.txt", b"ok").unwrap();

    // Unrelated burst under capacity keeps music caches and Files intact.
    for i in 0..8 {
        bench
            .app
            .state
            .begin(Job::new(Kind::Upload, Subject::Path(format!("/other/ok{i:02}.bin"))), 0, Reach::Anywhere)
            .end(JobEnd::Done);
    }
    bench.nav.follow_browse_changes(&bench.app);
    assert!(!bench.app.dirs.find("/music/AlbumA").unwrap().is_dirty, "under capacity stays surgical");
    assert!(bench.nav.music.folders.has("/music/AlbumA"));
    assert_eq!(bench.nav.music.covers.track_cache_len(), 1);
    assert!(!bench.nav.music.library_freshness.is_stale());
    assert!(bench.nav.music.resume.saved().is_some());
    let Top::Files(before_overflow) = bench.screens().0.body else { panic!("not Files") };
    assert!(!before_overflow.rows.rows.iter().any(|row| row.name == "pre-marker.txt"));

    // Re-populate playlist check cleared by the unrelated upload above.
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    assert!(bench.nav.music.playlist_io.has_checked());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();

    // Write marker after Files settled so only overflow reloads it.
    bench.app.sd.write_all("/overflow-marker.txt", b"ok").unwrap();
    bench.screens();
    let Top::Files(pre_burst) = bench.screens().0.body else { panic!("not Files") };
    assert!(!pre_burst.rows.rows.iter().any(|row| row.name == "overflow-marker.txt"));

    // Delete resumed file behind an evicted job, then overflow ring.
    bench.app.sd.remove_file("/music/AlbumA/a.wav").unwrap();
    ended(&bench.app.state, Kind::Delete, "/music/AlbumA/a.wav");
    for i in 0..34 {
        bench
            .app
            .state
            .begin(Job::new(Kind::Upload, Subject::Path(format!("/other/f{i:02}.bin"))), 0, Reach::Anywhere)
            .end(JobEnd::Done);
    }

    // One follow_browse_changes sweep catches overflow and invalidates every cache.
    bench.nav.follow_browse_changes(&bench.app);
    assert!(bench.app.dirs.find("/music/AlbumA").unwrap().is_dirty, "dirs marked dirty on overflow");
    assert_eq!(bench.nav.music.songs.len(), 0, "songs forgotten on overflow");
    assert!(!bench.nav.music.folders.has("/music/AlbumA"), "folders RAM cache cleared");
    assert_eq!(bench.nav.music.covers.track_cache_len(), 0, "covers track cache cleared");
    assert_eq!(bench.nav.music.covers.folder_cache_len(), 0, "covers folder cache cleared");
    assert!(bench.nav.music.library_freshness.is_stale(), "library marked stale");
    assert!(!bench.nav.music.playlist_io.has_checked(), "playlist checked invalidated");
    assert!(bench.nav.music.is_stale, "Folders listing marked stale");

    // Next frames reload Files and re-verify idle resume cleanly.
    bench.screens();
    let Top::Files(after_overflow) = bench.screens().0.body else { panic!("not Files") };
    assert!(
        after_overflow.rows.rows.iter().any(|row| row.name == "overflow-marker.txt"),
        "overflow reloaded Files listing"
    );
    bench.nav.tick(&bench.app, true);
    assert!(bench.nav.music.resume.saved().is_none(), "overflow re-verify cleared deleted resume");
    assert!(bench.app.sd.stat(MUSIC_RESUME_FILE).is_err(), "overflow re-verify removed stale resume file");
}
