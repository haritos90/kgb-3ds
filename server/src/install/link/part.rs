//! A link's part on the card, record and checkpoints.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use super::record::{MOST_RECORD_BYTES, Record};
use crate::card::{self, dirs::DOWNLOADS};
use crate::failure::Failure;
use crate::paths;
use crate::platform::{FileWrite, Fs};
use crate::pump::BUFFER_SIZE;
use crate::state::Counter;

/// Bytes written between two checkpoints.
pub const CHECKPOINT_BYTES: u64 = 4 * 1024 * 1024;
/// A resume keeps whole pump blocks only.
pub const SAFE_BLOCK_BYTES: u64 = BUFFER_SIZE as u64;
/// The id's bytes, written as hex.
const ID_BYTES: usize = 16;
const DATA_ENDING: &str = ".data";
const RECORD_ENDING: &str = ".info";

/// A download's name on the card, from its link.
pub fn id_of(link: &str) -> String {
    crate::bytes::hex(&Sha256::digest(link.as_bytes())[..ID_BYTES])
}

/// Whether `name` is an id as `id_of` makes them.
fn is_id(name: &str) -> bool {
    name.len() == ID_BYTES * 2 && name.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'F'))
}

pub fn data_path(id: &str) -> String {
    paths::join(DOWNLOADS, &format!("{id}{DATA_ENDING}"))
}

pub fn record_path(id: &str) -> String {
    paths::join(DOWNLOADS, &format!("{id}{RECORD_ENDING}"))
}

/// The last record, or the copy a cut swap left.
#[optimize(size)]
pub fn read_record(fs: &dyn Fs, id: &str) -> Option<Record> {
    let path = record_path(id);
    let read = |path: &str| card::read_capped(fs, path, MOST_RECORD_BYTES as u64).ok();
    let bytes = match card::metadata(fs, &path) {
        Ok(Some(_)) => read(&path),
        Ok(None) => read(&card::aside_path(&path)),
        Err(_) => None,
    };
    Record::decode(&bytes?)
}

/// Writes `record` whole beside its part.
pub fn write_record(fs: &dyn Fs, id: &str, record: &Record) -> io::Result<()> {
    let bytes = record.encode().ok_or_else(|| Failure::InvalidData.io(io::ErrorKind::InvalidData))?;
    card::write_whole(fs, &record_path(id), &bytes)
}

/// Removes a part, its record and half-written leftovers.
pub fn remove(fs: &dyn Fs, id: &str) {
    let record = record_path(id);
    let [part, old_part] = card::part_paths(&record);
    [data_path(id), part, old_part, card::aside_path(&record), record]
        .iter()
        .filter(|path| card::metadata(fs, path).ok().flatten().is_some())
        .for_each(|path| card::discard(fs, path));
}

/// Bytes a writer holds, and whether a write failed.
#[derive(Debug)]
pub struct Tally {
    held: Counter,
    broke: AtomicBool,
}

impl Tally {
    pub fn starting_at(held: u64) -> Arc<Tally> {
        Arc::new(Tally { held: Counter::new(held), broke: AtomicBool::new(false) })
    }

    /// Bytes whose write returned.
    pub fn held(&self) -> u64 {
        self.held.get()
    }

    pub fn has_broken(&self) -> bool {
        self.broke.load(Ordering::Acquire)
    }

    /// Counts `result` of writing `n` bytes.
    pub fn count<T>(&self, n: usize, result: io::Result<T>) -> io::Result<T> {
        if result.is_ok() {
            self.held.add(n as u64);
        } else {
            self.broke.store(true, Ordering::Release);
        }
        result
    }
}

/// A part's writer: counts, flushes and records as it goes.
pub struct Checkpointed {
    pub file: Box<dyn FileWrite>,
    pub fs: Arc<dyn Fs>,
    pub id: String,
    /// None for a part that cannot be resumed.
    pub record: Option<Record>,
    pub tally: Arc<Tally>,
    /// Bytes since the last checkpoint.
    pub since: u64,
}

impl Checkpointed {
    /// Flushes the part, then records every byte so far.
    fn checkpoint(&mut self) -> io::Result<()> {
        self.file.sync()?;
        if let Some(record) = &mut self.record
            && record.flushed != self.tally.held()
        {
            record.flushed = self.tally.held();
            write_record(self.fs.as_ref(), &self.id, record)?;
        }
        self.since = 0;
        Ok(())
    }
}

