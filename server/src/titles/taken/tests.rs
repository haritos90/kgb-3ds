#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::cell::Cell;
use std::path::PathBuf;

use super::*;
use crate::card::write_whole;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::storage::STORE_FILE;
use crate::store::note::Notes;

const TOOL: &str = "/3ds/Tool/Tool.3dsx";

/// A card where each of `paths` holds four bytes.
fn card(name: &str, paths: &[&str]) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/taken-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds").join(crate::ID)).unwrap();
    for path in paths {
        let path = root.join(&path[1..]);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"data").unwrap();
    }
    HostFs::new(&root).unwrap()
}

/// Writes the Store's note `text`, each file as it stands.
fn write_note(fs: &HostFs, text: &str) {
    let line = |line: &str| match line.strip_prefix("+\t").map(|path| fs.stat(path).unwrap()) {
        Some(found) => format!("{line}\t{}/{}\n", found.size, found.mtime.unwrap()),
        None => format!("{line}\n"),
    };
    write_whole(fs, STORE_FILE, text.lines().map(line).collect::<String>().as_bytes()).unwrap();
}

fn release(name: &str, files: &[&str]) -> Release {
    Release { name: name.into(), files: files.iter().map(ToString::to_string).collect(), ..Release::default() }
}

fn program(path: &str) -> HomebrewFile {
    HomebrewFile { path: path.into(), ..HomebrewFile::default() }
}

/// Paths beside the program, listed, and left.
fn taken(fs: &HostFs, files: &[&str]) -> [Vec<String>; 3] {
    taken_beside(fs, files, &[])
}

/// As `taken`, while other apps list the paths of `others`.
fn taken_beside(fs: &HostFs, files: &[&str], others: &[&str]) -> [Vec<String>; 3] {
    let (state, others) = (State::new(Settings::default()), others.iter().map(ToString::to_string).collect::<Vec<_>>());
    let (app, noted) = (release("Tool", files), || Notes::default().read(fs, &state));
    let taken = Taken::read(fs, &HostSystem::default(), &state, TOOL, Some(&app), &others, noted);
    let paths = |files: &[roms::Removal]| files.iter().map(|file| file.path.clone()).collect();
    assert!(taken.files().all(|file| file.size == 4));
    [paths(&taken.beside), paths(&taken.listed), taken.left]
}

fn is_named(releases: &[Release], path: &str, programs: &[&str]) -> bool {
    let programs: Vec<HomebrewFile> = programs.iter().map(|path| program(path)).collect();
    app_of(releases, &program(path), programs.iter()).is_some()
}

#[test]
fn an_app_is_known_by_its_file_alone() {
    let releases = [
        release("Tool", &["%3DSX%/Tool.3dsx", "/tool.nds"]),
        release("One", &["%3DSX%/shared.3dsx"]),
        release("Two", &["%3DSX%/shared.3dsx"]),
    ];
    assert!(is_named(&releases, TOOL, &[TOOL, "/3ds/Other.3dsx"]));
    assert!(is_named(&releases, "/3ds/tool.3DSX", &[]));
    assert!(!is_named(&releases, "/3ds/Other.3dsx", &[]), "the table does not know it");
    assert!(!is_named(&releases, "/3ds/shared.3dsx", &[]), "two apps have it");
    assert!(!is_named(&releases, TOOL, &[TOOL, "/3ds/tool.3dsx"]), "a copy needs the files");
}

#[test]
fn a_program_takes_the_files_its_app_lists() {
    let fs = card("listed", &[TOOL, "/3ds/Tool/Tool.smdh", "/3ds/extra.bin", "/tool.dat", "/3ds/Tool/notes.txt"]);
    let files = ["%3DSX%/Tool/Tool.3dsx", "%3DSX%/extra.bin", "/tool.dat", "/gone.dat", "/TOOL.dat"];
    let [beside, listed, left] = taken(&fs, &files);
    assert_eq!(beside, ["/3ds/Tool/Tool.smdh"]);
    assert_eq!((listed, left.len()), (vec!["/3ds/extra.bin".to_string(), "/tool.dat".into()], 0));
}

