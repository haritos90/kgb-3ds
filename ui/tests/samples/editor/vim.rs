//! The vim keys: modes, a waiting command, Visual, the line.

use ui::edit::{Document, Vim, VimKey};
use ui::model::{Back, BottomScreen, Held, Key, Keyboard, TopScreen, VimBoard};
use ui::screens::words_shown;
use ui::{Label, Language};

use super::super::own;
use super::{FOLDERS, NAME, SAVED, key_line, keys, opened, top_hinted};

/// Further apart than `jj` waits.
const KEY_GAP_MS: u64 = 2000;

/// The saved file, caret on `word`, then `typed` in vim.
fn typed(word: &str, typed: &str) -> (Document, Vim) {
    let mut document = opened(SAVED, SAVED.find(word).unwrap_or_default());
    let mut vim = Vim::new();
    for (i, character) in typed.chars().enumerate() {
        let key = if character == '⏎' { VimKey::NewLine } else { VimKey::Char(character) };
        vim.press(&mut document, key, i as u64 * KEY_GAP_MS);
    }
    (document, vim)
}

/// The top screen: vim's line; hints only light held keys.
fn top((document, vim): &(Document, Vim)) -> TopScreen {
    let back = if vim.back() == Back::Escape { Label::KeyEscape } else { Label::ControlExit };
    top_hinted(vim.page(document, own(FOLDERS), own(NAME)), key_line(back))
}

/// The keys; Insert offers the file's words.
fn bottom((document, vim): &(Document, Vim)) -> BottomScreen {
    let board = Some(vim.board());
    let mut words = if vim.board() == VimBoard::Insert { document.word_strip() } else { Vec::new() };
    words.truncate(words_shown(Language::DEFAULT, board, &words));
    let board = Keyboard {
        vim: board,
        back: vim.back(),
        words,
        can_save: document.is_unsaved(),
        can_undo: document.can_undo(),
        can_redo: document.can_redo(),
        ..Keyboard::default()
    };
    keys(board)
}

/// Each state with its name.
fn states() -> Vec<(&'static str, (Document, Vim))> {
    vec![
        ("editor-vim-normal", typed("sharp", "")),
        ("editor-vim-insert", typed("mono", "cwco")),
        ("editor-vim-replace", typed("mono", "Rcol")),
        ("editor-vim-pending", typed("Moonlit", "ci")),
        ("editor-vim-visual", typed("Pocket", "v5e")),
        ("editor-vim-visual-line", typed("volume", "Vj")),
        ("editor-vim-search", typed("[audio]", "/Moon")),
        ("editor-vim-not-found", typed("[audio]", "/Pixel Hero⏎")),
        ("editor-vim-ex", typed("[audio]", ":w")),
    ]
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let steered = steered().map(|(name, state, _)| (name, state));
    states().into_iter().chain(steered).map(|(name, state)| (name, top(&state))).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let states = states().into_iter().map(|(name, state)| (name, bottom(&state)));
    states
        .chain(
            steered().map(|(name, state, key)| (name, BottomScreen { held: Some(Held::Key(key)), ..bottom(&state) })),
        )
        .collect()
}

/// The D-pad held: Normal lights `j`, Insert lights nothing.
fn steered() -> [(&'static str, (Document, Vim), Key); 2] {
    [
        ("editor-vim-held-down", typed("sharp", "j"), Key::Down),
        ("editor-vim-insert-held-left", typed("mono", "cwco"), Key::Left),
    ]
}
