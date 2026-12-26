use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::config::{Settings, UndoSpace};
use server::state::{Job, Kind, Reach, Subject};
use ui::model::{Key, Prompt, Tab, Touch};

use crate::app::App;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::confirm::tests::drawn;
use crate::nav::files::actions::Action;
use crate::nav::tests::{answer, choose, confirm, files, finish_typing, listed, pass_guard, prompt, select};
use crate::remote::Source;
use crate::tests::{Bench, Fake, SpyFs, answered, card, root};
use crate::whole::FsExt;

/// Opens `folder` by its typed path; a frame lists it.
fn go_to(bench: &mut Bench, folder: &str) {
    let first = listed(bench).swap_remove(0);
    choose(bench, &first, Action::GoTo);
    finish_typing(bench, folder);
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (none, 0), None));
}

/// `/a.txt` on the clipboard, Files in `/box` holding another.
fn into_box(name: &str, action: Action) -> Bench {
    let mut bench = files(name, &["a.txt", "b.txt"]);
    bench.app.sd.mkdirs("/box").unwrap();
    bench.app.sd.write_all("/box/a.txt", b"old").unwrap();
    choose(&mut bench, "a.txt", action);
    go_to(&mut bench, "/box");
    assert_eq!(listed(&mut bench), ["a.txt"]);
    bench
}

fn read(bench: &Bench, path: &str) -> String {
    String::from_utf8(bench.app.sd.read_all(path).unwrap()).unwrap()
}

/// The question's buttons by key, then its tick.
fn buttons(prompt: &Prompt) -> (Option<String>, Option<String>, (bool, bool, String)) {
    let label = |own: &ui::model::Command| own.label.clone();
    let tick = &prompt.choices[0];
    (prompt.second().map(label), prompt.confirm.as_ref().map(label), (tick.is_on, tick.is_enabled, tick.value.clone()))
}

#[test]
fn a_paste_asks_only_when_a_name_is_taken() {
    let mut bench = into_box("clash-free", Action::Copy);
    go_to(&mut bench, "/");
    choose(&mut bench, "b.txt", Action::Copy);
    go_to(&mut bench, "/box");
    choose(&mut bench, "a.txt", Action::Paste);
    assert!(bench.screens().1.prompt.is_none(), "a free name pastes at once");
    assert_eq!(read(&bench, "/box/b.txt"), "data");
    assert_eq!(bench.logged(), "COPY b.txt 4B");
}

#[test]
fn a_taken_name_asks_and_b_keeps_everything() {
    let mut bench = into_box("clash-cancel", Action::Copy);
    choose(&mut bench, "a.txt", Action::Paste);
    let asked = prompt(&mut bench);
    assert_eq!((asked.title.as_str(), asked.name.as_str()), ("This name is taken here", "a.txt"));
    assert!(asked.lines.is_empty(), "the undo space keeps what Replace replaces");
    let (skip, replace, tick) = buttons(&asked);
    assert_eq!((skip.as_deref(), replace.as_deref()), (Some("Skip existing"), Some("Replace")));
    assert_eq!(tick, (false, true, "a (2).txt".into()));
    bench.press(Key::B);
    assert!(bench.screens().1.prompt.is_none());
    assert_eq!(read(&bench, "/box/a.txt"), "old");
    choose(&mut bench, "a.txt", Action::Paste);
    assert!(bench.screens().1.prompt.is_some(), "the clipboard stays after a cancel");
}

/// The undo space at its smallest, `/box` read again.
fn small_undo(bench: &mut Bench) -> u64 {
    let small = UndoSpace::ALL[1];
    bench.app.update_settings(|settings| settings.undo_space = small);
    go_to(bench, "/");
    go_to(bench, "/box");
    small.bytes()
}

/// A sparse file of `bytes` at `path`.
fn sized(name: &str, path: &str, bytes: u64) {
    std::fs::File::create(root(name).join(path)).unwrap().set_len(bytes).unwrap();
}

/// What the question warns of, and whether it is dangerous.
fn warned(bench: &mut Bench) -> (Vec<String>, bool) {
    let asked = prompt(bench);
    (asked.lines.iter().map(|line| line.text.clone()).collect(), asked.is_dangerous)
}

