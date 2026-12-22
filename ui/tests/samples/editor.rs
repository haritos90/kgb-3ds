//! The text editor: a config file, keys, leaving, refusals.

use ui::Language;
use ui::edit::Document;
use ui::lang::{Label, capitalized};
use ui::model::FileKind::{Folder, Package, Text};
use ui::model::{
    Bottom, BottomScreen, CaretMove, Command, EditorPage, FileEntry, FileKind, FileList, Focus, Hint, Key, KeyPage,
    KeySequence, Keyboard, Line, List, Prompt, Shift, Spot, Status, Storage, Tab, Tone, Top, TopScreen, Unlock,
};
use ui::screens::{EDITOR_LAYOUT, words_shown};

pub mod keyboards;
mod vim;

use super::browse_bottom::{asking, fact, grid, info, panel, prompt, text_item};
use super::picture::Noted;
use super::{GB, fill, own, status, text};

const FOLDERS: &str = "/3ds/Pixel Quest/";
const NAME: &str = "config.ini";
/// The file's size: small, and over the editor's most.
const SIZE: &str = "512 B";
const LARGE: &str = "81.3 KB";
/// The most a document may grow to.
const MOST_BYTES: usize = 64 << 10;
/// The file as saved; the samples type into it.
const SAVED: &str = "; Pixel Quest settings
[display]
scale = 2
filter = sharp
show_fps = true
frame_skip = 0
color_mode = mono

[paths]
roms = /roms/advance
saves = /roms/advance/saves
recent = /roms/advance/Green Gem.gba;/roms/advance/Pocket Golf.gba;/roms/advance/Harbor Lights.gba;/roms/advance/Sky Racer.gba
last = /roms/advance/Moon Garden Deluxe.gba

[audio]
volume = 80
latency = 64
mute_in_menus = false

[favourites]
first = Moonlit Keep
second = Green Gem

[input]
turbo_a = X
turbo_b = Y
swap_screens = false
";
/// Typed into the recent line, before Harbor Lights.
const TYPED: &str = "/roms/advance/Mo;";
/// A factory log, one of the console's own files.
const LOG_NAME: &str = "inspect.log";
const LOG_FOLDERS: &str = "/twlnand/sys/log/";
const LOG: &str = "[inspect]\nline = 4\nresult = pass\n";
/// A save's keys: five, or six for a guarded file.
const SAVE_KEYS: [Key; 6] = [Key::Up, Key::A, Key::Right, Key::X, Key::Down, Key::Y];
/// Why a save asks keys, its tone, and how many.
type Reason = (Label, Tone, usize);
/// A file of CTR NAND no guard names.
const NAND_REASON: Reason = (Label::StorageCtrNand, Tone::Warn, 5);
const GUARDED_REASON: Reason = (Label::ProtectionConsoleUnique, Tone::Bad, 6);

/// `TYPED` before Harbor Lights; the caret before its last mark.
fn typing() -> Document {
    let at = SAVED.find("/roms/advance/Harbor").unwrap_or_default();
    let mut document = opened(SAVED, at);
    document.type_text(TYPED);
    document.move_caret(CaretMove::Left);
    document
}

/// `LOG` with "ed" typed after its last word.
fn log_typed() -> Document {
    let mut document = opened(LOG, LOG.find("pass").unwrap_or_default() + "pass".len());
    document.type_text("ed");
    document
}

/// Line `n`'s first byte, from one.
fn line_start(file: &str, n: usize) -> usize {
    file.split_inclusive('\n').take(n - 1).map(str::len).sum()
}

/// `file` opened with the caret at byte `at`, mid-page.
fn opened(file: &str, at: usize) -> Document {
    placed(Document::new(file.to_string(), MOST_BYTES, &EDITOR_LAYOUT), at)
}

/// `document` with the caret at byte `at`, mid-page.
fn placed(mut document: Document, at: usize) -> Document {
    document.put_caret(at);
    // Coming back up leaves the caret mid-page.
    for motion in [CaretMove::Down, CaretMove::Down, CaretMove::Up, CaretMove::Up] {
        document.move_caret(motion);
    }
    document.put_caret(at);
    document
}

/// The words of `document`'s strip that fit it.
fn strip(document: &Document) -> Vec<String> {
    let mut words = document.word_strip();
    words.truncate(words_shown(Language::DEFAULT, None, &words));
    words
}

fn page(document: &Document) -> EditorPage {
    document.page(own(FOLDERS), own(NAME))
}

/// The saved file, the caret after `word`'s first sight.
fn at_word(word: &str, after: usize) -> Document {
    opened(SAVED, SAVED.find(word).unwrap_or_default() + after)
}

