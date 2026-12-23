//! Folders weighed while a question about them is open.

use std::sync::{Arc, Mutex};

use server::files::{self as jobs, Weight};
use server::lock::LockExt;
use server::platform::Entry;
use server::state;

use super::State;
use super::manager::Measured;
use crate::app::App;

/// Items an open question weighs; closing it stops that.
pub struct Weighing {
    state: Arc<state::State>,
    slot: Arc<Mutex<Option<Measured>>>,
    paths: Vec<String>,
}

impl Weighing {
    /// What all of them weigh, once known.
    pub fn weight(&self) -> Option<Weight> {
        let measured = self.slot.locked();
        measured.as_ref().filter(|measured| measured.paths == self.paths).and_then(|measured| measured.weight)
    }
}

impl Drop for Weighing {
    fn drop(&mut self) {
        let is_unread = |measured: &mut Measured| measured.paths == self.paths && measured.weight.is_none();
        if self.slot.locked().take_if(is_unread).is_some() {
            let job = jobs::measure_job(&self.paths);
            self.state.with_transfers(|list| {
                list.iter().filter(|transfer| *transfer.job() == job).for_each(|transfer| transfer.cancel());
            });
        }
    }
}

impl State {
    /// Weighs `targets`, at `paths`, for a question.
    pub(super) fn weigh(&mut self, app: &App, targets: &[Entry], paths: Vec<String>) -> Weighing {
        self.measure(app, targets, paths.clone());
        Weighing { state: app.state.clone(), slot: self.manager.measured.clone(), paths }
    }
}