impl FileWrite for Checkpointed {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.tally.count(buffer.len(), self.file.write(buffer))?;
        self.since += buffer.len() as u64;
        if self.since >= CHECKPOINT_BYTES {
            let checked = self.checkpoint();
            self.tally.count(0, checked)?;
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        let checked = self.checkpoint();
        self.tally.count(0, checked)
    }

    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.sync()?;
        self.file.finish()
    }
}

/// A kept part a link may go on from.
pub struct Kept {
    pub record: Record,
    /// What the part holds: whole blocks of the flushed bytes.
    pub safe: u64,
    /// Bytes the part file holds on the card.
    pub size: u64,
}

/// `id`'s kept part and usable bytes; none starts afresh.
pub fn inspect(fs: &dyn Fs, id: &str, link: &str) -> Option<Kept> {
    let Some(record) = read_record(fs, id) else {
        remove(fs, id);
        return None;
    };
    // Another link or older record starts again on 200.
    if record.link != link || record.hop.is_none() {
        return None;
    }
    let size = match card::metadata(fs, &data_path(id)) {
        Ok(Some(entry)) if !entry.is_folder => entry.size,
        Ok(_) => {
            remove(fs, id);
            return None;
        }
        Err(_) => return None,
    };
    let safe = usable(&record);
    // A record naming bytes the part lacks proves nothing.
    if record.flushed > size || safe == 0 {
        remove(fs, id);
        return None;
    }
    Some(Kept { record, safe, size })
}

/// Cuts `kept` back to safe bytes, writing only differences.
pub fn cut(fs: &dyn Fs, id: &str, kept: Kept) -> io::Result<Kept> {
    let Kept { record, safe, size } = kept;
    // The record shrinks first, never naming more than the part.
    let record = if record.flushed == safe {
        record
    } else {
        let cut = Record { flushed: safe, ..record };
        write_record(fs, id, &cut)?;
        cut
    };
    if size != safe {
        fs.shrink(&data_path(id), safe)?;
    }
    Ok(Kept { record, safe, size: safe })
}

/// `id`'s part cut back to safe bytes; none starts afresh.
#[cfg(test)]
pub fn take_up(fs: &dyn Fs, id: &str, link: &str) -> io::Result<Option<Kept>> {
    let Some(kept) = inspect(fs, id, link) else { return Ok(None) };
    cut(fs, id, kept).map(Some)
}

/// What a kept part holds that a job may use.
pub fn usable(record: &Record) -> u64 {
    if record.flushed == record.length {
        return record.length;
    }
    match record.validator {
        Some(_) => record.flushed - record.flushed % SAFE_BLOCK_BYTES,
        // Without proof, only a whole part is worth keeping.
        None => 0,
    }
}

/// Up to `most` kept parts and sizes; others stay.
pub fn read_all(fs: &dyn Fs, most: usize) -> Vec<(String, Record, u64)> {
    let mut names = Vec::new();
    // Only a whole listing tells a record without its part.
    let listed = fs.list(DOWNLOADS, &mut |entry| {
        if !entry.is_folder {
            names.push(entry.name);
        }
        true
    });
    if listed.is_err() {
        return Vec::new();
    }
    let ids = |ending: &str| -> Vec<String> {
        names.iter().filter_map(|name| name.strip_suffix(ending)).filter(|id| is_id(id)).map(str::to_string).collect()
    };
    let (parts, records) = (ids(DATA_ENDING), ids(RECORD_ENDING));
    records.iter().filter(|id| !parts.contains(id)).for_each(|id| remove(fs, id));
    let sound = |id: &String| {
        let size = card::metadata(fs, &data_path(id)).ok().flatten().map(|entry| entry.size)?;
        let record = read_record(fs, id).filter(|record| size >= record.flushed && usable(record) > 0);
        if record.is_none() {
            remove(fs, id);
        }
        record.map(|record| (id.clone(), record, size))
    };
    let mut kept: Vec<_> = parts.iter().filter_map(sound).collect();
    kept.truncate(most);
    kept
}

#[cfg(test)]
mod tests;
