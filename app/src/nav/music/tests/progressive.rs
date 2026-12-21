use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::browse::DirStatsCache;
use server::lock::LockExt;
use server::music::player::Status;
use server::platform::Fs;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::storage::DIRS_FILE;
use ui::model::{Key, Tab, Top, Touch};
use ui::pace::Pace;

use super::caching::{SpyFs, ended_job, spied_music};
use super::ux::make_wav;
use super::{ended, top};
use crate::language;
use crate::tests::{Bench, answered, settled, wav};
use crate::whole::FsExt;

/// Ticks until Phase 0 shallow read finishes off-thread.
fn finish_phase0(bench: &mut Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while bench.nav.music.listing.is_none() && Instant::now() < limit {
        bench.nav.tick(&bench.app, true);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.listing.is_some(), "shallow read did not finish");
}

/// Waits until the music open lane has a result ready.
fn wait_read(bench: &Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.reading.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.reading.has_result(), "shallow read did not finish");
}

/// Waits until one background enrichment micro-batch finishes.
fn wait_enrich(bench: &Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.enriching.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.enriching.has_result(), "enrichment step did not finish");
}

#[test]
fn phase_zero_shows_pending_immediately_and_plays_unprobed_song_before_enrichment() {
    let spy = SpyFs::on("music-phase0-play");
    spy.mkdirs("/3ds/kgb").unwrap();
    answered().save(spy.as_ref(), server::time::Formats::default()).unwrap();
    spy.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    spy.mkdirs("/music/Radios").unwrap();
    spy.write_all("/music/Radios/deep.wav", &wav()).unwrap();
    spy.write_all("/music/track_a.wav", &make_wav(2, "Tagged Alpha", "Band", "Disk", Some(1))).unwrap();

    let mut bench = Bench::on(spy.clone());
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    finish_phase0(&mut bench);

    // Phase 0 listed /music once without opening songs.
    let lists_after_phase0 = spy.lists();
    let opens_after_phase0 = spy.opens();

    // Pause Phase 1 enrichment while displaying Phase 0 frame.
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.tap(Touch::Tab(Tab::Music));
    let Top::Files(list) = top(&mut bench) else { panic!("expected instant Phase 0 list") };
    assert_eq!(spy.lists(), lists_after_phase0, "no extra card lists during Phase 0 display");
    assert_eq!(spy.opens(), opens_after_phase0, "no song opens during Phase 0 display");
    assert!(list.is_busy, "busy dot active while enrichment waits");
    assert_eq!(list.rows.rows[0].name, "Radios");
    assert_eq!(list.rows.rows[0].meta, language::PENDING, "unmeasured subfolder never shows 0 songs");
    assert_eq!(list.rows.rows[1].name, "track_a", "unprobed song uses filename stem");
    assert_eq!(list.rows.rows[1].meta, language::PENDING, "unprobed song shows pending mark");

    // Pressing A plays unprobed song immediately while enrichment pauses.
    bench.press(Key::Down);
    bench.press(Key::A);
    settled(&bench.app);
    assert_eq!(bench.app.music.view().status, Status::Playing);

    // Stay still between background batches (no 60 FPS spin).
    bench.app.music.quit();
    bench.screens();
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));

    // Release enrichment: subfolder count and song tags settle cleanly.
    drop(guard);
    while bench.nav.music.is_enriching() {
        wait_enrich(&bench);
        bench.screens();
    }
    let Top::Files(settled_list) = top(&mut bench) else { panic!("expected settled list") };
    assert!(!settled_list.is_busy);
    assert_eq!(settled_list.rows.rows[0].meta, "1 song");
    assert_eq!(settled_list.rows.rows[1].name, "Tagged Alpha");
    assert_eq!(settled_list.rows.rows[1].meta, "0:02");
}

