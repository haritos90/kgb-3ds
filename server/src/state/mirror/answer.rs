//! An answer on its way to a page.

use std::io::{self, Write};
use std::sync::Arc;

use super::State;
use crate::lock::LockExt;

/// An answer's bytes in order: own heads and borrowed spans.
pub(super) type Parts = Vec<Arc<[u8]>>;

/// An answer's parts; the page's next waits until they're sent.
pub struct Answer {
    pub(super) parts: Parts,
    state: Arc<State>,
    watcher: u32,
}

impl Answer {
    pub(super) fn new(parts: Parts, state: &Arc<State>, watcher: u32) -> Answer {
        Answer { parts, state: Arc::clone(state), watcher }
    }

    /// Its length in bytes.
    pub fn size(&self) -> usize {
        self.parts.iter().map(|part| part.len()).sum()
    }

    /// Writes its parts in order.
    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        self.parts.iter().try_for_each(|part| out.write_all(part))
    }

    /// Its bytes in one piece.
    pub fn to_vec(&self) -> Vec<u8> {
        self.parts.concat()
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        let mirror = &self.state.mirror;
        let mut store = mirror.store.locked();
        store.sending = store.sending.saturating_sub(1);
        if let Some(watcher) = store.watcher(self.watcher) {
            watcher.is_sending = false;
        }
        drop(store);
        mirror.fresh.notify_all();
    }
}
