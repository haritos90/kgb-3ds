//! Chosen members of an archive, unpacked aside of their paths.

use std::cell::RefCell;
use std::io;

use super::{ExtractError, Output, Target, budget, unpack, write_file};
use crate::card::{discard, ensure_dir};
use crate::failure::Failure;
use crate::file_type::Format;
use crate::files::FREE_RESERVE_BYTES;
use crate::paths;
use crate::platform::Fs;
use crate::state::{State, Transfer};
use crate::undo;

/// Files that wait in one folder; larger ones list slowly.
const FOLDER_FILES: usize = 64;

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
        (self.place)(name).map(|to| to.is_some())
    }

    fn begin(&self, total: u64) -> io::Result<()> {
        let needed = total.saturating_add(FREE_RESERVE_BYTES);
        if undo::make_room(self.fs, self.state, needed)? < needed {
            return Err(Failure::StorageFull.io(io::ErrorKind::StorageFull));
        }
        self.transfer.add_total(total);
        self.fs.mkdir(self.folder)
    }

    fn folder(&self, name: &str) -> io::Result<()> {
        self.made.borrow_mut().push(Member { to: self.to(name)?, aside: None });
        Ok(())
    }

    fn file(&self, name: &str, size: u64, fill: &mut dyn FnMut(&mut Output) -> io::Result<()>) -> io::Result<()> {
        let to = self.to(name)?;
        let number = self.made.borrow().len();
        let folder = paths::join(self.folder, &(number / FOLDER_FILES).to_string());
        ensure_dir(self.fs, &folder)?;
        let aside = paths::join(&folder, &number.to_string());
        write_file(self.fs, &aside, size, self.transfer, fill)?;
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
}

/// Unpacks the members `place` takes; a failure leaves none.
pub fn extract(at: &Unpacking<'_>, place: Place<'_>) -> io::Result<Vec<Member>> {
    let Unpacking { fs, state, transfer, aside: folder, .. } = *at;
    let out = Aside { fs, state, transfer, place, folder, made: RefCell::default() };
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
