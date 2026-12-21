//! The game card's actions, which refuse.

use std::sync::Arc;

use server::failure::Failure;
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key};

use super::prompts::Blocked;
use super::storages::card_name;
use super::{Ask, Effect, Frame, Keys, Page, State, actions};
use crate::app::App;
use crate::language;
use crate::platform::{Inserted, Slot};

/// One action on the inserted card's game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CardAction {
    Install,
    /// Save as CCI.
    Save,
    /// Convert to CIA.
    Convert,
}

const CARD_ACTIONS: [CardAction; 3] = [CardAction::Install, CardAction::Save, CardAction::Convert];

impl CardAction {
    fn label(self) -> Label {
        match self {
            CardAction::Install => Label::CardInstall,
            CardAction::Save => Label::CardSaveCci,
            CardAction::Convert => Label::CardConvertCia,
        }
    }
}

/// The 3DS card in the slot, its game read.
fn game_card(app: &App) -> Option<Arc<Inserted>> {
    app.plat.game_card().filter(|card| card.slot == Slot::Ctr && card.title.is_some())
}

/// Whether the card offers its actions.
pub fn has_actions(app: &App) -> bool {
    game_card(app).is_some()
}

/// The refusal: apps cannot read the card's game data.
pub fn refuse(app: &App, action: CardAction) -> Effect {
    let Some(card) = game_card(app) else { return Effect::None };
    Effect::Ask(Ask::Blocked { name: card_name(&card), why: Blocked::Card(action, Failure::CardUnreadable) })
}

impl State {
    /// A or a tap chooses an action; B goes back.
    pub(super) fn card_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize) -> Effect {
        if keys.is_pressed(Key::B) || !has_actions(frame.app) {
            self.page = Page::Storages;
            return Effect::None;
        }
        let cursor = actions::step(cursor, CARD_ACTIONS.len(), 1, keys.up_down, 0);
        let tapped = keys.row.filter(|i| *i < CARD_ACTIONS.len());
        let chosen = tapped.or(keys.is_pressed(Key::A).then_some(cursor));
        self.page = Page::Card { cursor: chosen.unwrap_or(cursor) };
        let Some(action) = chosen.map(|i| CARD_ACTIONS[i]) else { return Effect::None };
        self.page = Page::Storages;
        refuse(frame.app, action)
    }
}

/// The card's Options: each action.
pub(super) fn bottom(app: &App, cursor: usize) -> Bottom {
    let cell = |action: &CardAction| Cell {
        label: language::string(action.label()),
        value: language::UNKNOWN.to_string(),
        is_enabled: true,
        is_current: false,
        opens_more: true,
        switch: None,
    };
    Bottom::Grid(Grid {
        title: language::string(Label::HeadOptions),
        note: game_card(app).as_deref().map_or_default(card_name),
        columns: 1,
        cells: CARD_ACTIONS.iter().map(cell).collect(),
        cursor,
    })
}
