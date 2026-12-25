//! The title list: published at once, each row read after.

mod facts;
mod home;
mod source;

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

pub use self::source::{Details, Found, Listed, Task, TitleSource};
use super::forwarder;
use super::kept::{Build, Kept, Reading};
use crate::games::Facts;
use crate::lock::LockExt;
use crate::platform::{Fs, Media, Stage, Starts, Title};
use crate::roms;
use crate::title_id::Kind;

/// Whether a reader runs, or waits for a change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Reader {
    #[default]
    Idle,
    Reading,
    /// Cancelled; it waits for the next change.
    Paused,
}

#[derive(Default)]
struct Held {
    titles: Vec<Title>,
    /// Each title's turn, in the same order.
    turns: Vec<u32>,
    /// SD and NAND are listed; a card's row may precede.
    is_listed: bool,
    /// Moves on every full forget; rejects stale scans.
    epoch: u64,
    last_turn: u32,
    reader: Reader,
    /// Listed anew and not yet read through.
    is_unread: bool,
}

fn is_card(title: &Title) -> bool {
    title.media == Some(Media::GameCard)
}

/// Whether the reader has work on `title`.
pub(super) fn is_waiting(title: &Title) -> bool {
    title.is_reading() && title.media.is_some_and(|media| media != Media::GameCard)
}

/// Kept for the next run: read whole, named or nameless.
fn is_kept(title: &Title) -> bool {
    let is_nameless = matches!(Kind::of(title.id), Kind::Update | Kind::Dlc);
    !is_card(title) && !title.is_reading() && (title.named.is_some() || is_nameless)
}

/// `build` as the title manager lists it, nothing read.
fn bare(build: &Build) -> Title {
    Title {
        id: build.id,
        media: Some(build.media),
        version: build.version,
        size: build.size,
        stage: Stage::Listed,
        ..Title::default()
    }
}

impl Held {
    fn next_turn(&mut self) -> u32 {
        self.last_turn = self.last_turn.wrapping_add(1);
        self.last_turn
    }

    fn push(&mut self, title: Title) {
        let turn = self.next_turn();
        self.titles.push(title);
        self.turns.push(turn);
    }

    fn set(&mut self, at: usize, title: Title) {
        self.turns[at] = self.next_turn();
        self.titles[at] = title;
    }

    fn remove(&mut self, at: usize) {
        self.titles.remove(at);
        self.turns.remove(at);
    }

    /// Keeps the card's row alone, or all rows but it.
    fn keep_card(&mut self, is_kept: bool) {
        let rows = std::mem::take(&mut self.titles).into_iter().zip(std::mem::take(&mut self.turns));
        (self.titles, self.turns) = rows.filter(|(title, _)| is_card(title) == is_kept).unzip();
    }

    fn position(&self, id: u64, media: Media) -> Option<usize> {
        self.titles.iter().position(|title| title.id == id && title.media == Some(media))
    }

    fn waiting(&self) -> usize {
        self.titles.iter().filter(|title| is_waiting(title)).count()
    }

    fn stop_reading(&mut self) {
        if self.reader == Reader::Reading {
            self.reader = Reader::Idle;
        }
    }

    /// A change ends a cancelled reader's wait.
    fn unpause(&mut self) {
        if self.reader == Reader::Paused {
            self.reader = Reader::Idle;
        }
    }

    fn has_forwarders(&self) -> bool {
        self.titles.iter().any(|title| title.starts.is_some())
    }

    fn publish(&mut self, rows: Vec<Title>) -> bool {
        self.keep_card(true);
        let cards = std::mem::take(&mut self.titles);
        self.turns.clear();
        rows.into_iter().chain(cards).for_each(|title| self.push(title));
        (self.is_listed, self.is_unread) = (true, true);
        self.has_forwarders()
    }
}

