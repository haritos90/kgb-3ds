//! A page makes, replaces and removes no kept file.

use std::time::Instant;

use server::storage::{ASIDES_FILE, AUTORUN_FILE, RESUME_FILE, STORE_FILE, Unpack};
use ui::model::Touch;

use super::*;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::files::actions::position;
use crate::nav::files::edit::tests::{NOTE, TEXT, in_nand, listed};
use crate::nav::tests::{prompt, select};
use crate::period::CONFIRM_GUARD;

const OWN: &[u8] = b"port=5000\n";
const PLANTED: &[u8] = b"port=8080\n";
/// The CRC-32 of `PLANTED`.
const PLANTED_CRC: u32 = 0xac3e_b51e;

/// A ZIP whose one file, `name`, holds `PLANTED`.
fn archive(name: &str) -> Vec<u8> {
    let (length, size) = (u16::try_from(name.len()).unwrap(), u32::try_from(PLANTED.len()).unwrap());
    let sizes = [PLANTED_CRC, size, size].map(u32::to_le_bytes).concat();
    let mut zip = [b"PK\x03\x04\x14\0\0\0\0\0\0\0!\0", sizes.as_slice(), &length.to_le_bytes(), b"\0\0"].concat();
    zip.extend([name.as_bytes(), PLANTED].concat());
    let listed = u32::try_from(zip.len()).unwrap();
    zip.extend([b"PK\x01\x02\x14\x03\x14\0\0\0\0\0\0\0!\0", sizes.as_slice(), &length.to_le_bytes()].concat());
    zip.extend([[0; 16].as_slice(), name.as_bytes()].concat());
    let list_size = u32::try_from(zip.len()).unwrap() - listed;
    zip.extend(
        [b"PK\x05\x06\0\0\0\0\x01\0\x01\0", list_size.to_le_bytes().as_slice(), &listed.to_le_bytes(), b"\0\0"]
            .concat(),
    );
    zip
}

/// Files at `/in`, a prepared file of each name there.
fn planted(name: &str) -> Bench {
    let mut bench = listed(name);
    let sd = bench.app.sd.clone();
    ["/in", "/3ds/kgb"].into_iter().for_each(|folder| sd.mkdirs(folder).unwrap());
    for file in [SETTINGS_FILE, LAST_LINKS_FILE, STORES_FILE] {
        sd.write_all(&paths::join("/in", paths::name(file)), PLANTED).unwrap();
    }
    go_to(&mut bench, "/in");
    bench
}

/// `key` pressed and let go on a watching page.
fn from_page(bench: &mut Bench, key: Key) {
    let bit = Buttons::from(key);
    bench.keys(&Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page));
}

fn choose_from_page(bench: &mut Bench, action: Action) {
    from_page(bench, Key::X);
    let (none, row) = (Buttons::empty(), Some(Touch::Row(position(action))));
    bench.keys(&Keys::new(none, none, none, (none, 0), row).by(Source::Page));
}

/// Whether the console said the press stays there.
fn refused(bench: &Bench) -> bool {
    bench.app.refusals.take_toast().is_some_and(|raised| raised.toast == Toast::ConsoleOnly)
}

/// The bytes at `path`, if a file is there.
fn at(bench: &Bench, path: &str) -> Option<Vec<u8>> {
    bench.app.sd.stat(path).is_ok().then(|| bench.app.sd.read_all(path).unwrap())
}

#[test]
fn a_page_pastes_no_file_with_a_secret_where_none_is() {
    for action in [Action::Copy, Action::Move] {
        for file in [SETTINGS_FILE, LAST_LINKS_FILE, STORES_FILE] {
            let mut bench = planted("page-plants");
            let _ = bench.app.sd.remove_file(file);
            select(&mut bench, paths::name(file));
            choose_from_page(&mut bench, action);
            go_to(&mut bench, dirs::APP);
            choose_from_page(&mut bench, Action::Paste);
            assert!(refused(&bench), "{action:?} {file}");
            pump(&mut bench);
            assert_eq!(at(&bench, file), None, "{action:?} {file}");
            bench.press(Key::X);
            bench.tap(Touch::Row(position(Action::Paste)));
            pump(&mut bench);
            assert_eq!(at(&bench, file).as_deref(), Some(PLANTED), "the console may: {file}");
        }
    }
}

