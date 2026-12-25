//! Update all over an added store's app placed by hand.

use super::placing::zip;
use super::*;

const PROGRAM: &str = "/3ds/able/able.3dsx";
const DATA: &str = "/3ds/able/data/one.bin";

/// Puts a file at `path` as another tool would.
fn put(bench: &mut Bench, path: &str) {
    bench.app.sd.write_all(path, b"old").unwrap();
    bench.nav.titles.reload_homebrew();
    settle(bench);
}

/// Able Hand, by hand, unpacks into `into`; Moth Radio noted.
fn unpacking(test: &str, into: &str) -> Bench {
    let steps = [
        format!(r#"{{"type":"downloadFile","file":"{FILES}/able.3dsx","output":"{PROGRAM}"}}"#),
        format!(r#"{{"type":"downloadFile","file":"{FILES}/data.zip","output":"/data.zip"}}"#),
        format!(r#"{{"type":"extractFile","file":"/data.zip","input":"","output":"{into}"}}"#),
        r#"{"type":"deleteFile","file":"/data.zip"}"#.into(),
    ];
    let more = r#""author":"Ivo Penn","installed_files":["/3ds/able/able.3dsx"],"console":"3DS""#;
    let scripts = format!(r#""able.3dsx":[{}]"#, steps.join(","));
    let (able, radio) = (Sold { more, scripts, ..sold("Able Hand") }, sold("Moth Radio"));
    let mut bench = shop(test, &[able.clone(), radio.clone()]);
    serve(&bench, &format!("{FILES}/able.3dsx"), "new");
    serve(&bench, &format!("{FILES}/data.zip"), zip("one.bin", b"new"));
    go_to(&mut bench, "Moth Radio");
    run(&mut bench, "Install");
    finish(&mut bench);
    bench.app.sd.mkdirs("/3ds/able/data").unwrap();
    put(&mut bench, PROGRAM);
    let newer = shelf(SHELF, 2, &[able, Sold { version: "1.1.0", ..radio }]);
    // A later day tells that the found file is older.
    serve(&bench, LINK, newer.replace("2026-11-22", "2099-01-01"));
    option(&mut bench, "Check now");
    settle(&mut bench);
    let both = ["Able Hand", "Moth Radio"].map(|name| (name.to_string(), Standing::Update));
    assert_eq!(stands(&mut bench), both);
    bench
}

#[test]
fn an_archive_into_a_folder_that_holds_more_is_left_out() {
    for (at, into) in ["/", "/3ds/", "/3ds/able/", "/3ds/able/data/"].into_iter().enumerate() {
        let mut bench = unpacking(&format!("added-hand-folder-{at}"), into);
        option(&mut bench, "Update all");
        assert_eq!(prompt(&mut bench).title, "Update 2 apps?", "{into}: nothing else is there");
        answer(&mut bench, Key::B);
        put(&mut bench, DATA);
        option(&mut bench, "Update all");
        let sheet = prompt(&mut bench);
        assert_eq!((sheet.title.as_str(), sheet.name.as_str()), ("Update 1 app?", "Moth Radio"), "{into}");
        assert_eq!(value(&page(&mut bench), "Able Hand"), Some("Replaces files KGB did not put there"), "{into}");
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!(on_card(&bench, DATA).as_deref(), Some(&b"old"[..]), "{into}");
    }
}

/// Puzzle Lamp, whose store names `own` as its files.
fn naming(own: &'static str, to: &str) -> Sold {
    Sold { more: own, scripts: fetching("lamp", "lamp.bin", to), ..sold("Puzzle Lamp") }
}

/// Why Update all leaves `lamp` out beside Moth Radio.
fn left_out(bench: &mut Bench, lamp: Sold) -> Option<String> {
    go_to(bench, "Moth Radio");
    run(bench, "Install");
    finish(bench);
    let newer = shelf(SHELF, 9, &[lamp, Sold { version: "1.1.0", ..sold("Moth Radio") }]);
    serve(bench, LINK, newer.replace("2026-11-22", "2099-01-01"));
    option(bench, "Check now");
    settle(bench);
    let both = ["Moth Radio", "Puzzle Lamp"].map(|name| (name.to_string(), Standing::Update));
    assert_eq!(stands(bench), both);
    option(bench, "Update all");
    assert_eq!(prompt(bench).name, "Moth Radio");
    value(&page(bench), "Puzzle Lamp").map(str::to_string)
}

#[test]
fn a_persons_file_is_no_apps_because_its_store_says_so() {
    let save = "/roms/gba/game.sav";
    let own = r#""installed_files":["/roms/gba/game.sav"],"console":"3DS""#;
    let mut bench = shop("added-hand-save", &[sold("Moth Radio")]);
    serve(&bench, &format!("{FILES}/lamp.bin"), "new");
    bench.app.sd.mkdirs("/roms/gba").unwrap();
    put(&mut bench, save);
    assert_eq!(left_out(&mut bench, naming(own, save)).as_deref(), Some("Replaces files KGB did not put there"));
    assert_eq!(on_card(&bench, save).as_deref(), Some(&b"old"[..]));
}

#[test]
fn an_app_whose_file_no_script_places_needs_a_choice() {
    let mut bench = shop("added-hand-other", &[sold("Puzzle Lamp"), sold("Moth Radio")]);
    go_to(&mut bench, "Puzzle Lamp");
    run(&mut bench, "Install");
    finish(&mut bench);
    serve(&bench, &format!("{FILES}/lamp.bin"), "new");
    let lamp = naming(r#""console":"3DS""#, "/3ds/lamp.3dsx");
    assert_eq!(left_out(&mut bench, lamp).as_deref(), Some("Needs a choice"));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    assert_eq!(on_card(&bench, "/3ds/lamp.3dsx"), None);
}

#[test]
fn a_noted_app_takes_no_file_it_names_for_the_first_time() {
    let own = r#""installed_files":["/3ds/puzzle-lamp.3dsx","/3ds/other.3dsx"],"console":"3DS""#;
    let mut bench = shop("added-hand-new", &[sold("Puzzle Lamp"), sold("Moth Radio")]);
    go_to(&mut bench, "Puzzle Lamp");
    run(&mut bench, "Install");
    finish(&mut bench);
    put(&mut bench, "/3ds/other.3dsx");
    let to = |file: &str| {
        format!(r#"{{"type":"downloadFile","file":"{FILES}/puzzle-lamp.3dsx","output":"/3ds/{file}.3dsx"}}"#)
    };
    let scripts = format!(r#""puzzle-lamp.3dsx":[{},{}]"#, to("puzzle-lamp"), to("other"));
    let lamp = Sold { more: own, scripts, version: "2.0.0", ..sold("Puzzle Lamp") };
    assert_eq!(left_out(&mut bench, lamp).as_deref(), Some("Replaces files KGB did not put there"));
}

#[test]
fn a_title_that_no_run_noted_chooses_no_script() {
    // 1028101 is its unique ID.
    const STRANGE: u64 = 0x0004_0000_0FB0_0500;
    let steps = format!(
        r#"{{"type":"downloadFile","file":"{FILES}/lamp.cia","output":"/lamp.cia"}},{{"type":"installCia","file":"/lamp.cia"}}"#
    );
    let own = r#""title_ids":[1028101],"console":"3DS""#;
    let lamp = Sold { more: own, version: "60.0.0", scripts: format!(r#""lamp":[{steps}]"#), ..sold("Puzzle Lamp") };
    let mut bench = shop("added-hand-title", &[sold("Moth Radio")]);
    relist(&bench, &[app(STRANGE, "2.0.0")]);
    settle(&mut bench);
    assert_eq!(left_out(&mut bench, lamp).as_deref(), Some("Needs a choice"));
}

#[test]
fn an_app_placed_by_hand_is_updated_last() {
    let mut bench = unpacking("added-hand-last", "/3ds/");
    option(&mut bench, "Update all");
    let sheet = prompt(&mut bench);
    assert_eq!((sheet.name.as_str(), lines(&sheet)), ("Able Hand, Moth Radio", vec!["Replaces able.3dsx"]));
    assert_eq!(value(&page(&mut bench), "Replaces"), Some(PROGRAM));
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    let noted = bench.app.store_opener().noted().unwrap();
    let newest: Vec<&str> = noted.installed.iter().map(|run| run.app.as_str()).collect();
    assert_eq!(newest, ["Able Hand", "Moth Radio"], "the note holds the newest run first");
    assert_eq!(on_card(&bench, PROGRAM).as_deref(), Some(&b"new"[..]));
}