/// The titles, their kept readings and the reader's claim.
#[derive(Default)]
pub struct Listing {
    held: Mutex<Held>,
    /// Serialises list and touch I/O outside `held`.
    scan: Mutex<()>,
    kept: Kept,
    /// The console's language, as the kept file marks it.
    language: u8,
    /// Forwarders' games are to be looked for again.
    wants_check: AtomicBool,
    /// The games table's rows; locked only to swap or share.
    facts: Mutex<Arc<Facts>>,
    /// The table or the titles changed since `facts`.
    wants_facts: AtomicBool,
    /// A new table came, whatever its stamp says.
    is_table_new: AtomicBool,
    /// Moves whenever a row changes.
    stamp: AtomicU32,
    /// Moves as titles come and go, or are relisted.
    turn: AtomicU32,
    /// Set while listing fails, so the log tells it once.
    is_list_failing: AtomicBool,
    /// Set while the kept readings will not save.
    is_keep_failing: AtomicBool,
}

impl Listing {
    pub fn new(language: u8) -> Listing {
        Listing { language, ..Listing::default() }
    }

    fn wants_check(&self, held: &Held) -> bool {
        self.wants_check.load(Ordering::Acquire) && held.has_forwarders()
    }

    /// Whether rows, forwarders or facts wait.
    fn has_work(&self, held: &Held) -> bool {
        held.waiting() > 0 || self.wants_check(held) || self.wants_facts.load(Ordering::Acquire)
    }

    fn wants_reader(&self, held: &Held) -> bool {
        held.reader == Reader::Idle && (!held.is_listed || self.has_work(held))
    }

    pub fn stamp(&self) -> u32 {
        self.stamp.load(Ordering::Relaxed)
    }

    pub fn turn(&self) -> u32 {
        self.turn.load(Ordering::Relaxed)
    }