#[test]
fn visible_first_probing_updates_viewport_first_keeps_sort_stable_then_resorts() {
    let spy = SpyFs::on("music-visible-first");
    spy.mkdirs("/3ds/kgb").unwrap();
    answered().save(spy.as_ref(), server::time::Formats::default()).unwrap();
    spy.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    spy.mkdirs("/music").unwrap();
    // Create 14 songs whose track numbers reverse filename order.
    for i in 0..14usize {
        let track = (14 - i) as u32;
        let title = format!("Song {track:02}");
        spy.write_all(&format!("/music/file_{i:02}.wav"), &make_wav(1, &title, "", "Album", Some(track))).unwrap();
    }

    let mut bench = Bench::on(spy);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    finish_phase0(&mut bench);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    // Scroll down to row 10 before probing completes.
    for _ in 0..10 {
        bench.press(Key::Down);
    }
    // Wait for first batch, then pause after scrolling down.
    drop(guard);
    wait_enrich(&bench);
    let guard = pause.locked();
    bench.screens();
    // Next batch prioritizes cursor row 10 first.
    drop(guard);
    wait_enrich(&bench);
    let guard = pause.locked();
    bench.screens();
    let listing = bench.nav.music.listing.as_ref().unwrap();
    assert!(listing.songs[10].is_probed(), "cursor row probed in visible-first batch");
    assert_eq!(listing.songs[10].track.title, "Song 04");
    assert!(listing.has_unprobed_songs(), "remaining songs still unprobed");
    assert_eq!(listing.songs[10].name, "file_10.wav", "no jump under cursor while probing");

    // Settle remaining songs: list re-sorts and cursor follows.
    drop(guard);
    while bench.nav.music.is_enriching() {
        wait_enrich(&bench);
        bench.screens();
    }
    let Top::Files(final_list) = top(&mut bench) else { panic!("expected list") };
    assert!(!final_list.is_busy);
    let at = bench.nav.music.cursor.cursor();
    let listing = bench.nav.music.listing.as_ref().unwrap();
    assert_eq!(listing.songs[0].track.title, "Song 01", "settled list sorted by track number");
    assert_eq!(listing.songs[at].track.title, "Song 04", "cursor followed selected song across resort");
}

#[test]
fn live_tree_walk_ticks_incrementally_and_cancels_instantly_on_navigation() {
    let spy = SpyFs::on("music-tree-tick-cancel");
    spy.mkdirs("/3ds/kgb").unwrap();
    answered().save(spy.as_ref(), server::time::Formats::default()).unwrap();
    spy.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    // 10 subdirectories exceed TREE_STEP_DIRS (8), forcing multiple live ticks.
    for i in 0..10 {
        let dir = format!("/music/BigTree/s{i:02}");
        spy.mkdirs(&dir).unwrap();
        spy.write_all(&format!("{dir}/a.wav"), &wav()).unwrap();
        spy.write_all(&format!("{dir}/b.wav"), &wav()).unwrap();
    }
    spy.mkdirs("/music/Other").unwrap();
    spy.write_all("/music/Other/solo.wav", &wav()).unwrap();

    let mut bench = Bench::on(spy);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    finish_phase0(&mut bench);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    bench.tap(Touch::Tab(Tab::Music));
    let Top::Files(initial) = top(&mut bench) else { panic!("expected list") };
    assert_eq!(initial.rows.rows[0].meta, language::PENDING);
    assert!(initial.is_busy);

    // Step 1 ticks a partial count while staying busy.
    drop(guard);
    wait_enrich(&bench);
    let guard = pause.locked();
    let Top::Files(mid) = top(&mut bench) else { panic!("expected mid-tick list") };
    assert!(mid.is_busy);
    assert!(
        mid.rows.rows[0].meta.contains(language::PENDING),
        "partial tick shows ellipsis: {}",
        mid.rows.rows[0].meta
    );
    assert!(mid.rows.rows[0].meta.contains("song"), "partial tick names songs: {}", mid.rows.rows[0].meta);

    // Navigating away cancels the in-flight enrichment token immediately.
    let cancel = bench.nav.music.enrich_cancel.clone().expect("active enrich cancel token");
    assert!(!cancel.load(Ordering::Relaxed));
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(cancel.load(Ordering::Relaxed), "navigation immediately cancelled in-flight enrichment");
    bench.screens();

    // Releasing lets cancelled enrich drop and Other open cleanly.
    drop(guard);
    wait_read(&bench);
    bench.screens();
    while bench.nav.music.is_enriching() {
        wait_enrich(&bench);
        bench.screens();
    }
    assert_eq!(bench.nav.music.folder, "/music/Other");

    // Returning to /music completes BigTree to exact 20 songs.
    bench.press(Key::B);
    bench.screens();
    while bench.nav.music.is_enriching() {
        wait_enrich(&bench);
        bench.screens();
    }
    let Top::Files(done) = top(&mut bench) else { panic!("expected settled root") };
    assert!(!done.is_busy);
    assert_eq!(done.rows.rows[0].meta, "20 songs");
    assert_eq!(done.rows.rows[1].meta, "1 song");
}

