//! What a sheet tells of the files a script changes.

use server::store::follow::Phase;

use super::*;

const PLAIN: [(&str, &[u8]); 1] = [("lantern.3dsx", b"new")];
const NOTES: &str = "/3ds/notes.txt";

/// The install sheet's lines and every fact above it.
fn told(bench: &mut Bench) -> (Vec<String>, Vec<(String, String)>) {
    option(bench, "Install");
    let sheet = prompt(bench);
    (lines(&sheet).iter().map(|line| (*line).to_string()).collect(), every_fact(bench))
}

#[test]
fn a_deleted_start_up_file_reads_as_deleted() {
    let app = with_steps(&[step("deleteFile", &["file", "/boot.firm"])]);
    let mut bench = placed("store-deletes-start", &[app], &PLAIN);
    bench.app.sd.write_all("/boot.firm", b"luma").unwrap();
    let (told, facts) = told(&mut bench);
    assert_eq!(told[0], "Deletes a start-up file: boot.firm");
    assert_eq!(value(&facts, "Deletes start-up file"), Some("/boot.firm"));
    assert_eq!(prompt(&mut bench).lines[0].tone, Tone::Bad);
}

/// What the facts above the sheet show in red.
pub fn red(bench: &mut Bench) -> Vec<(String, String)> {
    let Top::Properties(page) = bench.screens().0.body else { panic!("no facts above the sheet") };
    let is_red = |row: &FactRow| matches!(row, FactRow::Fact { tone: Tone::Bad, .. });
    paired(page.rows.rows.into_iter().filter(is_red).collect())
}

/// What the sheet's own lines show in red.
fn red_lines(bench: &mut Bench) -> Vec<String> {
    let own = prompt(bench).lines;
    own.into_iter().filter(|line| line.tone == Tone::Bad).map(|line| line.text).collect()
}

#[test]
fn a_package_and_an_archive_the_script_brings_and_removes_are_not_named() {
    let steps = [
        download("menu.7z", "/menu.7z"),
        step("extractFile", &["file", "/menu.7z", "input", "^Menu.cia", "output", "/Menu.cia"]),
        step("installCia", &["file", "/Menu.cia"]),
        step("deleteFile", &["file", "/Menu.cia"]),
        step("promptMessage", &["message", "Add folders?", "count", "1"]),
        step("extractFile", &["file", "/menu.7z", "input", "^games", "output", "/games"]),
        step("deleteFile", &["file", "/menu.7z"]),
    ];
    for has_old in [false, true] {
        let mut bench = placed(&format!("store-brings-{has_old}"), &[with_steps(&steps)], &PLAIN);
        if has_old {
            // The run never reaches it.
            bench.app.sd.write_all("/Menu.cia", b"mine").unwrap();
        }
        let (told, facts) = told(&mut bench);
        assert!(!told.iter().any(|line| line.starts_with("Deletes")), "{told:?}");
        let is_brought = |value: &str| value == "/Menu.cia" || value == "/menu.7z";
        assert!(!facts.iter().any(|(_, value)| is_brought(value)), "{facts:?}");
        assert!(red(&mut bench).is_empty() && red_lines(&mut bench).is_empty());
    }
}

#[test]
fn only_what_the_card_has_is_named_as_deleted_and_in_red() {
    let steps = [step("deleteFile", &["file", NOTES]), step("rmdir", &["directory", "/3ds/old"])];
    let mut bench = placed("store-deletes-gone", &[with_steps(&steps)], &PLAIN);
    let (lines, facts) = told(&mut bench);
    assert_eq!(lines, ["Writes lantern.3dsx", "Downloads from example.com"]);
    assert!(!facts.iter().any(|(label, _)| label.starts_with("Deletes")), "{facts:?}");
    bench.press(Key::B);
    bench.app.sd.mkdirs("/3ds/old").unwrap();
    bench.app.sd.write_all(NOTES, b"mine").unwrap();
    option(&mut bench, "Install");
    assert_eq!(red_lines(&mut bench), ["Deletes notes.txt", "Deletes a folder: old"]);
    let named = [("Deletes", NOTES), ("Deletes folder", "/3ds/old")].map(|(label, path)| (label.into(), path.into()));
    assert_eq!(red(&mut bench), named);
}

/// A move, a later deletion, and the file that goes.
pub const MOVED: [(&str, [&str; 3], &str); 2] = [
    ("file", ["/user.bin", "/tmp.bin", "/tmp.bin"], "/user.bin"),
    ("folder", ["/saves", "/old", "/old/a.sav"], "/saves/a.sav"),
];

