//! Cards the app used under a former id.

use std::io;
use std::path::{Path, PathBuf};

use server::host::HostFs;
use server::storage::{DONE_FILE, RELEASES_FILE, RESUME_FILE};
use server::titles::homebrew::is_app;

use super::*;
use crate::tests::ReadOnly;

/// What a former folder holds: settings, undo, backups, tables, logs.
const HELD: [(&str, &str); 9] = [
    ("settings.ini", "pin=off\nport=8080\n"),
    ("resume", "0\n0.34.4\n"),
    ("undo/index", "undo index\n"),
    ("undo/1/0", "a deleted file"),
    ("saves/3ds/0004000000055D00 Harbor Quest/20261101-120000/backup.ini", "keep=forever\n"),
    ("homebrew.tsv", "name\tversion\n"),
    ("done-v1", "done\n"),
    ("logs/log-20261201.txt", "START\n"),
    ("queue/spool.cia", "queued"),
];

fn card(name: &str) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit/takeover").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds")).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

/// `path` on the card under `root`.
fn on(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

/// Fills `folder` with `HELD`.
fn fill(root: &Path, folder: &str) {
    for (path, text) in HELD {
        let at = on(root, folder).join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
}

/// Whether `folder` holds all of `HELD`, byte for byte.
fn holds_all(root: &Path, folder: &str) -> bool {
    HELD.iter()
        .all(|(path, text)| std::fs::read(on(root, folder).join(path)).is_ok_and(|bytes| bytes == text.as_bytes()))
}

fn paths(left: &[Left]) -> Vec<&str> {
    left.iter().map(|left| left.path.as_str()).collect()
}

#[test]
fn each_former_folder_alone_becomes_the_apps_folder() {
    for id in former::IDS {
        let (root, sd) = card(&format!("alone-{id}"));
        let old = former::folder(id);
        fill(&root, &old);
        assert!(take_over(&sd).is_empty(), "{id}");
        assert!(holds_all(&root, dirs::APP) && !on(&root, &old).exists(), "{id}");
        assert!([RESUME_FILE, RELEASES_FILE, DONE_FILE].iter().all(|file| sd.stat(file).is_ok()), "{id}");
    }
}

#[test]
fn files_named_by_the_former_id_take_todays_names() {
    let (root, sd) = card("named");
    let (id, old) = (former::IDS[0], former::folder(former::IDS[0]));
    fill(&root, &old);
    std::fs::write(on(&root, &old).join(format!("{id}.checked")), "1795700000\n").unwrap();
    std::fs::create_dir_all(on(&root, &old).join("update")).unwrap();
    std::fs::write(on(&root, &old).join(format!("update/{id}.cia")), "package").unwrap();
    assert!(take_over(&sd).is_empty());
    assert_eq!(std::fs::read(on(&root, CHECKED_FILE)).unwrap(), b"1795700000\n");
    assert_eq!(std::fs::read(on(&root, PACKAGE_FILE)).unwrap(), b"package");
}

#[test]
fn the_newest_former_folder_is_taken_and_an_older_one_stays() {
    let (root, sd) = card("both-former");
    let (newer, older) = (former::folder(former::IDS[0]), former::folder(former::IDS[1]));
    fill(&root, &newer);
    fill(&root, &older);
    assert!(take_over(&sd).is_empty());
    assert!(holds_all(&root, dirs::APP) && holds_all(&root, &older));
    // Its own settings now kept, later starts take nothing.
    assert!(take_over(&sd).is_empty() && holds_all(&root, &older));
}

#[test]
fn a_former_folder_joins_an_app_folder_that_holds_no_settings() {
    let (root, sd) = card("join");
    let old = former::folder(former::IDS[0]);
    fill(&root, &old);
    let program = on(&root, &paths::join(dirs::APP, &format!("{}.3dsx", server::ID)));
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, "3DSX").unwrap();
    assert!(take_over(&sd).is_empty());
    assert!(holds_all(&root, dirs::APP) && program.exists() && !on(&root, &old).exists());
}

#[test]
fn what_the_app_folder_has_already_stays_and_is_told() {
    let (root, sd) = card("taken");
    let old = former::folder(former::IDS[0]);
    fill(&root, &old);
    std::fs::create_dir_all(on(&root, dirs::LOGS)).unwrap();
    std::fs::write(on(&root, dirs::LOGS).join("log-20261210.txt"), "NEW\n").unwrap();
    std::fs::write(on(&root, DONE_FILE), "newer\n").unwrap();
    let left = take_over(&sd);
    let mut stayed = paths(&left);
    stayed.sort_unstable();
    assert_eq!(stayed, [paths::join(&old, "done-v1"), paths::join(&old, "logs")]);
    assert!(left.iter().all(|left| left.cause.kind() == io::ErrorKind::AlreadyExists));
    // Each copy stays whole: nothing is lost.
    assert_eq!(std::fs::read(on(&root, &old).join("done-v1")).unwrap(), b"done\n");
    assert_eq!(std::fs::read(on(&root, DONE_FILE)).unwrap(), b"newer\n");
    assert!(on(&root, &old).join("logs/log-20261201.txt").exists());
    assert_eq!(std::fs::read(on(&root, SETTINGS_FILE)).unwrap(), HELD[0].1.as_bytes());
}

#[test]
fn nothing_is_taken_once_the_app_keeps_its_own_settings() {
    let (root, sd) = card("settled");
    let old = former::folder(former::IDS[0]);
    fill(&root, &old);
    std::fs::create_dir_all(on(&root, dirs::APP)).unwrap();
    std::fs::write(on(&root, SETTINGS_FILE), "port=81\n").unwrap();
    assert!(take_over(&sd).is_empty());
    assert!(holds_all(&root, &old));
    assert_eq!(std::fs::read(on(&root, SETTINGS_FILE)).unwrap(), b"port=81\n");
}

#[test]
fn a_card_that_refuses_changes_keeps_the_former_folder_whole_and_tells() {
    let (root, sd) = card("read-only");
    let old = former::folder(former::IDS[0]);
    fill(&root, &old);
    let left = take_over(&ReadOnly(sd));
    assert_eq!(paths(&left), [old.as_str()]);
    assert_eq!(left[0].cause.kind(), io::ErrorKind::PermissionDenied);
    assert!(holds_all(&root, &old) && !on(&root, dirs::APP).exists());
}

#[test]
fn a_program_run_from_the_former_folder_moves_with_it() {
    let (root, sd) = card("program");
    let old = former::folder(former::IDS[0]);
    fill(&root, &old);
    let name = format!("{}.3dsx", server::ID);
    std::fs::write(on(&root, &old).join(&name), "3DSX").unwrap();
    assert!(take_over(&sd).is_empty());
    let moved = paths::join(dirs::APP, &name);
    assert!(holds_all(&root, dirs::APP) && sd.stat(&moved).is_ok() && is_app(&moved));
}

#[test]
fn a_card_without_a_former_folder_is_left_alone() {
    let (root, sd) = card("fresh");
    assert!(take_over(&sd).is_empty());
    assert!(!on(&root, dirs::APP).exists());
}
