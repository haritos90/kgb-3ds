//! What a check by hand tells on every tab.

use server::homebrew::latest::LATEST_URL;
use server::state::Checks;

use super::rows::{page, page_of};
use super::*;

const FOUND: &str = "KGB 99.0.0 found, downloading";
const NOT_FOUND: &str = "GitHub answered an error (404)";

fn downloads(bench: &Bench) {
    bench.app.update_settings(|current| current.app_check = AppUpdates::Download);
}

/// The release `version` without its package, and both tables.
fn without_package(version: &str) -> Served {
    let mut served = full_site(version, &other());
    served.retain(|(url, _)| !url.ends_with(PACKAGE_NAME));
    served
}

#[test]
fn a_download_that_a_check_by_hand_starts_is_told_before_the_question() {
    // The tables are missing: their failure leaves the notice alone.
    let mut bench = page("notices-found", site(NEWER, &package(), &stand_in()));
    downloads(&bench);
    bench.press(Button::X);
    assert_eq!(bench.toast().as_deref(), Some(FOUND));
    assert_eq!(shown_on(&mut bench, "Homebrew"), (NOT_FOUND.into(), Tone::Warn));
    let (_, bottom) = bench.screens();
    assert_eq!(bottom.prompt.as_deref().map(|prompt| prompt.title.as_str()), Some("Install update?"));
    bench.press(Button::B);
    // The release waits: another check downloads nothing.
    bench.app.check_updates();
    assert_ne!(bench.toast().as_deref(), Some(FOUND));
}

#[test]
fn nothing_is_told_where_nothing_downloads_or_nobody_asked() {
    let mut off = page("notices-off", full_site(NEWER, &other()));
    off.press(Button::A);
    assert_eq!((shown_on(&mut off, "KGB").0.as_str(), off.toast()), ("99.0.0 available", None));
    let mut current = page("notices-current", full_site(server::VERSION, &other()));
    downloads(&current);
    current.press(Button::A);
    assert!(current.toast().is_none());
    let start = launched("notices-start", AppUpdates::Download, Fake::installed(OWN, without_package(NEWER)));
    start.tick();
    assert!(start.download_end().is_some() && start.toast().is_none());
}

#[test]
fn a_failed_check_is_told_by_its_name() {
    let names = [("KGB", Check::App), ("Homebrew", Check::List), ("Game library", Check::Games)];
    for (name, check) in names {
        for (site, why) in [("offline", "no Wi-Fi"), ("missing", NOT_FOUND)] {
            let settings = Settings { app_check: AppUpdates::Off, ..answered() };
            let bench = bench_with(&format!("notices-{site}-{name}"), &settings, Vec::new());
            if site == "missing" {
                online(&bench);
            }
            bench.app.check_by_hand(Checks::of(|due| due == check).unwrap());
            assert_eq!(bench.toast(), Some(format!("{name} not checked: {why}")));
            assert!(bench.toast().is_none());
        }
    }
}

#[test]
fn a_failed_download_gives_its_cause_until_the_next_check() {
    let served = full_site(NEWER, &other());
    let at = served.iter().map(|(url, _)| url).find(|url| url.ends_with(PACKAGE_NAME)).cloned();
    let mut fake = Fake::installed(OWN, served);
    fake.cut = at;
    let mut bench = page_of("notices-download-failed", fake);
    bench.press(Button::A);
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    bench.press(Button::A);
    let told = "KGB 99.0.0 not downloaded: connection closed early";
    assert_eq!(bench.toast().as_deref(), Some(told));
    assert_eq!(shown_on(&mut bench, "KGB"), ("Connection closed early".into(), Tone::Warn));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
    assert_eq!(fact(&readings(&mut bench), "Latest").value, NEWER);
    bench.press(Button::X);
    assert_eq!(shown_on(&mut bench, "KGB"), ("99.0.0 available".into(), Tone::Good));
    // Found and downloaded by one press: the failure stands.
    downloads(&bench);
    bench.press(Button::X);
    assert_eq!(bench.toast().as_deref(), Some(told));
}

#[test]
fn a_failed_downloads_cause_outlasts_the_list_of_ended_jobs() {
    let served = full_site(NEWER, &other());
    let mut fake = Fake::installed(OWN, served);
    fake.cut = Some(package_url(NEWER));
    let mut bench = page_of("notices-many-jobs", fake);
    bench.press(Button::A);
    bench.press(Button::A);
    for i in 0..64 {
        let job = server::state::Job::new(Kind::Copy, Subject::Path(format!("/Zorbel {i}")));
        bench.app.state.begin(job, 1, Reach::Anywhere).end(JobEnd::Done);
    }
    assert!(bench.download_end().is_none(), "its job left the list");
    assert_eq!(shown_on(&mut bench, "KGB"), ("Connection closed early".into(), Tone::Warn));
}

#[test]
fn a_withdrawn_release_is_checked_again_and_the_next_one_offered() {
    let mut bench = page("notices-withdrawn", without_package(NEWER));
    bench.press(Button::A);
    bench.press(Button::A);
    assert_eq!(shown_on(&mut bench, "KGB"), (NOT_FOUND.into(), Tone::Warn));
    assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"), "its package is gone");
    assert!(readings(&mut bench).iter().all(|row| row.label != "Latest"), "nobody can have it");
    bench.fake.serve(full_site("99.1.0", &other()));
    let before = bench.asked().len();
    bench.press(Button::A);
    assert_eq!(bench.asked().get(before).map(String::as_str), Some(LATEST_URL));
    assert_eq!(shown_on(&mut bench, "KGB"), ("99.1.0 available".into(), Tone::Good));
    bench.press(Button::A);
    assert_eq!(bench.app.homebrew.ready().map(|ready| ready.version).as_deref(), Some("99.1.0"));
}

#[test]
fn a_package_that_is_not_its_release_is_checked_again() {
    let mut changed = package();
    *changed.last_mut().unwrap() ^= 1;
    let longer = [package(), vec![0]].concat();
    for (name, served) in [("changed", changed), ("longer", longer), ("no-package", vec![b'<'; 4096])] {
        let mut site = full_site(NEWER, &other());
        site.iter_mut().filter(|(url, _)| *url == package_url(NEWER)).for_each(|(_, body)| body.clone_from(&served));
        let mut bench = page(&format!("notices-{name}"), site);
        bench.press(Button::A);
        assert_eq!(a_hint(&mut bench).as_deref(), Some("Download"));
        bench.press(Button::A);
        assert_eq!(shown_on(&mut bench, "KGB").1, Tone::Warn, "{name}");
        assert_eq!(a_hint(&mut bench).as_deref(), Some("Check"), "{name}: it would fail each time");
        assert!(readings(&mut bench).iter().all(|row| row.label != "Latest"), "{name}");
    }
}
