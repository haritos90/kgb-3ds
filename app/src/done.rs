//! The Done list on the card, across runs.

use std::time::Instant;

use server::platform::Worker;
use server::state::Note;

use crate::app::App;

/// Puts the last run's rows ahead of this run's.
pub fn restore(app: &App) {
    app.state.restore_finished(app.sd.as_ref(), app.update_to_install().is_some());
}

impl App {
    /// Writes a changed list once still, on a worker.
    pub fn tick_done(&self, now: Instant) {
        if !self.state.is_finished_due(now) {
            return;
        }
        let (sd, state) = (self.sd.clone(), self.state.clone());
        let job = move || {
            state.log_err(state.save_finished(sd.as_ref(), false), Note::done_list_not_kept);
        };
        if let Err(error) = self.plat.spawn(Worker::Keep, Box::new(job)) {
            self.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
        }
    }

    /// Writes the list at exit, jobs still listed as interrupted.
    pub fn keep_done(&self) {
        self.state.log_err(self.state.save_finished(self.sd.as_ref(), true), Note::done_list_not_kept);
    }
}

#[cfg(test)]
mod tests;
