use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::platform::Fs;
use server::storage::{Change, Pace};
use server::time::Formats;
use server::undo;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};

use super::io_reconcile::StatGateFs;
use super::{music, read_ahead};
use crate::language;
use crate::tests::{Bench, Gate, answered, card, wav};
use crate::whole::FsExt;

#[test]
fn user_playlist_song_options_shows_remove_missing_on_valid_row() {
    let mut bench = music("music-user-playlist-remove-missing", &["live.wav", "gone.wav"]);
    let list_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/live.wav").unwrap();
    bench.nav.music.playlists.add_track(&list_id, "/music/gone.wav").unwrap();
    bench.screens();
    bench.app.sd.remove_file("/music/gone.wav").unwrap();

    // Open user playlist with cursor on valid track 0.
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert_eq!(bench.nav.music.playlist_missing_count(&list_id), 1);

    // Song Options on valid row still offers Remove missing.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Song Options") };
    let remove_idx = grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::ActionRemoveMissing))
        .expect("Remove missing visible on valid row");
    assert!(grid.cells[remove_idx].is_enabled);
    assert_eq!(grid.cells[remove_idx].value, language::count(1));
    assert!(grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionShowInFiles)));

    // Choosing Remove missing prunes absent track and keeps valid row.
    bench.tap(Touch::Row(remove_idx));
    bench.screens();
    assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, ["/music/live.wav"]);

    // Reopening Song Options hides Remove missing once clean.
    bench.press(Key::X);
    let Bottom::Grid(clean) = bench.screens().1.body else { panic!("not Song Options") };
    assert!(!clean.cells.iter().any(|cell| cell.label == language::string(Label::ActionRemoveMissing)));
}

#[test]
fn playlist_check_lru_preserves_multiple_playlists_and_evicts_at_cap() {
    let mut bench = music("music-playlist-check-lru", &["a.wav", "b.wav", "gone_a.wav", "gone_b.wav"]);
    let first = bench.nav.music.playlists.create("First", &[]).unwrap();
    let second = bench.nav.music.playlists.create("Second", &[]).unwrap();
    bench.nav.music.playlists.add_track(&first, "/music/a.wav").unwrap();
    bench.nav.music.playlists.add_track(&first, "/music/gone_a.wav").unwrap();
    bench.nav.music.playlists.add_track(&second, "/music/b.wav").unwrap();
    bench.nav.music.playlists.add_track(&second, "/music/gone_b.wav").unwrap();
    bench.screens();
    bench.app.sd.remove_file("/music/gone_a.wav").unwrap();
    bench.app.sd.remove_file("/music/gone_b.wav").unwrap();

    // Opening First then Second keeps both cached in LRU.
    let rev = bench.nav.music.playlists.revision();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&first, rev));
    assert_eq!(bench.nav.music.playlist_missing_count(&first), 1);

    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&first, rev), "First stays cached");
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&second, rev), "Second is cached");
    assert_eq!(bench.nav.music.playlist_io.checked_len(), 2);
    assert_eq!(bench.nav.music.playlist_missing_count(&first), 1);
    assert_eq!(bench.nav.music.playlist_missing_count(&second), 1);

    // Focusing past 16 playlists evicts oldest without exceeding cap.
    bench.press(Key::B);
    let mut extra = Vec::new();
    for i in 0..16 {
        let id = bench.nav.music.playlists.create(&format!("List {i:02}"), &[]).unwrap();
        bench.nav.music.playlists.add_track(&id, "/music/a.wav").unwrap();
        extra.push(id);
    }
    let rev = bench.nav.music.playlists.revision();
    // Step across 16 playlists from First through List 13.
    bench.press(Key::Up);
    bench.screens();
    assert_eq!(bench.nav.music.playlist_io.checked_len(), 1);
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&first, rev));
    assert!(!bench.nav.music.playlist_io.has_checked_playlist(&second, rev));
    for _ in 0..15 {
        bench.press(Key::Down);
        bench.screens();
    }
    assert_eq!(bench.nav.music.playlist_io.checked_len(), 16);
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&first, rev));
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&second, rev));

    // Re-focus First to promote it ahead of Second.
    for _ in 0..15 {
        bench.press(Key::Up);
    }
    bench.screens();

    // Focusing 17th playlist evicts Second while keeping promoted First.
    for _ in 0..16 {
        bench.press(Key::Down);
    }
    bench.screens();
    assert_eq!(bench.nav.music.playlist_io.checked_len(), 16);
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&first, rev), "promoted First survives eviction");
    assert!(!bench.nav.music.playlist_io.has_checked_playlist(&second, rev), "unpromoted Second evicted");
    assert!(bench.nav.music.playlist_io.has_checked_playlist(&extra[14], rev));

    // Invalidation clears every cached entry cleanly.
    bench.nav.music.playlist_io.invalidate_checked();
    assert_eq!(bench.nav.music.playlist_io.checked_len(), 0);
}

