//! START while a playlist edit is not saved yet.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use server::card::dirs;
use server::lock::LockExt;
use server::music::playlists::Playlists;
use server::platform::Power;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use server::storage::PLAYLISTS_FILE;
use server::toast::Toast;
use ui::model::{Key, Tab, Touch};

use super::super::playlists::Io;
use super::music;
use crate::buttons::Buttons;
use crate::nav::confirm::Ask;
use crate::nav::files::edit::tests::editing;
use crate::nav::tests::pass_guard;
use crate::nav::{Flow, Keys};
use crate::period::CLOSE_WAIT;
use crate::remote::Source;
use crate::tests::{Bench, SlowFs};
use crate::whole::FsExt;

const SONG: &str = "/music/a.wav";

/// Lists already read; every save from here runs apart.
fn read(name: &str) -> Bench {
    let mut bench = music(name, &["a.wav"]);
    bench.screens_at_rest();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench
}

/// Whether START closes the app in the same pass.
fn start(bench: &mut Bench) -> bool {
    matches!(bench.press(Key::Start), Flow::Exit)
}

fn is_leaving(bench: &mut Bench) -> bool {
    bench.nav.is_leaving(&bench.app)
}

fn is_starred_on_card(bench: &Bench) -> bool {
    let saved = Playlists::default();
    saved.load(bench.app.sd.as_ref(), &bench.app.state);
    saved.is_favorite(SONG)
}

#[test]
fn playlists_a_first_save_that_fails_at_closing_is_told_and_start_closes_then() {
    // A tick may tell it before the pass does.
    for is_ticked in [false, true] {
        let mut bench = read(&format!("music-closing-refused-{is_ticked}"));
        let card = SlowFs::new(bench.app.sd.clone());
        bench.app.sd = card.clone();
        card.refused.locked().push("create");
        let held = bench.fake.lane_pause.hold();
        bench.nav.music.toggle_favorite_now(&bench.app, SONG);
        assert!(!start(&mut bench), "the save has not answered");
        // The passes go on, and an impatient START changes nothing.
        assert!(!is_leaving(&mut bench) && !start(&mut bench) && !is_leaving(&mut bench));
        assert_eq!(bench.toast(), None);
        drop(held);
        bench.fake.workers.settle();
        if is_ticked {
            bench.nav.tick(&bench.app, true);
        }
        assert!(!is_leaving(&mut bench));
        assert_eq!(bench.toast().as_deref(), Some("Playlists not saved: not enough space"));
        assert!(!is_leaving(&mut bench));
        assert!(start(&mut bench), "the second START closes");
        bench.fake.workers.settle();
        bench.app.music.quit();
    }
}

#[test]
fn playlists_a_save_that_works_closes_the_app_at_once() {
    let mut bench = read("music-closing-saved");
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    drop(held);
    bench.fake.workers.settle();
    assert!(is_leaving(&mut bench) && is_starred_on_card(&bench));
    assert_eq!(bench.toast(), None);
    // Without an edit nothing holds START.
    assert!(!is_leaving(&mut bench) && start(&mut bench));
    bench.app.music.quit();
}

#[test]
fn playlists_a_card_that_hangs_holds_closing_only_so_long() {
    let mut bench = read("music-closing-hangs");
    let _held = bench.fake.lane_pause.hold();
    let begun = bench.app.state.now();
    let at = |bench: &Bench, after| bench.app.state.hold_clock(Some(begun + after));
    at(&bench, Duration::ZERO);
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    at(&bench, CLOSE_WAIT.checked_sub(Duration::from_millis(1)).unwrap());
    // Pressed again, START does not wait anew.
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    at(&bench, CLOSE_WAIT);
    assert!(is_leaving(&mut bench));
    bench.app.music.quit();
}