#[test]
fn a_listed_icon_file_is_taken_once() {
    let fs = card("once", &[TOOL, "/3ds/Tool/Tool.smdh"]);
    let [beside, listed, _] = taken(&fs, &["%3DSX%/Tool/Tool.3dsx", "%3DSX%/Tool/Tool.smdh"]);
    assert_eq!((beside.len(), listed), (0, vec!["/3ds/Tool/Tool.smdh".to_string()]));
}

#[test]
fn start_files_folders_and_the_apps_own_program_stay() {
    let own = format!("/3ds/{}.3dsx", crate::ID);
    let fs = card("stays", &[TOOL, "/boot.3dsx", "/boot.firm", "/luma/payloads/tool.firm", "/full/data", &own]);
    let files = ["%3DSX%/Tool.3dsx", "/boot.3dsx", "/boot.firm", "/luma/payloads/tool.firm", "/full", &own];
    let [_, listed, left] = taken(&fs, &files);
    assert_eq!(listed, [TOOL; 0]);
    assert_eq!(left, ["/boot.3dsx", "/boot.firm", "/luma/payloads/tool.firm", &own]);
}

#[test]
fn a_file_another_apps_script_placed_stays() {
    let fs = card("held", &[TOOL, "/tool.nds", "/shared.nds"]);
    let note = "run\t\tOther\ta\tv1\t2026-01-01\t5\n+\t/shared.nds\nrun\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/tool.nds\n";
    write_note(&fs, note);
    let [_, listed, left] = taken(&fs, &["%3DSX%/Tool.3dsx", "/tool.nds", "/shared.nds"]);
    assert_eq!((listed, left), (vec!["/tool.nds".to_string()], vec!["/shared.nds".to_string()]));
}

#[test]
fn a_file_an_unfinished_run_of_another_app_placed_stays_and_an_own_one_goes() {
    let fs = card("unfinished", &[TOOL, "/tool.nds", "/shared.nds"]);
    let run = |app: &str, path: &str| format!("part\t\t{app}\ta\tv1\t2026-01-01\t5\n+\t{path}\n");
    let note = [run("Other", "/shared.nds"), run("Tool", "/tool.nds")].concat();
    write_note(&fs, &note);
    let [_, listed, left] = taken(&fs, &["%3DSX%/Tool.3dsx", "/tool.nds", "/shared.nds"]);
    assert_eq!((listed, left), (vec!["/tool.nds".to_string()], vec!["/shared.nds".to_string()]));
}

#[test]
fn a_persons_file_that_an_unfinished_run_moved_stays() {
    let fs = card("moved", &[TOOL, "/tool.nds", "/tool-dsi.nds", "/3ds/data/own.nds"]);
    let run = "part\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/tool-dsi.nds\n";
    let moves = [("/mine.nds", "/tool.nds"), ("/gone.nds", "/tool-dsi.nds"), ("/old", "/3ds/data")];
    let moves = moves.map(|(from, to)| format!(">\t{from}\t{to}\n")).concat();
    write_note(&fs, &(run.to_string() + &moves));
    let [_, listed, left] = taken(&fs, &["%3DSX%/Tool.3dsx", "/tool.nds", "/tool-dsi.nds", "%3DSX%/data/own.nds"]);
    // The run itself placed the second one later.
    assert_eq!(listed, ["/tool-dsi.nds"]);
    assert_eq!(left, ["/tool.nds", "/3ds/data/own.nds"]);
}

/// Programs listed beside `TOOL`, and their own two files.
const OTHERS: [&str; 7] = [
    "/3ds/Wide/Wide.3dsx",
    "/3ds/Data/tool.nds",
    "/tool.cia",
    "/tool.dsi",
    "/3ds/Wide/Wide.smdh",
    "/3ds/Wide/wide.XML",
    "/3ds/Data/tool.xml",
];

