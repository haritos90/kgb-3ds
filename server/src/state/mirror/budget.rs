//! What answers may send while a transfer runs.

use std::collections::VecDeque;
use std::time::Instant;

use crate::period::PICTURE_BUDGET_WINDOW;

/// Answers' bytes per window during transfers: 48 KiB a second.
pub(super) const BUSY_BUDGET_BYTES: usize = 96 * 1024;

/// An answer's size and when it leaves the window.
#[derive(Clone, Copy)]
struct Sent {
    until: Instant,
    bytes: usize,
}

impl Sent {
    /// An answer leaving at `now`; a large one stays longer.
    fn new(bytes: usize, now: Instant) -> Sent {
        let windows = u32::try_from(bytes.div_ceil(BUSY_BUDGET_BYTES)).unwrap_or(u32::MAX).max(1);
        Sent { until: now + PICTURE_BUDGET_WINDOW.saturating_mul(windows), bytes }
    }
}

/// Answers still in the window, outlasting the pages that asked.
#[derive(Default)]
pub(super) struct Budget {
    sent: VecDeque<Sent>,
    /// What the window held when the last page left.
    left: Option<Sent>,
}

impl Budget {
    fn window(&self) -> impl Iterator<Item = &Sent> {
        self.sent.iter().chain(&self.left)
    }

    /// Forgets answers past their window.
    pub(super) fn tidy(&mut self, now: Instant) {
        self.sent.retain(|sent| sent.until > now);
        self.left = self.left.filter(|left| left.until > now);
    }

    /// The same held as one answer, so no memory stays.
    pub(super) fn left(&self) -> Budget {
        let joined =
            |one: Sent, other: Sent| Sent { until: one.until.max(other.until), bytes: one.bytes + other.bytes };
        Budget { sent: VecDeque::new(), left: self.window().copied().reduce(joined) }
    }

    /// An answer of `bytes` left at `now`.
    pub(super) fn spend(&mut self, bytes: usize, now: Instant) {
        self.sent.push_back(Sent::new(bytes, now));
    }

    /// When the first answer leaves the window.
    pub(super) fn moves(&self) -> Option<Instant> {
        self.window().map(|sent| sent.until).min()
    }

    /// Whether `bytes` more fit while a transfer runs.
    pub(super) fn fits(&self, bytes: usize, is_busy: bool) -> bool {
        let spent: usize = self.window().map(|sent| sent.bytes).sum();
        // An empty window lets one answer of any size go.
        !is_busy || self.window().next().is_none() || spent + bytes <= BUSY_BUDGET_BYTES
    }

    /// Bytes it holds beside the store.
    pub(super) fn held(&self) -> usize {
        self.sent.capacity() * size_of::<Sent>()
    }
}