#[test]
fn a_file_deleted_after_a_move_is_named_as_the_card_calls_it() {
    for (test, [from, to, gone], path) in MOVED {
        let steps = [step("move", &["old", from, "new", to]), step("deleteFile", &["file", gone])];
        let mut bench = placed(&format!("store-moves-and-deletes-{test}"), &[with_steps(&steps)], &PLAIN);
        bench.app.sd.mkdirs("/saves").unwrap();
        bench.app.sd.write_all(path, b"mine").unwrap();
        option(&mut bench, "Install");
        assert_eq!(red_lines(&mut bench), [format!("Deletes {}", server::paths::name(path))]);
        assert_eq!(red(&mut bench), [("Deletes".to_string(), path.to_string())]);
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!((asked(&mut bench), bench.app.store_runs()[0].look().phase), (None, Phase::Ended(Ok(()))));
        assert_eq!([path, gone].map(|path| on_card(&bench, path)), [None, None], "{test}");
    }
}

#[test]
fn a_start_up_file_deleted_after_a_move_reads_as_deleted() {
    let steps = [step("move", &["old", "/boot.firm", "new", "/x"]), step("deleteFile", &["file", "/x"])];
    let mut bench = placed("store-moves-start", &[with_steps(&steps)], &PLAIN);
    bench.app.sd.write_all("/boot.firm", b"luma").unwrap();
    option(&mut bench, "Install");
    assert_eq!(red_lines(&mut bench), ["Deletes a start-up file: boot.firm"]);
}

#[test]
fn an_archive_over_one_file_replaces_it() {
    let mine = "/3ds/mine.nds";
    let steps = [
        download("a.zip", "/a.zip"),
        step("extractFile", &["file", "/a.zip", "input", "^mine.nds", "output", mine]),
        step("deleteFile", &["file", "/a.zip"]),
    ];
    let mut bench = placed("store-unpacks-over", &[with_steps(&steps)], &PLAIN);
    let (new, facts) = told(&mut bench);
    assert_eq!((new[1].as_str(), value(&facts, "Unpacks into")), ("Unpacks into /3ds/mine.nds", Some(mine)));
    bench.press(Key::B);
    bench.app.sd.write_all(mine, b"my own").unwrap();
    let (over, facts) = told(&mut bench);
    assert_eq!((over[0].as_str(), red_lines(&mut bench).len()), ("Replaces mine.nds", 0));
    assert_eq!((value(&facts, "Replaces"), value(&facts, "Unpacks into")), (Some(mine), None));
}

/// Unpacks into `folder`, or onto one file, of an archive.
fn unpacks(from: &str, to: &str) -> [String; 3] {
    [
        download("a.zip", "/a.zip"),
        step("extractFile", &["file", "/a.zip", "input", from, "output", to]),
        step("deleteFile", &["file", "/a.zip"]),
    ]
}

#[test]
fn a_file_an_archive_covers_before_it_moves_is_named_as_replaced() {
    let (mine, there) = ("/lamp/lamp.3dsx", "/3ds/lamp.3dsx");
    let steps = [&unpacks("^lamp/", "/lamp/")[..], &[step("move", &["old", mine, "new", there])]].concat();
    let archive = zip_of(&[("lamp/lamp.3dsx", b"new")]);
    let mut bench = placed("store-unpacks-then-moves", &[with_steps(&steps)], &[PLAIN[0], ("a.zip", &archive)]);
    let (lines, _) = told(&mut bench);
    assert!(!lines.iter().any(|line| line.starts_with("Replaces")), "nothing is there: {lines:?}");
    bench.press(Key::B);
    bench.app.sd.mkdirs("/lamp").unwrap();
    bench.app.sd.write_all(mine, b"my own").unwrap();
    let (lines, facts) = told(&mut bench);
    assert_eq!(lines[0], "Replaces lamp.3dsx");
    assert_eq!((value(&facts, "Replaces"), value(&facts, "Unpacks into")), (Some(mine), Some("/lamp")));
    bench.press(Key::B);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    told(&mut bench);
    assert_eq!(red_lines(&mut bench), ["Replaces for good: lamp.3dsx"]);
    bench.press(Key::B);
    bench.app.update_settings(|settings| settings.undo_space = UndoSpace::default());
    told(&mut bench);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((asked(&mut bench), bench.app.store_runs()[0].look().phase), (None, Phase::Ended(Ok(()))));
    assert_eq!((on_card(&bench, mine), on_card(&bench, there).as_deref()), (None, Some(&b"new"[..])));
}

