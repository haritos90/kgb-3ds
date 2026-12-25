//! An earlier run's song counts, against the card now.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;

use server::browse::DirStatsCache;
use server::platform::Fs;
use server::state::Kind;
use ui::model::{FileList, Key, Tab, Top, Touch};

use super::{ended, music, read_ahead, top};
use crate::nav::typing::Searches;
use crate::tests::{Bench, FsCall, SpyFs, wait_until, wav};
use crate::whole::FsExt;

/// A later run, once an earlier one counted `songs`.
pub(super) fn next_run(name: &str, songs: &[&str]) -> (Bench, Arc<SpyFs>) {
    let mut first = music(name, songs);
    first.screens();
    first.nav.keep_music_cache(&first.app);
    let spy = SpyFs::new(first.app.sd.clone());
    drop(first);
    let bench = Bench::on(spy.clone());
    // Unsaved caches are written once idle long enough.
    bench.hold_clock();
    (bench, spy)
}

pub(super) fn list(bench: &mut Bench) -> FileList {
    let Top::Files(list) = top(bench) else { panic!("not the list") };
    list
}

/// What the rows say, after the summary.
pub(super) fn counts(bench: &mut Bench) -> Vec<String> {
    let list = list(bench);
    [list.summary].into_iter().chain(list.rows.rows.into_iter().map(|row| row.meta)).collect()
}

/// The music folders listed so far, in order of name.
pub(super) fn lists(spy: &SpyFs) -> Vec<String> {
    let calls = spy.calls().into_iter().filter(|call| call.op == "list" && call.path.starts_with("/music"));
    let mut paths: Vec<String> = calls.map(|call| call.path).collect();
    paths.sort_unstable();
    paths
}

/// Draws until no row waits for its count.
#[track_caller]
pub(super) fn settle(bench: &mut Bench) {
    wait_until(
        || {
            bench.screens();
            bench.nav.music.reading.is_free() && !bench.nav.music.is_enriching()
        },
        "the counts did not settle",
    );
}

#[test]
fn a_kept_count_shows_at_once_and_the_card_corrects_it() {
    let songs = ["Radios/StationA/a.wav", "Radios/StationB/b.wav", "Rock/c.wav", "Talk/d.wav"];
    let (mut bench, spy) = next_run("music-card-corrects", &songs);
    // Between the runs a computer changed the card.
    spy.write_all("/music/Radios/StationB/b2.wav", &wav()).unwrap();
    spy.write_all("/music/Radios/StationB/b3.wav", &wav()).unwrap();
    spy.remove_file("/music/Rock/c.wav").unwrap();
    spy.clear();

    read_ahead(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.tap(Touch::Tab(Tab::Music));
    assert_eq!(counts(&mut bench), ["4 songs", "2 songs", "1 song", "1 song"], "shown before they are counted");
    assert!(list(&mut bench).is_busy);
    assert_eq!(lists(&spy), ["/music"]);

    drop(held);
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["5 songs", "4 songs", "0 songs", "1 song"]);
    let once = ["/music", "/music/Radios", "/music/Radios/StationA", "/music/Radios/StationB", "/music/Rock"];
    assert_eq!(lists(&spy), [&once[..], &["/music/Talk"]].concat(), "each folder is listed once");
    let screen = thread::current().id();
    let on_screen = |call: &FsCall| call.thread == screen && call.path.starts_with("/music/");
    assert!(!spy.calls().iter().any(|call| call.op == "list" && on_screen(call)), "counted off the screen thread");

    // The next run starts from what the card said.
    bench.nav.keep_music_cache(&bench.app);
    let kept = DirStatsCache::default();
    kept.load(spy.as_ref());
    let songs = |path| kept.find(path).map(|stats| stats.recursive_songs);
    assert_eq!(["/music", "/music/Radios", "/music/Rock"].map(songs), [Some(5), Some(4), Some(0)]);
}

#[test]
fn a_folder_just_counted_is_not_listed_again() {
    let (mut bench, spy) = next_run("music-card-once", &["Radios/StationA/a.wav", "Rock/c.wav"]);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(lists(&spy), ["/music", "/music/Radios", "/music/Radios/StationA", "/music/Rock"]);
    spy.clear();
    for _ in 0..3 {
        bench.screens();
    }
    bench.tap(Touch::Tab(Tab::Home));
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(lists(&spy), [""; 0], "frames and visits read nothing");

    // Opened, a folder is listed; those inside are known.
    bench.press(Key::A);
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["1 song", "1 song"]);
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(lists(&spy), ["/music/Radios"]);
}

