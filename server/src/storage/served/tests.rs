use std::path::PathBuf;

use super::*;
use crate::config::Settings;
use crate::host::HostFs;
use crate::storage::GameCardSlot;

fn open() -> Settings {
    Settings { is_debug: true, is_nand_on: true, ..Settings::default() }
}

/// SD card, writable NAND, a game card slot, the share.
struct Console {
    root: PathBuf,
    state: Arc<State>,
    served: Served,
    slot: GameCardSlot,
}

fn console(name: &str) -> Console {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/served-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    let files =
        [("sd", "card.txt"), ("sd/!ctrnand", "decoy.txt"), ("ctr/rw", "key"), ("twl/sys", "log"), ("cart", "a.sav")];
    for (part, file) in files {
        std::fs::create_dir_all(root.join(part)).unwrap();
        std::fs::write(root.join(part).join(file), part.as_bytes()).unwrap();
    }
    let host =
        |part: &str, storage: Storage| -> Arc<dyn Fs> { Arc::new(HostFs::new(root.join(part)).unwrap().on(storage)) };
    let slot = GameCardSlot::default();
    let storages = Storages::new(host("sd", Storage::Sd))
        .with_nand(Some(host("ctr", Storage::CtrNand)), Some(host("twl", Storage::TwlNand)))
        .with_game_card(slot.clone())
        .with_nand_writes();
    slot.set(Some(host("cart", Storage::GameCard)));
    let state = State::new(open());
    Console { root, served: Served::new(Arc::new(storages), state.clone()), state, slot }
}

fn kind<T>(result: io::Result<T>) -> io::ErrorKind {
    result.err().map_or(io::ErrorKind::Other, |error| error.kind())
}

fn names(served: &Served, path: &str) -> Vec<String> {
    let mut found = Vec::new();
    served
        .list(path, &mut |entry| {
            found.push(entry.name);
            true
        })
        .unwrap();
    found.sort();
    found
}

