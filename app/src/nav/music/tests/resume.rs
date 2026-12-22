use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::music::player::{Command, Status};
use server::music::resume::{self, Resume, ResumeSource};
use server::period::MUSIC_RESUME_SAVE;
use server::storage::MUSIC_RESUME_FILE;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::ux::make_wav;
use super::{music, read_ahead, top};
use crate::language;
use crate::nav::Flow;
use crate::nav::tests::on;
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Seeds two folders with long WAV tracks.
pub(super) fn seed_tracks(bench: &Bench) {
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music/AlbumA").unwrap();
    bench.app.sd.mkdirs("/music/AlbumB").unwrap();
    let files = [
        ("/music/AlbumA/01.wav", make_wav(40, "Track One", "Solo Band", "Disk A", Some(1))),
        ("/music/AlbumA/02.wav", make_wav(40, "Track Two", "Solo Band", "Disk A", Some(2))),
        ("/music/AlbumB/03.wav", make_wav(40, "Track Three", "Other Band", "Disk B", Some(1))),
    ];
    for (path, bytes) in files {
        bench.app.sd.write_all(path, &bytes).unwrap();
    }
}

#[test]
fn files_tab_reselecting_live_track_resumes_playing_without_restarting() {
    let mut bench = on("files-reselect-live", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);

    // Build a playlist spanning two folders and play track 0.
    let pl_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.add_track(&pl_id, "/music/AlbumA/01.wav").unwrap();
    bench.nav.music.playlists.add_track(&pl_id, "/music/AlbumB/03.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(3));
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::A);
    settled(&bench.app);

    // Seek to 10 s and pause playback.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let paused_view = bench.app.music.view();
    assert!(matches!(paused_view.status, Status::Paused(_)));
    assert!((9_000..=11_000).contains(&paused_view.elapsed));

    // Open AlbumA/01.wav in Files: label reads Playing on both screens.
    bench.tap(Touch::Tab(Tab::Files));
    bench.nav.files.show("/music/AlbumA/01.wav");
    let (files_top, files_bottom) = bench.screens();
    let Bottom::FilePanel(panel) = files_bottom.body else { panic!("not FilePanel") };
    assert_eq!(panel.primary, Some(language::string(Label::ControlPlaying)));
    assert!(
        files_top
            .hints
            .iter()
            .any(|hint| *hint.keys == [Key::A] && hint.label == language::string(Label::ControlPlaying))
    );

    // Pressing A opens Playing without restarting or replacing queue.
    bench.press(Key::A);
    let (now_top, now_bottom) = bench.screens();
    assert_eq!(now_bottom.tab, Tab::Music);
    assert!(matches!(now_top.body, Top::Playing(_)));
    settled(&bench.app);
    let after = bench.app.music.view();
    assert!(matches!(after.status, Status::Paused(_)), "paused state kept");
    assert!((9_000..=11_000).contains(&after.elapsed), "elapsed kept: {}", after.elapsed);
    let queued: Vec<&str> = after.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/AlbumA/01.wav", "/music/AlbumB/03.wav"], "playlist queue kept");

    // A different file still shows Play and launches fresh queue.
    bench.tap(Touch::Tab(Tab::Files));
    bench.press(Key::Down);
    let (_, other_bottom) = bench.screens();
    let Bottom::FilePanel(other_panel) = other_bottom.body else { panic!("not FilePanel") };
    assert_eq!(other_panel.primary, Some(language::string(Label::ControlPlay)));
    bench.press(Key::A);
    settled(&bench.app);
    let fresh = bench.app.music.view();
    assert_eq!(fresh.status, Status::Playing);
    assert_eq!(fresh.now, Some(1));
    let fresh_paths: Vec<&str> =
        fresh.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(fresh_paths, ["/music/AlbumA/01.wav", "/music/AlbumA/02.wav"]);
    bench.app.music.quit();
}