#[test]
fn surgical_upload_and_delete_update_ancestors_with_zero_sd_rewalks() {
    let (mut bench, spy) =
        spied_music("music-surgical-deltas", &["Radios/StationA/a.wav", "Radios/StationB/b.wav", "Rock/c.wav"]);
    let Top::Files(before) = top(&mut bench) else { panic!("expected root") };
    assert_eq!(before.summary, "3 songs");
    assert_eq!(before.rows.rows[0].meta, "2 songs");
    assert_eq!(before.rows.rows[1].meta, "1 song");

    let (lists_before, opens_before) = (spy.lists(), spy.opens());

    // Single-file upload updates Radios and summary with zero reads.
    spy.write_all("/music/Radios/StationA/new.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/Radios/StationA/new.wav");
    let Top::Files(after_up) = top(&mut bench) else { panic!("expected root") };
    assert_eq!(after_up.rows.rows[0].meta, "3 songs");
    assert_eq!(after_up.rows.rows[1].meta, "1 song");
    assert_eq!(after_up.summary, "4 songs");
    assert_eq!((spy.lists(), spy.opens()), (lists_before, opens_before), "0 SD reads on surgical upload");

    // Single-file Delete decrements Radios & summary with 0 SD reads.
    spy.remove_file("/music/Radios/StationA/new.wav").unwrap();
    ended(&bench.app.state, Kind::Delete, "/music/Radios/StationA/new.wav");
    let Top::Files(after_del) = top(&mut bench) else { panic!("expected root") };
    assert_eq!(after_del.rows.rows[0].meta, "2 songs");
    assert_eq!(after_del.summary, "3 songs");
    assert_eq!((spy.lists(), spy.opens()), (lists_before, opens_before), "0 SD reads on surgical delete");

    // Clean exit persists DirStatsCache across restarts.
    bench.nav.keep_music_cache(&bench.app);
    assert!(spy.stat(DIRS_FILE).is_ok(), "dirs-v1 persisted on exit");
    let reloaded = DirStatsCache::default();
    reloaded.load(spy.as_ref());
    assert_eq!(reloaded.find("/music/Radios").map(|stats| stats.recursive_songs), Some(2));
}

#[test]
fn bulk_dirty_keeps_last_counts_visible_and_direct_visit_self_heals_ancestors() {
    let (mut bench, spy) =
        spied_music("music-dirty-and-self-heal", &["Radios/StationA/a.wav", "Radios/StationB/b.wav", "Rock/c.wav"]);
    bench.screens();

    // Pause background re-walk so we can observe targeted dirty state.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    spy.remove_file("/music/Radios/StationA/a.wav").unwrap();
    ended_job(
        &bench.app.state,
        Job::new(Kind::Delete, Subject::InFolder { folder: "/music/Radios/StationA".into(), count: 1 }),
    );
    let Top::Files(dirty_view) = top(&mut bench) else { panic!("expected list, never Reading wall") };
    assert_eq!(dirty_view.rows.rows[0].meta, "2 songs", "last known count stays visible while re-walking");
    assert!(dirty_view.is_busy, "dirty subtree schedules background re-walk");
    let rock = &bench.nav.music.listing.as_ref().unwrap().folders[1];
    assert!(rock.is_known(), "unrelated sibling Rock stays clean");

    // Release background refresh and re-walk: Radios settles to 1 song.
    drop(guard);
    let limit = Instant::now() + Duration::from_secs(2);
    while (!bench.nav.music.reading.is_free() || bench.nav.music.is_enriching()) && Instant::now() < limit {
        bench.screens();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!bench.nav.music.is_enriching(), "re-walk did not settle");
    let Top::Files(recounted) = top(&mut bench) else { panic!("expected list") };
    assert_eq!(recounted.rows.rows[0].meta, "1 song");

    // External SD edit self-heals on direct folder visit.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    spy.write_all("/music/Radios/StationB/ext.wav", &wav()).unwrap();
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert_eq!(bench.app.dirs.find("/music/Radios/StationB").map(|stats| stats.direct_songs), Some(2));
    assert_eq!(
        bench.app.dirs.find("/music/Radios").map(|stats| stats.recursive_songs),
        Some(2),
        "delta bubbled to Radios"
    );
    assert_eq!(bench.app.dirs.find("/music").map(|stats| stats.recursive_songs), Some(3), "delta bubbled to /music");

    // Confirm active upload finishes cleanly after sync.
    let writing =
        bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/cias/x.cia".into())), 1, Reach::Anywhere);
    writing.end(JobEnd::Done);
}

#[test]
fn repeating_title_scan_never_reapplies_earlier_upload_deltas() {
    let (mut bench, spy) = spied_music("music-at-most-once", &["Radios/a.wav"]);
    assert_eq!(bench.app.dirs.find("/music/Radios").map(|stats| stats.recursive_songs), Some(1));

    // Finish Upload(1), TitleScan, Upload(2) and consume once.
    spy.write_all("/music/Radios/b.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/Radios/b.wav");
    ended_job(&bench.app.state, Job::new(Kind::TitleScan, Subject::None));
    spy.write_all("/music/Radios/c.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/Radios/c.wav");
    bench.screens();
    assert_eq!(bench.app.dirs.find("/music/Radios").map(|stats| stats.recursive_songs), Some(3));

    // Second TitleScan removes first TitleScan mid-list without replaying uploads.
    ended_job(&bench.app.state, Job::new(Kind::TitleScan, Subject::None));
    bench.screens();
    assert_eq!(bench.app.dirs.find("/music/Radios").map(|stats| stats.recursive_songs), Some(3));
}

