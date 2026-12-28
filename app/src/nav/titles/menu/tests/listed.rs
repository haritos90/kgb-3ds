//! A program's Delete takes the files its app lists.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::config::UndoSpace;
use server::platform::{Media, Starts, Title};
use server::state::{JobEnd, Kind, Subject};
use server::storage::{RELEASES_FILE, STORE_FILE};
use ui::lang::Label;
use ui::model::{Prompt, Tone};
use ui::screens::SHEET_LINE_ROWS;

use super::{choose_delete, ended, on_card, reading};
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::{pick, program};
use crate::platform::Platform;
use crate::tests::{Bench, row, table_of, wait_until};

const TOOL: &str = "/3ds/Tool/Tool.3dsx";
const OWN: &str = "%3DSX%/Tool/Tool.3dsx";
/// Two programs of one app, then the files beside each.
const PAIR: [&str; 6] = [
    TOOL,
    "/3ds/Wide/Wide.3dsx",
    "/3ds/Tool/Tool.smdh",
    "/3ds/Tool/Tool.xml",
    "/3ds/Wide/Wide.smdh",
    "/3ds/Wide/Wide.xml",
];

/// A run of the Store that placed the other program.
const PLACED_WIDE: &str = "run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/3ds/Wide/Wide.3dsx\n";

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
    read.join().unwrap();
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

fn set_undo(bench: &Bench, undo_space: UndoSpace) {
    let settings = server::config::Settings { undo_space, ..bench.app.state.settings() };
    bench.app.state.set_settings(settings);
}

#[test]
fn one_listed_file_is_named_goes_and_comes_back_with_the_program() {
    let all = [TOOL, "/tool.dat", "/3ds/Tool"];
    let mut bench = on_tool("listed-one", &["/tool.dat"], &["/tool.dat"]);
    let asked = asked(&mut bench);
    let size = language::size(program().len() as u64 + 4);
    let expected = ("Delete 2 items?".to_string(), format!("Tool · {size}"));
    let (title, name, listed) = words(&asked);
    assert_eq!(((title, name), listed), (expected, vec![TOOL.to_string(), "/tool.dat".into()]));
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
fn three_listed_files_are_named_and_the_icon_file_goes_unnamed() {
    let icon = "/3ds/Tool/Tool.smdh";
    let listed = ["/extra.dat", "/tool.dat", "/tool-dsi.dat"];
    let mut bench = on_tool("listed-three", &["/extra.dat", "/tool.dat", "/tool-dsi.dat", icon], &listed);
    let asked = asked(&mut bench);
    let all = [TOOL, "/extra.dat", "/tool.dat", "/tool-dsi.dat", icon];
    assert_eq!((asked.title.as_str(), lines(&asked)), ("Delete 4 items?", all[..4].to_vec()));
    let size = language::size(program().len() as u64 + 4 * 4);
    assert_eq!(asked.name, format!("Tool · {size}"), "the size counts the icon file");
    delete(&mut bench);
    assert_eq!(present(&bench, &all), [""; 0]);
    assert_eq!(undo(&bench), 5);
    assert_eq!(present(&bench, &all), all);
}

#[test]
fn another_listed_program_stays_and_is_named_whichever_goes() {
    let others = ["/3ds/Extra.3dsx", "/3ds/Extra.smdh", "/tool.nds", "/data/tool.dat"];
    let files = ["%3DSX%/Extra.3dsx", "%3DSX%/Extra.smdh", "/tool.nds", "/data/tool.dat"];
    let mut bench = on_tool("listed-other", &others, &files);
    // Both rows bear the app's name; the first is chosen.
    let asked = asked(&mut bench);
    assert_eq!(lines(&asked), [others[0], others[1], others[3], "Stays:", "/3ds/Tool/Tool.3dsx, /tool.nds"]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[&[TOOL], &others[..]].concat()), [TOOL, "/tool.nds"]);
}

