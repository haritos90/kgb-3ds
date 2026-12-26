use std::path::PathBuf;
use std::sync::{Mutex, mpsc};

use super::*;
use crate::config::Settings;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::state::{Finished, Kind};
use crate::storage::container::tests::holding;
use crate::titles::home_icons::tests::{list, nand};
use crate::titles::listing::console::{Console, GAME, OTHER, SYSTEM, UPDATE, build, console};

/// An empty card with the app's folder.
fn fresh(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/reader-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    HostFs::new(&root).unwrap()
}

fn names(listing: &Listing) -> Vec<String> {
    listing.with(|titles| titles.iter().map(|title| title.name.clone()).collect()).unwrap_or_default()
}

fn name_of(listing: &Listing, id: u64) -> Option<String> {
    listing.with(|titles| titles.iter().find(|title| title.id == id).map(|title| title.name.clone())).flatten()
}

/// The scan jobs that ended: done, total, dated and how.
fn scans(state: &State) -> Vec<(u64, u64, u32, JobEnd)> {
    let scan = |finished: Finished| match finished {
        Finished::Job(ended) if ended.job.kind == Kind::TitleScan => {
            Some((ended.done, ended.total, ended.found, ended.end))
        }
        Finished::Job(_) | Finished::Install(_) => None,
    };
    state.finished().into_iter().filter_map(scan).collect()
}

fn log(state: &State) -> Vec<String> {
    let english = lang::Language::DEFAULT;
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(english.locale())).collect())
}

fn run(listing: &Listing, console: &Console, fs: &HostFs) -> Run {
    listing.list(console, Some(fs)).unwrap();
    read_all(listing, console, Some(fs), None)
}

#[test]
fn a_kept_reading_names_the_next_run_without_a_read() {
    let fs = fresh("kept");
    let console = console();
    let first = Listing::new(1);
    let read = run(&first, &console, &fs);
    assert_eq!((read.named.count, read.detailed.count, read.unkept.is_none()), (3, 3, true));
    console.reads.locked().clear();
    let next = Listing::new(1);
    assert_eq!(next.list(console.as_ref(), Some(&fs)).unwrap(), Some(Listed { titles: 3, kept: 3 }));
    assert_eq!(names(&next), names(&first));
    let products = next.with(|titles| titles.iter().map(|title| title.product.clone()).collect::<Vec<_>>());
    assert_eq!(products.unwrap()[0], "CTR-P-6300");
    assert!(read_all(&next, console.as_ref(), Some(&fs), None).stats(Duration::ZERO).is_none());
    assert!(console.reads.locked().is_empty());
}

#[test]
fn readings_of_nands_titles_stay_kept_while_they_will_not_list() {
    let fs = fresh("kept-partly");
    let console = console();
    run(&Listing::new(1), &console, &fs);
    console.failing.locked().push(Media::Nand);
    let partly = Listing::new(1);
    let state = State::new(Settings::default());
    scan(&partly, console.as_ref(), &state, Some(&fs), false);
    assert!(partly.is_known_now() && !partly.is_listed_now());
    console.failing.locked().clear();
    assert_eq!(Listing::new(1).list(console.as_ref(), Some(&fs)).unwrap(), Some(Listed { titles: 3, kept: 3 }));
}

#[test]
fn an_install_during_a_reading_leaves_no_stale_name_kept() {
    let fs = fresh("interrupted");
    let console = console();
    let listing = Arc::new(Listing::new(1));
    let (inner, during) = (console.clone(), listing.clone());
    let install = move || {
        inner.install(build(GAME, Media::Sd, 0));
        during.touch(inner.as_ref(), GAME, Media::Sd);
    };
    *console.during.locked() = Some((GAME, Box::new(install)));
    let read = run(&listing, &console, &fs);
    assert_eq!((read.dropped, console.reads_of(Stage::Named)), (1, vec![GAME, GAME, UPDATE, SYSTEM]));
    assert_eq!(name_of(&listing, GAME), Some(console.name(GAME)));
    let next = Listing::new(1);
    next.list(console.as_ref(), Some(&fs)).unwrap();
    assert_eq!(name_of(&next, GAME), Some(console.name(GAME)));
}

#[test]
fn an_unnamed_game_is_read_again_and_an_update_is_kept_without_a_name() {
    let fs = fresh("unnamed");
    let console = console();
    console.unreadable.locked().extend([GAME, UPDATE]);
    run(&Listing::new(1), &console, &fs);
    let next = Listing::new(1);
    assert_eq!(next.list(console.as_ref(), Some(&fs)).unwrap(), Some(Listed { titles: 3, kept: 2 }));
    assert_eq!(next.next().map(|task| task.build.id), Some(GAME));
}