#[test]
fn playlists_an_early_edit_refused_at_closing_is_told_first() {
    let mut bench = read("music-closing-early");
    let songs = (0..2000).map(|at| format!("t\t/music/{at}.mp3\n")).collect::<Vec<_>>().concat();
    bench.app.sd.mkdirs(dirs::APP).unwrap();
    // Without its sum the file is read as damaged.
    let full = format!("playlists\t1\np\tfavorites\ts\t\n{songs}");
    bench.app.sd.write_all(PLAYLISTS_FILE, full.as_bytes()).unwrap();
    (bench.nav.music.playlists, bench.nav.music.playlist_io) = (Arc::default(), Io::default());
    assert!(bench.nav.music.playlists.toggle_favorite(SONG).unwrap());
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench));
    assert_eq!(bench.toast().as_deref(), Some("Not changed: the playlist is full"));
    assert!(start(&mut bench));
    bench.app.music.quit();
}

#[test]
fn playlists_work_begun_while_start_waits_is_not_cut_off() {
    let mut bench = read("music-closing-work");
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start(&mut bench));
    // A name being typed: START no longer counts.
    let typing = bench.nav.music.ask_new_playlist(None, false);
    bench.nav.act_on(&mut bench.app, typing, Source::Console);
    assert!(bench.nav.holds_text() && !is_leaving(&mut bench));
    bench.press(Key::B);
    assert!(!bench.nav.holds_text());
    bench.nav.music.toggle_favorite_now(&bench.app, "/music/b.wav");
    assert!(!start(&mut bench));
    let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
    drop(held);
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench));
    assert!(matches!(bench.nav.ask, Some(Ask::Hold { .. })), "asked, as START does while work runs");
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn playlists_an_open_early_list_keeps_the_refusal_toast_at_closing() {
    // The load may finish before START or while START waits.
    for is_loaded_first in [false, true] {
        let mut bench = read(&format!("music-closing-open-early-{is_loaded_first}"));
        let lists = (1..64).map(|at| format!("p\tu-{at}\tu\tList {at}\n")).collect::<Vec<_>>().concat();
        bench.app.sd.mkdirs(dirs::APP).unwrap();
        let full = format!("playlists\t1\np\tfavorites\ts\t\n{lists}");
        bench.app.sd.write_all(PLAYLISTS_FILE, full.as_bytes()).unwrap();
        (bench.nav.music.playlists, bench.nav.music.playlist_io) = (Arc::default(), Io::default());
        let held = bench.fake.lane_pause.hold();
        bench.tap(Touch::Filter(3));
        bench.nav.music.finish_new_playlist(&bench.app, "Road", Some(SONG), false);
        bench.screens();
        // Open the early list so the load must close it.
        bench.press(Key::A);
        bench.screens();
        if is_loaded_first {
            drop(held);
            bench.fake.workers.settle();
            assert!(!start(&mut bench));
        } else {
            assert!(!start(&mut bench) && !is_leaving(&mut bench));
            drop(held);
            bench.fake.workers.settle();
            assert!(!is_leaving(&mut bench));
        }
        // Drawing the frame keeps the refusal toast.
        bench.screens();
        assert_eq!(bench.toast().as_deref(), Some("Not created: no room for another playlist"));
        assert!(start(&mut bench));
        bench.app.music.quit();
    }
}