#[test]
fn now_playing_options_screens_off_closes_options_and_returns_dark_flow() {
    let mut bench = music("music-screens-off-option", &["a.wav"]);
    bench.press(Key::A);
    settled(&bench.app);
    assert!(matches!(top(&mut bench), Top::Playing(_)));

    // Open Options and verify Screens off is offered.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    let screens_idx = grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::ActionScreensOff))
        .expect("Screens off cell present");
    assert!(grid.cells[screens_idx].is_enabled);

    // Selecting Screens off closes Options and returns Flow::Dark.
    let flow = bench.tap(Touch::Row(screens_idx));
    assert!(matches!(flow, Flow::Dark), "Screens off must emit Flow::Dark");
    let Bottom::Player(_) = bench.screens().1.body else { panic!("Options must close back to PlayerPanel") };
    bench.app.music.quit();
}

#[test]
fn resume_saves_on_track_change_pause_checkpoint_and_clears_on_stop_or_end() {
    let mut bench = on("music-resume-save-clear", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Track start saves resume snapshot off-thread.
    let t0 = Instant::now();
    bench.screens_at(t0);
    let saved = resume::load(bench.app.sd.as_ref()).expect("saved on track start");
    assert_eq!(saved.track_path, "/music/AlbumA/01.wav");
    assert_eq!(saved.source, ResumeSource::Folder("/music/AlbumA".into()));

    // Seeking and pausing persists updated position.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens_at(t0 + Duration::from_secs(1));
    let paused = resume::load(bench.app.sd.as_ref()).expect("saved on pause");
    assert!((9_000..=11_000).contains(&paused.elapsed_ms), "paused ms: {}", paused.elapsed_ms);

    // Unpause, seek again, and trigger periodic checkpoint.
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::Right);
    settled(&bench.app);
    bench.screens_at(t0 + Duration::from_secs(2));
    bench.screens_at(t0 + Duration::from_secs(2) + MUSIC_RESUME_SAVE);
    let checkpoint = resume::load(bench.app.sd.as_ref()).expect("saved at checkpoint");
    assert!((19_000..=21_000).contains(&checkpoint.elapsed_ms), "checkpoint ms: {}", checkpoint.elapsed_ms);

    // Explicit Stop clears RAM and deletes SD file.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    let stop_idx =
        grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionStop)).expect("Stop cell");
    bench.tap(Touch::Row(stop_idx));
    settled(&bench.app);
    bench.screens();
    assert_eq!(resume::load(bench.app.sd.as_ref()), None, "Stop deletes resume file");
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert!(panel.mini_player.is_none(), "mini-player hidden after Stop: {:?}", panel.mini_player);

    // Natural end of queue with Repeat::Off also clears resume.
    bench.press(Key::Down);
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();
    assert!(resume::load(bench.app.sd.as_ref()).is_some());
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    bench.screens();
    assert_eq!(resume::load(bench.app.sd.as_ref()), None, "natural end clears resume");
    bench.app.music.quit();
}

