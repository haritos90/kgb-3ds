//! Update all: plain cases go, the rest say why.

use server::undo;

use super::*;

const ONE: &str = "/3ds/one.3dsx";
const TWO: &str = "/3ds/two.3dsx";
pub const THREE: &str = "/3ds/three.3dsx";
const BODIES: [(&str, &[u8]); 3] = [("one", b"1"), ("two", b"2"), ("three", b"3")];

/// An app that downloads `from` to `file`, then `more`.
pub fn made(name: &'static str, from: &str, file: &'static str, more: &[String]) -> Made {
    outdated(name, file, script("app.3dsx", &[&[download(from, file)], more].concat()))
}

/// Two apps that need no look, and `third`.
pub fn trio(third: Made) -> [Made; 3] {
    [made("Amber One", "one", ONE, &[]), made("Birch Two", "two", TWO, &[]), third]
}

/// The Store with `apps`, those in `noted` installed by it.
pub fn stood(test: &str, apps: &[Made], noted: &[&str]) -> Bench {
    let mut bench = placed(test, apps, &BODIES);
    install(&mut bench, noted);
    bench
}

/// Installs `names`; then the table brings newer versions.
pub fn install(bench: &mut Bench, names: &[&str]) {
    for name in names {
        move_to(bench, name);
        run(bench, "Install");
        finish(bench);
    }
    publish(bench);
}

/// Puts files at `paths` as another tool would.
pub fn put(bench: &mut Bench, paths: &[&str]) {
    for path in paths {
        bench.app.sd.write_all(path, b"old").unwrap();
    }
    bench.nav.titles.reload_homebrew();
    settle(bench);
}

