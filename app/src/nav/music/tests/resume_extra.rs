use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::lock::LockExt;
use server::music::player::{Command, Status};
use server::music::queue::Track;
use server::music::resume::{self, Resume, ResumeSource};
use server::period::MUSIC_RESUME_SAVE;
use server::platform::Fs;
use server::storage::{Change, Pace};
use server::time::Formats;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::io_reconcile::StatGateFs;
use super::read_ahead;
use super::resume::seed_tracks;
use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, Gate, answered, card, settled};
use crate::whole::FsExt;

pub(super) fn wait_io_idle(bench: &mut Bench) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.resume.is_io_idle() {
        assert!(Instant::now() < deadline, "resume I/O never settled");
        bench.nav.tick(&bench.app, true);
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.nav.tick(&bench.app, true);
    bench.screens();
}

#[test]
fn boot_load_verified_clear_cannot_delete_newer_saved_resume() {
    let inner = card("resume-boot-clear-fence");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    let stale = Resume {
        track_path: "/music/gone.wav".into(),
        title: "Gone".into(),
        artist: String::new(),
        elapsed_ms: 4_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(inner.as_ref(), &stale).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/gone.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    seed_tracks(&bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();

    // Tick until boot load_verified blocks at stat before clear.
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "load_verified never reached stat");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!bench.nav.music.resume.is_io_idle(), "boot load must stay in flight");
    assert!(resume::load(inner.as_ref()).is_some(), "stale file stays until stat ends");

    // Play a live track and flush newer resume to disk.
    let live =
        Track { path: "/music/AlbumA/01.wav".into(), title: "Track One".into(), detail: String::new(), millis: None };
    bench.app.music.send(&bench.app, Command::Play { tracks: vec![live].into(), first: 0, seed: 1, start_ms: 0 });
    settled(&bench.app);
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    let kept = resume::load(inner.as_ref()).expect("newer resume saved");
    assert_eq!(kept.track_path, "/music/AlbumA/01.wav");

    // Release load_verified so its clear branch hits epoch fence.
    gate.release();
    wait_io_idle(&mut bench);
    let after = resume::load(inner.as_ref()).expect("fenced clear must preserve newer resume");
    assert_eq!(after.track_path, "/music/AlbumA/01.wav");
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/01.wav"));
    bench.app.music.quit();
}

#[test]
fn shutdown_flush_sync_fences_in_flight_save_after_clear() {
    let mut bench = on("resume-shutdown-clear-fence", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert!(resume::load(bench.app.sd.as_ref()).is_some());

    // Queue a periodic checkpoint save while paused on lane_pause.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    bench.screens_at(t0 + MUSIC_RESUME_SAVE);
    assert!(!bench.nav.music.resume.is_io_idle(), "checkpoint save in flight");

    // Stop playback, clear resume, and flush before worker runs.
    bench.app.music.send(&bench.app, Command::Stop);
    settled(&bench.app);
    bench.nav.music.clear_resume(&bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert!(resume::load(bench.app.sd.as_ref()).is_none());

    // Releasing stale Save worker must never resurrect cleared file.
    drop(held);
    wait_io_idle(&mut bench);
    assert!(resume::load(bench.app.sd.as_ref()).is_none());
    bench.app.music.quit();
}

#[test]
fn in_flight_save_is_fenced_by_newer_flush_sync_and_by_clear_resume() {
    // Case A: flush_sync with track 2 fences stale Save.
    let mut bench = on("resume-flush-fences-save", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    bench.screens_at(t0 + MUSIC_RESUME_SAVE);
    assert!(!bench.nav.music.resume.is_io_idle(), "checkpoint save in flight");

    // Switch to track 2, pause, and flush_sync without clear_resume.
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(1));
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("track 2 saved").track_path, "/music/AlbumA/02.wav");

    // Releasing stale track-1 Save must not overwrite track 2.
    drop(held);
    wait_io_idle(&mut bench);
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("track 2 kept").track_path, "/music/AlbumA/02.wav");
    bench.app.music.quit();

    // Case B: clear_resume alone fences held Save before Clear runs.
    let mut bench = on("resume-clear-fences-save", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held = pause.locked();
    bench.screens_at(t0 + MUSIC_RESUME_SAVE);
    assert!(!bench.nav.music.resume.is_io_idle(), "checkpoint save in flight");

    bench.app.music.send(&bench.app, Command::Stop);
    settled(&bench.app);
    resume::clear(bench.app.sd.as_ref()).unwrap();
    bench.nav.music.clear_resume(&bench.app);

    // Wait for held Save alone without pumping pending DiskOp::Clear.
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.resume.is_moving() {
        assert!(Instant::now() < deadline, "stale save worker never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(resume::load(bench.app.sd.as_ref()).is_none(), "fenced save must not rewrite file");
    wait_io_idle(&mut bench);
    assert!(resume::load(bench.app.sd.as_ref()).is_none());
    bench.app.music.quit();
}

#[test]
fn paused_ticks_do_not_re_dirty_unchanged_resume_state() {
    let mut bench = on("resume-paused-clean", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Pause so snapshot saves once and clears is_dirty.
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert!(!bench.nav.music.resume.is_dirty(), "pause save clears dirty flag");

    // Further paused ticks keep is_dirty false.
    bench.screens_at(t0 + Duration::from_secs(5));
    bench.screens_at(t0 + MUSIC_RESUME_SAVE);
    assert!(!bench.nav.music.resume.is_dirty(), "paused ticks must not re-dirty");
    bench.app.music.quit();
}

#[test]
fn files_tab_matches_live_track_case_insensitively_including_options_label() {
    let mut bench = on("files-live-case-options", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);

    // Launch track with uppercase FAT32 path casing.
    let track =
        Track { path: "/MUSIC/ALBUMA/01.WAV".into(), title: "Track One".into(), detail: String::new(), millis: None };
    bench.app.music.send(&bench.app, Command::Play { tracks: vec![track].into(), first: 0, seed: 1, start_ms: 0 });
    settled(&bench.app);
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);

    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show("/music/AlbumA/01.wav");
    let (top, bottom) = bench.screens();
    let Bottom::FilePanel(panel) = bottom.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlaying)));
    assert!(
        top.hints.iter().any(|hint| *hint.keys == [Key::A] && hint.label == language::string(Label::ControlPlaying))
    );

    // Files Options grid also shows Playing instead of Play.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Files Options grid") };
    assert!(grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionPlaying) && cell.is_enabled));
    assert!(!grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionPlay)));
    bench.press(Key::B);

    // Pressing A reopens Now Playing without restarting paused track.
    bench.press(Key::A);
    let (now_top, now_bottom) = bench.screens();
    assert_eq!(now_bottom.tab, Tab::Music);
    assert!(matches!(now_top.body, Top::Playing(_)));
    settled(&bench.app);
    assert!(matches!(bench.app.music.view().status, Status::Paused(_)));
    bench.app.music.quit();
}

