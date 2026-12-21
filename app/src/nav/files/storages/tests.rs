use std::path::PathBuf;

use server::platform::{Fs, Media, Title};
use ui::model::{Bottom, Cell, Key, Tab, Top, Touch};

use crate::nav::Flow;
use crate::nav::files::actions::{Action, position};
use crate::nav::tests::{choose, confirm, listed, prompt, select};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

const GAME: u64 = 0x0004_0000_0012_6300;
const NAME: &str = "Dash Karts 7";
/// What the Actions sheet greys on a read-only storage.
const WRITES: [Action; 8] = [
    Action::Move,
    Action::Delete,
    Action::Paste,
    Action::Rename,
    Action::New,
    Action::Extract,
    Action::Undo,
    Action::Edit,
];

/// Files at the card's top, one game's save beside it.
fn saving(name: &str) -> Bench {
    let saves = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit").join(format!("{name}-saves"));
    std::fs::remove_dir_all(&saves).ok();
    let save = saves.join("0004000000126300");
    std::fs::create_dir_all(save.join("extra")).unwrap();
    std::fs::write(save.join("main"), b"karts").unwrap();
    std::fs::write(save.join("extra/ghost.bin"), b"ghost").unwrap();
    let mut bench = Bench::keeping_saves(name, saves);
    bench.fake.host.add_title(Title { id: GAME, media: Some(Media::Sd), name: NAME.into(), ..Title::default() });
    bench.app.sd.write_all("/notes.txt", b"data").unwrap();
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench
}

/// The trail above the list.
fn crumbs(bench: &mut Bench) -> Vec<String> {
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    list.crumbs
}

/// Each storage's name and its row's right column.
fn shelf(bench: &mut Bench) -> Vec<(String, String)> {
    assert_eq!(crumbs(bench), ["Storage"]);
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    list.rows.rows.iter().map(|row| (row.name.clone(), row.meta.clone())).collect()
}

/// A opens the cursor's row; a frame lists it.
fn open(bench: &mut Bench) {
    bench.press(Key::A);
    bench.screens();
}

/// Save data's top, from the SD card's.
fn open_saves(bench: &mut Bench) {
    bench.press(Key::B);
    bench.press(Key::Down);
    open(bench);
}

/// The SD card's top, from Save data's.
fn open_card(bench: &mut Bench) {
    bench.press(Key::B);
    bench.press(Key::Up);
    open(bench);
}

/// The Actions sheet's cells for the item `name`.
fn options(bench: &mut Bench, name: &str) -> Vec<Cell> {
    select(bench, name);
    bench.press(Key::X);
    let (_, bottom) = bench.screens();
    let Bottom::Grid(grid) = bottom.body else { panic!("not the Actions sheet") };
    grid.cells
}

#[test]
fn save_data_is_a_storage_that_lists_and_opens() {
    let mut bench = saving("saves-shelf");
    bench.press(Key::B);
    let rows = shelf(&mut bench);
    let names: Vec<&str> = rows.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["SD card", "Save data"], "listed with NAND access off");
    assert_eq!(rows[1].1, "1 game");
    bench.press(Key::Down);
    let (_, bottom) = bench.screens();
    let Bottom::FilePanel(panel) = bottom.body else { panic!("not the storage panel") };
    let item = panel.item.expect("the storage");
    assert_eq!((item.name.as_str(), item.detail.as_str()), ("Save data", "Games on the SD card"));
    let facts: Vec<(&str, &str)> = item.facts.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect();
    assert_eq!(facts, [("Contains", "1 game")]);
    open(&mut bench);
    assert_eq!(crumbs(&mut bench), ["Save data"]);
    assert_eq!(listed(&mut bench), [NAME]);
    open(&mut bench);
    assert_eq!(crumbs(&mut bench), ["Save data", NAME]);
    assert_eq!(listed(&mut bench), ["extra", "main"]);
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::B);
    assert_eq!(shelf(&mut bench)[1], ("Save data".to_string(), "1 game".to_string()), "back on its row");
}

#[test]
fn a_read_only_storage_offers_only_what_reads() {
    let mut bench = saving("saves-actions");
    choose(&mut bench, "notes.txt", Action::Copy);
    open_saves(&mut bench);
    open(&mut bench);
    let cells = options(&mut bench, "main");
    for action in WRITES {
        let cell = &cells[position(action)];
        assert!(!cell.is_enabled, "{} is greyed", cell.label);
        assert_eq!(cell.value, "Read-only", "{} names why", cell.label);
    }
    for action in [Action::Properties, Action::Copy, Action::GoTo, Action::Refresh, Action::SelectAll] {
        assert!(cells[position(action)].is_enabled, "{} reads", cells[position(action)].label);
    }
    for action in WRITES {
        let flow = bench.tap(Touch::Row(position(action)));
        assert!(!matches!(flow, Flow::Type(_)), "{action:?} asks for no name");
        assert!(bench.screens().1.prompt.is_none(), "{action:?} asks nothing");
    }
    bench.press(Key::B);
    assert_eq!(listed(&mut bench), ["extra", "main"], "nothing changed");
}

