//! Completes what a note lacks of its titles.

use std::io;

use super::{Came, Installed, Mark, Noted, Notes, Stamp, save};
use crate::lock::LockExt;
use crate::platform::{Fs, Titles};
use crate::state::State;
use crate::title_id;
use crate::titles::installed::Dates;

/// Titles of only one of `runs` whose stamp lacks something.
#[optimize(size)]
fn partial(runs: &[&Installed]) -> Vec<(u64, Mark)> {
    let names = |run: &Installed, id| run.placed.has_title(id) || run.placed.arriving_titles.contains(&id);
    let mut found = Vec::new();
    for run in runs {
        for id in run.placed.titles() {
            let Some(mark) = run.mark(id) else { continue };
            if mark.is_partial() && runs.iter().filter(|other| names(other, id)).count() == 1 {
                found.push((id, mark));
            }
        }
    }
    found
}

impl Noted {
    /// Whether a stamp can be completed by what `installed` tells.
    pub(in crate::store) fn is_partial(&self, installed: impl Fn(u64) -> Option<u64>) -> bool {
        let runs: Vec<&Installed> = self.all().collect();
        partial(&runs).into_iter().any(|(id, mark)| installed(id).is_some_and(|on| mark.is_near(on)))
    }
}

impl Notes {
    /// Completes such stamps for good, while no title changes.
    #[optimize(size)]
    pub fn complete(&self, fs: &dyn Fs, system: &dyn Titles, state: &State) -> io::Result<()> {
        let _held = self.is_checked.locked();
        let before = Self::load(fs, state)?;
        let dates = Dates::new(fs);
        let read = |(id, mark): (u64, Mark)| {
            let installed = dates.of_id(id).filter(|on| mark.is_near(*on))?;
            let number = system.installed_version(id, title_id::media_for(id))?;
            let stamp = Stamp { number: Some(number), installed: Some(installed), came: Came::Late };
            mark.is_of(stamp).then_some((id, stamp))
        };
        let refs: Vec<&Installed> = before.iter().collect();
        let read: Vec<(u64, Stamp)> = partial(&refs).into_iter().filter_map(read).collect();
        // A run under way may have replaced one meanwhile.
        if state.is_changing_titles() {
            return Ok(());
        }
        let mut runs = before.clone();
        for (id, stamp) in read {
            runs.iter_mut().filter(|run| run.placed.has_title(id)).for_each(|run| run.placed.land_title(id, stamp));
        }
        save(fs, &before, &runs)
    }
}
