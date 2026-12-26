//! How counting many folders shares threads and the card.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use server::music::player::Command;
use server::period::COUNT_REST;
use server::state::{Active, Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Key, Tab, Touch};
use ui::screens::FILE_LIST_ROWS;

use super::super::Page;
use super::from_card::{counts, lists, next_run, settle};
use super::{ended, read_ahead};
use crate::nav::tests::on;
use crate::tests::{Bench, Held, SpyFs, firmware, settled, wait_until, wav};
use crate::whole::FsExt;

/// Folders in the library, `s00` first.
const FOLDERS: usize = 24;

/// A later run on `FOLDERS` one-song folders and a song.
fn many(name: &str) -> (Bench, Arc<SpyFs>) {
    let mut songs: Vec<String> = (0..FOLDERS).map(|at| format!("s{at:02}/a.wav")).collect();
    songs.push("z.wav".into());
    let songs: Vec<&str> = songs.iter().map(String::as_str).collect();
    let (mut bench, spy) = next_run(name, &songs);
    read_ahead(&mut bench);
    spy.clear();
    (bench, spy)
}

/// Opens Music and stops its count as it lists `folder`.
fn held_at(bench: &mut Bench, spy: &SpyFs, folder: &str) -> Held {
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let (hit, pause) = spy.pause_on("list", folder);
    let held = pause.hold();
    bench.tap(Touch::Tab(Tab::Music));
    wait_until(
        || {
            bench.screens();
            hit.load(Ordering::Acquire)
        },
        "the folder was not counted",
    );
    held
}

fn held_out_of_sight(bench: &mut Bench, spy: &SpyFs) -> Held {
    held_at(bench, spy, "/music/s10")
}

/// Folders inside `/music` listed so far.
fn counted(spy: &SpyFs) -> usize {
    lists(spy).iter().filter(|path| path.starts_with("/music/")).count()
}

fn is_stopped(bench: &Bench) -> bool {
    bench.nav.music.enrich_cancel.as_ref().expect("a count under way").load(Ordering::Relaxed)
}

/// Draws a few frames, each job ended before the next.
fn draw(bench: &mut Bench) {
    for _ in 0..4 {
        bench.screens();
        bench.fake.workers.settle();
    }
}

fn downloading(bench: &Bench) -> Active {
    let job = Job::new(Kind::Download, Subject::Path("/roms/game.gba".into()));
    bench.app.state.begin(job, 1, Reach::Anywhere)
}

/// Counts `folders` while a song plays, resting before each.
#[track_caller]
fn count_during_a_song(mut bench: Bench, spy: &SpyFs, folders: usize) {
    bench.app.music.audio_active_flag().store(true, Ordering::Release);
    let started = Instant::now();
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert!(started.elapsed() >= COUNT_REST * folders as u32, "it did not rest");
    assert_eq!(counted(spy), folders);
}

#[test]
fn folders_rest_before_each_read_while_a_song_plays() {
    let (bench, spy) = many("music-pace-song");
    count_during_a_song(bench, &spy, FOLDERS);
}

#[test]
fn a_row_that_holds_the_whole_library_rests_too() {
    let songs: Vec<String> = (0..FOLDERS).map(|at| format!("All/s{at:02}/a.wav")).collect();
    let songs: Vec<&str> = songs.iter().map(String::as_str).collect();
    let (mut bench, spy) = next_run("music-pace-one-row", &songs);
    read_ahead(&mut bench);
    spy.clear();
    count_during_a_song(bench, &spy, FOLDERS + 1);
}

#[test]
fn nothing_is_counted_while_a_file_downloads() {
    let (mut bench, spy) = many("music-pace-download");
    let held = held_out_of_sight(&mut bench, &spy);
    let download = downloading(&bench);
    bench.screens();
    assert!(is_stopped(&bench), "the count under way ends");
    spy.clear();
    drop(held);
    draw(&mut bench);
    assert_eq!(counted(&spy), 0);
    download.end(JobEnd::Done);
    settle(&mut bench);
    assert_eq!(counts(&mut bench)[0], format!("{} songs", FOLDERS + 1));
}

#[test]
fn nothing_is_counted_on_the_page_of_the_playing_song() {
    let (mut bench, spy) = many("music-pace-playing");
    spy.write_all("/3ds/dspfirm.cdc", &firmware()).unwrap();
    let held = held_out_of_sight(&mut bench, &spy);
    bench.nav.music.cursor.jump(FOLDERS, FOLDERS + 1, FILE_LIST_ROWS);
    bench.press(Key::A);
    settled(&bench.app);
    // Paused, so that it cannot end meanwhile.
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    bench.screens();
    assert_eq!(bench.nav.music.page, Page::Playing);
    assert!(is_stopped(&bench), "the count under way ends");
    spy.clear();
    drop(held);
    draw(&mut bench);
    assert_eq!(bench.nav.music.page, Page::Playing);
    assert_eq!(counted(&spy), 0);
    bench.press(Key::B);
    settle(&mut bench);
    assert_eq!(counts(&mut bench)[0], format!("{} songs", FOLDERS + 1));
}