fn hint(key: Key, label: Label) -> Hint {
    Hint::new(vec![key], text(label))
}

/// What A, B and L R do; B is `back`.
fn key_line(back: Label) -> Vec<Hint> {
    vec![hint(Key::A, Label::HintEnter), hint(Key::B, back), Hint::new(vec![Key::L, Key::R], text(Label::HintPages))]
}

/// The editor's top screen: A, B and L R.
fn top(body: EditorPage) -> TopScreen {
    top_hinted(body, key_line(Label::ControlExit))
}

/// The editor's top screen with `hints` on its key line.
fn top_hinted(body: EditorPage, hints: Vec<Hint>) -> TopScreen {
    TopScreen { status: status(), body: Top::Editor(body), hints, has_tabs: false, screenshot: None, held: None }
}

fn typing_top() -> TopScreen {
    top(page(&typing()))
}

/// The letters, after typing capital M and o.
fn letters() -> Keyboard {
    Keyboard { words: strip(&typing()), can_save: true, ..Keyboard::default() }
}

fn keys(board: Keyboard) -> BottomScreen {
    BottomScreen { tab: Tab::Files, body: Bottom::Keyboard(board), prompt: None, flow: None, held: None }
}

/// The editor's top screens.
pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let typed = typing_top();
    let swap = top(page(&at_word("true", 2)));
    let opened = top(page(&skipping()));
    let nand = EditorPage { folders: own("/ctrnand/rw/luma/"), ..page(&typing()) };
    let nand = TopScreen { status: Status { has_nand_access: true, ..status() }, ..top(nand) };
    let sequence = vec![hint(Key::A, Label::HintSequence), hint(Key::B, Label::ControlCancel)];
    let keys = TopScreen { hints: sequence, ..nand.clone() };
    let guarded = TopScreen { body: Top::Editor(log_typed().page(own(LOG_FOLDERS), own(LOG_NAME))), ..keys.clone() };
    vec![
        ("editor-letters", typed.clone()),
        ("editor-letters-once", typed.clone()),
        ("editor-letters-locked", typed.clone()),
        ("editor-pressed", typed.clone()),
        ("editor-swap", swap),
        ("editor-digits", top(page(&volume()))),
        ("editor-marks", top(page(&section()))),
        ("editor-move", opened),
        ("editor-ask-save", TopScreen { hints: vec![hint(Key::B, Label::ButtonKeepEditing)], ..typed.clone() }),
        ("editor-ask-save-due", TopScreen { hints: vec![hint(Key::B, Label::ButtonKeepEditing)], ..typed.clone() }),
        ("editor-ask-save-nand", TopScreen { hints: vec![hint(Key::B, Label::ButtonKeepEditing)], ..nand }),
        ("editor-ask-changed", TopScreen { hints: vec![hint(Key::B, Label::ButtonKeepEditing)], ..typed }),
        ("editor-ask-edit-nand", nand_files_top()),
        ("editor-keys-save-nand", keys.clone()),
        ("editor-keys-save-nand-two", keys.clone()),
        ("editor-keys-save-wrong", keys),
        ("editor-keys-save-guarded", guarded.clone()),
        ("editor-keys-save-guarded-two", guarded),
        ("editor-options", files_top(SIZE)),
        ("editor-refused-large", files_top(LARGE)),
        ("editor-refused-binary", files_top(SIZE)),
        ("editor-refused-settings", files_top(SIZE)),
        ("editor-refused-nand", files_top(SIZE)),
        ("editor-refused-undo", files_top(SIZE)),
        ("editor-refused-busy", files_top(SIZE)),
    ]
    .into_iter()
    .chain(vim::tops())
    .chain(keyboards::tops())
    .collect()
}

/// The frame skip's value retyped: Undo has steps, Redo none.
fn skipping() -> Document {
    let mut document = at_word("frame_skip = 0", "frame_skip = 0".len());
    document.backspace();
    document.type_text("2");
    document
}

/// The typed file, the caret in the volume's value.
fn volume() -> Document {
    let document = typing();
    let at = line_start(document.text(), 16) + "volume = 8".len();
    placed(document, at)
}

/// A section begun: `[` typed on its own line.
fn section() -> Document {
    let mut document = opened(SAVED, line_start(SAVED, 19));
    document.type_text("[\n");
    document.move_caret(CaretMove::Left);
    document
}

