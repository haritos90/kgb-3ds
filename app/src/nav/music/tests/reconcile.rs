use server::music::player::{Command, Status};
use server::music::playlists::Playlists;
use server::music::resume::{self, Resume, ResumeSource};
use server::state::{Job, Kind, Reach, Subject};
use server::storage::{Change, OnClash, Pace};
use server::undo::{self, Warned};
use ui::Label;
use ui::model::{Bottom, Key, Top, Touch};

use super::{music, top};
use crate::language;
use crate::tests::{settled, wav};
use crate::whole::FsExt;

#[test]
fn undo_forget_keeps_live_playlists_and_multi_delete_reconciles() {
    let mut bench = music("music-undo-forget-and-multi-del", &["live.wav", "one.wav", "two.wav"]);
    let list_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    for path in ["/music/live.wav", "/music/one.wav", "/music/two.wav"] {
        bench.nav.music.playlists.toggle_favorite(path).unwrap();
        bench.nav.music.playlists.add_track(&list_id, path).unwrap();
    }
    bench.screens();

    // Rename live.wav twice so Undo tracks its path.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/live.wav".into(), to: "/music/tmp.wav".into() })
            .is_none()
    );
    bench.screens();
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/tmp.wav".into(), to: "/music/live.wav".into() })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/live.wav"));

    // Forgetting Undo emits Kind::Delete but spares live playlists.
    let entries = undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    assert!(!entries.is_empty());
    for entry in entries {
        undo::forget_job(bench.app.sd.as_ref(), &bench.app.state, entry.id, None, Warned::No).unwrap();
    }
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/live.wav"), "undo forget preserves Favorites");
    assert!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks.iter().any(|path| path == "/music/live.wav"),
        "undo forget preserves playlists"
    );

    // Multi-item Change::Delete reconciles every deleted song out of playlists.
    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Delete {
                    paths: vec!["/music/one.wav".into(), "/music/two.wav".into()],
                    pace: Pace::Foreground
                },
            )
            .is_none()
    );
    bench.screens();
    assert!(!bench.nav.music.playlists.is_favorite("/music/one.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/two.wav"));
    assert!(bench.nav.music.playlists.is_favorite("/music/live.wav"));
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/live.wav"]);
}

#[test]
fn console_move_with_clashes_remaps_favorites_and_playlists() {
    let mut bench = music("music-console-move-remap", &["a.wav", "b.wav", "c.wav", "Dest/b.wav", "Dest/c.wav"]);
    let list_id = bench.nav.music.playlists.create("Trip", &[]).unwrap();
    for path in ["/music/a.wav", "/music/b.wav", "/music/c.wav"] {
        bench.nav.music.playlists.toggle_favorite(path).unwrap();
        bench.nav.music.playlists.add_track(&list_id, path).unwrap();
    }
    bench.screens();

    // Free single move remaps a.wav into Dest.
    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Move {
                    sources: vec!["/music/a.wav".into()],
                    target: "/music/Dest".into(),
                    on_clash: OnClash::Fail,
                },
            )
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/Dest/a.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/a.wav"));

    // Move with OnClash::Replace remaps b.wav onto Dest/b.wav.
    let replace_src = vec!["/music/b.wav".into()];
    let active = server::files::begin(&bench.app.state, server::files::Job::Move, &replace_src, Reach::Anywhere);
    server::files::run_as(
        active,
        bench.app.sd.as_ref(),
        &bench.app.state,
        server::files::Job::Move,
        &replace_src,
        "/music/Dest",
        OnClash::Replace,
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/Dest/b.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/b.wav"));

    // Move with OnClash::Rename remaps c.wav to renamed beside path.
    let rename_src = vec!["/music/c.wav".into()];
    let active = server::files::begin(&bench.app.state, server::files::Job::Move, &rename_src, Reach::Anywhere);
    server::files::run_as(
        active,
        bench.app.sd.as_ref(),
        &bench.app.state,
        server::files::Job::Move,
        &rename_src,
        "/music/Dest",
        OnClash::Rename,
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/Dest/c (2).wav"));
    assert_eq!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks,
        ["/music/Dest/a.wav", "/music/Dest/b.wav", "/music/Dest/c (2).wav"]
    );
}