#[test]
fn an_archive_over_a_folder_that_moves_after_asks_about_its_files() {
    let steps = [&unpacks("^lamp/", "/lamp/")[..], &[step("move", &["old", "/lamp", "new", "/3ds/lamp"])]].concat();
    let archive = zip_of(&[("lamp/lamp.3dsx", b"new")]);
    let cases = [
        ("on", UndoSpace::default(), "Undo puts it back", Tone::Muted),
        ("off", no_undo(), "Undo cannot keep it: no way back", Tone::Bad),
    ];
    for (test, space, way_back, tone) in cases {
        let app = [with_steps(&steps)];
        let mut bench = placed(&format!("store-unpacks-then-moves-all-{test}"), &app, &[PLAIN[0], ("a.zip", &archive)]);
        bench.app.update_settings(|settings| settings.undo_space = space);
        bench.app.sd.mkdirs("/lamp").unwrap();
        bench.app.sd.write_all("/lamp/lamp.3dsx", b"my own").unwrap();
        let (lines, _) = told(&mut bench);
        assert!(lines.contains(&"Unpacks into /lamp".into()) && !lines.contains(&"Replaces lamp".into()), "{lines:?}");
        answer(&mut bench, Key::Y);
        let asked_first = question(&mut bench);
        let undone: Vec<_> = asked_first.lines.iter().filter(|line| line.text.starts_with("Undo")).collect();
        assert_eq!(undone.iter().map(|line| (line.text.as_str(), line.tone)).collect::<Vec<_>>(), [(way_back, tone)]);
        let facts = every_fact(&mut bench);
        assert!(facts.iter().any(|(_, value)| value == "/lamp/lamp.3dsx"), "{facts:?}");
        let is_yes = test == "off";
        answer(&mut bench, if is_yes { Key::Y } else { Key::B });
        finish(&mut bench);
        assert_eq!(asked(&mut bench), None, "{test}: one question tells it all");
        let mine = on_card(&bench, "/lamp/lamp.3dsx");
        assert_eq!(mine.as_deref(), (!is_yes).then_some(&b"my own"[..]), "{test}");
    }
}

#[test]
fn a_file_an_archive_covers_after_it_moved_is_named_before_the_run() {
    let mine = "/user.bin";
    let steps = [&[step("move", &["old", mine, "new", "/lamp/a.bin"])], &unpacks("^a.bin", "/lamp/a.bin")[..]].concat();
    let archive = zip_of(&[("a.bin", b"new")]);
    let mut bench = placed("store-moves-then-unpacks", &[with_steps(&steps)], &[PLAIN[0], ("a.zip", &archive)]);
    bench.app.sd.write_all(mine, b"my own").unwrap();
    told(&mut bench);
    assert_eq!(red_lines(&mut bench), ["Deletes user.bin"]);
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!((asked(&mut bench), bench.app.store_runs()[0].look().phase), (None, Phase::Ended(Ok(()))));
    assert_eq!((on_card(&bench, mine), on_card(&bench, "/lamp/a.bin").as_deref()), (None, Some(&b"new"[..])));
}

#[test]
fn a_folder_is_never_named_as_replaced() {
    let aside = step("move", &["old", "/lamp", "new", "/lamp-old"]);
    let onto = step("move", &["old", LANTERN, "new", "/lamp"]);
    let cases = [("aside", [&[aside], &unpacks("^lamp", "/lamp")[..]].concat()), ("onto", vec![onto])];
    for (test, steps) in cases {
        let mut bench = placed(&format!("store-folder-{test}"), &[with_steps(&steps)], &PLAIN);
        bench.app.sd.mkdirs("/lamp").unwrap();
        let (lines, facts) = told(&mut bench);
        assert!(!lines.iter().any(|line| line.starts_with("Replaces")), "{test}: {lines:?}");
        assert_eq!(value(&facts, "Unpacks into"), (test == "aside").then_some("/lamp"), "{facts:?}");
    }
}

#[test]
fn a_file_replaced_past_undo_is_red_and_one_undo_keeps_is_not() {
    let mine = "/3ds/mine.3dsx";
    let app = with_steps(&[download("lantern.3dsx", mine)]);
    let mut bench = placed("store-replaces-for-good", &[app], &PLAIN);
    bench.app.sd.write_all(mine, b"my own").unwrap();
    let (kept, _) = told(&mut bench);
    assert_eq!((kept[0].as_str(), red_lines(&mut bench).len()), ("Replaces mine.3dsx", 0));
    bench.press(Key::B);
    bench.app.update_settings(|settings| settings.undo_space = no_undo());
    option(&mut bench, "Install");
    assert_eq!(red_lines(&mut bench), ["Replaces for good: mine.3dsx"]);
    assert_eq!(red(&mut bench), [("Replaces for good".to_string(), mine.to_string())]);
}

#[test]
fn a_start_up_file_put_back_reads_as_changed() {
    let steps = [step("deleteFile", &["file", "/boot.firm"]), download("boot", "/boot.firm")];
    let mut bench = placed("store-start-again", &[with_steps(&steps)], &PLAIN);
    assert_eq!(told(&mut bench).0[0], "Changes a start-up file: boot.firm");
}

