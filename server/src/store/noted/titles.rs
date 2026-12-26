//! Whose app an installed title is by now.

use std::collections::{HashMap, HashSet};

use crate::homebrew::Release;
use crate::platform::Fs;
use crate::store::note::Noted;
use crate::time::DAY_SECONDS;
use crate::titles::installed::Dates;
use crate::titles::rows::Row;
use crate::titles::{Family, claimed};

/// When the titles that notes name were installed.
#[derive(Clone, Debug, Default)]
pub(in crate::store) struct Times(HashMap<u64, u64>);

impl Times {
    /// Looks in each folder: a kept list may lag.
    pub fn read(fs: &dyn Fs, noted: &Noted) -> Times {
        let dates = Dates::new(fs);
        let ids: HashSet<u64> = noted.all().flat_map(|run| run.placed.titles()).copied().collect();
        Times(ids.into_iter().filter_map(|id| Some((id, dates.of_id(id)?))).collect())
    }

    /// When `title` was installed, also if that was since.
    pub fn of(&self, title: &Family) -> Option<u64> {
        self.0.get(&title.id).copied().max(title.installed)
    }
}

/// The installed titles, and the signed table that names them.
#[derive(Clone, Copy)]
pub(in crate::store) struct Titles<'a> {
    pub rows: &'a [Row],
    pub signed: &'a [Release],
    pub times: &'a Times,
}

/// Whether a run from `when` installed what dates from `on`.
pub(in crate::store) fn is_by(when: u64, on: Option<u64>) -> bool {
    // No run lasts a day: beyond, it is another copy.
    on.is_none_or(|on| on.abs_diff(when) <= DAY_SECONDS)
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
    pub fn is_lost(&self, id: u64, (when, is_signed): (u64, bool), app: Option<(&[Release], usize)>) -> bool {
        let Some(title) = family(self.rows, id).filter(|title| !is_by(when, self.times.of(title))) else {
            return false;
        };
        let is_anothers = |(apps, at)| claimed::is_anothers(apps, at, title);
        // What the signed table names is its app's alone.
        app.is_some_and(is_anothers) || (!is_signed && claimed::named(self.signed, title).is_some())
    }
}
