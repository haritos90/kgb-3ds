//! Each keyboard's letters page, and keyboards only tests know.

use std::path::Path;
use std::sync::LazyLock;

use ui::model::{
    BottomScreen, Capital, ENGLISH, HeldLetter, KeyAction, KeyDef, KeyPage, KeyRow, Keyboard, LETTERS, Letters, Shift,
    Spot, TopScreen,
};

#[path = "../../../../tools/keyboard.rs"]
#[expect(dead_code, reason = "the builds use the rest")]
pub mod keyboard;
#[path = "../../../keyboard_layout.rs"]
pub mod keyboard_layout;

use keyboard::KeyboardFile;
use keyboard_layout::{Cap, LaidKey};

use super::{keys, letters, typing_top};

/// Keyboards made up for the tests, beside the app's own.
pub const MADE_UP: &str = "tests/keyboards";
/// The made-up keyboard that has every kind of line.
const TEST: &str = "test";

/// Every keyboard and its sample's name, shipped ones first.
pub static ALL: LazyLock<Vec<(&'static str, &'static Letters)>> = LazyLock::new(|| {
    let made_up: Vec<&'static Letters> = made_up().iter().map(letters_of).collect();
    let all = LETTERS.iter().chain(made_up);
    all.map(|each| (format!("editor-keys-{}", each.code).leak() as &str, each)).collect()
});

/// The made-up files, read as the build reads the app's.
pub fn made_up() -> Vec<KeyboardFile> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(MADE_UP);
    keyboard::read_folder(&folder).unwrap_or_else(|why| panic!("{why}"))
}

/// A file's letters page, laid out as the build does.
pub fn letters_of(file: &KeyboardFile) -> &'static Letters {
    let laid = keyboard_layout::lay_out(&file.rows, file.has_case);
    let laid = laid.unwrap_or_else(|why| panic!("{}: {}", file.file(), why.message()));
    let rows = laid
        .into_iter()
        .map(|row| KeyRow { parts: row.parts, keys: row.keys.into_iter().map(key_def).collect::<Vec<_>>().leak() });
    let rows: Vec<KeyRow> = rows.collect();
    let rows = rows.try_into().unwrap_or_else(|rows: Vec<KeyRow>| panic!("{}: {} rows", file.file(), rows.len()));
    let capitals = file.capitals().into_iter().map(|each| Capital { letter: each.letter, capital: each.capital });
    let held = file.held.iter().map(|held| {
        let offered: Vec<KeyAction> = held.offered.iter().map(|each| KeyAction::Char(*each)).collect();
        HeldLetter { letter: held.letter, offered: offered.leak() }
    });
    Box::leak(Box::new(Letters {
        code: file.code.clone().leak(),
        label: file.label.clone().leak(),
        has_case: file.has_case,
        rows,
        capitals: capitals.collect::<Vec<_>>().leak(),
        held: held.collect::<Vec<_>>().leak(),
    }))
}

fn key_def(key: LaidKey) -> KeyDef {
    let action = match key.cap {
        Cap::Char(character) => KeyAction::Char(character),
        Cap::Shift => KeyAction::Shift,
    };
    KeyDef { action, span: key.span, skip: key.skip }
}

/// The samples' typing, with `chosen` ticked after English.
fn on(chosen: &'static Letters) -> Keyboard {
    let keyboards = if chosen == ENGLISH { vec![ENGLISH] } else { vec![ENGLISH, chosen] };
    Keyboard { chosen: keyboards.len() - 1, keyboards, ..letters() }
}

/// `board` with the second row's `а` held, which offers four.
pub(super) fn holding(board: Keyboard) -> Keyboard {
    Keyboard { held: Some('а'), pressed: Some(Spot::Key { row: 1, index: 3 }), ..board }
}

pub(super) fn test_keys() -> &'static Letters {
    ALL.iter().find(|(_, each)| each.code == TEST).map_or(ENGLISH, |(_, each)| each)
}

/// Samples of the made-up keyboard beside its letters page.
const TEST_SAMPLES: [&str; 3] = ["editor-keys-test-shift", "editor-keys-test-held", "editor-keys-test-digits"];

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let names = ALL.iter().map(|(name, _)| *name).chain(TEST_SAMPLES);
    names.map(|name| (name, typing_top())).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let test = on(test_keys());
    let shift = Keyboard { shift: Shift::Once, ..test.clone() };
    let holding = holding(test.clone());
    let digits = Keyboard { page: KeyPage::Digits, ..test };
    let own = ALL.iter().map(|(name, each)| (*name, on(each)));
    let samples = own.chain(TEST_SAMPLES.into_iter().zip([shift, holding, digits]));
    samples.map(|(name, board)| (name, keys(board))).collect()
}
