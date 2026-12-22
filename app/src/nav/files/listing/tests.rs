use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::state::{Job, Kind, Reach, Subject};
use ui::model::{Bottom, Key, Tab, Top, Touch};

use crate::nav::files::Page;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{files, listed, on, prompt, select};
use crate::tests::Bench;
use crate::whole::FsExt;

/// Whether a `kind` job's end lists the folder again.
fn is_relisted_after(name: &str, kind: Kind) -> bool {
    let mut bench = files(name, &["a.txt"]);
    assert!(!bench.nav.files.is_stale, "the folder starts listed");
    let job = bench.app.state.begin(Job::new(kind, Subject::Items(1)), 0, Reach::Anywhere);
    bench.nav.files.follow_ended(std::slice::from_ref(&job.transfer), false);
    bench.nav.files.is_stale
}

#[test]
fn details_measuring_a_folder_does_not_list_it_again() {
    assert!(!is_relisted_after("listing-measure", Kind::Measure));
    assert!(is_relisted_after("listing-delete", Kind::Delete), "work that writes lists again");
}

#[test]
fn first_folder_open_does_not_sleep_while_lane_runs() {
    let mut bench = on("listing-async-first", Tab::Home);
    bench.app.sd.write_all("/a.txt", b"data").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.clone();
    let pause = held.locked();
    bench.tap(Touch::Tab(Tab::Files));
    let began = Instant::now();
    let (top, _) = bench.screens();
    assert!(began.elapsed() < Duration::from_millis(50), "first frame waited {:?}", began.elapsed());
    assert!(matches!(top.body, Top::Notice(_)));
    assert!(bench.nav.files.is_moving());
    drop(pause);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (top, _) = bench.screens();
        if let Top::Files(list) = top.body {
            let names: Vec<_> = list.rows.rows.iter().map(|row| row.name.as_str()).collect();
            assert_eq!(names, ["3ds", "a.txt"]);
            break;
        }
        assert!(Instant::now() < deadline, "listing never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn folder_change_keeps_previous_listing_while_lane_runs() {
    let mut bench = files("listing-async-sub", &["a.txt"]);
    bench.app.sd.mkdirs("/sub").unwrap();
    bench.app.sd.write_all("/sub/b.txt", b"data").unwrap();
    bench.nav.files.reload();
    bench.screens();
    bench.screens();
    select(&mut bench, "sub");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.clone();
    let pause = held.locked();
    bench.press(Key::A);
    let began = Instant::now();
    let shown = listed(&mut bench);
    assert!(began.elapsed() < Duration::from_millis(50), "folder change waited {:?}", began.elapsed());
    assert_eq!(shown, ["3ds", "sub", "a.txt"]);
    drop(pause);
    let deadline = Instant::now() + Duration::from_secs(5);
    while listed(&mut bench) != ["b.txt"] {
        assert!(Instant::now() < deadline, "subfolder never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn small_folder_shows_immediately_during_upload_and_enriches_visible_first() {
    let mut bench = files("listing-small-progressive", &[]);
    bench.app.sd.mkdirs("/small/sub_a").unwrap();
    bench.app.sd.write_all("/small/sub_a/inside.txt", b"1").unwrap();
    for i in 0..4 {
        bench.app.sd.write_all(&format!("/small/f{i}.txt"), b"data").unwrap();
    }
    bench.app.update_settings(|settings| settings.files.has_dates = true);
    bench.nav.files.layout.has_dates = true;
    bench.nav.files.layout.has_sizes = true;

    // Active upload holds detail enrichment, yet small folder lists immediately.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let writing =
        bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/cias/big.cia".into())), 1, Reach::Anywhere);
    bench.nav.files.open_folder("/small".into());
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let (top, _) = bench.screens();
        if let Top::Files(list) = top.body
            && list.crumbs.last().map(String::as_str) == Some("small")
        {
            assert_eq!(list.rows.rows.len(), 5, "all 5 items displayed immediately");
            assert_eq!(list.rows.rows[0].meta, crate::language::PENDING, "unmeasured folder shows ellipsis");
            assert!(list.is_busy, "busy dot active while details await upload");
            break;
        }
        assert!(Instant::now() < deadline, "small folder blocked behind upload");
        std::thread::sleep(Duration::from_millis(5));
    }

    // End upload: background details settle and busy dot clears.
    writing.end(server::state::JobEnd::Done);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let (top, _) = bench.screens();
        if let Top::Files(list) = top.body
            && !list.is_busy
        {
            assert_eq!(list.rows.rows[0].meta, "1 item");
            assert_ne!(list.rows.rows[0].date, crate::language::PENDING);
            assert_eq!(bench.app.dirs.direct_items("/small/sub_a"), Some(1));
            break;
        }
        assert!(Instant::now() < deadline, "details never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn tab_reentry_and_single_file_upload_retain_recent_details_cache() {
    let mut bench = files("listing-recent-retention", &[]);
    bench.app.sd.mkdirs("/alpha/sub").unwrap();
    bench.app.sd.mkdirs("/beta/sub").unwrap();
    bench.app.sd.write_all("/alpha/sub/a.txt", b"a").unwrap();
    bench.app.sd.write_all("/beta/sub/b.txt", b"b").unwrap();

    // Visit /alpha then /beta so /alpha stays in Recent cache.
    bench.nav.files.open_folder("/alpha".into());
    bench.screens();
    bench.screens();
    bench.nav.files.open_folder("/beta".into());
    bench.screens();
    bench.screens();
    assert!(bench.nav.files.recent.has("/alpha"));

    // Tab re-entry keeps the Recent details cache intact.
    bench.tap(Touch::Tab(Tab::Home));
    bench.screens();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    assert!(bench.nav.files.recent.has("/alpha"), "tab re-entry keeps cached details");

    // Single-file Upload inside /beta keeps unrelated /alpha cached.
    let job = bench.app.state.begin(Job::new(Kind::Upload, Subject::Path("/beta/new.txt".into())), 0, Reach::Anywhere);
    job.end(server::state::JobEnd::Done);
    bench.screens();
    assert!(bench.nav.files.recent.has("/alpha"), "single-file mutation keeps unrelated folders");
}

#[test]
fn files_details_cancel_instantly_on_navigation_and_prioritize_cursor() {
    let mut bench = files("listing-details-cancel", &[]);
    bench.app.sd.mkdirs("/many").unwrap();
    bench.app.sd.mkdirs("/other").unwrap();
    for i in 0..12 {
        bench.app.sd.write_all(&format!("/many/f{i:02}.txt"), b"x").unwrap();
    }
    bench.app.sd.write_all("/other/o.txt", b"o").unwrap();
    bench.nav.files.layout.has_dates = true;

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.nav.files.open_folder("/many".into());
    let deadline = Instant::now() + Duration::from_secs(2);
    while bench.nav.files.dir != "/many" {
        bench.screens();
        assert!(Instant::now() < deadline, "many never listed");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Pause worker so next detail batch stays in flight.
    let pause = bench.fake.lane_pause.clone();
    let guard = pause.locked();
    for _ in 0..8 {
        bench.press(Key::Down);
    }
    bench.screens();
    let cancel = bench.nav.files.details_cancel.clone();
    bench.nav.files.open_folder("/other".into());
    if let Some(token) = cancel {
        assert!(token.load(Ordering::Relaxed), "open_folder cancelled in-flight details batch");
    }
    drop(guard);
    let deadline = Instant::now() + Duration::from_secs(2);
    while listed(&mut bench) != ["o.txt"] {
        assert!(Instant::now() < deadline, "other never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Three files listed again, Options open on `b.txt`, `gone` deleted.
fn on_options(name: &str, gone: &str) -> Bench {
    let mut bench = files(name, &["a.txt", "b.txt", "c.txt"]);
    select(&mut bench, "b.txt");
    bench.press(Key::X);
    list_without(&mut bench, gone);
    bench
}

/// Deletes `/{gone}`; the next frame shows the folder without it.
fn list_without(bench: &mut Bench, gone: &str) {
    bench.app.sd.remove_file(&format!("/{gone}")).unwrap();
    bench.nav.files.reload();
    bench.screens();
}

#[test]
fn options_close_with_their_item_and_the_key_that_meets_it_does_nothing() {
    let mut bench = on_options("listing-options-gone", "b.txt");
    bench.tap(Touch::Row(position(Action::Delete)));
    assert!(bench.nav.ask.is_none(), "nothing is asked about its neighbour");
    assert!(bench.nav.files.page == Page::List);
    let mut bench = on_options("listing-options-key", "b.txt");
    bench.press(Key::A);
    assert!(bench.nav.files.page == Page::List && bench.nav.files.manager.clipboard.is_none());
}

#[test]
fn options_stay_on_their_item_while_others_come_and_go() {
    let mut bench = on_options("listing-options-kept", "a.txt");
    // A new file draws the cursor, but not under Options.
    bench.app.sd.write_all("/z.txt", b"data").unwrap();
    bench.nav.files.select = Some("z.txt".into());
    bench.nav.files.reload();
    bench.screens();
    bench.screens();
    bench.tap(Touch::Row(position(Action::Delete)));
    assert_eq!(prompt(&mut bench).name, "b.txt");
}

#[test]
fn options_on_marked_items_close_once_one_of_them_is_gone() {
    let mut bench = files("listing-options-marked", &["a.txt", "b.txt", "c.txt"]);
    for name in ["a.txt", "b.txt"] {
        select(&mut bench, name);
        bench.press(Key::Select);
    }
    bench.press(Key::X);
    list_without(&mut bench, "a.txt");
    bench.tap(Touch::Row(position(Action::Delete)));
    assert!(bench.nav.ask.is_none() && bench.nav.files.page == Page::List);
}

#[test]
fn properties_close_with_their_item() {
    let mut bench = on_options("listing-properties-gone", "c.txt");
    bench.tap(Touch::Row(position(Action::Properties)));
    assert!(matches!(bench.nav.files.page, Page::Properties { .. }));
    list_without(&mut bench, "b.txt");
    bench.screens();
    assert!(bench.nav.files.page == Page::List);
}

#[test]
fn an_open_text_keeps_its_name_and_size_once_its_file_is_gone() {
    let mut bench = files("listing-text-gone", &["a.txt", "b.txt"]);
    bench.app.sd.write_all("/c.txt", &[b'c'; 2000]).unwrap();
    bench.nav.files.reload();
    bench.screens();
    select(&mut bench, "b.txt");
    bench.press(Key::A);
    let shown = |bench: &mut Bench| match bench.screens().1.body {
        Bottom::Pager(pager) => (pager.name, pager.detail),
        _ => panic!("not the text page"),
    };
    let before = shown(&mut bench);
    assert_eq!(before.0, "b.txt");
    list_without(&mut bench, "b.txt");
    assert_eq!(shown(&mut bench), before);
}
