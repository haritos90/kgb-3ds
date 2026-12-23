//! The Delete row of a `.3dsx` program.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::firm::{Firm, FirmFile};
use server::roms::Rom;
use server::state::{Finished, JobEnd, Kind, State, Subject};
use server::storage::STORE_FILE;
use server::titles::Family;
use server::titles::homebrew::HomebrewFile;
use server::titles::rows::{News, Row as Listed};
use ui::Label;
use ui::model::{Key, Tab, Touch};

use super::Row;
use crate::language;
use crate::nav::tests::{confirm, fill_card, on, prompt, words};
use crate::nav::titles::launch::tests::{HOMEBREW_CHIP, installed, menu, pick, program, shown};
use crate::tests::{Bench, write_note};
use crate::whole::FsExt;

mod beside;
mod game_file;
mod gone;
mod kinds;
mod listed;

/// Frames enough to read the files and take them.
const FRAMES: usize = 4;
/// How long the stand-in waits for the job's ask.
const READ_WAIT: Duration = Duration::from_secs(10);

/// The menu rows of the listed row under the cursor.
fn rows_of(listed: Listed) -> Vec<Row> {
    let mut state = super::State::new(server::config::View::default());
    state.shown = vec![listed];
    state.menu_rows()
}

/// Stands in for the reading the job waits for.
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn reading(state: Arc<State>) -> std::thread::JoinHandle<bool> {
    std::thread::spawn(move || {
        let until = Instant::now() + READ_WAIT;
        while Instant::now() < until {
            if let Some(asked) = state.card_read_asked() {
                state.card_read_done(asked);
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    })
}

/// The Homebrew list over `files`, the cursor on `name`.
fn on_programs(test: &str, files: &[&str], name: &str) -> Bench {
    on_card(test, &files.iter().map(|path| (*path, program())).collect::<Vec<_>>(), name)
}

/// The Homebrew list over a card holding `files`.
fn on_card(test: &str, files: &[(&str, Vec<u8>)], name: &str) -> Bench {
    let mut bench = on(test, Tab::Home);
    for (path, bytes) in files {
        bench.app.sd.mkdirs(server::paths::parent(path)).unwrap();
        if *path == STORE_FILE {
            write_note(bench.app.sd.as_ref(), str::from_utf8(bytes).unwrap());
        } else {
            bench.app.sd.write_all(path, bytes).unwrap();
        }
    }
    installed(&bench, &[]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(HOMEBREW_CHIP));
    // One frame reads the files, the next takes them.
    bench.screens();
    pick(&mut bench, name);
    bench
}

/// The list's names once its reading is taken.
fn settled(bench: &mut Bench) -> Vec<String> {
    (0..FRAMES).map(|_| shown(bench)).last().unwrap_or_default()
}

/// Taps Delete, the last row of a program's menu.
fn tap_delete(bench: &mut Bench) {
    let last = menu(bench).len() - 1;
    bench.tap(Touch::Row(last));
}

/// Delete chosen from the menu of the selected program.
fn choose_delete(bench: &mut Bench) {
    bench.press(Key::A);
    tap_delete(bench);
}

/// The job that ended last, as Activity lists it.
fn ended(state: &State) -> server::state::FinishedJob {
    let Some(Finished::Job(done)) = state.finished().pop() else { panic!("a finished job") };
    done
}

#[test]
fn only_a_3dsx_menu_ends_with_delete() {
    let file = Listed::File { file: HomebrewFile::default(), news: News::default() };
    let rom = Listed::Rom { rom: Arc::new(Rom::default()), icons: Vec::new() };
    let firm = Listed::Firm { firm: Box::new(Firm::File(FirmFile::default())), news: News::default() };
    let title = Listed::Title { family: Box::new(Family::default()), news: News::default() };
    assert!(rows_of(file) == [Row::Launch, Row::ShowInFiles, Row::Properties, Row::Delete]);
    for other in [rom, firm, title] {
        assert!(!rows_of(other).contains(&Row::Delete));
    }
}

#[test]
fn on_a_full_card_a_programs_delete_has_no_way_back() {
    let mut bench = on_programs("delete-full-card", &["/3ds/Tool.3dsx"], "Tool.3dsx");
    fill_card(&mut bench);
    bench.press(Key::A);
    tap_delete(&mut bench);
    assert_eq!(words(&prompt(&mut bench)).2, ["Undo cannot keep it: no way back"]);
}

#[test]
fn delete_asks_by_the_programs_name_and_then_removes_it_with_its_empty_folder() {
    let mut bench = on_programs("delete-asks", &["/3ds/Tool/Tool.3dsx", "/3ds/Other.3dsx"], "Tool.3dsx");
    bench.press(Key::A);
    let rows = menu(&mut bench);
    assert_eq!(rows.last(), Some(&(language::string(Label::TitleDelete), true)));
    tap_delete(&mut bench);
    let asked = prompt(&mut bench);
    assert_eq!(words(&asked), ("Delete?".to_string(), "Tool.3dsx".to_string(), vec!["Undo puts it back".to_string()]));
    assert_eq!(asked.confirm.as_ref().map(|confirm| confirm.label.as_str()), Some("Delete"));
    assert_eq!(asked.cancel.label, "Keep");
    let hints: Vec<_> =
        bench.screens().0.hints.iter().map(|hint| (hint.keys.to_vec(), hint.label.to_string())).collect();
    assert_eq!(hints, [(vec![Key::B], "Keep".to_string())]);
    assert!(bench.app.sd.stat("/3ds/Tool/Tool.3dsx").is_ok(), "nothing goes before the answer");
    let read = reading(bench.app.state.clone());
    confirm(&mut bench);
    assert_eq!(read.join().ok(), Some(true), "the job asked for the list");
    let sd = bench.app.sd.clone();
    assert!(sd.stat("/3ds/Tool/Tool.3dsx").is_err() && sd.stat("/3ds/Tool").is_err());
    assert!(sd.stat("/3ds").is_ok() && sd.stat("/3ds/Other.3dsx").is_ok());
    let done = ended(&bench.app.state);
    assert_eq!(
        (done.job.kind, done.job.subject, done.end),
        (Kind::Uninstall, Subject::Title("Tool.3dsx".into()), JobEnd::Done)
    );
    assert!(done.undo.is_some(), "kept for undo, as a game file is");
    assert_eq!(bench.logged(), "UNINSTALL Tool");
    // The list drops it without leaving the page.
    let names = settled(&mut bench);
    assert!(
        !names.iter().any(|name| name == "Tool.3dsx") && names.iter().any(|name| name == "Other.3dsx"),
        "{names:?}"
    );
    // Undone, both return and the next reading lists it.
    let restored = server::undo::restore(sd.as_ref(), &bench.app.state, done.undo.unwrap()).unwrap();
    assert_eq!(restored.placed.len(), 1);
    assert!(sd.stat("/3ds/Tool/Tool.3dsx").is_ok());
    bench.nav.titles.reload_homebrew();
    let names = settled(&mut bench);
    assert!(names.iter().any(|name| name == "Tool.3dsx"), "{names:?}");
}

#[test]
fn a_folder_with_other_files_stays_and_a_program_straight_in_3ds_has_none() {
    let files = ["/3ds/Mixed/Mixed.3dsx", "/3ds/Mixed/notes.txt", "/3ds/Lone.3dsx"];
    for (name, gone, left) in
        [("Mixed.3dsx", "/3ds/Mixed/Mixed.3dsx", "/3ds/Mixed/notes.txt"), ("Lone.3dsx", "/3ds/Lone.3dsx", "/3ds")]
    {
        let mut bench = on_programs(&format!("delete-{name}"), &files, name);
        choose_delete(&mut bench);
        let read = reading(bench.app.state.clone());
        confirm(&mut bench);
        assert_eq!(read.join().ok(), Some(true));
        assert!(bench.app.sd.stat(gone).is_err() && bench.app.sd.stat(left).is_ok(), "{name}");
    }
}

#[test]
fn the_app_running_as_a_3dsx_keeps_its_own_file_and_all_others_stay_deletable() {
    let own = format!("/3ds/{}.3dsx", server::ID);
    let name = server::paths::name(&own).to_string();
    let mut bench = on_programs("delete-own", &[&own, "/3ds/Tool.3dsx"], &name);
    let enabled = |bench: &mut Bench| menu(bench).last().map(|row| row.1);
    bench.press(Key::A);
    assert_eq!(enabled(&mut bench), Some(true), "run as an installed title, its file is just a file");
    bench.press(Key::B);
    bench.fake.runs_as_homebrew.store(true, Ordering::Relaxed);
    bench.press(Key::A);
    assert_eq!(enabled(&mut bench), Some(false));
    tap_delete(&mut bench);
    assert!(bench.screens().1.prompt.is_none(), "a greyed row asks nothing");
    assert!(bench.app.sd.stat(&own).is_ok());
    bench.press(Key::B);
    pick(&mut bench, "Tool.3dsx");
    bench.press(Key::A);
    assert_eq!(enabled(&mut bench), Some(true));
}
