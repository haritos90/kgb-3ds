//! One line on the editor's keys: a search, a name.

use ui::lang::Label;
use ui::model::{
    BottomScreen, Hint, Key, KeyPage, Keyboard, LineField, SEARCH_CHARS, Shift, Spot, Tab, Top, TopScreen,
};

use super::super::{browse, search, store, text};
use super::keyboards::{holding, test_keys};
use super::{hint, keys};

/// A search that finds several apps of the Store's samples.
const QUERY: &str = "em";
const NAME: &str = "Quarry Hunters 4 Ultimate (Europe) [Decrypted].cia";
/// The most characters of a file's name.
const NAME_CHARS: usize = 255;

/// What A, B and L R do while typing.
fn hints() -> Vec<Hint> {
    let pages = Hint::new(vec![Key::L, Key::R], text(Label::HintPages));
    vec![hint(Key::A, Label::HintDone), hint(Key::B, Label::ControlCancel), pages]
}

/// The list of sample `name`, over its keys.
fn over(tops: Vec<(&'static str, TopScreen)>, name: &str) -> TopScreen {
    let (_, top) = tops.into_iter().find(|(known, _)| *known == name).unwrap_or_else(|| panic!("no {name}"));
    TopScreen { hints: hints(), has_tabs: false, ..top }
}

/// The Store's found apps, the first under the cursor.
fn found() -> TopScreen {
    let mut top = over(store::tops(), "store-list-search");
    if let Top::Store(list) = &mut top.body {
        list.rows.cursor = Some(0);
    }
    top
}

/// The folder's files, the one called `NAME` under the cursor.
fn naming() -> TopScreen {
    let mut top = over(browse::tops(), "browse");
    if let Top::Files(list) = &mut top.body {
        list.rows.cursor = list.rows.rows.iter().position(|entry| entry.name == NAME);
    }
    top
}

/// The keys that type `typed`, its caret at the end.
fn board(typed: &str, hint: Label, most: usize) -> Keyboard {
    let hint = super::super::language().text(hint);
    Keyboard { line: Some(LineField::new(typed, hint, most)), can_save: true, ..Keyboard::default() }
}

fn searching(typed: &str) -> Keyboard {
    board(typed, Label::KeyboardSearch, SEARCH_CHARS)
}

/// A long name, the caret before its end.
fn renaming(caret: usize) -> Keyboard {
    let mut board = board(NAME, Label::KeyboardFileName, NAME_CHARS);
    board.line.iter_mut().for_each(|line| line.caret = caret);
    board
}

fn on(tab: Tab, board: Keyboard) -> BottomScreen {
    BottomScreen { tab, ..keys(board) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-typing", found()),
        ("store-typing-empty", over(store::tops(), "store-list")),
        ("titles-list-typing-none", over(search::tops(), "titles-list-search-none")),
        ("browse-typing-long", over(search::tops(), "browse-search-long")),
        ("browse-typing-name", naming()),
        ("browse-typing-middle", naming()),
        ("browse-typing-start", naming()),
        ("browse-typing-marks", naming()),
        ("browse-typing-move", naming()),
        ("store-typing-held", found()),
        ("store-typing-pressed", found()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let end = NAME.len();
    let page = |page| Keyboard { page, ..renaming(end) };
    vec![
        ("store-typing", on(Tab::Store, searching(QUERY))),
        ("store-typing-empty", on(Tab::Store, searching(""))),
        ("titles-list-typing-none", on(Tab::Titles, searching("zebra"))),
        ("browse-typing-long", on(Tab::Files, searching("island villa new day europe cia"))),
        ("browse-typing-name", on(Tab::Files, renaming(end - ".cia".len()))),
        ("browse-typing-middle", on(Tab::Files, renaming("Quarry Hunters 4".len()))),
        ("browse-typing-start", on(Tab::Files, Keyboard { shift: Shift::Once, ..renaming(0) })),
        ("browse-typing-marks", on(Tab::Files, page(KeyPage::Marks))),
        ("browse-typing-move", on(Tab::Files, page(KeyPage::Move))),
        ("store-typing-held", on(Tab::Store, holding(Keyboard { keyboards: vec![test_keys()], ..searching(QUERY) }))),
        ("store-typing-pressed", on(Tab::Store, Keyboard { pressed: Some(Spot::Clear), ..searching(QUERY) })),
    ]
}
