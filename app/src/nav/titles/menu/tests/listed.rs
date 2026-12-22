//! A program's Delete takes the files its app lists.

use server::config::UndoSpace;
use server::state::{JobEnd, Kind, Subject};
use server::storage::{RELEASES_FILE, STORE_FILE};
use ui::lang::Label;
use ui::model::{Prompt, Tone};
use ui::screens::SHEET_LINE_ROWS;

use super::{choose_delete, ended, on_card, reading};
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::program;
use crate::tests::{Bench, row, table_of};

const TOOL: &str = "/3ds/Tool/Tool.3dsx";
const OWN: &str = "%3DSX%/Tool/Tool.3dsx";

/// The homebrew table, its one app `Tool` listing `files`.
fn table(files: &[&str]) -> (&'static str, Vec<u8>) {
    (RELEASES_FILE, table_of(&row("Tool", "v1.0", "", &files.join("|"))).into_bytes())
}

/// Tool selected on a card with `others` and its table.
fn on_tool(test: &str, others: &[&str], listed: &[&str]) -> Bench {
    let files = [&[OWN], listed].concat();
    let others = others.iter().map(|path| (*path, b"data".to_vec()));
    let card: Vec<_> = [table(&files), (TOOL, program())].into_iter().chain(others).collect();
    on_card(test, &card, "Tool")
}

fn asked(bench: &mut Bench) -> Prompt {
    choose_delete(bench);
    prompt(bench)
}

fn lines(prompt: &Prompt) -> Vec<&str> {
    prompt.lines.iter().map(|line| line.text.as_str()).collect()
}

fn button(prompt: &Prompt) -> &str {
    prompt.confirm.as_ref().map_or_default(|confirm| confirm.label.as_str())
}

/// Confirms the question and waits for the job's end.
fn delete(bench: &mut Bench) {
    let read = reading(bench.app.state.clone());
    confirm(bench);
    assert_eq!(read.join().ok(), Some(true), "the job asked for the list");
}

/// Which of `paths` are on the card.
fn present<'a>(bench: &Bench, paths: &[&'a str]) -> Vec<&'a str> {
    paths.iter().copied().filter(|path| bench.app.sd.stat(path).is_ok()).collect()
}

/// Puts back what the last job took, in one step.
fn undo(bench: &Bench) -> usize {
    let kept = ended(&bench.app.state).undo.expect("kept for undo");
    server::undo::restore(bench.app.sd.as_ref(), &bench.app.state, kept).unwrap().placed.len()
}

fn no_undo(bench: &Bench) {
    let settings = server::config::Settings { undo_space: UndoSpace::OFF, ..bench.app.state.settings() };
    bench.app.state.set_settings(settings);
}

#[test]
fn one_listed_file_is_named_goes_and_comes_back_with_the_program() {
    let all = [TOOL, "/tool.nds", "/3ds/Tool"];
    let mut bench = on_tool("listed-one", &["/tool.nds"], &["/tool.nds"]);
    let asked = asked(&mut bench);
    let size = language::size(program().len() as u64 + 4);
    let expected = ("Delete 2 items?".to_string(), format!("Tool · {size}"));
    let (title, name, listed) = words(&asked);
    assert_eq!(((title, name), listed), (expected, vec![TOOL.to_string(), "/tool.nds".into()]));
    assert!(asked.lines.iter().all(|line| line.is_path) && asked.is_dangerous && asked.facts.is_empty());
    assert_eq!((button(&asked), asked.cancel.label.as_str()), ("Delete", "Keep"));
    assert_eq!(present(&bench, &all), all, "nothing goes before the answer");
    delete(&mut bench);
    assert_eq!(present(&bench, &all), [""; 0]);
    let done = ended(&bench.app.state);
    let job = (done.job.kind, done.job.subject, done.end);
    assert_eq!(job, (Kind::Uninstall, Subject::Title("Tool".into()), JobEnd::Done));
    assert_eq!(undo(&bench), 2);
    assert_eq!(present(&bench, &all), all);
}

#[test]
fn three_listed_files_and_the_icon_file_are_all_named() {
    let icon = "/3ds/Tool/Tool.smdh";
    let listed = ["/extra.3dsx", "/tool.nds", "/tool-dsi.nds"];
    let mut bench = on_tool("listed-three", &["/extra.3dsx", "/tool.nds", "/tool-dsi.nds", icon], &listed);
    let asked = asked(&mut bench);
    let all = [TOOL, icon, "/extra.3dsx", "/tool.nds", "/tool-dsi.nds"];
    assert_eq!((asked.title.as_str(), lines(&asked)), ("Delete 5 items?", all.to_vec()));
    delete(&mut bench);
    assert_eq!(present(&bench, &all), [""; 0]);
    assert_eq!(undo(&bench), 5);
    assert_eq!(present(&bench, &all), all);
}

#[test]
fn deleting_an_apps_other_program_takes_the_first_one_too() {
    let extra = "/3ds/Extra.3dsx";
    let mut bench = on_tool("listed-other", &[extra], &["%3DSX%/Extra.3dsx"]);
    // Both rows bear the app's name; the first is chosen.
    assert_eq!(lines(&asked(&mut bench)), [extra, TOOL]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[extra, TOOL, "/3ds/Tool", "/3ds"]), ["/3ds/Tool", "/3ds"]);
}

