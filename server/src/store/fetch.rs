//! Checked downloads for a script's steps.

use std::io::{self, Read};
use std::sync::Arc;

use super::bounds::{SLOW_BYTES, SLOW_TIMEOUT};
use super::words::named;
use crate::archive::members::Load;
use crate::card::{FAT_FILE_MAX_BYTES, discard};
use crate::failure::{Failure, Fault, Result};
use crate::files::FREE_RESERVE_BYTES;
use crate::homebrew::fetch::FetchError;
use crate::install::link::{Address, Incoming, Own, carried, logged};
use crate::net::waits::{LINK_HEAD_TIMEOUT, Watch};
use crate::platform::{Answer, Fs, STATUS_OK, Said, System, Trust};
use crate::pump::{self, Sink};
use crate::state::{State, Transfer};
use crate::undo::Room;

/// GitHub's downloads take one or two.
const MOST_REDIRECTS: usize = 5;
/// The longest address a site may send on to.
const MOST_HOP_BYTES: usize = 4096;

/// What a download works with.
#[derive(Clone, Copy)]
pub struct Web<'a> {
    pub system: &'a dyn System,
    pub fs: &'a dyn Fs,
    pub state: &'a State,
    pub transfer: &'a Arc<Transfer>,
    pub load: &'a Load,
}

/// A body whose bytes get their room as they arrive.
struct Arriving<'a> {
    body: &'a mut dyn Read,
    room: Room<'a>,
}

impl Read for Arriving<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.body.read(buffer)?;
        self.room.take(read as u64)?;
        Ok(read)
    }
}

/// Takes a body and its stated length.
type Take<'a> = &'a mut dyn FnMut(Option<u64>, &mut dyn Read) -> io::Result<u64>;

/// What a failed request means to a person.
pub fn fault(error: io::Error) -> Fault {
    carried(error).into()
}

/// Whether the body is the whole file, as it is.
fn is_whole(said: &Said) -> bool {
    said.status == STATUS_OK && said.encoding.as_deref().is_none_or(|coding| coding.eq_ignore_ascii_case("identity"))
}

/// `url`, if a checked download may go there.
fn allowed(url: &str, hop: usize, own: &Own) -> io::Result<Address> {
    let refused = |failure: Failure| failure.io_with(io::ErrorKind::InvalidData, named(&logged(url)));
    if url.len() > MOST_HOP_BYTES {
        return Err(refused(Failure::LinkTooLong));
    }
    let address = Address::parse(url).map_err(refused)?;
    if address.is_console(own) {
        return Err(refused(Failure::LinkToConsole));
    }
    match address.is_secure {
        true => Ok(address),
        false if hop == 0 => Err(refused(Failure::NotEncrypted)),
        false => Err(refused(Failure::InsecureRedirect)),
    }
}

impl Web<'_> {
    /// GETs `link`, following redirects; `take` gets the one body.
    pub fn get(&self, link: &str, take: Take<'_>) -> io::Result<u64> {
        let stop = || self.transfer.is_cancelled();
        let own = Own { ip: self.system.cached_ip(), name: None };
        let mut url = link.to_string();
        for hop in 0..=MOST_REDIRECTS {
            pump::stop_if_cancelled(self.transfer)?;
            let address = allowed(&url, hop, &own)?;
            let watch = Watch::new(&stop, LINK_HEAD_TIMEOUT).paced(SLOW_TIMEOUT, SLOW_BYTES);
            let (mut moved, mut taken) = (None, None);
            let asked = self.system.link(&url, Trust::Public, None, &watch, &mut |answer| {
                match answer {
                    Answer::Moved(location) => moved = Some(location),
                    Answer::Body { length, body, said } if is_whole(&said) => taken = Some(take(length, body)),
                    Answer::Body { .. } => taken = Some(Err(Failure::InvalidReply.invalid())),
                }
                Ok(0)
            });
            if let Some(taken) = taken {
                return taken;
            }
            asked?;
            url = address.follow(&moved.ok_or_else(|| Failure::InvalidReply.invalid())?);
        }
        Err(Failure::TooManyRedirects.io(io::ErrorKind::InvalidData))
    }

    /// Downloads `link` to `path`; a failure leaves no file.
    pub fn download(&self, link: &str, path: &str) -> Result<()> {
        let got = self.get(link, &mut |length, body| {
            let size = length.unwrap_or(0);
            if size > FAT_FILE_MAX_BYTES {
                return Err(Failure::FatLimit.io(io::ErrorKind::FileTooLarge));
            }
            self.load.take_bytes(size)?;
            let room = Room::plan(self.fs, self.state, size, FREE_RESERVE_BYTES)?;
            let sized = length.filter(|_| room.is_free());
            let most = match length {
                None if self.load.bytes_left() < room.left() => (self.load.bytes_left(), Failure::ScriptBytes),
                length => (length.unwrap_or(room.left()), Failure::StorageFull),
            };
            self.transfer.add_total(size);
            let mut body = Arriving { body, room };
            let mut incoming = Incoming::new(&mut body, self.transfer.clone(), length);
            incoming.most = Some(most);
            let sink = Sink::File(self.fs.create(path, sized)?);
            let (written, sink) = pump::upload(self.system, Some(self.state), self.transfer, &mut incoming, sink);
            // The file closes before a failure removes it.
            let ended = match written {
                Ok(written) => sink.finish().map(|()| written),
                Err(error) => {
                    sink.cancel();
                    Err(error)
                }
            };
            // What no head stated is counted as it came.
            let counted = ended
                .and_then(|written| self.load.take_bytes(if length.is_none() { written } else { 0 }).map(|()| written));
            counted.inspect_err(|_| discard(self.fs, path))
        });
        match got.map_err(fault)? {
            0 => {
                discard(self.fs, path);
                Err(Failure::InvalidReply.into())
            }
            _ => Ok(()),
        }
    }
}

/// Whether `error` is a site's answer with one of `statuses`.
pub fn is_status(error: &io::Error, statuses: &[u32]) -> bool {
    matches!(FetchError::of_io(error), FetchError::Status(status, _) if statuses.contains(&status))
}
