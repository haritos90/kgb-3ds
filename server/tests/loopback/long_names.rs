//! 255-unit names, Latin or not, on every writing path.

use std::sync::Arc;

use server::card::{self, Wrap};
use server::config::{Settings, UndoSpace};
use server::files::{Job, begin, run_as};
use server::host::HostSystem;
use server::paths;
use server::platform::{Fs, Space};
use server::state::{Finished, Job as StateJob, Kind, Reach, Subject};
use server::storage::OnClash;

use crate::fixture::{Fixture, Response, cia, cluster, clusters, held, interrupted, ranged, received, wait_until};

/// Latin, a cased script, and CJK of three bytes each.
const LETTERS: [char; 3] = ['x', '\u{436}', '\u{6f22}'];
/// The longest whole path a short-path card takes.
const SHORT_PATH_UNITS: usize = 40;

/// A name of 255 units of `letter` ending in `extension`.
fn long(letter: char, extension: &str) -> String {
    format!("{}{extension}", String::from(letter).repeat(paths::MAX_NAME_UNITS - paths::units(extension)))
}

fn settings(undo_space: UndoSpace) -> Settings {
    Settings { undo_space, is_pin_enabled: false, ..Settings::default() }
}

/// A server whose card holds names as the console's does.
fn console(undo_space: UndoSpace) -> Fixture {
    Fixture::over(&settings(undo_space), HostSystem::default(), None, |fs| Arc::new(fs.with_card_names()))
}

/// A server whose card holds names without a whole-path limit.
fn deep_console(undo_space: UndoSpace) -> Fixture {
    Fixture::over(&settings(undo_space), HostSystem::default(), None, |fs| {
        Arc::new(fs.with_card_names().without_path_limit())
    })
}

/// Without and with the undo space.
fn undo_spaces() -> [UndoSpace; 2] {
    [UndoSpace::OFF, Settings::default().undo_space]
}

/// `path` as a request names it.
fn target(path: &str) -> String {
    paths::href(path, false).to_string()
}

