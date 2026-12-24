//! The card room that running jobs count on.

use std::io;
use std::sync::{Arc, MutexGuard};

use super::{State, Transfer};
use crate::lock::LockExt;
use crate::platform::{Fs, INSTALL_BLOCK};

/// Kept free ahead of the bytes, for the index.
const AHEAD: u64 = 256 << 10;

/// One job's bytes that are not on the card yet.
struct Row {
    id: u32,
    /// Still to come, without room of their own.
    coming: u64,
    /// Being written now; the card may not count them yet.
    flying: u64,
    /// Whether the card has free what is still to come.
    is_sure: bool,
    package: Option<Package>,
}

/// A package, whose files may already hold unwritten bytes.
struct Package {
    transfer: Arc<Transfer>,
    /// What `transfer` has written once all is on the card.
    end: u64,
}

impl Row {
    /// One still asking has written nothing.
    fn is_package(&self) -> bool {
        self.is_sure && self.package.is_some()
    }
}

/// Bytes a job lacks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Short {
    /// To go on now.
    pub now: u64,
    /// To come to its end.
    pub whole: u64,
}

/// What running jobs count on; none counts it twice.
#[derive(Default)]
pub(crate) struct Rooms {
    rows: Vec<Row>,
    last: u32,
    /// Free bytes when last read, less those since come.
    left: u64,
    /// The id the next undo entry takes, once known.
    pub next_entry: Option<u32>,
}

impl Rooms {
    /// Counts a job that asks for `coming` bytes; its number.
    #[optimize(size)]
    pub fn join(&mut self, coming: u64, package: Option<&Arc<Transfer>>) -> u32 {
        self.last = self.last.wrapping_add(1);
        // The last block may wait to be whole.
        let end = |transfer: &Arc<Transfer>| transfer.done() + coming + INSTALL_BLOCK as u64;
        let package = package.map(|transfer| Package { transfer: transfer.clone(), end: end(transfer) });
        self.rows.push(Row { id: self.last, coming, flying: 0, is_sure: false, package });
        self.last
    }

    #[optimize(size)]
    pub fn leave(&mut self, id: u32) {
        // What a package wrote since the last reading is unknown.
        let unread = self.row(id).filter(|row| row.is_package()).map_or(0, |row| row.coming);
        self.left = self.left.saturating_sub(unread);
        self.rows.retain(|row| row.id != id);
    }