#[test]
fn a_scan_counts_its_titles_and_logs_each_stage() {
    let fs = fresh("scan");
    let console = console();
    // Debugging, the log screen shows verbose lines.
    let state = State::new(Settings { is_debug: true, ..Settings::default() });
    let first = Listing::new(1);
    scan(&first, console.as_ref(), &state, Some(&fs), true);
    assert_eq!(scans(&state), [(3, 3, 0, JobEnd::Done)]);
    let lines = log(&state);
    assert!(lines[0].starts_with("STAT titles listed=3 kept=0 ms="), "{lines:?}");
    assert!(lines[1].starts_with("STAT titles named=3 named_ms="), "{lines:?}");
    assert!(lines[1].contains(" detailed=3 detailed_ms=") && lines.len() == 2, "{lines:?}");
    let state = State::new(Settings::default());
    scan(&Listing::new(1), console.as_ref(), &state, Some(&fs), false);
    assert_eq!((scans(&state), log(&state)), (vec![(3, 3, 0, JobEnd::Done)], Vec::new()));
}

#[test]
fn every_icon_file_failing_is_logged_once() {
    let console = console();
    console.unreadable.locked().extend([GAME, UPDATE, SYSTEM]);
    let state = State::new(Settings::default());
    scan(&Listing::new(1), console.as_ref(), &state, None, false);
    assert_eq!(log(&state), ["READ title names: not found (entity not found)"]);
}

#[test]
fn a_cancelled_scan_waits_for_the_next_change() {
    let console = console();
    let state = State::new(Settings::default());
    let listing = Arc::new(Listing::new(1));
    let stopping = state.clone();
    let stop = move || stopping.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
    *console.during.locked() = Some((GAME, Box::new(stop)));
    assert!(listing.claim());
    scan(&listing, console.as_ref(), &state, None, false);
    assert_eq!(scans(&state), [(0, 3, 0, JobEnd::Cancelled)]);
    assert_eq!((listing.claim(), listing.reading(), listing.waiting()), (false, 0, 3));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert!(listing.claim());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn the_list_stays_free_while_a_title_is_read() {
    let console = console();
    let listing = Arc::new(Listing::new(1));
    let (asked, answered) = (mpsc::channel(), mpsc::channel::<()>());
    let (ask, wait) = (asked.0, answered.1);
    let hold = move || {
        ask.send(()).unwrap();
        wait.recv().unwrap();
    };
    *console.during.locked() = Some((UPDATE, Box::new(hold)));
    let reader = {
        let (listing, console) = (listing.clone(), console.clone());
        std::thread::spawn(move || run_bare(&listing, &console))
    };
    asked.1.recv().unwrap();
    let shown = listing.with_now(|titles| titles.iter().map(|title| title.stage).collect::<Vec<_>>());
    assert_eq!(shown, Some(vec![Stage::Named, Stage::Listed, Stage::Listed]), "the list was held");
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    answered.0.send(()).unwrap();
    let read = reader.join().unwrap();
    assert_eq!((read.named.count, read.detailed.count, listing.waiting()), (4, 4, 0));
}

#[test]
fn a_changed_title_is_read_without_a_scan_and_a_new_list_with_one() {
    let console = console();
    let state = State::new(Settings::default());
    let listing = Listing::new(1);
    scan(&listing, console.as_ref(), &state, None, false);
    console.install(build(OTHER, Media::Sd, 0));
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    assert!(listing.is_reading(OTHER, Media::Sd) && !listing.is_new_list());
    scan(&listing, console.as_ref(), &state, None, false);
    assert!(!listing.is_reading(OTHER, Media::Sd));
    assert_eq!(scans(&state), [(3, 3, 0, JobEnd::Done)]);
    // A list read again by hand is a scan.
    listing.forget();
    scan(&listing, console.as_ref(), &state, None, false);
    assert_eq!(scans(&state), [(4, 4, 0, JobEnd::Done)]);
}

#[test]
fn a_list_that_fails_is_logged_once_and_read_again() {
    let (console, state, listing) = (console(), State::new(Settings::default()), Listing::new(1));
    let run = || {
        assert!(listing.claim(), "a reading is due");
        scan(&listing, console.as_ref(), &state, None, false);
    };
    let told = || log(&state).into_iter().filter(|line| line.starts_with("OPEN title list: ")).count();
    let known = || listing.with_known_now(|titles, _| titles.iter().filter(|title| !title.is_reading()).count());
    console.failing.locked().push(Media::Nand);
    run();
    run();
    assert_eq!((told(), listing.with(<[Title]>::len)), (1, None), "the SD card's alone are not all");
    assert_eq!((known(), listing.reading()), (Some(2), 0), "but they are read");
    let jobs = scans(&state);
    assert!(matches!(jobs[..], [(2, 2, _, JobEnd::Failed(_))]), "one job, which failed: {jobs:?}");
    console.failing.locked().clear();
    run();
    assert_eq!((told(), listing.with(<[Title]>::len), known()), (1, Some(3), Some(3)));
    // One title is installed, and cannot be read back.
    console.install(build(OTHER, Media::Sd, 0));
    console.unread.locked().push(OTHER);
    listing.touch(console.as_ref(), OTHER, Media::Sd);
    run();
    assert_eq!((told(), listing.with(<[Title]>::len)), (2, Some(4)));
}

fn run_bare(listing: &Listing, console: &Console) -> Run {
    listing.list(console, None).unwrap();
    read_all(listing, console, None, None)
}

#[test]
fn a_reader_that_panics_gives_its_place_back() {
    let console = console();
    let state = State::new(Settings::default());
    let listing = Listing::new(1);
    *console.during.locked() = Some((UPDATE, Box::new(|| std::panic::panic_any("a broken icon file"))));
    assert!(listing.claim());
    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        scan(&listing, console.as_ref(), &state, None, false);
    }));
    assert!(run.is_err() && listing.claim());
}

