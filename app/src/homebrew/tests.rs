use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ed25519_compact::{KeyPair, Seed};
use server::config::{AppUpdates, Check, Settings};
use server::failure::Failure;
use server::homebrew::fetch::{DATA_BASE, HASH_NAME, TABLE_NAME, Trust};
use server::homebrew::latest::LATEST_URL;
use server::homebrew::update::{PACKAGE_FILE, PACKAGE_NAME, job};
use server::net::anchors::floor::{FLOOR, built};
use server::period::UPDATE_CHECK_SETTLE;
use server::signature::signature_path;
use server::state::{Finished, JobEnd, Kind, Reach, Subject};
use server::storage::{GAMES_HASH_FILE, GAMES_HASH_SIGNATURE_FILE, HASH_FILE, HASH_SIGNATURE_FILE, RELEASES_FILE};
use ui::model::{Bottom, JobLine, Key as Button, Tab, Touch};

use super::{CheckState, Homebrew};
use crate::app::App;
use crate::nav::tests::{answer, pass_guard};
use crate::tests::{
    Bench, Fake, NEWER, OWN, Served, SpyFs, answered, card, games_signer, launched, package, package_url, row,
    signature_url, site, stand_in, table_signer, table_site, trusted, wait_until,
};
use crate::whole::FsExt;

mod apart;
mod games;
mod icons;
mod tables;

#[test]
fn no_automatic_updates_asks_nothing_at_launch() {
    let bench = launched("updates-off", AppUpdates::Off, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    assert!(bench.asked().is_empty() && bench.app.homebrew.ready().is_none());
}

/// Whether the homebrew check ran, its switch being `has_list_check`.
fn list_check_ran(name: &str, has_list_check: bool) -> bool {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check, ..answered() };
    let bench = Bench::on_console(name, &settings, Fake::installed(OWN, Vec::new()));
    bench.tick();
    bench
        .app
        .state
        .finished()
        .into_iter()
        .any(|finished| matches!(finished, Finished::Job(ended) if ended.job.subject == Subject::Check(Check::List)))
}

#[test]
fn the_homebrew_check_runs_at_start_while_its_switch_is_on() {
    assert!(list_check_ran("list-switch-on", true));
}

#[test]
fn the_homebrew_check_does_not_run_while_its_switch_is_off() {
    assert!(!list_check_ran("list-switch-off", false));
}

#[test]
fn the_checks_run_once_a_launch_however_long_it_stays_up() {
    let settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let bench = Bench::on_console("checks-once", &settings, fake);
    bench.tick();
    let asked = bench.asked().len();
    assert!(asked > 0);
    for hours in [24, 8 * 24, 30 * 24] {
        bench.app.tick_homebrew(true, Instant::now() + Duration::from_secs(hours * 3600));
        assert_eq!(bench.asked().len(), asked, "{hours} hours");
    }
}

#[test]
fn each_check_is_its_own_row_and_ends_on_its_own() {
    let settings = Settings { app_check: AppUpdates::Download, ..answered() };
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let bench = Bench::on_console("two-checks", &settings, fake);
    bench.tick();
    let checks: Vec<_> = (bench.app.state.finished().into_iter())
        .filter_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Check => Some((ended.job.subject, ended.end)),
            _ => None,
        })
        .collect();
    let [(app, newest), (list, apps), (library, table)] = checks.as_slice() else { panic!("three rows: {checks:?}") };
    assert_eq!([list, library, app], [Check::List, Check::Games, Check::App].map(Subject::Check).each_ref());
    assert!([apps, table].iter().all(|end| matches!(end, JobEnd::Failed(_))), "the site has no tables");
    assert_eq!(newest, &JobEnd::Newer(NEWER.into()));
}

#[test]
fn a_failed_check_names_who_answered_and_with_which_status() {
    let settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let bench = Bench::on_console("checks-answered", &settings, Fake::installed(OWN, Vec::new()));
    bench.tick();
    let ends: Vec<_> = (bench.app.state.finished().into_iter())
        .filter_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Check => Some(ended.end),
            _ => None,
        })
        .map(|end| match end {
            JobEnd::Failed(fault) => crate::language::cause(&fault),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(ends, ["GitHub answered an error (404)"; 3]);
    let log: Vec<String> = bench
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(ui::Language::DEFAULT.locale())).collect());
    for checked in ["homebrew", "game library", "KGB update"] {
        assert!(log.contains(&format!("Check {checked}: GitHub answered an error (404)")), "{log:?}");
    }
}

