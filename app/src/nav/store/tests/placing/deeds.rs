//! What a sheet tells of the files a script changes.

use super::*;

const PLAIN: [(&str, &[u8]); 1] = [("lantern.3dsx", b"new")];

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
        step("deleteFile", &["file", "/3ds/notes.txt"]),
        step("rmdir", &["directory", "/3ds/saves"]),
    ];
    let more = [script("b", &[download("b", "/b")]), script("c", &[download("c", "/c")])].concat();
    let app = Made { details: format!("{}{more}", script("a", &own)), ..lantern("") };
    let mut bench = placed("store-cut", &[app], &[]);
    let (told, facts) = told(&mut bench);
    assert_eq!(told, ["Deletes notes.txt", "More on the top screen"]);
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
