//! Chosen members of an archive, unpacked aside of their paths.

use std::cell::{Cell, OnceCell, RefCell};
use std::io;

use super::{ExtractError, Output, Target, budget, sum, unpack, write_file};
use crate::card::{self, discard};
use crate::failure::Failure;
use crate::file_type::Format;
use crate::files::FREE_RESERVE_BYTES;
use crate::paths;
use crate::platform::Fs;
use crate::state::{State, Transfer};
use crate::undo::{Cluster, Room};

/// Files that wait in one folder; larger ones list slowly.
const FOLDER_FILES: usize = 64;

/// What a run may still bring, over all its steps.
pub struct Load {
    members: Cell<usize>,
    bytes: Cell<u64>,
}

impl Load {
    pub fn of(members: usize, bytes: u64) -> Load {
        Load { members: Cell::new(members), bytes: Cell::new(bytes) }
    }

    /// Bytes it may still bring.
    pub fn bytes_left(&self) -> u64 {
        self.bytes.get()
    }

    pub fn take_bytes(&self, bytes: u64) -> io::Result<()> {
        let left = self.bytes.get().checked_sub(bytes);
        self.bytes.set(left.ok_or_else(|| Failure::ScriptBytes.io(io::ErrorKind::QuotaExceeded))?);
        Ok(())
    }

    fn take_member(&self) -> io::Result<()> {
        let left = self.members.get().checked_sub(1);
        self.members.set(left.ok_or_else(|| Failure::ScriptFiles.io(io::ErrorKind::QuotaExceeded))?);
        Ok(())
    }
}

/// Where a member goes; none leaves it packed.
pub type Place<'a> = &'a dyn Fn(&str) -> io::Result<Option<String>>;

/// A member unpacked for the path `to`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub to: String,
    /// Where the file waits; none for a folder.
    pub aside: Option<String>,
}

/// An archive's members, unpacked by number into a new folder.
struct Aside<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    transfer: &'a Transfer,
    place: Place<'a>,
    folder: &'a str,
    load: &'a Load,
    /// For all members; planned as unpacking begins.
    room: OnceCell<Room<'a>>,
    made: RefCell<Vec<Member>>,
}

impl Aside<'_> {
    /// Where the wanted entry `name` goes.
    fn to(&self, name: &str) -> io::Result<String> {
        (self.place)(name)?.ok_or_else(|| Failure::ArchiveDamaged.invalid())
    }
}

impl Target for Aside<'_> {
    fn transfer(&self) -> &Transfer {
        self.transfer
    }

    fn wants(&self, name: &str) -> io::Result<bool> {
        let is_wanted = (self.place)(name)?.is_some();
        // Every name is asked for once before unpacking begins.
        if is_wanted && self.room.get().is_none() {
            self.load.take_member()?;
        }
        Ok(is_wanted)
    }

    fn begin(&self, entries: &[Option<u64>]) -> io::Result<u64> {
        let total = sum(entries.iter().copied().flatten());
        self.load.take_bytes(total)?;
        // The files' numbered folders, and the one that holds them.
        let folders = std::iter::repeat_n(None, entries.len() / FOLDER_FILES + 2);
        let held = Cluster::of(self.fs).all(&mut entries.iter().copied().flatten().map(Some).chain(folders));
        let room = Room::plan(self.fs, self.state, held, FREE_RESERVE_BYTES)?;
        self.transfer.add_total(total);
        room.folder(self.fs, self.folder)?;
        self.room.set(room).ok();
        Ok(total)
    }

    fn folder(&self, name: &str) -> io::Result<()> {
        self.made.borrow_mut().push(Member { to: self.to(name)?, aside: None });
        Ok(())
    }

    fn file(&self, name: &str, size: u64, fill: &mut dyn FnMut(&mut Output) -> io::Result<()>) -> io::Result<()> {
        let to = self.to(name)?;
        let number = self.made.borrow().len();
        let folder = paths::join(self.folder, &(number / FOLDER_FILES).to_string());
        let room = self.room.get().ok_or_else(|| Failure::ArchiveDamaged.invalid())?;
        if card::metadata(self.fs, &folder)?.is_none() {
            room.folder(self.fs, &folder)?;
        }
        let aside = paths::join(&folder, &number.to_string());
        write_file(self.fs, &aside, room.open(self.fs, &aside, 0, size), self.transfer, fill)?;
        self.made.borrow_mut().push(Member { to, aside: Some(aside) });
        Ok(())
    }
}

/// What `extract` works on and where members wait.
pub struct Unpacking<'a> {
    pub fs: &'a dyn Fs,
    pub state: &'a State,
    pub transfer: &'a Transfer,
    pub archive: &'a str,
    /// Its format; its name may not tell.
    pub format: Format,
    /// Made for the members; none may exist yet.
    pub aside: &'a str,
    pub load: &'a Load,
}

/// Unpacks the members `place` takes; a failure leaves none.
pub fn extract(at: &Unpacking<'_>, place: Place<'_>) -> io::Result<Vec<Member>> {
    let Unpacking { fs, state, transfer, aside: folder, load, .. } = *at;
    let out = Aside { fs, state, transfer, place, folder, load, room: OnceCell::new(), made: RefCell::default() };
    let unpacked = unpack(fs.open(at.archive)?, at.format, &out, budget());
    match unpacked {
        Ok(_) => Ok(out.made.into_inner()),
        Err(error) => {
            discard(fs, folder);
            Err(match error {
                ExtractError::Refused(_) => Failure::ArchiveTooLarge.io(io::ErrorKind::OutOfMemory),
                ExtractError::Io(error) => error,
            })
        }
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
pub(crate) mod tests;