#[test]
fn unreadable_subfolder_stops_retrying_and_keeps_parent_unsettled() {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    use server::music::folder::FolderSongs;
    use server::platform::{Entry, FileRead, FileWrite, Space};

    struct FailOneFs {
        inner: Arc<dyn Fs>,
        blocked: &'static str,
        blocked_calls: AtomicUsize,
    }
    impl Fs for FailOneFs {
        fn stat(&self, path: &str) -> io::Result<Entry> {
            self.inner.stat(path)
        }
        fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            if path == self.blocked {
                self.blocked_calls.fetch_add(1, Ordering::Relaxed);
                return Err(io::ErrorKind::PermissionDenied.into());
            }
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

    let base = crate::tests::card("music-failed-walk-stop");
    base.mkdirs("/3ds/kgb").unwrap();
    answered().save(base.as_ref(), server::time::Formats::default()).unwrap();
    base.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    base.mkdirs("/music/Broken").unwrap();
    base.write_all("/music/Broken/a.wav", &wav()).unwrap();
    base.mkdirs("/music/Good").unwrap();
    base.write_all("/music/Good/b.wav", &wav()).unwrap();

    let faulty = Arc::new(FailOneFs { inner: base, blocked: "/music/Broken", blocked_calls: AtomicUsize::new(0) });
    let mut bench = Bench::on(faulty.clone());
    finish_phase0(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    let Top::Files(list) = top(&mut bench) else { panic!("expected list") };
    assert!(!list.is_busy, "stopped retrying after failure");
    assert_eq!(list.rows.rows[0].name, "Broken");
    assert_eq!(list.rows.rows[0].meta, language::PENDING, "failed walk never shows 0 songs");
    assert_eq!(list.rows.rows[1].name, "Good");
    assert_eq!(list.rows.rows[1].meta, "1 song", "readable sibling settled cleanly");
    let folders = &bench.nav.music.listing.as_ref().unwrap().folders;
    assert_eq!(folders[0].state, FolderSongs::Failed);
    assert!(!folders[0].needs_walk && !folders[0].is_known());
    assert_eq!(folders[1].state, FolderSongs::Counted { songs: 1, is_capped: false });
    assert_eq!(faulty.blocked_calls.load(Ordering::Relaxed), 1, "walked once then stopped");
    assert!(!bench.app.dirs.find("/music").is_some_and(|stats| stats.is_complete));
    assert_eq!(
        bench.app.dirs.find("/music/Good").map(|stats| (stats.recursive_songs, stats.is_complete)),
        Some((1, true))
    );

    // Additional frames never retry the failed subfolder walk.
    bench.screens();
    bench.screens();
    assert_eq!(faulty.blocked_calls.load(Ordering::Relaxed), 1);
}

#[test]
fn stale_enrichment_generation_and_ancestor_delete_are_handled_safely() {
    use server::browse::{DirStats, WalkProgress};
    use server::music::folder::SongProbed;

    let (mut bench, _) = spied_music("music-stale-gen-and-ancestor", &["Radios/StationA/a.wav"]);
    let stale_gen = bench.nav.music.generation.wrapping_add(99);
    let settled_bogus = DirStats { recursive_songs: 777, is_complete: true, ..DirStats::default() };

    // Stale generation Enriched::Tree is discarded cleanly.
    bench.nav.music.enriching.start(&bench.app, move || super::super::enrich::Enriched::Tree {
        generation: stale_gen,
        folder: "/music".into(),
        subfolder: "Radios".into(),
        progress: WalkProgress::Done(settled_bogus),
        walk: None,
    });
    bench.nav.music.take_enriched(&bench.app);
    assert_eq!(bench.nav.music.listing.as_ref().unwrap().folders[0].songs(), 1);

    // Wrong-folder Enriched::Songs is discarded cleanly.
    let current_gen = bench.nav.music.generation;
    bench.nav.music.enriching.start(&bench.app, move || super::super::enrich::Enriched::Songs {
        generation: current_gen,
        folder: "/music/Other".into(),
        probed: vec![(
            "a.wav".into(),
            SongProbed::Unplayable(server::music::folder::Unplayable { name: "a.wav".into(), size: 1, format: "WAV" }),
        )],
    });
    bench.nav.music.take_enriched(&bench.app);
    assert_eq!(bench.nav.music.listing.as_ref().unwrap().others.len(), 0);

    // Deleting an ancestor directory of self.folder marks self.folder stale.
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    assert_eq!(bench.nav.music.folder, "/music/Radios/StationA");
    ended(&bench.app.state, Kind::Delete, "/music/Radios");
    bench.nav.follow_browse_changes(&bench.app);
    assert!(bench.nav.music.is_stale, "ancestor delete marks child folder stale");
}