#[test]
fn another_listed_program_stays_with_its_own_two_files() {
    let fs =
        card("others", &[&[TOOL, "/3ds/Tool/Tool.smdh", "/tool/data.bin", "/3ds/Tool/Tool.xml"], &OTHERS[..]].concat());
    let own = ["%3DSX%/Tool/Tool.3dsx", "/tool/data.bin", "%3DSX%/Tool/Tool.xml"];
    let [beside, listed, left] = taken(&fs, &[&own, &OTHERS[..]].concat());
    assert_eq!(beside, ["/3ds/Tool/Tool.smdh"]);
    assert_eq!(listed, ["/tool/data.bin", "/3ds/Tool/Tool.xml"]);
    assert_eq!(left, OTHERS);
    // Files beside it that no row lists stay unsaid.
    let [beside, listed, left] = taken(&fs, &[&own, &OTHERS[..1]].concat());
    assert_eq!((beside.len(), listed.len(), left), (1, 2, vec![OTHERS[0].to_string()]));
}

#[test]
fn another_program_that_a_run_of_the_app_placed_goes_with_its_own_two_files_and_folder() {
    let sides = ["/3ds/Wide/Wide.smdh", "/3ds/Wide/wide.XML"];
    let fs = card("noted-program", &[&[TOOL, "/3ds/Wide/Wide.3dsx", "/3ds/Data/tool.nds"], &sides[..]].concat());
    let note = "run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/3ds/Wide/Wide.3dsx\n";
    write_note(&fs, note);
    let files = ["%3DSX%/Tool.3dsx", "%3DSX%/Wide/Wide.3dsx", "%3DSX%/Data/tool.nds"];
    let [mut beside, listed, left] = taken(&fs, &files);
    beside.sort();
    assert_eq!((beside, listed), (sides.map(String::from).to_vec(), vec!["/3ds/Wide/Wide.3dsx".to_string()]));
    assert_eq!(left, ["/3ds/Data/tool.nds"], "no run placed it");
    let (app, state) = (release("Tool", &files), State::new(Settings::default()));
    let noted = || Notes::default().read(&fs, &state);
    let taken = Taken::read(&fs, &HostSystem::default(), &state, TOOL, Some(&app), &[], noted);
    assert_eq!(taken.folders(TOOL), ["/3ds/Tool", "/3ds/Wide"], "a game's folder is not taken");
}

#[test]
fn a_file_that_another_app_here_lists_stays() {
    let fs = card("shared", &[TOOL, "/shared/core.bin", "/shared/own.bin"]);
    let files = ["%3DSX%/Tool/Tool.3dsx", "/shared/core.bin", "/shared/own.bin"];
    let core = vec!["/shared/core.bin".to_string()];
    let [_, listed, left] = taken_beside(&fs, &files, &["/3ds/Other.3dsx", "/Shared/core.BIN"]);
    assert_eq!((listed, left), (vec!["/shared/own.bin".to_string()], core.clone()));
    let note = "run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/shared/core.bin\n";
    write_note(&fs, note);
    assert_eq!(taken_beside(&fs, &files, &["/shared/core.bin"])[2], core, "its own run placed it for both");
}

#[test]
fn another_programs_icon_file_held_by_another_app_stays() {
    let fs = card("others-held", &[TOOL, "/3ds/Wide.3dsx", "/3ds/Wide.smdh", "/3ds/Wide.xml"]);
    let run = |app: &str, path: &str| format!("run\t\t{app}\ta\tv1\t2026-01-01\t5\n+\t{path}\n");
    let note = [run("Other", "/3ds/Wide.smdh"), run("Tool", "/3ds/Wide.3dsx")].concat();
    write_note(&fs, &note);
    let [beside, listed, _] = taken(&fs, &["%3DSX%/Tool.3dsx", "%3DSX%/Wide.3dsx"]);
    assert_eq!((beside, listed), (vec!["/3ds/Wide.xml".to_string()], vec!["/3ds/Wide.3dsx".to_string()]));
}

#[test]
fn an_unknown_program_takes_only_its_own_two_files() {
    let fs = card("unknown", &[TOOL, "/3ds/Tool/Tool.xml", "/tool.nds"]);
    let is_asked = Cell::new(false);
    let noted = || {
        is_asked.set(true);
        Ok(Noted::default())
    };
    let state = State::new(Settings::default());
    let taken = Taken::read(&fs, &HostSystem::default(), &state, TOOL, None, &[], noted);
    assert!(!is_asked.get(), "the note is read for a listed app alone");
    assert_eq!((taken.beside.len(), taken.listed.len(), taken.left.len()), (1, 0, 0));
}
