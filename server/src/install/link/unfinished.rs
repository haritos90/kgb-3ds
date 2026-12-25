//! Kept downloads: read at start, listed, resumed or deleted.

use super::part;
use super::record::Record;
use super::shown::bare;
use super::{job_name, logged, read_last_links};
use crate::failure::{Failure, Fault, Result};
use crate::install::Installer;
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::state::{Note, State, Unfinished};

/// The most kept downloads read at start.
const MOST_LISTED: usize = 64;

/// Lists the downloads kept on `fs`, as the app starts.
pub fn read_unfinished(fs: &dyn Fs, state: &State) {
    part::read_all(fs, MOST_LISTED)
        .into_iter()
        .rev()
        .for_each(|(id, record, size)| state.list_unfinished(listed(id, &record, size, None)));
    relink(fs, state);
}

/// `id`'s row: the bytes a resume keeps, of the whole.
fn listed(id: String, record: &Record, size: u64, full: Option<&str>) -> Unfinished {
    let (link, total, held) = (record.link.clone(), record.length, part::usable(record));
    let full = full
        .filter(|sent| bare(sent) == link)
        .map(str::to_string)
        .or_else(|| record.is_whole_link.then(|| link.clone()));
    Unfinished { id, name: job_name(&link), link, held, total, size, full }
}

/// Gives each kept download the kept link it came from.
fn relink_with(state: &State, kept: &str) {
    state.relink_unfinished(|id| kept.lines().find(|line| part::id_of(line) == id).map(str::to_string));
}

/// Reads last links and matches kept downloads with them.
fn relink(fs: &dyn Fs, state: &State) {
    let kept = read_last_links(fs, state).unwrap_or_default();
    relink_with(state, &kept);
}

impl Installer {
    /// Lists `id`'s download again when its part stayed.
    pub(super) fn relist(&self, id: &str, full: Option<&str>) {
        let _owned = self.downloads.locked();
        let fs = self.fs.as_ref();
        let Some(record) = part::read_record(fs, id) else { return };
        match crate::card::metadata(fs, &part::data_path(id)) {
            Ok(Some(data)) if data.size >= record.flushed && part::usable(&record) > 0 => {
                self.state.list_unfinished(listed(id.into(), &record, data.size, full));
                relink(fs, &self.state);
            }
            // Nothing a job could use: removed where found.
            Ok(_) => part::remove(fs, id),
            Err(_) => {}
        }
    }

    /// Matches kept downloads with `kept` without touching the card.
    pub(super) fn relink_unfinished_with(&self, kept: &str) {
        relink_with(&self.state, kept);
    }

    /// Fetches kept download `id` again, from its kept link.
    pub fn resume_download(&self, id: &str) -> Result<()> {
        let mut queue = self.queue.locked();
        // Its link waits or runs already: nothing new starts.
        if queue.each_link().any(|link| part::id_of(link) == id) {
            return Ok(());
        }
        let Some(kept) = self.state.take_unfinished(id) else { return Err(Failure::NotFound.into()) };
        let Some(full) = kept.full.clone() else {
            self.state.list_unfinished(kept);
            return Err(Failure::NotFound.into());
        };
        let queued = self
            .can_push_links(&queue, 1)
            .and_then(|()| self.wake_worker().map_err(Fault::from))
            .and_then(|()| self.push_links(&mut queue, &[&full]));
        if let Err(fault) = queued {
            self.state.list_unfinished(kept);
            return Err(fault);
        }
        drop(queue);
        self.wake.notify_one();
        self.state.log(Note::install_queued(logged(&full).as_ref()));
        Ok(())
    }

    /// Whether `id`'s link waits its turn or runs.
    pub fn is_link_busy(&self, id: &str) -> bool {
        self.queue.locked().each_link().any(|link| part::id_of(link) == id)
    }

    /// Removes kept download `id`, its part and its record.
    pub fn delete_download(&self, id: &str) -> bool {
        if self.is_link_busy(id) {
            return false;
        }
        let _owned = self.downloads.locked();
        let Some(kept) = self.state.take_unfinished(id) else { return false };
        part::remove(self.fs.as_ref(), &kept.id);
        true
    }
}