#[test]
fn restoring_missing_track_at_playlists_root_clears_stale_status_and_respects_writes() {
    let mut bench = music("music-stale-checked-restore", &["a.wav", "b.wav"]);
    let list_id = bench.nav.music.playlists.create("Solo", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/a.wav").unwrap();
    bench.screens();

    // Delete a.wav externally, open Solo, then go back.
    bench.app.sd.remove_file("/music/a.wav").unwrap();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert_eq!(bench.nav.music.playlist_missing_count(&list_id), 1);
    bench.press(Key::B);
    bench.screens();

    // Restore a.wav via a file job while at Location::Playlists.
    assert!(bench.nav.files.start(&bench.app, Change::NewFile { path: "/music/a.wav".into() }).is_none());
    bench.app.sd.write_all("/music/a.wav", &wav()).unwrap();
    bench.screens();

    // Playlist Options must not be stuck reporting missing == 1.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Playlist Options") };
    assert!(
        !grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionRemoveMissing)),
        "Remove missing clears once track is restored"
    );
    let play_all =
        grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionPlayAll)).expect("Play all cell");
    assert!(play_all.is_enabled, "Play all re-enables after restore");
    bench.press(Key::B);

    // Pruning while writing updates memory and defers disk flush.
    bench.nav.music.playlists.flush(bench.app.sd.as_ref()).unwrap();
    bench.app.sd.remove_file("/music/a.wav").unwrap();
    bench.nav.music.playlist_io.invalidate_checked();
    let writer = bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/other.bin".into())), 10, Reach::Anywhere);
    bench.nav.music.remove_missing_from_playlist(&bench.app, &list_id);
    assert!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks.is_empty());
    assert!(bench.nav.music.playlists.needs_flush(), "flush defers while upload writes");
    let on_disk = Playlists::default();
    on_disk.load(bench.app.sd.as_ref());
    assert_eq!(on_disk.playlist(&list_id).unwrap().tracks, ["/music/a.wav"], "disk untouched during write");
    drop(writer);
    bench.screens();
    assert!(!bench.nav.music.playlists.needs_flush(), "flush runs once writing ends");
}