#[test]
fn downloads_bring_a_newer_release_and_leave_it_waiting() {
    let mut bench =
        launched("updates-download", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    let wanted = [LATEST_URL.to_string(), signature_url(NEWER), package_url(NEWER)];
    assert_eq!(bench.asked(), wanted);
    assert_eq!(*bench.fake.trusted.lock().unwrap(), [Trust::Proven; 3], "signed files: checked, never blocked");
    assert_eq!(bench.app.homebrew.ready().map(|ready| ready.version), Some(NEWER.into()));
    assert_eq!(bench.download_end(), Some(JobEnd::Ready));
    assert_eq!(bench.app.sd.read_all(PACKAGE_FILE).unwrap(), package());
    for _ in 0..3 {
        bench.tick();
    }
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty());
    // Not now keeps the release in System.
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.map(|prompt| prompt.title.clone()), Some("Install update?".into()));
    answer(&mut bench, Button::B);
    // System shows it on Updates; the page lists Install first.
    bench.tap(Touch::Tab(Tab::System));
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the menu") };
    assert_eq!(
        (menu.rows.rows[0].name.as_str(), menu.rows.rows[0].value.as_str()),
        ("Updates", format!("{NEWER} ready").as_str())
    );
    assert_eq!((menu.rows.cursor, menu.rows.rows[1].name.as_str()), (Some(0), "Settings"));
    bench.press(Button::A);
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not the updates page") };
    assert_eq!((menu.rows.rows[0].name.as_str(), menu.rows.rows[0].value.as_str()), ("Install update", NEWER));
}

#[test]
fn a_cancel_before_the_site_answers_ends_the_row_and_frees_the_next_check() {
    // A body that began would have set the package's size.
    let package_at = package_url(NEWER);
    for (name, silent, row, total) in
        [("check", LATEST_URL.to_string(), Kind::Check, 1), ("package", package_at, Kind::Download, 0)]
    {
        let served = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
        let bench = launched(&format!("updates-cancelled-{name}"), AppUpdates::Download, served);
        let (state, last) = (bench.app.state.clone(), silent.clone());
        *bench.fake.during.lock().unwrap() = Some(Arc::new(move |url| {
            if url == last {
                state.cancel_all();
            }
        }));
        bench.tick();
        assert_eq!(bench.asked().last().map(String::as_str), Some(silent.as_str()), "nothing is asked after it");
        let ended = bench.app.state.finished().into_iter().find_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == row => Some((ended.end, ended.total)),
            _ => None,
        });
        assert_eq!(ended, Some((JobEnd::Cancelled, total)), "{name}");
        assert!(!bench.app.homebrew.is_running() && bench.app.homebrew.ready().is_none(), "{name}");
        assert!(bench.app.sd.stat(PACKAGE_FILE).is_err(), "{name}");
    }
}

#[test]
fn the_download_row_offers_install_in_its_options() {
    let mut bench =
        launched("updates-options", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    // Not now, so the tabs answer touch again.
    bench.screens();
    answer(&mut bench, Button::B);
    bench.tap(Touch::Tab(Tab::Home));
    let shown = job(NEWER).title(ui::Language::DEFAULT.locale());
    for _ in 0..4 {
        bench.press(Button::Down);
        let Bottom::Home(home) = bench.screens().1.body else { panic!("not the first tab") };
        if home.jobs.lines.iter().any(|line| matches!(line, JobLine::Open(open) if open.row.name == shown)) {
            break;
        }
    }
    bench.press(Button::A);
    let (_, bottom) = bench.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("not the Options") };
    let install = grid.cells.iter().position(|cell| cell.label == "Install").unwrap();
    assert!(grid.cells[install].is_enabled);
    pass_guard(&mut bench);
    bench.tap(Touch::Row(install));
    answer(&mut bench, Button::Y);
    assert!(bench.installed());
}