#[test]
fn a_plugin_for_every_title_reads_as_a_system_file() {
    let everywhere = "/luma/plugins/default.3gx";
    let app = with_steps(&[download("lantern.3gx", everywhere)]);
    let mut bench = placed("store-every-title", &[app], &PLAIN);
    let (told, facts) = told(&mut bench);
    assert_eq!(told[0], "Changes a system file: default.3gx");
    assert_eq!(value(&facts, "System file"), Some(everywhere));
    let sheet = prompt(&mut bench);
    assert_eq!(sheet.confirm.map(|yes| yes.label), Some("Install".into()), "{told:?}");
    assert_eq!(sheet.lines[0].tone, Tone::Warn);
}

#[test]
fn a_deleted_system_folder_reads_as_deleted() {
    let app = with_steps(&[step("rmdir", &["directory", "/luma"])]);
    let mut bench = placed("store-deletes-system", &[app], &PLAIN);
    let (told, facts) = told(&mut bench);
    assert_eq!(told[0], "Deletes a folder: luma");
    assert_eq!(facts.iter().filter(|(_, value)| value == "/luma").count(), 1, "{facts:?}");
}

#[test]
fn an_archive_over_a_folder_named_like_a_package_is_told() {
    let steps = [
        step("extractFile", &["file", LANTERN, "input", "", "output", "/lamp.cia"]),
        step("installCia", &["file", "/lamp.cia"]),
        step("deleteFile", &["file", "/lamp.cia"]),
    ];
    for is_folder in [false, true] {
        let mut bench = placed(&format!("store-package-folder-{is_folder}"), &[with_steps(&steps)], &PLAIN);
        if is_folder {
            bench.app.sd.mkdirs("/lamp.cia").unwrap();
        }
        let (_, facts) = told(&mut bench);
        assert_eq!(value(&facts, "Unpacks into"), is_folder.then_some("/lamp.cia"), "{facts:?}");
        assert_eq!(value(&facts, "Deletes folder"), None, "{facts:?}");
    }
}

#[test]
fn a_move_over_a_file_replaces_it() {
    let mine = "/3ds/mine.3dsx";
    let app = with_steps(&[step("move", &["old", LANTERN, "new", mine])]);
    let mut bench = placed("store-moves-over", &[app], &PLAIN);
    bench.app.sd.write_all(mine, b"my own").unwrap();
    let (told, facts) = told(&mut bench);
    assert!(told.iter().any(|line| line == "Replaces mine.3dsx"), "{told:?}");
    assert_eq!(value(&facts, "Replaces"), Some(mine));
    assert!(value(&facts, "Moves").is_some_and(|value| value.starts_with(LANTERN)), "{facts:?}");
}

#[test]
fn a_cut_names_deletions_first_and_says_that_it_goes_on() {
    let own = [
        download("lantern.3dsx", LANTERN),
        step("deleteFile", &["file", NOTES]),
        step("rmdir", &["directory", "/3ds/saves"]),
    ];
    let more = [script("b", &[download("b", "/b")]), script("c", &[download("c", "/c")])].concat();
    let app = Made { details: format!("{}{more}", script("a", &own)), ..lantern("") };
    let mut bench = placed("store-cut", &[app], &[]);
    bench.app.sd.mkdirs("/3ds/saves").unwrap();
    bench.app.sd.write_all(NOTES, b"mine").unwrap();
    let (told, facts) = told(&mut bench);
    assert_eq!(told, ["Deletes notes.txt", "Deletes a folder: saves", "More on the top screen"]);
    assert_eq!(value(&facts, "Deletes folder"), Some("/3ds/saves"));
}

/// The lines about `/boot.firm`, written after payloads called `names`.
fn told_of_start_files(test: &str, names: [&str; 3]) -> Vec<String> {
    let mut steps: Vec<String> = names.iter().map(|name| download(name, &format!("/luma/payloads/{name}"))).collect();
    steps.push(download("boot", "/boot.firm"));
    told(&mut placed(test, &[with_steps(&steps)], &[])).0
}

#[test]
fn every_start_up_file_is_named_and_the_boot_file_first() {
    let lines = told_of_start_files("store-start-names", ["GodMode9.firm", "netloader.firm", "slot-b.firm"]);
    assert_eq!(lines[0], "Changes start-up files: boot.firm, GodMode9.firm, netloader.firm, slot-b.firm");
}

#[test]
fn start_up_files_past_the_room_are_said_to_go_on() {
    let names = ["long-named-payload-one.firm", "long-named-payload-two.firm", "long-named-payload-three.firm"];
    let lines = told_of_start_files("store-start-cut", names);
    assert_eq!(lines[0], "Changes start-up files: boot.firm,");
    assert_eq!(lines.last().map(String::as_str), Some("More on the top screen"));
}
