//! What ends the app by itself waits for text.

use std::sync::Arc;

use ui::Label;

use super::when_done::{Leave, Words};
use super::{Ask, Flow, Nav, confirm};
use crate::app::App;
use crate::platform::UpdateStage;
use crate::remote::Source;

/// What waits until the editor's text is saved or dropped.
#[derive(Default)]
pub(super) struct Waiting {
    /// "Install update?" was confirmed over unsaved text.
    is_install_due: bool,
    /// What the last question said comes next; asked once.
    asked: Option<Label>,
}

impl Nav {
    /// Whether leaving would lose text: the editor's, or a line.
    pub fn holds_text(&self) -> bool {
        self.files.holds_text() || self.types_text() || self.asks_about_text() || self.queues_links()
    }

    /// Whether the open question came from a typed text.
    pub(super) fn asks_about_text(&self) -> bool {
        self.is_ask_typed && self.ask.is_some()
    }

    /// Whether links agreed to are not jobs yet.
    fn queues_links(&self) -> bool {
        Arc::strong_count(&self.linking) > 1
    }

    /// How far an update is; text or work holds it.
    pub(super) fn update_stage(&self, app: &App) -> UpdateStage {
        match app.plat.update_stage() {
            // What it waits for needs the screens and the keys.
            UpdateStage::Updated if self.holds_text() || self.update.is_held(app) => UpdateStage::Idle,
            stage => stage,
        }
    }

    /// Installs the downloaded release once no text is unsaved.
    pub(super) fn install_release(&mut self, app: &App) {
        if self.holds_text() {
            self.waiting.is_install_due = true;
        } else {
            app.install_update();
        }
    }

    /// The text is kept unsaved: no install waits for it.
    pub(super) fn keep_editing(&mut self) {
        self.waiting.is_install_due = false;
    }

    /// A pending START no longer counts.
    pub fn stay_open(&mut self) {
        self.music.stay_open();
    }

    /// Whether a prompt, screen, update or leave blocks START.
    fn blocks_exit(&self, app: &App) -> bool {
        self.ask.is_some()
            || self.qr.is_some()
            || self.notes.is_some()
            || self.scan.is_open()
            || self.setup.is_asking()
            || self.plan.controls().is_some()
            || self.plan.counting().is_some()
            || self.update_stage(app) != UpdateStage::Idle
            || self.waiting.is_install_due
            || !self.launching.is_free()
            || app.state.is_closing()
            || app.plat.has_power()
    }

    /// Whether a planned exit is due; asks for due power.
    pub fn is_leaving(&mut self, app: &App) -> bool {
        app.state.show_unsaved_text(self.holds_text());
        if self.files.take_exit_due() && matches!(self.exit(app, Source::Console), Flow::Exit) {
            return true;
        }
        self.plan.follow(&app.state);
        if self.holds_text() {
            self.music.stay_open();
            self.ask_to_save(app);
            return false;
        }
        if self.blocks_exit(app) {
            self.music.stay_open();
        } else if self.music.is_closing_due(app) {
            let Some(hold) = confirm::held(app, Leave::Exit) else { return true };
            self.open(hold);
        }
        if std::mem::take(&mut self.waiting).is_install_due {
            app.install_update();
        }
        let due = self.plan.due(|| app.state.transfer_count());
        due.is_some_and(|leave| matches!(confirm::leave_now(app, leave), Flow::Exit))
    }

    /// Whether the open question came up without a press.
    pub(super) fn is_ask_raised(&self) -> bool {
        matches!(&self.ask, Some(Ask::SaveChanges(unsaved)) if unsaved.is_raised())
    }

    /// Holds the plan; asks once about the editor's text.
    fn ask_to_save(&mut self, app: &App) {
        let planned = self.plan.hold().map(Words::effect);
        let (next, is_due) = match app.plat.update_stage() {
            // The update has the screens, and drops any question.
            UpdateStage::Updating => (None, false),
            UpdateStage::Idle if !self.waiting.is_install_due => (planned, app.state.transfer_count() == 0),
            UpdateStage::Idle | UpdateStage::Updated => (Some(Label::PromptUpdateRestarts), true),
        };
        // What it named no longer comes next.
        if next != self.waiting.asked && self.is_ask_raised() {
            self.ask = None;
            self.ask_changed();
        }
        if next.is_none() {
            self.waiting.asked = None;
        }
        if !is_due || next == self.waiting.asked || self.ask.is_some() {
            return;
        }
        if let Some(ask) = next.and_then(|next| self.files.ask_to_save(app, next)) {
            self.waiting.asked = next;
            self.open(ask);
        }
    }
}