#[test]
fn top_level_playlists_focus_checks_off_thread_and_refreshes_options() {
    let mut bench = music("music-top-level-playlist-check", &["live.wav", "gone.wav"]);
    let dead = bench.nav.music.playlists.create("Dead", &[]).unwrap();
    let mixed = bench.nav.music.playlists.create("Mixed", &[]).unwrap();
    bench.nav.music.playlists.add_track(&dead, "/music/gone.wav").unwrap();
    bench.nav.music.playlists.add_track(&mixed, "/music/live.wav").unwrap();
    bench.nav.music.playlists.add_track(&mixed, "/music/gone.wav").unwrap();
    bench.screens();
    bench.app.sd.remove_file("/music/gone.wav").unwrap();

    // Focus unopened Dead at top-level Playlists: check populates missing count.
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.screens();
    assert_eq!(bench.nav.music.playlist_missing_count(&dead), 1);

    // Dead Playlist Options shows Remove missing and disables Play/Shuffle.
    bench.press(Key::X);
    let Bottom::Grid(dead_grid) = bench.screens().1.body else { panic!("not Playlist Options") };
    assert!(dead_grid.cells.iter().any(|cell| cell.label == language::string(Label::ActionRemoveMissing)));
    let play = dead_grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    let shuffle = dead_grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionShuffleAll)).unwrap();
    assert!(!play.is_enabled && !shuffle.is_enabled, "all-missing playlist disables playback");
    bench.press(Key::B);

    // Focus unopened Mixed at top-level Playlists: 1 missing, Play enabled.
    bench.press(Key::Down);
    bench.screens();
    assert_eq!(bench.nav.music.playlist_missing_count(&mixed), 1);
    bench.press(Key::X);
    let Bottom::Grid(mixed_grid) = bench.screens().1.body else { panic!("not Playlist Options") };
    let remove = mixed_grid
        .cells
        .iter()
        .find(|cell| cell.label == language::string(Label::ActionRemoveMissing))
        .expect("Mixed shows Remove missing");
    assert_eq!(remove.value, language::count(1));
    let play = mixed_grid.cells.iter().find(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    assert!(play.is_enabled, "playlist with valid tracks keeps Play enabled");
}