#[test]
fn playlists_a_watching_page_cannot_exit_via_start() {
    let page_start = |bench: &mut Bench| {
        let bit = Buttons::from(Key::Start);
        bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page))
    };
    let refused =
        |bench: &Bench| bench.app.refusals.take_toast().is_some_and(|raised| raised.toast == Toast::ConsoleOnly);
    for is_editor in [false, true] {
        let mut bench = if is_editor {
            let mut bench = editing("music-closing-page-editor");
            bench.screens_at_rest();
            bench.fake.lanes_apart.store(true, Ordering::Relaxed);
            bench
        } else {
            read("music-closing-page-home")
        };
        let held = bench.fake.lane_pause.hold();
        bench.nav.music.toggle_favorite_now(&bench.app, SONG);
        assert!(matches!(page_start(&mut bench), Flow::Stay), "editor={is_editor}");
        assert!(refused(&bench), "page START refused with ConsoleOnly, editor={is_editor}");
        drop(held);
        bench.fake.workers.settle();
        assert!(!is_leaving(&mut bench), "page START never leaves after save, editor={is_editor}");
        bench.app.music.quit();
    }
    let mut bench = read("music-closing-page-work");
    let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
    assert!(matches!(page_start(&mut bench), Flow::Stay));
    assert!(refused(&bench), "page START refused while work runs");
    assert!(bench.nav.ask.is_none(), "page START opens no Hold prompt");
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn playlists_non_start_input_or_wake_cancels_the_start_wait() {
    for (name, act) in [
        ("b", Box::new(|bench: &mut Bench| drop(bench.press(Key::B))) as Box<dyn Fn(&mut Bench)>),
        ("tab", Box::new(|bench: &mut Bench| drop(bench.tap(Touch::Tab(Tab::Home))))),
        ("woke", Box::new(|bench: &mut Bench| bench.nav.woke(&bench.app, bench.app.state.now()))),
    ] {
        let mut bench = read(&format!("music-closing-cancel-{name}"));
        let held = bench.fake.lane_pause.hold();
        bench.nav.music.toggle_favorite_now(&bench.app, SONG);
        assert!(!start(&mut bench) && !is_leaving(&mut bench));
        act(&mut bench);
        drop(held);
        bench.fake.workers.settle();
        assert!(!is_leaving(&mut bench), "{name} should cancel the pending START");
        bench.app.music.quit();
    }
}

#[test]
fn playlists_a_pending_power_or_closing_is_not_dropped_by_start_wait() {
    let mut bench = read("music-closing-power-prompt");
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    bench.nav.open(Ask::Power(Power::Off));
    pass_guard(&mut bench);
    bench.press(Key::Y);
    assert_eq!(bench.fake.host.power.locked().as_slice(), [Power::Off]);
    drop(held);
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench), "confirmed Power::Off must not become a plain exit");
    bench.app.music.quit();

    // Power or closing from outside skips START too.
    for is_closing in [false, true] {
        let mut bench = read(&format!("music-closing-outside-{is_closing}"));
        let held = bench.fake.lane_pause.hold();
        bench.nav.music.toggle_favorite_now(&bench.app, SONG);
        assert!(!start(&mut bench) && !is_leaving(&mut bench));
        if is_closing {
            bench.app.state.begin_closing();
        } else {
            bench.app.plat.power(Power::Reboot).unwrap();
        }
        drop(held);
        bench.fake.workers.settle();
        assert!(!is_leaving(&mut bench), "is_closing={is_closing}");
        bench.app.music.quit();
    }
}

#[test]
fn playlists_an_open_prompt_is_not_overwritten_by_hold_after_start_wait() {
    for is_opened in [true, false] {
        let mut bench = read(&format!("music-closing-open-ask-{is_opened}"));
        let held = bench.fake.lane_pause.hold();
        bench.nav.music.toggle_favorite_now(&bench.app, SONG);
        assert!(!start(&mut bench) && !is_leaving(&mut bench));
        if is_opened {
            bench.nav.open(Ask::SignOutAll);
        } else {
            bench.nav.ask = Some(Ask::SignOutAll);
        }
        let upload = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
        let writing = bench.app.state.begin(upload, 1, Reach::Anywhere);
        drop(held);
        bench.fake.workers.settle();
        assert!(!is_leaving(&mut bench));
        assert!(matches!(bench.nav.ask, Some(Ask::SignOutAll)), "open prompt must stay, opened={is_opened}");
        writing.end(JobEnd::Done);
        bench.app.music.quit();
    }
}