#[test]
fn a_page_cannot_answer_a_prompt_that_replaces_the_settings() {
    let mut bench = planted("page-replaces");
    let sd = bench.app.sd.clone();
    sd.write_all(SETTINGS_FILE, OWN).unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt"] {
        [dirs::APP, "/in"].into_iter().for_each(|folder| sd.write_all(&paths::join(folder, name), b"words").unwrap());
    }
    go_to(&mut bench, "/in");
    choose_from_page(&mut bench, Action::SelectAll);
    choose_from_page(&mut bench, Action::Copy);
    go_to(&mut bench, dirs::APP);
    choose_from_page(&mut bench, Action::Paste);
    let shown = prompt(&mut bench);
    assert!(shown.name.starts_with("settings.ini"), "the prompt names it first: {}", shown.name);
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    for key in [Key::Y, Key::X] {
        from_page(&mut bench, key);
        assert!(refused(&bench) && bench.nav.ask.is_some(), "{key:?}");
    }
    pump(&mut bench);
    assert_eq!(at(&bench, SETTINGS_FILE).as_deref(), Some(OWN));
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(at(&bench, SETTINGS_FILE).as_deref(), Some(PLANTED), "the console may");
}

#[test]
fn a_page_unpacks_no_kept_file() {
    let unpack = |bench: &mut Bench, is_page: bool| {
        let how = Unpack { is_into_folder: false, deletes_after: false };
        let change = Change::Extract { archive: "/3ds/kgb/pack.zip".into(), how };
        bench.nav.files.source = if is_page { Source::Page } else { Source::Console };
        assert!(bench.nav.files.start(&bench.app, change).is_none());
        pump(bench);
    };
    for file in [SETTINGS_FILE, STORE_FILE, AUTORUN_FILE, ASIDES_FILE] {
        let mut bench = planted("page-unpacks");
        bench.app.sd.write_all("/3ds/kgb/pack.zip", &archive(paths::name(file))).unwrap();
        let _ = bench.app.sd.remove_file(file);
        unpack(&mut bench, true);
        assert_eq!(at(&bench, file), None, "{file}");
        assert!(bench.logged().contains("settings change on the console"), "{file}: {}", bench.logged());
        unpack(&mut bench, false);
        assert_eq!(at(&bench, file).as_deref(), Some(PLANTED), "the console may: {file}");
    }
}

#[test]
fn a_page_pastes_nothing_over_a_kept_file_and_takes_none_away() {
    for file in [STORE_FILE, AUTORUN_FILE, RESUME_FILE, "/3ds/kgb/stores/shop.tsv"] {
        let mut bench = planted("page-kept");
        let sd = bench.app.sd.clone();
        let (folder, name) = (paths::parent(file), paths::name(file));
        [folder, "/out"].into_iter().for_each(|folder| sd.mkdirs(folder).unwrap());
        sd.write_all(&paths::join("/in", name), PLANTED).unwrap();
        go_to(&mut bench, "/in");
        select(&mut bench, name);
        choose_from_page(&mut bench, Action::Copy);
        go_to(&mut bench, folder);
        choose_from_page(&mut bench, Action::Paste);
        assert!(refused(&bench), "none there: {file}");
        pump(&mut bench);
        assert_eq!(at(&bench, file), None, "{file}");
        sd.write_all(file, OWN).unwrap();
        go_to(&mut bench, folder);
        choose_from_page(&mut bench, Action::Paste);
        bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
        from_page(&mut bench, Key::Y);
        assert!(refused(&bench) && bench.nav.ask.is_some(), "one there: {file}");
        from_page(&mut bench, Key::B);
        select(&mut bench, name);
        choose_from_page(&mut bench, Action::Move);
        go_to(&mut bench, "/out");
        choose_from_page(&mut bench, Action::Paste);
        assert!(refused(&bench), "taken away: {file}");
        pump(&mut bench);
        assert_eq!(at(&bench, file).as_deref(), Some(OWN), "{file}");
        bench.press(Key::X);
        bench.tap(Touch::Row(position(Action::Paste)));
        pump(&mut bench);
        assert_eq!(at(&bench, &paths::join("/out", name)).as_deref(), Some(OWN), "the console may: {file}");
    }
}

