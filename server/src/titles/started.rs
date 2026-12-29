//! Games started through a core title, and their play.

mod closing;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::io;
use std::sync::Mutex;

pub use self::closing::{Closer, Outcome};
use super::play_time::Played;
use crate::card::{self, Wrap};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Fs, PlayEvent};
use crate::state::Note;
use crate::storage::PLAYS_FILE;

/// Jumps kept unclosed; the oldest goes first.
pub const JUMPS_MAX: usize = 8;
/// Games kept; the least recently played goes first.
pub const RECORDS_MAX: usize = 200;
/// Far above a full file.
const FILE_BYTES_MAX: u64 = 256 << 10;
/// The first line: this word, then the format's number.
const MAGIC: &str = "plays";
const FORMAT: u32 = 1;
/// The last line: this word, the row count, a checksum.
const END: &str = "end";
const FIELD: char = '\t';
const JUMP: &str = "jump";
const GAME: &str = "game";

/// One change of the file at a time.
static CHANGING: Mutex<()> = Mutex::new(());

/// A jump to a core title, not yet closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub core: u64,
    /// Minutes since 2000 when it was asked for.
    pub at: u32,
    /// The core's launches in this minute then; none if unread.
    pub launches: Option<u32>,
    pub path: String,
}

/// What the cores played of one game file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub path: String,
    pub launches: u32,
    /// Minutes since 2000 of the latest start.
    pub last: u32,
    pub minutes: u32,
}

impl Record {
    /// As a title's play from the history.
    pub fn played(&self) -> Played {
        Played { minutes: self.minutes, launches: self.launches, last: Some(self.last), ..Played::default() }
    }
}

/// The file's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plays {
    pub jumps: Vec<Jump>,
    pub records: Vec<Record>,
}

/// The record of the file at `path`, in any case.
pub fn find<'a>(records: &'a [Record], path: &str) -> Option<&'a Record> {
    records.iter().find(|record| paths::is_same(&record.path, path))
}

impl Plays {
    /// Adds a start to `path`'s record.
    fn count(&mut self, path: &str, at: u32, minutes: u32) {
        let Some(record) = self.records.iter_mut().find(|record| paths::is_same(&record.path, path)) else {
            self.records.push(Record { path: path.to_string(), launches: 1, last: at, minutes });
            return;
        };
        record.launches = record.launches.saturating_add(1);
        // A clock set back never makes it older.
        record.last = record.last.max(at);
        record.minutes = record.minutes.saturating_add(minutes);
    }

    /// Removes each closed jump still held, counting started ones.
    fn apply(&mut self, closed: &[(Jump, Outcome)]) {
        for (jump, outcome) in closed.iter().filter(|(_, outcome)| *outcome != Outcome::Waiting) {
            // Taken back meanwhile, it counts nothing.
            let Some(held) = self.jumps.iter().position(|kept| kept == jump) else { continue };
            self.jumps.remove(held);
            if let Outcome::Started { at, minutes } = *outcome {
                self.count(&jump.path, at, minutes);
            }
        }
    }

    fn trim(&mut self) {
        let excess = self.jumps.len().saturating_sub(JUMPS_MAX);
        self.jumps.drain(..excess);
        self.records.sort_by_key(|record| Reverse(record.last));
        self.records.truncate(RECORDS_MAX);
    }
}

/// Whether `path` fits in a row.
fn fits(path: &str) -> bool {
    !path.is_empty() && !path.contains([FIELD, '\n', '\r'])
}

