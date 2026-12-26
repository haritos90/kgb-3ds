use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::config::UndoSpace;
use server::music::cache::{Cache as SongCache, Cached};
use server::music::folder::{Listing, ShallowRead, SongProbed, Unplayable};
use server::music::library::ScanPhase;
use server::music::playlists::Playlists;
use server::music::queue::Track;
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::paths;
use server::state::{Finished, Kind, Subject};
use server::storage::{Change, Pace};
use ui::Label;
use ui::model::{Bottom, FileKind, Key, MusicView, Tab, Top, Touch};

use super::super::collect::collect_tracks;
use super::super::enrich::Enriched;
use super::live_library_edge::finish_scan;
use super::ux::make_wav;
use super::{music, names, read_ahead, top};
use crate::language;
use crate::nav::Frame;
use crate::nav::tests::on;
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

/// Seeds a music bench with firmware and custom file bytes.
fn seeded_music(name: &str, files: &[(&str, Vec<u8>)]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    for (rel, bytes) in files {
        let path = format!("/music/{rel}");
        bench.app.sd.mkdirs(paths::parent(&path)).unwrap();
        bench.app.sd.write_all(&path, bytes).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench
}

#[test]
fn background_folders_read_and_enrich_never_corrupt_artists_or_playlists_cursor() {
    let mut files = Vec::new();
    for i in 1..=25 {
        let artist = format!("Artist {i:02}");
        files.push((format!("Sub/s{i:02}.wav"), make_wav(1, &format!("Song {i:02}"), &artist, "Disk", Some(1))));
    }
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(path, bytes)| (path.as_str(), bytes.clone())).collect();
    let mut bench = seeded_music("music-cross-view-cursor", &refs);

    // Switch to Artists while Folders root has one subfolder.
    bench.tap(Touch::Filter(1));
    bench.screens();
    for _ in 0..20 {
        bench.press(Key::Down);
    }
    let before = (bench.nav.music.cursor.cursor(), bench.nav.music.cursor.first());
    assert_eq!(before.0, 20);
    assert!(before.1 > 0);

    // Inject a background Folders shallow read for /music.
    let read_id = bench.nav.music.next_read + 1;
    bench.nav.music.next_read = read_id;
    bench.nav.music.in_flight = Some(super::super::InFlight {
        id: read_id,
        folder: "/music".into(),
        is_stale: false,
        cancel: Arc::new(AtomicBool::new(false)),
    });
    bench.nav.music.reading.start(&bench.app, move || (read_id, "/music".into(), Ok(ShallowRead::default())));
    bench.screens();
    assert_eq!(
        (bench.nav.music.cursor.cursor(), bench.nav.music.cursor.first()),
        before,
        "stale Folders read must not clamp Artists cursor"
    );

    // Populate Favorites with 25 songs and scroll to row 20.
    for i in 1..=25 {
        bench.nav.music.playlists.toggle_favorite(&format!("/music/Sub/s{i:02}.wav")).unwrap();
    }
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    for _ in 0..20 {
        bench.press(Key::Down);
    }
    let pl_before = (bench.nav.music.cursor.cursor(), bench.nav.music.cursor.first());
    assert_eq!(pl_before.0, 20);

    // Inject a Folders enrich batch moving a song.
    let generation = bench.nav.music.generation;
    let folder = bench.nav.music.folder.clone();
    let dummy_song = server::music::folder::Song {
        name: "bad.wav".into(),
        size: 10,
        modified: 0,
        codec: Codec::Wav,
        track: Track { path: "/music/bad.wav".into(), title: "bad".into(), detail: String::new(), millis: None },
        artist: String::new(),
        album: String::new(),
        disc: None,
        number: None,
        format: None,
    };
    bench.nav.music.listing = Some(Arc::new(Listing { songs: vec![dummy_song], ..Listing::default() }));
    bench.nav.music.enriching.start(&bench.app, move || Enriched::Songs {
        generation,
        folder,
        probed: vec![(
            "bad.wav".into(),
            SongProbed::Unplayable(Unplayable { name: "bad.wav".into(), size: 10, format: "WAV" }),
        )],
    });
    bench.screens();
    assert_eq!(
        (bench.nav.music.cursor.cursor(), bench.nav.music.cursor.first()),
        pl_before,
        "background Folders enrich must not clamp Playlists cursor"
    );

    // Leaving Folders cancels any active enrichment token immediately.
    bench.tap(Touch::Filter(0));
    bench.screens();
    let cancel = Arc::new(AtomicBool::new(false));
    bench.nav.music.enrich_cancel = Some(cancel.clone());
    bench.tap(Touch::Filter(1));
    assert!(cancel.load(Ordering::Relaxed), "switching away from Folders cancels enrichment");
}