fn forever(line: &str) -> (Vec<String>, bool) {
    (vec![line.to_string()], true)
}

const KEPT: (Vec<String>, bool) = (Vec::new(), false);

#[test]
fn a_replace_says_forever_when_the_undo_space_is_too_small_for_the_old() {
    let name = "clash-too-large";
    let mut bench = into_box(name, Action::Copy);
    sized(name, "box/a.txt", UndoSpace::ALL[1].bytes() + 1);
    let limit = small_undo(&mut bench);
    choose(&mut bench, "a.txt", Action::Paste);
    assert_eq!(warned(&mut bench), forever("Replace deletes the old one forever"));
    bench.press(Key::B);
    // Each fits alone, both together do not.
    go_to(&mut bench, "/");
    for file in ["a.txt", "b.txt"] {
        select(&mut bench, file);
        bench.press(Key::Select);
        sized(name, &format!("box/{file}"), limit / 2 + 1);
    }
    choose(&mut bench, "b.txt", Action::Copy);
    go_to(&mut bench, "/box");
    choose(&mut bench, "a.txt", Action::Paste);
    assert_eq!(warned(&mut bench), forever("Replace deletes the old ones forever"));
    bench.press(Key::B);
    sized(name, "box/a.txt", limit / 2 - 1);
    small_undo(&mut bench);
    choose(&mut bench, "a.txt", Action::Paste);
    assert_eq!(warned(&mut bench), KEPT);
}

#[test]
fn a_folder_is_called_lost_until_it_is_weighed_and_fits() {
    let name = "clash-folder";
    let mut bench = files(name, &[]);
    for folder in ["/pack", "/box/pack"] {
        bench.app.sd.mkdirs(folder).unwrap();
        bench.app.sd.write_all(&format!("{folder}/a.bin"), b"data").unwrap();
    }
    let limit = small_undo(&mut bench);
    go_to(&mut bench, "/");
    choose(&mut bench, "pack", Action::Copy);
    go_to(&mut bench, "/box");
    // No thread is free, so nothing weighs it.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    choose(&mut bench, "pack", Action::Paste);
    assert_eq!(warned(&mut bench), forever("Replace deletes the old one forever"));
    bench.press(Key::B);
    bench.fake.is_full.store(false, Ordering::Relaxed);
    choose(&mut bench, "pack", Action::Paste);
    assert_eq!(warned(&mut bench), KEPT);
    bench.press(Key::B);
    // It grew since: an earlier weight counts no more.
    sized(name, "box/pack/big.bin", limit);
    choose(&mut bench, "pack", Action::Paste);
    assert_eq!(warned(&mut bench), forever("Replace deletes the old one forever"));
}

#[test]
fn a_program_that_undo_cannot_keep_is_asked_about_before_the_copy() {
    let name = "clash-homebrew";
    let mut bench = files(name, &["tool.3dsx"]);
    bench.app.sd.write_all("/3ds/tool.3dsx", b"old").unwrap();
    bench.app.update_settings(|settings| settings.undo_space = UndoSpace::OFF);
    let copy = |bench: &mut Bench| {
        choose(bench, "tool.3dsx", Action::Install);
        bench.screens();
    };
    copy(&mut bench);
    assert_eq!(warned(&mut bench), forever("Replace deletes the old one forever"));
    assert_eq!(prompt(&mut bench).name, "/3ds/tool.3dsx");
    // A page removes nothing.
    let replaces = Buttons::from(Key::Y);
    pass_guard(&mut bench);
    bench.keys(&Keys::new(replaces, replaces, replaces, (Buttons::empty(), 0), None).by(Source::Page));
    assert_eq!(bench.toast().as_deref(), Some("Only on the console"));
    bench.press(Key::B);
    assert_eq!(read(&bench, "/3ds/tool.3dsx"), "old");
    copy(&mut bench);
    confirm(&mut bench);
    bench.screens();
    assert_eq!(read(&bench, "/3ds/tool.3dsx"), read(&bench, "/tool.3dsx"));
    // One that undo keeps goes there unasked.
    bench.app.sd.write_all("/3ds/tool.3dsx", b"old").unwrap();
    bench.app.update_settings(|settings| settings.undo_space = UndoSpace::ALL[1]);
    copy(&mut bench);
    assert!(bench.nav.ask.is_none());
    assert_eq!(read(&bench, "/3ds/tool.3dsx"), read(&bench, "/tool.3dsx"));
    assert_eq!(server::undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap().len(), 1);
}

