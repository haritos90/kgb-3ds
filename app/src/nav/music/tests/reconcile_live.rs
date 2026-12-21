//! Tests for live remapping, delete suppression, and pre-load resume ops.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::music::player::{Command, Status};
use server::music::queue::Track;
use server::music::resume::{self, Resume, ResumeSource};
use server::period::MUSIC_RESUME_SAVE;
use server::platform::Fs;
use server::state::{Job, Kind, Reach, Subject};
use server::storage::{Change, OnClash, Pace};
use server::time::Formats;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::io_reconcile::StatGateFs;
use super::read_ahead;
use super::resume::seed_tracks;
use super::resume_extra::wait_io_idle;
use super::ux::make_wav;
use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, Gate, answered, card, settled};
use crate::whole::FsExt;

#[test]
fn renaming_live_album_folder_remaps_player_options_favorites_show_in_files_and_shutdown() {
    let mut bench = on("live-rename-remaps-all", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Seek 10 s and pause playback on /music/AlbumA/01.wav.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/01.wav"));
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Folder("/music/AlbumA".into()));

    // Rename parent folder while paused.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(1));
    settled(&bench.app);

    // Player view and resume active_source immediately use the new path.
    let view = bench.app.music.view();
    let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/Renamed/01.wav", "/music/Renamed/02.wav"]);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/Renamed/01.wav"));
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Folder("/music/Renamed".into()));
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/Renamed/01.wav"));

    // Now Playing Add to Favorites targets the new path.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Now Playing Options") };
    let fav_idx = grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionAddFavorite)).unwrap();
    bench.tap(Touch::Row(fav_idx));
    assert!(bench.nav.music.playlists.is_favorite("/music/Renamed/01.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/AlbumA/01.wav"));

    // Now Playing Show in Files reveals the new path.
    let show_idx = grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionShowInFiles)).unwrap();
    bench.tap(Touch::Row(show_idx));
    let (files_top, files_bottom) = bench.screens();
    assert_eq!(files_bottom.tab, Tab::Files);
    let Top::Files(list) = files_top.body else { panic!("not Files list") };
    assert!(list.crumbs.iter().any(|crumb| crumb == "Renamed"), "crumbs show Renamed: {:?}", list.crumbs);
    let cursor = list.rows.cursor.expect("selected file");
    assert_eq!(list.rows.rows[cursor].name, "01.wav");

    // Clean shutdown persists the remapped path, source, and elapsed time.
    bench.nav.apply(&mut bench.app);
    bench.app.shut_down();
    bench.nav.keep_music_cache(&bench.app);
    let saved = resume::load(bench.app.sd.as_ref()).expect("saved remapped resume on shutdown");
    assert_eq!(saved.track_path, "/music/Renamed/01.wav");
    assert_eq!(saved.source, ResumeSource::Folder("/music/Renamed".into()));
    assert!((9_000..=11_000).contains(&saved.elapsed_ms));
}

#[test]
fn moving_live_track_out_of_folder_downgrades_active_source_to_single() {
    let mut bench = on("live-move-single-source", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Folder("/music/AlbumA".into()));

    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Move {
                    sources: vec!["/music/AlbumA/01.wav".into()],
                    target: "/music/AlbumB".into(),
                    on_clash: OnClash::Fail,
                },
            )
            .is_none()
    );
    bench.screens();
    settled(&bench.app);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumB/01.wav"));
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Single);
    let saved = resume::load(bench.app.sd.as_ref()).expect("saved moved live resume");
    assert_eq!(saved.track_path, "/music/AlbumB/01.wav");
    assert_eq!(saved.source, ResumeSource::Single);
    bench.app.music.quit();
}

