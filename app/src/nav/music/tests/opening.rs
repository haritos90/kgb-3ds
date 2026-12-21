use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::config::Folder;
use server::lock::LockExt;
use server::period::SLOW_LISTING;
use server::state::Kind;
use server::storage::Storage;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};
use ui::pace::Pace;

use super::{ended, music, names};
use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, wav};
use crate::whole::FsExt;

/// Waits until the music lane has a finished result waiting.
fn wait_read(bench: &Bench) {
    let limit = Instant::now() + Duration::from_secs(2);
    while !bench.nav.music.reading.has_result() && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(bench.nav.music.reading.has_result(), "background read did not finish");
}

#[test]
fn fast_open_never_shows_reading_notice_and_slow_open_shows_it_at_threshold() {
    let mut bench = music("music-delayed-notice", &["Fast/a.wav", "Slow/b.wav"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    // Hold worker so Fast stays in flight before SLOW_LISTING.
    let guard = pause.locked();
    bench.press(Key::A);
    let started = Instant::now();
    let (fast_top, fast_bottom) = bench.screens_at(started + SLOW_LISTING.saturating_sub(Duration::from_millis(20)));
    assert!(matches!(fast_top.body, Top::Files(_)), "previous list stays on screen before SLOW_LISTING");
    assert!(matches!(fast_bottom.body, Bottom::FilePanel(_)));
    let Pace::Still { until: Some(wake), .. } = bench.nav.pace(&bench.app, &bench.view) else {
        panic!("expected wake deadline before SLOW_LISTING");
    };
    assert!(wake <= started + SLOW_LISTING);

    // Stale cursor moves wait while an open runs.
    bench.press(Key::Down);
    assert_eq!(bench.nav.music.cursor.cursor(), 0, "stale navigation ignored while opening");

    // Finish before SLOW_LISTING: swaps directly without flashing Reading.
    drop(guard);
    wait_read(&bench);
    let (done_top, _) = bench.screens_at(started + Duration::from_millis(50));
    let Top::Files(list) = done_top.body else { panic!("expected Fast list") };
    assert_eq!(list.rows.rows[0].name, "a");

    // Go back up (cached) and open Slow past SLOW_LISTING.
    bench.press(Key::B);
    bench.press(Key::Down);
    let guard = pause.locked();
    bench.press(Key::A);
    let started = Instant::now();
    bench.screens_at(started);
    let (slow_top, slow_bottom) = bench.screens_at(started + SLOW_LISTING + Duration::from_millis(10));
    let Top::Notice(notice) = slow_top.body else { panic!("expected reading notice past SLOW_LISTING") };
    assert_eq!(notice.title, "Slow");
    assert_eq!(notice.lines[0].text, language::string(Label::FilesReading));
    assert!(matches!(slow_bottom.body, Bottom::Notice(_)));
    assert!(slow_top.hints.iter().any(|hint| *hint.keys == [Key::B]), "Cancel hint shown");

    drop(guard);
    wait_read(&bench);
    assert_eq!(names(&mut bench), ["b"]);
}

#[test]
fn b_cancels_slow_open_and_discards_stale_read_when_opening_another() {
    let mut bench = music("music-cancel-open", &["First/a.wav", "Second/b.wav"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    // Cancel with B even before SLOW_LISTING restores interactive list.
    let guard = pause.locked();
    bench.press(Key::A);
    let early = Instant::now();
    bench.screens_at(early + Duration::from_millis(50));
    bench.press(Key::B);
    assert!(bench.nav.music.opening.is_none());
    drop(guard);
    wait_read(&bench);
    bench.screens();
    assert_eq!(names(&mut bench), ["First", "Second"], "early cancel stays on root");

    // Open First, wait until slow, then cancel with B.
    let guard = pause.locked();
    bench.press(Key::A);
    let started = Instant::now();
    bench.screens_at(started + SLOW_LISTING + Duration::from_millis(10));
    assert!(matches!(bench.screens_at(started + SLOW_LISTING + Duration::from_millis(20)).0.body, Top::Notice(_)));
    bench.press(Key::B);
    let (restored, _) = bench.screens_at(started + SLOW_LISTING + Duration::from_millis(30));
    assert!(matches!(restored.body, Top::Files(_)), "B immediately restores previous list");

    // While First is still paused on the lane, open Second.
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();

    // Releasing lets First finish (discarded) and then starts Second.
    drop(guard);
    wait_read(&bench);
    bench.screens();
    wait_read(&bench);
    assert_eq!(names(&mut bench), ["b"], "stale First result discarded and Second shown");
    assert!(!bench.nav.music.folders.has("/music/First"), "cancelled read was not cached");
}

#[test]
fn stale_refresh_of_shown_folder_never_flashes_reading_notice() {
    let mut bench = music("music-stale-no-flash", &["a.wav"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.app.sd.write_all("/music/b.wav", &wav()).unwrap();

    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    ended(&bench.app.state, Kind::Upload, "/music/b.wav");
    let started = Instant::now();
    bench.screens_at(started);
    let (still_list, _) = bench.screens_at(started + SLOW_LISTING + Duration::from_secs(1));
    assert!(matches!(still_list.body, Top::Files(_)), "background refresh never flashes Reading");

    drop(guard);
    wait_read(&bench);
    assert_eq!(names(&mut bench), ["a", "b"]);
}

#[test]
fn mid_read_done_job_marks_in_flight_stale_and_triggers_fresh_reread() {
    let mut bench = music("music-mid-read-stale", &["Sub/a.wav"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    // Start opening Sub and hold the worker before it reads.
    let guard = pause.locked();
    bench.press(Key::A);
    bench.screens();

    // A Done job lands for Sub while its read runs.
    ended(&bench.app.state, Kind::Upload, "/music/Sub/b.wav");
    bench.screens();
    assert!(bench.nav.music.in_flight.as_ref().is_some_and(|flight| flight.is_stale));

    // First read finishes stale: not cached, and queues a re-read.
    drop(guard);
    wait_read(&bench);
    bench.app.sd.write_all("/music/Sub/b.wav", &wav()).unwrap();
    let guard = pause.locked();
    bench.screens();
    assert!(!bench.nav.music.folders.has("/music/Sub"), "stale read must not be cached");
    assert!(!bench.nav.music.reading.is_free(), "fresh re-read started automatically");

    drop(guard);
    wait_read(&bench);
    assert_eq!(names(&mut bench), ["a", "b"]);
    assert!(bench.nav.music.folders.has("/music/Sub"), "fresh re-read cached");
}

#[test]
fn cancelled_open_restores_stale_flag_when_background_refresh_was_discarded() {
    let mut bench = music("music-discarded-refresh", &["Slow/b.wav", "a.wav"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    // Trigger a background refresh of /music and pause its worker.
    let guard = pause.locked();
    bench.app.sd.write_all("/music/c.wav", &wav()).unwrap();
    ended(&bench.app.state, Kind::Upload, "/music/c.wav");
    bench.screens();

    // While /music refreshes, user opens Slow.
    bench.press(Key::A);
    bench.screens();

    // Let /music finish while Slow waits to start.
    drop(guard);
    wait_read(&bench);
    let guard = pause.locked();
    bench.screens();

    // Cancelling Slow with B must still refresh /music cleanly.
    bench.press(Key::B);
    assert!(bench.nav.music.is_stale, "discarded refresh restored stale flag");
    drop(guard);
    wait_read(&bench);
    bench.screens();
    wait_read(&bench);
    assert_eq!(names(&mut bench), ["Slow", "a", "c"]);
}

#[test]
fn input_before_draw_does_not_act_on_unrendered_finished_read() {
    let mut bench = music("music-unrendered-input", &["Outer/Inner/a.wav"]);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["Inner"]);
    bench.press(Key::A);
    assert_eq!(names(&mut bench), ["a"]);

    // Evict Outer so pressing B reads Outer on a thread.
    ended(&bench.app.state, Kind::NewFolder, "/music/Outer/Extra");
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let pause = bench.fake.lane_pause.clone();

    let guard = pause.locked();
    bench.press(Key::B);
    bench.screens();
    drop(guard);
    wait_read(&bench);

    // Read finished before draw; A waits and B cancels.
    bench.press(Key::A);
    assert_eq!(bench.nav.music.folder, "/music/Outer/Inner");
    bench.press(Key::B);
    assert!(bench.nav.music.opening.is_none());
    assert_eq!(bench.nav.music.folder, "/music/Outer/Inner");
    bench.screens();
    assert_eq!(names(&mut bench), ["a"], "stayed in Inner after cancelling");
}

#[test]
fn root_music_folder_reading_notice_uses_sd_label() {
    let mut bench = on("music-root-notice", Tab::Home);
    bench.app.update_settings(|settings| settings.music_folder = Folder::parse("/").unwrap());
    bench.nav.tick(&bench.app, true);
    bench.tap(Touch::Tab(Tab::Music));
    let (top, _) = bench.screens();
    let Top::Notice(notice) = top.body else { panic!("expected reading notice") };
    assert_eq!(notice.title, language::string(Storage::Sd.label()));
}