#[test]
fn a_file_that_another_app_found_here_lists_stays() {
    let rows = [
        row("Tool", "v1.0", "", &format!("{OWN}|/shared.dat|/tool.dat")),
        row("Other", "v1.0", "", "%3DSX%/Other.3dsx|/shared.dat"),
    ];
    let shared = [
        (RELEASES_FILE, table_of(&rows.concat()).into_bytes()),
        (TOOL, program()),
        ("/shared.dat", vec![0; 4]),
        ("/tool.dat", vec![0; 4]),
    ];
    let mut bench = on_card("listed-shared-alone", &shared, "Tool");
    assert_eq!(lines(&asked(&mut bench)), [TOOL, "/shared.dat", "/tool.dat"], "no other app here needs it");
    let both: Vec<_> = shared.into_iter().chain([("/3ds/Other.3dsx", program())]).collect();
    let mut bench = on_card("listed-shared", &both, "Tool");
    assert_eq!(lines(&asked(&mut bench)), [TOOL, "/tool.dat", "Stays:", "/shared.dat"]);
    delete(&mut bench);
    assert_eq!(
        present(&bench, &[TOOL, "/tool.dat", "/shared.dat", "/3ds/Other.3dsx"]),
        ["/shared.dat", "/3ds/Other.3dsx"]
    );
}

/// Tool, a program the Store placed with it, and `others`.
fn on_two_programs(test: &str, others: &[(&str, usize)]) -> Bench {
    let sides = PAIR[2..].iter().map(|path| (*path, vec![0; 4]));
    let others = others.iter().map(|(path, size)| (*path, vec![0; *size]));
    let note = (STORE_FILE, PLACED_WIDE.as_bytes().to_vec());
    let programs = [table(&[OWN, "%3DSX%/Wide/Wide.3dsx"]), (PAIR[0], program()), (PAIR[1], program()), note];
    on_card(test, &programs.into_iter().chain(sides).chain(others).collect::<Vec<_>>(), "Tool")
}

#[test]
fn another_program_of_the_apps_run_goes_with_its_own_two_files_and_folder() {
    let mut bench = on_two_programs("listed-pair", &[]);
    let asked = asked(&mut bench);
    assert_eq!((asked.title.as_str(), lines(&asked)), ("Delete 2 items?", PAIR[..2].to_vec()));
    let size = language::size(2 * program().len() as u64 + 4 * 4);
    assert_eq!((asked.name.as_str(), button(&asked)), (format!("Tool · {size}").as_str(), "Delete"));
    delete(&mut bench);
    assert_eq!(present(&bench, &[&PAIR[..], &["/3ds/Tool", "/3ds/Wide"]].concat()), [""; 0]);
    assert_eq!(undo(&bench), PAIR.len());
    assert_eq!(present(&bench, &PAIR), PAIR);
}

#[test]
fn that_programs_folder_with_a_persons_file_stays() {
    let own = "/3ds/Wide/notes.txt";
    let mut bench = on_two_programs("listed-pair-notes", &[(own, 4)]);
    assert_eq!(lines(&asked(&mut bench)), PAIR[..2]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[&PAIR[..], &["/3ds/Tool", "/3ds/Wide", own]].concat()), ["/3ds/Wide", own]);
}

#[test]
fn an_unnamed_file_undo_cannot_keep_turns_the_question_red() {
    let least = UndoSpace::ALL.into_iter().filter(|space| *space != UndoSpace::OFF).min_by_key(|space| space.bytes());
    let undo_space = least.unwrap();
    let mut bench = on_two_programs("listed-pair-lost", &[(PAIR[4], undo_space.bytes() as usize + 1)]);
    set_undo(&bench, undo_space);
    let asked = asked(&mut bench);
    assert_eq!((asked.lines[0].tone, button(&asked)), (Tone::Bad, "Delete forever"));
    assert_eq!(lines(&asked)[1..], PAIR[..2]);
}

#[test]
fn unnamed_files_stay_too_when_undo_shrinks_after_the_question() {
    let mut bench = on_two_programs("listed-pair-shrunk", &[]);
    assert_eq!(button(&asked(&mut bench)), "Delete");
    set_undo(&bench, UndoSpace::OFF);
    confirm(&mut bench);
    assert_eq!(present(&bench, &PAIR), PAIR);
}

