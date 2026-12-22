//! The titles scan: installed titles, then homebrew on the card.

use std::sync::Arc;

use super::{Active, JobEnd, Kind, Reach, State, Transfer};
use crate::failure::Fault;
use crate::lock::LockExt;

/// The scan's one row while its passes run.
#[derive(Default)]
pub(super) struct Scan {
    row: Option<Active>,
    /// Passes running now.
    running: u32,
    /// Passes still to come before the row ends.
    expected: u32,
    /// The next scan reads the card too.
    has_card_pass: bool,
    failure: Option<Fault>,
    is_cancelled: bool,
}

/// One pass of the titles scan; dropped, it is cancelled.
pub struct ScanPass {
    state: Arc<State>,
    pub transfer: Arc<Transfer>,
    is_open: bool,
}

impl State {
    /// The next scan reads the card as a second pass.
    pub fn scan_card_too(&self) {
        self.scan.locked().has_card_pass = true;
    }

    /// Joins the running titles scan, or begins it.
    pub fn scan_pass(self: &Arc<Self>) -> ScanPass {
        let mut scan = self.scan.locked();
        let joined = scan.row.as_ref().map(|row| row.transfer.clone());
        let transfer = if let Some(transfer) = joined {
            scan.expected = scan.expected.saturating_sub(1);
            transfer
        } else {
            let row = self.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
            row.transfer.set_counts_items(true);
            let expected = u32::from(std::mem::take(&mut scan.has_card_pass));
            let transfer = row.transfer.clone();
            *scan = Scan { row: Some(row), expected, ..Scan::default() };
            transfer
        };
        scan.running += 1;
        ScanPass { state: self.clone(), transfer, is_open: true }
    }
}

impl ScanPass {
    /// Ends this pass; the last one ends the row.
    pub fn end(mut self, end: JobEnd) {
        self.close(end);
    }

    fn close(&mut self, end: JobEnd) {
        if !std::mem::take(&mut self.is_open) {
            return;
        }
        let mut scan = self.state.scan.locked();
        match end {
            JobEnd::Failed(fault) => drop(scan.failure.get_or_insert(fault)),
            JobEnd::Cancelled | JobEnd::Dropped(_) => scan.is_cancelled = true,
            JobEnd::Done | JobEnd::Newer(_) | JobEnd::Ready | JobEnd::Warned(_) => {}
        }
        scan.running = scan.running.saturating_sub(1);
        if scan.running > 0 || scan.expected > 0 {
            return;
        }
        let Some(row) = scan.row.take() else { return };
        let end = match (scan.failure.take(), scan.is_cancelled) {
            (Some(fault), _) => JobEnd::Failed(fault),
            (None, true) => JobEnd::Cancelled,
            // Items past the most read count as looked at.
            (None, false) => {
                row.transfer.complete();
                JobEnd::Done
            }
        };
        drop(scan);
        row.end(end);
    }
}

impl Drop for ScanPass {
    fn drop(&mut self) {
        self.close(JobEnd::Cancelled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::failure::Failure;
    use crate::state::Finished;

    /// Each finished row: kind, done, total and how it ended.
    fn rows(state: &State) -> Vec<(Kind, u64, u64, JobEnd)> {
        let row = |item: Finished| match item {
            Finished::Job(ended) => Some((ended.job.kind, ended.done, ended.total, ended.end)),
            Finished::Install(_) => None,
        };
        state.finished().into_iter().filter_map(row).collect()
    }

    #[test]
    fn the_titles_and_the_card_are_one_row_that_tells_either_failure() {
        let state = State::new(Settings::default());
        state.scan_card_too();
        let titles = state.scan_pass();
        titles.transfer.add_total(3);
        titles.transfer.add(3);
        titles.end(JobEnd::Done);
        assert_eq!((state.transfer_count(), rows(&state).len()), (1, 0), "the card pass is still to come");
        let card = state.scan_pass();
        card.transfer.add_total(5);
        card.transfer.add(4);
        card.end(JobEnd::Failed(Failure::NotFound.into()));
        assert_eq!(rows(&state), [(Kind::TitleScan, 7, 8, JobEnd::Failed(Failure::NotFound.into()))]);
        // A pass alone is the same row, and replaces it.
        let alone = state.scan_pass();
        alone.transfer.add_total(2);
        drop(alone);
        assert_eq!(rows(&state), [(Kind::TitleScan, 0, 2, JobEnd::Cancelled)]);
        let both = (state.scan_pass(), state.scan_pass());
        both.0.end(JobEnd::Done);
        assert_eq!(state.transfer_count(), 1);
        both.1.end(JobEnd::Done);
        assert_eq!(rows(&state), [(Kind::TitleScan, 0, 0, JobEnd::Done)]);
    }
}
