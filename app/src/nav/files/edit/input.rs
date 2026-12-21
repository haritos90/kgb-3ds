//! The editor's buttons, touch and Circle Pad.

use std::time::Instant;

use ui::edit::{Ask as VimAsk, ButtonDoes, ButtonState, VimKey, button_does};
use ui::model::{Key, KeyAction, Spot};
use ui::screens::EDITOR_WINDOW;

use super::{Session, Then, Unsaved};
use crate::app::App;
use crate::nav::files::State;
use crate::nav::reader::PACE;
use crate::nav::{Ask, Effect, Frame, Keys};
use crate::remote::Source;

/// The buttons the editor reads, in the order they act.
const BUTTONS: [Key; 12] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::A,
    Key::B,
    Key::X,
    Key::Y,
    Key::L,
    Key::R,
    Key::Select,
    Key::Start,
];

/// What a key asks past the document.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wants {
    Nothing,
    Save,
    SaveThenLeave,
    Leave,
    Discard,
    Exit,
}

impl Wants {
    /// The first of two asks.
    fn or(self, other: Wants) -> Wants {
        if self == Wants::Nothing { other } else { self }
    }

    /// What the vim mode asks of the app.
    fn of(ask: Option<VimAsk>) -> Wants {
        match ask {
            None => Wants::Nothing,
            Some(VimAsk::Save) => Wants::Save,
            Some(VimAsk::Close) => Wants::Leave,
            Some(VimAsk::SaveThenClose) => Wants::SaveThenLeave,
            Some(VimAsk::Discard) => Wants::Discard,
        }
    }
}

impl Session {
    /// What a key does to the file or vim.
    fn act(&mut self, action: KeyAction) -> Wants {
        let now = self.now_ms();
        let ask = if let Some(vim) = self.vim.as_mut() {
            vim.press_action(&mut self.document, action, now)
        } else {
            self.document.apply(action);
            None
        };
        self.follow_vim();
        Wants::of(ask)
    }

    /// What a console button does.
    fn button(&mut self, key: Key) -> Wants {
        match button_does(ButtonState::of(&self.keyboard), key) {
            ButtonDoes::Key(action) => {
                self.keyboard.drop_held();
                self.act(action)
            }
            ButtonDoes::Escape => {
                let now = self.now_ms();
                let ask = self.vim.as_mut().and_then(|vim| vim.press(&mut self.document, VimKey::Escape, now));
                self.follow_vim();
                Wants::of(ask)
            }
            ButtonDoes::Save => Wants::Save,
            ButtonDoes::Close => Wants::Leave,
            ButtonDoes::Page(by) => {
                self.keyboard.drop_held();
                self.keyboard.page = self.keyboard.page.step(by);
                Wants::Nothing
            }
            ButtonDoes::Shift => {
                self.keyboard.step_shift();
                Wants::Nothing
            }
            ButtonDoes::NextKeyboard => {
                self.keyboard.next_keyboard();
                Wants::Nothing
            }
            ButtonDoes::Exit => Wants::Exit,
            ButtonDoes::Nothing => Wants::Nothing,
        }
    }

    /// A tap on row `row` of the keys.
    fn tap(&mut self, row: usize) -> Wants {
        let board = self.board();
        let Some(spot) = board.spots().get(row).copied() else { return Wants::Nothing };
        if let Spot::Word(at) = spot {
            if let Some(word) = board.words.get(at) {
                let now = self.now_ms();
                match self.vim.as_mut() {
                    Some(vim) => vim.put_word(&mut self.document, word, now),
                    None => {
                        self.document.put_word(word);
                    }
                }
            }
            return Wants::Nothing;
        }
        self.keyboard.press(spot).map_or(Wants::Nothing, |action| self.act(action))
    }

    /// A finger stayed on `row`: a letter offers others.
    fn hold(&mut self, row: usize) {
        if let Some(spot) = self.board().spots().get(row).copied() {
            self.keyboard.hold(spot);
        }
    }
}

impl State {
    /// Buttons, taps and the stick edit; B and START leave.
    pub(in crate::nav::files) fn edit_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let Some(session) = self.session.as_mut() else {
            if keys.is_pressed(Key::B) {
                self.cancel_opening();
            }
            return Effect::None;
        };
        let mut wants = Wants::Nothing;
        let mut is_changed = false;
        for key in BUTTONS.into_iter().filter(|key| keys.is_pressed(*key)) {
            is_changed = true;
            wants = wants.or(session.button(key));
        }
        if let Some(row) = keys.row {
            is_changed = true;
            wants = wants.or(session.tap(row));
        }
        if let Some(row) = keys.hold_row {
            is_changed = true;
            session.hold(row);
        }
        is_changed |= session.document.steer(keys.stick, EDITOR_WINDOW, (&PACE, Instant::now()));
        // A page's `:q!` asks, and its Discard stays the console's.
        let wants = if wants == Wants::Discard && keys.source == Source::Page { Wants::Leave } else { wants };
        let effect = self.wanted(frame.app, wants);
        if is_changed || !matches!(effect, Effect::None) { effect } else { Effect::Still }
    }

    /// What the editor asked of the app.
    fn wanted(&mut self, app: &App, wants: Wants) -> Effect {
        match wants {
            Wants::Nothing => Effect::None,
            Wants::Save => self.save_unsaved(app, None),
            Wants::SaveThenLeave => self.save_unsaved(app, Some(Then::Close)),
            Wants::Leave => self.leave_or_ask(app, Then::Close),
            Wants::Exit => self.leave_or_ask(app, Then::Exit),
            Wants::Discard => {
                self.leave_edit();
                Effect::None
            }
        }
    }

    /// Saves what is unsaved; a file as read needs nothing.
    fn save_unsaved(&mut self, app: &App, then: Option<Then>) -> Effect {
        let Some(session) = &self.session else { return Effect::None };
        if session.document.is_unsaved() {
            return self.save_text(app, then, false).map_or(Effect::None, Effect::Ask);
        }
        match then {
            Some(then) => self.leave_or_ask(app, then),
            None => Effect::None,
        }
    }

    /// Leaves for `then`, asking first when text is unsaved.
    fn leave_or_ask(&mut self, app: &App, then: Then) -> Effect {
        let Some(session) = &self.session else { return Effect::None };
        if session.document.is_unsaved() {
            return Effect::Ask(Ask::SaveChanges(Unsaved::new(app, &session.path, then)));
        }
        match then {
            Then::Close => {
                self.leave_edit();
                Effect::None
            }
            Then::Exit => Effect::Exit,
        }
    }
}