#[test]
fn switch_view_respects_startup_is_scanned_deferral_guard() {
    let mut bench = on("music-switch-defer-scan", Tab::Home);
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/a.wav", &make_wav(1, "Alpha", "Band", "Disk", Some(1))).unwrap();

    // Before startup scan finishes, Artists defers library scan.
    bench.nav.music.keep_ready(&bench.app, false, false);
    let frame = Frame::new(&bench.app, &bench.view);
    bench.nav.music.switch_view(MusicView::Artists, &frame);
    assert!(bench.nav.music.library.is_none());
    assert!(bench.nav.music.library_scan.is_none(), "library scan waits for is_scanned");

    // Once is_scanned turns true, prepare runs the scan.
    bench.nav.music.prepare(&frame, true);
    assert!(bench.nav.music.library_scan.is_some(), "library scan starts once is_scanned is true");
    bench.nav.music.prepare(&frame, true);
    assert!(bench.nav.music.library.is_some(), "library finishes after scan runs");
}

#[test]
fn cold_library_scan_shows_live_progress_and_surfaces_is_capped_summary() {
    let mut bench = seeded_music(
        "music-live-progress-and-cap",
        &[
            ("Sub/a.wav", make_wav(1, "One", "Ada", "Dawn", Some(1))),
            ("Sub/b.wav", make_wav(1, "Two", "Bea", "Dusk", Some(1))),
        ],
    );

    // Pause background lane while switching to Artists.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let guard = bench.fake.lane_pause.hold();
    bench.tap(Touch::Filter(1));
    let Top::Files(initial) = top(&mut bench) else { panic!("expected non-blocking list") };
    assert!(initial.is_busy, "cold scan sets busy indicator");
    assert_eq!(initial.summary, language::string(Label::MusicScanning));
    let pace_zero = bench.nav.pace(&bench.app, &bench.view);

    // Phase 1 discovery count updates summary and pace stamp.
    let progress = bench.nav.music.library_scan.as_ref().expect("active scan").progress.clone();
    progress.set_discovered(312);
    let pace_mid = bench.nav.pace(&bench.app, &bench.view);
    assert_ne!(pace_zero, pace_mid, "discovery progress bumps pace stamp");
    let Top::Files(mid) = top(&mut bench) else { panic!("expected progress list") };
    assert!(mid.summary.contains("312"), "summary shows discovered count: {}", mid.summary);

    // Phase 2 reading updates progress with done/total and percent.
    progress.set_total(821);
    progress.set_indexed(142);
    progress.set_phase(ScanPhase::Reading);
    let pace_read = bench.nav.pace(&bench.app, &bench.view);
    assert_ne!(pace_mid, pace_read, "reading progress bumps pace stamp");
    let Top::Files(reading) = top(&mut bench) else { panic!("expected reading list") };
    assert!(reading.summary.contains("142/821") && reading.summary.contains("17%"), "{}", reading.summary);

    drop(guard);
    finish_scan(&mut bench);
    assert!(bench.nav.music.library.is_some());

    // Mark index capped and verify summaries show plus.
    let mut capped = (*bench.nav.music.library.clone().unwrap()).clone();
    capped.is_capped = true;
    bench.nav.music.library = Some(Arc::new(capped));
    bench.nav.music.rebuild_library_view();
    let Top::Files(artists) = top(&mut bench) else { panic!("not Artists") };
    assert!(artists.summary.contains('+'), "Artists shows cap mark: {}", artists.summary);

    bench.tap(Touch::Filter(2));
    let Top::Files(albums) = top(&mut bench) else { panic!("not Albums") };
    assert!(albums.summary.contains('+'), "Albums shows cap mark: {}", albums.summary);

    bench.press(Key::A);
    let Top::Files(album_songs) = top(&mut bench) else { panic!("not Album songs") };
    assert!(album_songs.summary.contains('+'), "Album songs shows cap mark: {}", album_songs.summary);

    // Playlists summary does not inherit library truncation mark.
    bench.tap(Touch::Filter(3));
    let Top::Files(playlists) = top(&mut bench) else { panic!("not Playlists") };
    assert!(!playlists.summary.contains('+'), "Playlists never shows cap mark: {}", playlists.summary);
}