#[test]
fn folders_take_over_what_the_library_scan_counted() {
    let (mut bench, spy) = next_run("music-card-library", &["Radios/StationA/a.wav", "Rock/c.wav"]);
    spy.write_all("/music/Rock/d.wav", &wav()).unwrap();
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.press(Key::Right);
    wait_until(
        || {
            bench.screens();
            bench.nav.music.library_scan.is_none() && bench.nav.music.library.is_some()
        },
        "the library was not scanned",
    );
    spy.clear();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Key::Left);
    assert_eq!(counts(&mut bench), ["3 songs", "1 song", "2 songs"]);
    assert!(!list(&mut bench).is_busy, "nothing is left to count");
    drop(held);
    settle(&mut bench);
    assert_eq!(lists(&spy), [""; 0]);
}

#[test]
fn folders_a_search_hides_are_counted_after_the_rows_it_shows() {
    let (mut bench, spy) = next_run("music-card-search", &["Radios/a.wav", "Rock/b.wav"]);
    for path in ["/music/Radios/c.wav", "/music/Radios/d.wav", "/music/Rock/e.wav"] {
        spy.write_all(path, &wav()).unwrap();
    }
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.nav.music.search_for("Rock");
    bench.screens();
    assert_eq!(counts(&mut bench)[1..], ["2 songs"]);
    assert!(!list(&mut bench).is_busy, "nothing is left to count");
    let order: Vec<String> = spy.calls().into_iter().filter(|call| call.op == "list").map(|call| call.path).collect();
    assert!(order.ends_with(&["/music/Rock".to_string(), "/music/Radios".to_string()]), "{order:?}");
    spy.clear();
    assert!(bench.nav.music.clear_search());
    assert_eq!(counts(&mut bench), ["5 songs", "3 songs", "2 songs"]);
    assert_eq!(lists(&spy), [""; 0]);
}