#[test]
fn a_game_folder_copies_out_to_the_sd_card() {
    let mut bench = saving("saves-copy");
    open_saves(&mut bench);
    choose(&mut bench, NAME, Action::Copy);
    open_card(&mut bench);
    assert_eq!(crumbs(&mut bench), ["SD card"]);
    choose(&mut bench, "notes.txt", Action::Paste);
    assert!(bench.screens().1.prompt.is_none(), "a free name pastes at once");
    let copied = format!("/{NAME}/extra/ghost.bin");
    assert_eq!(bench.app.sd.read_all(&copied).unwrap(), b"ghost");
    assert_eq!(bench.app.sd.read_all(&format!("/{NAME}/main")).unwrap(), b"karts");
    open_saves(&mut bench);
    choose(&mut bench, NAME, Action::Copy);
    open_card(&mut bench);
    choose(&mut bench, "notes.txt", Action::Paste);
    let asked = prompt(&mut bench);
    assert_eq!((asked.title.as_str(), asked.name.as_str()), ("This name is taken here", NAME));
    bench.press(Key::A);
    confirm(&mut bench);
    assert_eq!(bench.app.sd.read_all(&format!("/{NAME} (2)/main")).unwrap(), b"karts", "kept both");
    assert!(bench.app.storages.stat(&format!("/:saves/{NAME}/main")).is_ok(), "the save stays");
}

#[test]
fn twl_nand_facts_count_only_installed_dsiware() {
    let mut bench = Bench::new("twl-dsiware-count", Some(&answered()));
    bench.app.update_settings(|settings| {
        settings.is_debug = true;
        settings.is_nand_on = true;
    });
    for n in 0..3 {
        bench.fake.host.add_title(Title {
            id: 0x0004_8004_0000_1000 + n,
            media: Some(Media::Nand),
            ..Title::default()
        });
    }
    bench.fake.host.add_title(Title { id: GAME, media: Some(Media::Sd), ..Title::default() });
    bench.tap(Touch::Tab(Tab::Files));
    bench.press(Key::B);
    bench.press(Key::Down);
    bench.press(Key::Down);
    let (_, bottom) = bench.screens();
    let Bottom::FilePanel(panel) = bottom.body else { panic!("not the storage panel") };
    let item = panel.item.expect("TWL NAND");
    let facts: Vec<(&str, &str)> = item.facts.iter().map(|fact| (fact.label.as_str(), fact.value.as_str())).collect();
    assert!(facts.contains(&("DSiWare", "3 of 40")), "{facts:?}");
}

fn wait_until(mut done: impl FnMut() -> bool, what: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn opening_storages_never_blocks_on_slow_space_or_undo_and_updates_when_ready() {
    use std::sync::atomic::Ordering;

    use server::card::dirs;
    use server::config::{Settings, UndoSpace};
    use server::platform::Space;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs, card};

    let raw = card("storages-slow-open");
    raw.mkdirs(dirs::APP).unwrap();
    let settings = Settings { is_debug: true, is_nand_on: true, undo_space: UndoSpace::ALL[1], ..answered() };
    settings.save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let initial_sd = Space { free: 1024 * 1024, total: 4 * 1024 * 1024 };
    let fresh_sd = Space { free: 2 * 1024 * 1024, total: 4 * 1024 * 1024 };
    slow.set_space(fresh_sd);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    let moved = vec![server::undo::Item::moved("/a.txt", "/b.txt", false)];
    server::undo::note_moves(slow.as_ref(), &bench.app.state, moved, None).unwrap();
    bench.view.status.sd = Some(initial_sd);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.space_gate.close();
    slow.open_gate.close();
    let before_calls = slow.space_gate.calls();
    let before_open = slow.open_gate.calls();

    // B opens Storages immediately without waiting on space_of.
    bench.press(Key::B);
    wait_until(|| slow.space_gate.calls() > before_calls, "storages refresh never started");
    let rows = shelf(&mut bench);
    assert_eq!(rows[0], ("SD card".into(), "1.0 MB free of 4.0 MB".into()));

    // Unblock space_of; undo index read still holds the worker.
    slow.space_gate.release();
    wait_until(|| slow.open_gate.calls() > before_open, "undo read never started");
    assert_eq!(shelf(&mut bench)[0].1, "1.0 MB free of 4.0 MB");
    slow.open_gate.release();
    wait_until(|| shelf(&mut bench)[0].1 == "2.0 MB free of 4.0 MB", "refreshed SD room never arrived");
}