#[test]
fn resume_works_across_artists_albums_and_playlists_views() {
    let saved = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: "Solo Band".into(),
        elapsed_ms: 14_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };

    // Artists (1), Albums (2), and Playlists (3) all resume.
    for (view_idx, use_key) in [(1usize, false), (2, true), (3, false)] {
        let mut bench = on(&format!("resume-view-{view_idx}"), Tab::Home);
        seed_tracks(&bench);
        resume::save(bench.app.sd.as_ref(), &saved).unwrap();
        read_ahead(&mut bench);
        bench.tap(Touch::Tab(Tab::Music));
        bench.tap(Touch::Filter(view_idx));
        let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
        let mini = panel.mini_player.expect("resume mini-player");
        assert!(
            mini.title == "Track One" && mini.detail.contains("0:14") && mini.is_resume && !mini.is_playing,
            "view {view_idx}: {mini:?}"
        );
        if use_key {
            bench.press(Key::Y);
        } else {
            bench.tap(Touch::Playing);
        }
        let (top, _) = bench.screens();
        assert!(matches!(top.body, Top::Playing(_)), "view {view_idx} opened Playing");
        settled(&bench.app);
        let live = bench.app.music.view();
        assert_eq!(live.status, Status::Playing);
        assert!(live.elapsed >= 13_000, "view {view_idx} elapsed={}", live.elapsed);
        bench.app.music.quit();
    }
}

#[test]
fn delete_job_clears_idle_resume_for_exact_file_and_parent_folder() {
    let saved = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: String::new(),
        elapsed_ms: 5_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };

    // Exact file delete clears idle resume.
    let mut bench = on("resume-delete-file", Tab::Home);
    seed_tracks(&bench);
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_some());
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(bench.app.sd.as_ref()).is_none());

    // Parent folder delete clears idle resume; unrelated folder keeps it.
    let mut bench = on("resume-delete-parent", Tab::Home);
    seed_tracks(&bench);
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumB".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_some(), "unrelated delete keeps resume");
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none(), "parent delete clears resume");
    assert!(resume::load(bench.app.sd.as_ref()).is_none());
}

#[test]
fn stale_boot_load_never_overwrites_live_playback_and_deleted_playlist_resets_source() {
    let old = Resume {
        track_path: "/music/AlbumB/03.wav".into(),
        title: "Track Three".into(),
        artist: String::new(),
        elapsed_ms: 9_000,
        length_ms: Some(40_000),
        source: ResumeSource::Single,
    };

    // Boot load blocks at stat after reading old resume.
    let inner = card("resume-stale-boot-live");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    resume::save(inner.as_ref(), &old).unwrap();
    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/AlbumB/03.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    seed_tracks(&bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "load_verified never reached stat");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!bench.nav.music.resume.is_io_idle(), "boot load still in flight");

    // Start Track One live, then stop before gate opens.
    let live_track =
        Track { path: "/music/AlbumA/01.wav".into(), title: "Track One".into(), detail: String::new(), millis: None };
    bench.app.music.send(&bench.app, Command::Play { tracks: vec![live_track].into(), first: 0, seed: 1, start_ms: 0 });
    settled(&bench.app);
    bench.nav.tick(&bench.app, true);
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/01.wav"));
    bench.app.music.send(&bench.app, Command::Stop);
    settled(&bench.app);
    bench.nav.music.clear_resume(&bench.app);
    bench.nav.keep_music_cache(&bench.app);

    // Releasing stale Some(old) boot load must be discarded.
    gate.release();
    wait_io_idle(&mut bench);
    assert!(bench.nav.music.resume.saved().is_none(), "stale boot load must be discarded");
    bench.app.music.quit();

    // Deleted playlist falls back to sibling tracks and Single source.
    let mut bench = on("resume-deleted-playlist-source", Tab::Home);
    seed_tracks(&bench);
    let deleted_pl = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: String::new(),
        elapsed_ms: 8_000,
        length_ms: Some(40_000),
        source: ResumeSource::Playlist("u-999".into()),
    };
    resume::save(bench.app.sd.as_ref(), &deleted_pl).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    bench.tap(Touch::Playing);
    bench.screens();
    settled(&bench.app);
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Single);
    let view = bench.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/AlbumA/01.wav", "/music/AlbumA/02.wav"]);
    bench.app.music.quit();
}