/// The file's text: a line a row, a checksum last.
#[optimize(size)]
fn encode(plays: &Plays) -> String {
    let mut body = format!("{MAGIC}{FIELD}{FORMAT}\n");
    let mut count = 0usize;
    for jump in &plays.jumps {
        if !fits(&jump.path) {
            continue;
        }
        let (core, at) = (format!("{:016X}", jump.core), jump.at.to_string());
        let launches = jump.launches.map(|launches| launches.to_string());
        let mut fields = vec![JUMP, &core, &at];
        if let Some(launches) = launches.as_deref() {
            fields.push(launches);
        }
        fields.push(jump.path.as_str());
        body.push_str(&fields.join("\t"));
        body.push('\n');
        count += 1;
    }
    for record in &plays.records {
        if !fits(&record.path) {
            continue;
        }
        let numbers = [record.launches, record.last, record.minutes].map(|number| number.to_string());
        body.push_str(&[GAME, &numbers[0], &numbers[1], &numbers[2], &record.path].join("\t"));
        body.push('\n');
        count += 1;
    }
    let sum = crc32fast::hash(body.as_bytes());
    format!("{body}{END}{FIELD}{count}{FIELD}{sum:08x}\n")
}

/// One row into `plays`; an unknown one is skipped.
#[optimize(size)]
fn read_row(line: &str, plays: &mut Plays) {
    let fields: Vec<&str> = line.split(FIELD).collect();
    match fields.as_slice() {
        // An older file notes no launches.
        [JUMP, core, at, counted @ .., path] if counted.len() <= 1 && fits(path) => {
            let launches = counted.first().map(|launches| launches.parse()).transpose();
            let (Ok(core), Ok(at), Ok(launches)) = (u64::from_str_radix(core, 16), at.parse(), launches) else {
                return;
            };
            plays.jumps.push(Jump { core, at, launches, path: (*path).to_string() });
        }
        [GAME, launches, last, minutes, path] if fits(path) => {
            let (Ok(launches), Ok(last), Ok(minutes)) = (launches.parse(), last.parse(), minutes.parse()) else {
                return;
            };
            plays.records.push(Record { path: (*path).to_string(), launches, last, minutes });
        }
        _ => {}
    }
}

/// A file's rows; none if damaged or cut short.
#[optimize(size)]
fn decode(bytes: &[u8]) -> Option<Plays> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (body, last) = text.split_at(text.strip_suffix('\n')?.rfind('\n')? + 1);
    let mut tail = last.trim_end().split(FIELD);
    (tail.next()? == END).then_some(())?;
    let count: usize = tail.next()?.parse().ok()?;
    let sum = u32::from_str_radix(tail.next()?, 16).ok()?;
    (crc32fast::hash(body.as_bytes()) == sum).then_some(())?;
    let mut lines = body.lines();
    let mut head = lines.next()?.split(FIELD);
    let is_known = head.next()? == MAGIC && head.next()?.parse::<u32>().ok()? <= FORMAT;
    let lines: Vec<&str> = lines.collect();
    (is_known && lines.len() == count).then_some(())?;
    let mut plays = Plays::default();
    lines.into_iter().for_each(|line| read_row(line, &mut plays));
    // A file the app never wrote holds no more either.
    plays.trim();
    Some(plays)
}

/// Why the file reads as empty.
enum Unread {
    Damaged,
    /// Left as it is.
    Failed(io::Error),
}

/// The rows of the file at `path`; none if missing.
fn read(fs: &dyn Fs, path: &str) -> Result<Option<Plays>, Unread> {
    match card::read_capped(fs, path, FILE_BYTES_MAX) {
        Ok(bytes) => decode(&bytes).map(Some).ok_or(Unread::Damaged),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(Unread::Damaged),
        Err(error) => Err(Unread::Failed(error)),
    }
}

/// The file, or what a write stopped between renames left.
fn load(fs: &dyn Fs) -> Result<Plays, Unread> {
    if let Some(plays) = read(fs, PLAYS_FILE)? {
        return Ok(plays);
    }
    let mut unread = None;
    // The new rows, whole before renamed; then the old.
    let mut fallbacks = card::part_paths(PLAYS_FILE).to_vec();
    fallbacks.push(Wrap::Aside.around(PLAYS_FILE));
    for path in fallbacks {
        match read(fs, &path) {
            Ok(Some(plays)) => return Ok(plays),
            Ok(None) => {}
            Err(error) => unread = unread.or(Some(error)),
        }
    }
    unread.map_or_else(|| Ok(Plays::default()), Err)
}