#[test]
fn playlist_play_shuffle_and_all_missing_handle_missing_tracks_cleanly() {
    let mut bench = music("music-missing-play-shuffle", &["gone.wav", "first.wav", "second.wav"]);
    let mixed = bench.nav.music.playlists.create("Mixed", &[]).unwrap();
    let dead = bench.nav.music.playlists.create("Dead", &[]).unwrap();
    bench.nav.music.playlists.add_track(&mixed, "/music/gone.wav").unwrap();
    bench.nav.music.playlists.add_track(&mixed, "/music/first.wav").unwrap();
    bench.nav.music.playlists.add_track(&mixed, "/music/second.wav").unwrap();
    bench.nav.music.playlists.add_track(&dead, "/music/gone.wav").unwrap();
    bench.screens();
    bench.app.sd.remove_file("/music/gone.wav").unwrap();

    // Open Mixed with track 0 missing.
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();

    // Playing track 1 queues playable tracks at index 0.
    bench.press(Key::Down);
    bench.press(Key::A);
    settled(&bench.app);
    bench.screens();
    let view = bench.app.music.view();
    let queued: Vec<&str> =
        view.tracks.as_deref().unwrap_or_default().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/first.wav", "/music/second.wav"], "missing track excluded from queue");
    assert_eq!(view.now, Some(0), "index accounts for skipped missing track 0");
    assert_eq!(view.place, (0, 2));

    // Return to Playlists root and test Play/Shuffle on Mixed.
    bench.tap(Touch::Tab(ui::model::Tab::Music));
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("Mixed Playlist Options") };
    let play_idx = grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    let shuffle_idx =
        grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionShuffleAll)).unwrap();
    assert!(grid.cells[play_idx].is_enabled && grid.cells[shuffle_idx].is_enabled);
    bench.tap(Touch::Row(play_idx));
    settled(&bench.app);
    bench.screens();
    let play_view = bench.app.music.view();
    let play_queued: Vec<&str> =
        play_view.tracks.as_deref().unwrap_or_default().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(play_queued, ["/music/first.wav", "/music/second.wav"], "Play all skips missing track");
    assert_eq!(play_view.now, Some(0));

    bench.tap(Touch::Tab(ui::model::Tab::Music));
    bench.press(Key::X);
    bench.tap(Touch::Row(shuffle_idx));
    settled(&bench.app);
    bench.screens();
    let shuf_view = bench.app.music.view();
    let mut shuf_queued: Vec<&str> =
        shuf_view.tracks.as_deref().unwrap_or_default().iter().map(|track| track.path.as_str()).collect();
    shuf_queued.sort_unstable();
    assert_eq!(shuf_queued, ["/music/first.wav", "/music/second.wav"], "Shuffle all skips missing track");
    assert!(shuf_view.shuffle);

    // All-missing Dead disables Play and Shuffle in both menus.
    bench.tap(Touch::Tab(ui::model::Tab::Music));
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(song_grid) = bench.screens().1.body else { panic!("Dead Song Options") };
    let song_play = song_grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    let song_shuf =
        song_grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionShuffleAll)).unwrap();
    assert!(!song_play.is_enabled && !song_shuf.is_enabled, "Song Options disables play/shuffle when all missing");
    bench.press(Key::B);
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(dead_grid) = bench.screens().1.body else { panic!("Dead Playlist Options") };
    let dead_play =
        dead_grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    let dead_shuf =
        dead_grid.cells.iter().position(|cell| cell.label == language::string(Label::ActionShuffleAll)).unwrap();
    assert!(!dead_grid.cells[dead_play].is_enabled && !dead_grid.cells[dead_shuf].is_enabled);
    bench.app.music.send(&bench.app, Command::Stop);
    settled(&bench.app);
    bench.tap(Touch::Row(dead_play));
    assert!(matches!(top(&mut bench), Top::Files(_)), "disabled Play all does not launch playback");

    bench.app.music.quit();
    settled(&bench.app);
}

#[test]
fn resume_remaps_moves_and_spares_undo_forget() {
    let mut bench = music("music-resume-remap", &["AlbumA/a.wav", "AlbumA/b.wav", "AlbumB/c.wav"]);
    let saved = Resume {
        track_path: "/music/AlbumA/a.wav".into(),
        title: "Track A".into(),
        artist: String::new(),
        elapsed_ms: 4_000,
        length_ms: Some(10_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/a.wav"));

    // Rename parent folder, then move track into AlbumB.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    bench.screens();
    let remapped = bench.nav.music.resume.saved().expect("parent rename keeps resume");
    assert_eq!(remapped.track_path, "/music/Renamed/a.wav");
    assert_eq!(remapped.source, ResumeSource::Folder("/music/Renamed".into()));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("persisted remap").track_path, "/music/Renamed/a.wav");

    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Move {
                    sources: vec!["/music/Renamed/a.wav".into()],
                    target: "/music/AlbumB".into(),
                    on_clash: OnClash::Fail,
                },
            )
            .is_none()
    );
    bench.screens();
    let moved = bench.nav.music.resume.saved().expect("move keeps resume");
    assert_eq!(moved.track_path, "/music/AlbumB/a.wav");
    assert_eq!(moved.source, ResumeSource::Single);

    // Forgetting Undo emits Kind::Delete but spares idle resume.
    let entries = undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    assert!(!entries.is_empty());
    for entry in entries {
        undo::forget_job(bench.app.sd.as_ref(), &bench.app.state, entry.id, None, Warned::No).unwrap();
    }
    bench.screens();
    assert_eq!(
        bench.nav.music.resume.saved().map(|item| item.track_path.as_str()),
        Some("/music/AlbumB/a.wav"),
        "undo forget must preserve idle resume"
    );

    // Resuming plays the remapped track at its new path.
    bench.tap(Touch::Playing);
    bench.screens();
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumB/a.wav"));
    bench.app.music.quit();
}