#[test]
fn sorting_fixes_album_only_artist_natural_numbers_and_multidisc_play_all() {
    let mut bench = seeded_music(
        "music-sorting-fixes",
        &[
            ("01.wav", make_wav(1, "Track 10", "Band 10", "Record", Some(1))),
            ("02.wav", make_wav(1, "Track 2", "Band 2", "Record", Some(2))),
            ("03.wav", make_wav(1, "Album Only", "", "AAA Soundtrack", Some(3))),
        ],
    );

    // Folders Sort::Artist puts untagged last and Band 2 first.
    bench.press(Key::Select);
    bench.tap(Touch::Row(2));
    assert_eq!(names(&mut bench), ["Track 2", "Track 10", "Album Only"]);
    // Descending artist still keeps album-only untagged track last.
    bench.tap(Touch::Row(4));
    assert_eq!(names(&mut bench), ["Track 10", "Track 2", "Album Only"]);

    // Folders Sort::Title orders Track 2 before Track 10 naturally.
    bench.tap(Touch::Row(1));
    assert_eq!(names(&mut bench), ["Album Only", "Track 2", "Track 10"]);
    bench.press(Key::B);

    // Library Sort::Title orders Track 2 before Track 10.
    bench.tap(Touch::Filter(2));
    bench.screens();
    // Open Record album (row 1 after AAA Soundtrack).
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.press(Key::Select);
    bench.tap(Touch::Row(1));
    assert_eq!(names(&mut bench), ["Track 2", "Track 10"]);

    // Recursive Play All orders discs and tracks naturally.
    let cache = SongCache::default();
    let format = Format { codec: Codec::Wav, rate: 8000, channels: 1, kbps: 128, frames: Some(800) };
    let sample = wav();
    let specs = [
        ("/collect/Disc 10/Track 10.wav", "Set", None, None),
        ("/collect/Disc 2/Track 10.wav", "Set", None, None),
        ("/collect/Disc 2/Track 2.wav", "Set", None, None),
        ("/collect/Mixed/a10_t1.wav", "Album 10", Some(1), Some(1)),
        ("/collect/Mixed/a2_t2.wav", "Album 2", Some(1), Some(2)),
        ("/collect/Mixed/a2_t1.wav", "Album 2", Some(1), Some(1)),
        ("/collect/Mixed/untagged.wav", "", None, None),
        ("/collect/Multi/d2t1.wav", "Set", Some(2), Some(1)),
        ("/collect/Multi/d1t2.wav", "Set", Some(1), Some(2)),
        ("/collect/Multi/d2t2.wav", "Set", Some(2), Some(2)),
        ("/collect/Multi/d1t1.wav", "Set", Some(1), Some(1)),
        ("/collect/Multi/bonus.wav", "Set", None, None),
    ];
    for (path, album, disc, track) in specs {
        bench.app.sd.mkdirs(paths::parent(path)).unwrap();
        bench.app.sd.write_all(path, &sample).unwrap();
        let entry = bench.app.sd.stat(path).unwrap();
        let tags =
            Tags { title: paths::stem(paths::name(path)).into(), album: album.into(), track, disc, ..Tags::default() };
        cache.put(path.into(), entry.size, entry.mtime.unwrap_or(0), Cached::Song { tags, format });
    }
    let cancel = AtomicBool::new(false);
    let collected = collect_tracks(bench.app.sd.as_ref(), "/collect", &cache, &cancel, None, || {});
    let paths_out: Vec<&str> = collected.iter().map(|track| track.path.as_str()).collect();
    assert_eq!(
        paths_out,
        [
            "/collect/Disc 2/Track 2.wav",
            "/collect/Disc 2/Track 10.wav",
            "/collect/Disc 10/Track 10.wav",
            "/collect/Mixed/a2_t1.wav",
            "/collect/Mixed/a2_t2.wav",
            "/collect/Mixed/a10_t1.wav",
            "/collect/Mixed/untagged.wav",
            "/collect/Multi/d1t1.wav",
            "/collect/Multi/d1t2.wav",
            "/collect/Multi/d2t1.wav",
            "/collect/Multi/d2t2.wav",
            "/collect/Multi/bonus.wav",
        ]
    );
}

