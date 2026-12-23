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
        assert_eq!(value(&page(&mut bench), "Able Hand"), Some("Changes files it did not place"), "{into}");
        answer(&mut bench, Key::Y);
        finish(&mut bench);
        assert_eq!(on_card(&bench, DATA).as_deref(), Some(&b"old"[..]), "{into}");
    }
}

#[test]
fn an_app_placed_by_hand_is_updated_last() {
    let mut bench = unpacking("added-hand-last", "/3ds/");
    option(&mut bench, "Update all");
    assert_eq!(prompt(&mut bench).name, "Able Hand, Moth Radio");
    answer(&mut bench, Key::Y);
    finish(&mut bench);
    let noted = bench.app.store_opener().noted().unwrap();
    let newest: Vec<&str> = noted.installed.iter().map(|run| run.app.as_str()).collect();
    assert_eq!(newest, ["Able Hand", "Moth Radio"], "the note holds the newest run first");
    assert_eq!(on_card(&bench, PROGRAM).as_deref(), Some(&b"new"[..]));
}
