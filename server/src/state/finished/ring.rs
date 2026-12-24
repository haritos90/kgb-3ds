//! The finished rows in order, each under its own number.

use std::collections::VecDeque;

use super::{Finished, FinishedJob};
use crate::state::Kind;

/// Finished installs and jobs kept for the lists.
pub(super) const FINISHED_KEPT: usize = 32;

/// A finished row, and the number no other row gets.
#[derive(Clone, Debug)]
pub struct Listed {
    pub number: u32,
    pub row: Finished,
}

/// Finished list with a runtime sequence for at-most-once delivery.
pub struct Ring {
    pub items: VecDeque<Listed>,
    /// The last row's number.
    numbered: u32,
    pub next_seq: u64,
    /// Highest job sequence dropped when the ring filled.
    pub evicted_seq: u64,
}

impl Ring {
    pub fn new() -> Ring {
        Ring { items: VecDeque::with_capacity(FINISHED_KEPT), numbered: 0, next_seq: 0, evicted_seq: 0 }
    }

    /// `row` under the next number.
    pub fn number(&mut self, row: Finished) -> Listed {
        self.numbered = self.numbered.wrapping_add(1);
        Listed { number: self.numbered, row }
    }

    /// The rows, oldest first.
    pub fn rows(&self) -> impl Iterator<Item = &Finished> {
        self.items.iter().map(|item| &item.row)
    }
}

/// A download joins the newest one when it reads on.
pub(super) fn merged(finished: &mut VecDeque<Listed>, ended: FinishedJob) -> FinishedJob {
    let is_download = |item: &Listed| matches!(&item.row, Finished::Job(job) if job.job.kind == Kind::Download);
    let newest = finished.iter().rposition(is_download);
    let is_read_on = |at: &usize| matches!(&finished[*at].row, Finished::Job(earlier) if earlier.is_read_on_by(&ended));
    match newest.filter(is_read_on).and_then(|at| finished.remove(at)) {
        Some(Listed { row: Finished::Job(earlier), .. }) => earlier.joined(ended),
        _ => ended,
    }
}

/// Adds `item`, dropping the oldest when full.
pub(super) fn keep(ring: &mut Ring, item: Finished) {
    if ring.items.len() == FINISHED_KEPT
        && let Some(Listed { row: Finished::Job(dropped), .. }) = ring.items.pop_front()
    {
        ring.evicted_seq = ring.evicted_seq.max(dropped.seq);
    }
    let item = ring.number(item);
    ring.items.push_back(item);
}