#[test]
fn x_skips_the_taken_name() {
    let mut bench = into_box("clash-skip", Action::Copy);
    choose(&mut bench, "a.txt", Action::Paste);
    answer(&mut bench, Key::X);
    assert!(bench.screens().1.prompt.is_none());
    assert_eq!(read(&bench, "/box/a.txt"), "old");
    assert_eq!(bench.logged(), "COPY a.txt 0B: 1 skipped");
}

#[test]
fn y_replaces_and_the_old_can_be_undone() {
    let mut bench = into_box("clash-replace", Action::Move);
    choose(&mut bench, "a.txt", Action::Paste);
    confirm(&mut bench);
    assert_eq!(read(&bench, "/box/a.txt"), "data");
    assert!(bench.app.sd.stat("/a.txt").is_err());
    assert_eq!(bench.logged(), "MOVE a.txt: 1 replaced");
    choose(&mut bench, "a.txt", Action::Undo);
    assert_eq!((read(&bench, "/box/a.txt"), read(&bench, "/a.txt")), ("old".into(), "data".into()));
}

#[test]
fn the_tick_keeps_both_by_a_or_by_touch() {
    for tick in [Some(Key::A), None] {
        let mut bench = into_box("clash-keep-both", Action::Copy);
        choose(&mut bench, "a.txt", Action::Paste);
        match tick {
            Some(key) => bench.press(key),
            None => bench.tap(Touch::Row(0)),
        };
        let (skip, paste, (is_on, ..)) = buttons(&prompt(&mut bench));
        assert!(is_on && skip.is_some() && paste.as_deref() == Some("Paste"), "{tick:?}");
        confirm(&mut bench);
        assert_eq!((read(&bench, "/box/a (2).txt"), read(&bench, "/box/a.txt")), ("data".into(), "old".into()));
        assert_eq!(bench.logged(), "COPY a.txt 4B: 1 renamed");
    }
}

#[test]
fn a_copy_into_its_own_folder_keeps_both() {
    let mut bench = files("clash-home", &["a.txt"]);
    choose(&mut bench, "a.txt", Action::Copy);
    choose(&mut bench, "a.txt", Action::Paste);
    let asked = prompt(&mut bench);
    assert_eq!(asked.title, "Copy into the same folder?");
    let lines: Vec<&str> = asked.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(lines, ["The copy is named a (2).txt"]);
    assert!(asked.choices.is_empty() && asked.second().is_none(), "only Keep both works here");
    assert_eq!(asked.confirm.map(|own| own.label).as_deref(), Some("Paste"));
    confirm(&mut bench);
    assert_eq!((read(&bench, "/a (2).txt"), read(&bench, "/a.txt")), ("data".into(), "data".into()));
    assert_eq!(bench.logged(), "COPY a.txt 4B: 1 renamed");
}

#[test]
fn a_long_name_and_the_one_beside_it_show_how_they_end() {
    let name = "Harbor Lights - The Keeper of the Northern Road (Europe) (Rev 12).sav";
    let mut bench = files("clash-long-name", &[name]);
    bench.app.sd.mkdirs("/box").unwrap();
    bench.app.sd.write_all(&format!("/box/{name}"), b"old").unwrap();
    choose(&mut bench, name, Action::Copy);
    choose(&mut bench, name, Action::Paste);
    let texts = drawn(&mut bench, " (2)");
    assert!(texts.len() == 1 && texts[0].ends_with(" (2).sav"), "{texts:?}");
    bench.press(Key::B);
    go_to(&mut bench, "/box");
    choose(&mut bench, name, Action::Paste);
    let texts = drawn(&mut bench, "Harbor");
    let [.., taken, beside] = texts.as_slice() else { panic!("{texts:?}") };
    assert!(taken.ends_with("12).sav") && beside.ends_with(" (2).sav"), "{texts:?}");
}