/// Changes the file; a damaged one is replaced and told.
fn change(fs: &dyn Fs, edit: impl FnOnce(&mut Plays)) -> (Plays, Vec<Note>) {
    let _changing = CHANGING.locked();
    let (mut plays, mut notes) = match load(fs) {
        Ok(plays) => (plays, Vec::new()),
        Err(Unread::Damaged) => (Plays::default(), vec![Note::play_record_not_read(Failure::InvalidData)]),
        Err(Unread::Failed(error)) => return (Plays::default(), vec![Note::play_record_not_kept(&error)]),
    };
    let before = notes.is_empty().then(|| plays.clone());
    edit(&mut plays);
    plays.trim();
    if before.as_ref() != Some(&plays) {
        let written = card::write_whole(fs, PLAYS_FILE, encode(&plays).as_bytes());
        notes.extend(written.err().map(|error| Note::play_record_not_kept(&error)));
    }
    (plays, notes)
}

/// Notes `jump` before it is made.
pub fn note(fs: &dyn Fs, jump: Jump) -> Vec<Note> {
    change(fs, |plays| plays.jumps.push(jump)).1
}

/// Takes back `jump`, which failed.
pub fn take_back(fs: &dyn Fs, jump: &Jump) -> Vec<Note> {
    change(fs, |plays| plays.jumps.retain(|kept| kept != jump)).1
}

/// Closes every jump: one still waiting never started.
pub fn settle(fs: &dyn Fs, read: impl FnOnce(&mut dyn FnMut(PlayEvent)) -> io::Result<()>) -> (io::Result<()>, Closed) {
    match load(fs) {
        Ok(plays) if plays.jumps.is_empty() => (Ok(()), Closed { records: plays.records, notes: Vec::new() }),
        Ok(plays) => finish(fs, Ok(plays), u32::MAX, read),
        Err(Unread::Damaged) => {
            let (after, notes) = change(fs, |_| {});
            (Ok(()), Closed { records: after.records, notes })
        }
        Err(Unread::Failed(error)) => {
            (Ok(()), Closed { records: Vec::new(), notes: vec![Note::play_record_not_read(&error)] })
        }
    }
}

/// What closing found: every record, and what to log.
#[derive(Debug, Default)]
pub struct Closed {
    pub records: Vec<Record>,
    pub notes: Vec<Note>,
}

/// Closes the jumps by the history `read` hands over.
pub fn close(
    fs: &dyn Fs,
    now: u32,
    read: impl FnOnce(&mut dyn FnMut(PlayEvent)) -> io::Result<()>,
) -> (io::Result<()>, Closed) {
    finish(fs, load(fs), now, read)
}

/// Runs `read`, then writes closed jumps or replaces damage.
fn finish(
    fs: &dyn Fs,
    loaded: Result<Plays, Unread>,
    now: u32,
    read: impl FnOnce(&mut dyn FnMut(PlayEvent)) -> io::Result<()>,
) -> (io::Result<()>, Closed) {
    let (plays, is_damaged, mut notes) = match loaded {
        Ok(plays) => (plays, false, Vec::new()),
        Err(Unread::Damaged) => (Plays::default(), true, Vec::new()),
        Err(Unread::Failed(error)) => (Plays::default(), false, vec![Note::play_record_not_read(&error)]),
    };
    let mut closer = Closer::new(&plays.jumps);
    let history = read(&mut |event| closer.add(event));
    let closed = if history.is_ok() { closer.finish(now) } else { Vec::new() };
    let is_closing = closed.iter().any(|(_, outcome)| *outcome != Outcome::Waiting);
    if !is_damaged && !is_closing {
        return (history, Closed { records: plays.records, notes });
    }
    let (after, told) = change(fs, |plays| plays.apply(&closed));
    notes.extend(told);
    (history, Closed { records: after.records, notes })
}
