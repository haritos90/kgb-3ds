//! The kept list of part files, and its clearing.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::card::dirs;
use crate::config::Settings;
use crate::files::tripwire::{Act, Moment, Op, Snag};
use crate::host::HostFs;
use crate::state::{UploadAsk, UploadTag};
use crate::storage::{holds_kept, is_kept};

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

fn console(name: &str) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/parts-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    let fs = HostFs::new(&root).unwrap();
    card::ensure_dirs(&fs, dirs::APP).unwrap();
    card::ensure_dirs(&fs, "/roms").unwrap();
    (root, fs, State::new(Settings::default()))
}

fn plant(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    let mut file = fs.create(path, Some(bytes.len() as u64)).unwrap();
    file.write(bytes).unwrap();
    file.finish().unwrap();
}

fn text(fs: &dyn Fs, path: &str) -> Option<String> {
    card::metadata(fs, path).unwrap()?;
    Some(String::from_utf8_lossy(&card::read_capped(fs, path, 1 << 20).unwrap()).into_owned())
}

fn lines(state: &State) -> Vec<String> {
    let locale = lang::Language::DEFAULT.locale();
    state.with_log_since(0, |fresh| fresh.lines.map(|line| line.text(locale)).collect())
}

#[test]
fn a_start_removes_the_listed_parts_and_nothing_else() {
    let (_, fs, state) = console("start");
    for name in [".game.3ds.kgb-part", "game.3ds", ".other.kgb-part", ".notes.txt.kgb-part"] {
        plant(&fs, &format!("/roms/{name}"), b"bytes");
    }
    card::ensure_dirs(&fs, "/roms/.folder.kgb-part").unwrap();
    plant(&fs, PARTS_FILE, b"part /roms/game.3ds\npart /roms/gone.3ds\npart /roms/folder\npart /lost/game.3ds\n");

    state.sweep_parts(&fs);

    let mut left = Vec::new();
    fs.list("/roms", &mut |entry| {
        left.push(entry.name);
        true
    })
    .unwrap();
    left.sort();
    assert_eq!(left, [".folder.kgb-part", ".notes.txt.kgb-part", ".other.kgb-part", "game.3ds"]);
    assert_eq!(text(&fs, PARTS_FILE), None);
    assert!(lines(&state).is_empty(), "{:?}", lines(&state));
}

#[test]
fn a_part_that_an_older_version_listed_goes_by_its_old_name() {
    let (_, fs, state) = console("older");
    for name in [".old.3ds.part", ".old.3ds.kgb-part", ".new.3ds.part", ".new.3ds.kgb-part"] {
        plant(&fs, &format!("/roms/{name}"), b"bytes");
    }
    plant(&fs, PARTS_FILE, b"/roms/old.3ds\npart /roms/new.3ds\n");
    state.sweep_parts(&fs);
    let is_there = |name| text(&fs, name).is_some();
    assert!(!is_there("/roms/.old.3ds.part") && is_there("/roms/.old.3ds.kgb-part"));
    assert!(is_there("/roms/.new.3ds.part") && !is_there("/roms/.new.3ds.kgb-part"));
    assert_eq!(text(&fs, PARTS_FILE), None);
}

#[test]
fn a_start_removes_the_unfinished_copies_of_a_listed_folder_alone() {
    let (_, fs, state) = console("copies");
    let long = card::spare_path(&format!("/roms/{}.3ds", "x".repeat(250)));
    for path in ["/roms/.game.3ds.kgb-copy", &long, "/roms/game.kgb-copy", "/.game.3ds.kgb-copy"] {
        plant(&fs, path, b"bytes");
    }
    card::ensure_dirs(&fs, "/roms/.pack.kgb-copy/docs").unwrap();
    plant(&fs, PARTS_FILE, b"part /roms/game.3ds\ncopies /roms\ncopies /gone\n");

    state.sweep_parts(&fs);

    let mut left = Vec::new();
    fs.list("/roms", &mut |entry| {
        left.push(entry.name);
        true
    })
    .unwrap();
    assert_eq!(left, ["game.kgb-copy"]);
    assert!(text(&fs, "/.game.3ds.kgb-copy").is_some());
    assert_eq!(text(&fs, PARTS_FILE), None);
    assert!(lines(&state).is_empty(), "{:?}", lines(&state));
}

