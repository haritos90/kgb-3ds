//! The Options of the selected job.

use server::failure::{Failure, Fault};
use server::files::Weight;
use server::platform::Worker;
use server::state::sections::Row;
use server::state::{Finished, JobEnd, Kind as JobKind, UndoSummary, Unfinished, Which};
use ui::Label;
use ui::model::{Bottom, Cell, Grid, Key};

use super::{State, rows};
use crate::app::App;
use crate::language;
use crate::nav::files::actions;
use crate::nav::link;
use crate::nav::release::Release;
use crate::nav::when_done::Plan;
use crate::nav::{Ask, Control, Effect, Frame, Keys};
use crate::remote::Source;

/// One cell of the Options.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Cancel,
    CancelAll,
    Undo,
    Forget,
    /// Installs the release a finished download left.
    Install,
    /// Fetches a kept download on from its kept link.
    Resume,
    /// Chooses what follows the last job.
    WhenDone,
}

/// Every cell on every row, greyed where it cannot act.
const CHOICES: [Choice; 7] = [
    Choice::Cancel,
    Choice::CancelAll,
    Choice::Undo,
    Choice::Forget,
    Choice::Install,
    Choice::Resume,
    Choice::WhenDone,
];
/// Laid out as the Files Options are.
const COLUMNS: usize = 2;

/// A and B while the Options are open.
pub const CONTROLS: [Control; 2] =
    [Control::named(&[Key::A], Label::ControlChoose), Control::named(&[Key::B], Label::ControlBack)];

impl Choice {
    fn label(self) -> Label {
        match self {
            Choice::Cancel => Label::ActionCancel,
            Choice::CancelAll => Label::ActionCancelAll,
            Choice::Undo => Label::ActionUndo,
            Choice::Forget => Label::ActionForget,
            Choice::Install => Label::ActionInstall,
            Choice::Resume => Label::ActionResume,
            Choice::WhenDone => Label::ControlWhenDone,
        }
    }
}

/// What the Options may do now.
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub(super) struct Offers {
    can_cancel: bool,
    can_cancel_all: bool,
    /// A job runs or waits, which something may follow.
    can_plan: bool,
    /// The finished job's undo entry.
    undo: Option<u32>,
    /// The row's download left a release to install.
    can_install: bool,
    kept: Option<Kept>,
}

/// A kept download's row, and what holds it back.
#[derive(Clone, Copy)]
struct Kept {
    /// Its whole link is known.
    has_link: bool,
    /// A job waits or runs with its link.
    is_busy: bool,
}

impl Offers {
    fn allows(&self, choice: Choice) -> bool {
        match choice {
            Choice::Cancel => self.can_cancel,
            Choice::CancelAll => self.can_cancel_all,
            Choice::Undo => self.undo.is_some(),
            Choice::Forget => self.undo.is_some() || self.kept.is_some_and(|kept| !kept.is_busy),
            Choice::Install => self.can_install,
            Choice::Resume => self.kept.is_some_and(|kept| kept.has_link && !kept.is_busy),
            Choice::WhenDone => self.can_plan,
        }
    }

    /// Why a kept download's greyed cell cannot act.
    fn held_back(&self, choice: Choice) -> Option<Label> {
        let kept = self.kept?;
        match choice {
            Choice::Resume | Choice::Forget if kept.is_busy => Some(Label::JobBusy),
            Choice::Resume if !kept.has_link => Some(Label::JobSendAgain),
            _ => None,
        }
    }

    pub(super) fn has_any(&self) -> bool {
        self.can_cancel
            || self.can_cancel_all
            || self.can_plan
            || self.undo.is_some()
            || self.can_install
            || self.kept.is_some()
    }
}

/// Queues a kept download again off-thread; refusals open Blocked.
fn resume(frame: &Frame, kept: &Unfinished) -> Effect {
    let (id, link) = (kept.id.clone(), kept.link.clone());
    let (open, state, refusals) = (frame.app.installer_opener(), frame.app.state.clone(), frame.app.refusals.clone());
    let started = frame.app.plat.spawn(
        Worker::Lane,
        Box::new(move || {
            let queued = open().map_err(Fault::from).and_then(|installer| installer.resume_download(&id));
            if let Err(fault) = queued {
                link::block_refused(&state, &refusals, &link, fault);
            }
        }),
    );
    if started.is_err() {
        link::block_refused(&frame.app.state, &frame.app.refusals, &kept.link, Fault::from(Failure::NoThread));
    }
    Effect::None
}

/// Builds a Forget prompt for `id` from cached undo summaries.
fn forget_ask(entries: &[UndoSummary], id: u32) -> Option<Ask> {
    let entry = entries.iter().find(|entry| entry.id == id)?;
    let weight = Weight { bytes: entry.bytes, items: entry.paths.len() as u64 };
    Some(Ask::ForgetUndo { id, paths: entry.paths.clone(), folders: entry.folders, weight, tickets: entry.tickets })
}

/// Loads `id` off-thread when no undo snapshot is cached.
fn forget_off_thread(storages: &dyn server::platform::Fs, state: &server::state::State, id: u32) -> Option<Ask> {
    let entries = server::undo::entries(storages, state).unwrap_or_default();
    let entry = entries.into_iter().find(|entry| entry.id == id)?;
    let paths: Vec<String> = entry.items.iter().map(|item| item.path.clone()).collect();
    let folders = entry.items.iter().filter(|item| item.is_folder).count();
    let weight = Weight { bytes: entry.bytes(), items: entry.items.len() as u64 };
    Some(Ask::ForgetUndo { id, paths, folders, weight, tickets: entry.tickets() })
}