#[test]
fn deleting_live_song_clears_resume_and_suppresses_checkpoint_and_shutdown_saves() {
    let mut bench = on("live-delete-suppress-resume", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);

    // Pause so resume writes to SD.
    bench.press(Key::Right);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("initial save").track_path, "/music/AlbumA/01.wav");

    // Delete the currently paused song while playback stays live.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(1));
    assert!(bench.app.music.view().is_live(), "paused player stays live");
    assert!(bench.nav.music.resume.saved().is_none(), "live delete cleared RAM resume");
    assert!(resume::load(bench.app.sd.as_ref()).is_none(), "live delete cleared SD resume");

    // Checkpoint ticks must not resurrect the deleted path.
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(2));
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(bench.app.sd.as_ref()).is_none());

    // Shutdown snapshot and flush_sync must never persist the deleted path.
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert!(resume::load(bench.app.sd.as_ref()).is_none(), "shutdown never writes deleted track");

    // Advancing to an unaffected sibling still saves normally.
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/02.wav"));
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(5));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("next track saves").track_path, "/music/AlbumA/02.wav");

    // Fresh Play on recreated file clears suppression.
    let recreated = make_wav(40, "Track One", "Solo Band", "Disk A", Some(1));
    bench.app.sd.write_all("/music/AlbumA/01.wav", &recreated).unwrap();
    let fresh = Arc::new([Track {
        path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        detail: "Solo Band".into(),
        millis: Some(40_000),
    }]);
    bench.app.music.send(&bench.app, Command::Play { tracks: fresh, first: 0, seed: 2, start_ms: 0 });
    settled(&bench.app);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/01.wav"));
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(10));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("fresh play saves").track_path, "/music/AlbumA/01.wav");
    bench.app.music.quit();
}