/// The editor's touch screens.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let swap = Keyboard { words: strip(&at_word("true", 2)), ..Keyboard::default() };
    let digits = Keyboard { page: KeyPage::Digits, words: strip(&volume()), can_save: true, ..Keyboard::default() };
    let marks = Keyboard { page: KeyPage::Marks, words: strip(&section()), ..letters() };
    let skipping = skipping();
    let moves = Keyboard {
        page: KeyPage::Move,
        words: strip(&skipping),
        can_save: true,
        can_undo: skipping.can_undo(),
        can_redo: skipping.can_redo(),
        ..Keyboard::default()
    };
    vec![
        ("editor-letters", keys(letters())),
        ("editor-letters-once", keys(Keyboard { shift: Shift::Once, ..letters() })),
        ("editor-letters-locked", keys(Keyboard { shift: Shift::Locked, ..letters() })),
        ("editor-pressed", keys(Keyboard { pressed: Some(Spot::Key { row: 0, index: 4 }), ..letters() })),
        ("editor-swap", keys(swap)),
        ("editor-digits", keys(digits)),
        ("editor-marks", keys(marks)),
        ("editor-move", keys(moves)),
        ("editor-ask-save", leaving(save_question(false))),
        ("editor-ask-save-due", leaving(due_question())),
        ("editor-ask-save-nand", leaving(save_question(true))),
        ("editor-ask-changed", leaving(changed_question())),
        ("editor-ask-edit-nand", asking(text_panel(SIZE), nand_entry_question())),
        ("editor-keys-save-nand", save_keys(NAME, NAND_REASON, (0, false))),
        ("editor-keys-save-nand-two", save_keys(NAME, NAND_REASON, (2, false))),
        ("editor-keys-save-wrong", save_keys(NAME, NAND_REASON, (0, true))),
        ("editor-keys-save-guarded", save_keys(LOG_NAME, GUARDED_REASON, (0, false))),
        ("editor-keys-save-guarded-two", save_keys(LOG_NAME, GUARDED_REASON, (2, false))),
        ("editor-options", options()),
        (
            "editor-refused-large",
            refused(&fill(Label::EditTooLarge, &["64.0 KB"]), &text(Label::EditOnComputer), LARGE),
        ),
        ("editor-refused-binary", refused(&text(Label::EditNotUtf8), &text(Label::EditOnComputer), SIZE)),
        ("editor-refused-settings", refused(&text(Label::EditOwnSettings), &text(Label::EditInSettings), SIZE)),
        ("editor-refused-nand", refused(&text(Label::EditNandOff), &text(Label::EditEnableNand), SIZE)),
        ("editor-refused-undo", refused(&text(Label::EditUndoSpace), &text(Label::EditRestoreFirst), SIZE)),
        (
            "editor-refused-busy",
            refused(&capitalized(&text(Label::ErrorTransfersRunning)), &capitalized(&text(Label::FixWait)), SIZE),
        ),
    ]
    .into_iter()
    .chain(vim::bottoms())
    .chain(keyboards::bottoms())
    .collect()
}

/// Saved or not, as the note over both screens says.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let mut saved = typing();
    saved.mark_saved();
    let note = |document: &Document, can_save: bool, text: String, tone: Tone| Noted {
        top: top(page(document)),
        bottom: keys(Keyboard { can_save, ..letters() }),
        text,
        tone,
    };
    let full = fill(Label::ToastNotSaved, &[&text(Label::ErrorStorageFull)]);
    vec![
        ("editor-saved", note(&saved, false, text(Label::ToastSaved), Tone::Good)),
        ("editor-saved-unkept", note(&saved, false, text(Label::ToastSavedUnkept), Tone::Good)),
        ("editor-not-saved", note(&typing(), true, full, Tone::Bad)),
    ]
}

/// A question over the keys, as B or Save asks.
fn leaving(question: Prompt) -> BottomScreen {
    asking(Bottom::Keyboard(letters()), question)
}

/// Save, Discard or Keep editing; NAND has no undo.
fn save_question(is_nand: bool) -> Prompt {
    let (line, tone) =
        if is_nand { (Label::PromptNandNoUndo, Tone::Warn) } else { (Label::PromptOldInUndo, Tone::Muted) };
    let line = text(line);
    let save = text(Label::ButtonSave);
    let mut question =
        prompt(&text(Label::PromptSaveChanges), NAME, &[(&line, tone)], Vec::new(), Some((Key::Y, &save)));
    question.alternative = Some(Command::new(Key::Start, text(Label::ButtonDiscard)));
    question.cancel = Command::new(Key::B, text(Label::ButtonKeepEditing));
    question.is_dangerous = is_nand;
    question
}