#[test]
fn a_folder_is_listed_once_for_all_its_copies() {
    let (_, fs, state) = console("copying");
    plant(&fs, PARTS_FILE, b"copies /roms\n");
    let first = state.copies_in(&fs, "/");
    let second = state.copies_in(&fs, "/");
    assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("copies /roms\ncopies /\n"));
    plant(&fs, "/.game.3ds.kgb-copy", b"bytes");
    // A start leaves the folders that jobs copy into.
    state.sweep_parts(&fs);
    assert!(text(&fs, "/.game.3ds.kgb-copy").is_some());
    first.end(true);
    second.end(false);
    assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("copies /roms\ncopies /\n"));

    State::new(Settings::default()).sweep_parts(&fs);
    assert_eq!((text(&fs, "/.game.3ds.kgb-copy"), text(&fs, PARTS_FILE)), (None, None));
    let state = State::new(Settings::default());
    state.copies_in(&fs, "/roms").end(true);
    state.copies_in(&fs, "/:ctrnand/title").end(false);
    assert_eq!(text(&fs, PARTS_FILE), None);
}

#[test]
fn a_part_that_would_not_go_is_tried_again_at_the_next_start() {
    let (_, inner, state) = console("stuck");
    plant(&inner, "/roms/.game.3ds.kgb-part", b"bytes");
    plant(&inner, PARTS_FILE, b"part /roms/game.3ds\n");
    let stuck: Moment = Box::new(|op| (op == Op::Remove("/roms/.game.3ds.kgb-part")).then_some(Act::Fail));
    let snag = Snag { inner, state: state.clone(), at: stuck };
    state.sweep_parts(&snag);
    assert!(
        lines(&state).iter().any(|line| line.starts_with("REMOVE /roms/.game.3ds.kgb-part: ")),
        "{:?}",
        lines(&state)
    );
    assert_eq!(text(&snag.inner, PARTS_FILE).as_deref(), Some("part /roms/game.3ds\n"));

    State::new(Settings::default()).sweep_parts(&snag.inner);
    assert_eq!((text(&snag.inner, "/roms/.game.3ds.kgb-part"), text(&snag.inner, PARTS_FILE)), (None, None));
}

#[test]
fn a_start_leaves_the_parts_of_this_run_to_their_uploads() {
    let (_, fs, state) = console("live");
    for name in ["old", "paused", "running"] {
        plant(&fs, &format!("/roms/.{name}.kgb-part"), b"bytes");
    }
    plant(&fs, PARTS_FILE, b"part /roms/old\n");
    // Both came before the start's own work.
    let ask = UploadAsk::Start { peer: PEER, token: Some("tok"), is_ranged: true };
    let paused = state.claim_upload("/roms/paused", None, ask, String::new).unwrap();
    paused.claim.list_part(&fs);
    paused.claim.hold_part(12, PEER, UploadTag::Chosen("tok".into()), Some("/roms/.paused.kgb-part".into()));
    drop(paused);
    let running = state.claim("/roms/running", None, false).unwrap();
    running.list_part(&fs);
    assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("part /roms/old\npart /roms/paused\npart /roms/running\n"));

    state.sweep_parts(&fs);

    assert_eq!(text(&fs, "/roms/.old.kgb-part"), None);
    for part in ["/roms/.paused.kgb-part", "/roms/.running.kgb-part"] {
        assert!(text(&fs, part).is_some(), "{part}");
    }
}

#[test]
fn the_list_is_written_as_a_part_appears_and_goes_with_the_last() {
    let (_, inner, state) = console("writes");
    let writes = Arc::new(AtomicUsize::new(0));
    let counted = writes.clone();
    let count: Moment = Box::new(move |op| {
        if op == Op::Create(&card::part_path(PARTS_FILE)) {
            counted.fetch_add(1, Ordering::Relaxed);
        }
        None
    });
    let fs = Snag { inner, state: state.clone(), at: count };
    let first = state.claim("/roms/first", None, false).unwrap();
    let second = state.claim("/roms/second", None, false).unwrap();
    first.list_part(&fs);
    first.list_part(&fs);
    assert_eq!(writes.load(Ordering::Relaxed), 1, "a part listed already is written again");
    second.list_part(&fs);
    assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("part /roms/first\npart /roms/second\n"));
    first.unlist_part(&fs);
    assert_eq!(writes.load(Ordering::Relaxed), 2);
    first.list_part(&fs);
    assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("part /roms/second\npart /roms/first\n"));
    first.unlist_part(&fs);
    second.unlist_part(&fs);
    assert_eq!((text(&fs, PARTS_FILE), writes.load(Ordering::Relaxed)), (None, 3));
}

