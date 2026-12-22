//! Edge-case tests for dead-path tombstones and priming-window deletes.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::music::player::{Command, Status};
use server::music::playlists::Playlists;
use server::music::resume::{self, Resume, ResumeSource};
use server::period::MUSIC_RESUME_SAVE;
use server::state::{FinishedJob, Job, JobEnd, Kind, Reach, Subject};
use server::storage::{Change, Pace};
use server::time::Formats;
use ui::model::{Key, Tab, Touch};

use super::read_ahead;
use super::resume::seed_tracks;
use super::ux::make_wav;
use crate::nav::tests::on;
use crate::period::RETRY_PAUSE;
use crate::tests::{Bench, Gate, WAIT, answered, card, settled};
use crate::whole::FsExt;

/// Releases a gate on drop so panics never hang.
struct GateGuard(Arc<Gate>);

impl Drop for GateGuard {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn wait_gate_calls(gate: &Gate, target: usize) {
    let deadline = Instant::now() + WAIT;
    while gate.calls() < target {
        assert!(Instant::now() < deadline, "gate never reached {target} calls");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn renaming_parent_folder_remaps_dead_tombstone_and_case_only_rename_preserves_it() {
    let mut bench = on("live-tombstone-remap-and-case", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("saved before delete").track_path, "/music/AlbumA/01.wav");

    // Delete paused track while player stays live.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(1));
    assert!(bench.nav.music.resume.saved().is_none());

    // Rename parent folder; remapped dead path remains suppressed.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/Renamed".into() })
            .is_none()
    );
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(2));
    settled(&bench.app);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/Renamed/01.wav"));
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(bench.app.sd.as_ref()).is_none());

    // Case-only folder rename must keep dead descendant suppressed.
    let case_job = Job::new(Kind::Rename, Subject::Path("/music/Renamed".into()));
    bench
        .app
        .state
        .finish_job(FinishedJob::done_moved(case_job, vec![("/music/Renamed".into(), "/music/renamed".into())]));
    bench.screens_at(t0 + MUSIC_RESUME_SAVE * 2 + Duration::from_secs(4));
    settled(&bench.app);
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/renamed/01.wav"));
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(bench.app.sd.as_ref()).is_none());
    bench.app.music.quit();
}

#[test]
fn moving_file_or_folder_onto_deleted_path_prunes_tombstone_and_allows_saving() {
    let mut bench = on("live-tombstone-prune", Tab::Home);
    seed_tracks(&bench);
    bench.app.sd.mkdirs("/music/AlbumC").unwrap();
    bench
        .app
        .sd
        .write_all("/music/AlbumC/04.wav", &make_wav(40, "Track Four", "Third Band", "Disk C", Some(1)))
        .unwrap();
    read_ahead(&mut bench);

    // Queue three tracks spanning two folders via playlist.
    let mix = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.add_track(&mix, "/music/AlbumA/01.wav").unwrap();
    bench.nav.music.playlists.add_track(&mix, "/music/AlbumA/02.wav").unwrap();
    bench.nav.music.playlists.add_track(&mix, "/music/AlbumB/03.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(3));
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::A);
    settled(&bench.app);
    let t0 = Instant::now();
    bench.screens_at(t0);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/01.wav"));

    // Delete queued sibling 02.wav, then move 04.wav onto 02.wav.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA/02.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(1));
    assert!(
        bench
            .nav
            .files
            .start(
                &bench.app,
                Change::Rename { from: "/music/AlbumC/04.wav".into(), to: "/music/AlbumA/02.wav".into() }
            )
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(2));
    settled(&bench.app);

    // Advancing without bumping play_gen saves replaced path.
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    bench.screens_at(t0 + Duration::from_secs(3));
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/02.wav"));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("replaced file saves").track_path, "/music/AlbumA/02.wav");

    // Delete AlbumB/03.wav, move replacement folder onto AlbumB, then advance.
    bench.app.sd.mkdirs("/music/Replacement").unwrap();
    bench
        .app
        .sd
        .write_all("/music/Replacement/03.wav", &make_wav(40, "Track Three", "Other Band", "Disk B", Some(1)))
        .unwrap();
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumB/03.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(4));
    bench.app.sd.remove_dir("/music/AlbumB").unwrap();
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/Replacement".into(), to: "/music/AlbumB".into() })
            .is_none()
    );
    bench.screens_at(t0 + Duration::from_secs(5));
    settled(&bench.app);

    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    bench.screens_at(t0 + Duration::from_secs(6));
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumB/03.wav"));
    assert_eq!(resume::load(bench.app.sd.as_ref()).expect("replaced folder saves").track_path, "/music/AlbumB/03.wav");
    bench.app.music.quit();
}

