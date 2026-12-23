//! What the console and its pages share of the Store.

#[cfg(test)]
mod tests;

use std::io;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::CheckState;
use super::homebrew::Apps;
use crate::games::{self, Catalogue, Found, Matches, Query, RowMarks, TitleIds, play_later};
use crate::lock::LockExt;
use crate::period::STORE_QUERY_KEPT;
use crate::platform::Fs;
use crate::state::State;

/// What the console tells its pages of the Store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Share {
    /// None until the console has read its apps.
    pub apps: Option<Arc<Apps>>,
    pub homebrew: CheckState,
    pub games: CheckState,
    /// The console's region code, such as `EUR`.
    pub region: Option<&'static str>,
}

/// The rows installed and listed, and what they came from.
struct KeptMarks {
    catalogue: Catalogue,
    installed: TitleIds,
    listed: Arc<TitleIds>,
    marks: Arc<RowMarks>,
}

/// A page's last query, for its next windows.
struct Slot {
    query: Query,
    marks: Arc<RowMarks>,
    matches: Arc<Matches>,
    used: Instant,
}

/// What is known of the games table on the card.
#[derive(Default)]
struct Kept {
    /// None until first looked for.
    found: Option<Found>,
    /// Play later, and the turn it was read at.
    listed: Option<(u32, Arc<TitleIds>)>,
    marks: Option<KeptMarks>,
    slot: Option<Slot>,
}

/// Its locks are never held while the card is read.
#[derive(Default)]
pub struct Shelf {
    share: Mutex<Share>,
    kept: Mutex<Kept>,
    moves: AtomicU32,
}

impl State {
    /// The Store's shelf, one for the console and its pages.
    pub fn shelf(&self) -> Arc<Shelf> {
        self.extension()
    }
}

impl Shelf {
    /// Moves with every change a page should ask about again.
    pub fn turn(&self) -> u32 {
        self.moves.load(Ordering::Acquire).wrapping_add(play_later::turn())
    }

    fn moved(&self) {
        self.moves.fetch_add(1, Ordering::Release);
    }

    pub fn share(&self) -> Share {
        self.share.locked().clone()
    }

    /// Tells the pages `share`; the same again moves nothing.
    pub fn publish(&self, share: Share) {
        let mut held = self.share.locked();
        let is_same = *held == share;
        let old = std::mem::replace(&mut *held, share);
        drop(held);
        // Its apps go outside the lock.
        drop(old);
        if !is_same {
            self.moved();
        }
    }

    /// Forgets the games after a new table or index.
    pub fn forget_games(&self) {
        let dropped = std::mem::take(&mut *self.kept.locked());
        drop(dropped);
        self.moved();
    }

    /// The games table, looked for again only once changed.
    pub fn games(&self, fs: &dyn Fs) -> io::Result<Found> {
        let kept = self.kept.locked().found;
        if let Some(Found::Ready(catalogue)) = kept
            && catalogue.is_fresh(fs)?
        {
            return Ok(Found::Ready(catalogue));
        }
        let found = games::find(fs)?;
        if kept != Some(found) {
            *self.kept.locked() = Kept { found: Some(found), ..Kept::default() };
        }
        if kept.is_some_and(|kept| kept != found) {
            self.moved();
        }
        Ok(found)
    }

    /// The titles on Play later, read again once it changed.
    pub fn listed(&self, fs: &dyn Fs) -> io::Result<Arc<TitleIds>> {
        // Read before the list, so a change meanwhile shows.
        let turn = play_later::turn();
        if let Some((read, listed)) = &self.kept.locked().listed
            && *read == turn
        {
            return Ok(listed.clone());
        }
        let listed = Arc::new(play_later::ids(fs)?);
        self.kept.locked().listed = Some((turn, listed.clone()));
        Ok(listed)
    }

    /// Marks rows by `installed`, and by Play later if readable.
    pub fn marks(&self, fs: &dyn Fs, catalogue: &Catalogue, installed: &TitleIds) -> io::Result<Arc<RowMarks>> {
        let listed = self.listed(fs).unwrap_or_default();
        if let Some(kept) = &self.kept.locked().marks
            && Arc::ptr_eq(&kept.listed, &listed)
            && kept.catalogue == *catalogue
            && kept.installed == *installed
        {
            return Ok(kept.marks.clone());
        }
        let marks = Arc::new(catalogue.marks(fs, installed, &listed)?);
        let kept = KeptMarks { catalogue: *catalogue, installed: installed.clone(), listed, marks: marks.clone() };
        self.kept.locked().marks = Some(kept);
        Ok(marks)
    }

    /// Answers a page's `query`, kept for its next windows.
    pub fn matches(
        &self,
        fs: &dyn Fs,
        catalogue: &Catalogue,
        query: Query,
        marks: &Arc<RowMarks>,
        now: Instant,
    ) -> io::Result<Arc<Matches>> {
        if let Some(matches) = self.reused(&query, marks, now) {
            return Ok(matches);
        }
        let matches = Arc::new(catalogue.query(fs, &query, marks)?);
        self.kept.locked().slot = Some(Slot { query, marks: marks.clone(), matches: matches.clone(), used: now });
        Ok(matches)
    }

    /// The kept answer to `query`; another question's is dropped.
    fn reused(&self, query: &Query, marks: &Arc<RowMarks>, now: Instant) -> Option<Arc<Matches>> {
        self.sweep(now);
        let mut kept = self.kept.locked();
        let slot = kept.slot.as_mut().filter(|slot| slot.query == *query && Arc::ptr_eq(&slot.marks, marks));
        if let Some(slot) = slot {
            slot.used = now;
            return Some(slot.matches.clone());
        }
        kept.slot = None;
        None
    }

    /// Drops a page's query that no page asked for lately.
    pub fn sweep(&self, now: Instant) {
        let mut kept = self.kept.locked();
        if kept.slot.as_ref().is_some_and(|slot| now.saturating_duration_since(slot.used) >= STORE_QUERY_KEPT) {
            kept.slot = None;
        }
    }

    /// Drops a page's query, as when the server stops.
    pub fn drop_query(&self) {
        self.kept.locked().slot = None;
    }

    /// The bytes a page's kept query holds.
    #[cfg(test)]
    pub(super) fn query_bytes(&self) -> Option<usize> {
        self.kept.locked().slot.as_ref().map(|slot| slot.matches.bytes())
    }
}