#[test]
fn install_at_once_waits_for_running_work() {
    let bench =
        launched("updates-install", AppUpdates::Install, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    assert!(bench.app.homebrew.ready().is_some());
    let work = bench.app.state.begin(server::state::Job::new(Kind::Copy, Subject::Items(3)), 10, Reach::Anywhere);
    bench.tick();
    assert!(!bench.app.state.is_installing() && bench.app.state.finished_installs().is_empty(), "work runs");
    drop(work);
    bench.tick();
    assert!(bench.installed());
    assert!(*bench.fake.host.installed.lock().unwrap() == package());
    // Once a launch: a failed install is not tried again.
    bench.tick();
    assert_eq!(bench.app.state.finished_installs().len(), 1);
}

#[test]
fn an_equal_or_older_release_downloads_nothing() {
    for version in [server::VERSION, "0.1.0"] {
        let fake = Fake::installed(OWN, site(version, &package(), &stand_in()));
        let bench = launched(&format!("updates-current-{version}"), AppUpdates::Install, fake);
        bench.tick();
        assert_eq!(bench.asked(), [LATEST_URL.to_string(), signature_url(version)], "{version}");
        assert!(bench.app.homebrew.ready().is_none() && bench.download_end().is_none(), "{version}");
    }
}

#[test]
fn a_release_signed_by_another_key_downloads_nothing() {
    let other = KeyPair::from_seed(Seed::new([9; Seed::BYTES]));
    let bench = launched("updates-forged", AppUpdates::Install, Fake::installed(OWN, site(NEWER, &package(), &other)));
    bench.tick();
    assert!(!bench.asked().iter().any(|asked| asked.ends_with(PACKAGE_NAME)));
    assert!(bench.app.homebrew.ready().is_none() && bench.download_end().is_none());
    let line = format!("Check {} update: published signature wrong", server::NAME);
    let logged = bench.app.state.with_log_since(0, |mut page| {
        page.lines.any(|logged_line| logged_line.text(ui::Language::DEFAULT.locale()) == line)
    });
    assert!(logged, "{line}");
}

#[test]
fn a_release_kept_on_the_card_waits_at_the_next_launch() {
    let first =
        launched("updates-kept", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    first.tick();
    let next = App::trusting(Arc::new(Fake::installed(OWN, Vec::new())), first.app.sd.clone(), trusted());
    assert_eq!(next.homebrew.ready().map(|ready| ready.version), Some(NEWER.into()));
    // Not running as an installed title: only the check.
    let mut loose = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    loose.host.own = None;
    let bench = launched("updates-loose", AppUpdates::Install, loose);
    bench.tick();
    assert_eq!(bench.asked(), [LATEST_URL.to_string(), signature_url(NEWER)]);
}

#[test]
fn the_package_keeps_the_title_installed_copies_update_in_place() {
    let description = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/meta/app.rsf")).unwrap();
    let unique = description.lines().find_map(|line| line.trim().strip_prefix("UniqueId")?.split_once(':'));
    // Another id installs beside the old copy, not over it.
    assert_eq!(unique.map(|(_, id)| id.trim()), Some("0xF3D5E"));
}

/// A launch that checks only the homebrew table, over with.
fn table_checked(app: &App, fake: &Fake) -> (JobEnd, Vec<String>) {
    app.tick_homebrew(true, Instant::now() + UPDATE_CHECK_SETTLE);
    let mut ends = app.state.finished().into_iter().filter_map(|finished| match finished {
        Finished::Job(ended) if ended.job.subject == Subject::Check(Check::List) => Some(ended.end),
        _ => None,
    });
    (ends.next_back().unwrap(), fake.asked.lock().unwrap().clone())
}

/// The first launch on the card `name`, online to `served`.
fn table_launch(name: &str, served: Served) -> Bench {
    let settings = Settings { app_check: AppUpdates::Off, has_games_check: false, ..answered() };
    Bench::on_console(name, &settings, Fake::installed(OWN, served))
}

/// The next launch on `bench`'s card: its end and requests.
fn relaunched(bench: &Bench, fake: Fake) -> (JobEnd, Vec<String>) {
    let fake = Arc::new(fake);
    let app = App::trusting(fake.clone(), bench.app.sd.clone(), trusted());
    table_checked(&app, &fake)
}

fn at(name: &str) -> String {
    format!("{DATA_BASE}/{name}")
}

fn paddle(version: &str) -> String {
    row("Paddle", version, "FA001", "%3DSX%/Paddle.3dsx")
}

#[test]
fn the_homebrew_check_keeps_the_signed_table_and_asks_once_when_unchanged() {
    let served = || table_site(&paddle("v1.0.0"), &table_signer());
    let bench = table_launch("table-new", served());
    let (end, asked) = table_checked(&bench.app, &bench.fake);
    assert_eq!((end, asked), (JobEnd::Done, vec![at(HASH_NAME), signature_path(&at(HASH_NAME)), at(TABLE_NAME)]));
    assert_eq!(*bench.fake.trusted.lock().unwrap(), [Trust::Public; 3], "the certificate must check out");
    assert_eq!(bench.app.sd.read_all(RELEASES_FILE).unwrap(), served()[2].1);
    assert!(bench.app.homebrew.take_new());
    let log: Vec<String> = bench
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(ui::Language::DEFAULT.locale())).collect());
    assert!(log.iter().any(|line| line.contains("1 app")), "{log:?}");
    let (end, asked) = relaunched(&bench, Fake::installed(OWN, served()));
    assert_eq!((end, asked), (JobEnd::Done, vec![at(HASH_NAME)]));
}

