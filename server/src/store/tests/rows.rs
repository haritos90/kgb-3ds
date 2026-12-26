//! How a run reads in the job list.

use lang::Language;

use super::*;
use crate::state::{InstallKind, Kind, Versions};

const DOWNLOAD: Line<'static> = ("downloadFile", &["file", "https://example.com/a.cia", "output", "/a.cia"]);
const INSTALL: Line<'static> = ("installCia", &["file", "/a.cia"]);
const DELETE: Line<'static> = ("deleteFile", &["file", "/a.cia"]);
const FAILS: Line<'static> = ("deleteFile", &["file", "/none"]);

fn of_version(app: &str, version: &str, steps: &[Line<'_>]) -> Order {
    Order { version: version.into(), ..order(app, "a", steps) }
}

/// `order`, whose sheet read `installed`.
fn over(installed: &str, order: Order) -> Order {
    Order { installed: installed.into(), ..order }
}

fn texts(name: &str, versions: &Versions) -> (InstallKind, String, String) {
    (versions.kind(), versions.title(name).into(), versions.text(Language::DEFAULT))
}

/// What the row of the last run says.
fn last(rig: &Rig) -> (InstallKind, String, String) {
    let row = rig.state.finished_installs().pop().unwrap();
    texts(&row.name, &row.versions)
}

fn wanted(kind: InstallKind, name: &str, text: &str) -> (InstallKind, String, String) {
    (kind, name.into(), text.into())
}

#[test]
fn a_run_reads_as_an_install_first_and_as_an_update_from_then_on() {
    let rig = rig("row-versions");
    // Its package has a version of its own, 0.0.0.
    rig.serve("/a.cia", &test_cia(TITLE));
    let steps = [DOWNLOAD, INSTALL, DELETE, ("mkdir", &["directory", "/kept"][..])];
    let app = "Dr. Lantern/2";
    // Each with the version its sheet read.
    let runs = [
        ("", "v3.8.0", InstallKind::Install, "3.8.0"),
        ("3.8.0", "3.9.1", InstallKind::Update, "3.8.0 → 3.9.1"),
        ("3.9.1", "3.9.1", InstallKind::Update, "3.9.1"),
        // The store went back: no update.
        ("3.9.1", "3.9.0", InstallKind::Install, "3.9.0"),
        // A version without numbers shows none.
        ("3.9.0", "nightly", InstallKind::Update, ""),
        ("nightly", "4.0", InstallKind::Update, "4.0.0"),
        // What only the note knows is not shown.
        ("", "4.1", InstallKind::Update, "4.1.0"),
    ];
    for (installed, version, kind, text) in runs {
        rig.end(&rig.start(over(installed, of_version(app, version, &steps)))).unwrap();
        assert_eq!(last(&rig), wanted(kind, app, text), "{version}");
    }
    let row = rig.state.finished_installs().pop().unwrap();
    assert_eq!(row.text(Language::DEFAULT), "Installed update Dr. Lantern/2");
    // The same name in another store is another app.
    let other = Order { origin: Origin::Added("store".into()), ..of_version(app, "4.2", &steps[3..]) };
    rig.end(&rig.start(other)).unwrap();
    assert_eq!(last(&rig), wanted(InstallKind::Install, app, "4.2.0"));
}

#[test]
fn a_run_that_failed_leaves_the_next_one_an_install() {
    let rig = rig("row-failed");
    let made: Line<'_> = ("mkdir", &["directory", "/made"]);
    rig.end(&rig.start(of_version("Sample", "1.0", &[made, FAILS]))).unwrap_err();
    assert_eq!(last(&rig), wanted(InstallKind::Install, "Sample", "1.0.0"));
    rig.end(&rig.start(of_version("Sample", "1.0", &[made]))).unwrap();
    assert_eq!(last(&rig), wanted(InstallKind::Install, "Sample", "1.0.0"));
}

#[test]
fn a_waiting_run_reads_as_it_will() {
    let rig = rig("row-waiting");
    rig.serve("/a.cia", b"program");
    rig.end(&rig.start(of_version("Known", "1.0", &[DOWNLOAD]))).unwrap();
    let hold = rig.installer.hold().unwrap();
    // The third follows an install that has not run yet.
    let apps = [("Known", "1.0", "1.2"), ("New", "", "2.0"), ("New", "2.0", "2.1")];
    let follows = apps.map(|(app, installed, version)| {
        let step = ("downloadFile", &["file", "https://example.com/a.cia", "output", app_path(app)][..]);
        rig.start(over(installed, of_version(app, version, &[step])))
    });
    let rows: Vec<_> = rig.state.transfers().iter().map(|row| (row.job().kind, texts("", &row.versions()))).collect();
    let waiting = |kind: InstallKind, text: &str| (Kind::Queued, wanted(kind, "", text));
    let (first, second) = (waiting(InstallKind::Update, "1.0.0 → 1.2.0"), waiting(InstallKind::Install, "2.0.0"));
    assert_eq!(rows, [first, second, waiting(InstallKind::Install, "2.1.0")]);
    drop(hold);
    follows.iter().for_each(|follow| rig.end(follow).unwrap());
    assert_eq!(last(&rig), wanted(InstallKind::Update, "New", "2.0.0 → 2.1.0"));
}

fn app_path(app: &str) -> &'static str {
    if app == "New" { "/new.3dsx" } else { "/a.cia" }
}