#[test]
fn more_files_than_rows_are_counted_and_all_go() {
    let paths: Vec<String> = (1..=9).map(|at| format!("/tool-{at}.dat")).collect();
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
    let kept = ["/boot.3dsx", "/shared.dat"];
    let files = [table(&[OWN, "/tool.dat", kept[0], kept[1]]), (TOOL, program()), ("/tool.dat", vec![0; 4])];
    // The other app's run may have ended well or not.
    for (test, kind) in [("listed-stays", "run"), ("listed-stays-unfinished", "part")] {
        let note = format!("{kind}\t\tOther\ta\tv1\t2026-01-01\t5\n+\t/shared.dat\n").into_bytes();
        let others = [(kept[0], program()), (kept[1], vec![0; 4]), (STORE_FILE, note)];
        let mut bench = on_card(test, &files.iter().cloned().chain(others).collect::<Vec<_>>(), "Tool");
        let asked = asked(&mut bench);
        assert_eq!(asked.title, "Delete 2 items?", "{test}");
        assert_eq!(lines(&asked), [TOOL, "/tool.dat", "Stays:", "/boot.3dsx, /shared.dat"], "{test}");
        delete(&mut bench);
        assert_eq!(present(&bench, &[TOOL, "/tool.dat"]), [""; 0], "{test}");
        assert_eq!(present(&bench, &kept), kept, "{test}");
    }
}

#[test]
fn with_only_a_start_file_listed_the_question_adds_that_it_stays() {
    let mut bench = on_tool("listed-start", &["/boot.3dsx"], &["/boot.3dsx"]);
    let asked = asked(&mut bench);
    assert_eq!((asked.title.as_str(), asked.name.as_str(), asked.facts.len()), ("Delete?", "Tool.3dsx", 1));
    assert_eq!(lines(&asked), ["Undo puts it back", "Stays:", "/boot.3dsx"]);
    delete(&mut bench);
    assert_eq!(present(&bench, &[TOOL, "/boot.3dsx"]), ["/boot.3dsx"]);
}

#[test]
fn folders_that_hold_anything_stay() {
    let others = ["/3ds/Tool/notes.txt", "/data/tool.dat", "/data/own.txt", "/full/own.txt"];
    let mut bench = on_tool("listed-folders", &others, &["/data/tool.dat", "/full"]);
    let asked = asked(&mut bench);
    assert_eq!(lines(&asked), [TOOL, "/data/tool.dat"]);
    delete(&mut bench);
    let all = [TOOL, others[0], others[1], others[2], others[3]];
    assert_eq!(present(&bench, &all), [others[0], others[2], others[3]]);
}

#[test]
fn what_undo_cannot_keep_goes_only_by_a_button_that_says_forever() {
    let mut bench = on_tool("listed-lost", &["/tool.dat"], &["/tool.dat"]);
    set_undo(&bench, UndoSpace::OFF);
    let asked = asked(&mut bench);
    let forever = language::counted(Label::PromptModsForever, 2);
    assert_eq!(lines(&asked), [forever.as_str(), TOOL, "/tool.dat"]);
    assert_eq!((asked.lines[0].tone, button(&asked)), (Tone::Bad, "Delete forever"));
    delete(&mut bench);
    assert_eq!(present(&bench, &[TOOL, "/tool.dat"]), [""; 0]);
    assert!(ended(&bench.app.state).undo.is_none());
}

#[test]
fn nothing_goes_when_undo_shrinks_after_the_question() {
    let all = [TOOL, "/tool.dat"];
    let mut bench = on_tool("listed-shrunk", &["/tool.dat"], &["/tool.dat"]);
    assert_eq!(button(&asked(&mut bench)), "Delete");
    set_undo(&bench, UndoSpace::OFF);
    confirm(&mut bench);
    assert_eq!(present(&bench, &all), all);
    let refused = JobEnd::Failed(server::failure::Failure::UndoNeeded.into());
    assert_eq!(ended(&bench.app.state).end, refused);
}

#[test]
fn a_program_the_table_does_not_know_or_that_has_a_copy_goes_alone() {
    let mut files = vec![table(&["%3DSX%/Else.3dsx", "/tool.dat"]), (TOOL, program()), ("/tool.dat", vec![0; 4])];
    for (test, shown) in [("listed-unknown", "Tool.3dsx"), ("listed-copy", "Tool")] {
        let mut bench = on_card(test, &files, shown);
        let (title, name, lines) = words(&asked(&mut bench));
        assert_eq!((title.as_str(), name.as_str(), lines.len()), ("Delete?", "Tool.3dsx", 1), "{test}");
        delete(&mut bench);
        assert_eq!(present(&bench, &["/tool.dat"]), ["/tool.dat"], "{test}");
        files[0] = table(&[OWN, "/tool.dat"]);
        files.push(("/3ds/Copy/Tool.3dsx", program()));
    }
}