    fn row(&mut self, id: u32) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.id == id)
    }

    /// What the jobs but `id` were promised.
    #[inline(never)]
    #[optimize(size)]
    fn promised(&self, id: u32) -> u64 {
        self.rows.iter().filter(|row| row.id != id && row.is_sure).map(|row| row.coming).sum()
    }

    /// What all jobs wait for.
    #[inline(never)]
    #[optimize(size)]
    fn coming(&self) -> u64 {
        self.rows.iter().map(|row| row.coming).sum()
    }

    /// Whether another job is a package that got its room.
    pub fn is_beside_package(&self, id: u32) -> bool {
        self.rows.iter().any(|row| row.id != id && row.is_package())
    }

    /// Takes over the card's own count of free bytes.
    #[inline(never)]
    #[optimize(size)]
    fn read(&mut self, fs: &dyn Fs) -> io::Result<()> {
        // First: bytes written meanwhile then count twice, never as free.
        for row in &mut self.rows {
            if let Some(Package { transfer, end }) = &row.package {
                row.coming = row.coming.min(end.saturating_sub(transfer.done()));
            }
        }
        self.left = 0;
        let flying = self.rows.iter().map(|row| row.flying).sum();
        self.left = fs.space()?.free.saturating_sub(flying);
        Ok(())
    }

    /// Free bytes that nobody waits for.
    pub fn spare(&self) -> u64 {
        self.left.saturating_sub(self.coming())
    }

    /// What `size` more bytes lack beside all jobs.
    #[optimize(size)]
    pub fn lacks(&self, size: u64) -> u64 {
        size.saturating_add(self.coming()).saturating_sub(self.left)
    }

    /// Promises job `id` its room, if free beside all jobs.
    #[inline(never)]
    #[optimize(size)]
    pub fn grant(&mut self, id: u32, reserve: u64) -> Result<(), Short> {
        let lacks = self.lacks(reserve);
        if lacks == 0 {
            // It covers the others too.
            self.rows.iter_mut().for_each(|row| row.is_sure = true);
        }
        let is_nothing = reserve == 0 && self.row(id).is_none_or(|row| row.coming == 0);
        if lacks == 0 || is_nothing { Ok(()) } else { Err(Short { now: lacks, whole: lacks }) }
    }

    /// Lets `bytes` of job `id` come, or tells what lacks.
    #[inline(never)]
    #[optimize(size)]
    pub fn take(&mut self, id: u32, bytes: u64, reserve: u64) -> Result<(), Short> {
        let (left, others) = (self.left, self.promised(id));
        let Some(row) = self.row(id) else { return Ok(()) };
        let after = row.coming.saturating_sub(bytes);
        if !row.is_sure || bytes > row.coming {
            // What others were promised is not this job's to use.
            let now = bytes.saturating_add(reserve).saturating_add(others);
            let lacks = |ahead: u64| now.saturating_add(ahead).saturating_sub(left);
            let short = Short { now: lacks(after.min(AHEAD)), whole: lacks(after) };
            if short.now > 0 {
                return Err(short);
            }
            row.is_sure = short.whole == 0;
        }
        row.coming = after;
        row.flying += bytes;
        self.left = left.saturating_sub(bytes);
        Ok(())
    }

    /// Gives job `id`'s new file what is free of `size`.
    #[optimize(size)]
    pub fn place(&mut self, id: u32, size: u64, reserve: u64) -> u64 {
        let (left, others) = (self.left, self.promised(id));
        let Some(row) = self.row(id) else { return 0 };
        let kept = if row.is_sure { 0 } else { reserve.saturating_add(others).saturating_add(AHEAD) };
        let now = size.min(row.coming).min(left.saturating_sub(kept));
        row.coming -= now;
        row.flying += now;
        self.left = left - now;
        now
    }

    /// Counts `bytes` of job `id` as on the card.
    pub fn land(&mut self, id: u32, bytes: u64) {
        if let Some(row) = self.row(id) {
            row.flying = row.flying.saturating_sub(bytes);
        }
    }

    /// Free bytes for a body whose length nobody told.
    #[optimize(size)]
    pub fn most(&self, id: u32, reserve: u64) -> u64 {
        self.left.saturating_sub(reserve.saturating_add(self.promised(id)))
    }

    /// What job `id` lacks after a full card refused `bytes`.
    #[inline(never)]
    #[optimize(size)]
    pub fn refused(&mut self, id: u32, bytes: u64, reserve: u64) -> Short {
        let left = self.left;
        let Some(Row { coming, flying, package, .. }) = self.row(id) else { return Short { now: 0, whole: 0 } };
        let lacks = |needed: u64| needed.saturating_sub(left + *flying);
        // Its title may be gone: any entry may help.
        if package.is_some() {
            return Short { now: lacks(*coming), whole: lacks(bytes) };
        }
        let needed = |ahead: u64| bytes.saturating_add(reserve).saturating_add(ahead);
        Short { now: lacks(needed((*coming).min(AHEAD))), whole: lacks(needed(*coming)) }
    }
}

impl State {
    /// The card room that running jobs count on.
    pub(crate) fn rooms(&self) -> MutexGuard<'_, Rooms> {
        self.rooms.locked()
    }

    /// The same, with the card's free room read anew.
    #[inline(never)]
    #[optimize(size)]
    pub(crate) fn rooms_read(&self, fs: &dyn Fs) -> io::Result<MutexGuard<'_, Rooms>> {
        let _making = self.making_file();
        let mut all = self.rooms();
        all.read(fs)?;
        Ok(all)
    }

    /// Held while a file gets its size; readings wait.
    pub(crate) fn making_file(&self) -> MutexGuard<'_, ()> {
        self.making.locked()
    }
}