/// Why Update all leaves `name` out beside two plain apps.
pub fn reason(bench: &mut Bench, name: &str) -> String {
    option(bench, "Update all");
    let sheet = prompt(bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update 2 apps?", "Amber One, Birch Two"));
    assert_eq!(lines(&sheet), [format!("Left out: {name}")]);
    value(&every_fact(bench), name).expect("a reason").to_string()
}

pub const BOTH: [&str; 2] = ["Amber One", "Birch Two"];

#[test]
fn it_queues_the_plain_apps_and_leaves_a_choice_to_the_person() {
    let choice = [script("a", &[download("a", THREE)]), script("b", &[download("b", THREE)])].concat();
    let mut bench = stood("store-every", &trio(outdated("Cedar Three", THREE, choice)), &BOTH);
    put(&mut bench, &[THREE]);
    assert_eq!(list(&mut bench).counts[2], 3);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Needs a choice");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(asked(&mut bench), None, "their own files are no question");
    let ended = bench.app.state.finished_installs();
    assert_eq!(ended.iter().filter(|row| row.failure.is_none()).count(), 4, "two installs, two updates");
    assert_eq!(on_card(&bench, THREE).as_deref(), Some(&b"old"[..]));
}

#[test]
fn an_update_taken_back_is_offered_again_and_asks_nothing() {
    let names = [BOTH[0], BOTH[1], "Cedar Three"];
    let mut bench = stood("store-every-back", &trio(made(names[2], "three", THREE, &[])), &names);
    let standings =
        |bench: &mut Bench| names.map(|name| self::names(bench).iter().find(|app| app.0 == name).unwrap().1);
    for from in ["one", "two", "three"] {
        bench.fake.host.sites.serve(&format!("{WEB}/{from}"), Site::Body { bytes: b"new".into(), length: Some(3) });
    }
    for _ in 0..2 {
        option(&mut bench, "Update all");
        assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!((asked(&mut bench), standings(&mut bench)), (None, [Standing::Installed; 3]));
        let entries = undo::entries(bench.app.sd.as_ref(), &bench.app.state).unwrap();
        for entry in entries.iter().rev().take(3) {
            undo::restore(bench.app.sd.as_ref(), &bench.app.state, entry.id).unwrap();
        }
        bench.nav.titles.reload_homebrew();
        settle(&mut bench);
        assert_eq!(on_card(&bench, THREE).as_deref(), Some(&b"3"[..]));
        assert_eq!(standings(&mut bench), [Standing::Update; 3]);
    }
}

#[test]
fn it_leaves_out_a_script_that_deletes_a_persons_file() {
    let notes = "/3ds/notes.txt";
    let more = [step("deleteFile", &["file", notes])];
    let mut bench = stood("store-every-deletes", &trio(made("Cedar Three", "three", THREE, &more)), &BOTH);
    put(&mut bench, &[notes]);
    install(&mut bench, &["Cedar Three"]);
    assert_eq!(on_card(&bench, notes), None, "the first run took it");
    put(&mut bench, &[notes]);
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
}

#[test]
fn it_leaves_out_a_folder_that_holds_a_persons_file() {
    let more = [step("rmdir", &["directory", "/3ds/themes"])];
    let mut bench = stood(
        "store-every-folder",
        &trio(made("Cedar Three", "three", THREE, &more)),
        &["Cedar Three", BOTH[0], BOTH[1]],
    );
    bench.app.sd.mkdirs("/3ds/themes/deep").unwrap();
    put(&mut bench, &["/3ds/themes/deep/mine.bin"]);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Needs a choice");
}

#[test]
fn it_takes_a_script_that_removes_its_own_folder() {
    let own = "/3ds/themes/own.bin";
    let more = [step("rmdir", &["directory", "/3ds/themes"]), download("two", own)];
    let names = ["Cedar Three", BOTH[0], BOTH[1]];
    let mut bench = stood("store-every-own-folder", &trio(made("Cedar Three", "three", THREE, &more)), &names);
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((asked(&mut bench), on_card(&bench, own).is_some()), (None, true));
}

#[test]
fn it_leaves_out_a_script_that_asks_something() {
    let more = [step("promptMessage", &["message", "Add the theme too?", "count", "0"])];
    let mut bench = stood("store-every-asks", &trio(made("Cedar Three", "three", THREE, &more)), &BOTH);
    move_to(&mut bench, "Cedar Three");
    run(&mut bench, "Install");
    question(&mut bench);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    publish(&mut bench);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Needs a choice");
}

/// Cedar Three, noted, which also unpacks `member` into `/data`.
fn unpacking(test: &str, member: &str) -> Bench {
    let more = [
        download("data.zip", "/data.zip"),
        step("extractFile", &["file", "/data.zip", "input", "", "output", "/data/"]),
        step("deleteFile", &["file", "/data.zip"]),
    ];
    let archive = zip(member, b"new");
    let apps = trio(made("Cedar Three", "three", THREE, &more));
    let mut bench = placed(test, &apps, &[&BODIES[..], &[("data.zip", &archive)]].concat());
    install(&mut bench, &["Cedar Three", BOTH[0], BOTH[1]]);
    bench
}

#[test]
fn it_leaves_out_an_archive_whose_file_a_person_changed() {
    let mut bench = unpacking("store-every-edited", "cedar.cfg");
    bench.app.sd.write_all("/data/cedar.cfg", b"my settings").unwrap();
    assert_eq!(reason(&mut bench, "Cedar Three"), LEFT);
}

#[test]
fn an_archives_new_member_over_a_persons_file_asks_on_the_console() {
    let mine = "/data/mine.cfg";
    let mut bench = unpacking("store-every-new-member", "cedar.cfg");
    bench.app.sd.write_all(mine, b"mine").unwrap();
    let archive = zip("mine.cfg", b"new");
    let length = Some(archive.len() as u64);
    bench.fake.host.sites.serve(&format!("{WEB}/data.zip"), Site::Body { bytes: archive, length });
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::Y);
    let sheet = question(&mut bench);
    let told = "1 file is on the card already. KGB did not put it there.";
    assert_eq!((sheet.title.as_str(), lines(&sheet)[0]), ("Replace files?", told));
    assert_eq!(value(&page(&mut bench), "Replaces"), Some(mine));
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some(), "no page may");
    answer(&mut bench, Key::B);
    finish(&mut bench);
    assert_eq!(on_card(&bench, mine).as_deref(), Some(&b"mine"[..]));
}

/// Why an app that takes other files is left out.
const LEFT: &str = "Replaces files KGB did not put there";

#[test]
fn it_leaves_out_an_app_with_a_note_to_read_first() {
    let noted = made("Cedar Three", "three", THREE, &[]);
    let noted = Made { details: format!("before\tOld saves do not load.\n{}", noted.details), ..noted };
    let mut bench = stood("store-every-note", &trio(noted), &["Cedar Three", BOTH[0], BOTH[1]]);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Read its note first");
}

/// Update all beside an outdated Anvil, a title, of `details`.
fn beside_anvil(test: &str, details: String) -> Bench {
    let mut bench = stood(test, &trio(Made { details, ..anvil() }), &BOTH);
    relist(&bench, &[app(ANVIL, "2.3.0")]);
    bench.nav.titles.reload();
    settle(&mut bench);
    bench
}

#[test]
fn it_brings_a_title_no_second_copy_as_a_file() {
    let file = script("anvil.3dsx", &[download("anvil", "/3ds/anvil.3dsx")]);
    let mut bench = beside_anvil("store-every-form", file.clone());
    assert_eq!(reason(&mut bench, "Anvil Backup"), "Installed in another form");
    let title =
        [download("anvil.cia", "/anvil.cia"), step("installCia", &["file", "/anvil.cia"]), step("newStep", &[])];
    let mut bench = beside_anvil("store-every-refused", script("Anvil.cia", &title) + &file);
    assert_eq!(reason(&mut bench, "Anvil Backup"), "Install step not supported");
}

