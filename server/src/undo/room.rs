//! Card room for bytes that are still to come.

use std::io;
use std::ops::Deref;
use std::sync::{Arc, MutexGuard};

use super::record::Book;
use super::shed::{Bound, could_free, drop_for, file_most};
use super::{full, is_full, open};
use crate::failure::{Failure, Result};
use crate::platform::{FileWrite, Fs, InstallSink};
use crate::state::{Rooms, Short, State, Transfer};
use crate::storage::Storage;

/// Left beside a package: undo records, folders and uncounted lists.
const MARGIN: u64 = 4 << 20;

/// When undo entries leave for a job's bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// As the bytes are written.
    Later,
    /// Before the first, for all of them.
    Now,
    /// Never: only free room counts.
    Nothing,
}

/// The card's cluster, which files take whole ones of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cluster(u64);

impl Cluster {
    /// One of one byte, where nobody knows.
    #[optimize(size)]
    pub fn of(fs: &dyn Fs) -> Cluster {
        Cluster(fs.cluster().filter(|bytes| *bytes > 0).unwrap_or(1))
    }

    /// Bytes a new folder takes.
    pub fn folder(self) -> u64 {
        self.0
    }

    /// Bytes a file of `size` takes.
    pub fn file(self, size: u64) -> u64 {
        file_most(size, Some(self.0))
    }

    /// Bytes `entries` take: files of these sizes, else folders.
    #[optimize(size)]
    pub fn all(self, entries: &mut dyn Iterator<Item = Option<u64>>) -> u64 {
        entries.map(|size| size.map_or(self.0, |size| self.file(size))).fold(0, u64::saturating_add)
    }
}

/// What a file finds when it is opened.
struct Space {
    /// Bytes of whole clusters taken for it.
    now: u64,
    /// These, and what its last cluster has left.
    placed: u64,
    /// The size to make it at, if it got any.
    end: Option<u64>,
}

/// Takes room from the count, or tells what lacks.
type Ask<'a> = &'a dyn Fn(&mut Rooms) -> std::result::Result<(), Short>;

/// Something lent, or shared with another thread.
enum Of<'a, T: ?Sized> {
    Lent(&'a T),
    Shared(Arc<T>),
}

impl<T: ?Sized> Deref for Of<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        match self {
            Of::Lent(lent) => lent,
            Of::Shared(shared) => shared,
        }
    }
}

/// One job's share of the card room, until dropped.
pub struct Room<'a> {
    fs: Of<'a, dyn Fs + 'a>,
    state: Of<'a, State>,
    id: u32,
    cluster: Cluster,
    /// Entries from this id on stay; without it, all.
    before: Option<u32>,
}

/// Whether the card has or could free `size` bytes.
#[optimize(size)]
pub fn has_room(fs: &dyn Fs, state: &State, size: u64) -> io::Result<bool> {
    if size == 0 || state.rooms_read(fs)?.lacks(size) == 0 {
        return Ok(true);
    }
    let (_held, book) = open(fs, state)?;
    // Entries may have left while this waited for the space.
    let short = state.rooms_read(fs)?.lacks(size);
    Ok(short == 0 || could_free(fs, &book, short, Bound::Most))
}

/// Free bytes on the card that no job waits for.
pub fn spare(fs: &dyn Fs, state: &State) -> io::Result<u64> {
    state.rooms_read(fs).map(|all| all.spare())
}

/// `error`, a full card named as the SD card.
pub fn sd_full(error: io::Error) -> io::Error {
    if is_full(&error) { Failure::SdFull.io(io::ErrorKind::StorageFull) } else { error }
}

/// Makes `path` for `size` bytes; on the card, in `room`.
#[optimize(size)]
pub fn create<'a>(
    fs: &dyn Fs,
    room: Option<&'a Room<'_>>,
    path: &str,
    size: u64,
) -> io::Result<Box<dyn FileWrite + 'a>> {
    match room {
        Some(room) => room.open(fs, path, 0, size),
        None => fs.create(path, Some(size)).map(|file| -> Box<dyn FileWrite + 'a> { file }),
    }
}

/// The next entry's id; an unread book holds all.
#[optimize(size)]
fn next_entry(fs: &dyn Fs, state: &State) -> u32 {
    let known = state.rooms().next_entry;
    known.unwrap_or_else(|| open(fs, state).map_or(0, |(_held, book)| book.next_id()))
}

impl<'a> Room<'a> {
    #[inline(never)]
    #[optimize(size)]
    fn of(
        (fs, state): (Of<'a, dyn Fs + 'a>, Of<'a, State>),
        (size, reserve): (u64, u64),
        takes: Takes,
        package: Option<&Arc<Transfer>>,
    ) -> io::Result<Room<'a>> {
        let before = match package {
            _ if takes == Takes::Nothing => None,
            // A lost title weighs more than any entry.
            Some(_) => Some(u32::MAX),
            None => Some(next_entry(&*fs, &state)),
        };
        let cluster = Cluster::of(&*fs);
        let id = state.rooms().join(cluster.file(size), reserve, package);
        // From here on dropping it takes its number back.
        let room = Room { fs, state, id, cluster, before };
        room.find(takes)?;
        Ok(room)
    }

