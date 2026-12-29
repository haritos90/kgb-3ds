//! Whose app an installed title is by now.

use crate::homebrew::Release;
use crate::platform::Fs;
use crate::store::note::{Installed, Mark, Noted, Stamp};
use crate::titles::installed::Dates;
use crate::titles::rows::Row;
use crate::titles::{Family, claimed};

/// When the titles that notes name were installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::store) struct Times(Vec<(u64, u64)>);

impl Times {
    /// Looks in each folder: a kept list may lag.
    pub fn read(fs: &dyn Fs, noted: &Noted) -> Times {
        let dates = Dates::new(fs);
        let mut ids: Vec<u64> = noted.all().flat_map(|run| run.placed.titles()).collect();
        ids.sort_unstable();
        ids.dedup();
        Times(ids.into_iter().filter_map(|id| Some((id, dates.of_id(id)?))).collect())
    }

    /// The same, looking again where `runs` tell of another copy.
    pub fn renewed<'a>(&self, fs: &dyn Fs, rows: &[Row], runs: impl Iterator<Item = &'a Installed>) -> Times {
        let (mut times, dates) = (self.clone(), Dates::new(fs));
        for (run, id) in runs.flat_map(|run| run.placed.titles().map(move |id| (run, id))) {
            let is_another = |(title, mark): (&Family, Mark)| !mark.is_of(self.of(title));
            if family(rows, id).zip(run.mark(id)).is_some_and(is_another)
                && let Some(on) = dates.of_id(id)
            {
                match times.0.binary_search_by_key(&id, |(kept, _)| *kept) {
                    Ok(at) => times.0[at].1 = on,
                    Err(at) => times.0.insert(at, (id, on)),
                }
            }
        }
        times
    }

    /// When the folder of the title `id` says so.
    pub fn at(&self, id: u64) -> Option<u64> {
        self.0.binary_search_by_key(&id, |(kept, _)| *kept).ok().map(|at| self.0[at].1)
    }

    /// How `title` reads now.
    pub fn of(&self, title: &Family) -> Stamp {
        let installed = self.at(title.id).or(title.installed);
        Stamp { number: title.base.as_ref().map(|base| base.version), installed, ..Stamp::default() }
    }
}

/// The installed titles, and the signed table that names them.
#[derive(Clone, Copy)]
pub(in crate::store) struct Titles<'a> {
    pub rows: &'a [Row],
    pub signed: &'a [Release],
    pub times: &'a Times,
}

/// The installed title `id` among `rows`.
pub(in crate::store) fn family(rows: &[Row], id: u64) -> Option<&Family> {
    rows.iter().find_map(|row| match row {
        Row::Title { family, .. } if family.id == id => Some(&**family),
        _ => None,
    })
}

impl Titles<'_> {
    /// Whether another than `app` took `id` since its run.
    pub fn is_lost(&self, id: u64, (mark, is_signed): (Mark, bool), app: Option<(&[Release], usize)>) -> bool {
        let Some(title) = family(self.rows, id).filter(|title| !mark.is_of(self.times.of(title))) else {
            return false;
        };
        let is_anothers = |(apps, at)| claimed::is_anothers(apps, at, title);
        // What the signed table names is its app's alone.
        app.is_some_and(is_anothers) || (!is_signed && claimed::named(self.signed, title).is_some())
    }
}