#[test]
fn async_top_level_check_refreshes_open_playlist_options() {
    let inner = card("music-async-playlist-options-refresh");
    inner.mkdirs(dirs::APP).unwrap();
    answered().save(inner.as_ref(), Formats::default()).unwrap();
    inner.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    inner.mkdirs("/music").unwrap();
    inner.write_all("/music/live.wav", &wav()).unwrap();

    let gate = Arc::new(Gate::open());
    let wrapped: Arc<dyn Fs> =
        Arc::new(StatGateFs { inner: inner.clone(), target: "/music/gone.wav".into(), gate: gate.clone() });
    let mut bench = Bench::on(wrapped);
    read_ahead(&mut bench);
    let dead = bench.nav.music.playlists.create("Dead", &[]).unwrap();
    bench.nav.music.playlists.add_track(&dead, "/music/gone.wav").unwrap();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(3));
    bench.screens();

    // Move cursor onto Rename while check blocks on stat.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();
    bench.press(Key::Down);
    bench.press(Key::X);
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "playlist check never reached stat");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.press(Key::Down);
    bench.press(Key::Down);
    let Bottom::Grid(before) = bench.screens().1.body else { panic!("not Playlist Options") };
    assert!(!before.cells.iter().any(|cell| cell.label == language::string(Label::ActionRemoveMissing)));
    assert_eq!(before.cursor, 2);
    assert_eq!(before.cells[before.cursor].label, language::string(Label::ActionRename));

    // Refreshing keeps Rename highlighted even after Remove missing appears.
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.playlist_io.has_checked() {
        assert!(Instant::now() < deadline, "playlist check never completed");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    let Bottom::Grid(after) = bench.screens().1.body else { panic!("not Playlist Options") };
    assert!(after.cells.iter().any(|cell| cell.label == language::string(Label::ActionRemoveMissing)));
    assert_eq!(after.cursor, 3, "Rename stays selected after Remove missing inserts above it");
    assert_eq!(after.cells[after.cursor].label, language::string(Label::ActionRename));
    let play = after.cells.iter().find(|cell| cell.label == language::string(Label::ActionPlayAll)).unwrap();
    assert!(!play.is_enabled, "Play disables once missing check finishes");
    bench.press(Key::B);

    // Open Song Options with cursor on Show in Files.
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let mix = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    bench.nav.music.playlists.add_track(&mix, "/music/live.wav").unwrap();
    bench.nav.music.playlists.add_track(&mix, "/music/gone.wav").unwrap();
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::X);
    let Bottom::Grid(song_before) = bench.screens().1.body else { panic!("not Song Options") };
    let last_idx = song_before.cells.len() - 1;
    assert_eq!(song_before.cells[last_idx].label, language::string(Label::ActionShowInFiles));
    for _ in 0..last_idx {
        bench.press(Key::Down);
    }
    let Bottom::Grid(at_end) = bench.screens().1.body else { panic!("not Song Options") };
    assert_eq!(at_end.cursor, last_idx);

    // Deleting live.wav hides Show in Files and clamps cursor.
    inner.remove_file("/music/live.wav").unwrap();
    bench.nav.music.playlist_io.invalidate_checked();
    let Bottom::Grid(clamped) = bench.screens().1.body else { panic!("not Song Options") };
    assert_eq!(clamped.cells.len(), last_idx);
    assert_eq!(clamped.cursor, clamped.cells.len() - 1, "cursor clamps when final item disappears");
    assert!(!clamped.cells.iter().any(|cell| cell.label == language::string(Label::ActionShowInFiles)));
}

#[test]
fn fast_scroll_at_top_level_playlists_cancels_previous_check_and_checks_next() {
    let inner = card("music-fast-scroll-playlist-cancel");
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
    let alpha = bench.nav.music.playlists.create("Alpha", &[]).unwrap();
    let beta = bench.nav.music.playlists.create("Beta", &[]).unwrap();
    bench.nav.music.playlists.add_track(&alpha, "/music/a.wav").unwrap();
    bench.nav.music.playlists.add_track(&beta, "/music/b.wav").unwrap();
    bench.nav.music.playlists.add_track(&beta, "/music/gone_b.wav").unwrap();
    let rev = bench.nav.music.playlists.revision();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(3));
    bench.screens();

    // Focus Alpha so its async check blocks inside stat.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    gate.close();
    bench.press(Key::Down);
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls() == 0 {
        assert!(Instant::now() < deadline, "Alpha check never reached stat");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    let cancel = bench.nav.music.playlist_io.check_cancel_flag().expect("Alpha check cancel flag");
    assert!(!cancel.load(Ordering::Relaxed));

    // Scrolling to Beta cancels Alpha check and checks Beta.
    bench.press(Key::Down);
    bench.screens();
    assert!(cancel.load(Ordering::Relaxed), "moving focus off Alpha cancels its in-flight check");
    gate.release();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.nav.music.playlist_io.has_checked_playlist(&beta, rev) {
        assert!(Instant::now() < deadline, "Beta check never completed");
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!bench.nav.music.playlist_io.has_checked_playlist(&alpha, rev), "cancelled Alpha not cached");
    assert_eq!(bench.nav.music.playlist_missing_count(&beta), 1);
}