#[test]
fn reads_the_game_card_while_inserted_and_never_changes_it() {
    let Console { root, state, served, slot } = console("game-card");
    state.set_settings(Settings { is_nand_on: false, ..open() });
    assert_eq!(served.stat("/!card").unwrap().name, "!card");
    assert_eq!(names(&served, "/!card"), ["a.sav"]);
    assert_eq!(served.open("/!card/a.sav").unwrap().size(), 4);
    let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
    assert_eq!(refused(served.remove_file("/!card/a.sav")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(served.mkdir("/!card/new")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(served.rename("/!card/a.sav", "/a.sav")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(served.rename("/card.txt", "/!card/card.txt")), Some(Failure::GameCardReadOnly));
    assert_eq!(
        served.create("/!card/b.sav", None).err().and_then(|error| Failure::carried(&error)),
        Some(Failure::GameCardReadOnly)
    );
    assert_eq!(kind(served.stat("/:gamecard/a.sav")), io::ErrorKind::InvalidInput);
    assert!(root.join("cart/a.sav").exists() && root.join("sd/card.txt").exists());
    slot.set(None);
    for path in ["/!card", "/!card/a.sav"] {
        assert_eq!(kind(served.stat(path)), io::ErrorKind::NotFound, "{path}");
        assert_eq!(kind(served.open(path)), io::ErrorKind::NotFound, "{path}");
    }
}

#[test]
fn reads_nand_under_its_folder_and_never_writes_it() {
    let Console { root, served, .. } = console("open");
    assert_eq!(served.stat("/!ctrnand").unwrap().name, "!ctrnand");
    assert_eq!(served.stat("/!ctrnand/rw/key").unwrap().size, 6);
    assert_eq!(names(&served, "/!twlnand/sys"), ["log"]);
    assert_eq!(served.open("/!twlnand/sys/log").unwrap().size(), 7);
    let denied = io::ErrorKind::PermissionDenied;
    assert_eq!(kind(served.create("/!ctrnand/new", None)), denied);
    assert_eq!(kind(served.append("/!ctrnand/rw/key", None)), denied);
    assert_eq!(kind(served.mkdir("/!twlnand/made")), denied);
    assert_eq!(kind(served.remove_file("/!ctrnand/rw/key")), denied);
    assert_eq!(kind(served.remove_dir("/!twlnand/sys")), denied);
    assert_eq!(kind(served.rename("/!ctrnand/rw/key", "/key")), denied);
    assert_eq!(kind(served.rename("/card.txt", "/!twlnand/card.txt")), denied);
    for path in ["/:ctrnand/rw/key", "/:twlnand", "/a:b", "/!ctrnand/../x"] {
        assert_eq!(kind(served.stat(path)), io::ErrorKind::InvalidInput, "{path}");
        assert_eq!(kind(served.open(path)), io::ErrorKind::InvalidInput, "{path}");
    }
    assert!(root.join("ctr/rw/key").exists() && root.join("twl/sys/log").exists());
    assert!(!root.join("twl/made").exists() && !root.join("twl/card.txt").exists());
    served.mkdir("/made").unwrap();
    served.rename("/card.txt", "/made/card.txt").unwrap();
    assert!(root.join("sd/made/card.txt").exists());
}

#[test]
fn reads_the_app_files_but_settings_and_never_changes_them() {
    let Console { root, served, .. } = console("kept");
    std::fs::create_dir_all(root.join("sd/3ds/kgb")).unwrap();
    std::fs::write(root.join("sd/3ds/kgb/settings.ini"), b"debug=on").unwrap();
    std::fs::write(root.join("sd/3ds/kgb/net-v1"), b"ok").unwrap();
    assert_eq!(served.stat("/3ds/kgb/settings.ini").unwrap().size, 8);
    assert!(names(&served, "/3ds/kgb").iter().any(|name| name == "settings.ini"));
    assert_eq!(served.open("/3ds/kgb/net-v1").unwrap().size(), 2);
    let denied = io::ErrorKind::PermissionDenied;
    assert_eq!(kind(served.open("/3ds/kgb/settings.ini")), denied);
    assert_eq!(kind(served.open("/3DS/KGB/Settings.INI")), denied);
    assert_eq!(kind(served.create("/3DS/kgb/Settings.ini", None)), denied);
    assert_eq!(kind(served.append("/3ds/kgb/settings.ini", None)), denied);
    assert_eq!(kind(served.create("/3ds/kgb/resume", None)), denied);
    assert_eq!(kind(served.mkdir("/3ds/kgb/net-v1")), denied);
    assert_eq!(kind(served.remove_file("/3ds/kgb/settings.ini")), denied);
    assert_eq!(kind(served.remove_dir("/3ds")), denied);
    assert_eq!(kind(served.remove_dir("/")), denied);
    assert_eq!(kind(served.rename("/3ds/kgb", "/moved")), denied);
    assert_eq!(kind(served.rename("/card.txt", "/3ds/kgb/settings.ini")), denied);
    assert_eq!(std::fs::read(root.join("sd/3ds/kgb/settings.ini")).unwrap(), b"debug=on");
    assert!(!root.join("sd/3ds/kgb/resume").exists() && !root.join("sd/moved").exists());
    served.create("/3ds/kgb/notes.txt", None).unwrap().finish().unwrap();
    served.remove_file("/3ds/kgb/notes.txt").unwrap();
}

#[test]
fn closed_nand_is_not_found_and_the_card_keeps_its_names() {
    let Console { root, state, served, .. } = console("closed");
    state.set_settings(Settings { is_nand_on: false, ..open() });
    let missing = io::ErrorKind::NotFound;
    for path in ["/!ctrnand", "/!ctrnand/decoy.txt", "/!ctrnand/rw/key", "/!twlnand/sys"] {
        assert_eq!(kind(served.stat(path)), missing, "{path}");
        assert_eq!(kind(served.list(path, &mut |_| true)), missing, "{path}");
        assert_eq!(kind(served.open(path)), missing, "{path}");
        assert_eq!(kind(served.remove_file(path)), missing, "{path}");
        assert_eq!(kind(served.mkdir(path)), missing, "{path}");
    }
    assert!(root.join("sd/!ctrnand/decoy.txt").exists());
    let card = Served::new(Arc::new(Storages::new(Arc::new(HostFs::new(root.join("sd")).unwrap()))), state);
    card.state.set_settings(open());
    assert_eq!(kind(card.stat("/!ctrnand/decoy.txt")), missing);
    assert_eq!(names(&card, "/"), ["!ctrnand", "card.txt"]);
    // Free space moves while other work writes; totals hold.
    assert_eq!(card.space().unwrap().total, served.space().unwrap().total);
}

#[test]
fn the_undo_space_is_neither_listed_read_nor_changed() {
    let Console { root, served, .. } = console("undo");
    std::fs::create_dir_all(root.join("sd/3ds/kgb/undo/4")).unwrap();
    std::fs::write(root.join("sd/3ds/kgb/undo/4/0"), b"private").unwrap();
    std::fs::write(root.join("sd/3ds/kgb/notes.txt"), b"notes").unwrap();
    assert_eq!(paths::join(dirs::APP, UNDO_NAME), dirs::UNDO);
    assert_eq!(names(&served, "/3ds/kgb"), ["notes.txt"]);
    assert_eq!(names(&served, "/3DS/KGB"), ["notes.txt"]);
    for path in ["/3ds/kgb/undo", "/3DS/KGB/Undo/4", "/3ds/kgb/undo/4/0"] {
        assert_eq!(kind(served.stat(path)), io::ErrorKind::NotFound, "{path}");
        assert_eq!(kind(served.open(path)), io::ErrorKind::NotFound, "{path}");
        assert_eq!(kind(served.list(path, &mut |_| true)), io::ErrorKind::NotFound, "{path}");
    }
    let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
    assert_eq!(refused(served.remove_dir("/3ds/kgb/undo")), Some(Failure::UndoPrivate));
    assert_eq!(refused(served.mkdir("/3ds/kgb/undo/5")), Some(Failure::UndoPrivate));
    assert_eq!(refused(served.rename("/card.txt", "/3ds/kgb/undo/card.txt")), Some(Failure::UndoPrivate));
    assert_eq!(refused(served.rename("/3ds/kgb/undo/4/0", "/stolen")), Some(Failure::UndoPrivate));
    let created = served.create("/3ds/kgb/undo/new", None).err().and_then(|error| Failure::carried(&error));
    assert_eq!(created, Some(Failure::UndoPrivate));
    assert!(root.join("sd/3ds/kgb/undo/4/0").exists() && root.join("sd/card.txt").exists());
}

#[test]
fn shares_save_data_read_only_and_copies_it_out() {
    use crate::storage::saves::Saves;
    use crate::storage::saves::tests::{GAME, Shelf, game};
    let shelf = Arc::new(Shelf::new("served", vec![game(GAME, "Skyglider Resort")]));
    shelf.fill(GAME, &[("save.bin", b"save"), ("extra/b.bin", b"b")]);
    let Console { root, state, .. } = console("saves");
    let sd: Arc<dyn Fs> = Arc::new(HostFs::new(root.join("sd")).unwrap());
    let storages = Storages::new(sd.clone()).with_saves(Arc::new(Saves::new(shelf.clone()))).with_nand_writes();
    let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
    assert!(storages.has(Storage::Saves) && storages.reaches("/:saves/Skyglider Resort"));
    assert_eq!(refused(storages.remove_file("/:saves/Skyglider Resort/save.bin")), Some(Failure::SavesReadOnly));
    let served = Served::new(Arc::new(storages), state.clone());
    assert_eq!(served.stat("/!saves").unwrap().name, "!saves");
    assert_eq!(names(&served, "/!saves"), ["Skyglider Resort"]);
    assert_eq!(served.open("/!saves/Skyglider Resort/save.bin").unwrap().size(), 4);
    let file = "/!saves/Skyglider Resort/save.bin";
    assert_eq!(refused(served.remove_file(file)), Some(Failure::SavesReadOnly));
    assert_eq!(refused(served.remove_dir("/!saves/Skyglider Resort/extra")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(served.mkdir("/!saves/Skyglider Resort/new")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(served.rename(file, "/save.bin")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(served.rename("/card.txt", "/!saves/Skyglider Resort/card.txt")), Some(Failure::SavesReadOnly));
    assert_eq!(
        served.create(file, None).err().and_then(|error| Failure::carried(&error)),
        Some(Failure::SavesReadOnly)
    );
    crate::files::copy(&served, None, "/!saves/Skyglider Resort", "/kept", None).unwrap();
    assert_eq!(std::fs::read(root.join("sd/kept/extra/b.bin")).unwrap(), b"b");
    assert_eq!(std::fs::read(shelf.save(GAME).join("save.bin")).unwrap(), b"save");
    assert!(!shelf.save(GAME).join("new").exists() && !shelf.save(GAME).join("card.txt").exists());
    let bare = Storages::new(sd);
    assert!(!bare.has(Storage::Saves) && !bare.reaches("/:saves"));
    let bare = Served::new(Arc::new(bare), state);
    assert_eq!(kind(bare.stat("/!saves")), io::ErrorKind::NotFound);
}

#[test]
fn nand_reads_end_with_the_sign_ins_they_began_under_and_card_reads_go_on() {
    let Console { state, served, .. } = console("era");
    let served = served.within(state.era());
    let is_cancelled = |error: io::Error| Failure::carried(&error) == Some(Failure::Cancelled);
    let (mut inside, mut card) = (served.open("/!ctrnand/rw/key").unwrap(), served.open("/card.txt").unwrap());
    assert_eq!((names(&served, "/!ctrnand"), inside.read_at(0, &mut [0; 2]).unwrap()), (vec!["rw".into()], 2));
    state.sign_out_all();
    assert!(is_cancelled(inside.read_at(0, &mut [0; 2]).unwrap_err()));
    assert!(served.list("/!ctrnand/rw", &mut |_| true).is_err_and(is_cancelled), "a walk goes no deeper");
    assert!(served.open("/!twlnand/sys/log").err().is_some_and(is_cancelled));
    assert!(served.stat("/!ctrnand/rw/key").is_err_and(is_cancelled));
    assert_eq!(card.read_at(0, &mut [0; 2]).unwrap(), 2);
    let again = served.within(state.era());
    assert_eq!(names(&again, "/!ctrnand/rw"), ["key"], "signed in again");
}
