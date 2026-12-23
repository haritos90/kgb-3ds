//! A store's file fetched, read and written as it arrives.

use std::io::{self, Read};

use super::Sources;
use super::identity::{StoreId, refuse_covered};
use crate::card::{self, dirs, part_path};
use crate::failure::{Failure, Result};
use crate::files::FREE_RESERVE_BYTES;
use crate::install::link::Incoming;
use crate::platform::FileWrite;
use crate::pump::Buffer;
use crate::state::Transfer;
use crate::store::fetch::{Web, fault};
use crate::store::unistore::{self, Apps, Info, MOST_FILE_BYTES};
use crate::undo;

/// Universal-DB's takes 665 bytes.
const MOST_INFO_BYTES: u64 = 16 << 10;

/// Writes a body to its part file while reading.
struct Saving<'a> {
    body: Incoming<'a>,
    file: Box<dyn FileWrite>,
    buffer: Buffer,
    /// Bytes of `buffer` not written yet.
    held: usize,
    transfer: &'a Transfer,
}

impl Saving<'_> {
    fn flush(&mut self) -> io::Result<()> {
        self.file.write(&self.buffer[..self.held])?;
        self.held = 0;
        Ok(())
    }

    /// Writes what is left and closes the file.
    fn finish(mut self) -> io::Result<()> {
        self.flush()?;
        self.file.finish()
    }
}

impl Read for Saving<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.held == self.buffer.len() {
            self.flush()?;
        }
        let room = bytes.len().min(self.buffer.len() - self.held);
        let count = self.body.read(&mut bytes[..room])?;
        self.buffer[self.held..self.held + count].copy_from_slice(&bytes[..count]);
        self.held += count;
        // A check counts itself, never bytes.
        if self.transfer.job().kind.can_count_bytes() {
            self.transfer.add(count);
        }
        Ok(count)
    }
}

/// A store's own lines, asked for alone.
pub(super) fn ask_info(web: &Web<'_>, link: &str) -> Result<Info> {
    let mut found = None;
    let asked = web.get(link, &mut |length, body| {
        let mut incoming = Incoming::new(body, web.transfer.clone(), length);
        incoming.most = Some((MOST_INFO_BYTES, Failure::ReplyTooLarge));
        found = Some(unistore::info(&mut incoming)?);
        Ok(0)
    });
    asked.map_err(fault)?;
    Ok(found.ok_or(Failure::InvalidReply)?)
}

impl Sources {
    /// Fetches `id`'s part file; none at the revision `known`.
    pub(super) fn fetch(&self, web: &Web<'_>, link: &str, id: StoreId, known: Option<i64>) -> Result<Option<Apps>> {
        let part = part_path(&id.file());
        let mut found = None;
        let asked = web.get(link, &mut |length, body| {
            let most = self.room(length)?;
            card::ensure_dirs(web.fs, dirs::STORES)?;
            if web.transfer.job().kind.can_count_bytes() {
                web.transfer.add_total(length.unwrap_or_default());
            }
            let mut incoming = Incoming::new(body, web.transfer.clone(), length);
            incoming.most = Some(most);
            let file = web.fs.create(&part, length)?;
            let mut saving =
                Saving { body: incoming, file, buffer: Buffer::default(), held: 0, transfer: web.transfer };
            found = unistore::read(&mut saving, known)?;
            match &found {
                Some(_) => saving.finish()?,
                None => drop(saving),
            }
            Ok(0)
        });
        // A copy elsewhere still names the address it copies.
        let link = found.as_ref().and_then(|apps: &Apps| apps.info.link.as_deref());
        let checked = asked.map_err(fault).and_then(|_| link.map_or(Ok(()), refuse_covered));
        if checked.is_err() || found.is_none() {
            card::discard(web.fs, &part);
        }
        checked.map(|()| found)
    }

    /// The most bytes to take, and what more would mean.
    fn room(&self, length: Option<u64>) -> io::Result<(u64, Failure)> {
        let size = length.unwrap_or(MOST_FILE_BYTES);
        if size > MOST_FILE_BYTES {
            return Err(Failure::ReplyTooLarge.io(io::ErrorKind::FileTooLarge));
        }
        let needed = size + FREE_RESERVE_BYTES;
        if undo::make_room(self.fs.as_ref(), &self.state, needed)? < needed {
            return Err(Failure::StorageFull.io(io::ErrorKind::StorageFull));
        }
        Ok((MOST_FILE_BYTES, Failure::ReplyTooLarge))
    }
}
