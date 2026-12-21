//! Options offers Edit where the editor opens, else why not.

use server::card::dirs;
use server::state::{Job, Kind, Reach, Subject};
use server::storage::SETTINGS_FILE;
use server::text::edit::EDIT_CAP_BYTES;
use ui::Label;
use ui::model::{Bottom, Hint, Key, Top};

use super::*;
use crate::language;
use crate::nav::tests::{at_cursor, select};

/// The Options grid for the item at the cursor.
fn options(bench: &mut Bench, name: &str) -> ui::model::Grid {
    select(bench, name);
    bench.press(Key::X);
    match bench.screens().1.body {
        Bottom::Grid(grid) => grid,
        _ => panic!("not Options"),
    }
}

#[test]
fn edit_is_the_last_cell_and_is_offered_on_text_files_only() {
    let mut bench = listed("edit-cell");
    bench.app.sd.mkdirs("/saves").unwrap();
    bench.app.sd.write_all("/blob.bin", b"\0\x01").unwrap();
    bench.nav.files.reload();
    bench.screens();
    let edit = language::text(Label::ActionEdit);
    for (name, is_offered) in [(NAME, true), ("notes.txt", true), ("blob.bin", false), ("saves", false)] {
        let grid = options(&mut bench, name);
        let last = grid.cells.last().expect("cells");
        assert_eq!((last.label.as_str(), last.is_enabled), (edit, is_offered), "{name}");
        assert_eq!(grid.cells.len(), 16, "no other cell moved over");
        bench.press(Key::B);
    }
}

#[test]
fn edit_opens_the_file_with_keys_below_and_no_tabs() {
    let mut bench = editing("edit-opens");
    let (top, bottom) = bench.screens();
    assert!(!top.has_tabs);
    let Top::Editor(page) = top.body else { panic!("not the editor") };
    assert_eq!((page.name.as_str(), page.folders.as_str()), (NAME, "/"));
    assert_eq!(
        page.rows.rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
        TEXT.split('\n').collect::<Vec<_>>()
    );
    assert!(!page.is_unsaved);
    let hint = |keys: &'static [Key], label| Hint::fixed(keys, language::text(label));
    let expected = [
        hint(&[Key::A], Label::HintEnter),
        hint(&[Key::B], Label::ControlExit),
        hint(&[Key::L, Key::R], Label::HintPages),
    ];
    assert_eq!(top.hints, expected);
    assert!(matches!(bottom.body, Bottom::Keyboard(_)));
}

/// Edit on `name` ends at the refusal's question.
fn refused(bench: &mut Bench, name: &str) -> (String, String, Vec<String>) {
    open(bench, name);
    assert!(!bench.nav.files.is_editing(), "{name} is not open");
    asked(bench)
}

fn way(label: Label) -> String {
    language::string(label)
}

#[test]
fn each_refusal_shows_its_own_cause() {
    let mut bench = listed("edit-refusals");
    let sd = bench.app.sd.clone();
    sd.write_all("/big.txt", &vec![b'a'; EDIT_CAP_BYTES as usize + 1]).unwrap();
    sd.write_all("/latin.txt", b"caf\xE9\n").unwrap();
    sd.write_all("/nul.txt", b"a\0b").unwrap();
    bench.nav.files.reload();
    bench.screens();
    let title = language::string(Label::PromptCannotEdit);
    let large = language::fill(Label::EditTooLarge, &[&language::size(EDIT_CAP_BYTES)]);
    let cases = [
        ("big.txt", vec![large, way(Label::EditOnComputer)]),
        ("latin.txt", vec![way(Label::EditNotUtf8), way(Label::EditOnComputer)]),
        ("nul.txt", vec![way(Label::EditNotUtf8), way(Label::EditOnComputer)]),
    ];
    for (name, lines) in cases {
        let (head, shown, said) = refused(&mut bench, name);
        assert_eq!((head, shown.as_str(), said), (title.clone(), name, lines), "{name}");
        bench.press(Key::B);
        assert!(bench.screens().1.prompt.is_none());
    }
    assert_eq!(at_cursor(&mut bench), "nul.txt", "the list is as it was");
}

/// The folder `path` opened by its typed name.
fn go_to(bench: &mut Bench, path: &str) {
    bench.nav.files.open_folder(path.to_string());
    pump(bench);
}

#[test]
fn the_apps_settings_and_the_undo_space_refuse_with_a_way_out() {
    let mut bench = listed("edit-own");
    let sd = bench.app.sd.clone();
    sd.mkdirs(dirs::UNDO).unwrap();
    sd.write_all(&format!("{}/old.txt", dirs::UNDO), b"kept").unwrap();
    sd.write_all(SETTINGS_FILE, b"port = 5000\n").unwrap();
    let settings = server::paths::name(SETTINGS_FILE).to_string();
    go_to(&mut bench, dirs::APP);
    let (_, _, said) = refused(&mut bench, &settings);
    assert_eq!(said, [way(Label::EditOwnSettings), way(Label::EditInSettings)]);
    bench.press(Key::B);
    go_to(&mut bench, dirs::UNDO);
    let (_, _, said) = refused(&mut bench, "old.txt");
    assert_eq!(said, [way(Label::EditUndoSpace), way(Label::EditRestoreFirst)]);
}

#[test]
fn a_file_in_use_by_a_job_is_refused_with_its_cause() {
    let mut bench = listed("edit-busy");
    let job = bench.app.state.begin(Job::new(Kind::Upload, Subject::Path(PATH.into())), 4, Reach::Anywhere);
    let (_, name, said) = refused(&mut bench, NAME);
    assert_eq!(name, NAME);
    assert_eq!(said.len(), 2, "a cause and what to do: {said:?}");
    drop(job);
}

#[test]
fn a_file_gone_since_it_was_listed_says_so_and_a_full_console_says_no_thread() {
    let mut bench = listed("edit-gone");
    bench.app.sd.remove_file(PATH).unwrap();
    let (_, _, said) = refused(&mut bench, NAME);
    assert_eq!(said.len(), 2, "{said:?}");
    bench.press(Key::B);
    bench.app.sd.write_all(PATH, TEXT.as_bytes()).unwrap();
    bench.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    choose(&mut bench, NAME, Action::Edit);
    pump(&mut bench);
    assert!(!bench.nav.files.is_editing());
    assert!(bench.toast().is_some(), "the refusal is said");
}
