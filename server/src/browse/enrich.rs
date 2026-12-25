//! Visible-first micro-batch planning and time-bounded execution.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Compact micro-batch size for live row updates.
pub const ENRICH_BATCH_MAX: usize = 6;

/// Visible window and selected row of a scrollable list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewport {
    pub cursor: usize,
    pub first: usize,
    pub visible: usize,
}

impl Viewport {
    /// The rows on screen, of `total`.
    pub fn shown(self, total: usize) -> Range<usize> {
        let first = self.first.min(total);
        first..first.saturating_add(self.visible).min(total)
    }
}

/// Picks up to `limit` indices: cursor, visible, below, above.
pub fn plan_batch(total: usize, viewport: Viewport, limit: usize, mut needs: impl FnMut(usize) -> bool) -> Vec<usize> {
    if total == 0 || limit == 0 {
        return Vec::new();
    }
    let mut picked = Vec::with_capacity(limit.min(total));
    let cursor = (viewport.cursor < total).then_some(viewport.cursor);
    if let Some(at) = cursor
        && needs(at)
    {
        picked.push(at);
        if picked.len() >= limit {
            return picked;
        }
    }
    let shown = viewport.shown(total);
    let ranges = [shown.clone(), shown.end..total, 0..shown.start];
    for range in ranges {
        for idx in range {
            if Some(idx) == cursor {
                continue;
            }
            if needs(idx) {
                picked.push(idx);
                if picked.len() >= limit {
                    return picked;
                }
            }
        }
    }
    picked
}

/// Runs `step` over `items`, stopping on cancel or `budget`.
pub fn run_batch<T, R>(
    items: Vec<T>,
    budget: Duration,
    cancel: &AtomicBool,
    mut step: impl FnMut(T) -> Option<R>,
) -> Vec<R> {
    let started = Instant::now();
    let mut done = Vec::with_capacity(items.len());
    for (tried, item) in items.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if tried > 0 && started.elapsed() >= budget {
            break;
        }
        if let Some(result) = step(item) {
            done.push(result);
        }
    }
    done
}