#[test]
fn song_options_resolves_live_playlist_position_after_concurrent_removal() {
    let mut bench = music("music-song-options-live-pos", &["a.wav", "b.wav", "c.wav"]);
    let mix = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    for path in ["/music/a.wav", "/music/b.wav", "/music/c.wav"] {
        bench.nav.music.playlists.add_track(&mix, path).unwrap();
    }
    bench.screens();

    // Open Song Options on track B (index 1).
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::X);
    let find_row = |grid: &ui::model::Grid, label: Label| {
        grid.cells.iter().position(|cell| cell.label == language::string(label)).expect("expected cell")
    };
    let Bottom::Grid(initial) = bench.screens().1.body else { panic!("not Song Options") };
    let remove_idx = find_row(&initial, Label::ActionRemoveFromPlaylist);
    let up_idx = find_row(&initial, Label::ActionMoveUp);
    let down_idx = find_row(&initial, Label::ActionMoveDown);
    assert!(initial.cells[up_idx].is_enabled && initial.cells[down_idx].is_enabled);

    // A leaves concurrently; B shifts to index 0.
    bench.nav.music.playlists.remove_track(&mix, "/music/a.wav").unwrap();
    let Bottom::Grid(shifted) = bench.screens().1.body else { panic!("Song Options stayed open") };
    assert!(!shifted.cells[up_idx].is_enabled, "MoveUp disables once B shifts to index 0");
    assert!(shifted.cells[down_idx].is_enabled, "MoveDown stays enabled at index 0 of 2");

    // MoveDown moves B to index 1; MoveUp restores.
    bench.tap(Touch::Row(down_idx));
    assert_eq!(bench.nav.music.playlists.playlist(&mix).unwrap().tracks, ["/music/c.wav", "/music/b.wav"]);
    let Bottom::Grid(after_down) = bench.screens().1.body else { panic!("Song Options stayed open") };
    assert!(after_down.cells[up_idx].is_enabled && !after_down.cells[down_idx].is_enabled);
    bench.tap(Touch::Row(up_idx));
    assert_eq!(bench.nav.music.playlists.playlist(&mix).unwrap().tracks, ["/music/b.wav", "/music/c.wav"]);

    // RemoveFromPlaylist removes B by path, never C at stale index.
    bench.tap(Touch::Row(remove_idx));
    assert_eq!(bench.nav.music.playlists.playlist(&mix).unwrap().tracks, ["/music/c.wav"]);
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(_)), "Remove closed Song Options");

    // Target vanishing while Song Options stays open closes cleanly.
    let vanish = bench.nav.music.playlists.create("Vanish", &[]).unwrap();
    for path in ["/music/a.wav", "/music/b.wav", "/music/c.wav"] {
        bench.nav.music.playlists.add_track(&vanish, path).unwrap();
    }
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::X);
    bench.screens();
    bench.nav.music.playlists.remove_track(&vanish, "/music/b.wav").unwrap();
    let Bottom::Grid(gone) = bench.screens().1.body else { panic!("Song Options grid") };
    assert!(!gone.cells[remove_idx].is_enabled && !gone.cells[up_idx].is_enabled && !gone.cells[down_idx].is_enabled);
    bench.tap(Touch::Row(down_idx));
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(_)), "vanished target closes Song Options cleanly");
    assert_eq!(bench.nav.music.playlists.playlist(&vanish).unwrap().tracks, ["/music/a.wav", "/music/c.wav"]);
}

#[test]
fn undoing_a_deletion_leaves_the_star_and_the_playlist_entry() {
    let mut bench = music("music-undo-delete-keeps-star", &["Album/one.wav", "Album/two.wav"]);
    let list_id = bench.nav.music.playlists.create("Mix", &[]).unwrap();
    let songs = ["/music/Album/one.wav", "/music/Album/two.wav"];
    for path in songs {
        bench.nav.music.playlists.toggle_favorite(path).unwrap();
        bench.nav.music.playlists.add_track(&list_id, path).unwrap();
    }
    bench.screens();

    let missing = |bench: &mut Bench| {
        bench.nav.music.start_playlist_check(&bench.app, &list_id);
        bench.screens();
        bench.nav.music.playlist_missing_count(&list_id)
    };
    for (deleted, folder) in [("/music/Album/one.wav", "/music/Album"), ("/music/Album", "/music")] {
        let change = Change::Delete { paths: vec![deleted.into()], pace: Pace::Foreground };
        assert!(bench.nav.files.start(&bench.app, change).is_none());
        bench.screens();
        assert!(missing(&mut bench) > 0, "{deleted} is shown as missing");

        undo::restore_in_job(bench.app.sd.as_ref(), &bench.app.state, folder).unwrap().unwrap();
        bench.screens();
        assert!(songs.iter().all(|path| bench.nav.music.playlists.is_favorite(path)), "{deleted} keeps its star");
        assert_eq!(bench.nav.music.playlists.playlist(&list_id).unwrap().tracks, songs);
        assert_eq!(missing(&mut bench), 0, "{deleted} is back");
    }
    bench.app.music.quit();
}