#[test]
fn it_puts_no_app_over_another() {
    let fork = made("Birch Fork", "three", THREE, &[download("two", TWO)]);
    let mut bench = stood("store-every-fork", &trio(fork), &BOTH);
    put(&mut bench, &[THREE]);
    assert_eq!(reason(&mut bench, "Birch Fork"), "Uses a file of Birch Two");
}

/// An app whose program and extra are both installed.
fn with_extra(test: &str) -> Bench {
    let extra = script("extra.zip", &[download("extra", EXTRA)]);
    let app = made("Cedar Three", "three", THREE, &[]);
    let app = Made { details: app.details + &extra, ..app };
    let mut bench = placed(test, &trio(app), &[&BODIES[..], &[("extra", b"extra")]].concat());
    install(&mut bench, &BOTH);
    move_to(&mut bench, "Cedar Three");
    run(&mut bench, "Install");
    finish(&mut bench);
    option(&mut bench, "Install again");
    assert_eq!(prompt(&mut bench).cursor, 0, "the program's script is the known one");
    bench.press(Key::Down);
    prompt(&mut bench);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert!(on_card(&bench, EXTRA).is_some());
    bench
}

const EXTRA: &str = "/3ds/three/extra.bin";

#[test]
fn it_updates_the_program_and_no_extra() {
    let mut bench = with_extra("store-every-extra");
    publish(&mut bench);
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).title, "Update 3 apps?");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    let scripts: Vec<String> = bench.app.store_runs().iter().map(|run| run.script.clone()).collect();
    assert_eq!(scripts, ["app.3dsx"; 3]);
    assert_eq!(list(&mut bench).counts[2], 0);
}

#[test]
fn a_program_deleted_by_hand_comes_back_by_no_update() {
    let mut bench = with_extra("store-every-deleted");
    bench.app.sd.remove_file(THREE).unwrap();
    publish(&mut bench);
    assert_eq!(list(&mut bench).counts[2], 2, "its extra proves nothing");
    move_to(&mut bench, "Cedar Three");
    bench.press(Key::A);
    let options: Vec<String> = pairs(&menu(&mut bench)).iter().map(|(name, _)| (*name).into()).collect();
    assert_eq!(options[1], "Install");
    assert!(options.iter().any(|name| name == "Remove"), "what is left can go: {options:?}");
}

#[test]
fn it_leaves_out_an_app_that_the_store_cannot_install() {
    let mut bench =
        stood("store-every-bare", &trio(outdated("Cedar Three", THREE, "before\tAsk the author.\n".into())), &BOTH);
    put(&mut bench, &[THREE]);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Not offered");
}

#[test]
fn with_no_plain_case_it_only_says_why() {
    let mut bench = stood("store-every-none", &trio(made("Cedar Three", "three", THREE, &[])), &[]);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    put(&mut bench, &[ONE, TWO]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!(
        (sheet.title.as_str(), sheet.confirm.as_ref(), sheet.cancel.label.as_str()),
        ("Update all", None, "Back")
    );
    assert_eq!(
        (sheet.name.as_str(), lines(&sheet)),
        ("Left out: Amber One, Birch Two", vec!["More on the top screen"])
    );
    answer(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some() && bench.app.store_runs().is_empty());
}

#[test]
fn what_could_not_be_read_offers_another_try() {
    let lost = |file| outdated("Lost Lantern", file, script("a", &[download("a", file)]));
    let mut bench = stood("store-every-lost", &[lost(ONE), lost(TWO)], &[]);
    put(&mut bench, &[ONE, TWO]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), sheet.lines[0].tone), ("Update 2 apps?", Tone::Bad));
    assert_eq!(sheet.confirm.unwrap().label, "Try again");
    let before = bench.fake.asked.lock().unwrap().len();
    answer(&mut bench, Key::Y);
    prompt(&mut bench);
    assert_eq!(bench.fake.asked.lock().unwrap().len(), before + 2);
}

#[test]
fn a_start_up_or_system_file_of_an_app_goes_only_from_the_console() {
    for (test, files, told) in [
        ("start", "/boot.3dsx", "Changes a start-up file: boot.3dsx"),
        ("plugin", "/luma/plugins/default.3gx", "Changes a system file: default.3gx"),
    ] {
        let third = Made { files, ..made("Cedar Three", "three", files, &[]) };
        let mut bench = stood(&format!("store-every-{test}"), &trio(third), &["Cedar Three", BOTH[0], BOTH[1]]);
        option(&mut bench, "Update all");
        let sheet = prompt(&mut bench);
        assert_eq!((sheet.title.as_str(), lines(&sheet)), ("Update 3 apps?", vec![told]));
        answer_from_page(&mut bench, Key::Y);
        assert!(asked(&mut bench).is_some());
        answer(&mut bench, Key::Y);
        assert_eq!(asked(&mut bench), None);
        finish(&mut bench);
        assert_eq!(bench.app.state.finished_installs().len(), 6);
    }
}