#[test]
fn a_page_plants_no_former_versions_folder() {
    let mut bench = planted("page-former");
    let old = former::folder(former::IDS[0]);
    let prepared = paths::join("/in", paths::name(&old));
    bench.app.sd.mkdirs(&prepared).unwrap();
    bench.app.sd.write_all(&paths::join(&prepared, "settings.ini"), PLANTED).unwrap();
    go_to(&mut bench, "/in");
    select(&mut bench, paths::name(&old));
    choose_from_page(&mut bench, Action::Copy);
    go_to(&mut bench, paths::parent(&old));
    choose_from_page(&mut bench, Action::Paste);
    assert!(refused(&bench));
    pump(&mut bench);
    assert!(bench.app.sd.stat(&old).is_err());
}

#[test]
fn undo_takes_no_file_moved_onto_the_settings_back_out() {
    let mut settings = answered();
    settings.undo_space = UndoSpace::ALL[5];
    let mut bench = Bench::new("page-undo-settings", Some(&settings));
    let sd = bench.app.sd.clone();
    ["/in", "/3ds/kgb"].into_iter().for_each(|folder| sd.mkdirs(folder).unwrap());
    let _ = sd.remove_file(SETTINGS_FILE);
    for (from, to) in [("/in/a.ini", SETTINGS_FILE), ("/in/b.txt", "/3ds/kgb/b.txt")] {
        sd.write_all(from, PLANTED).unwrap();
        let change = Change::Rename { from: from.into(), to: to.into() };
        assert!(bench.nav.files.start(&bench.app, change).is_none());
        pump(&mut bench);
    }
    let undone: Vec<String> = undo::entries(sd.as_ref(), &bench.app.state)
        .unwrap()
        .into_iter()
        .flat_map(|entry| entry.items.into_iter().filter_map(|item| item.to))
        .collect();
    assert_eq!(undone, ["/3ds/kgb/b.txt"]);
}

#[test]
fn a_page_pastes_nothing_out_of_nand() {
    let landed = paths::join("/out", NOTE);
    for action in [Action::Copy, Action::Move] {
        let mut bench = in_nand("page-out-of-nand");
        assert!(bench.app.state.unlock_nand("135790"));
        bench.app.sd.mkdirs("/out").unwrap();
        choose(&mut bench, NOTE, action);
        go_to(&mut bench, "/out");
        choose_from_page(&mut bench, Action::Paste);
        assert!(refused(&bench) && bench.nav.ask.is_none(), "{action:?}");
        pump(&mut bench);
        assert_eq!(at(&bench, &landed), None, "{action:?}");
    }
    let mut bench = in_nand("page-over-nand");
    bench.app.sd.mkdirs("/out").unwrap();
    bench.app.sd.write_all(&landed, OWN).unwrap();
    choose(&mut bench, NOTE, Action::Copy);
    go_to(&mut bench, "/out");
    bench.press(Key::X);
    bench.tap(Touch::Row(position(Action::Paste)));
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    for key in [Key::X, Key::Y] {
        from_page(&mut bench, key);
        assert!(refused(&bench) && matches!(bench.nav.ask, Some(Ask::Clash(_))), "{key:?}");
    }
    pump(&mut bench);
    assert_eq!(at(&bench, &landed).as_deref(), Some(OWN));
    bench.press(Key::Y);
    pump(&mut bench);
    assert_eq!(at(&bench, &landed).as_deref(), Some(TEXT.as_bytes()), "the console may");
}
