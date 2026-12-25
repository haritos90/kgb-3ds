//! The Store's sheet as the open question, on any tab.

use server::failure::Failure;
use server::toast::Toast;
use ui::model::{Hint, Prompt, Top};

use super::orders;
use super::sheet::{Asked, Kind, Outcome, Sheet};
use crate::app::App;
use crate::nav::control;
use crate::nav::{Ask, Flow, Keys, Nav};
use crate::period::CONFIRM_GUARD;

impl Nav {
    /// Raises a run's question; brings an open sheet its facts.
    pub(in crate::nav) fn follow_store_sheet(&mut self, app: &App) {
        if let Some(Ask::Store(sheet)) = &mut self.ask
            && (sheet.is_over() || !sheet.follow(app, &self.store.work))
        {
            self.ask = None;
        }
        self.relist_sheet(app);
        let is_covered = self.ask.is_some() || self.qr.is_some() || self.is_editing() || self.is_in_reader();
        if !is_covered && let Some(asked) = Asked::next(app, |run| self.store.work.is_plain(run)) {
            let sheet = self.store.work.sheet(Kind::Asked(asked));
            self.open(Ask::Store(sheet));
        }
        let Some(Ask::Store(sheet)) = &mut self.ask else { return self.store.work.close() };
        let has_come = self.store.work.serve(app, sheet);
        sheet.fit();
        if has_come {
            // A press made while it loaded confirms nothing.
            self.ask_row = sheet.row();
            self.ask_stamp = self.ask_stamp.wrapping_add(1);
            self.guard();
        }
    }

    /// Renews the apps of a sheet that is tried again.
    fn relist_sheet(&mut self, app: &App) {
        if let Some(Ask::Store(sheet)) = &mut self.ask
            && sheet.is_behind()
            && !self.store.is_reading_list()
            && !sheet.relist(|wanted| self.store.relisted(app, wanted))
        {
            app.refusals.because(Toast::NotStarted, Failure::NotFound);
            self.ask = None;
        }
    }

    /// Answers the open sheet with `keys`.
    pub(in crate::nav) fn sheet_input(&mut self, app: &App, mut sheet: Box<Sheet>, keys: &Keys) -> Flow {
        match sheet.input(keys, self.ask_since.elapsed() < CONFIRM_GUARD) {
            Outcome::Closed => return Flow::Stay,
            Outcome::Nothing => {
                app.refusals.toast(Toast::NothingToInstall, &[]);
                return Flow::Stay;
            }
            Outcome::Install(placings) => {
                self.store.work.install(app, placings);
                return Flow::Stay;
            }
            Outcome::Remove(leaves) => {
                self.store.work.remove(app, leaves);
                return Flow::Stay;
            }
            Outcome::Forget(id) => {
                orders::forget(app, id);
                return Flow::Stay;
            }
            Outcome::Again => self.store.read_again(),
            Outcome::Moved => self.guard(),
            Outcome::Stay => {}
        }
        self.ask_row = sheet.row();
        self.ask = Some(Ask::Store(sheet));
        Flow::Stay
    }

    /// The open sheet's facts, in place of the tab's list.
    pub(in crate::nav) fn sheet_top(&self) -> Option<Top> {
        if let Some(Ask::Store(sheet)) = &self.ask { Some(sheet.top()) } else { None }
    }

    /// A prompt's keys, and those that scroll a sheet's facts.
    pub(in crate::nav) fn prompt_hints(&self, prompt: &Prompt) -> Vec<Hint> {
        let scroll = if let Some(Ask::Store(sheet)) = &self.ask { sheet.scroll_hint() } else { None };
        let hints = control::prompt_hints(prompt, self.ask.as_ref().and_then(Ask::short_confirm));
        hints.into_iter().chain(scroll).collect()
    }
}