/// A `Destination` header for `path`.
fn onto(path: &str) -> [(&'static str, String); 1] {
    [("Destination", target(path))]
}

fn call(fixture: &Fixture, method: &str, path: &str, headers: &[(&str, String)], body: &[u8]) -> u16 {
    let headers: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
    let answer = fixture.call(method, &target(path), &headers, body);
    assert!(answer.status < 500, "{method} {path}: {} {}", answer.status, answer.text());
    answer.status
}

/// The names in `folder`, sorted.
fn names(fixture: &Fixture, folder: &str) -> Vec<String> {
    let mut found = Vec::new();
    fixture
        .storages
        .list(folder, &mut |entry| {
            found.push(entry.name);
            true
        })
        .unwrap();
    found.sort();
    found
}

fn read(fixture: &Fixture, path: &str) -> Vec<u8> {
    card::read_capped(fixture.storages.as_ref(), path, 1024).unwrap()
}

fn write(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    let mut file = fs.create(path, None).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

#[test]
fn a_long_name_uploads_whole_and_in_ranges_and_leaves_no_part() {
    let all = b"0123456789ab";
    for undo_space in undo_spaces() {
        let fixture = console(undo_space);
        assert_eq!(call(&fixture, "MKCOL", "/d", &[], b""), 201);
        let mut landed = Vec::new();
        for letter in LETTERS {
            let [whole, ranges] = [long(letter, ".bin"), long(letter, "")].map(|name| paths::join("/d", &name));
            assert_eq!(
                (call(&fixture, "PUT", &whole, &[], b"one"), call(&fixture, "PUT", &whole, &[], b"two")),
                (201, 204)
            );
            for done in [201, 204] {
                assert_eq!(ranged(&fixture, &target(&ranges), all, 0, 4).status, 202);
                // Each range finds the part again by its name.
                assert_eq!(received(&fixture, &target(&ranges)), 4);
                assert_eq!(ranged(&fixture, &target(&ranges), all, 4, 8).status, 202);
                assert_eq!(ranged(&fixture, &target(&ranges), all, 8, 12).status, done);
            }
            assert_eq!((read(&fixture, &whole), read(&fixture, &ranges)), (b"two".to_vec(), all.to_vec()));
            landed.extend([whole, ranges].map(|path| paths::name(&path).to_string()));
        }
        landed.sort();
        assert_eq!(names(&fixture, "/d"), landed);
        let kept = server::undo::entries(fixture.storages.as_ref(), &fixture.state).unwrap();
        let stored: Vec<String> =
            kept.iter().flat_map(|entry| entry.items.iter().map(|item| entry.stored(item))).collect();
        assert_eq!(stored.len(), if undo_space == UndoSpace::OFF { 0 } else { 2 * LETTERS.len() });
        // The long names never enter the undo space's own.
        assert!(stored.iter().all(|path| path.split('/').all(|name| name.len() <= 10)), "{stored:?}");
    }
}

#[test]
fn a_part_of_a_long_name_that_no_upload_holds_stays() {
    let fixture = console(UndoSpace::OFF);
    let file = paths::join("/", &long(LETTERS[1], ".bin"));
    let part = Wrap::Upload.around(&file);
    write(fixture.storages.as_ref(), &part, &[0; 1000]);
    let is_left = || names(&fixture, "/").iter().any(|name| name == paths::name(&part));
    assert!(is_left());
    assert_eq!(received(&fixture, &format!("{}&size=1000", target(&file))), 0);
    assert!(is_left());
}

#[test]
fn the_transfers_name_a_running_uploads_part() {
    let fixture = console(UndoSpace::OFF);
    let path = paths::join("/", &long('x', ".bin"));
    let stalled = interrupted(&fixture, &target(&path), &[7; 4000], 0, 1000, false);
    wait_until(|| fixture.state.received_bytes() >= 1000);
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    let part = paths::name(&Wrap::Upload.around(&path)).to_string();
    assert!(listed.text().contains(&format!("\"part\":\"{part}\"")), "{}", listed.text());
    drop(stalled);
}

#[test]
fn transfers_name_a_part_for_uploads_only() {
    let fixture = console(UndoSpace::OFF);
    let download =
        fixture.state.begin(StateJob::new(Kind::Download, Subject::Path("/a.bin".into())), 100, Reach::Anywhere);
    let copy = fixture.state.begin(StateJob::new(Kind::Copy, Subject::Path("/b.bin".into())), 100, Reach::Anywhere);
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    assert_eq!(listed.status, 200);
    assert_eq!(listed.text().matches("\"part\":null").count(), 2, "{}", listed.text());
    assert!(!listed.text().contains("\"part\":\""), "{}", listed.text());
    drop((download, copy));
    let replace =
        fixture.state.begin(StateJob::new(Kind::Replace, Subject::Path("/c.bin".into())), 100, Reach::Anywhere);
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    assert!(listed.text().contains("\"part\":\".c.bin.kgb-part\""), "{}", listed.text());
    drop(replace);
}

#[test]
fn webdav_copies_moves_and_respells_of_a_long_name_leave_no_spare() {
    for undo_space in undo_spaces() {
        let fixture = deep_console(undo_space);
        let mut landed = Vec::new();
        for folder in ["/d", "/e"] {
            assert_eq!(call(&fixture, "MKCOL", folder, &[], b""), 201);
        }
        for letter in LETTERS {
            let (file, folder) = (long(letter, ".bin"), long(letter, ""));
            let [from, to] = ["/d", "/e"].map(|at| [paths::join(at, &file), paths::join(at, &folder)]);
            assert_eq!(call(&fixture, "PUT", &from[0], &[], b"one"), 201);
            assert_eq!(call(&fixture, "MKCOL", &from[1], &[], b""), 201);
            assert_eq!(call(&fixture, "PUT", &paths::join(&from[1], "in.txt"), &[], b"in"), 201);
            for (source, destination) in from.iter().zip(&to) {
                assert_eq!(call(&fixture, "COPY", source, &onto(destination), b""), 201);
                assert_eq!(call(&fixture, "COPY", source, &onto(destination), b""), 204);
            }
            let depth = [onto(&to[1])[0].clone(), ("Depth", "0".into())];
            assert_eq!(call(&fixture, "COPY", &from[1], &depth, b""), 204);
            assert!(names(&fixture, &to[1]).is_empty());
            for (source, destination) in from.iter().zip(&to) {
                assert_eq!(call(&fixture, "MOVE", source, &onto(destination), b""), 204);
            }
            let respelled = paths::join("/e", &file.to_uppercase());
            assert_eq!(call(&fixture, "MOVE", &to[0], &onto(&respelled), b""), 201);
            assert_eq!(read(&fixture, &respelled), b"one");
            assert_eq!(names(&fixture, &to[1]), ["in.txt"]);
            landed.extend([file.to_uppercase(), folder]);
        }
        landed.sort();
        assert_eq!((names(&fixture, "/d"), names(&fixture, "/e")), (Vec::new(), landed));
    }
}

#[test]
fn a_respell_logs_its_bounded_stepping_stone_before_it_renames() {
    let fixture = console(UndoSpace::OFF);
    let [short, long] = ["notes.txt".to_string(), long('x', ".bin")].map(|name| paths::join("/", &name));
    for path in [&short, &long] {
        write(fixture.storages.as_ref(), path, b"one");
        assert_eq!(call(&fixture, "MOVE", path, &onto(&path.to_uppercase()), b""), 201);
    }
    let logged = fixture.logged();
    let at = |line: String| logged.iter().position(|logged| *logged == line);
    let stone = at(format!("RENAME {long} by way of {}", Wrap::Respell.around(&long)));
    let moved = at(format!("MOVE {long} to {}", long.to_uppercase()));
    assert!(stone.is_some() && stone < moved, "{logged:?}");
    assert!(!logged.iter().any(|line| line.starts_with(&format!("RENAME {short}"))), "{logged:?}");
}

#[test]
fn console_copies_and_moves_of_a_long_name_leave_no_spare() {
    for undo_space in undo_spaces() {
        let fixture = deep_console(undo_space);
        let (fs, state) = (fixture.storages.as_ref(), &fixture.state);
        let mut landed = Vec::new();
        for folder in ["/d", "/e"] {
            fs.mkdir(folder).unwrap();
        }
        for letter in LETTERS {
            let sources = [long(letter, ".bin"), long(letter, "")].map(|name| paths::join("/d", &name));
            write(fs, &sources[0], b"one");
            fs.mkdir(&sources[1]).unwrap();
            write(fs, &paths::join(&sources[1], "in.txt"), b"in");
            for (job, on_clash) in
                [(Job::Copy, OnClash::Fail), (Job::Copy, OnClash::Replace), (Job::Move, OnClash::Replace)]
            {
                run_as(begin(state, job, &sources, Reach::Anywhere), fs, state, job, &sources, "/e", on_clash);
            }
            landed.extend(sources.map(|path| paths::name(&path).to_string()));
        }
        landed.sort();
        assert_eq!((names(&fixture, "/d"), names(&fixture, "/e")), (Vec::new(), landed.clone()));
        assert_eq!(read(&fixture, &paths::join("/e", &landed[0])), b"one");
        let logged = fixture.logged();
        assert!(logged.iter().all(|line| !line.contains(" not ")), "{logged:?}");
    }
}

#[test]
fn keep_both_numbers_a_long_name_within_the_cards_units() {
    let fixture = console(UndoSpace::OFF);
    let (fs, state) = (fixture.storages.as_ref(), &fixture.state);
    for folder in ["/d", "/e"] {
        fs.mkdir(folder).unwrap();
    }
    let mut sources: Vec<String> = Vec::new();
    for letter in LETTERS {
        let [file, folder] = [long(letter, ".bin"), long(letter, "")].map(|name| paths::join("/d", &name));
        write(fs, &file, b"one");
        fs.mkdir(&folder).unwrap();
        sources.extend([file, folder]);
    }
    // Alike until the cut, apart at the end.
    for last in ['a', 'b'] {
        let path = paths::join("/d", &format!("{}{last}.bin", "x".repeat(250)));
        write(fs, &path, b"one");
        sources.push(path);
    }
    for on_clash in [OnClash::Fail, OnClash::Rename, OnClash::Rename] {
        run_as(begin(state, Job::Copy, &sources, Reach::Anywhere), fs, state, Job::Copy, &sources, "/e", on_clash);
    }
    let landed = names(&fixture, "/e");
    assert_eq!(landed.len(), 3 * sources.len(), "{landed:?}");
    assert!(landed.iter().all(|name| paths::is_valid_name(name)), "{landed:?}");
    assert_eq!(landed.iter().filter(|name| name.contains(" (")).count(), 2 * sources.len(), "{landed:?}");
}

#[test]
fn a_long_package_name_spools_resumes_and_installs() {
    let fixture = console(UndoSpace::OFF);
    let all = cia(0x0004_0000_0007_7700, 100_000);
    let address = |name: &str| format!("/:api/install/{}", paths::percent_encode(name, b"-._~"));
    assert_eq!(ranged(&fixture, &address("first.cia"), &all, 0, 50_000).status, 202);
    for letter in LETTERS {
        let name = long(letter, ".cia");
        // Behind the first, it spools under a bounded name.
        assert_eq!(ranged(&fixture, &address(&name), &all, 0, 30_000).status, 202);
        assert_eq!(held(&fixture, &paths::percent_encode(&name, b"-._~").to_string()), 30_000);
        let queued = ranged(&fixture, &address(&name), &all, 30_000, all.len());
        assert!(queued.status == 202 && queued.text().contains("\"queued\":true"), "{}", queued.text());
    }
    assert_eq!(ranged(&fixture, &address("first.cia"), &all, 50_000, all.len()).status, 201);
    wait_until(|| !fixture.state.is_installing());
    assert_eq!(fixture.state.installs_ok(), 4);
    assert!(names(&fixture, "/3ds/kgb/queue").is_empty());
}

#[test]
fn a_path_too_long_for_its_spare_is_refused_before_anything_changes() {
    let fixture = Fixture::over(&settings(UndoSpace::OFF), HostSystem::default(), None, |fs| {
        Arc::new(fs.with_path_units(SHORT_PATH_UNITS))
    });
    let fs = fixture.storages.as_ref();
    // The path fits; no mark beside it does.
    let name = "n".repeat(SHORT_PATH_UNITS - "/d/".len());
    let [path, source] = ["/d", "/e"].map(|folder| paths::join(folder, &name));
    for folder in ["/d", "/e"] {
        fs.mkdir(folder).unwrap();
    }
    write(fs, &source, b"new");
    let refused = |method: &str, from: &str, headers: &[(&str, String)]| {
        let headers: Vec<(&str, &str)> = headers.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let answer = fixture.call(method, &target(from), &headers, b"new");
        assert!(answer.status == 400 && answer.text().starts_with("Path too long"), "{method}: {}", answer.text());
    };
    refused("PUT", &path, &[]);
    assert!(names(&fixture, "/d").is_empty());
    write(fs, &path, b"old");
    refused("PUT", &path, &[]);
    refused("PUT", &path, &[("Content-Range", "bytes 0-2/6".into())]);
    refused("COPY", &source, &onto(&path));
    refused("MOVE", &source, &onto(&path));
    assert_eq!((read(&fixture, &path), read(&fixture, &source)), (b"old".to_vec(), b"new".to_vec()));
    assert_eq!((names(&fixture, "/d"), names(&fixture, "/e")), (vec![name.clone()], vec![name]));
}

/// A card of short whole paths, with a folder `/d`.
fn short_paths(undo_space: UndoSpace, space: Option<Space>) -> Fixture {
    let fixture = Fixture::over(&settings(undo_space), HostSystem::default(), space, |fs| {
        Arc::new(fs.with_path_units(SHORT_PATH_UNITS))
    });
    fixture.storages.mkdir("/d").unwrap();
    fixture
}

/// A file that fits, but with no mark around it.
fn tight() -> String {
    paths::join("/d", &"n".repeat(SHORT_PATH_UNITS - ".kgb-old".len() - "/d/".len()))
}

fn is_too_long(answer: &Response) -> bool {
    answer.status == 400 && answer.text().starts_with("Path too long")
}

#[test]
fn an_upload_over_a_file_whose_helpers_cannot_exist_receives_nothing() {
    let fixture = short_paths(UndoSpace::OFF, None);
    let path = tight();
    write(fixture.storages.as_ref(), &path, b"old");
    let answer = fixture.call("PUT", &target(&path), &[], &vec![7; 50_000]);
    assert!(is_too_long(&answer), "{}", answer.text());
    let done: Vec<u64> = fixture
        .state
        .finished()
        .into_iter()
        .filter_map(|row| match row {
            Finished::Job(ended) if ended.job.path() == Some(path.as_str()) => Some(ended.done),
            _ => None,
        })
        .collect();
    assert_eq!(done, [0]);
    assert_eq!(read(&fixture, &path), b"old");
}

#[test]
fn a_refused_upload_frees_no_room_from_the_undo_space() {
    let fixture = short_paths(Settings::default().undo_space, Some(clusters(1)));
    for body in [b"one", b"two"] {
        assert!(call(&fixture, "PUT", "/d/a", &[], body) < 300);
    }
    let (fresh, over) = (paths::join("/d", &"n".repeat(SHORT_PATH_UNITS - "/d/".len())), tight());
    write(fixture.storages.as_ref(), &over, b"old");
    for path in [fresh, over] {
        let answer = fixture.call("PUT", &target(&path), &[], &vec![7; 2 * cluster() as usize]);
        assert!(is_too_long(&answer), "{path}: {}", answer.text());
        assert_eq!(server::undo::entries(fixture.storages.as_ref(), &fixture.state).unwrap().len(), 1);
    }
}

#[test]
fn default_path_limit_and_custom_long_error_propagate_over_http() {
    let fixture = console(UndoSpace::OFF);
    fixture.storages.mkdir("/dest").unwrap();
    let over = format!("/dest/{}", "n".repeat(paths::MAX_NAME_UNITS));
    assert!(paths::units(&over) > server::host::DEFAULT_PATH_UNITS);
    let answer = fixture.call("PUT", &target(&over), &[], b"data");
    assert!(is_too_long(&answer), "{}", answer.text());

    let custom = Fixture::over(&settings(UndoSpace::OFF), HostSystem::default(), None, |fs| {
        Arc::new(fs.with_path_units(SHORT_PATH_UNITS).with_long_error(std::io::ErrorKind::Other))
    });
    custom.storages.mkdir("/d").unwrap();
    let path = paths::join("/d", &"n".repeat(SHORT_PATH_UNITS - "/d/".len()));
    let failed = custom.call("PUT", &target(&path), &[], b"data");
    assert_eq!(failed.status, 500, "{}", failed.text());
}
