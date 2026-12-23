//! Files with a secret stay where no page reads them.

use server::card::{dirs, former};
use server::config::{AppPassword, Settings, UndoSpace};
use server::platform::Fs;
use server::storage::{LAST_LINKS_FILE, OnClash, SETTINGS_FILE, STORES_FILE, is_settings, secret_at};
use server::time::Formats;
use ui::model::{Key, Tab, Top};

use super::*;
use crate::nav::Flow;
use crate::nav::files::actions::Action;
use crate::nav::files::edit::tests::pump;
use crate::nav::tests::{choose, confirm};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

mod page;

const PASSWORD: &str = "kmtprvxehwqabzcn";

/// Files in the app's folder, its settings holding the password.
fn holding(name: &str) -> Bench {
    let settings = Settings {
        has_app_password: true,
        app_password: AppPassword::parse(PASSWORD),
        undo_space: UndoSpace::ALL[5],
        ..answered()
    };
    let mut bench = Bench::new(name, Some(&settings));
    let sd = bench.app.sd.clone();
    sd.mkdirs("/out").unwrap();
    sd.write_all(SETTINGS_FILE, settings.serialize(Formats::default()).as_bytes()).unwrap();
    bench.nav.tab = Tab::Files;
    go_to(&mut bench, dirs::APP);
    bench
}

fn go_to(bench: &mut Bench, folder: &str) {
    bench.nav.files.open_folder(folder.to_string());
    pump(bench);
}

/// Every file of the card that holds the password.
fn told(sd: &dyn Fs) -> Vec<String> {
    let (mut found, mut folders) = (Vec::new(), vec!["/".to_string()]);
    while let Some(folder) = folders.pop() {
        let mut files = Vec::new();
        sd.list(&folder, &mut |entry| {
            let path = paths::join(&folder, &entry.name);
            if entry.is_folder {
                folders.push(path);
            } else {
                files.push(path);
            }
            true
        })
        .unwrap();
        let is_told = |path: &String| String::from_utf8_lossy(&sd.read_all(path).unwrap()).contains(PASSWORD);
        found.extend(files.into_iter().filter(is_told));
    }
    found
}

/// Whether the refusal on screen names the settings file.
fn is_said(bench: &Bench) -> bool {
    is_refused(bench, Failure::SettingsUnreadable)
}

/// Whether the refusal on screen gives `why`.
fn is_refused(bench: &Bench, why: Failure) -> bool {
    let cause = why.message(crate::language::current());
    bench.app.refusals.take_toast().is_some_and(|toast| format!("{toast:?}").contains(cause))
}

#[test]
fn a_folder_with_a_paused_upload_keeps_its_name() {
    use server::state::UploadTag;

    let mut bench = Bench::new("rename-paused", Some(&answered()));
    bench.app.sd.mkdirs("/movies/new").unwrap();
    bench.app.sd.write_all("/movies/new/.a.bin.part", b"half").unwrap();
    let peer = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
    let claim = bench.app.state.claim("/movies/new/a.bin", None, false).unwrap();
    claim.hold_part(100, peer, UploadTag::Chosen("tok".into()), Some("/movies/new/.a.bin.part".into()));
    drop(claim);
    bench.nav.tab = Tab::Files;
    go_to(&mut bench, "/movies");
    assert!(matches!(choose(&mut bench, "new", Action::Rename), Flow::Type(_)));
    bench.nav.typed(&bench.app, Some("old".into()));
    pump(&mut bench);
    assert!(is_refused(&bench, Failure::UploadRunning));
    assert!(bench.app.sd.stat("/movies/new/.a.bin.part").is_ok() && bench.app.sd.stat("/movies/old").is_err());
}

#[test]
fn files_neither_copies_moves_nor_renames_the_settings_file_or_its_folders() {
    let mut bench = holding("settings-stay");
    let (app_folder, parent) = (paths::name(dirs::APP), paths::parent(dirs::APP));
    let cases = [(dirs::APP, paths::name(SETTINGS_FILE)), (parent, app_folder), ("/", paths::name(parent))];
    for (folder, name) in cases {
        for action in [Action::Copy, Action::Move, Action::Rename] {
            go_to(&mut bench, folder);
            choose(&mut bench, name, action);
            assert!(is_said(&bench), "{action:?} of {name}");
            assert!(bench.nav.files.manager.clipboard.is_none() && bench.nav.files.manager.typing.is_none());
            // Nothing is left for another person to finish.
            go_to(&mut bench, "/out");
            bench.press(Key::X);
            bench.press(Key::B);
            assert_eq!(told(bench.app.sd.as_ref()), [SETTINGS_FILE], "{action:?} of {name}");
        }
    }
}

