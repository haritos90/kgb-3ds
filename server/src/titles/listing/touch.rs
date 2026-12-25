//! The list after an install, a removal or a refresh.

use std::io;
use std::sync::atomic::Ordering;

use super::{Listing, TitleSource, bare};
use crate::lock::LockExt;
use crate::platform::Media;

impl Listing {
    /// Lists one title again, as installed or removed.
    pub fn touch(&self, source: &dyn TitleSource, id: u64, media: Media) {
        let scan = self.scan.locked();
        let epoch = {
            let mut held = self.held.locked();
            self.kept.forget(id);
            held.unpause();
            if !held.has_all_of(media) {
                return;
            }
            held.epoch
        };
        let found = source.build(id, media);
        let mut held = self.held.locked();
        self.kept.forget(id);
        held.unpause();
        if !held.has_all_of(media) || held.epoch != epoch {
            return;
        }
        match (held.position(id, media), found) {
            (Some(at), Ok(Some(build))) => held.set(at, bare(&build)),
            (Some(at), Ok(None)) => held.remove(at),
            (None, Ok(Some(build))) => held.push(bare(&build)),
            (None, Ok(None)) => return,
            // Neither here nor gone: the whole list is read again.
            (_, Err(error)) => {
                held.unlist();
                *self.unread.locked() = Some(error);
            }
        }
        self.wants_facts.store(true, Ordering::Release);
        drop((held, scan));
        self.changed(true);
    }

    /// Why a title could not be read, once.
    pub fn take_unread(&self) -> Option<io::Error> {
        self.unread.locked().take()
    }

    /// Drops the list and its kept readings; all is reread.
    pub fn forget(&self) {
        let mut held = self.held.locked();
        self.kept.clear();
        held.unlist();
        drop(held);
        self.changed(true);
    }
}

#[cfg(test)]
mod tests;
