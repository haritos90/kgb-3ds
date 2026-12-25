mod at_cursor;
mod from_card;
mod renamed;

use std::sync::atomic::Ordering;

use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Bottom, Key, Tab, Top, Touch};

use crate::nav::files::Page;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{files, listed, on, prompt, select};
use crate::tests::{Bench, wait_some, wait_until};
use crate::whole::FsExt;

/// Whether a `kind` job's end lists the folder again.
fn is_relisted_after(name: &str, kind: Kind) -> bool {
    let mut bench = files(name, &["a.txt"]);
    assert!(!bench.nav.files.is_stale, "the folder starts listed");
    bench.app.state.begin(Job::new(kind, Subject::Items(1)), 0, Reach::Anywhere).end(JobEnd::Done);
    bench.nav.follow_browse_changes(&bench.app);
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
    let pause = bench.fake.lane_pause.hold();
    bench.tap(Touch::Tab(Tab::Files));
    let (top, _) = bench.screens();
    assert!(matches!(top.body, Top::Notice(_)));
    assert!(bench.nav.files.is_moving());
    drop(pause);
    bench.fake.workers.settle();
    assert_eq!(listed(&mut bench), ["3ds", "a.txt"]);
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
    let pause = bench.fake.lane_pause.hold();
    bench.press(Key::A);
    assert_eq!(listed(&mut bench), ["3ds", "sub", "a.txt"]);
    drop(pause);
    wait_until(|| listed(&mut bench) == ["b.txt"], "subfolder never arrived");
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
    let small = |bench: &mut Bench| {
        let Top::Files(list) = bench.screens().0.body else { return None };
        (list.crumbs.last().map(String::as_str) == Some("small")).then_some(list)
    };
    let list = wait_some(|| small(&mut bench), "small folder blocked behind upload");
    assert_eq!(list.rows.rows.len(), 5, "all 5 items displayed immediately");
    assert_eq!(list.rows.rows[0].meta, crate::language::PENDING, "unmeasured folder shows ellipsis");
    assert!(list.is_busy, "busy dot active while details await upload");

    // End upload: background details settle and busy dot clears.
    writing.end(JobEnd::Done);
    let list = wait_some(|| small(&mut bench).filter(|list| !list.is_busy), "details never settled");
    assert_eq!(list.rows.rows[0].meta, "1 item");
    assert_ne!(list.rows.rows[0].date, crate::language::PENDING);
    assert_eq!(bench.app.dirs.direct_items("/small/sub_a"), Some(1));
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
    job.end(JobEnd::Done);
    bench.screens();
    assert!(bench.nav.files.recent.has("/alpha"), "single-file mutation keeps unrelated folders");
}

#[test]
fn files_details_cancel_instantly_on_navigation_and_prioritize_cursor() {
    let mut bench = files("listing-details-cancel", &[]);
    bench.app.sd.mkdirs("/other").unwrap();
    // Folders: their items are counted apart from the listing.
    for i in 0..12 {
        bench.app.sd.mkdirs(&format!("/many/f{i:02}")).unwrap();
    }
    bench.app.sd.write_all("/other/o.txt", b"o").unwrap();
    bench.nav.files.layout.has_sizes = true;

    // Details wait while a file is written.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let job = Job::new(Kind::Upload, Subject::Path("/cias/big.cia".into()));
    let writing = bench.app.state.begin(job, 1, Reach::Anywhere);
    bench.nav.files.open_folder("/many".into());
    wait_until(
        || {
            bench.screens();
            bench.nav.files.dir == "/many"
        },
        "many never listed",
    );

    // The first batch starts, and stays in flight.
    let guard = bench.fake.lane_pause.hold();
    for _ in 0..8 {
        bench.press(Key::Down);
    }
    writing.end(JobEnd::Done);
    bench.screens();
    let token = bench.nav.files.details_cancel.clone().expect("a batch in flight");
    assert!(!token.load(Ordering::Relaxed));
    bench.nav.files.open_folder("/other".into());
    assert!(token.load(Ordering::Relaxed), "open_folder cancelled in-flight details batch");
    drop(guard);
    wait_until(|| listed(&mut bench) == ["o.txt"], "other never arrived");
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