    /// Plans `size` bytes; entries leave as they are written.
    #[optimize(size)]
    pub fn plan(fs: &'a dyn Fs, state: &'a State, size: u64, reserve: u64) -> io::Result<Room<'a>> {
        Room::of((Of::Lent(fs), Of::Lent(state)), (size, reserve), Takes::Later, None)
    }

    /// Like `plan`, for a `path` on the card alone.
    #[optimize(size)]
    pub fn at(fs: &'a dyn Fs, state: &'a State, path: &str, size: u64, reserve: u64) -> io::Result<Option<Room<'a>>> {
        (Storage::of(path) == Some(Storage::Sd)).then(|| Room::plan(fs, state, size, reserve)).transpose()
    }

    /// Plans `size` bytes of free room; no entry ever leaves.
    #[optimize(size)]
    pub fn free(fs: &'a dyn Fs, state: &'a State, size: u64, reserve: u64) -> io::Result<Room<'a>> {
        Room::of((Of::Lent(fs), Of::Lent(state)), (size, reserve), Takes::Nothing, None)
    }

    /// Finds the planned bytes their room, or refuses them.
    fn find(&self, takes: Takes) -> io::Result<()> {
        let leaving = (takes == Takes::Now).then_some(Bound::Least);
        self.seek(leaving, &|all| all.grant(self.id))
    }

    /// Asks for room; entries may leave until it is given.
    #[inline(never)]
    #[optimize(size)]
    fn seek(&self, leaving: Option<Bound>, ask: Ask<'_>) -> io::Result<()> {
        let (fs, state) = (&*self.fs, &*self.state);
        if ask(&mut *state.rooms_read(fs)?).is_ok() {
            return Ok(());
        }
        let (_held, mut book) = self.book()?;
        loop {
            let short = {
                let mut all = state.rooms_read(fs)?;
                match ask(&mut all) {
                    Ok(()) => return Ok(()),
                    // Its files may hold their bytes already: no entry goes.
                    Err(_) if all.is_beside_package(self.id) => return Err(full()),
                    Err(short) => short,
                }
            };
            match leaving {
                Some(bound) => drop_for(fs, state, &mut book, short, bound)?,
                None => return if could_free(fs, &book, short.whole, Bound::Most) { Ok(()) } else { Err(full()) },
            }
        }
    }

    /// The undo space, its later entries held.
    #[optimize(size)]
    fn book(&self) -> io::Result<(MutexGuard<'_, Option<u32>>, Book)> {
        let before = self.before.ok_or_else(full)?;
        let (held, mut book) = open(&*self.fs, &self.state)?;
        book.held_from = Some(book.held_from.map_or(before, |from| from.min(before)));
        Ok((held, book))
    }

    /// Free bytes for a body of unknown length.
    #[optimize(size)]
    pub fn most(&self) -> u64 {
        self.state.rooms().most(self.id)
    }

    /// Lets `bytes` come, the oldest entries leaving for them.
    #[optimize(size)]
    pub(super) fn take(&self, bytes: u64) -> io::Result<()> {
        if self.state.rooms().take(self.id, bytes).is_ok() {
            return Ok(());
        }
        self.seek(Some(Bound::Most), &|all| all.take(self.id, bytes))
    }

    /// Runs `put`, again each time entries left for `bytes`.
    #[optimize(size)]
    fn tried(&self, bytes: u64, put: &mut dyn FnMut() -> io::Result<()>) -> io::Result<()> {
        let mut is_again = false;
        loop {
            match put() {
                Err(error) if is_full(&error) && self.relieve(bytes, is_again)? => is_again = true,
                done => return done,
            }
        }
    }

    /// Gives up entries for a full card; whether any helped.
    #[inline(never)]
    #[optimize(size)]
    fn relieve(&self, bytes: u64, is_again: bool) -> io::Result<bool> {
        if self.before.is_none() {
            return Ok(false);
        }
        let (_held, mut book) = self.book()?;
        let short = self.state.rooms_read(&*self.fs)?.refused(self.id, bytes);
        if short.now == 0 {
            return Ok(!is_again);
        }
        match drop_for(&*self.fs, &self.state, &mut book, short, Bound::Most) {
            Err(error) if is_full(&error) => Ok(false),
            dropped => dropped.map(|()| true),
        }
    }

    /// Takes what is free now for `size` bytes at `start`.
    #[inline(never)]
    #[optimize(size)]
    fn space(&self, start: u64, size: u64) -> Space {
        // Its last cluster may hold some already.
        let slack = self.cluster.file(start).saturating_sub(start);
        let wanted = self.cluster.file(size.saturating_sub(slack));
        let now = self.state.rooms().place(self.id, wanted, self.cluster.0);
        let placed = slack + now;
        Space { now, placed, end: (now > 0).then(|| start + placed.min(size)) }
    }

    /// Opens `path` at `start` with the room free now.
    #[inline(never)]
    #[optimize(size)]
    fn make(&self, fs: &dyn Fs, path: &str, start: u64, size: u64) -> io::Result<(Box<dyn FileWrite>, u64)> {
        let Space { now, placed, end } = self.space(start, size);
        let mut made = None;
        let opened = self.tried(now, &mut || {
            let _making = self.state.making_file();
            made = Some(if start == 0 { fs.create(path, end) } else { fs.append(path, end) }?);
            self.state.rooms().land(self.id, now);
            Ok(())
        });
        if opened.is_err() {
            self.state.rooms().land(self.id, now);
        }
        opened?;
        made.map(|file| (file, placed)).ok_or_else(full)
    }

    /// Makes the new folder `path`, which takes a cluster.
    #[optimize(size)]
    pub fn folder(&self, fs: &dyn Fs, path: &str) -> io::Result<()> {
        self.take(self.cluster.0)?;
        let made = self.tried(self.cluster.0, &mut || fs.mkdir(path));
        self.state.rooms().land(self.id, self.cluster.0);
        made
    }

    /// Opens `path` at `start` for `size` bytes, counted as written.
    #[optimize(size)]
    pub fn open(&self, fs: &dyn Fs, path: &str, start: u64, size: u64) -> io::Result<Box<dyn FileWrite + '_>> {
        let (file, placed) = self.make(fs, path, start, size)?;
        Ok(Box::new(Counted { file, placed, room: Of::Lent(self) }))
    }

    /// Makes `path` at its full `size`, which was free.
    #[optimize(size)]
    pub fn whole(&self, fs: &dyn Fs, path: &str, size: u64) -> io::Result<Box<dyn FileWrite>> {
        self.make(fs, path, 0, size).map(|(file, _)| file)
    }
}

