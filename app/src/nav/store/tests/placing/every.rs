//! Update all: plain cases go, the rest say why.

use super::*;

const ONE: &str = "/3ds/one.3dsx";
const TWO: &str = "/3ds/two.3dsx";
const THREE: &str = "/3ds/three.3dsx";
const BODIES: [(&str, &[u8]); 3] = [("one", b"1"), ("two", b"2"), ("three", b"3")];

/// An app that downloads `from` to `file`, then `more`.
fn made(name: &'static str, from: &str, file: &'static str, more: &[String]) -> Made {
    outdated(name, file, script("app.3dsx", &[&[download(from, file)], more].concat()))
}

/// Two apps that need no look, and `third`.
fn trio(third: Made) -> [Made; 3] {
    [made("Amber One", "one", ONE, &[]), made("Birch Two", "two", TWO, &[]), third]
}

/// The Store with `apps`, those in `noted` installed by it.
fn stood(test: &str, apps: &[Made], noted: &[&str]) -> Bench {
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
fn put(bench: &mut Bench, paths: &[&str]) {
    for path in paths {
        bench.app.sd.write_all(path, b"old").unwrap();
    }
    bench.nav.titles.reload_homebrew();
    settle(bench);
}

/// Why Update all leaves `name` out beside two plain apps.
fn reason(bench: &mut Bench, name: &str) -> String {
    option(bench, "Update all");
    let sheet = prompt(bench);
    assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update 2 apps?", "Amber One, Birch Two"));
    assert_eq!(lines(&sheet), [format!("Left out: {name}")]);
    value(&every_fact(bench), name).expect("a reason").to_string()
}

const BOTH: [&str; 2] = ["Amber One", "Birch Two"];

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
fn it_leaves_out_a_file_that_the_store_did_not_place() {
    let mut bench = stood("store-every-hand", &trio(made("Cedar Three", "three", THREE, &[])), &BOTH);
    put(&mut bench, &[THREE]);
    assert_eq!(reason(&mut bench, "Cedar Three"), "Changes files it did not place");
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
    assert_eq!(reason(&mut bench, "Cedar Three"), "Changes files it did not place");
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
    assert_eq!(reason(&mut bench, "Cedar Three"), "Changes files it did not place");
}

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
fn a_start_up_file_of_an_app_goes_only_from_the_console() {
    let boot = Made { files: "/boot.3dsx", ..made("Cedar Three", "three", "/boot.3dsx", &[]) };
    let mut bench = stood("store-every-start", &trio(boot), &["Cedar Three", BOTH[0], BOTH[1]]);
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.title.as_str(), lines(&sheet)), ("Update 3 apps?", vec!["Changes a start-up file: boot.3dsx"]));
    answer_from_page(&mut bench, Key::Y);
    assert!(asked(&mut bench).is_some());
    answer(&mut bench, Key::Y);
    assert_eq!(asked(&mut bench), None);
    finish(&mut bench);
    assert_eq!(bench.app.state.finished_installs().len(), 6);
}