#[test]
fn restart_never_auto_plays_and_resume_restores_track_position_and_playlist() {
    let name = "music-resume-restart";
    let mut first = on(name, Tab::Home);
    seed_tracks(&first);
    read_ahead(&mut first);
    let pl_id = first.nav.music.playlists.create("Night", &[]).unwrap();
    first.nav.music.playlists.add_track(&pl_id, "/music/AlbumA/01.wav").unwrap();
    first.nav.music.playlists.add_track(&pl_id, "/music/AlbumB/03.wav").unwrap();
    first.nav.music.playlists.flush(first.app.sd.as_ref(), &first.app.state).unwrap();

    // Play second playlist track, seek 10 s, then exit.
    first.tap(Touch::Tab(Tab::Music));
    first.tap(Touch::Filter(3));
    first.press(Key::Down);
    first.press(Key::A);
    first.press(Key::Down);
    first.press(Key::A);
    settled(&first.app);
    first.press(Key::Right);
    settled(&first.app);
    first.nav.apply(&mut first.app);
    first.app.shut_down();
    first.nav.keep_music_cache(&first.app);

    let on_disk = resume::load(first.app.sd.as_ref()).expect("flushed on clean exit");
    assert_eq!(on_disk.track_path, "/music/AlbumB/03.wav");
    assert_eq!(on_disk.source, ResumeSource::Playlist(pl_id.clone()));
    assert!((9_000..=11_000).contains(&on_disk.elapsed_ms));

    // Fresh Bench on same SD never auto-plays on boot.
    let sd = first.app.sd.clone();
    drop(first);
    let mut second = Bench::on(sd);
    read_ahead(&mut second);
    assert_eq!(second.app.music.view().status, Status::Stopped, "must never auto-play on boot");

    // Music tab shows Resume plaque with title and time.
    second.tap(Touch::Tab(Tab::Music));
    let Bottom::FilePanel(panel) = second.screens().1.body else { panic!("not FilePanel") };
    let mini = panel.mini_player.expect("expected Resume mini-player");
    assert!(mini.is_resume && !mini.is_playing);
    assert!(mini.detail.contains("0:10"), "expected timestamp in Resume detail: {}", mini.detail);

    // Tapping the Resume bar restores playlist, track, and elapsed_ms.
    second.tap(Touch::Playing);
    let (now_top, _) = second.screens();
    assert!(matches!(now_top.body, Top::Playing(_)), "Resume opens Playing");
    settled(&second.app);
    let view = second.app.music.view();
    assert_eq!(view.status, Status::Playing);
    assert_eq!(view.now, Some(1), "resumes at playlist index 1");
    assert!((9_000..=11_000).contains(&view.elapsed), "resumed at elapsed: {}", view.elapsed);
    let paths_now: Vec<&str> = view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths_now, ["/music/AlbumA/01.wav", "/music/AlbumB/03.wav"]);
    second.app.music.quit();
}

#[test]
fn y_key_resumes_folder_queue_and_deleted_track_clears_gracefully() {
    // Saved track deleted before boot is silently discarded.
    let mut gone = on("music-resume-deleted-boot", Tab::Home);
    gone.app.sd.mkdirs("/music").unwrap();
    gone.app.sd.write_all("/music/keep.wav", &wav()).unwrap();
    resume::save(
        gone.app.sd.as_ref(),
        &Resume {
            track_path: "/music/missing.wav".into(),
            title: "Gone".into(),
            artist: String::new(),
            elapsed_ms: 5_000,
            length_ms: Some(30_000),
            source: ResumeSource::Folder("/music".into()),
        },
    )
    .unwrap();
    read_ahead(&mut gone);
    gone.tap(Touch::Tab(Tab::Music));
    let Bottom::FilePanel(panel) = gone.screens().1.body else { panic!("not FilePanel") };
    assert!(panel.mini_player.is_none(), "deleted track discarded on boot");
    assert!(gone.app.sd.stat(MUSIC_RESUME_FILE).is_err());

    // Pressing Y resumes a Folder queue at saved timestamp.
    let mut bench = on("music-resume-y-key", Tab::Home);
    seed_tracks(&bench);
    resume::save(
        bench.app.sd.as_ref(),
        &Resume {
            track_path: "/music/AlbumA/02.wav".into(),
            title: "Track Two".into(),
            artist: "Solo Band".into(),
            elapsed_ms: 12_000,
            length_ms: Some(40_000),
            source: ResumeSource::Folder("/music/AlbumA".into()),
        },
    )
    .unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::Y);
    let (now_top, _) = bench.screens();
    assert!(matches!(now_top.body, Top::Playing(_)));
    settled(&bench.app);
    let view = bench.app.music.view();
    assert_eq!(view.now, Some(1));
    assert!((11_000..=13_000).contains(&view.elapsed), "elapsed: {}", view.elapsed);
    let paths_now: Vec<&str> = view.tracks.as_ref().expect("tracks").iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths_now, ["/music/AlbumA/01.wav", "/music/AlbumA/02.wav"]);
    bench.app.music.quit();

    // Track deleted after boot clears resume with toast.
    let mut vanished = on("music-resume-deleted-late", Tab::Home);
    seed_tracks(&vanished);
    resume::save(
        vanished.app.sd.as_ref(),
        &Resume {
            track_path: "/music/AlbumA/02.wav".into(),
            title: "Track Two".into(),
            artist: String::new(),
            elapsed_ms: 8_000,
            length_ms: Some(40_000),
            source: ResumeSource::Single,
        },
    )
    .unwrap();
    read_ahead(&mut vanished);
    vanished.tap(Touch::Tab(Tab::Music));
    let Bottom::FilePanel(before) = vanished.screens().1.body else { panic!("not FilePanel") };
    assert_eq!(before.mini_player.as_ref().map(|mini| mini.title.as_str()), Some("Track Two"));
    vanished.app.sd.remove_file("/music/AlbumA/02.wav").unwrap();
    vanished.tap(Touch::Playing);
    let (after_top, after_bottom) = vanished.screens();
    assert!(matches!(after_top.body, Top::Files(_)), "stays on List");
    let Bottom::FilePanel(after_panel) = after_bottom.body else { panic!("not FilePanel") };
    assert!(after_panel.mini_player.is_none(), "Resume plaque cleared");
    assert_eq!(vanished.app.music.view().status, Status::Stopped);
    assert!(vanished.app.refusals.take_toast().is_some(), "shows missing toast");
}