#[test]
fn deleting_song_during_awaiting_play_preserves_suppression_once_live() {
    let mut bench = on("live-delete-awaiting-play-live", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();

    // Start Play; worker opens 01.wav while UI view stays stopped.
    bench.press(Key::A);
    bench.app.music.settle(WAIT);
    assert!(!bench.app.music.view().is_live());
    assert!(bench.nav.music.awaiting_play.is_some());

    // Delete 01.wav and tick twice before follow turns live.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumA/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    let t0 = Instant::now();
    bench.screens_at(t0);
    bench.screens_at(t0 + Duration::from_millis(50));
    assert!(!bench.app.music.view().is_live());
    assert!(bench.nav.music.awaiting_play.is_some());

    // Now follow worker; already-opened track becomes live yet stays suppressed.
    bench.app.music.follow(&bench.app, false, true);
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/AlbumA/01.wav"));
    bench.screens_at(t0 + MUSIC_RESUME_SAVE + Duration::from_secs(2));
    bench.nav.apply(&mut bench.app);
    bench.nav.keep_music_cache(&bench.app);
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(bench.app.sd.as_ref()).is_none());
    bench.app.music.quit();
}

#[test]
fn deleting_song_during_awaiting_play_clears_idle_resume_when_play_fails() {
    let inner = card("live-delete-awaiting-play-fail");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.mkdirs("/3ds").unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music/Solo").unwrap();
    inner.write_all("/music/Solo/01.wav", &make_wav(40, "Solo Track", "Solo Band", "Solo Disk", Some(1))).unwrap();
    let initial = Resume {
        track_path: "/music/Solo/01.wav".into(),
        title: "Solo Track".into(),
        artist: "Solo Band".into(),
        elapsed_ms: 8_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/Solo".into()),
    };
    resume::save(inner.as_ref(), &initial).unwrap();

    let mut bench = Bench::on(inner.clone());
    read_ahead(&mut bench);
    assert_eq!(bench.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/Solo/01.wav"));

    // Hold worker before opening file, then launch Play on Solo/01.wav.
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::A);
    bench.screens();
    let opens_before = bench.fake.sound.open_gate.calls();
    bench.fake.sound.open_gate.close();
    let guard = GateGuard(bench.fake.sound.open_gate.clone());
    bench.press(Key::A);
    wait_gate_calls(&bench.fake.sound.open_gate, opens_before + 1);
    assert!(!bench.app.music.view().is_live());
    assert!(bench.nav.music.awaiting_play.is_some());

    // Delete song during awaiting_play; idle resume clears immediately.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/Solo/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(inner.as_ref()).is_none());

    // Release worker; pending Play fails and resume stays cleared.
    drop(guard);
    settled(&bench.app);
    bench.screens();
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    assert!(bench.nav.music.resume.saved().is_none());
    assert!(resume::load(inner.as_ref()).is_none());
    bench.app.music.quit();
}

fn drain_music_io(bench: &mut Bench) {
    for _ in 0..2 {
        bench.nav.tick(&bench.app, true);
    }
    assert!(!bench.nav.music.playlists.needs_flush());
    assert!(bench.nav.music.playlist_io.is_io_idle());
    assert!(bench.nav.music.resume.is_io_idle());
}

