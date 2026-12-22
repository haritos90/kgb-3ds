//! Asks before edited settings restart the running server.

use server::config::Settings;
use server::config::restart;
use server::state;
use ui::Label;
use ui::model::{Command, Key, Line, Prompt, Tone};
use ui::screens;

use super::confirm::Ask;
use super::{Flow, Nav};
use crate::app::App;
use crate::language;

/// Settings the running server would restart into, as asked.
pub struct Restart {
    settings: Settings,
    /// What B goes back to.
    before: Settings,
    /// The settings that change, such as "Port, Bonjour".
    names: String,
    /// The Activities still running; empty with none.
    running: String,
}

/// The Activities still running, as the question names them.
fn running(app: &App) -> String {
    let locale = language::locale();
    app.state.with_transfers(|list| state::running(list.iter().map(|transfer| transfer.job().kind), locale))
}

impl Restart {
    fn new(app: &App, settings: &Settings, before: &Settings) -> Restart {
        // Closed NAND access is named too.
        let current = restart::with_nand_back(&app.state.settings(), before);
        let after = restart::restarted(&current, settings);
        let names: Vec<&str> =
            restart::changed_rows(&current, &after).map(|row| language::text(row.row.label)).collect();
        let names = screens::listed(&names, language::locale());
        Restart { settings: *settings, before: *before, names, running: running(app) }
    }

    #[cfg(test)]
    pub(in crate::nav) fn for_hint_test(app: &App) -> Restart {
        Restart::new(app, &Settings::default(), &app.state.settings())
    }

    /// Reads the running Activities again; true when they changed.
    pub fn refresh(&mut self, app: &App) -> bool {
        let running = running(app);
        let is_changed = running != self.running;
        self.running = running;
        is_changed
    }

    /// Whether Activities still run.
    fn is_busy(&self) -> bool {
        !self.running.is_empty()
    }

    /// The short confirm's word: now, or later.
    pub fn short_confirm(&self) -> Label {
        if self.is_busy() { Label::ControlLater } else { Label::ControlRestart }
    }

    /// Y restarts now, or with Activities once they end.
    pub fn prompt(&self) -> Prompt {
        let mut lines = vec![Line::new(language::string(Label::PromptRestartApplies), Tone::Plain)];
        let is_busy = self.is_busy();
        if is_busy {
            lines.push(Line::new(language::fill(Label::PromptRestartRunning, &[&self.running]), Tone::Warn));
        }
        let now = Command::new(Key::X, language::string(Label::ButtonRestartServerNow));
        let (confirm, alternative, hint) = if is_busy {
            (Label::ButtonRestartServerAfter, Some(now), language::string(Label::PromptPlanned))
        } else {
            (Label::ButtonRestartServerNow, None, String::new())
        };
        Prompt {
            title: language::string(Label::PromptRestartServer),
            title_warning: None,
            subtitle: String::new(),
            name: self.names.clone(),
            lines,
            cancel: Command::new(Key::B, language::string(Label::ButtonCancelChange)),
            facts: Vec::new(),
            choices: Vec::new(),
            cursor: 0,
            alternative,
            icon: None,
            confirm: Some(Command::new(Key::Y, language::string(confirm))),
            is_dangerous: false,
            hint,
        }
    }

    /// Y: at once while nothing runs, else once Activities end.
    pub fn confirm(&self, app: &mut App) -> Flow {
        if app.state.transfer_count() == 0 {
            app.restart_into(&self.settings);
            return Flow::Stay;
        }
        app.plan_restart(&self.settings);
        Flow::Note(Label::WhenDonePlannedServer)
    }

    /// X: at once, as gracefully as a stop.
    pub fn now(&self, app: &mut App) {
        app.restart_into(&self.settings);
    }

    /// Whether B opens the NAND access that the edit closed.
    pub fn reopens_nand(&self) -> bool {
        self.before.has_nand_access() && !self.settings.has_nand_access()
    }

    /// B: nothing restarts, and NAND is as open as before.
    pub fn cancel(&self, app: &mut App) {
        app.take_back(&self.before);
    }
}

impl Nav {
    /// Applies edits; one that restarts the running server asks first.
    pub(super) fn apply_edited(&mut self, app: &mut App, edited: Option<&Settings>) {
        let before = app.state.settings();
        if let Some(settings) = edited.and_then(|edited| app.apply_edited(edited)) {
            self.open(Ask::Restart(Box::new(Restart::new(app, &settings, &before))));
        }
    }
}

#[cfg(test)]
mod tests;