#[test]
fn choice_stop_before_worker_settles_keeps_resume_deleted_and_avoids_flash() {
    let mut bench = on("music-stop-fence-resume", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    let t0 = Instant::now();
    bench.screens_at(t0);
    assert!(resume::load(bench.app.sd.as_ref()).is_some(), "resume saved on start");

    // Hold both NDSP teardown and background resume lane.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let held_lane = pause.locked();
    bench.fake.sound.clear_gate.close();

    // Choose Stop from Now Playing Options without settling worker.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options grid") };
    let stop_idx =
        grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionStop)).expect("Stop cell");
    bench.tap(Touch::Row(stop_idx));

    // Same-frame follow and screens must not resurrect or flash.
    assert!(!bench.app.music.view().is_live());
    bench.app.music.follow(&bench.app, false, true);
    let Bottom::FilePanel(panel) = bench.screens_at(t0 + Duration::from_millis(16)).1.body else {
        panic!("not FilePanel")
    };
    assert!(panel.mini_player.is_none(), "must not flash mini-player: {:?}", panel.mini_player);
    assert!(bench.nav.music.resume.saved().is_none(), "saved resume must stay cleared");

    // Immediate exit before worker finishes keeps resume file deleted.
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert_eq!(resume::load(bench.app.sd.as_ref()), None, "flush_sync keeps resume deleted");

    // Release lane and worker teardown; file remains deleted.
    drop(held_lane);
    bench.fake.sound.clear_gate.release();
    settled(&bench.app);
    assert_eq!(resume::load(bench.app.sd.as_ref()), None);
    bench.app.music.quit();
}

