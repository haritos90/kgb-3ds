use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ed25519_compact::{KeyPair, Seed};
use server::bytes::hex;
use server::config::{AppUpdates, Check, Settings};
use server::homebrew::fetch::Trust;
use server::homebrew::latest::{LATEST_URL, PACKAGE_URL};
use server::homebrew::update::{PACKAGE_FILE, job};
use server::signature::{Key, signature_path};
use server::state::{Finished, JobEnd, Kind, Reach, Subject};
use server::storage::{HASH_FILE, HASH_SIGNATURE_FILE};
use sha2::{Digest, Sha256};
use ui::model::{Bottom, JobLine, Key as Button, Tab, Top, Touch};

use super::CheckState;
use crate::tests::{Bench, Fake, NEWER, OWN, SpyFs, answered, card, launched, own_floor, package, site, stand_in};
use crate::whole::FsExt;

#[test]
fn no_automatic_updates_asks_nothing_at_launch() {
    let bench = launched("updates-off", AppUpdates::Off, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    assert!(bench.asked().is_empty() && bench.app.homebrew.ready().is_none());
}

/// Whether the homebrew check ran, its switch being `has_list_check`.
fn list_check_ran(name: &str, has_list_check: bool) -> bool {
    let settings = Settings { app_check: AppUpdates::Off, has_list_check, ..answered() };
    let bench = Bench::on_console(name, &settings, Fake::installed(OWN, Vec::new()), Key(*stand_in().pk));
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
    let bench = Bench::on_console("checks-once", &settings, fake, Key(*stand_in().pk));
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
    let settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let fake = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    let bench = Bench::on_console("two-checks", &settings, fake, Key(*stand_in().pk));
    bench.tick();
    let checks: Vec<_> = (bench.app.state.finished().into_iter())
        .filter_map(|finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Check => Some((ended.job.subject, ended.end)),
            _ => None,
        })
        .collect();
    let [(list, table), (app, newest)] = checks.as_slice() else { panic!("two check rows: {checks:?}") };
    assert_eq!((list, app), (&Subject::Check(Check::List), &Subject::Check(Check::App)));
    assert!(matches!(table, JobEnd::Failed(_)), "the site has no homebrew table");
    assert_eq!(newest, &JobEnd::Newer(NEWER.into()));
}

#[test]
fn a_failed_check_names_who_answered_and_with_which_status() {
    let settings = Settings { app_check: AppUpdates::Download, has_list_check: true, ..answered() };
    let bench = Bench::on_console("checks-answered", &settings, Fake::installed(OWN, Vec::new()), Key(*stand_in().pk));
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
    assert_eq!(ends, ["GitHub answered an error (404)"; 2]);
    let log: Vec<String> = bench
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(ui::Language::DEFAULT.locale())).collect());
    for line in ["Check homebrew: GitHub answered an error (404)", "Check KGB update: GitHub answered an error (404)"] {
        assert!(log.iter().any(|logged| logged == line), "{log:?}");
    }
}

#[test]
fn downloads_bring_a_newer_release_and_leave_it_waiting() {
    let mut bench =
        launched("updates-download", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    let wanted = [LATEST_URL.to_string(), signature_path(LATEST_URL), PACKAGE_URL.into()];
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
    bench.press(Button::B);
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
fn the_download_row_offers_install_in_its_options() {
    let mut bench =
        launched("updates-options", AppUpdates::Download, Fake::installed(OWN, site(NEWER, &package(), &stand_in())));
    bench.tick();
    // Not now, so the tabs answer touch again.
    bench.screens();
    bench.press(Button::B);
    bench.tap(Touch::Tab(Tab::Activity));
    let shown = job(NEWER).title(ui::Language::DEFAULT.locale());
    for _ in 0..4 {
        let (top, _) = bench.screens();
        let Top::Jobs(list) = top.body else { panic!("not the job list") };
        let at = list.rows.cursor.unwrap();
        if matches!(&list.rows.rows[at], JobLine::Job(row) if row.name == shown) {
            break;
        }
        bench.press(Button::Down);
    }
    bench.press(Button::X);
    let (_, bottom) = bench.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("not the Options") };
    let install = grid.cells.iter().position(|cell| cell.label == "Install").unwrap();
    assert!(grid.cells[install].is_enabled);
    bench.tap(Touch::Row(install));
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
        assert_eq!(bench.asked(), [LATEST_URL.to_string(), signature_path(LATEST_URL)], "{version}");
        assert!(bench.app.homebrew.ready().is_none() && bench.download_end().is_none(), "{version}");
    }
}

