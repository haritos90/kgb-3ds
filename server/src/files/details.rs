//! Times and item counts of listed entries, asked in batches.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::browse::{DirStatsCache, ENRICH_BATCH_MAX, FolderCache, Viewport, plan_batch, run_batch};
use crate::card::{FOLDER_ENTRIES_MAX, count};
use crate::config::{Layout, SortKey};
use crate::paths;
use crate::period::{ENRICH_BATCH_BUDGET, RETRY_PAUSE};
use crate::platform::{Entry, Fs};

/// Entries asked of the card in one job.
pub const DETAILS_BATCH: usize = 24;
/// Folders whose details are kept once left.
const RECENT_FOLDERS: usize = 8;
/// Most entries kept across those folders.
const RECENT_ENTRIES: usize = 1000;

/// The details the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub has_times: bool,
    /// Item counts of folders.
    pub has_items: bool,
}

/// An entry whose details are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub name: String,
    pub is_folder: bool,
    /// Its time is shown and not known yet.
    pub needs_time: bool,
}

/// What the card gave for one entry; none when unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    pub name: String,
    pub mtime: Option<u64>,
    /// The card was asked for `mtime`.
    pub is_timed: bool,
    pub items: Option<usize>,
}

/// Details and the size they were read at.
#[derive(Clone, Copy)]
struct Known {
    size: u64,
    mtime: Option<u64>,
    items: Option<usize>,
    /// Read before the folder was last opened or changed.
    is_old: bool,
}

#[derive(Default)]
pub struct Details {
    index: HashMap<String, usize>,
    known: Vec<Known>,
    /// What `known` was read for.
    wanted: Wanted,
    /// Every entry off the screen has its details.
    is_settled: bool,
    /// The earliest the next batch is asked.
    pause: Option<Instant>,
}

impl Layout {
    /// Times are fetched for the date order and column.
    fn needs_times(self) -> bool {
        self.order.key == SortKey::Date || self.has_dates
    }

    /// The details read for the list.
    pub fn wanted(self) -> Wanted {
        Wanted { has_times: self.needs_times(), has_items: self.has_sizes }
    }
}

impl Details {
    fn clear_known(&mut self) {
        self.index.clear();
        self.known.clear();
    }

    /// Forgets the entries `is_forgotten` picks by name.
    pub fn forget(&mut self, is_forgotten: impl Fn(&str) -> bool) {
        self.index.retain(|name, _| !is_forgotten(name));
        if self.index.is_empty() {
            self.known.clear();
        } else if self.known.len() > self.index.len() * 2 + 16 {
            let old = std::mem::take(&mut self.known);
            for slot in self.index.values_mut() {
                let next = self.known.len();
                self.known.push(old[*slot]);
                *slot = next;
            }
        }
        self.is_settled = false;
    }

    /// Forgets cached details for one changed entry name.
    pub fn forget_name(&mut self, name: &str) {
        self.forget(|known| paths::is_same(known, name));
    }

    /// Drops cached entry for a subfolder whose item count changed.
    pub fn forget_folder_items(&mut self, name: &str) {
        self.forget_name(name);
    }

    /// Has rows on screen counted again; their numbers stay meanwhile.
    pub fn look_again(&mut self) {
        self.known.iter_mut().for_each(|known| known.is_old = true);
    }

    /// No job could start at `now`; asks again later.
    pub fn fail(&mut self, now: Instant) {
        self.pause = Some(now + RETRY_PAUSE);
    }

    fn known_of(&self, entry: &Entry) -> Option<&Known> {
        let slot = *self.index.get(&entry.name)?;
        self.known.get(slot).filter(|known| known.size == entry.size)
    }

    /// Whether the card was asked and gave no time.
    pub fn is_unknown(&self, entry: &Entry) -> bool {
        self.wanted.has_times
            && entry.mtime.is_none()
            && self.known_of(entry).is_some_and(|known| known.mtime.is_none())
    }

    /// Whether the card was asked and gave no item count.
    pub fn is_items_unknown(&self, entry: &Entry) -> bool {
        self.wanted.has_items && entry.is_folder && self.known_of(entry).is_some_and(|known| known.items.is_none())
    }

    /// Entries in the folder `entry`, once counted.
    pub fn items(&self, entry: &Entry) -> Option<usize> {
        self.known_of(entry).and_then(|known| known.items)
    }

    /// Like `items`, but only since the folder was last opened.
    pub fn new_items(&self, entry: &Entry) -> Option<usize> {
        self.known_of(entry).filter(|known| !known.is_old).and_then(|known| known.items)
    }

    fn needs(&self, entry: &Entry) -> bool {
        let lacks = (self.wanted.has_times && entry.mtime.is_none()) || (self.wanted.has_items && entry.is_folder);
        lacks && self.known_of(entry).is_none()
    }

    fn needs_time(&self, entry: &Entry) -> bool {
        self.wanted.has_times && entry.mtime.is_none() && self.known_of(entry).is_none()
    }

