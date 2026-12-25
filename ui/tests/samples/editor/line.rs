//! One line on the editor's keys: searches, names, links.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Hint, Key, KeyAction, KeyPage, Keyboard, LineField, SEARCH_CHARS, Shift, Spot, Tab, Tone,
    Top, TopScreen,
};

use super::super::picture::Noted;
use super::super::{browse, fill, home, music, search, store, text};
use super::keyboards::{holding, test_keys};
use super::{hint, keys};

/// A search that finds several apps of the Store's samples.
const QUERY: &str = "em";
/// A search that finds two songs of the album.
const SONGS: &str = "la";
const NAME: &str = "Quarry Hunters 4 Ultimate (Europe) [Decrypted].cia";
/// The most characters of a file's name.
const NAME_CHARS: usize = 255;
const LINK_BYTES: usize = 1023;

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

/// The packages a search finds, the first under the cursor.
fn packages() -> TopScreen {
    let mut top = over(search::tops(), "browse-search");
    if let Top::Files(list) = &mut top.body {
        list.rows.cursor = Some(0);
    }
    top
}

/// The album's songs that `SONGS` finds.
fn heard() -> TopScreen {
    let mut top = over(music::tops(), "music-list");
    if let Top::Files(list) = &mut top.body {
        list.rows.rows.retain(|song| song.name.to_lowercase().contains(SONGS));
        (list.rows.cursor, list.rows.total) = (Some(0), list.rows.rows.len());
        list.search = SONGS.to_string();
        list.summary = super::super::language().locale().counted(Label::CountSongs, list.rows.total);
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

/// A link typed so far, over the first tab.
fn linking() -> Keyboard {
    board("https://files.example/homebrew/quarry-hu", Label::KeyboardLink, LINK_BYTES)
}

/// The keys under a note: one that waits, names refused.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let mut bottom = on(Tab::Files, renaming(NAME.len() - ".cia".len()));
    if let Bottom::Keyboard(board) = &mut bottom.body {
        let globe = |spot: &Spot| board.def(*spot).is_some_and(|key| key.action == KeyAction::System);
        board.pressed = board.spots().find(globe);
    }
    let waits = Noted { top: naming(), bottom, text: fill(Label::ToastKeyboardWaits, &[]), tone: Tone::Warn };
    let refused = |typed: &str, label: Label, value: &[&str]| Noted {
        top: naming(),
        bottom: on(Tab::Files, board(typed, Label::KeyboardFileName, NAME_CHARS)),
        text: fill(label, value),
        tone: Tone::Bad,
    };
    let long = format!("{NAME} {}", "backup ".repeat(29));
    vec![
        ("browse-typing-waits", waits),
        ("browse-typing-refused", refused("Quarry Hunters 4: Ultimate.cia", Label::ToastNameCharacter, &[":"])),
        ("browse-typing-refused-dot", refused("Quarry Hunters 4 etc.", Label::ToastNameDot, &[])),
        ("browse-typing-refused-long", refused(&long, Label::ToastNameTooLong, &[])),
    ]
}

fn on(tab: Tab, board: Keyboard) -> BottomScreen {
    BottomScreen { tab, ..keys(board) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-typing", found()),
        ("store-typing-empty", over(store::tops(), "store-list")),
        ("titles-list-typing", over(search::tops(), "titles-list-search")),
        ("titles-list-typing-none", over(search::tops(), "titles-list-search-none")),
        ("browse-typing-search", packages()),
        ("browse-typing-long", over(search::tops(), "browse-search-long")),
        ("browse-typing-name", naming()),
        ("browse-typing-middle", naming()),
        ("browse-typing-start", naming()),
        ("browse-typing-marks", naming()),
        ("browse-typing-move", naming()),
        ("browse-typing-folder", over(browse::tops(), "browse")),
        ("browse-typing-path", over(browse::tops(), "browse")),
        ("home-typing-link", over(home::tops(), "home")),
        ("music-typing-search", heard()),
        ("music-typing-playlist", over(music::tops(), "music-playlists")),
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
        ("titles-list-typing", on(Tab::Titles, searching("an"))),
        ("titles-list-typing-none", on(Tab::Titles, searching("zebra"))),
        ("browse-typing-search", on(Tab::Files, searching("cia"))),
        ("browse-typing-long", on(Tab::Files, searching("island villa new day europe cia"))),
        ("browse-typing-name", on(Tab::Files, renaming(end - ".cia".len()))),
        ("browse-typing-middle", on(Tab::Files, renaming("Quarry Hunters 4".len()))),
        ("browse-typing-start", on(Tab::Files, Keyboard { shift: Shift::Once, ..renaming(0) })),
        ("browse-typing-marks", on(Tab::Files, page(KeyPage::Marks))),
        ("browse-typing-move", on(Tab::Files, page(KeyPage::Move))),
        ("browse-typing-folder", on(Tab::Files, board("", Label::KeyboardFolderName, NAME_CHARS))),
        ("browse-typing-path", on(Tab::Files, board("/roms/gba", Label::KeyboardFolderPath, LINK_BYTES))),
        ("home-typing-link", on(Tab::Home, linking())),
        ("music-typing-search", on(Tab::Music, searching(SONGS))),
        ("music-typing-playlist", on(Tab::Music, board("", Label::KeyboardPlaylistName, 64))),
        ("store-typing-held", on(Tab::Store, holding(Keyboard { keyboards: vec![test_keys()], ..searching(QUERY) }))),
        ("store-typing-pressed", on(Tab::Store, Keyboard { pressed: Some(Spot::Clear), ..searching(QUERY) })),
    ]
}