    fn changed(&self, is_new_turn: bool) {
        self.stamp.fetch_add(1, Ordering::Relaxed);
        if is_new_turn {
            self.turn.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Lists SD and NAND once, then lends the titles.
    pub fn listed<T>(
        &self,
        source: &dyn TitleSource,
        fs: Option<&dyn Fs>,
        read: impl FnOnce(&[Title]) -> T,
    ) -> io::Result<(T, Option<Listed>)> {
        {
            let held = self.held.locked();
            if held.is_listed {
                return Ok((read(&held.titles), None));
            }
        }
        let scan = self.scan.locked();
        loop {
            let epoch = {
                let held = self.held.locked();
                if held.is_listed {
                    return Ok((read(&held.titles), None));
                }
                held.epoch
            };
            let (rows, count) = self.read_rows(source, fs)?;
            let mut held = self.held.locked();
            if !held.is_listed && held.epoch != epoch {
                continue;
            }
            let listed = (!held.is_listed).then(|| {
                if held.publish(rows) {
                    self.wants_check.store(true, Ordering::Release);
                }
                self.wants_facts.store(true, Ordering::Release);
                count
            });
            let lent = read(&held.titles);
            drop((held, scan));
            if listed.is_some() {
                self.changed(true);
            }
            return Ok((lent, listed));
        }
    }

    /// Lists SD and NAND once, named from kept readings.
    pub fn list(&self, source: &dyn TitleSource, fs: Option<&dyn Fs>) -> io::Result<Option<Listed>> {
        self.listed(source, fs, |_| ()).map(|((), listed)| listed)
    }

    fn read_rows(&self, source: &dyn TitleSource, fs: Option<&dyn Fs>) -> io::Result<(Vec<Title>, Listed)> {
        if let Some(fs) = fs {
            self.kept.restore(fs, self.language);
        }
        let builds = source.builds()?;
        let rows: Vec<Title> = builds
            .iter()
            .map(|build| self.kept.of(build).map_or_else(|| bare(build), |reading| reading.title(build)))
            .collect();
        let kept = rows.iter().filter(|title| !title.is_reading()).count();
        Ok((rows, Listed { titles: builds.len(), kept }))
    }

    /// Lends the titles once listed, waiting for the lock.
    pub fn with<T>(&self, read: impl FnOnce(&[Title]) -> T) -> Option<T> {
        let held = self.held.locked();
        held.is_listed.then(|| read(&held.titles))
    }

    /// Lends the titles when listed and free right now.
    pub fn with_now<T>(&self, read: impl FnOnce(&[Title]) -> T) -> Option<T> {
        let held = self.held.try_locked()?;
        held.is_listed.then(|| read(&held.titles))
    }

    /// Lends the titles; none while busy or unlisted.
    pub fn with_listed<T>(&self, read: impl FnOnce(&[Title]) -> T) -> T {
        let held = self.held.try_locked();
        read(held.as_ref().filter(|held| held.is_listed).map_or(&[][..], |held| &held.titles))
    }

    /// Whether the titles are listed, or the lock is busy.
    pub fn is_listed_now(&self) -> bool {
        self.held.try_locked().is_none_or(|held| held.is_listed)
    }

    /// Whether a reader should start: unlisted or rows wait.
    pub fn wants_reader_now(&self) -> bool {
        self.held.try_locked().is_some_and(|held| self.wants_reader(&held))
    }

    /// Titles still to be read; none while paused.
    pub fn reading(&self) -> usize {
        let held = self.held.locked();
        if held.reader == Reader::Paused { 0 } else { held.waiting() }
    }

    /// Takes the reader's place when work waits.
    pub fn claim(&self) -> bool {
        let mut held = self.held.locked();
        let is_claimed = self.wants_reader(&held);
        if is_claimed {
            held.reader = Reader::Reading;
        }
        is_claimed
    }

    /// Gives the place back: no start, or no list.
    pub fn release(&self) {
        self.held.locked().stop_reading();
    }

    /// Gives the place back until the next change.
    pub fn pause(&self) {
        self.held.locked().reader = Reader::Paused;
    }

    /// Gives the place back unless work came meanwhile.
    pub fn finish(&self) -> bool {
        let mut held = self.held.locked();
        let is_done = !self.has_work(&held);
        if is_done {
            held.stop_reading();
            held.is_unread = false;
        }
        is_done
    }

    /// Whether a run reads a new list, not one title.
    pub fn is_new_list(&self) -> bool {
        let held = self.held.locked();
        !held.is_listed || held.is_unread
    }

    /// Whether title `id` on `media` waits to be read.
    pub fn is_reading(&self, id: u64, media: Media) -> bool {
        let held = self.held.locked();
        held.reader != Reader::Paused && held.position(id, media).is_some_and(|at| is_waiting(&held.titles[at]))
    }

    /// Lists one title again, as installed or removed.
    pub fn touch(&self, source: &dyn TitleSource, id: u64, media: Media) {
        let scan = self.scan.locked();
        let epoch = {
            let mut held = self.held.locked();
            self.kept.forget(id);
            held.unpause();
            if !held.is_listed {
                return;
            }
            held.epoch
        };
        let found = source.build(id, media);
        let mut held = self.held.locked();
        self.kept.forget(id);
        held.unpause();
        if !held.is_listed || held.epoch != epoch {
            return;
        }
        match (held.position(id, media), found) {
            (Some(at), Some(build)) => held.set(at, bare(&build)),
            (Some(at), None) => held.remove(at),
            (None, Some(build)) => held.push(bare(&build)),
            (None, None) => return,
        }
        self.wants_facts.store(true, Ordering::Release);
        drop((held, scan));
        self.changed(true);
    }

    /// Sets the game card's row, read whole, or clears it.
    pub fn set_card(&self, card: Option<Title>) {
        let mut held = self.held.locked();
        held.keep_card(false);
        if let Some(card) = card {
            held.push(Title { media: Some(Media::GameCard), stage: Stage::Detailed, ..card });
            self.wants_facts.store(true, Ordering::Release);
        }
        drop(held);
        self.changed(true);
    }

    /// Drops the list and its kept readings; all is reread.
    pub fn forget(&self) {
        let mut held = self.held.locked();
        self.kept.clear();
        held.keep_card(true);
        held.is_listed = false;
        held.epoch = held.epoch.wrapping_add(1);
        held.unpause();
        drop(held);
        self.changed(true);
    }

    /// The next reading: names first, then the rest.
    pub fn next(&self) -> Option<Task> {
        let held = self.held.locked();
        let rows = || held.titles.iter().zip(&held.turns).filter(|(title, _)| is_waiting(title));
        let first = |stage: Stage| rows().find(|(title, _)| title.stage == stage);
        let (title, turn) = first(Stage::Listed).or_else(|| first(Stage::Named))?;
        let stage = if title.stage == Stage::Listed { Stage::Named } else { Stage::Detailed };
        Some(Task { build: Build::of(title)?, stage, turn: *turn })
    }

    /// Takes a reading into its row; false once it changed.
    pub fn take(&self, task: &Task, found: Found) -> bool {
        let mut held = self.held.locked();
        let Some(at) = held.turns.iter().position(|turn| *turn == task.turn) else { return false };
        let title = &mut held.titles[at];
        let before = if task.stage == Stage::Named { Stage::Listed } else { Stage::Named };
        if title.stage != before {
            return false;
        }
        match found {
            Found::Named(named) => {
                title.name = named.as_ref().map_or_default(|named| named.name.clone());
                title.named = named.map(Arc::new);
            }
            Found::Details { details, installed, starts } => {
                (title.product, title.items, title.installed) = (details.product, details.items, installed);
                title.starts = starts.map(forwarder::starts);
            }
        }
        title.stage = task.stage;
        drop(held);
        self.changed(false);
        true
    }

    /// Looks for forwarders' games again, when there are any.
    pub fn recheck(&self) {
        self.wants_check.store(true, Ordering::Release);
    }

    /// Looks for each forwarder's game on `fs`, outside the lock.
    pub fn check_games(&self, fs: Option<&dyn Fs>) {
        self.wants_check.store(false, Ordering::Release);
        let held = self.held.locked();
        let rows = held.titles.iter().zip(&held.turns);
        let games: Vec<(u32, String)> =
            rows.filter_map(|(title, turn)| Some((*turn, title.starts.as_ref()?.path.clone()))).collect();
        drop(held);
        let Some(fs) = fs.filter(|_| !games.is_empty()) else { return };
        let look = |(turn, path): (u32, String)| {
            let is_there = fs.stat(&path).is_ok_and(|entry| !entry.is_folder);
            (turn, is_there, if is_there { roms::game_code(fs, &path) } else { String::new() })
        };
        let found: Vec<(u32, bool, String)> = games.into_iter().map(look).collect();
        let mut held = self.held.locked();
        let mut is_changed = false;
        for (turn, is_there, code) in found {
            let Some(at) = held.turns.iter().position(|kept| *kept == turn) else { continue };
            let title = &mut held.titles[at];
            let is_new = |starts: &&mut Arc<Starts>| starts.is_there != Some(is_there) || starts.code != code;
            if let Some(starts) = title.starts.as_mut().filter(is_new) {
                *starts = Arc::new(Starts { is_there: Some(is_there), code, ..Starts::clone(starts) });
                is_changed = true;
            }
        }
        drop(held);
        if is_changed {
            self.changed(false);
        }
    }

    /// Rows the reader still has to read.
    pub fn waiting(&self) -> usize {
        self.held.locked().waiting()
    }

    /// Keeps what is read whole for the next run.
    pub fn keep(&self, fs: &dyn Fs) -> io::Result<()> {
        self.kept.restore(fs, self.language);
        let held = self.held.locked();
        // Readings forgotten from here on stay out.
        self.kept.begin_keep();
        let rows = held.titles.iter().filter(|title| is_kept(title));
        let rows = rows.filter_map(|title| Some((Build::of(title)?, Arc::new(Reading::of(title)?)))).collect();
        drop(held);
        self.kept.keep(fs, self.language, rows)
    }

    /// Whether a list failure is new since the last success.
    pub fn is_new_list_failure(&self, failed: bool) -> bool {
        failed && !self.is_list_failing.swap(failed, Ordering::Relaxed)
    }

    /// Whether a save failure is new since the last success.
    pub fn is_new_keep_failure(&self, failed: bool) -> bool {
        failed && !self.is_keep_failing.swap(failed, Ordering::Relaxed)
    }
}

#[cfg(test)]
pub(super) mod console;
#[cfg(test)]
mod tests;