#[test]
fn keep_music_cache_after_close_spawns_no_lanes_and_flushes_synchronously() {
    // Case A: pending move reconciles RAM and flushes synchronously.
    let mut moved = on("shutdown-move-no-lane", Tab::Home);
    seed_tracks(&moved);
    read_ahead(&mut moved);
    let mix = moved.nav.music.playlists.create("Mix", &[]).unwrap();
    moved.nav.music.playlists.toggle_favorite("/music/AlbumA/01.wav").unwrap();
    moved.nav.music.playlists.add_track(&mix, "/music/AlbumA/01.wav").unwrap();
    let saved = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: "Solo Band".into(),
        elapsed_ms: 5_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };
    resume::save(moved.app.sd.as_ref(), &saved).unwrap();
    moved.nav.music.resume = super::super::resume::Tracker::default();
    drain_music_io(&mut moved);
    assert!(moved.nav.music.resume.saved().is_some());

    moved.app.sd.rename("/music/AlbumA/01.wav", "/music/AlbumA/moved.wav").unwrap();
    let move_job = Job::new(Kind::Rename, Subject::Path("/music/AlbumA/01.wav".into()));
    moved.app.state.finish_job(FinishedJob::done_moved(
        move_job,
        vec![("/music/AlbumA/01.wav".into(), "/music/AlbumA/moved.wav".into())],
    ));
    moved.app.state.begin_closing();
    moved.fake.lanes_apart.store(true, Ordering::Relaxed);
    let spawns_before = moved.fake.lane_spawns.load(Ordering::Acquire);
    moved.nav.keep_music_cache(&moved.app);
    assert_eq!(moved.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "move shutdown spawns zero lanes");
    assert!(moved.nav.music.playlists.is_favorite("/music/AlbumA/moved.wav"));
    assert_eq!(moved.nav.music.resume.saved().map(|item| item.track_path.as_str()), Some("/music/AlbumA/moved.wav"));
    let disk_lists = Playlists::default();
    disk_lists.load(moved.app.sd.as_ref(), &moved.app.state);
    assert!(disk_lists.is_favorite("/music/AlbumA/moved.wav"));
    assert_eq!(disk_lists.playlist(&mix).unwrap().tracks, ["/music/AlbumA/moved.wav"]);
    assert_eq!(resume::load(moved.app.sd.as_ref()).expect("persisted move").track_path, "/music/AlbumA/moved.wav");

    // Case B: pending delete clears resume, keeps playlist entries.
    let mut deleted = on("shutdown-delete-no-lane", Tab::Home);
    seed_tracks(&deleted);
    read_ahead(&mut deleted);
    let list_id = deleted.nav.music.playlists.create("Drop", &[]).unwrap();
    deleted.nav.music.playlists.add_track(&list_id, "/music/AlbumA/01.wav").unwrap();
    resume::save(deleted.app.sd.as_ref(), &saved).unwrap();
    deleted.nav.music.resume = super::super::resume::Tracker::default();
    drain_music_io(&mut deleted);

    deleted.app.sd.remove_file("/music/AlbumA/01.wav").unwrap();
    let del_job = Job::new(Kind::Delete, Subject::Path("/music/AlbumA/01.wav".into()));
    deleted.app.state.finish_job(FinishedJob {
        deleted: vec![("/music/AlbumA/01.wav".into(), false)],
        ..FinishedJob::done(del_job)
    });
    deleted.app.state.begin_closing();
    deleted.fake.lanes_apart.store(true, Ordering::Relaxed);
    let spawns_before = deleted.fake.lane_spawns.load(Ordering::Acquire);
    deleted.nav.keep_music_cache(&deleted.app);
    assert_eq!(deleted.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "delete shutdown spawns zero lanes");
    assert!(deleted.nav.music.resume.saved().is_none());
    let disk_lists = Playlists::default();
    disk_lists.load(deleted.app.sd.as_ref(), &deleted.app.state);
    assert_eq!(disk_lists.playlist(&list_id).unwrap().tracks, ["/music/AlbumA/01.wav"]);
    assert!(resume::load(deleted.app.sd.as_ref()).is_none());

    // Case C: ring overflow with pending move spawns zero lanes.
    let mut overflow = on("shutdown-overflow-no-lane", Tab::Home);
    seed_tracks(&overflow);
    read_ahead(&mut overflow);
    let ov_list = overflow.nav.music.playlists.create("Ring", &[]).unwrap();
    overflow.nav.music.playlists.add_track(&ov_list, "/music/AlbumA/01.wav").unwrap();
    resume::save(overflow.app.sd.as_ref(), &saved).unwrap();
    overflow.nav.music.resume = super::super::resume::Tracker::default();
    drain_music_io(&mut overflow);
    overflow.app.sd.rename("/music/AlbumA/01.wav", "/music/AlbumA/late.wav").unwrap();
    for i in 0..34 {
        overflow
            .app
            .state
            .begin(Job::new(Kind::Upload, Subject::Path(format!("/other/f{i:02}.bin"))), 0, Reach::Anywhere)
            .end(JobEnd::Done);
    }
    let late_job = Job::new(Kind::Rename, Subject::Path("/music/AlbumA/01.wav".into()));
    overflow.app.state.finish_job(FinishedJob::done_moved(
        late_job,
        vec![("/music/AlbumA/01.wav".into(), "/music/AlbumA/late.wav".into())],
    ));
    overflow.app.state.begin_closing();
    overflow.fake.lanes_apart.store(true, Ordering::Relaxed);
    let spawns_before = overflow.fake.lane_spawns.load(Ordering::Acquire);
    overflow.nav.keep_music_cache(&overflow.app);
    assert_eq!(overflow.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "overflow shutdown spawns zero lanes");
    assert!(overflow.nav.music.songs.is_empty());
    let disk_lists = Playlists::default();
    disk_lists.load(overflow.app.sd.as_ref(), &overflow.app.state);
    assert_eq!(disk_lists.playlist(&ov_list).unwrap().tracks, ["/music/AlbumA/late.wav"]);
    assert_eq!(
        resume::load(overflow.app.sd.as_ref()).expect("persisted overflow move").track_path,
        "/music/AlbumA/late.wav"
    );
}

