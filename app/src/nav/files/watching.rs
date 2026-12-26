//! A delete on the top screen until it ends.

use std::sync::Arc;

use server::lock::LockExt;
use server::state::{Phase, Transfer};
use ui::Label;
use ui::model::{Bottom, Command, Key, Line, Notice, Progress, Tone, Top};
use ui::screens::{self, NameRoom};

use super::{Effect, Keys, State, kinds};
use crate::app::App;
use crate::language;
use crate::nav::Ask;

/// The job followed, and the name it goes by.
pub struct Watching {
    transfer: Arc<Transfer>,
    title: String,
}

impl Watching {
    pub fn new(transfer: Arc<Transfer>, title: String) -> Watching {
        Watching { transfer, title }
    }

    /// Its state, its bytes when counted, then its files.
    fn lines(&self) -> Vec<Line> {
        let transfer = &self.transfer;
        let state = match transfer.phase() {
            Phase::Stopping => Label::FilesStopping,
            Phase::Waiting => Label::JobQueued,
            Phase::Running => Label::FilesDeleting,
        };
        let (done, total) = (transfer.done(), transfer.total());
        let counts_bytes = !transfer.counts_items() && total > 0;
        let sizes = counts_bytes
            .then(|| language::fill(Label::PositionOf, &[&language::size(done.min(total)), &language::size(total)]));
        let lines = [Some(language::string(state)), sizes, kinds::removed_of(transfer)];
        lines.into_iter().flatten().map(|line| Line::new(line, Tone::Muted)).collect()
    }

    fn notice(&self) -> Notice {
        let transfer = &self.transfer;
        let progress = (!transfer.is_queued()).then(|| Progress { done: transfer.done(), total: transfer.total() });
        Notice {
            title: screens::file_name(&self.title, NameRoom::Notice),
            lines: self.lines(),
            progress,
            ..self.keys()
        }
    }

    /// Move to background and Cancel; Cancel stays pressed while stopping.
    fn keys(&self) -> Notice {
        let actions = vec![
            Command::new(Key::B, language::string(Label::ButtonBackground)),
            Command::new(Key::X, language::string(Label::ControlCancel)),
        ];
        let where_shown = vec![Line::new(language::string(Label::PromptLongSubtitle), Tone::Muted)];
        let pressed = (self.transfer.phase() == Phase::Stopping).then_some(Key::X);
        Notice { title: String::new(), lines: where_shown, progress: None, actions, pressed }
    }
}

impl State {
    /// Follows `transfer`, whose screens replace the list.
    pub(super) fn watch(&mut self, transfer: Arc<Transfer>, title: String) {
        self.watching = Some(Watching::new(transfer, title));
    }

    pub(super) fn is_watching(&self) -> bool {
        self.watching.is_some()
    }

    /// Whether the delete followed is finishing its file to stop.
    pub(super) fn is_stopping(&self) -> bool {
        self.watching.as_ref().is_some_and(|watching| watching.transfer.phase() == Phase::Stopping)
    }

    /// Whether the row followed was a queued one, now ended.
    pub(super) fn is_watching_started(&self, app: &App) -> bool {
        let is_listed = |id| app.state.with_transfers(|list| list.iter().any(|transfer| transfer.id() == id));
        self.watching
            .as_ref()
            .is_some_and(|watching| watching.transfer.is_queued() && !is_listed(watching.transfer.id()))
    }

    pub(super) fn watching_top(&self) -> Option<Top> {
        self.watching.as_ref().map(|watching| Top::Notice(watching.notice()))
    }

    /// The buttons, and where the job goes on.
    pub(super) fn watching_bottom(&self) -> Option<Bottom> {
        self.watching.as_ref().map(|watching| Bottom::Notice(watching.keys()))
    }

    /// B leaves it running; X asks to stop.
    pub(super) fn watching_input(&mut self, keys: &Keys) -> Effect {
        if self.is_stopping() {
            return Effect::None;
        }
        if keys.is_pressed(Key::B) {
            self.watching = None;
            self.is_stale = true;
            return Effect::None;
        }
        match &self.watching {
            Some(watching) if keys.is_pressed(Key::X) => Effect::Ask(Ask::CancelJob {
                id: watching.transfer.id(),
                name: screens::file_name(&watching.title, NameRoom::Heading),
                title: Label::PromptCancelDelete,
                deletes_part: false,
            }),
            _ => Effect::None,
        }
    }

    /// Back to the list once the job is gone.
    pub(super) fn end_watching(&mut self, app: &App) {
        let id = self.watching.as_ref().map(|watching| watching.transfer.id());
        let is_running = |id| app.state.with_transfers(|list| list.iter().any(|transfer| transfer.id() == id));
        if id.is_some_and(|id| !is_running(id)) {
            self.watching = None;
            self.is_stale = true;
            *self.manager.measured.locked() = None;
        }
    }
}
