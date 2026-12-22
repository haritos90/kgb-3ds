//! The games table's rows for the listed titles.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::Listing;
use crate::games::Facts;
use crate::lock::LockExt;
use crate::platform::Fs;

impl Listing {
    /// The table's rows for the titles, as last read.
    pub fn facts(&self) -> Arc<Facts> {
        self.facts.locked().clone()
    }

    /// Has the reader read the new table's rows.
    pub fn table_changed(&self) {
        let mut held = self.held.locked();
        self.is_table_new.store(true, Ordering::Release);
        self.wants_facts.store(true, Ordering::Release);
        held.unpause();
    }

    /// Reads the rows again once the table or titles change.
    pub fn check_facts(&self, fs: Option<&dyn Fs>) {
        if !self.wants_facts.swap(false, Ordering::AcqRel) {
            return;
        }
        let Some(fs) = fs else { return };
        let is_table_new = self.is_table_new.swap(false, Ordering::AcqRel);
        let ids: Vec<u64> = self.held.locked().titles.iter().map(|title| title.id).collect();
        let facts = self.facts();
        // An unreadable card keeps the rows read before.
        if !is_table_new && facts.covers(fs, ids.iter().copied()).unwrap_or(true) {
            return;
        }
        let Ok(read) = Facts::read(fs, ids) else { return };
        if read != *facts {
            *self.facts.locked() = Arc::new(read);
            self.changed(false);
        }
    }
}

#[cfg(test)]
mod tests;