#[test]
fn closing_blocks_playlist_check_prune_keep_resume_start_and_idle_overflow_reverify() {
    let mut bench = on("shutdown-all-guards", Tab::Home);
    seed_tracks(&bench);
    read_ahead(&mut bench);
    let list_id = bench.nav.music.playlists.create("Hold", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/AlbumA/01.wav").unwrap();
    let saved = Resume {
        track_path: "/music/AlbumA/01.wav".into(),
        title: "Track One".into(),
        artist: "Solo Band".into(),
        elapsed_ms: 4_000,
        length_ms: Some(40_000),
        source: ResumeSource::Folder("/music/AlbumA".into()),
    };
    resume::save(bench.app.sd.as_ref(), &saved).unwrap();
    bench.nav.music.resume = super::super::resume::Tracker::default();
    drain_music_io(&mut bench);
    assert!(bench.nav.music.resume.saved().is_some());

    bench.app.state.begin_closing();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let spawns_before = bench.fake.lane_spawns.load(Ordering::Acquire);

    // Idle-resume overflow while closing keeps saved resume without spawning.
    bench.nav.music.on_browse_overflow(&bench.app);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns_before);
    assert!(bench.nav.music.resume.saved().is_some(), "closing skips idle resume reverify");
    assert!(bench.nav.music.resume.is_io_idle());

    // Closing blocks keep_playlists, check, prune, and start_resume lanes.
    let later = Instant::now() + RETRY_PAUSE + Duration::from_secs(1);
    bench.nav.music.playlists.toggle_favorite("/music/AlbumA/02.wav").unwrap();
    assert!(bench.nav.music.playlists.needs_flush());
    bench.nav.music.keep_playlists(&bench.app, true, true, later);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "keep_playlists blocked while closing");

    bench.nav.music.playlist_io.invalidate_checked();
    bench.nav.music.start_playlist_check(&bench.app, &list_id);
    assert_eq!(
        bench.fake.lane_spawns.load(Ordering::Acquire),
        spawns_before,
        "start_playlist_check blocked while closing"
    );

    bench.nav.music.remove_missing_from_playlist(&bench.app, &list_id);
    assert_eq!(
        bench.fake.lane_spawns.load(Ordering::Acquire),
        spawns_before,
        "remove_missing_from_playlist blocked while closing"
    );

    bench.nav.music.start_resume(&bench.app, later);
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns_before, "start_resume blocked while closing");
    assert!(bench.nav.music.playlist_io.is_io_idle());
    assert!(bench.nav.music.resume.is_io_idle());
    assert!(!bench.nav.music.resume.is_starting());
}
