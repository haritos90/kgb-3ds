//! NAND's files ask before they open; the card's never do.

use std::path::PathBuf;
use std::sync::Arc;

use server::config::Pin;
use server::host::HostFs;
use server::platform::Fs;
use server::storage::Storage;
use server::storage::joined::Storages;
use ui::Label;
use ui::model::{Bottom, Key};

use super::nand::{PIN, press_keys, shown_keys};
use super::*;
use crate::language;
use crate::nav::files::Page;
use crate::nav::files::looks::Item;
use crate::nav::tests::{confirm, prompt, words};

pub(in crate::nav) const NOTE: &str = "note.txt";
/// The NAND folder holding `NOTE`.
const NOTE_FOLDER: &str = "/:ctrnand/title";
/// Where `NOTE` lies.
const NOTE_PATH: &str = "/:ctrnand/title/note.txt";

/// A host folder standing in for CTR NAND.
fn nand_part(name: &str) -> Arc<dyn Fs> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit").join(format!("{name}-nand"));
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    Arc::new(HostFs::new(&root).unwrap().on(Storage::CtrNand))
}

/// Files in NAND's folder holding `NOTE`, NAND on.
pub(in crate::nav) fn in_nand(name: &str) -> Bench {
    in_nand_at(name, NOTE_FOLDER)
}

/// Files in the NAND folder `folder` holding `NOTE`, NAND on.
pub(super) fn in_nand_at(name: &str, folder: &str) -> Bench {
    let mut bench = listed(name);
    let part = nand_part(name);
    part.mkdirs(folder).unwrap();
    part.write_all(&server::paths::join(folder, NOTE), TEXT.as_bytes()).unwrap();
    bench.app.storages = Arc::new(Storages::new(bench.app.sd.clone()).with_nand(Some(part), None));
    bench.app.update_settings(|settings| {
        settings.is_debug = true;
        settings.is_nand_on = true;
        settings.nand_pin = Pin::parse(PIN);
    });
    bench.nav.files.open_folder(folder.into());
    pump(&mut bench);
    assert_eq!(crate::nav::tests::listed(&mut bench), [NOTE]);
    bench
}

/// What `NOTE` in the NAND folder `folder` holds.
pub(super) fn in_memory_at(bench: &Bench, folder: &str) -> String {
    String::from_utf8(bench.app.storages.read_all(&server::paths::join(folder, NOTE)).unwrap()).unwrap()
}

/// What `NOTE` holds.
pub(super) fn in_memory(bench: &Bench) -> String {
    in_memory_at(bench, NOTE_FOLDER)
}

/// The sheet's title, name and lines.
fn sheet(bench: &mut Bench) -> (String, String, Vec<String>) {
    words(&prompt(bench))
}

fn string(label: Label) -> String {
    language::string(label).clone()
}

#[test]
fn edit_on_a_file_in_nand_asks_first_and_reads_nothing() {
    let mut bench = in_nand("warn-asks");
    open(&mut bench, NOTE);
    assert!(!bench.nav.files.is_editing(), "the editor is not open");
    let (title, name, lines) = sheet(&mut bench);
    assert_eq!((title, name), (string(Label::NandEditTitle), NOTE.to_string()));
    assert_eq!(lines, [string(Label::NandWarning), string(Label::PromptNandNoUndo)]);
    let asked = prompt(&mut bench);
    let confirms = asked.confirm.as_ref().map(|command| (command.key, command.label.clone()));
    assert_eq!(confirms, Some((Key::Y, string(Label::NandContinue))));
    assert_eq!((asked.cancel.key, asked.cancel.label.as_str()), (Key::B, string(Label::NandGoBack).as_str()));
    assert!(asked.is_dangerous);
    assert!(bench.nav.files.session.is_none() && bench.nav.files.page != Page::Edit, "nothing was read");
}

