//! What each console button does in the editor.

use crate::model::{Back, CaretMove, Key, KeyAction, Keyboard, VimBoard};

/// What a button depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonState {
    /// What the keyboard's keys do; none for standard keys.
    pub vim: Option<VimBoard>,
    /// B closes: standard keys, or Normal with nothing waiting.
    pub can_close: bool,
    /// START steps to the next ticked keyboard.
    pub can_switch: bool,
}

impl ButtonState {
    pub const STANDARD: ButtonState = ButtonState { vim: None, can_close: true, can_switch: false };

    /// The state `board` shows.
    pub fn of(board: &Keyboard) -> ButtonState {
        let can_close = board.vim.is_none() || board.back == Back::Close;
        ButtonState { vim: board.vim, can_close, can_switch: board.can_switch() }
    }
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonDoes {
    /// A key, to the document or to the vim mode.
    Key(KeyAction),
    /// The vim mode's Escape.
    Escape,
    Save,
    /// Closes, asking first if something is unsaved.
    Close,
    /// Steps through the key pages.
    Page(i32),
    /// Steps Shift as its key does: once, locked, off.
    Shift,
    /// Steps to the next ticked keyboard.
    NextKeyboard,
    /// Leaves the app as START does; unsaved text asks.
    Exit,
    Nothing,
}

/// What `key` does in `state`; the Circle Pad scrolls instead.
pub fn button_does(state: ButtonState, key: Key) -> ButtonDoes {
    let is_typing = matches!(state.vim, None | Some(VimBoard::Insert | VimBoard::Search | VimBoard::Ex));
    let caret = |motion| ButtonDoes::Key(KeyAction::Move(motion));
    match key {
        Key::Up => caret(CaretMove::Up),
        Key::Down => caret(CaretMove::Down),
        Key::Left => caret(CaretMove::Left),
        Key::Right => caret(CaretMove::Right),
        Key::X if is_typing => ButtonDoes::Key(KeyAction::Backspace),
        Key::X => ButtonDoes::Key(KeyAction::Char('x')),
        Key::A => ButtonDoes::Key(KeyAction::Enter),
        Key::Y => ButtonDoes::Save,
        Key::B if state.can_close => ButtonDoes::Close,
        Key::B => ButtonDoes::Escape,
        Key::L => ButtonDoes::Page(-1),
        Key::R => ButtonDoes::Page(1),
        Key::Select => ButtonDoes::Shift,
        Key::Start if state.can_switch => ButtonDoes::NextKeyboard,
        Key::Start => ButtonDoes::Exit,
        Key::ZL | Key::ZR => ButtonDoes::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::open;
    use super::super::{Vim, VimKey};
    use super::*;
    use crate::model::{ENGLISH, Letters};

    /// Standard, Normal idle, Visual or waiting, Insert, search, ex.
    const STATES: [ButtonState; 6] = [
        ButtonState::STANDARD,
        vim(VimBoard::Commands, true),
        vim(VimBoard::Commands, false),
        vim(VimBoard::Insert, false),
        vim(VimBoard::Search, false),
        vim(VimBoard::Ex, false),
    ];

    const fn vim(board: VimBoard, can_close: bool) -> ButtonState {
        ButtonState { vim: Some(board), can_close, can_switch: false }
    }

    fn key(action: KeyAction) -> ButtonDoes {
        ButtonDoes::Key(action)
    }

    #[test]
    fn each_button_does_one_thing_in_each_state() {
        let (back, x) = (key(KeyAction::Backspace), key(KeyAction::Char('x')));
        let (close, escape, enter) = (ButtonDoes::Close, ButtonDoes::Escape, key(KeyAction::Enter));
        let caret = |motion| key(KeyAction::Move(motion));
        let table = [
            (Key::Up, [caret(CaretMove::Up); 6]),
            (Key::Down, [caret(CaretMove::Down); 6]),
            (Key::Left, [caret(CaretMove::Left); 6]),
            (Key::Right, [caret(CaretMove::Right); 6]),
            (Key::A, [enter; 6]),
            (Key::B, [close, close, escape, escape, escape, escape]),
            (Key::X, [back, x, x, back, back, back]),
            (Key::Y, [ButtonDoes::Save; 6]),
            (Key::L, [ButtonDoes::Page(-1); 6]),
            (Key::R, [ButtonDoes::Page(1); 6]),
            (Key::Select, [ButtonDoes::Shift; 6]),
            (Key::Start, [ButtonDoes::Exit; 6]),
            (Key::ZL, [ButtonDoes::Nothing; 6]),
            (Key::ZR, [ButtonDoes::Nothing; 6]),
        ];
        for (button, does) in table {
            for (state, expected) in STATES.into_iter().zip(does) {
                assert_eq!(button_does(state, button), expected, "{button:?} in {state:?}");
            }
        }
    }

    /// The buttons' state while `vim` has the keys.
    fn buttons(vim: &Vim) -> ButtonState {
        ButtonState::of(&Keyboard { vim: Some(vim.board()), back: vim.back(), ..Keyboard::default() })
    }

    #[test]
    fn the_vim_mode_says_what_b_and_x_do() {
        let (mut document, mut vim) = (open("one two\n"), Vim::new());
        let mut seen = vec![buttons(&vim)];
        for keys in ["d", "⎋v", "⎋i", "⎋/", "⎋:", "⎋⎋R"] {
            for character in keys.chars() {
                let key = if character == '⎋' { VimKey::Escape } else { VimKey::Char(character) };
                vim.press(&mut document, key, 0);
            }
            seen.push(buttons(&vim));
        }
        assert_eq!(seen, [STATES[1], STATES[2], STATES[2], STATES[3], STATES[4], STATES[5], STATES[3]]);
        let standard = Keyboard { back: Back::Escape, ..Keyboard::default() };
        assert_eq!(ButtonState::of(&standard), ButtonState::STANDARD, "B closes standard keys");
    }

    #[test]
    fn start_steps_keyboards_where_letters_are_not_commands() {
        let start = |board: &Keyboard| button_does(ButtonState::of(board), Key::Start);
        let second: &'static Letters = Box::leak(Box::new(Letters { code: "second", label: "абв", ..*ENGLISH }));
        let ticked = Keyboard { keyboards: vec![ENGLISH, second], ..Keyboard::default() };
        assert_eq!(start(&Keyboard::default()), ButtonDoes::Exit, "one keyboard: START leaves the app");
        for vim in [None, Some(VimBoard::Insert), Some(VimBoard::Search)] {
            assert_eq!(start(&Keyboard { vim, ..ticked.clone() }), ButtonDoes::NextKeyboard, "{vim:?}");
        }
        for vim in [VimBoard::Commands, VimBoard::Ex] {
            assert_eq!(start(&Keyboard { vim: Some(vim), ..ticked.clone() }), ButtonDoes::Exit, "{vim:?}");
        }
    }

    #[test]
    fn the_d_pad_extends_a_visual_selection() {
        let (mut document, mut vim) = (open("one two\n"), Vim::new());
        vim.press(&mut document, VimKey::Char('v'), 0);
        for _ in 0..2 {
            if let ButtonDoes::Key(action) = button_does(buttons(&vim), Key::Right) {
                vim.press_action(&mut document, action, 0);
            }
        }
        assert_eq!(vim.selected(&document), Some(0..3));
    }
}