#[test]
fn move_and_delete_before_boot_load_completes_replay_onto_loaded_resume() {
    // Case A: rename finishes while boot load runs in flight.
    let inner = card("resume-preload-inflight-move");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    let initial = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: "Solo Band".into(),
        elapsed_ms: 7_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };
    resume::save(inner.as_ref(), &initial).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/AlbumA/01.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    seed_tracks(&bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();

    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "boot load never reached stat");
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(bench.nav.music.resume.saved().is_none(), "boot load still in flight");

    // Run rename while boot load_verified stays paused at gate.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.nav.follow_browse_changes(&bench.app);
    gate.release();
    wait_io_idle(&mut bench);

    let loaded = bench.nav.music.resume.saved().expect("pre-load rename replayed onto loaded resume");
    assert_eq!(loaded.track_path, "/music/Renamed/01.wav");
    assert_eq!(loaded.source, ResumeSource::Folder("/music/Renamed".into()));
    let on_disk = resume::load(inner.as_ref()).expect("replayed rename persisted to disk");
    assert_eq!(on_disk.track_path, "/music/Renamed/01.wav");
    assert_eq!(on_disk.source, ResumeSource::Folder("/music/Renamed".into()));

    // Case B: delete finishes while a write holds boot load.
    let inner_del = card("resume-preload-delete");
    inner_del.mkdirs(dirs::APP).unwrap();
    answered().save(inner_del.as_ref(), Formats::default()).unwrap();
    resume::save(inner_del.as_ref(), &initial).unwrap();
    let mut del_bench = Bench::on(inner_del.clone());
    seed_tracks(&del_bench);
    let writer = del_bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/x.bin".into())), 1, Reach::Anywhere);
    del_bench.nav.tick(&del_bench.app, true);
    assert!(del_bench.nav.music.resume.saved().is_none(), "boot load deferred while writing");

    assert!(
        del_bench
            .nav
            .files
            .start(
                &del_bench.app,
                Change::Delete { paths: vec!["/music/AlbumA/01.wav".into()], pace: Pace::Foreground },
            )
            .is_none()
    );
    del_bench.nav.follow_browse_changes(&del_bench.app);
    drop(writer);
    del_bench.nav.tick(&del_bench.app, true);
    assert!(del_bench.nav.music.resume.saved().is_none(), "pre-load delete cleared resume");
    assert!(resume::load(inner_del.as_ref()).is_none(), "pre-load delete cleared disk file");

    // Case C: pre-load move flushes on shutdown before boot load.
    let inner_shut = card("resume-preload-shutdown");
    inner_shut.mkdirs(dirs::APP).unwrap();
    answered().save(inner_shut.as_ref(), Formats::default()).unwrap();
    resume::save(inner_shut.as_ref(), &initial).unwrap();
    let mut shut_bench = Bench::on(inner_shut.clone());
    seed_tracks(&shut_bench);
    assert!(
        shut_bench
            .nav
            .files
            .start(&shut_bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    shut_bench.nav.follow_browse_changes(&shut_bench.app);
    shut_bench.nav.keep_music_cache(&shut_bench.app);
    let flushed = resume::load(inner_shut.as_ref()).expect("flush_sync replayed pre-load move");
    assert_eq!(flushed.track_path, "/music/Renamed/01.wav");
    assert_eq!(flushed.source, ResumeSource::Folder("/music/Renamed".into()));
    assert_eq!(shut_bench.app.music.view().status, Status::Stopped);
}

#[test]
fn renaming_folder_during_dsp_refusal_remaps_try_again_playback() {
    let mut bench = on("live-rename-refusal-retry", Tab::Home);
    seed_tracks(&bench);
    bench.app.sd.remove_file("/3ds/dspfirm.cdc").unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();
    assert!(bench.app.music.refusal().is_some(), "missing firmware refused playback");
    assert!(!bench.app.music.view().is_live());

    // Rename album folder while refusal is active.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    bench.screens();

    // Restore firmware and retry playback with A.
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();

    assert!(bench.app.music.refusal().is_none());
    assert_eq!(bench.app.music.view().status, Status::Playing);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/Renamed/01.wav"));
    assert_eq!(bench.nav.music.resume.active_source(), &ResumeSource::Folder("/music/Renamed".into()));
    let saved = resume::load(bench.app.sd.as_ref()).expect("retry saved remapped resume");
    assert_eq!(saved.track_path, "/music/Renamed/01.wav");
    assert_eq!(saved.source, ResumeSource::Folder("/music/Renamed".into()));
    bench.app.music.quit();
}

#[test]
fn moving_folder_remaps_open_song_options_and_playlist_pickers() {
    let mut bench = on("live-remap-open-menus", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    let road = bench.nav.music.playlists.create("Road", &[]).unwrap();
    let night = bench.nav.music.playlists.create("Night", &[]).unwrap();
    bench.tap(Touch::Tab(Tab::Music));

    // Open SongOptions on AlbumA/01.wav, rename folder, then favorite it.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::X);
    bench.screens();
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/A1".into() })
            .is_none()
    );
    bench.screens();
    bench.press(Key::A);
    assert!(bench.nav.music.playlists.is_favorite("/music/A1/01.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/AlbumA/01.wav"));

    // Open list PlaylistPicker on A1/01.wav, rename folder, then add Road.
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/A1".into(), to: "/music/A2".into() })
            .is_none()
    );
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not list PlaylistPicker") };
    let road_row = menu.rows.rows.iter().position(|row| row.name == "Road").unwrap();
    bench.tap(Touch::Switch(road_row));
    assert!(bench.nav.music.playlists.contains(&road, "/music/A2/01.wav"));
    assert!(!bench.nav.music.playlists.contains(&road, "/music/A1/01.wav"));

    // Play A2/01.wav, open playing_picker, rename folder, then add Night.
    bench.press(Key::B);
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::X);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/A2".into(), to: "/music/A3".into() })
            .is_none()
    );
    let Bottom::Menu(playing_menu) = bench.screens().1.body else { panic!("not playing PlaylistPicker") };
    settled(&bench.app);
    let night_row = playing_menu.rows.rows.iter().position(|row| row.name == "Night").unwrap();
    bench.tap(Touch::Switch(night_row));
    assert!(bench.nav.music.playlists.contains(&night, "/music/A3/01.wav"));
    assert!(!bench.nav.music.playlists.contains(&night, "/music/A2/01.wav"));
    bench.app.music.quit();
}

#[test]
fn dsp_refusal_try_again_opens_playing_page_immediately() {
    let mut bench = on("dsp-refusal-try-again-playing", Tab::Home);
    seed_tracks(&bench);
    bench.app.sd.remove_file("/3ds/dspfirm.cdc").unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();
    assert!(bench.app.music.refusal().is_some());
    assert_eq!(bench.nav.music.page, super::super::Page::List);

    // Restore firmware and press A on Try again.
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.press(Key::A);
    assert_eq!(bench.nav.music.page, super::super::Page::Playing, "Try again immediately opens Playing");
    assert!(bench.app.music.refusal().is_none());
    settled(&bench.app);
    assert!(matches!(bench.screens().0.body, Top::Playing(_)));
    assert_eq!(bench.app.music.view().status, Status::Playing);
    bench.app.music.quit();
}