/// A DS-type app a user installed.
const APP: u64 = 0x0004_8004_4852_4541;

#[test]
fn a_ds_type_app_tells_whether_home_menu_shows_it_or_that_nothing_is_known() {
    let (console, state) = (console(), State::new(Settings { is_debug: true, ..Settings::default() }));
    let on_home = |listing: &Listing, id: u64| {
        listing.with(|titles| titles.iter().find(|title| title.id == id).and_then(|title| title.on_home)).flatten()
    };
    let nand = |name: &str, icons: &[(u64, u16)]| -> Option<Arc<dyn Fs>> {
        Some(Arc::new(nand(name, &[("0a/sysdata/00020098", holding("Launcher.dat", &list(icons)))])))
    };
    scan(&Listing::new(1), console.as_ref(), &state, None, true);
    assert_eq!(*console.ctr_nand_opened.locked(), 0, "nothing to look for");
    console.install(build(APP, Media::Nand, 0));
    let mut told = Vec::new();
    for ctr_nand in [None, nand("scan-before", &[(SYSTEM, 0)]), nand("scan-after", &[(SYSTEM, 0), (APP, 1)])] {
        *console.ctr_nand.locked() = ctr_nand;
        let listing = Listing::new(1);
        scan(&listing, console.as_ref(), &state, None, true);
        assert_eq!(on_home(&listing, SYSTEM), None, "only DS-type apps are told");
        told.push(on_home(&listing, APP));
    }
    assert_eq!((told, *console.ctr_nand_opened.locked()), (vec![None, Some(false), Some(true)], 3));
    let lines = log(&state).into_iter().filter(|line| line.contains("home_icons=")).count();
    assert_eq!(lines, 3, "one line a scan");
}

#[test]
fn nothing_of_system_memory_is_opened_for_home_menu_with_debug_off() {
    let (console, state, listing) = (console(), State::new(Settings::default()), Listing::new(1));
    console.install(build(APP, Media::Nand, 0));
    scan(&listing, console.as_ref(), &state, None, false);
    assert_eq!((listing.reading(), *console.ctr_nand_opened.locked()), (0, 0));
    listing.forget();
    scan(&listing, console.as_ref(), &state, None, true);
    assert_eq!(*console.ctr_nand_opened.locked(), 1, "with debug on it is");
}

#[test]
fn reading_has_not_ended_while_home_menus_list_is_read() {
    let (console, state) = (console(), State::new(Settings { is_debug: true, ..Settings::default() }));
    console.install(build(APP, Media::Nand, 0));
    let (listing, told) = (Arc::new(Listing::new(1)), Arc::new(Mutex::new(None)));
    let (inner, seen) = (listing.clone(), told.clone());
    *console.during_nand.locked() = Some(Box::new(move || *seen.locked() = Some((inner.reading(), inner.waiting()))));
    assert!(listing.claim());
    scan(&listing, console.as_ref(), &state, None, true);
    assert_eq!((*told.locked(), listing.reading()), (Some((1, 0)), 0));
}

#[test]
fn home_menus_list_is_read_in_the_readers_place_and_not_after_a_cancel() {
    let (console, state) = (console(), State::new(Settings { is_debug: true, ..Settings::default() }));
    console.install(build(APP, Media::Nand, 0));
    let listing = Arc::new(Listing::new(1));
    let (inner, claimed) = (listing.clone(), Arc::new(Mutex::new(None)));
    let told = claimed.clone();
    *console.during_nand.locked() = Some(Box::new(move || {
        // Work that comes now is this reader's.
        inner.recheck();
        inner.table_changed();
        *told.locked() = Some(inner.claim());
    }));
    assert!(listing.claim());
    scan(&listing, console.as_ref(), &state, None, true);
    assert_eq!((*claimed.locked(), listing.claim()), (Some(false), false), "no second reader starts");
    let opened = *console.ctr_nand_opened.locked();
    listing.forget();
    let jobs = state.clone();
    *console.during.locked() = Some((APP, Box::new(move || jobs.transfers().iter().for_each(|job| job.cancel()))));
    scan(&listing, console.as_ref(), &state, None, true);
    assert_eq!(*console.ctr_nand_opened.locked(), opened, "the scan was cancelled");
}
