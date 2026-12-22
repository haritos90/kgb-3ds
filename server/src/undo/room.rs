//! Card room for bytes that are still to come.

use std::io;

use super::open;
use super::shed::{could_free, make_room};
use crate::failure::Failure;
use crate::platform::Fs;
use crate::state::State;

/// Bytes made free ahead of those that arrive.
const AHEAD: u64 = 1 << 20;

/// Room made as bytes arrive, from the oldest entries.
pub struct Room<'a> {
    fs: &'a dyn Fs,
    state: &'a State,
    /// Kept free beside the bytes.
    reserve: u64,
    /// Free bytes that no arrival took yet.
    left: u64,
    is_free: bool,
}

fn is_full() -> io::Error {
    Failure::StorageFull.io(io::ErrorKind::StorageFull)
}

impl<'a> Room<'a> {
    /// Plans `size` bytes; nothing leaves before they arrive.
    pub fn plan(fs: &'a dyn Fs, state: &'a State, size: u64, reserve: u64) -> io::Result<Room<'a>> {
        let needed = size.saturating_add(reserve);
        let free = fs.space()?.free;
        let is_free = free >= needed;
        if !is_free {
            let (_held, book) = open(fs, state)?;
            if !could_free(fs, &book, needed - free) {
                return Err(is_full());
            }
        }
        Ok(Room { fs, state, reserve, left: free.saturating_sub(reserve), is_free })
    }

    /// Free bytes beside the reserve that nothing took yet.
    pub fn left(&self) -> u64 {
        self.left
    }

    /// Whether the card has all of it now.
    pub fn is_free(&self) -> bool {
        self.is_free
    }

    /// Makes room for `bytes` that arrived, before they are written.
    pub fn take(&mut self, bytes: u64) -> io::Result<()> {
        if self.is_free {
            return Ok(());
        }
        for wanted in [bytes.max(AHEAD), bytes] {
            if self.left < bytes {
                let free = make_room(self.fs, self.state, wanted.saturating_add(self.reserve))?;
                self.left = free.saturating_sub(self.reserve);
            }
        }
        self.left = self.left.checked_sub(bytes).ok_or_else(is_full)?;
        Ok(())
    }
}