#[test]
fn a_change_made_elsewhere_takes_no_settings_file_either() {
    let mut bench = holding("settings-floor");
    let sd = bench.app.sd.clone();
    let left = card::part_path(SETTINGS_FILE);
    let old = paths::join(&former::folder(former::IDS[0]), paths::name(SETTINGS_FILE));
    sd.mkdirs(paths::parent(&old)).unwrap();
    for path in [&left, &old] {
        sd.write_all(path, PASSWORD.as_bytes()).unwrap();
    }
    let before = told(sd.as_ref());
    assert_eq!(before.len(), 3);
    for source in [SETTINGS_FILE, &left, &old, &paths::parent(SETTINGS_FILE).to_uppercase()] {
        let (sources, target, on_clash) = (vec![source.to_string()], "/out".to_string(), OnClash::Rename);
        let changes = [
            Change::Copy { sources: sources.clone(), target: target.clone(), on_clash },
            Change::Move { sources, target, on_clash },
            Change::Rename { from: source.to_string(), to: "/out/a.txt".into() },
        ];
        for change in changes {
            let what = format!("{change:?}");
            assert!(bench.nav.files.start(&bench.app, change).is_none(), "{what}");
            pump(&mut bench);
            assert!(is_said(&bench), "{what}");
        }
    }
    let mut after = told(sd.as_ref());
    after.sort_unstable();
    let mut before = before;
    before.sort_unstable();
    assert_eq!(after, before);
    assert!(after.iter().all(|path| is_settings(path)), "no download sends them: {after:?}");
}

#[test]
fn files_neither_shows_a_list_of_links_nor_takes_it_elsewhere() {
    let mut bench = holding("links-stay");
    for file in [LAST_LINKS_FILE, STORES_FILE] {
        bench.app.sd.write_all(file, b"https://example.com/a.cia?token=kmtprvx").unwrap();
        for action in [Action::Copy, Action::Move, Action::Rename] {
            go_to(&mut bench, dirs::APP);
            choose(&mut bench, paths::name(file), action);
            let cause = Failure::LinksUnreadable.message(crate::language::current());
            assert!(bench.toast().is_some_and(|said| said.contains(cause)), "{action:?} of {file}");
            assert!(bench.nav.files.manager.clipboard.is_none() && bench.nav.files.manager.typing.is_none());
        }
        assert!(secret_at(file).is_some(), "no download sends it");
        choose(&mut bench, paths::name(file), Action::Edit);
        bench.press(Key::B);
        bench.press(Key::A);
        pump(&mut bench);
        let (top, _) = bench.screens();
        assert!(matches!(top.body, Top::Files(_)) && !format!("{top:?}").contains("kmtp"), "{file}: {top:?}");
    }
}

#[test]
fn a_settings_file_deleted_or_replaced_leaves_no_copy_to_undo() {
    let mut bench = holding("settings-gone");
    choose(&mut bench, paths::name(SETTINGS_FILE), Action::Delete);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(told(bench.app.sd.as_ref()).is_empty(), "deleted for good");
    let mut bench = holding("settings-over");
    let other = paths::join("/out", paths::name(SETTINGS_FILE));
    bench.app.sd.write_all(&other, b"port=8080\n").unwrap();
    let change = Change::Copy { sources: vec![other], target: dirs::APP.into(), on_clash: OnClash::Replace };
    assert!(bench.nav.files.start(&bench.app, change).is_none());
    pump(&mut bench);
    assert_eq!(bench.app.sd.read_all(SETTINGS_FILE).unwrap(), b"port=8080\n");
    assert!(told(bench.app.sd.as_ref()).is_empty(), "the old one is kept nowhere");
}

#[test]
fn other_files_of_the_apps_folder_are_still_copied() {
    let mut bench = holding("settings-beside");
    let log = paths::join(dirs::LOGS, "today.txt");
    bench.app.sd.mkdirs(dirs::LOGS).unwrap();
    bench.app.sd.write_all(&log, b"a line").unwrap();
    go_to(&mut bench, dirs::APP);
    choose(&mut bench, paths::name(dirs::LOGS), Action::Copy);
    go_to(&mut bench, "/out");
    assert!(bench.nav.files.paste_here(&bench.app).is_none());
    pump(&mut bench);
    assert_eq!(bench.app.sd.read_all("/out/logs/today.txt").unwrap(), b"a line");
}
