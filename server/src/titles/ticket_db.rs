//! The console's ticket database: opens it, reads one ticket.

pub(crate) mod diff;
mod inner_fat;
#[cfg(test)]
mod tests;

use crate::failure::Failure;
use std::io;

use self::diff::Diff;
use self::inner_fat::{InnerFat, Stored};
use super::tickets::{CONTENT_INDEX_AT, CONTENT_INDEX_BYTES_AT, Check, TICKET_ID_AT};
use crate::card::read_exact_at;
use crate::cia::sig_size;
use crate::platform::FileRead;

/// Room for the largest ticket.
pub const TICKET_BYTES_MAX: usize = 0x23CC;
const MAGIC: &[u8] = b"TICK";
/// The file system follows the database's own header.
const HEADER_BYTES: u64 = 0x10;
/// A title's tickets follow their count and a length.
const LIST_HEADER_BYTES: u64 = 8;
const LIST_LENGTH_AT: u64 = 4;
const SIGNATURE_TYPE_BYTES: usize = 4;

/// The layer of the database that failed to read.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Part {
    Header,
    Diff,
    External,
    Bdri,
    List,
}

/// The error for a database that does not parse.
pub(crate) fn unreadable(part: Part) -> io::Error {
    Failure::TicketDbUnreadable.io_with(io::ErrorKind::InvalidData, format!("{part:?}"))
}

/// A ticket of unknown type in a list.
fn unknown_signature() -> io::Error {
    let place = format!("{:?} {:?}", Part::List, Check::SignatureType);
    Failure::TicketDbUnreadable.io_with(io::ErrorKind::InvalidData, place)
}

/// One stored ticket's ID and length.
struct Head {
    id: u64,
    bytes: u64,
}

/// One stored ticket, and the length its list gives it.
#[derive(Debug)]
pub struct Record<'a> {
    pub bytes: &'a mut [u8],
    /// The list's length when it holds just this ticket.
    pub listed: Option<u64>,
}

/// The ticket database, open for reading.
pub struct TicketDb {
    files: InnerFat<Diff>,
}

impl TicketDb {
    pub fn open(file: Box<dyn FileRead>) -> io::Result<TicketDb> {
        let mut data = Diff::open(file)?;
        let mut magic = [0u8; MAGIC.len()];
        read_exact_at(&mut data, 0, &mut magic)?;
        if magic != MAGIC {
            return Err(unreadable(Part::Header));
        }
        Ok(TicketDb { files: InnerFat::open(data, HEADER_BYTES)? })
    }

    /// Ticket `id` of `title`, copied to the start of `buffer`.
    pub fn ticket<'a>(&mut self, title: u64, id: u64, buffer: &'a mut [u8]) -> io::Result<Record<'a>> {
        let list = self.files.find(title)?;
        let count = u32::from_le_bytes(self.bytes(list, 0)?);
        let length = u64::from(u32::from_le_bytes(self.bytes(list, LIST_LENGTH_AT)?));
        // The length is a slot each when all slots fit.
        let fits = |n: u64| n.checked_mul(length).and_then(|all| all.checked_add(LIST_HEADER_BYTES));
        let slot = (count > 1 && fits(u64::from(count)).is_some_and(|end| end <= list.bytes())).then_some(length);
        let mut at = LIST_HEADER_BYTES;
        for _ in 1..=count {
            let head = self.head(list, at).map_err(|error| error.unwrap_or_else(unknown_signature))?;
            if head.id == id {
                let Some(ticket) = usize::try_from(head.bytes).ok().and_then(|length| buffer.get_mut(..length)) else {
                    return Err(Failure::TooLarge.io(io::ErrorKind::FileTooLarge));
                };
                // A partial read may hold the title key.
                self.files.read(list, at, ticket).inspect_err(|_| ticket.fill(0))?;
                let listed = (count == 1).then_some(length);
                return Ok(Record { bytes: ticket, listed });
            }
            at += slot.unwrap_or(head.bytes);
        }
        Err(Failure::NotFound.io(io::ErrorKind::NotFound))
    }

    /// Ticket head `at` bytes in; `Err(None)` for an unknown type.
    fn head(&mut self, list: Stored, at: u64) -> Result<Head, Option<io::Error>> {
        let kind: [u8; SIGNATURE_TYPE_BYTES] = self.bytes(list, at).map_err(Some)?;
        let signature = sig_size(&kind).ok_or(None)? as u64;
        let id = u64::from_be_bytes(self.bytes(list, at + signature + TICKET_ID_AT as u64).map_err(Some)?);
        let index_at = at + signature + (CONTENT_INDEX_AT + CONTENT_INDEX_BYTES_AT) as u64;
        let index = u32::from_be_bytes(self.bytes(list, index_at).map_err(Some)?);
        Ok(Head { id, bytes: signature + CONTENT_INDEX_AT as u64 + u64::from(index) })
    }

    fn bytes<const N: usize>(&mut self, list: Stored, at: u64) -> io::Result<[u8; N]> {
        let mut bytes = [0u8; N];
        self.files.read(list, at, &mut bytes)?;
        Ok(bytes)
    }
}