    fn ask(&self, entry: &Entry) -> Ask {
        Ask { name: entry.name.clone(), is_folder: entry.is_folder, needs_time: self.needs_time(entry) }
    }

    /// Whether a row on screen waits for the card.
    fn is_due(&self, entry: &Entry, wanted: Wanted) -> bool {
        let known = (wanted == self.wanted).then(|| self.known_of(entry)).flatten();
        let needs_time = wanted.has_times && entry.mtime.is_none() && known.is_none();
        needs_time || (wanted.has_items && entry.is_folder && known.is_none_or(|known| known.is_old))
    }

    /// Whether a row out of sight has nothing to show.
    fn needs_with_dirs(&self, folder: &str, entry: &Entry, wanted: Wanted, dirs: &DirStatsCache) -> bool {
        let known = (wanted == self.wanted).then(|| self.known_of(entry)).flatten();
        let needs_time = wanted.has_times && entry.mtime.is_none() && known.is_none();
        let needs_items = wanted.has_items
            && entry.is_folder
            && known.is_none()
            && dirs.direct_items(&paths::join(folder, &entry.name)).is_none();
        needs_time || needs_items
    }

    /// Whether any entry still needs background details for `wanted`.
    pub fn has_pending(
        &self,
        folder: &str,
        entries: &[Entry],
        wanted: Wanted,
        viewport: Viewport,
        dirs: &DirStatsCache,
    ) -> bool {
        if !wanted.has_times && !wanted.has_items {
            return false;
        }
        if viewport.shown(entries.len()).any(|at| self.is_due(&entries[at], wanted)) {
            return true;
        }
        if self.is_settled && wanted == self.wanted {
            return false;
        }
        entries.iter().any(|entry| self.needs_with_dirs(folder, entry, wanted, dirs))
    }

    /// Up to a visible-first micro-batch of entries lacking details.
    pub fn missing_visible(
        &mut self,
        folder: &str,
        entries: &[Entry],
        wanted: Wanted,
        viewport: Viewport,
        dirs: &DirStatsCache,
        now: Instant,
    ) -> Option<Vec<Ask>> {
        if wanted != self.wanted {
            self.clear_known();
            self.wanted = wanted;
            self.is_settled = false;
        }
        let shown = viewport.shown(entries.len());
        let is_idle = self.is_settled && !shown.clone().any(|at| self.is_due(&entries[at], wanted));
        if is_idle || self.pause.is_some_and(|until| now < until) {
            return None;
        }
        let picked = plan_batch(entries.len(), viewport, ENRICH_BATCH_MAX, |at| {
            if shown.contains(&at) {
                self.is_due(&entries[at], wanted)
            } else {
                !self.is_settled && self.needs_with_dirs(folder, &entries[at], wanted, dirs)
            }
        });
        let asks: Vec<Ask> = picked.into_iter().map(|at| self.ask(&entries[at])).collect();
        self.is_settled |= asks.is_empty();
        (!asks.is_empty()).then_some(asks)
    }

    /// Up to a batch of entries without their details.
    pub fn missing(&mut self, entries: &[Entry], wanted: Wanted, now: Instant) -> Option<Vec<Ask>> {
        if wanted != self.wanted {
            self.clear_known();
            self.wanted = wanted;
            self.is_settled = false;
        }
        if self.is_settled || self.pause.is_some_and(|until| now < until) {
            return None;
        }
        let due = entries.iter().filter(|entry| self.needs(entry));
        let asks: Vec<Ask> = due.take(DETAILS_BATCH).map(|entry| self.ask(entry)).collect();
        self.is_settled = asks.is_empty();
        (!asks.is_empty()).then_some(asks)
    }

    /// Keeps a batch read for `wanted`, for entries still listed.
    pub fn merge(&mut self, found: Vec<Detail>, wanted: Wanted, entries: &[Entry]) {
        if wanted != self.wanted {
            return;
        }
        for detail in found {
            if let Some(entry) = entries.iter().find(|entry| entry.name == detail.name) {
                // A time that was not asked for stays as known.
                let earlier = self.known_of(entry);
                let mtime = detail.mtime.or_else(|| earlier.and_then(|known| known.mtime)).or(entry.mtime);
                if self.wanted.has_times && mtime.is_none() && !detail.is_timed && earlier.is_none() {
                    // Listed anew meanwhile, it is asked again.
                    continue;
                }
                let known = Known { size: entry.size, mtime, items: detail.items, is_old: false };
                if let Some(&slot) = self.index.get(&detail.name) {
                    self.known[slot] = known;
                } else {
                    self.index.insert(detail.name, self.known.len());
                    self.known.push(known);
                }
            }
        }
    }

    /// Takes `entries` as listed anew, with the times known.
    pub fn apply(&mut self, entries: &mut [Entry]) {
        self.is_settled = false;
        self.fill(entries);
    }

    /// Fills in the times known for `entries`.
    pub fn fill(&self, entries: &mut [Entry]) {
        if !self.wanted.has_times {
            return;
        }
        for entry in entries.iter_mut().filter(|entry| entry.mtime.is_none()) {
            entry.mtime = self.known_of(entry).and_then(|known| known.mtime);
        }
    }

