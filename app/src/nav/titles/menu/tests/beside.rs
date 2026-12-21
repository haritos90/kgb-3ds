//! A program's icon and description files go with it.

use super::{choose_delete, ended, on_programs, reading};
use crate::language;
use crate::nav::tests::{confirm, prompt};
use crate::nav::titles::launch::tests::program;
use crate::tests::Bench;
use crate::whole::FsExt;

const TOOL: &str = "/3ds/Tool/Tool.3dsx";
/// Each file beside the program holds this many bytes.
const BESIDE_BYTES: usize = 300;

/// Deletes `path` with `others` beside it; the asked Size.
fn deleted(test: &str, path: &str, others: &[&str]) -> (Bench, String) {
    let mut bench = on_programs(test, &[path], server::paths::name(path));
    for other in others {
        bench.app.sd.mkdirs(server::paths::parent(other)).unwrap();
        bench.app.sd.write_all(other, &[0; BESIDE_BYTES]).unwrap();
    }
    choose_delete(&mut bench);
    let size = prompt(&mut bench).facts.first().map_or_default(|fact| fact.value.clone());
    let read = reading(bench.app.state.clone());
    confirm(&mut bench);
    assert_eq!(read.join().ok(), Some(true), "the job asked for the list");
    (bench, size)
}

/// The Size of the program with `n` files beside it.
fn whole(n: usize) -> String {
    language::size((program().len() + n * BESIDE_BYTES) as u64)
}

/// Which of `paths` are on the card.
fn present(bench: &Bench, paths: &[&str]) -> Vec<bool> {
    paths.iter().map(|path| bench.app.sd.stat(path).is_ok()).collect()
}

/// Undoes the last job; how many files came back.
fn undone(bench: &Bench) -> usize {
    let kept = ended(&bench.app.state).undo.expect("kept for undo");
    server::undo::restore(bench.app.sd.as_ref(), &bench.app.state, kept).unwrap().placed.len()
}

#[test]
fn an_icon_file_of_the_same_name_goes_with_its_program() {
    let all = [TOOL, "/3ds/Tool/Tool.smdh", "/3ds/Tool"];
    let (bench, size) = deleted("beside-smdh", TOOL, &["/3ds/Tool/Tool.smdh"]);
    assert_eq!((present(&bench, &all), size), (vec![false; 3], whole(1)));
    assert_eq!(undone(&bench), 2);
    assert_eq!(present(&bench, &all), [true; 3]);
}

#[test]
fn a_description_file_of_the_same_name_goes_with_its_program() {
    let all = [TOOL, "/3ds/Tool/Tool.xml", "/3ds/Tool"];
    let (bench, size) = deleted("beside-xml", TOOL, &["/3ds/Tool/Tool.xml"]);
    assert_eq!((present(&bench, &all), size), (vec![false; 3], whole(1)));
    assert_eq!(undone(&bench), 2);
    assert_eq!(present(&bench, &all), [true; 3]);
}

#[test]
fn both_go_whatever_their_case_and_the_size_adds_them_up() {
    let all = [TOOL, "/3ds/Tool/tool.SMDH", "/3ds/Tool/TOOL.xml", "/3ds/Tool"];
    let (bench, size) = deleted("beside-both", TOOL, &["/3ds/Tool/tool.SMDH", "/3ds/Tool/TOOL.xml"]);
    assert_eq!((present(&bench, &all), size), (vec![false; 4], whole(2)));
    assert_eq!(undone(&bench), 3);
    assert_eq!(present(&bench, &all), [true; 4]);
}

#[test]
fn a_program_with_neither_goes_alone_with_its_folder() {
    let all = [TOOL, "/3ds/Tool"];
    let (bench, size) = deleted("beside-neither", TOOL, &[]);
    assert_eq!((present(&bench, &all), size), (vec![false; 2], whole(0)));
    assert_eq!(undone(&bench), 1);
    assert_eq!(present(&bench, &all), [true; 2]);
}

#[test]
fn another_file_in_the_folder_stays_and_keeps_the_folder() {
    let gone = [TOOL, "/3ds/Tool/Tool.smdh", "/3ds/Tool/Tool.xml"];
    let kept = ["/3ds/Tool/notes.txt", "/3ds/Tool/Tool.png", "/3ds/Tool/Tool.smdh.bak", "/3ds/Tool"];
    let others = ["/3ds/Tool/Tool.smdh", "/3ds/Tool/Tool.xml", kept[0], kept[1], kept[2]];
    let (bench, size) = deleted("beside-left", TOOL, &others);
    assert_eq!((present(&bench, &gone), present(&bench, &kept)), (vec![false; 3], vec![true; 4]));
    assert_eq!(size, whole(2));
    assert_eq!(undone(&bench), 3);
    assert_eq!(present(&bench, &gone), [true; 3]);
}

#[test]
fn another_programs_icon_file_is_not_taken() {
    let gone = [TOOL, "/3ds/Tool/Tool.smdh"];
    let kept = ["/3ds/Tool/Other.smdh", "/3ds/Tool/Tool2.xml", "/3ds/Tool"];
    let (bench, size) = deleted("beside-other", TOOL, &["/3ds/Tool/Tool.smdh", kept[0], kept[1]]);
    assert_eq!((present(&bench, &gone), present(&bench, &kept)), (vec![false; 2], vec![true; 3]));
    assert_eq!(size, whole(1));
    assert_eq!(undone(&bench), 2);
    assert_eq!(present(&bench, &gone), [true; 2]);
}

#[test]
fn a_program_straight_in_3ds_loses_its_two_files_and_never_the_folder() {
    let lone = "/3ds/Lone.3dsx";
    let gone = [lone, "/3ds/Lone.smdh", "/3ds/Lone.xml"];
    let (bench, size) = deleted("beside-3ds", lone, &["/3ds/Lone.smdh", "/3ds/Lone.xml"]);
    assert_eq!((present(&bench, &gone), present(&bench, &["/3ds"])), (vec![false; 3], vec![true]));
    assert_eq!(size, whole(2));
    assert_eq!(undone(&bench), 3);
    assert_eq!(present(&bench, &gone), [true; 3]);
    let (bench, _) = deleted("beside-3ds-other", lone, &["/3ds/Lone.smdh", "/3ds/Different.smdh"]);
    assert_eq!(present(&bench, &[lone, "/3ds/Lone.smdh", "/3ds/Different.smdh", "/3ds"]), [false, false, true, true]);
}