#[test]
fn resume_clears_on_multi_delete_and_non_audio_rename() {
    let mut bench = music("music-resume-delete-clear", &["AlbumB/a.wav", "AlbumB/c.wav", "Renamed/b.wav"]);
    let multi = Resume {
        track_path: "/music/AlbumB/a.wav".into(),
        title: "Track A".into(),
        artist: String::new(),
        elapsed_ms: 2_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(bench.app.sd.as_ref(), &multi).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_some());
    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Delete {
                    paths: vec!["/music/AlbumB/a.wav".into(), "/music/AlbumB/c.wav".into()],
                    pace: Pace::Foreground,
                },
            )
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none(), "multi-item delete clears idle resume");
    assert!(resume::load(bench.app.sd.as_ref()).is_none());

    // Renaming resume track to a non-audio extension clears resume.
    let non_audio = Resume {
        track_path: "/music/Renamed/b.wav".into(),
        title: "Track B".into(),
        artist: String::new(),
        elapsed_ms: 1_000,
        length_ms: Some(10_000),
        source: ResumeSource::Single,
    };
    resume::save(bench.app.sd.as_ref(), &non_audio).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();
    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Rename { from: "/music/Renamed/b.wav".into(), to: "/music/Renamed/b.txt".into() }
            )
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none(), "non-audio rename clears idle resume");
    bench.app.music.quit();
}

#[test]
fn undo_restoring_renamed_song_and_folder_reconciles_playlists_favorites_and_resume() {
    let mut bench = music("music-undo-move-reconcile", &["AlbumA/a.wav", "AlbumA/b.wav"]);
    let list_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.toggle_favorite("/music/AlbumA/a.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/AlbumA/a.wav").unwrap();
    let saved = Resume {
        track_path: "/music/AlbumA/a.wav".into(),
        title: "Track A".into(),
        artist: String::new(),
        elapsed_ms: 3_000,
        length_ms: Some(10_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    bench.screens();

    // Rename single song, verify remap, then Undo it back.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA/a.wav".into(), to: "/music/AlbumA/z.wav".into() })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumA/z.wav"));
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/AlbumA/z.wav"]);
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/z.wav"));

    undo::restore_in_job(bench.app.sd.as_ref(), &bench.app.state, "/music/AlbumA").unwrap().unwrap();
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumA/a.wav"), "Undo remapped Favorites");
    assert_eq!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks,
        ["/music/AlbumA/a.wav"],
        "Undo remapped playlist"
    );
    assert_eq!(
        bench.nav.music.resume.saved().map(|item| item.track_path.as_str()),
        Some("/music/AlbumA/a.wav"),
        "Undo remapped resume track"
    );

    // Rename parent album folder, verify remap, then Undo it back.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/AlbumB".into() })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumB/a.wav"));
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/AlbumB/a.wav"]);
    let moved_resume = bench.nav.music.resume.saved().expect("resume after folder rename");
    assert_eq!(moved_resume.track_path, "/music/AlbumB/a.wav");
    assert_eq!(moved_resume.source, ResumeSource::Folder("/music/AlbumB".into()));

    undo::restore_in_job(bench.app.sd.as_ref(), &bench.app.state, "/music").unwrap().unwrap();
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumA/a.wav"), "folder Undo remapped Favorites");
    assert_eq!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks,
        ["/music/AlbumA/a.wav"],
        "folder Undo remapped playlist"
    );
    let restored_resume = bench.nav.music.resume.saved().expect("resume after folder Undo");
    assert_eq!(restored_resume.track_path, "/music/AlbumA/a.wav");
    assert_eq!(restored_resume.source, ResumeSource::Folder("/music/AlbumA".into()));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("persisted folder Undo").track_path, "/music/AlbumA/a.wav");
    bench.app.music.quit();
}
