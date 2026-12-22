#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::path::PathBuf;

use super::*;
use crate::card::write_whole;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::storage::STORE_FILE;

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

fn release(name: &str, files: &[&str]) -> Release {
    Release { name: name.into(), files: files.iter().map(ToString::to_string).collect(), ..Release::default() }
}

fn program(path: &str) -> HomebrewFile {
    HomebrewFile { path: path.into(), ..HomebrewFile::default() }
}

/// Paths beside the program, listed, and left.
fn taken(fs: &HostFs, files: &[&str]) -> [Vec<String>; 3] {
    let state = State::new(Settings::default());
    let app = release("Tool", files);
    let taken = Taken::read(fs, &HostSystem::default(), &state, TOOL, Some(&app));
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
    let fs = card("listed", &[TOOL, "/3ds/Tool/Tool.smdh", "/3ds/Extra.3dsx", "/tool.nds", "/3ds/Tool/notes.txt"]);
    let files = ["%3DSX%/Tool/Tool.3dsx", "%3DSX%/Extra.3dsx", "/tool.nds", "/gone.nds", "/TOOL.nds"];
    let [beside, listed, left] = taken(&fs, &files);
    assert_eq!(beside, ["/3ds/Tool/Tool.smdh"]);
    assert_eq!((listed, left.len()), (vec!["/3ds/Extra.3dsx".to_string(), "/tool.nds".into()], 0));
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
    write_whole(&fs, STORE_FILE, note.as_bytes()).unwrap();
    let [_, listed, left] = taken(&fs, &["%3DSX%/Tool.3dsx", "/tool.nds", "/shared.nds"]);
    assert_eq!((listed, left), (vec!["/tool.nds".to_string()], vec!["/shared.nds".to_string()]));
}

#[test]
fn an_unknown_program_takes_only_its_own_two_files() {
    let fs = card("unknown", &[TOOL, "/3ds/Tool/Tool.xml", "/tool.nds"]);
    let taken = Taken::read(&fs, &HostSystem::default(), &State::new(Settings::default()), TOOL, None);
    assert_eq!((taken.beside.len(), taken.listed.len(), taken.left.len()), (1, 0, 0));
}
