//! The running Luma3DS's game-patching switch.

use server::failure::Failure;
use server::firm::Firm;
use server::firm::patching::{self, GamePatching, SetError};
use server::toast::Toast;
use ui::Label;
use ui::model::{MenuRow, Opens, Switch, Tone};

use super::panel::{NONE, PENDING};
use super::{Page, Row, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;
use crate::nav::{Ask, Effect, Frame};

/// The value it changed from, and the save's outcome.
type Saved = (Option<bool>, Result<GamePatching, SetError>);

#[derive(Default)]
pub(super) struct Patching {
    saving: Lane<Saved>,
    /// What Luma3DS runs on while the saved value differs.
    running: Option<bool>,
}

/// The saved value of the Luma3DS row under the cursor.
fn selected(state: &State) -> Option<&GamePatching> {
    let Row::Firm { firm, .. } = state.current_row()? else { return None };
    match firm.as_ref() {
        Firm::Luma(luma) => Some(&luma.game_patching),
        Firm::File(_) => None,
    }
}

/// What Luma3DS runs on, once a change made it differ.
pub(super) fn running(state: &State) -> Option<bool> {
    state.patching.running
}

/// Whether `saved` differs from what Luma3DS runs on.
fn waits(saved: &GamePatching, running: Option<bool>) -> bool {
    running.zip(saved.is_on()).is_some_and(|(running, saved)| running != saved)
}

/// On or Off, noting a restart; a dash when unknown.
pub(super) fn text(saved: &GamePatching, running: Option<bool>) -> String {
    let Some(is_on) = saved.is_on() else { return NONE.to_string() };
    let word = language::string(if is_on { Label::FactOn } else { Label::FactOff });
    if waits(saved, running) { language::fill(Label::SettingValueAfterRestart, &[&word]) } else { word }
}

/// Whether no save runs or waits to be taken.
pub(super) fn is_idle(state: &State) -> bool {
    state.patching.saving.is_free()
}

/// The Options row: a switch when the value is known.
pub(super) fn menu_row(state: &State, is_enabled: bool) -> MenuRow {
    let name = language::string(Label::TitleGamePatching);
    let mut row = MenuRow {
        name,
        value: String::new(),
        note: String::new(),
        tone: Tone::Plain,
        opens: Opens::Nothing,
        is_enabled,
    };
    if !is_idle(state) {
        row.value = PENDING.to_string();
        return row;
    }
    if let Some(saved @ GamePatching::Saved { is_on, .. }) = selected(state) {
        row.opens = Opens::Switch(Switch { is_on: *is_on, default: None });
        if waits(saved, state.patching.running) {
            row.note = language::string(Label::SettingAfterRestart);
            row.tone = Tone::Warn;
        }
    } else {
        row.value = NONE.to_string();
        row.tone = Tone::Muted;
    }
    row
}

/// Opens the question, or says why the value cannot change.
pub(super) fn choose(state: &mut State, frame: &Frame) -> Effect {
    match selected(state) {
        Some(expected @ GamePatching::Saved { is_on, .. }) => {
            let ask = Ask::GamePatching { is_on: !*is_on, expected: Box::new(expected.clone()) };
            state.page = Page::Panel;
            Effect::Ask(ask)
        }
        Some(GamePatching::Refused(refusal)) => {
            frame.app.refusals.toast(Toast::NotChanged, &[language::text(refusal.cause())]);
            Effect::None
        }
        None => Effect::None,
    }
}

impl State {
    /// Starts the change off the screen thread.
    pub fn set_game_patching(&self, app: &App, expected: GamePatching, is_on: bool) {
        let (fs, shared, from) = (app.sd.clone(), app.state.clone(), expected.is_on());
        let job = move || (from, patching::set(fs.as_ref(), &shared, &expected, is_on));
        if !self.patching.saving.start(app, job) {
            app.refusals.because(Toast::NotChanged, Failure::NoThread);
        }
    }

    /// Takes a finished change; offers the restart it needs.
    pub fn finish_game_patching(&mut self, app: &App) -> Option<Ask> {
        let (from, result) = self.patching.saving.take()?;
        // The card holds the truth, whatever the change did.
        self.built = None;
        self.properties.forget();
        let written = match result {
            Ok(written) => written,
            Err(SetError::Refused(refusal)) => {
                self.homebrew.reload();
                app.refusals.toast(Toast::NotChanged, &[language::text(refusal.cause())]);
                return None;
            }
            Err(SetError::Failed(fault)) => {
                self.homebrew.reload();
                app.refusals.toast(Toast::NotChanged, &[&language::cause(&fault)]);
                return None;
            }
        };
        self.patching.running = self.patching.running.or(from);
        for firm in &mut self.cached.firms {
            if let Firm::Luma(luma) = firm {
                luma.game_patching = written.clone();
            }
        }
        self.homebrew.note_patching_saved();
        // Changing back to what runs leaves nothing to restart for.
        let is_on = written.is_on().filter(|_| waits(&written, self.patching.running))?;
        Some(Ask::GamePatchingDone { is_on })
    }
}

#[cfg(test)]
mod tests;