#[test]
fn each_bad_answer_ends_the_homebrew_check_with_its_cause() {
    let bench = table_launch("table-bad", table_site(&paddle("v1.0.0"), &table_signer()));
    bench.tick();
    let kept = bench.app.sd.read_all(RELEASES_FILE).unwrap();
    let good = || table_site(&paddle("v2.0.0"), &table_signer());
    let mut wrong_hash = good();
    wrong_hash[2].1[100] ^= 1;
    let huge = "x".repeat(server::homebrew::MAX_TABLE_BYTES);
    let sites = [
        (wrong_hash, None, Failure::HashMismatch),
        (table_site(&paddle("v2.0.0"), &stand_in()), None, Failure::PublishedSignatureWrong),
        (good(), Some(at(TABLE_NAME)), Failure::ConnectionClosed),
        (good()[..2].to_vec(), None, Failure::SiteMissing),
        (table_site(&huge, &table_signer()), None, Failure::ReplyTooLarge),
        (table_site("", &table_signer()), None, Failure::PublishedUnreadable),
    ];
    for (served, cut, why) in sites {
        let mut fake = Fake::installed(OWN, served);
        fake.cut = cut;
        let (end, _) = relaunched(&bench, fake);
        let JobEnd::Failed(fault) = end else { panic!("{why:?}: {end:?}") };
        assert_eq!(fault.failure, why);
        assert_eq!(bench.app.sd.read_all(RELEASES_FILE).unwrap(), kept, "{why:?}");
    }
    let (end, _) = relaunched(&bench, Fake::installed(OWN, good()));
    assert_eq!((end, bench.app.sd.read_all(RELEASES_FILE).unwrap()), (JobEnd::Done, good()[2].1.clone()));
}

#[test]
fn a_start_lifts_the_certificate_floor_to_the_kept_tables_times() {
    let sd = card("floor-start");
    sd.mkdirs(server::card::dirs::APP).unwrap();
    // Past what other tests' tables lift the shared floor to.
    let start = built().max(server::time::now()) + 1_000_000;
    let now = start + 2;
    FLOOR.lift(start, start);
    let tables = [
        (HASH_FILE, HASH_SIGNATURE_FILE, table_signer(), start + 1, start + 1),
        // Signed far ahead: the console's time is the most.
        (GAMES_HASH_FILE, GAMES_HASH_SIGNATURE_FILE, games_signer(), u64::from(u32::MAX), now),
    ];
    for (hash, signature, signer, signed, lifted) in tables {
        let file = format!("{}\nsigned\t{signed}\n", "0a".repeat(32)).into_bytes();
        sd.write_all(hash, &file).unwrap();
        for (signer, floor) in [(stand_in(), lifted - 1), (signer, lifted)] {
            sd.write_all(signature, signer.sk.sign(&file, None).as_slice()).unwrap();
            Homebrew::new(sd.as_ref(), Instant::now(), now, trusted());
            assert_eq!(FLOOR.now(), floor, "{hash}");
        }
    }
}

#[test]
fn offline_check_updates_checks_for_import_off_the_main_thread() {
    let main = std::thread::current().id();
    let spy = SpyFs::new(card("offline-import-off-thread"));
    let fake = Arc::new(Fake::installed(OWN, Vec::new()));
    let app = App::trusting(fake.clone(), spy.clone(), trusted());
    spy.clear();
    fake.workers_apart.store(true, Ordering::Relaxed);
    let held = fake.lane_pause.hold();
    app.check_updates();
    assert!(app.homebrew.is_running());
    assert!(spy.calls().is_empty(), "check_updates touched SD on main thread: {:?}", spy.calls());
    drop(held);
    wait_until(|| !app.homebrew.is_running(), "offline update check never finished");
    let calls = spy.calls();
    assert!(!calls.is_empty() && calls.iter().all(|call| call.thread != main), "{calls:?}");
    for check in Check::ALL {
        assert!(matches!(app.homebrew.check_state(check), CheckState::Failed(_)), "{check:?}");
    }
    assert_eq!(app.refusals.take_toast().map(|raised| raised.text()).as_deref(), Some("KGB not checked: no Wi-Fi"));
}