#[test]
fn entering_nand_never_blocks_on_slow_room_read_and_updates_when_ready() {
    use std::sync::atomic::Ordering;

    use server::card::dirs;
    use server::config::Settings;
    use server::lock::LockExt;
    use server::platform::Space;
    use server::time::Formats;

    use crate::tests::{Fake, SlowFs, card};

    let sd = card("storages-slow-nand-sd");
    sd.mkdirs(dirs::APP).unwrap();
    let settings = Settings { is_debug: true, is_nand_on: true, ..answered() };
    settings.save(sd.as_ref(), Formats::default()).unwrap();
    let nand_raw = card("storages-slow-nand-ctr");
    let nand = SlowFs::new(nand_raw);
    nand.set_space(Space { free: 3 * 1024 * 1024, total: 8 * 1024 * 1024 });
    let fake = Fake::new();
    *fake.nand_fs.locked() = Some(nand.clone());
    let mut bench = Bench::on_fake(sd, fake);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();

    // Open Storages, select CTR NAND, hold its space call.
    bench.press(Key::B);
    assert_eq!(shelf(&mut bench)[1].0, "CTR NAND");
    bench.press(Key::Down);
    let fresh = Space { free: 5 * 1024 * 1024, total: 8 * 1024 * 1024 };
    nand.set_space(fresh);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    nand.space_gate.close();
    let before = nand.space_gate.calls();

    // Opening CTR NAND lists the folder without blocking on space_of.
    bench.press(Key::A);
    wait_until(|| crumbs(&mut bench) == ["CTR NAND"], "CTR NAND folder never opened");
    wait_until(|| nand.space_gate.calls() > before, "NAND room read never started");
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    assert_eq!(list.storage.map(|space| space.free), Some(3 * 1024 * 1024));

    // Release space_of and verify note_room updates the shown NAND room.
    nand.space_gate.release();
    wait_until(
        || {
            let (top, _) = bench.screens();
            matches!(top.body, Top::Files(list) if list.storage.map(|space| space.free) == Some(fresh.free))
        },
        "updated NAND room never arrived",
    );
}

#[test]
fn queued_room_ask_runs_after_in_flight_read_and_drops_stale_result() {
    use std::sync::atomic::Ordering;

    use server::card::dirs;
    use server::config::{Settings, UndoSpace};
    use server::platform::Space;
    use server::time::Formats;
    use ui::Label;

    use crate::tests::{Fake, SlowFs, card};

    let raw = card("storages-stale-coalesce");
    raw.mkdirs(dirs::APP).unwrap();
    let settings = Settings { is_debug: true, is_nand_on: true, undo_space: UndoSpace::ALL[1], ..answered() };
    settings.save(raw.as_ref(), Formats::default()).unwrap();
    let slow = SlowFs::new(raw);
    let stale_sd = Space { free: 1024 * 1024, total: 4 * 1024 * 1024 };
    let seeded_sd = Space { free: 2 * 1024 * 1024, total: 4 * 1024 * 1024 };
    let fresh_sd = Space { free: 3 * 1024 * 1024, total: 4 * 1024 * 1024 };
    slow.set_space(stale_sd);
    let mut bench = Bench::on_fake(slow.clone(), Fake::new());
    let moved = vec![server::undo::Item::moved("/a.txt", "/b.txt", false)];
    server::undo::note_moves(slow.as_ref(), &bench.app.state, moved, None).unwrap();
    let undo_label = crate::language::text(Label::FactUndo);
    let has_undo_fact = |bench: &mut Bench| {
        let (_, bottom) = bench.screens();
        let Bottom::FilePanel(panel) = bottom.body else { panic!("not the storage panel") };
        panel.item.expect("storage panel").facts.iter().any(|fact| fact.label == undo_label)
    };
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();

    // Disabling Undo while staying on Storages hides the row.
    bench.press(Key::B);
    assert!(has_undo_fact(&mut bench));
    bench.app.update_settings(|cfg| cfg.undo_space = UndoSpace::OFF);
    assert!(!has_undo_fact(&mut bench));
    bench.app.update_settings(|cfg| cfg.undo_space = UndoSpace::ALL[1]);
    open(&mut bench);

    // Pause the first async room read inside undo_bytes.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    slow.open_gate.close();
    let before_open = slow.open_gate.calls();
    bench.press(Key::B);
    wait_until(|| slow.open_gate.calls() > before_open, "first undo read never started");

    // Disable Undo and reopen Storages to queue a newer ask.
    bench.view.status.sd = Some(seeded_sd);
    slow.set_space(fresh_sd);
    bench.app.update_settings(|cfg| cfg.undo_space = UndoSpace::OFF);
    bench.press(Key::A);
    wait_until(|| crumbs(&mut bench) == ["SD card"], "SD card folder never opened");
    slow.space_gate.close();
    let before_space = slow.space_gate.calls();
    bench.press(Key::B);
    assert_eq!(shelf(&mut bench)[0].1, "2.0 MB free of 4.0 MB");

    // Release the stale read; the queued ask runs next.
    slow.open_gate.release();
    wait_until(
        || {
            bench.screens();
            slow.space_gate.calls() > before_space
        },
        "queued room ask never ran",
    );
    // Stale space and Undo must not overwrite newer state.
    assert_eq!(shelf(&mut bench)[0].1, "2.0 MB free of 4.0 MB");
    assert!(!has_undo_fact(&mut bench));

    // Finish the queued read and verify fresh space arrives.
    slow.space_gate.release();
    wait_until(|| shelf(&mut bench)[0].1 == "3.0 MB free of 4.0 MB", "queued refresh never arrived");
    assert!(!has_undo_fact(&mut bench));
}
