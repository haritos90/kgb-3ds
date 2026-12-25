//! One line typed on the keys of the touch screen.

use ui::Label;
use ui::edit::{BUTTONS, ButtonDoes};
use ui::model::{Key, KeyAction, Keyboard, LineField, SEARCH_CHARS, Tab};

use super::control::Control;
use super::{Flow, Keys, Nav, TextInput, link};
use crate::app::App;
use crate::language;

/// A list that narrows while its search is typed.
pub(super) trait Searches {
    /// Notes the search and the row; gives the search.
    fn begin_search(&mut self) -> String;
    /// Narrows the list to `text`, from the top.
    fn search_for(&mut self, text: &str);
    /// Forgets what was noted, or puts it back.
    fn end_search(&mut self, is_kept: bool);
}

/// What a key asks past the line; the greatest counts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Wants {
    Nothing,
    /// The text changed, and the list with it.
    Follow,
    /// The console's own keyboard, on the text so far.
    System,
    Cancel,
    Done,
}

/// Does `action` to the line of `board`.
fn act(board: &mut Keyboard, action: KeyAction) -> Wants {
    if action == KeyAction::System {
        return Wants::System;
    }
    let is_changed = board.line.as_mut().is_some_and(|line| line.apply(action));
    if is_changed { Wants::Follow } else { Wants::Nothing }
}

/// What a console button does to `board`.
fn button(board: &mut Keyboard, key: Key) -> Wants {
    match board.button(key) {
        ButtonDoes::Key(action) => act(board, action),
        ButtonDoes::Save => Wants::Done,
        ButtonDoes::Close => Wants::Cancel,
        ButtonDoes::Escape
        | ButtonDoes::Page(_)
        | ButtonDoes::Shift
        | ButtonDoes::NextKeyboard
        | ButtonDoes::Exit
        | ButtonDoes::Nothing => Wants::Nothing,
    }
}

/// Hands one frame's buttons, tap and hold to `board`.
fn press(board: &mut Keyboard, keys: &Keys) -> Wants {
    let mut wants = Wants::Nothing;
    for key in BUTTONS.into_iter().filter(|key| keys.is_pressed(*key)) {
        wants = wants.max(button(board, key));
    }
    if let Some(spot) = keys.row.and_then(|row| board.spots().get(row).copied())
        && let Some(action) = board.press(spot)
    {
        wants = wants.max(act(board, action));
    }
    if let Some(spot) = keys.hold_row.and_then(|row| board.spots().get(row).copied()) {
        board.hold(spot);
    }
    wants
}

/// What the top screen's bottom line names while typing.
pub(super) fn controls() -> Vec<Control> {
    vec![
        Control::named(&[Key::A], Label::HintDone),
        Control::named(&[Key::B], Label::ControlCancel),
        Control::listed(&[Key::L, Key::R], Label::HintPages),
    ]
}

impl Nav {
    /// The open tab's list, where a search narrows it.
    fn searched(&mut self) -> Option<&mut dyn Searches> {
        match self.tab {
            Tab::Titles => Some(&mut *self.titles),
            Tab::Files => Some(&mut *self.files),
            Tab::Music => Some(&mut *self.music),
            Tab::Store => Some(&mut *self.store),
            Tab::Home | Tab::System => None,
        }
    }

    /// Opens the keys on the open tab's search so far.
    pub(super) fn open_search(&mut self) {
        let Some(text) = self.searched().map(Searches::begin_search) else { return };
        let line = LineField::new(&text, language::text(Label::KeyboardSearch), SEARCH_CHARS);
        self.typing = Some(Box::new(Keyboard { line: Some(line), can_save: true, ..Keyboard::default() }));
        self.guard();
    }

    /// Hands the input to the line being typed, if any.
    pub(super) fn line_input(&mut self, keys: &Keys) -> Option<Flow> {
        let wants = press(self.typing.as_mut()?, keys);
        if wants != Wants::Nothing {
            self.follow_line();
        }
        match wants {
            // The press that opened the keys ends nothing.
            Wants::Done if self.is_guarded() => {}
            Wants::Done => self.end_line(true),
            Wants::Cancel => self.end_line(false),
            Wants::System => return self.system_input().map(Flow::Type),
            Wants::Nothing | Wants::Follow => {}
        }
        Some(Flow::Stay)
    }

    /// The system keyboard on the line so far.
    fn system_input(&self) -> Option<TextInput> {
        let line = self.typing.as_ref()?.line.as_ref()?;
        Some(TextInput { hint: line.hint, initial: line.text.clone() })
    }

    /// Narrows the list by the line as it stands.
    fn follow_line(&mut self) {
        let Some(board) = self.typing.take() else { return };
        if let Some((list, line)) = self.searched().zip(board.line.as_ref()) {
            list.search_for(&line.text);
        }
        self.typing = Some(board);
    }

    /// Closes the keys, the search kept or put back.
    pub(super) fn end_line(&mut self, is_kept: bool) {
        self.typing = None;
        if let Some(list) = self.searched() {
            list.end_search(is_kept);
        }
    }

    /// The system keyboard's text; none, or blank, cancels.
    pub fn typed(&mut self, app: &App, text: Option<String>) {
        if let Some(line) = self.typing.as_mut().and_then(|board| board.line.as_mut()) {
            if let Some(text) = text {
                line.put(&text);
                self.follow_line();
            }
            return;
        }
        let text = text.filter(|text| !text.trim().is_empty());
        let ask = if std::mem::take(&mut self.is_typing_link) {
            text.map(|text| link::entry(app, &text))
        } else if self.system.take_typing() {
            self.system.typed(app, text)
        } else if self.store.is_typing() {
            self.store.typed(app, text)
        } else if self.music.is_typing() {
            self.music.typed(app, text)
        } else {
            self.files.typed(app, text)
        };
        if let Some(ask) = ask {
            self.open(ask);
        }
    }
}

#[cfg(test)]
mod tests;