/// Draws until a question opens; one must be coming.
fn opened(bench: &mut Bench) -> Prompt {
    wait_until(
        || {
            assert!(bench.nav.ask.is_some() || bench.nav.titles.wanted_sheet.is_some(), "no question opens");
            bench.screens();
            bench.nav.ask.is_some()
        },
        "the question",
    );
    prompt(bench)
}

#[test]
fn delete_chosen_again_while_its_question_is_made_opens_it() {
    let mut bench = on_tool("listed-twice", &["/tool.dat"], &["/tool.dat"]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    choose_delete(&mut bench);
    choose_delete(&mut bench);
    assert!(bench.screens().1.prompt.is_none());
    drop(held);
    assert_eq!(lines(&opened(&mut bench)), [TOOL, "/tool.dat"]);
}

#[test]
fn the_question_names_the_program_delete_was_chosen_on_last() {
    let others = [(TOOL, program()), ("/3ds/Other.3dsx", program())];
    let mut bench = on_card("listed-last", &others, "Tool.3dsx");
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    choose_delete(&mut bench);
    pick(&mut bench, "Other.3dsx");
    choose_delete(&mut bench);
    assert!(bench.screens().1.prompt.is_none());
    drop(held);
    assert_eq!(opened(&mut bench).name, "Other.3dsx");
}

#[test]
fn an_icon_is_warned_about_though_the_title_list_is_being_read() {
    // The Store placed the DS program, so it goes too.
    let note = b"run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/tool.nds\n".to_vec();
    let card = [table(&[OWN, "/tool.nds"]), (TOOL, program()), ("/tool.nds", vec![0; 4]), (STORE_FILE, note)];
    let mut bench = on_card("listed-icons", &card, "Tool");
    let starts = Starts { path: "/tool.nds".into(), is_there: Some(true), ..Starts::default() };
    let icon = Title { id: 0x0004_0000_0FF4_0001, starts: Some(Arc::new(starts)), ..Title::default() };
    bench.fake.host.add_title(Title { media: Some(Media::Sd), ..icon });
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    choose_delete(&mut bench);
    bench.fake.listing().forget();
    drop(held);
    let warning = language::counted(Label::PromptIconsBreak, 1);
    assert_eq!(lines(&opened(&mut bench)), [warning.as_str(), TOOL, "/tool.nds"]);
}

#[test]
fn a_side_retro_rom_warns_of_its_broken_icon_on_uninstall() {
    let note = b"run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/Blast.md\n".to_vec();
    let card = [table(&[OWN, "/Blast.md"]), (TOOL, program()), ("/Blast.md", vec![0; 4]), (STORE_FILE, note)];
    let mut bench = on_card("listed-retro-icon", &card, "Tool");
    let starts = Starts { path: "/Blast.md".into(), is_there: Some(true), ..Starts::default() };
    let icon = Title { id: 0x0004_0000_0931_0500, starts: Some(Arc::new(starts)), ..Title::default() };
    bench.fake.host.add_title(Title { media: Some(Media::Sd), ..icon });
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    choose_delete(&mut bench);
    bench.fake.listing().forget();
    drop(held);
    let warning = language::counted(Label::PromptIconsBreak, 1);
    assert_eq!(lines(&opened(&mut bench)), [warning.as_str(), TOOL, "/Blast.md"]);
    // A loaded list catches even an unlisted side file extension.
    let odd_note = b"run\t\tTool\ta\tv1\t2026-01-01\t5\n+\t/custom.dat\n".to_vec();
    let odd_card =
        [table(&[OWN, "/custom.dat"]), (TOOL, program()), ("/custom.dat", vec![0; 4]), (STORE_FILE, odd_note)];
    let mut loaded = on_card("listed-loaded-icon", &odd_card, "Tool");
    let odd_starts = Starts { path: "/custom.dat".into(), is_there: Some(true), ..Starts::default() };
    let odd_icon = Title { id: 0x0004_0000_0931_0501, starts: Some(Arc::new(odd_starts)), ..Title::default() };
    loaded.fake.listing().set_card(Some(odd_icon));
    assert_eq!(lines(&asked(&mut loaded)), [warning.as_str(), TOOL, "/custom.dat"]);
}
