use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use server::card::dirs;
use server::lock::LockExt;
use server::music::player::{Command, Status};
use server::music::queue::Track;
use server::music::resume::{self, Resume, ResumeSource};
use server::paths;
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::storage::{DIRS_FILE, MUSIC_RESUME_FILE};
use server::time::Formats;
use ui::model::{Tab, Top, Touch};

use super::io_reconcile::{StatErrorFs, StatGateFs};
use super::{read_ahead, top};
use crate::tests::{Bench, Gate, answered, card, settled, wav};
use crate::whole::FsExt;

/// Card wrapper gating after `stat` completes on one path.
struct PostStatGateFs {
    inner: Arc<dyn Fs>,
    target: String,
    gate: Arc<Gate>,
}

impl Fs for PostStatGateFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let result = self.inner.stat(path);
        if paths::is_same(path, &self.target) {
            self.gate.pass();
        }
        result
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

fn push_overflow(bench: &Bench) {
    for i in 0..35 {
        bench
            .app
            .state
            .begin(Job::new(Kind::Upload, Subject::Path(format!("/other/ov{i:02}.bin"))), 0, Reach::Anywhere)
            .end(JobEnd::Done);
    }
}

#[test]
fn start_resume_preserves_resume_on_transient_stat_error_and_clears_on_missing_or_folder() {
    let inner = card("music-start-resume-transient");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music/FolderTrack.wav").unwrap();
    inner.write_all("/music/good.wav", &wav()).unwrap();

    let faulty = Arc::new(StatErrorFs {
        inner: inner.clone(),
        target: "/music/good.wav".into(),
        fail: AtomicBool::new(false),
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
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/good.wav"));

    // Transient stat error keeps resume on SD and RAM.
    faulty.fail.store(true, Ordering::Relaxed);
    bench.tap(Touch::Playing);
    assert!(matches!(top(&mut bench), Top::Files(_)), "stays on List on transient error");
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    assert!(bench.app.refusals.take_toast().is_some(), "toasts transient failure");
    assert_eq!(
        bench.nav.music.resume.saved().map(|item| item.track_path.as_str()),
        Some("/music/good.wav"),
        "transient error preserves saved resume in RAM"
    );
    assert!(inner.stat(MUSIC_RESUME_FILE).is_ok(), "transient error preserves resume on SD");

    // Once transient error clears, tapping Resume starts playback cleanly.
    faulty.fail.store(false, Ordering::Relaxed);
    bench.tap(Touch::Playing);
    assert!(matches!(top(&mut bench), Top::Playing(_)), "recovered Resume starts Playing");
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.app.music.quit();
    settled(&bench.app);

    // Directory path at start_resume clears resume in RAM and SD.
    let dir_saved = Resume { track_path: "/music/FolderTrack.wav".into(), ..saved.clone() };
    resume::save(inner.as_ref(), &dir_saved).unwrap();
    let dir_faulty = Arc::new(StatErrorFs {
        inner: inner.clone(),
        target: "/music/FolderTrack.wav".into(),
        fail: AtomicBool::new(true),
        kind: io::ErrorKind::Other,
    });
    let mut dir_bench = Bench::on(dir_faulty.clone());
    read_ahead(&mut dir_bench);
    dir_bench.tap(Touch::Tab(Tab::Music));
    dir_bench.screens();
    assert!(dir_bench.nav.music.resume.saved().is_some());
    dir_faulty.fail.store(false, Ordering::Relaxed);
    dir_bench.tap(Touch::Playing);
    dir_bench.screens();
    assert!(dir_bench.nav.music.resume.saved().is_none(), "folder start_resume clears RAM");
    assert!(inner.stat(MUSIC_RESUME_FILE).is_err(), "folder start_resume deletes SD file");

    // NotFound at start_resume clears resume in RAM and SD.
    resume::save(inner.as_ref(), &saved).unwrap();
    let mut missing_bench = Bench::on(inner.clone());
    read_ahead(&mut missing_bench);
    missing_bench.tap(Touch::Tab(Tab::Music));
    missing_bench.screens();
    assert!(missing_bench.nav.music.resume.saved().is_some());
    inner.remove_file("/music/good.wav").unwrap();
    missing_bench.tap(Touch::Playing);
    missing_bench.screens();
    assert!(missing_bench.nav.music.resume.saved().is_none(), "NotFound start_resume clears RAM");
    assert!(inner.stat(MUSIC_RESUME_FILE).is_err(), "NotFound start_resume deletes SD file");
}

#[test]
fn tree_walk_enrichment_defers_dirs_save_while_audio_active_and_saves_when_silent() {
    let seed = |name: &str| {
        let base = card(name);
        base.mkdirs(dirs::APP).unwrap();
        answered().save(base.as_ref(), Formats::default()).unwrap();
        base.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
        base.mkdirs("/music").unwrap();
        base.write_all("/music/play.wav", &wav()).unwrap();
        // 34 subfolders surpass DIRS_FLUSH_BATCH (32) during one tree walk.
        for i in 0..34 {
            let folder = format!("/music/Big/s{i:02}");
            base.mkdirs(&folder).unwrap();
            base.write_all(&format!("{folder}/a.wav"), &wav()).unwrap();
        }
        base
    };

    // Active audio skips dirs.save_quiet inside start_enrich TreeWalk.
    let playing_sd = seed("music-enrich-tree-audio-defer");
    let mut playing = Bench::on(playing_sd.clone());
    read_ahead(&mut playing);
    let track = Track { path: "/music/play.wav".into(), title: "play".into(), detail: String::new(), millis: None };
    playing.app.music.send(&playing.app, Command::Play { tracks: vec![track].into(), first: 0, seed: 1, start_ms: 0 });
    settled(&playing.app);
    assert!(playing.app.music.audio_active_flag().load(Ordering::Relaxed));
    playing.tap(Touch::Tab(Tab::Music));
    playing.screens();
    assert_eq!(playing.app.dirs.find("/music/Big").map(|stats| stats.recursive_songs), Some(34));
    assert!(playing.app.dirs.should_save(), "tree walk crossed flush batch while dirty");
    assert!(playing_sd.stat(DIRS_FILE).is_err(), "dirs-v1 save deferred during active audio");
    playing.app.music.quit();
    settled(&playing.app);

    // Silent tree walk writes dirs-v1 immediately inside start_enrich.
    let silent_sd = seed("music-enrich-tree-silent-save");
    let mut silent = Bench::on(silent_sd.clone());
    read_ahead(&mut silent);
    assert!(!silent.app.music.audio_active_flag().load(Ordering::Relaxed));
    silent.tap(Touch::Tab(Tab::Music));
    silent.screens();
    assert_eq!(silent.app.dirs.find("/music/Big").map(|stats| stats.recursive_songs), Some(34));
    assert!(silent_sd.stat(DIRS_FILE).is_ok(), "silent tree walk persists dirs-v1 immediately");
}

#[test]
fn cancelling_in_flight_playlist_prune_preserves_tracks_and_checked_state() {
    let inner = card("music-playlist-prune-cancel");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music").unwrap();
    inner.write_all("/music/a.wav", &wav()).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/a.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    read_ahead(&mut bench);
    let list_id = bench.nav.music.playlists.create("Trim", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/a.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/gone.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();

    // Case A: invalidate_checked cancels in-flight async prune cleanly.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();
    bench.nav.music.playlist_io.invalidate_checked();
    bench.nav.music.remove_missing_from_playlist(&bench.app, &list_id);
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "prune worker never reached stat");
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancel = bench.nav.music.playlist_io.prune_cancel_flag().expect("active prune cancel flag");
    assert!(!cancel.load(Ordering::Relaxed));
    bench.nav.music.playlist_io.invalidate_checked();
    assert!(cancel.load(Ordering::Relaxed), "invalidate_checked cancelled in-flight prune");
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.playlist_io.is_prune_free() {
        assert!(Instant::now() < deadline, "cancelled prune worker never exited");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks,
        ["/music/a.wav", "/music/gone.wav"],
        "cancelled prune must not remove tracks"
    );
    assert!(!bench.nav.music.playlist_io.has_checked(), "cancelled prune must not poison checked");

    // Case B: direct cancel preserves matching take_playlist_prune guard.
    gate.close();
    let before_calls = gate.calls();
    bench.nav.music.remove_missing_from_playlist(&bench.app, &list_id);
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == before_calls {
        assert!(Instant::now() < deadline, "second prune never reached stat");
        std::thread::sleep(Duration::from_millis(5));
    }
    let second_cancel = bench.nav.music.playlist_io.prune_cancel_flag().expect("second prune cancel");
    second_cancel.store(true, Ordering::Relaxed);
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.playlist_io.is_prune_free() {
        assert!(Instant::now() < deadline, "second cancelled prune never exited");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/a.wav", "/music/gone.wav"]);
    assert!(!bench.nav.music.playlist_io.has_checked(), "cancelled prune never writes empty checked");
}

#[test]
fn overflow_fences_stale_in_flight_resume_load_and_rechecks_disk() {
    let inner = card("music-overflow-fence-resume-load");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music").unwrap();
    inner.write_all("/music/a.wav", &wav()).unwrap();
    let saved = Resume {
        track_path: "/music/a.wav".into(),
        title: "a".into(),
        artist: String::new(),
        elapsed_ms: 2_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(inner.as_ref(), &saved).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(PostStatGateFs { inner: inner.clone(), target: "/music/a.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();

    // Pause boot load_verified after stat succeeded on a.wav.
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "boot load_verified never finished stat");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }

    // Delete a.wav and overflow while stale load waits.
    inner.remove_file("/music/a.wav").unwrap();
    push_overflow(&bench);
    bench.nav.follow_browse_changes(&bench.app);
    gate.release();

    // Stale load is fenced; retry clears deleted resume.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.resume.is_io_idle() || gate.calls() < 2 {
        assert!(Instant::now() < deadline, "reverify load_verified never ran");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.nav.tick(&bench.app, true);
    assert!(bench.nav.music.resume.saved().is_none(), "fenced stale load discarded and retried");
    assert!(inner.stat(MUSIC_RESUME_FILE).is_err(), "retry cleared stale resume file");
}

#[test]
fn overflow_skips_resume_reverify_while_pending_or_in_flight_resume_io_runs() {
    let inner = card("music-overflow-skip-pending-resume");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music/AlbumA").unwrap();
    inner.write_all("/music/AlbumA/a.wav", &wav()).unwrap();
    let saved = Resume {
        track_path: "/music/AlbumA/a.wav".into(),
        title: "a".into(),
        artist: String::new(),
        elapsed_ms: 2_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(inner.as_ref(), &saved).unwrap();

    let mut bench = Bench::on(inner.clone());
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/a.wav"));

    // Queued Save during write keeps remapped resume in RAM.
    inner.rename("/music/AlbumA/a.wav", "/music/AlbumA/new.wav").unwrap();
    let writer = bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/x.bin".into())), 1, Reach::Anywhere);
    bench.nav.music.remap_resume_if_moved(&bench.app, "/music/AlbumA/a.wav", "/music/AlbumA/new.wav");
    assert!(bench.nav.music.resume.is_dirty());
    push_overflow(&bench);
    bench.nav.follow_browse_changes(&bench.app);
    assert_eq!(
        bench.nav.music.resume.saved().map(|item| item.track_path.as_str()),
        Some("/music/AlbumA/new.wav"),
        "pending Save skips overflow reverify"
    );
    drop(writer);
    bench.screens();
    assert_eq!(resume::load(inner.as_ref()).expect("flushed new").track_path, "/music/AlbumA/new.wav");

    // Queued Clear with clean flag must not resurrect file.
    let writer = bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/y.bin".into())), 1, Reach::Anywhere);
    bench.nav.music.clear_resume(&bench.app);
    assert!(!bench.nav.music.resume.is_dirty());
    push_overflow(&bench);
    bench.nav.follow_browse_changes(&bench.app);
    assert!(bench.nav.music.resume.saved().is_none(), "pending Clear skips overflow reverify");
    drop(writer);
    bench.screens();
    assert!(resume::load(inner.as_ref()).is_none(), "pending Clear flushed after write ended");

    // In-flight Save with no pending must not be fenced.
    let fresh = Resume { track_path: "/music/AlbumA/new.wav".into(), ..saved };
    resume::save(inner.as_ref(), &fresh).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    inner.rename("/music/AlbumA/new.wav", "/music/AlbumA/final.wav").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    bench.nav.music.remap_resume_if_moved(&bench.app, "/music/AlbumA/new.wav", "/music/AlbumA/final.wav");
    assert!(!bench.nav.music.resume.is_io_idle(), "Save is in flight");
    push_overflow(&bench);
    bench.nav.follow_browse_changes(&bench.app);
    assert_eq!(
        bench.nav.music.resume.saved().map(|item| item.track_path.as_str()),
        Some("/music/AlbumA/final.wav"),
        "in-flight Save skips overflow reverify"
    );
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.resume.is_io_idle() {
        assert!(Instant::now() < deadline, "in-flight save never settled");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        resume::load(inner.as_ref()).expect("in-flight save survived overflow").track_path,
        "/music/AlbumA/final.wav"
    );

    // In-flight Clear with clean flag also skips overflow reverify.
    let held = pause.locked();
    bench.nav.music.clear_resume(&bench.app);
    assert!(!bench.nav.music.resume.is_dirty());
    assert!(!bench.nav.music.resume.is_io_idle(), "Clear is in flight");
    push_overflow(&bench);
    bench.nav.follow_browse_changes(&bench.app);
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.resume.is_io_idle() {
        assert!(Instant::now() < deadline, "in-flight clear never settled");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(resume::load(inner.as_ref()).is_none(), "in-flight Clear was not fenced by overflow");
}