impl State {
    pub(super) fn offers(&self, app: &App) -> Offers {
        let (undo, is_ready) = match self.row() {
            Some(Row::Finished(Finished::Job(job))) => (job.undo, job.end == JobEnd::Ready),
            _ => (None, false),
        };
        Offers {
            can_cancel: self.selected().is_some_and(|transfer| !transfer.is_cancelled()),
            can_cancel_all: self.sections.transfers().any(|transfer| !transfer.is_cancelled()),
            can_plan: self.is_busy(),
            undo,
            can_install: is_ready && app.update_to_install().is_some(),
            kept: match self.row() {
                Some(Row::Unfinished(kept)) => Some(Kept {
                    has_link: kept.full.is_some(),
                    is_busy: app.running_installer().is_some_and(|installer| installer.is_link_busy(&kept.id)),
                }),
                _ => None,
            },
        }
    }

    /// Opens on the first cell that can act.
    pub(super) fn open_options(&mut self, app: &App) {
        let offers = self.offers(app);
        self.options = Some(CHOICES.iter().position(|choice| offers.allows(*choice)).unwrap_or(0));
    }

    /// A or a tap chooses an enabled cell; B closes.
    pub(super) fn options_input(&mut self, frame: &Frame, keys: &Keys, cursor: usize, is_guarded: bool) -> Effect {
        let offers = self.offers(frame.app);
        if keys.is_pressed(Key::B) || !offers.has_any() {
            self.options = None;
            return Effect::None;
        }
        let cursor = actions::step(cursor, CHOICES.len(), COLUMNS, keys.up_down, keys.side);
        let is_open = |i: &usize| CHOICES.get(*i).is_some_and(|choice| offers.allows(*choice));
        let pressed = keys.row.filter(is_open).or(keys.is_pressed(Key::A).then_some(cursor).filter(is_open));
        // The press that opened them, repeated, chooses nothing.
        let chosen = pressed.filter(|_| !is_guarded);
        self.options = Some(chosen.unwrap_or(cursor));
        let Some(i) = chosen else { return Effect::None };
        self.options = None;
        match (CHOICES[i], offers.undo) {
            (Choice::Cancel, _) => self.cancel_selected(frame, keys.source),
            (Choice::CancelAll, _) => Effect::Ask(Ask::CancelAll),
            (Choice::WhenDone, _) => Effect::WhenDone,
            (Choice::Undo, Some(id)) => {
                crate::undo::restore(frame.app, id);
                Effect::None
            }
            (Choice::Forget, Some(id)) => self.forget(frame, id),
            (Choice::Undo, None) => Effect::None,
            (Choice::Install, _) => {
                Release::of(frame.app, true).map_or(Effect::None, |release| Effect::Ask(Ask::Release(release)))
            }
            // Delete forever on a kept download deletes the download.
            (Choice::Resume | Choice::Forget, _) => {
                let Some(Row::Unfinished(kept)) = self.row() else { return Effect::None };
                if CHOICES[i] == Choice::Resume {
                    return resume(frame, kept);
                }
                Effect::Ask(Ask::DeleteDownload { id: kept.id.clone(), name: kept.name.clone(), size: kept.size })
            }
        }
    }

    /// Asks before entry `id` goes forever, without blocking UI.
    fn forget(&self, frame: &Frame, id: u32) -> Effect {
        if let Some(entries) = frame.app.state.undo_snapshot() {
            return forget_ask(&entries, id).map_or(Effect::None, Effect::Ask);
        }
        if self.forget_lane.is_free() {
            let (storages, state) = (frame.app.storages.clone(), frame.app.state.clone());
            self.forget_lane.start(frame.app, move || forget_off_thread(storages.as_ref(), &state, id));
        }
        self.forget_lane.take().flatten().map_or(Effect::None, Effect::Ask)
    }

    /// An install is asked about; other jobs stop at once.
    fn cancel_selected(&self, frame: &Frame, source: Source) -> Effect {
        let Some(transfer) = self.selected() else { return Effect::None };
        if matches!(transfer.job().kind, JobKind::Install | JobKind::Queued) {
            let (id, name) = (transfer.id(), rows::shown_name(transfer.job(), &transfer.versions()));
            let deletes_part = transfer.holds_part();
            return Effect::Ask(Ask::CancelJob { id, name, title: Label::PromptCancelInstall, deletes_part });
        }
        frame.app.cancel(Which::One(transfer.id()), source);
        Effect::None
    }

    /// The Options, while they are open.
    pub fn options_bottom(&self, app: &App, plan: &Plan) -> Option<Bottom> {
        let cursor = self.options?;
        let offers = self.offers(app);
        let asks =
            self.selected().is_some_and(|transfer| matches!(transfer.job().kind, JobKind::Install | JobKind::Queued));
        let cell = |choice: &Choice| {
            let is_enabled = offers.allows(*choice);
            let value = match choice {
                Choice::WhenDone if is_enabled => plan.control(true, app.restart_waits()).value,
                _ => offers.held_back(*choice).filter(|_| !is_enabled).map_or_default(language::string),
            };
            Cell {
                label: language::string(choice.label()),
                value,
                is_enabled,
                is_current: false,
                opens_more: matches!(choice, Choice::CancelAll | Choice::Forget | Choice::Install | Choice::WhenDone)
                    || (*choice == Choice::Cancel && asks),
                switch: None,
            }
        };
        let note = self.row().map_or_default(rows::name);
        Some(Bottom::Grid(Grid {
            title: language::string(Label::HeadOptions),
            note,
            columns: COLUMNS,
            cells: CHOICES.iter().map(cell).collect(),
            cursor,
        }))
    }
}

#[cfg(test)]
mod tests;