#[test]
fn a_list_that_does_not_read_is_set_aside_and_removes_nothing() {
    let long = "part /roms/game.3ds\n".repeat(5000);
    let undo = format!("part /roms/game.3ds\n{}/4/0\n", dirs::UNDO);
    let damaged: [&[u8]; 8] = [
        b"",
        b"part /roms/game.3ds",
        b"part /roms/game.3ds\n\0\0\0\0",
        b"part /roms/game.3ds\npart /roms/\xff\n",
        b"part /roms/game.3ds\n/roms/..part /roms/game.3ds\n",
        b"part /roms/game.3ds\n/:ctrnand/title\n",
        undo.as_bytes(),
        long.as_bytes(),
    ];
    for (at, bytes) in damaged.into_iter().enumerate() {
        let (root, fs, state) = console(&format!("damaged-{at}"));
        plant(&fs, "/roms/.game.3ds.kgb-part", b"bytes");
        plant(&fs, PARTS_FILE, bytes);
        plant(&fs, BAD_FILE, b"an older one");

        state.sweep_parts(&fs);

        assert!(text(&fs, "/roms/.game.3ds.kgb-part").is_some(), "{at}");
        assert_eq!(std::fs::read(root.join("3ds/kgb/parts-v1.bad")).unwrap(), bytes, "{at}");
        let told = lines(&state);
        assert!(told.len() == 2 && told[0].starts_with("LIST /3ds/kgb/parts-v1: "), "{at}: {told:?}");
        // The next upload starts a list of its own.
        state.claim("/roms/new", None, false).unwrap().list_part(&fs);
        assert_eq!(text(&fs, PARTS_FILE).as_deref(), Some("part /roms/new\n"), "{at}");
    }
}

#[test]
fn a_list_cut_between_its_two_renames_is_read_from_the_old_one() {
    let (_, fs, state) = console("cut");
    plant(&fs, "/roms/.game.3ds.kgb-part", b"bytes");
    plant(&fs, &card::aside_path(PARTS_FILE), b"part /roms/game.3ds\n");
    plant(&fs, &card::part_path(PARTS_FILE), b"part /roms/ga");
    state.sweep_parts(&fs);
    assert_eq!((text(&fs, "/roms/.game.3ds.kgb-part"), text(&fs, PARTS_FILE)), (None, None));
}

#[test]
fn a_list_that_cannot_be_written_stops_no_upload() {
    let (_, inner, state) = console("unwritten");
    let refused: Moment = Box::new(|op| matches!(op, Op::Create(_)).then_some(Act::Fail));
    let fs = Snag { inner, state: state.clone(), at: refused };
    let claim = state.claim("/roms/game.3ds", None, false).unwrap();
    claim.list_part(&fs);
    assert!(lines(&state).iter().any(|line| line.starts_with("CREATE /3ds/kgb/parts-v1: ")), "{:?}", lines(&state));
    assert!(claim.drop_part(&fs, &fs, "/roms/.game.3ds.kgb-part").is_ok());
}

#[test]
fn a_long_name_leaves_a_part_that_the_start_finds() {
    let (_, fs, state) = console("long");
    let target = format!("/roms/{}.3ds", "x".repeat(250));
    let part = Wrap::Upload.around(&target);
    assert!(card::is_digest(part.trim_start_matches("/roms/.").trim_end_matches(".kgb-part")), "{part}");
    plant(&fs, &part, b"bytes");
    plant(&fs, PARTS_FILE, format!("part {target}\n").as_bytes());
    state.sweep_parts(&fs);
    assert_eq!(text(&fs, &part), None);
}

#[test]
fn a_package_upload_lists_nothing() {
    let (_, fs, state) = console("package");
    let claim = state.claim("install/Game.cia", None, false).unwrap();
    claim.list_part(&fs);
    assert_eq!(text(&fs, PARTS_FILE), None);
}

#[test]
fn no_page_changes_the_list() {
    for path in [PARTS_FILE, "/3DS/Kgb/PARTS-V1", "/3ds/kgb/parts-v1.part", "/3ds/kgb/.parts-v1.kgb-old"] {
        assert!(is_kept(path) && holds_kept(path), "{path}");
    }
}