#[test]
fn playlists_a_valid_full_file_stays_clean_after_an_early_refusal() {
    let mut bench = read("music-closing-valid-full");
    let saved = Playlists::default();
    saved.load(bench.app.sd.as_ref(), &bench.app.state);
    for at in 1..64 {
        saved.create(&format!("List {at}"), &[]).unwrap();
    }
    saved.flush(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    (bench.nav.music.playlists, bench.nav.music.playlist_io) = (Arc::default(), Io::default());
    let card = SlowFs::new(bench.app.sd.clone());
    bench.app.sd = card.clone();
    card.refused.locked().push("create");
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.finish_new_playlist(&bench.app, "Road", None, false);
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    drop(held);
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench));
    assert_eq!(bench.toast().as_deref(), Some("Not created: no room for another playlist"));
    assert!(!bench.nav.music.playlists.is_dirty());
    assert!(start(&mut bench), "second START closes with no spurious save");
    assert_eq!(bench.toast(), None);
    bench.app.music.quit();
}

#[test]
fn playlists_outgrown_behind_an_early_refusal_tells_too_large_without_stalling() {
    let mut bench = read("music-closing-outgrown-held");
    let saved = Playlists::with_max_bytes(96);
    saved.load(bench.app.sd.as_ref(), &bench.app.state);
    saved.toggle_favorite("/m/a.mp3").unwrap();
    saved.create("Road", &[]).unwrap();
    saved.flush(bench.app.sd.as_ref(), &bench.app.state).unwrap();
    (bench.nav.music.playlists, bench.nav.music.playlist_io) = (Arc::new(Playlists::with_max_bytes(96)), Io::default());
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.playlists.create("Road", &[]).unwrap();
    bench.nav.music.playlists.remap_prefix("/m", "/music with a much longer path than the limit");
    bench.app.state.hold_clock(Some(bench.app.state.now()));
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    drop(held);
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench));
    assert_eq!(bench.toast().as_deref(), Some("Not created: exists already"));
    // Second START triggers the retry and tells TooLarge at once.
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench));
    assert_eq!(bench.toast().as_deref(), Some("Playlists not saved: file too large"));
    assert!(start(&mut bench), "third START closes once both words are told");
    bench.app.music.quit();
}

#[test]
fn playlists_empty_steering_frames_keep_the_start_wait_in_clean_editor() {
    let mut bench = editing("music-closing-clean-editor");
    bench.screens_at_rest();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(bench.nav.steers(&bench.app));
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    // Empty frame with resting stick noise keeps START armed.
    let none = Buttons::empty();
    assert!(matches!(bench.keys(&Keys::new(none, none, none, (none, 2), None)), Flow::Still));
    drop(held);
    bench.fake.workers.settle();
    assert!(is_leaving(&mut bench), "empty steering frame must not cancel START");
    bench.app.music.quit();
}

#[test]
fn playlists_resting_circle_pad_keeps_close_wait_while_a_push_cancels() {
    let mut bench = read("music-closing-stick");
    let _held = bench.fake.lane_pause.hold();
    let begun = bench.app.state.now();
    let at = |bench: &Bench, after| bench.app.state.hold_clock(Some(begun + after));
    let start_with = |bench: &mut Bench, stick| {
        let bit = Buttons::from(Key::Start);
        matches!(bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), stick), None)), Flow::Exit)
    };
    at(&bench, Duration::ZERO);
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start_with(&mut bench, 2) && !is_leaving(&mut bench));
    at(&bench, CLOSE_WAIT.checked_sub(Duration::from_millis(1)).unwrap());
    // Resting drift on a second START must not reset CLOSE_WAIT.
    assert!(!start_with(&mut bench, -20) && !is_leaving(&mut bench));
    at(&bench, CLOSE_WAIT);
    assert!(is_leaving(&mut bench), "resting drift reset the closing deadline");
    bench.app.music.quit();

    // Pushing past the deadzone cancels the pending START.
    let mut bench = read("music-closing-stick-push");
    let held = bench.fake.lane_pause.hold();
    bench.nav.music.toggle_favorite_now(&bench.app, SONG);
    assert!(!start(&mut bench) && !is_leaving(&mut bench));
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (none, 25), None));
    drop(held);
    bench.fake.workers.settle();
    assert!(!is_leaving(&mut bench), "active stick push should cancel START");
    bench.app.music.quit();
}