    fn length(&self) -> usize {
        self.index.len()
    }
}

/// Reads `asks`: one card call each, a count per folder.
pub fn read(fs: &dyn Fs, folder: &str, asks: Vec<Ask>, wanted: Wanted) -> Vec<Detail> {
    let detail = |ask: Ask| {
        let path = paths::join(folder, &ask.name);
        let mtime = wanted.has_times.then(|| fs.mtime(&path)).flatten();
        let items = (wanted.has_items && ask.is_folder).then(|| count(fs, &path, FOLDER_ENTRIES_MAX).ok()).flatten();
        Detail { name: ask.name, mtime, is_timed: wanted.has_times, items }
    };
    asks.into_iter().map(detail).collect()
}

/// Counts one subfolder on the card, correcting what `dirs` keeps.
fn count_shallow(
    fs: &dyn Fs,
    path: &str,
    dirs: &DirStatsCache,
    is_song: fn(&str) -> bool,
    cancel: &AtomicBool,
) -> Option<usize> {
    let epoch = dirs.epoch();
    let mut direct_items = 0usize;
    let mut direct_songs = 0usize;
    let mut has_subfolders = false;
    let mut is_capped = false;
    let listed = fs.list(path, &mut |entry| {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if direct_items >= FOLDER_ENTRIES_MAX {
            is_capped = true;
            return false;
        }
        direct_items += 1;
        if !entry.is_concealed() {
            if entry.is_folder {
                has_subfolders = true;
            } else if is_song(&entry.name) {
                direct_songs += 1;
            }
        }
        true
    });
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if listed.is_err() {
        dirs.forget_unread(path, epoch);
        return None;
    }
    if !is_capped {
        dirs.reconcile_direct(path, direct_songs, direct_items, has_subfolders, epoch);
    }
    Some(direct_items)
}

/// Context for reading a cancellable detail micro-batch.
pub struct DetailRead<'a> {
    pub folder: &'a str,
    pub wanted: Wanted,
    pub dirs: &'a DirStatsCache,
    pub is_song: fn(&str) -> bool,
    pub cancel: &'a AtomicBool,
    pub give_way: &'a dyn Fn() -> bool,
}

/// Reads a visible-first detail micro-batch within cancel and time budget.
pub fn read_cancellable(fs: &dyn Fs, asks: Vec<Ask>, read: &DetailRead<'_>) -> Vec<Detail> {
    run_batch(asks, ENRICH_BATCH_BUDGET, read.cancel, |ask| {
        if (read.give_way)() {
            return None;
        }
        let path = paths::join(read.folder, &ask.name);
        let mtime = ask.needs_time.then(|| fs.mtime(&path)).flatten();
        if read.cancel.load(Ordering::Relaxed) {
            return None;
        }
        let items = if read.wanted.has_items && ask.is_folder {
            let count = count_shallow(fs, &path, read.dirs, read.is_song, read.cancel);
            if read.cancel.load(Ordering::Relaxed) {
                return None;
            }
            count
        } else {
            None
        };
        Some(Detail { name: ask.name, mtime, is_timed: ask.needs_time, items })
    })
}

/// Details of folders left lately, the newest last.
pub struct Recent(FolderCache<Details>);

impl Default for Recent {
    fn default() -> Recent {
        Recent(FolderCache::new(RECENT_FOLDERS, RECENT_ENTRIES))
    }
}

impl Recent {
    /// Keeps `folder`'s details; the oldest go past the bounds.
    pub fn keep(&mut self, folder: String, details: Details) {
        self.0.retain(|kept, _| !paths::is_same(kept, &folder));
        let len = details.length();
        if len == 0 || len > RECENT_ENTRIES {
            return;
        }
        self.0.keep(folder, Details { pause: None, ..details }, len);
    }

    pub fn has(&self, folder: &str) -> bool {
        self.0.has(folder)
    }

    /// Hands back the details of `folder`, no longer kept.
    pub fn take(&mut self, folder: &str) -> Option<Details> {
        self.0.take(folder)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Forgets the folders that hold `path`.
    pub fn forget(&mut self, path: &str) {
        self.0.retain(|folder, _| !paths::is_inside(folder, path));
    }

    /// Surgically drops `path` from its parent's cached details.
    pub fn forget_file(&mut self, path: &str) {
        let parent = paths::parent(path);
        if let Some(details) = self.0.find_mut(parent) {
            details.forget_name(paths::name(path));
        }
        let grandparent = paths::parent(parent);
        if !paths::is_same(grandparent, parent)
            && let Some(details) = self.0.find_mut(grandparent)
        {
            details.forget_folder_items(paths::name(parent));
        }
        self.0.retain(|folder, _| !paths::is_same(folder, path) && !paths::is_inside(path, folder));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    fn total_entries(&self) -> usize {
        self.0.total_weight()
    }
}

#[cfg(test)]
mod tests;