#[test]
fn leaving_the_folder_stops_the_count_of_its_folders() {
    let (mut bench, spy) = next_run("music-card-leave", &["Radios/StationA/a.wav", "Rock/c.wav"]);
    read_ahead(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    let stop = bench.nav.music.enrich_cancel.clone().expect("a count under way");
    spy.clear();
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(stop.load(Ordering::Relaxed), "stopped as Rock opens");
    drop(held);
    settle(&mut bench);
    assert_eq!(bench.nav.music.folder, "/music/Rock");
    assert_eq!(lists(&spy), ["/music/Rock"], "the count stopped before it listed Radios");

    // Back, the folder left out is counted.
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(lists(&spy), ["/music/Radios", "/music/Radios/StationA", "/music/Rock"]);
}

#[test]
fn a_count_over_several_steps_keeps_the_number_shown() {
    let songs: Vec<String> = (0..20).map(|at| format!("Big/s{at:02}/a.wav")).collect();
    let songs: Vec<&str> = songs.iter().map(String::as_str).collect();
    let (mut bench, spy) = next_run("music-card-steps", &songs);
    spy.write_all("/music/Big/s19/b.wav", &wav()).unwrap();
    read_ahead(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.tap(Touch::Tab(Tab::Music));
    let mut seen = vec![counts(&mut bench).remove(1)];
    drop(held);
    wait_until(
        || {
            seen.push(counts(&mut bench).remove(1));
            !bench.nav.music.is_enriching()
        },
        "the counts did not settle",
    );
    seen.push(counts(&mut bench).remove(1));
    seen.dedup();
    assert_eq!(seen, ["20 songs", "21 songs"]);
}

#[test]
fn a_job_elsewhere_during_a_count_leaves_every_number_as_on_the_card() {
    let songs =
        ["Genre/a.wav", "Genre/b.wav", "Genre/Artist/c.wav", "Genre/Artist/Album/d.wav", "Genre/Artist/Album/e.wav"];
    let (mut bench, spy) = next_run("music-card-elsewhere", &songs);
    for name in ["f", "g"] {
        spy.write_all(&format!("/music/Genre/Artist/Album/{name}.wav"), &wav()).unwrap();
    }
    read_ahead(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    // Genre opens before its own count is done.
    let (hit, pause) = spy.pause_on("list", "/music/Genre/Artist");
    let first = pause.hold();
    bench.tap(Touch::Tab(Tab::Music));
    wait_until(
        || {
            bench.screens();
            hit.load(Ordering::Acquire)
        },
        "Genre was not counted",
    );
    bench.press(Key::A);
    let (hit, pause) = spy.pause_on("list", "/music/Genre/Artist/Album");
    let second = pause.hold();
    drop(first);
    wait_until(
        || {
            bench.screens();
            bench.nav.music.folder == "/music/Genre" && hit.load(Ordering::Acquire)
        },
        "Artist was not counted",
    );
    ended(&bench.app.state, Kind::Upload, "/roms/game.gba");
    bench.screens();
    drop(second);

    settle(&mut bench);
    let head = |bench: &mut Bench| counts(bench)[..2].to_vec();
    assert_eq!(head(&mut bench), ["7 songs", "5 songs"], "Genre and Artist");
    let stored = bench.app.dirs.find("/music/Genre/Artist").map(|stats| stats.recursive_songs);
    assert_eq!(stored, Some(5), "kept as it is shown");
    bench.press(Key::A);
    settle(&mut bench);
    assert_eq!(head(&mut bench), ["5 songs", "4 songs"], "Artist and Album");
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(head(&mut bench), ["7 songs", "5 songs"], "Genre again");
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(head(&mut bench), ["7 songs", "7 songs"], "the music folder and Genre");

    bench.nav.keep_music_cache(&bench.app);
    let kept = DirStatsCache::default();
    kept.load(spy.as_ref());
    let songs = |path| kept.find(path).map(|stats| stats.recursive_songs);
    let paths = ["/music", "/music/Genre", "/music/Genre/Artist", "/music/Genre/Artist/Album"];
    assert_eq!(paths.map(songs), [Some(7), Some(7), Some(5), Some(4)]);
}

#[test]
fn a_job_inside_corrects_a_folder_read_again_before_it() {
    let (mut bench, spy) = next_run("music-card-reread", &["Genre/a.wav", "Genre/b.wav", "y.wav"]);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    let head = |bench: &mut Bench| counts(bench)[..2].to_vec();
    assert_eq!(head(&mut bench), ["3 songs", "2 songs"]);
    bench.tap(Touch::Tab(Tab::Home));

    // The folder is read again, and the result waits.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    spy.write_all("/music/z.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/z.wav");
    let held = bench.fake.lane_pause.hold();
    bench.nav.tick(&bench.app, true);
    drop(held);
    bench.fake.workers.settle();
    assert!(bench.nav.music.reading.has_result());
    spy.write_all("/music/Genre/c.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/Genre/c.wav");
    bench.nav.tick(&bench.app, true);

    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(head(&mut bench), ["5 songs", "3 songs"], "the music folder and Genre");
    let stored = ["/music", "/music/Genre"].map(|path| bench.app.dirs.find(path).map(|stats| stats.recursive_songs));
    assert_eq!(stored, [Some(5), Some(3)]);
}

#[test]
fn a_job_inside_has_a_row_counted_that_is_no_longer_kept() {
    let (mut bench, spy) = next_run("music-card-dropped", &["Genre/Album/a.wav", "Rock/b.wav"]);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    // As when more folders are counted than kept.
    for path in ["/music/Genre", "/music/Rock"] {
        bench.app.dirs.forget_unread(path, bench.app.dirs.epoch());
    }
    spy.write_all("/music/Genre/Album/c.wav", &wav()).unwrap();
    spy.clear();
    ended(&bench.app.state, Kind::Upload, "/music/Genre/Album/c.wav");
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["3 songs", "2 songs", "1 song"]);
    assert_eq!(lists(&spy), ["/music/Genre", "/music/Genre/Album"], "only what the job touched");
}

#[test]
fn a_change_of_the_apps_own_is_counted_on_the_card() {
    let (mut bench, spy) =
        next_run("music-card-own", &["Radios/StationA/a.wav", "Radios/StationB/b.wav", "Rock/c.wav"]);
    read_ahead(&mut bench);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    spy.clear();
    // Three songs arrive, and the app hears of one.
    for name in ["d", "e", "f"] {
        spy.write_all(&format!("/music/Radios/StationA/{name}.wav"), &wav()).unwrap();
    }
    ended(&bench.app.state, Kind::Upload, "/music/Radios/StationA/d.wav");
    settle(&mut bench);
    assert_eq!(counts(&mut bench), ["6 songs", "5 songs", "1 song"]);
    assert_eq!(lists(&spy), ["/music/Radios", "/music/Radios/StationA"], "only what changed is listed");
}