#[test]
fn a_release_signed_by_another_key_downloads_nothing() {
    let other = KeyPair::from_seed(Seed::new([9; Seed::BYTES]));
    let bench = launched("updates-forged", AppUpdates::Install, Fake::installed(OWN, site(NEWER, &package(), &other)));
    bench.tick();
    assert!(!bench.asked().iter().any(|asked| asked == PACKAGE_URL));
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
    let next = crate::app::App::trusting(
        Arc::new(Fake::installed(OWN, Vec::new())),
        first.app.sd.clone(),
        Key(*stand_in().pk),
        own_floor(),
    );
    assert_eq!(next.homebrew.ready().map(|ready| ready.version), Some(NEWER.into()));
    // Not running as an installed title: only the check.
    let mut loose = Fake::installed(OWN, site(NEWER, &package(), &stand_in()));
    loose.host.own = None;
    let bench = launched("updates-loose", AppUpdates::Install, loose);
    bench.tick();
    assert_eq!(bench.asked(), [LATEST_URL.to_string(), signature_path(LATEST_URL)]);
}

#[test]
fn the_package_keeps_the_title_installed_copies_update_in_place() {
    let description = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/meta/app.rsf")).unwrap();
    let unique = description.lines().find_map(|line| line.trim().strip_prefix("UniqueId")?.split_once(':'));
    // Another id installs beside the old copy, not over it.
    assert_eq!(unique.map(|(_, id)| id.trim()), Some("0xF3D5E"));
}

#[test]
fn the_floor_starts_at_the_kept_hash_files_signed_time() {
    let sd = card("floor-start");
    sd.mkdirs(server::card::dirs::APP).unwrap();
    let file = format!("{}\nsigned\t1900000000\n", hex(&Sha256::digest(b"table"))).into_bytes();
    sd.write_all(HASH_FILE, &file).unwrap();
    sd.write_all(HASH_SIGNATURE_FILE, stand_in().sk.sign(&file, None).as_slice()).unwrap();
    let floor = own_floor();
    crate::app::App::trusting(Arc::new(Fake::new()), sd.clone(), Key(*stand_in().pk), floor);
    assert_eq!(floor.now(), 1_900_000_000);
    let unsigned = own_floor();
    sd.write_all(HASH_SIGNATURE_FILE, &[0; 64]).unwrap();
    crate::app::App::trusting(Arc::new(Fake::new()), sd, Key(*stand_in().pk), unsigned);
    assert_eq!(unsigned.now(), server::net::anchors::floor::built());
}

#[test]
fn offline_check_updates_checks_for_import_off_the_main_thread() {
    let main = std::thread::current().id();
    let spy = SpyFs::new(card("offline-import-off-thread"));
    let fake = Arc::new(Fake::installed(OWN, Vec::new()));
    let app = crate::app::App::trusting(fake.clone(), spy.clone(), Key(*stand_in().pk), own_floor());
    spy.clear();
    fake.workers_apart.store(true, Ordering::Relaxed);
    let held = fake.lane_pause.lock().unwrap();
    app.check_updates();
    assert!(app.homebrew.is_running());
    assert!(spy.calls().is_empty(), "check_updates touched SD on main thread: {:?}", spy.calls());
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.homebrew.is_running() {
        assert!(Instant::now() < deadline, "offline update check never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
    let calls = spy.calls();
    assert!(!calls.is_empty() && calls.iter().all(|call| call.thread != main), "{calls:?}");
    assert!(matches!(app.homebrew.check_state(Check::App), CheckState::Failed(_)));
    assert!(matches!(app.homebrew.check_state(Check::List), CheckState::Failed(_)));
    assert_eq!(app.refusals.take_toast().map(|raised| raised.text()).as_deref(), Some("Not checked: no Wi-Fi"));
}
