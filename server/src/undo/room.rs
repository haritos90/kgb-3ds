//! Card room for bytes that are still to come.

use std::io;
use std::ops::Deref;
use std::sync::{Arc, MutexGuard};

use super::record::Book;
use super::shed::{Bound, could_free, drop_for};
use super::{full, is_full, open};
use crate::failure::{Failure, Result};
use crate::platform::{FileWrite, Fs, InstallSink};
use crate::state::{Rooms, Short, State, Transfer};
use crate::storage::Storage;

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
    /// Kept free beside the bytes.
    reserve: u64,
    /// Entries from this id on stay; without it, all.
    before: Option<u32>,
}

/// Whether the card has or could free `size` bytes.
#[optimize(size)]
pub fn has_room(fs: &dyn Fs, state: &State, size: u64) -> io::Result<bool> {
    let short = if size > 0 { state.rooms_read(fs)?.lacks(size) } else { 0 };
    Ok(short == 0 || could_free(fs, &open(fs, state)?.1, short, Bound::Most))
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
        let before = (takes != Takes::Nothing).then(|| next_entry(&*fs, &state));
        let id = state.rooms().join(size, package);
        // From here on dropping it takes its number back.
        let room = Room { fs, state, id, reserve, before };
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
        self.seek(leaving, &|all| all.grant(self.id, self.reserve))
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
        self.state.rooms().most(self.id, self.reserve)
    }

    /// Lets `bytes` come, the oldest entries leaving for them.
    #[optimize(size)]
    pub(super) fn take(&self, bytes: u64) -> io::Result<()> {
        if self.state.rooms().take(self.id, bytes, self.reserve).is_ok() {
            return Ok(());
        }
        self.seek(Some(Bound::Most), &|all| all.take(self.id, bytes, self.reserve))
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
        let short = self.state.rooms_read(&*self.fs)?.refused(self.id, bytes, self.reserve);
        if short.now == 0 {
            return Ok(!is_again);
        }
        match drop_for(&*self.fs, &self.state, &mut book, short, Bound::Most) {
            Err(error) if is_full(&error) => Ok(false),
            dropped => dropped.map(|()| true),
        }
    }

    /// Opens `path` at `start` with the room free now.
    #[inline(never)]
    #[optimize(size)]
    fn make(&self, fs: &dyn Fs, path: &str, start: u64, size: u64) -> io::Result<(Box<dyn FileWrite>, u64)> {
        let now = self.state.rooms().place(self.id, size, self.reserve);
        let end = (now > 0).then_some(start + now);
        let mut made = None;
        self.tried(now, &mut || {
            let _making = self.state.making_file();
            made = Some(if start == 0 { fs.create(path, end) } else { fs.append(path, end) }?);
            self.state.rooms().land(self.id, now);
            Ok(())
        })?;
        made.map(|file| (file, now)).ok_or_else(full)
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
        Room::of((Of::Shared(fs.clone()), Of::Shared(state.clone())), (size, 0), takes, Some(transfer))
    }

    /// Like `open`; the file keeps the room.
    #[optimize(size)]
    pub fn file(self: &Arc<Self>, fs: &dyn Fs, path: &str, start: u64, size: u64) -> io::Result<Box<dyn FileWrite>> {
        let (file, placed) = self.make(fs, path, start, size)?;
        Ok(Box::new(Counted { file, placed, room: Of::Shared(self.clone()) }))
    }

    /// `sink`, which keeps this room until it ends.
    pub fn installing(self, sink: Box<dyn InstallSink>) -> Box<dyn InstallSink> {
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
        let placed = bytes.min(self.placed);
        let more = bytes - placed;
        self.placed -= placed;
        if more > 0 {
            self.room.take(more)?;
        }
        let written = self.room.tried(bytes, &mut || self.file.write(buffer));
        if more > 0 {
            self.room.state.rooms().land(self.room.id, more);
        }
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