impl Room<'static> {
    /// Plans a job that writes on another thread.
    #[optimize(size)]
    pub fn shared(
        fs: &Arc<dyn Fs>,
        state: &Arc<State>,
        size: u64,
        reserve: u64,
        takes: Takes,
    ) -> io::Result<Arc<Room<'static>>> {
        Room::of((Of::Shared(fs.clone()), Of::Shared(state.clone())), (size, reserve), takes, None).map(Arc::new)
    }

    /// Like `shared`, refusing with `failure` what could never fit.
    #[inline(never)]
    #[optimize(size)]
    pub fn admit(fs: &Arc<dyn Fs>, state: &Arc<State>, size: u64, failure: Failure) -> Result<Arc<Room<'static>>> {
        let planned = Room::shared(fs, state, size, 0, Takes::Later);
        planned.map_err(|error| if is_full(&error) { failure.into() } else { error.into() })
    }

    /// Plans a package's `size` card bytes, which `transfer` counts.
    #[optimize(size)]
    pub fn package(
        fs: &Arc<dyn Fs>,
        state: &Arc<State>,
        size: u64,
        takes: Takes,
        transfer: &Arc<Transfer>,
    ) -> io::Result<Room<'static>> {
        Room::of((Of::Shared(fs.clone()), Of::Shared(state.clone())), (size, MARGIN), takes, Some(transfer))
    }

    /// Like `open`; the file keeps the room.
    #[optimize(size)]
    pub fn file(self: &Arc<Self>, fs: &dyn Fs, path: &str, start: u64, size: u64) -> io::Result<Box<dyn FileWrite>> {
        let (file, placed) = self.make(fs, path, start, size)?;
        Ok(Box::new(Counted { file, placed, room: Of::Shared(self.clone()) }))
    }

    /// `sink` in this room; `is_replacing` says a title went.
    pub fn installing(mut self, sink: Box<dyn InstallSink>, is_replacing: bool) -> Box<dyn InstallSink> {
        if is_replacing {
            self.before = Some(u32::MAX);
        }
        Box::new(Installing { sink, room: self })
    }
}

impl Drop for Room<'_> {
    #[optimize(size)]
    fn drop(&mut self) {
        self.state.rooms().leave(self.id);
    }
}

/// A file whose bytes find room as they are written.
struct Counted<'r, 'a> {
    file: Box<dyn FileWrite>,
    /// Bytes the file already has room for.
    placed: u64,
    room: Of<'r, Room<'a>>,
}

impl FileWrite for Counted<'_, '_> {
    #[optimize(size)]
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let bytes = buffer.len() as u64;
        let more = self.room.cluster.file(bytes.saturating_sub(self.placed));
        if more > 0 {
            self.room.take(more)?;
        }
        self.placed = (self.placed + more).saturating_sub(bytes);
        let written = self.room.tried(bytes, &mut || self.file.write(buffer));
        self.room.state.rooms().land(self.room.id, more);
        written
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync()
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.file.finish()
    }
}

/// An install and the room its files take.
struct Installing {
    sink: Box<dyn InstallSink>,
    room: Room<'static>,
}

impl InstallSink for Installing {
    #[optimize(size)]
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.room.tried(buffer.len() as u64, &mut || self.sink.write(buffer))
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        // The room goes once the sink is through.
        let Installing { sink, room: _room } = *self;
        sink.finish()
    }

    fn cancel(self: Box<Self>) {
        let Installing { sink, room: _room } = *self;
        sink.cancel();
    }
}