#[test]
fn console_new_folder_new_file_and_rename_emit_single_jobs_and_update_caches() {
    let mut bench = music("music-console-changes", &["a.wav"]);
    // Build library index so we can observe library freshness invalidation.
    bench.tap(Touch::Filter(1));
    bench.screens();
    assert!(!bench.nav.music.library_freshness.is_stale());
    bench.tap(Touch::Filter(0));
    bench.screens();

    let count_jobs =
        |bench: &Bench| bench.app.state.finished().into_iter().filter(|item| matches!(item, Finished::Job(_))).count();
    let initial_items = bench.app.dirs.find("/music").unwrap().direct_items;
    let initial_songs = bench.app.dirs.find("/music").unwrap().direct_songs;
    let mut jobs = count_jobs(&bench);

    // NewFolder emits one job and increments direct_items once.
    assert!(bench.nav.files.start(&bench.app, Change::NewFolder { path: "/music/Fresh".into() }).is_none());
    jobs += 1;
    assert_eq!(count_jobs(&bench), jobs);
    bench.screens();
    assert_eq!(bench.app.dirs.find("/music").unwrap().direct_items, initial_items + 1);
    assert!(bench.app.dirs.find("/music/Fresh").is_some());
    assert!(bench.nav.music.library_freshness.is_stale());
    assert!(names(&mut bench).iter().any(|name| name == "Fresh"));

    // NewFile emits one job and increments counts once.
    bench.nav.music.library_freshness = super::super::views::LibraryFreshness::Fresh;
    assert!(bench.nav.files.start(&bench.app, Change::NewFile { path: "/music/blank.wav".into() }).is_none());
    jobs += 1;
    assert_eq!(count_jobs(&bench), jobs);
    bench.screens();
    assert_eq!(bench.app.dirs.find("/music").unwrap().direct_items, initial_items + 2);
    assert_eq!(bench.app.dirs.find("/music").unwrap().direct_songs, initial_songs + 1);
    assert!(bench.nav.music.library_freshness.is_stale());

    // Rename with Undo emits one job with moved pair.
    bench.nav.music.playlists.toggle_favorite("/music/a.wav").unwrap();
    bench.nav.music.library_freshness = super::super::views::LibraryFreshness::Fresh;
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/a.wav".into(), to: "/music/b.wav".into() })
            .is_none()
    );
    jobs += 1;
    assert_eq!(count_jobs(&bench), jobs);
    bench.screens();
    assert!(bench.nav.music.library_freshness.is_stale());
    assert!(bench.nav.music.playlists.is_favorite("/music/b.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/a.wav"));

    // Rename without Undo still emits one Kind::Rename job.
    bench.app.update_settings(|settings| settings.undo_space = UndoSpace::OFF);
    bench.nav.music.library_freshness = super::super::views::LibraryFreshness::Fresh;
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/b.wav".into(), to: "/music/c.wav".into() })
            .is_none()
    );
    jobs += 1;
    assert_eq!(count_jobs(&bench), jobs);
    bench.screens();
    assert!(bench.nav.music.library_freshness.is_stale());
    assert!(bench.nav.music.playlists.is_favorite("/music/c.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/b.wav"));
    assert!(matches!(
        bench.app.state.finished().last(),
        Some(Finished::Job(done))
            if done.job.kind == Kind::Rename
                && done.job.subject == Subject::Path("/music/b.wav".into())
                && done.moved == [("/music/b.wav".into(), "/music/c.wav".into())]
    ));
}