#[test]
fn a_copy_numbered_amid_its_long_name_still_shows_the_number() {
    // What follows the last dot counts as an ending.
    let name = "Harbor Lights and the Keeper of the Northern Road v1.4 with every map and sketch of the coast";
    let mut bench = files("clash-number-amid", &[name]);
    bench.app.sd.mkdirs("/box").unwrap();
    bench.app.sd.write_all(&format!("/box/{name}"), b"old").unwrap();
    choose(&mut bench, name, Action::Copy);
    choose(&mut bench, name, Action::Paste);
    let here = drawn(&mut bench, "(2)");
    bench.press(Key::B);
    go_to(&mut bench, "/box");
    choose(&mut bench, name, Action::Paste);
    let beside = drawn(&mut bench, "(2)");
    assert_eq!((here.len(), beside.len()), (1, 1), "{here:?} {beside:?}");
}

#[test]
fn a_queued_paste_keeps_its_answer() {
    let mut bench = into_box("clash-queued", Action::Copy);
    let long = bench.app.state.begin(Job::new(Kind::Delete, Subject::Name("big.cci".into())), 1, Reach::Anywhere);
    long.transfer.set_long(true);
    choose(&mut bench, "a.txt", Action::Paste);
    answer(&mut bench, Key::X);
    assert_eq!(bench.app.state.transfer_count(), 2, "the paste waits in the queue");
    drop(long);
    bench.app.sd.write_all("/box/a.txt", b"newer").unwrap();
    bench.nav.tick(&bench.app, true);
    assert_eq!(read(&bench, "/box/a.txt"), "newer", "skipped as answered");
    assert_eq!(bench.logged(), "COPY a.txt 0B: 1 skipped");
}

#[test]
fn clash_beside_uses_cached_entries_without_stating_sd() {
    let inner = card("clash-no-stat");
    inner.mkdirs("/pack.v1").unwrap();
    inner.write_all("/note.txt", b"file").unwrap();
    inner.mkdirs("/box/note.txt").unwrap();
    inner.write_all("/box/pack.v1", b"clash").unwrap();
    let spy = SpyFs::new(inner);
    let fake = Arc::new(Fake::new());
    let app = App::new(fake.clone(), spy.clone());
    // With undo off no folder is weighed.
    app.update_settings(|settings| *settings = Settings { undo_space: UndoSpace::OFF, ..answered() });
    let mut bench = Bench::with(app, fake);
    // A resting cursor would read its row.
    bench.hold_clock();
    bench.tap(Touch::Tab(Tab::Files));
    assert!(listed(&mut bench).iter().any(|name| name == "pack.v1"));
    // A dotted folder numbers after its whole name.
    choose(&mut bench, "pack.v1", Action::Copy);
    go_to(&mut bench, "/box");
    assert_eq!(listed(&mut bench), ["note.txt", "pack.v1"]);
    spy.clear();
    choose(&mut bench, "pack.v1", Action::Paste);
    let stats: Vec<_> = spy.calls().into_iter().filter(|call| call.op == "stat").collect();
    assert!(stats.is_empty(), "clash beside must not stat SD: {stats:?}");
    let (_, _, (_, _, beside)) = buttons(&prompt(&mut bench));
    assert_eq!(beside, "pack.v1 (2)");
    bench.press(Key::B);
    // Copying a file onto a folder numbers before its extension.
    go_to(&mut bench, "/");
    choose(&mut bench, "note.txt", Action::Copy);
    go_to(&mut bench, "/box");
    assert_eq!(listed(&mut bench), ["note.txt", "pack.v1"]);
    spy.clear();
    choose(&mut bench, "note.txt", Action::Paste);
    let stats: Vec<_> = spy.calls().into_iter().filter(|call| call.op == "stat").collect();
    assert!(stats.is_empty(), "clash beside must not stat SD: {stats:?}");
    let (_, _, (_, _, beside)) = buttons(&prompt(&mut bench));
    assert_eq!(beside, "note (2).txt");
}