#[test]
fn mini_player_metadata_and_marquee_gate_on_lit_screens_and_overflow() {
    let mut bench = on("music-mini-marquee", Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    let long_title = "Midnight Signal Across the Eastern Harbor";
    bench
        .app
        .sd
        .write_all("/music/01.wav", &make_wav(40, "Short Song", "Northbound Tide", "Coastal Drive", Some(1)))
        .unwrap();
    bench
        .app
        .sd
        .write_all("/music/02.wav", &make_wav(40, long_title, "Northbound Tide", "Coastal Drive", Some(2)))
        .unwrap();
    bench.app.sd.write_all("/music/03.wav", &wav()).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();

    // Short track sets metadata and flow; pause stops flow.
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::B);
    let (_, bottom) = bench.screens();
    let Bottom::FilePanel(panel) = bottom.body else { panic!("not FilePanel") };
    let mini = panel.mini_player.expect("short live mini-player");
    assert_eq!(mini.title, "Short Song");
    assert_eq!(mini.detail, "Northbound Tide · Coastal Drive");
    assert!(mini.is_playing && !mini.is_resume);
    let flow = bottom.flow.expect("playing flow");
    assert!(flow.has_song && !flow.has_marquee);

    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    let (_, paused_short) = bench.screens();
    assert_eq!(paused_short.flow, None, "paused short title needs no flow");
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Still { .. }));

    // Long overflowing track keeps marquee ticking while paused and lit.
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    let (_, paused_long) = bench.screens();
    let Bottom::FilePanel(panel) = paused_long.body else { panic!("not FilePanel") };
    let mini = panel.mini_player.expect("long paused mini-player");
    assert_eq!(mini.title, long_title);
    assert_eq!(mini.detail, "Northbound Tide · Coastal Drive");
    assert!(!mini.is_playing && !mini.is_resume);
    let flow = paused_long.flow.expect("paused long title scrolls");
    assert!(!flow.has_song && flow.has_marquee, "marquee without tab note dance");
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Moving);

    // Dark screens stop flow and wakeups immediately.
    bench.app.state.show_screens(false);
    let (_, dark) = bench.screens();
    assert_eq!(dark.flow, None, "dark screens suppress flow");
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Still { .. }));

    // Re-lit on another tab does not tick Music marquee.
    bench.app.state.show_screens(true);
    bench.tap(Touch::Tab(Tab::Home));
    let (_, on_home) = bench.screens();
    assert_eq!(on_home.flow, None, "off-tab suppresses marquee");
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), ui::pace::Pace::Still { .. }));

    // Untagged live track falls back to elapsed / length detail.
    bench.tap(Touch::Tab(Tab::Music));
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    let (_, untagged) = bench.screens();
    let Bottom::FilePanel(panel) = untagged.body else { panic!("not FilePanel") };
    let mini = panel.mini_player.expect("untagged mini-player");
    assert!(mini.detail.contains('/'), "expected elapsed / length fallback, got {}", mini.detail);

    bench.app.music.quit();

    // Saved resume with overflowing title scrolls when lit, stops dark.
    let mut resumed = on("music-resume-marquee", Tab::Home);
    resumed.app.sd.mkdirs("/3ds").unwrap();
    resumed.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    resumed.app.sd.mkdirs("/music").unwrap();
    resumed
        .app
        .sd
        .write_all("/music/02.wav", &make_wav(40, long_title, "Northbound Tide", "Coastal Drive", Some(2)))
        .unwrap();
    resume::save(
        resumed.app.sd.as_ref(),
        &Resume {
            track_path: "/music/02.wav".into(),
            title: long_title.into(),
            artist: "Northbound Tide".into(),
            elapsed_ms: 12_000,
            length_ms: Some(40_000),
            source: ResumeSource::Folder("/music".into()),
        },
    )
    .unwrap();
    read_ahead(&mut resumed);
    resumed.tap(Touch::Tab(Tab::Music));
    let (_, lit_resume) = resumed.screens();
    let flow = lit_resume.flow.expect("long saved resume scrolls when lit");
    assert!(!flow.has_song && flow.has_marquee);
    assert_eq!(resumed.nav.pace(&resumed.app, &resumed.view), ui::pace::Pace::Moving);
    resumed.app.state.show_screens(false);
    assert_eq!(resumed.screens().1.flow, None, "dark screens stop resume marquee");
    assert!(matches!(resumed.nav.pace(&resumed.app, &resumed.view), ui::pace::Pace::Still { .. }));
}
