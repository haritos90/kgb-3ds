//! One line typed on the keys of the touch screen.

use server::toast::Toast;
use ui::Label;
use ui::edit::{BUTTONS, ButtonDoes};
use ui::model::{Key, KeyAction, Keyboard, LineField, SEARCH_CHARS, Tab};

use super::control::Control;
use super::{Flow, Keys, Nav, TextInput, files, link, music, store, titles};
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

/// The open tab's list; `dyn` costs every thread counted stack.
enum Searched<'a> {
    Titles(&'a mut titles::State),
    Files(&'a mut files::State),
    Music(&'a mut music::State),
    Store(&'a mut store::State),
}

impl Searches for Searched<'_> {
    fn begin_search(&mut self) -> String {
        match self {
            Searched::Titles(list) => list.begin_search(),
            Searched::Files(list) => list.begin_search(),
            Searched::Music(list) => list.begin_search(),
            Searched::Store(list) => list.begin_search(),
        }
    }

    fn search_for(&mut self, text: &str) {
        match self {
            Searched::Titles(list) => list.search_for(text),
            Searched::Files(list) => list.search_for(text),
            Searched::Music(list) => list.search_for(text),
            Searched::Store(list) => list.search_for(text),
        }
    }

    fn end_search(&mut self, is_kept: bool) {
        match self {
            Searched::Titles(list) => list.end_search(is_kept),
            Searched::Files(list) => list.end_search(is_kept),
            Searched::Music(list) => list.end_search(is_kept),
            Searched::Store(list) => list.end_search(is_kept),
        }
    }
}

/// The keys while open, and what their line is for.
pub(super) struct Typing {
    pub(super) board: Keyboard,
    /// The tab's list narrows as the line changes.
    is_search: bool,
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
    if let Some(spot) = keys.row.and_then(|row| board.spots().nth(row))
        && let Some(action) = board.press(spot)
    {
        wants = wants.max(act(board, action));
    }
    if let Some(spot) = keys.hold_row.and_then(|row| board.spots().nth(row)) {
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
    /// Whether an open line types a link.
    pub(super) fn types_link(&self) -> bool {
        self.is_typing_link || self.store.is_typing()
    }

    /// Whether the open line is no search: closing loses it.
    pub(super) fn types_text(&self) -> bool {
        self.typing.as_ref().is_some_and(|typing| !typing.is_search)
    }

    /// The open tab's list, where a search narrows it.
    fn searched(&mut self) -> Option<Searched<'_>> {
        match self.tab {
            Tab::Titles => Some(Searched::Titles(&mut self.titles)),
            Tab::Files => Some(Searched::Files(&mut self.files)),
            Tab::Music => Some(Searched::Music(&mut self.music)),
            Tab::Homebrew | Tab::Store => Some(Searched::Store(&mut self.store)),
            Tab::Home | Tab::System => None,
        }
    }

    /// Opens the keys on the open tab's search so far.
    pub(super) fn open_search(&mut self) {
        let Some(text) = self.searched().map(|mut list| list.begin_search()) else { return };
        self.open_keys(LineField::new(&text, language::text(Label::KeyboardSearch), SEARCH_CHARS), true);
    }

    /// Opens the keys on `line`; whoever asked takes its text.
    pub(super) fn open_line(&mut self, line: LineField) {
        self.open_keys(line, false);
    }

    fn open_keys(&mut self, line: LineField, is_search: bool) {
        let board = Keyboard { line: Some(line), can_save: true, ..Keyboard::default() };
        self.typing = Some(Box::new(Typing { board, is_search }));
        self.guard();
    }

    /// Hands the input to the line being typed, if any.
    pub(super) fn line_input(&mut self, app: &App, keys: &Keys) -> Option<Flow> {
        let wants = press(&mut self.typing.as_mut()?.board, keys);
        if wants != Wants::Nothing {
            self.follow_line();
        }
        match wants {
            // The press that opened the keys ends nothing.
            Wants::Done if self.is_guarded() => {}
            Wants::Done => self.end_line(app, true),
            Wants::Cancel => self.end_line(app, false),
            Wants::System => return Some(self.system_input(app).map_or(Flow::Stay, Flow::Type)),
            Wants::Nothing | Wants::Follow => {}
        }
        Some(Flow::Stay)
    }

    /// The system keyboard on the line, unless work writes.
    fn system_input(&self, app: &App) -> Option<TextInput> {
        let line = self.typing.as_ref()?.board.line.as_ref()?;
        // It lets the console sleep, which cuts a write short.
        let Some(open) = app.state.open_keyboard() else {
            app.refusals.toast(Toast::KeyboardWaits, &[]);
            return None;
        };
        Some(TextInput { hint: line.hint, initial: line.text.clone(), most: line.room(), open })
    }

    /// Narrows the list by a search as it stands.
    fn follow_line(&mut self) {
        let Some(typing) = self.typing.take_if(|typing| typing.is_search) else { return };
        if let Some((mut list, line)) = self.searched().zip(typing.board.line.as_ref()) {
            list.search_for(&line.text);
        }
        self.typing = Some(typing);
    }

    /// Closes the keys; a text not done is dropped.
    fn end_line(&mut self, app: &App, is_done: bool) {
        let Some(typing) = self.typing.take() else { return };
        if typing.is_search {
            if let Some(mut list) = self.searched() {
                list.end_search(is_done);
            }
            return;
        }
        let line = typing.board.line.as_ref().filter(|_| is_done);
        self.take_text(app, line.map(|line| line.text.clone()));
        // A refused name stays, to be put right.
        if self.file_lists().any(|files| files.is_typing()) {
            self.typing = Some(typing);
        }
    }

    /// Closes the keys for another tab; a search stays.
    pub(super) fn leave_line(&mut self, app: &App) {
        let is_search = self.typing.as_ref().is_some_and(|typing| typing.is_search);
        self.end_line(app, is_search);
    }

    /// Takes the system keyboard's text into the line.
    pub fn typed(&mut self, text: Option<String>) {
        let line = self.typing.as_mut().and_then(|typing| typing.board.line.as_mut());
        if let Some((line, text)) = line.zip(text) {
            line.put(&text);
            self.follow_line();
        }
    }

    /// Hands the text on; none, or blank, cancels.
    fn take_text(&mut self, app: &App, text: Option<String>) {
        let text = text.filter(|text| !text.trim().is_empty());
        let ask = if std::mem::take(&mut self.is_typing_link) {
            text.map(|text| link::entry(app, &text))
        } else if self.store.is_typing() {
            self.store.typed(app, text)
        } else if self.music.is_typing() {
            self.music.typed(app, text);
            None
        } else {
            self.file_lists().find(|files| files.is_typing()).and_then(|files| files.typed(app, text))
        };
        if let Some(ask) = ask {
            self.open(ask);
            self.is_ask_typed = true;
        }
    }
}

#[cfg(test)]
mod tests;