#[test]
fn playlists_follow_a_folder_rename_and_offer_remove_missing_after_deletes() {
    let mut bench = music("music-playlist-reconcile", &["AlbumA/01.wav", "keep.wav", "gone.wav"]);
    let list_id = bench.nav.music.playlists.create("Road", &[]).unwrap();
    bench.nav.music.playlists.toggle_favorite("/music/AlbumA/01.wav").unwrap();
    bench.nav.music.playlists.toggle_favorite("/music/gone.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/AlbumA/01.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/keep.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/gone.wav").unwrap();
    bench.screens();

    // Folder rename remaps nested paths in Favorites and Road.
    bench.app.update_settings(|settings| settings.undo_space = UndoSpace::OFF);
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Rename { from: "/music/AlbumA".into(), to: "/music/AlbumB".into() })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumB/01.wav"));
    assert!(!bench.nav.music.playlists.is_favorite("/music/AlbumA/01.wav"));
    assert_eq!(
        bench.nav.music.playlists.playlist(&list_id).unwrap().tracks,
        ["/music/AlbumB/01.wav", "/music/keep.wav", "/music/gone.wav"]
    );

    // A deleted song stays in Favorites and Road.
    assert!(
        bench
            .nav
            .files
            .start(&bench.app, Change::Delete { paths: vec!["/music/AlbumB/01.wav".into()], pace: Pace::Foreground })
            .is_none()
    );
    bench.screens();
    assert!(bench.nav.music.playlists.is_favorite("/music/AlbumB/01.wav"));
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks.len(), 3);

    // gone.wav leaves the card outside the app.
    bench.app.sd.remove_file("/music/gone.wav").unwrap();

    // Open Road: both show Missing and cannot play.
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    let Top::Files(list) = top(&mut bench) else { panic!("not playlist view") };
    let kinds: Vec<FileKind> = list.rows.rows.iter().map(|row| row.kind).collect();
    assert_eq!(kinds, [FileKind::Other, FileKind::Audio, FileKind::Other]);
    assert_eq!(list.rows.rows[0].meta, language::string(Label::MusicMissing));
    assert_eq!(list.rows.rows[2].meta, language::string(Label::MusicMissing));

    // Missing row disables Play and offers Remove missing.
    let Bottom::FilePanel(panel) = bench.screens().1.body else { panic!("not FilePanel") };
    assert!(!panel.is_primary_on, "missing track disables Play");
    assert_eq!(panel.item.as_ref().unwrap().detail, language::string(Label::MusicMissing));
    bench.press(Key::A);
    assert!(matches!(top(&mut bench), Top::Files(_)), "A on missing track stays in list");

    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Song Options") };
    let remove_idx = grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::ActionRemoveMissing))
        .expect("Remove missing choice shown");
    assert_eq!(grid.cells[remove_idx].value, "2");
    bench.tap(Touch::Row(remove_idx));
    bench.screens();
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/keep.wav"]);

    // Open Favorites, go back, and pick Remove missing.
    bench.press(Key::B);
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(fav_grid) = bench.screens().1.body else { panic!("not Favorites Options") };
    let fav_remove = fav_grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::ActionRemoveMissing))
        .expect("Favorites Playlist Options offers Remove missing");
    bench.tap(Touch::Row(fav_remove));
    bench.screens();
    assert_eq!(bench.nav.music.playlists.favorites_count(), 0);

    // Persisted playlists reload cleanly with both missing tracks gone.
    let reloaded = Playlists::default();
    reloaded.load(bench.app.sd.as_ref(), &bench.app.state);
    assert_eq!(reloaded.favorites_count(), 0);
    assert_eq!(reloaded.playlist(&list_id).unwrap().tracks, ["/music/keep.wav"]);
    bench.app.music.quit();
    settled(&bench.app);
}

#[test]
fn collected_songs_go_by_what_shows_of_their_file_names() {
    let name = "\u{202E}gnoS\u{200B}.wav";
    let bench = music("music-hidden-file-name", &[name]);
    let tracks =
        collect_tracks(bench.app.sd.as_ref(), "/music", &SongCache::default(), &AtomicBool::new(false), None, || {});
    let path = format!("/music/{name}");
    assert_eq!(tracks.iter().map(|track| (&*track.title, &*track.path)).collect::<Vec<_>>(), [("gnoS", &*path)]);
}