#[test]
fn y_opens_the_file_and_b_goes_back_without_opening() {
    let mut bench = in_nand("warn-answers");
    open(&mut bench, NOTE);
    bench.press(Key::B);
    pump(&mut bench);
    assert!(!bench.nav.files.is_editing() && bench.nav.ask.is_none(), "B cancels");
    assert!(matches!(bench.screens().1.body, Bottom::FilePanel(_)), "back on the list");
    open(&mut bench, NOTE);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(bench.nav.files.is_editing() && bench.nav.ask.is_none());
    assert_eq!(text(&bench), TEXT);
    assert_eq!(bench.nav.files.session.as_ref().map(|session| session.path.as_str()), Some(NOTE_PATH));
}

#[test]
fn it_asks_every_time_the_file_is_opened() {
    let mut bench = in_nand("warn-every-time");
    for _ in 0..3 {
        open(&mut bench, NOTE);
        assert_eq!(sheet(&mut bench).0, string(Label::NandEditTitle));
        confirm(&mut bench);
        pump(&mut bench);
        assert!(bench.nav.files.is_editing());
        bench.press(Key::B);
        assert!(!bench.nav.files.is_editing(), "nothing unsaved: B leaves at once");
    }
}

#[test]
fn with_nand_off_there_is_no_sheet_only_the_refusal() {
    let mut bench = in_nand("warn-off");
    bench.app.storages = Arc::new(Storages::new(bench.app.sd.clone()));
    let item = Item { path: NOTE_PATH.into(), size: 4, is_folder: false };
    assert!(bench.nav.files.begin_edit(&bench.app, item).is_none(), "nothing to ask: it cannot open");
    pump(&mut bench);
    assert!(!bench.nav.files.is_editing());
    let (title, _, lines) = sheet(&mut bench);
    assert_eq!(title, string(Label::PromptCannotEdit));
    assert_eq!(lines[0], string(Label::ErrorNandOff));
}

#[test]
fn nand_says_the_risk_once_and_no_sentence_three_times() {
    let mut bench = in_nand("warn-three-steps");
    open(&mut bench, NOTE);
    let entry = sheet(&mut bench).2;
    confirm(&mut bench);
    pump(&mut bench);
    tap_letter(&mut bench, 'q');
    bench.press(Key::B);
    let leaving = sheet(&mut bench).2;
    confirm(&mut bench);
    let shown = shown_keys(&mut bench).expect("keys to press");
    let at_keys = [shown.change, shown.reason];
    press_keys(&mut bench);
    pump(&mut bench);
    let (risk, no_undo) = (string(Label::NandWarning), string(Label::PromptNandNoUndo));
    assert_eq!(entry, [risk.clone(), no_undo.clone()], "before the editor opens: the risk and the undo");
    assert_eq!(leaving, std::slice::from_ref(&no_undo), "leaving with unsaved text: the undo only");
    let (change, storage) = (language::fill(Label::NandSaveEdit, &[NOTE]), string(Label::StorageCtrNand));
    assert_eq!(at_keys, [change.clone(), storage.clone()], "the keys: the file, what happens, and where");
    let said: Vec<&String> = entry.iter().chain(&leaving).chain(&at_keys).collect();
    let count = |line: &String| said.iter().filter(|other| **other == line).count();
    assert_eq!([&risk, &no_undo, &change, &storage].map(count), [1, 2, 1, 1]);
    assert_eq!(in_memory(&bench), format!("q{TEXT}"), "the save wrote the file");
}

#[test]
fn a_file_on_the_card_shows_none_of_the_steps() {
    let mut bench = listed("warn-card");
    open(&mut bench, NAME);
    assert!(bench.nav.files.is_editing() && bench.nav.ask.is_none(), "no sheet before it opens");
    tap_letter(&mut bench, 'q');
    bench.press(Key::B);
    let (_, name, lines) = sheet(&mut bench);
    assert_eq!(name, NAME);
    assert_eq!(lines, [string(Label::PromptOldInUndo)], "the old text is kept, not lost");
    assert!(!prompt(&mut bench).is_dangerous);
    confirm(&mut bench);
    pump(&mut bench);
    assert!(!matches!(bench.screens().1.body, Bottom::Unlock(_)), "neither PIN nor keys");
    assert_eq!(on_card(&bench, PATH), format!("q{TEXT}"));
    let nand_words = [Label::NandEditTitle, Label::NandWarning, Label::PromptNandNoUndo];
    assert!(nand_words.iter().all(|label| bench.logged() != string(*label)));
}