/// As a planned leave asks it: what follows, first.
fn due_question() -> Prompt {
    let mut question = save_question(false);
    question.lines.insert(0, Line::new(text(Label::WhenDoneEffectPowerOff), Tone::Plain));
    question
}

/// Save found the file changed since it was opened.
fn changed_question() -> Prompt {
    let (since, other) = (fill(Label::PromptChangedSince, &["14:02"]), text(Label::PromptOtherInUndo));
    let lines = [(since.as_str(), Tone::Plain), (other.as_str(), Tone::Muted)];
    let replace = text(Label::ButtonReplace);
    let mut question = prompt(&text(Label::PromptReplaceChanged), NAME, &lines, Vec::new(), Some((Key::Y, &replace)));
    question.cancel = Command::new(Key::B, text(Label::ButtonKeepEditing));
    question
}

fn entry(kind: FileKind, name: &str, meta: &str) -> FileEntry {
    FileEntry { kind, name: own(name), meta: own(meta), date: String::new(), is_marked: false }
}

/// The game's folder, the `size` config file selected.
fn files_top(size: &str) -> TopScreen {
    let rows = vec![
        entry(Folder, "saves", "3 items"),
        entry(Package, "Pixel Quest.3dsx", "1.4 MB"),
        entry(Text, NAME, size),
        entry(Text, "readme.txt", "2.1 KB"),
    ];
    let list = FileList {
        crumbs: vec![own("SD card"), own("3ds"), own("Pixel Quest")],
        summary: own("4 items · Name ↑"),
        summary_tone: Tone::Muted,
        is_busy: false,
        storage: Some(Storage { free: (76.4 * GB) as u64, total: 127_951_601_664 }),
        focus: Focus::Item,
        search: String::new(),
        has_ticks: true,
        rows: List { rows, cursor: Some(2), first: 0, total: 4 },
    };
    let hints = super::browse::line(&list);
    TopScreen { status: status(), body: Top::Files(list), hints, has_tabs: true, screenshot: None, held: None }
}

fn text_panel(size: &str) -> Bottom {
    let kind = vec![fact("Type", "INI file", Tone::Plain)];
    let item = info(Text, NAME, "3 of 4", &format!("{size} · {{2026-11-25}}, 14:01"), kind);
    Bottom::FilePanel(panel(Some(item), Some("Open")))
}

/// A text file's Options, Edit last so others stay.
fn options() -> BottomScreen {
    let cells = text_item(("Install", "", false));
    let cursor = cells.len() - 1;
    grid("Options", NAME, 2, cells, cursor)
}

/// NAND's folder, the file selected, before Edit opens it.
fn nand_files_top() -> TopScreen {
    let mut top = files_top(SIZE);
    if let Top::Files(list) = &mut top.body {
        list.crumbs = vec![own("CTR NAND"), own("rw"), own("luma")];
        list.storage = Some(Storage { free: 613 << 20, total: 1_288_490_189 });
    }
    let hints = vec![hint(Key::B, Label::NandGoBack)];
    TopScreen { status: Status { has_nand_access: true, ..status() }, hints, ..top }
}

/// Edit asks about a file in NAND before it opens.
fn nand_entry_question() -> Prompt {
    let (danger, undo) = (text(Label::NandWarning), text(Label::PromptNandNoUndo));
    let go = text(Label::NandContinue);
    let lines = [(danger.as_str(), Tone::Bad), (undo.as_str(), Tone::Warn)];
    let mut question = prompt(&text(Label::NandEditTitle), NAME, &lines, Vec::new(), Some((Key::Y, &go)));
    question.cancel = Command::new(Key::B, text(Label::NandGoBack));
    question.is_dangerous = true;
    question
}

/// The keys before a save in NAND, `done` pressed.
fn save_keys(name: &str, (reason, tone, count): Reason, (done, is_wrong): (usize, bool)) -> BottomScreen {
    let (change, reason, keys) = (fill(Label::NandSaveEdit, &[name]), text(reason), SAVE_KEYS[..count].to_vec());
    let sequence = KeySequence { change, reason, tone, keys, done, is_wrong };
    BottomScreen {
        tab: Tab::Files,
        body: Bottom::Unlock(Unlock::Sequence(sequence)),
        prompt: None,
        flow: None,
        held: None,
    }
}

/// Edit refused: why, then what to do instead.
fn refused(cause: &str, way_out: &str, size: &str) -> BottomScreen {
    let lines = [(cause, Tone::Plain), (way_out, Tone::Muted)];
    asking(text_panel(size), prompt(&text(Label::PromptCannotEdit), NAME, &lines, Vec::new(), None))
}