#[test]
fn many_folders_are_counted_by_few_jobs() {
    let (mut bench, spy) = many("music-pace-jobs");
    let before = bench.fake.lane_spawns.load(Ordering::Acquire);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(counted(&spy), FOLDERS);
    let jobs = bench.fake.lane_spawns.load(Ordering::Acquire) - before;
    assert!(jobs < FOLDERS / 2, "{jobs} jobs");
}

#[test]
fn a_count_changes_the_listing_without_a_copy() {
    let (mut bench, _) = next_run("music-pace-copy", &["Rock/a.wav"]);
    read_ahead(&mut bench);
    let listing = |bench: &Bench| Arc::as_ptr(bench.nav.music.listing.as_ref().expect("a listing"));
    let before = listing(&bench);
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(listing(&bench), before);
    assert!(bench.nav.music.folders.has("/music"), "kept for the next visit");
}

#[test]
fn songs_read_change_the_listing_without_a_copy() {
    let mut bench = on("music-pace-songs", Tab::Home);
    bench.app.sd.mkdirs("/music").unwrap();
    for at in 0..9 {
        bench.app.sd.write_all(&format!("/music/{at}.wav"), &wav()).unwrap();
    }
    read_ahead(&mut bench);
    let listing = |bench: &Bench| bench.nav.music.listing.clone().expect("a listing");
    let before = Arc::as_ptr(&listing(&bench));
    assert!(listing(&bench).has_unprobed_songs());
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert!(!listing(&bench).has_unprobed_songs());
    assert_eq!(Arc::as_ptr(&listing(&bench)), before);
}

#[test]
fn rows_scrolled_to_are_counted_before_those_out_of_sight() {
    let (mut bench, spy) = many("music-pace-scroll");
    let held = held_out_of_sight(&mut bench, &spy);
    bench.screens();
    assert!(!is_stopped(&bench), "nothing comes first yet");
    bench.nav.music.cursor.jump(FOLDERS - 1, FOLDERS + 1, FILE_LIST_ROWS);
    bench.screens();
    assert!(is_stopped(&bench));
    spy.clear();
    drop(held);
    settle(&mut bench);
    let calls = spy.calls().into_iter().filter(|call| call.op == "list" && call.path.starts_with("/music/"));
    let mut first: Vec<String> = calls.map(|call| call.path).take(FILE_LIST_ROWS).collect();
    first.sort_unstable();
    let on_screen: Vec<String> = (FOLDERS - FILE_LIST_ROWS..FOLDERS).map(|at| format!("/music/s{at:02}")).collect();
    assert_eq!(first, on_screen);
    assert_eq!(counts(&mut bench)[0], format!("{} songs", FOLDERS + 1));
}

#[test]
fn a_job_elsewhere_ends_the_count_that_would_be_refused() {
    let (mut bench, spy) = many("music-pace-refused");
    let held = held_out_of_sight(&mut bench, &spy);
    ended(&bench.app.state, Kind::Upload, "/roms/game.gba");
    bench.nav.follow_browse_changes(&bench.app);
    assert!(!is_stopped(&bench), "it finds out by itself");
    spy.clear();
    drop(held);
    bench.fake.workers.settle();
    assert_eq!(counted(&spy), 0, "nothing more is listed");
    settle(&mut bench);
    assert_eq!(counted(&spy), FOLDERS - 10, "only those not counted yet");
    assert_eq!(counts(&mut bench)[0], format!("{} songs", FOLDERS + 1));
}

#[test]
fn a_tick_lets_the_count_of_the_open_tab_go_on() {
    for (name, folder) in [("music-pace-tick-shown", "/music/s02"), ("music-pace-tick-hidden", "/music/s10")] {
        let (mut bench, spy) = many(name);
        let held = held_at(&mut bench, &spy, folder);
        for _ in 0..3 {
            bench.nav.tick(&bench.app, true);
        }
        assert!(!is_stopped(&bench), "{folder}");
        drop(held);
        settle(&mut bench);
        assert_eq!(counted(&spy), FOLDERS, "each folder is listed once");
    }
}

#[test]
fn a_tick_in_the_dark_ends_the_count() {
    let (mut bench, spy) = many("music-pace-tick-dark");
    let _held = held_out_of_sight(&mut bench, &spy);
    bench.nav.tick(&bench.app, false);
    assert!(is_stopped(&bench));
}

#[test]
fn leaving_the_tab_ends_the_count_out_of_sight() {
    let (mut bench, spy) = many("music-pace-leave");
    let held = held_out_of_sight(&mut bench, &spy);
    bench.tap(Touch::Tab(Tab::Home));
    bench.nav.tick(&bench.app, true);
    assert!(is_stopped(&bench));
    spy.clear();
    drop(held);
    bench.fake.workers.settle();
    bench.nav.tick(&bench.app, true);
    assert_eq!(lists(&spy), [""; 0], "nothing is counted unseen");
    bench.tap(Touch::Tab(Tab::Music));
    settle(&mut bench);
    assert_eq!(counts(&mut bench)[0], format!("{} songs", FOLDERS + 1));
}