#[test]
fn more_files_than_rows_are_counted_and_all_go() {
    let paths: Vec<String> = (1..=9).map(|at| format!("/tool-{at}.nds")).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let mut bench = on_tool("listed-many", &paths, &paths);
    let asked = asked(&mut bench);
    let shown = [&[TOOL], &paths[..4], &["… and 5 more"]].concat();
    assert_eq!((asked.title.as_str(), lines(&asked)), ("Delete 10 items?", shown));
    assert_eq!(asked.lines.len(), SHEET_LINE_ROWS);
    delete(&mut bench);
    assert_eq!(present(&bench, &paths), [""; 0]);
    assert_eq!(undo(&bench), 10);
}

#[test]
fn a_file_another_app_placed_and_a_start_file_are_named_and_stay() {
    let kept = ["/boot.3dsx", "/shared.nds"];
    let files = [table(&[OWN, "/tool.nds", kept[0], kept[1]]), (TOOL, program()), ("/tool.nds", vec![0; 4])];
    let note = b"run\t\tOther\ta\tv1\t2026-01-01\t5\n+\t/shared.nds\n".to_vec();
    let others = [(kept[0], program()), (kept[1], vec![0; 4]), (STORE_FILE, note)];
    let card: Vec<_> = files.into_iter().chain(others).collect();
    let mut bench = on_card("listed-stays", &card, "Tool");
    let asked = asked(&mut bench);
    assert_eq!(asked.title, "Delete 2 items?");
    assert_eq!(lines(&asked), [TOOL, "/tool.nds", "Stays:", "/boot.3dsx, /shared.nds"]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[TOOL, "/tool.nds"]), [""; 0]);
    assert_eq!(present(&bench, &kept), kept);
}

#[test]
fn with_only_a_start_file_listed_the_question_adds_that_it_stays() {
    let mut bench = on_tool("listed-start", &["/boot.3dsx"], &["/boot.3dsx"]);
    let asked = asked(&mut bench);
    assert_eq!((asked.title.as_str(), asked.name.as_str(), asked.facts.len()), ("Delete?", "Tool.3dsx", 1));
    assert_eq!(lines(&asked), ["Stays:", "/boot.3dsx"]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[TOOL, "/boot.3dsx"]), ["/boot.3dsx"]);
}

#[test]
fn folders_that_hold_anything_stay() {
    let others = ["/3ds/Tool/notes.txt", "/data/tool.nds", "/data/own.txt", "/full/own.txt"];
    let mut bench = on_tool("listed-folders", &others, &["/data/tool.nds", "/full"]);
    let asked = asked(&mut bench);
    assert_eq!(lines(&asked), [TOOL, "/data/tool.nds"]);
    delete(&mut bench);
    let all = [TOOL, others[0], others[1], others[2], others[3]];
    assert_eq!(present(&bench, &all), [others[0], others[2], others[3]]);
}

#[test]
fn what_undo_cannot_keep_goes_only_by_a_button_that_says_forever() {
    let mut bench = on_tool("listed-lost", &["/tool.nds"], &["/tool.nds"]);
    no_undo(&bench);
    let asked = asked(&mut bench);
    let forever = language::string(Label::PromptModsForever);
    assert_eq!(lines(&asked), [forever.as_str(), TOOL, "/tool.nds"]);
    assert_eq!((asked.lines[0].tone, button(&asked)), (Tone::Bad, "Delete forever"));
    delete(&mut bench);
    assert_eq!(present(&bench, &[TOOL, "/tool.nds"]), [""; 0]);
    assert!(ended(&bench.app.state).undo.is_none());
}

#[test]
fn nothing_goes_when_undo_shrinks_after_the_question() {
    let all = [TOOL, "/tool.nds"];
    let mut bench = on_tool("listed-shrunk", &["/tool.nds"], &["/tool.nds"]);
    assert_eq!(button(&asked(&mut bench)), "Delete");
    no_undo(&bench);
    confirm(&mut bench);
    assert_eq!(present(&bench, &all), all);
    let refused = JobEnd::Failed(server::failure::Failure::UndoNeeded.into());
    assert_eq!(ended(&bench.app.state).end, refused);
}

#[test]
fn a_program_the_table_does_not_know_or_that_has_a_copy_goes_alone() {
    let mut files = vec![table(&["%3DSX%/Else.3dsx", "/tool.nds"]), (TOOL, program()), ("/tool.nds", vec![0; 4])];
    for (test, shown) in [("listed-unknown", "Tool.3dsx"), ("listed-copy", "Tool")] {
        let mut bench = on_card(test, &files, shown);
        let (title, name, lines) = words(&asked(&mut bench));
        assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Delete?", "Tool.3dsx", 0), "{test}");
        delete(&mut bench);
        assert_eq!(present(&bench, &["/tool.nds"]), ["/tool.nds"], "{test}");
        files[0] = table(&[OWN, "/tool.nds"]);
        files.push(("/3ds/Copy/Tool.3dsx", program()));
    }
}
