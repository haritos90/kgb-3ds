//! Links: fetched and installed as FBI's remote install does.

use std::io::{self, Read};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::crowd::Crowd;
use super::run::Ended;
use super::saves::Left;
use super::{Installer, Job, Origin};
use crate::failure::{Failure, Fault, Result};
use crate::homebrew::fetch::FetchError;
use crate::lock::LockExt;
use crate::platform::{Fs, Package};
use crate::pump::{self, Source};
use crate::state::{Note, State, Transfer, Versions};
use crate::storage::LAST_LINKS_FILE;
use crate::{card, card::dirs};

mod address;
mod fetch;
mod going;
mod part;
mod proof;
mod record;
mod shown;
mod start;
mod unfinished;

pub use address::{Address, Own, is_console_ip};
pub use shown::{asked_site, last_part, logged, shown_file, shown_host, shown_site};
pub use unfinished::read_unfinished;

/// FBI's `INSTALL_URLS_MAX`.
pub const MOST_LINKS: usize = 128;
/// FBI's `DOWNLOAD_URL_MAX`, less its ending zero.
pub const MOST_LINK_BYTES: usize = 1023;
/// Room for the most links at their longest.
pub const MOST_LINKS_BODY: usize = MOST_LINKS * (MOST_LINK_BYTES + 1);
/// FBI's client fails at the 32nd redirect.
pub const MOST_REDIRECTS: usize = 31;
/// Far more than any ticket; a length-less body stops there.
const MOST_TICKET_BYTES: u64 = 1024 * 1024;
/// What a line without a scheme is taken to mean.
const BARE_SCHEME: &str = "http://";

/// The bytes that tell a body's kind.
const MAGIC_BYTES: usize = 4;
/// A ticket's signature types: `00 01 00 00` to `05`.
const SIGNATURE_TYPES: u8 = 6;
const PROGRAM: &str = "3dsx";
const ICON: &str = "smdh";

/// One link of a request, and why it was refused.
#[derive(Clone, Debug)]
pub struct Verdict {
    pub link: String,
    pub refused: Option<Fault>,
}

/// What a body's first bytes say it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Package(Package),
    /// A homebrew file, by its extension.
    Homebrew(&'static str),
}

fn content(head: &[u8]) -> Option<Content> {
    match head {
        [0x20, 0x20, ..] => Some(Content::Package(Package::Cia)),
        [0, 1, 0, kind] if *kind < SIGNATURE_TYPES => Some(Content::Package(Package::Ticket)),
        b"3DSX" => Some(Content::Homebrew(PROGRAM)),
        b"SMDH" => Some(Content::Homebrew(ICON)),
        _ => None,
    }
}

/// Checks each line of `text` as a link; blanks skipped.
#[optimize(size)]
pub fn check(text: &str, own: &Own) -> Result<Vec<Verdict>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return Err(Failure::MissingLink.into());
    }
    if lines.len() > MOST_LINKS {
        return Err(Failure::TooManyLinks.into());
    }
    let verdict = |line: &str| {
        let link = if address::scheme_of(line).is_some() { line.to_string() } else { format!("{BARE_SCHEME}{line}") };
        let refused = if link.len() > MOST_LINK_BYTES {
            Some(Failure::LinkTooLong)
        } else {
            match Address::parse(&link) {
                Ok(address) if address.is_console(own) => Some(Failure::LinkToConsole),
                Ok(_) => None,
                Err(failure) => Some(failure),
            }
        };
        Verdict { link, refused: refused.map(Fault::from) }
    };
    Ok(lines.into_iter().map(verdict).collect())
}

/// A fetcher's error as the failure it stands for.
pub(crate) fn carried(error: io::Error) -> io::Error {
    let Some(fetch) = error.get_ref().and_then(|inner| inner.downcast_ref::<FetchError>()) else { return error };
    let fault = fetch.fault();
    match fault.detail {
        Some(detail) => fault.failure.io_with(error.kind(), detail),
        None => fault.failure.io(error.kind()),
    }
}

/// A link's body: counted, bounded, stopped by a cancel.
pub(crate) struct Incoming<'a> {
    body: &'a mut dyn Read,
    transfer: Arc<Transfer>,
    read: u64,
    /// Where the body ends, from its length or its header.
    ends_at: Option<u64>,
    /// The most it may hold, and the failure past that.
    pub(crate) most: Option<(u64, Failure)>,
    /// The network failed it or cut it short.
    dropped: bool,
}

impl<'a> Incoming<'a> {
    pub(crate) fn new(body: &'a mut dyn Read, transfer: Arc<Transfer>, ends_at: Option<u64>) -> Incoming<'a> {
        Incoming { body, transfer, read: 0, ends_at, most: None, dropped: false }
    }
}

impl Read for Incoming<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.pull(buffer)
    }
}

impl Source for Incoming<'_> {
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        pump::stop_if_cancelled(&self.transfer)?;
        let left = self.ends_at.map_or(u64::MAX, |end| end.saturating_sub(self.read));
        // One byte past the most tells a longer body.
        let room = self.most.map_or(u64::MAX, |(most, _)| most.saturating_sub(self.read).saturating_add(1));
        let wanted = buffer.len().min(usize::try_from(left.min(room)).unwrap_or(usize::MAX));
        if wanted == 0 {
            return Ok(0);
        }
        let read = self.body.read(&mut buffer[..wanted]).map_err(carried);
        self.dropped |= read.is_err();
        let n = read?;
        if n == 0 && self.ends_at.is_some() {
            self.dropped = true;
            return Err(Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof));
        }
        self.read += n as u64;
        match self.most {
            Some((most, over)) if self.read > most => Err(over.io(io::ErrorKind::FileTooLarge)),
            _ => Ok(n),
        }
    }
}

impl Source for io::Chain<&[u8], &mut Incoming<'_>> {
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read(buffer)
    }
}

/// A link's name as its rows show it.
fn job_name(link: &str) -> String {
    shown_file(link).or_else(|| shown_site(link)).unwrap_or_default()
}

/// The links the last accepted request kept, if any.
fn last_links(fs: &dyn Fs) -> Option<String> {
    let bytes = card::read_kept(fs, LAST_LINKS_FILE, MOST_LINKS_BODY as u64).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    (!text.trim().is_empty()).then_some(text)
}

/// Reads `LAST_LINKS_FILE` and updates the cached copy in `state`.
pub fn read_last_links(fs: &dyn Fs, state: &State) -> Option<String> {
    let found = last_links(fs);
    state.set_last_links(found.clone());
    found
}

/// Reads until `buffer` is full or the body ends.
fn read_head(reader: &mut dyn Source, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match reader.pull(&mut buffer[length..])? {
            0 => break,
            n => length += n,
        }
    }
    Ok(length)
}

impl Installer {
    /// The address and Bonjour name no link may name.
    fn own(&self) -> Own {
        Own { ip: self.system.cached_ip(), name: self.bonjour.locked().clone() }
    }

    /// Where the server keeps the Bonjour name it answers to.
    pub fn bonjour(&self) -> Arc<Mutex<Option<String>>> {
        self.bonjour.clone()
    }

    /// Checks `text`'s links against this console; queues nothing.
    pub fn check_links(&self, text: &str) -> Result<Vec<Verdict>> {
        check(text, &self.own())
    }

    /// Queues and keeps `text`'s passing links, all or none.
    #[optimize(size)]
    pub fn install_links(&self, text: &str) -> Result<Vec<Verdict>> {
        let verdicts = self.check_links(text)?;
        let passed: Vec<&str> =
            verdicts.iter().filter(|verdict| verdict.refused.is_none()).map(|verdict| verdict.link.as_str()).collect();
        let Some(first) = passed.first() else { return Ok(verdicts) };
        self.enqueue_links(&passed)?;
        self.state.log(match passed.len() - 1 {
            0 => Note::install_queued(logged(first).as_ref()),
            more => Note::links_queued(logged(first).as_ref(), more as u64),
        });
        let kept = format!("{}\n", passed.join("\n"));
        self.state.set_last_links(Some(kept.clone()));
        // A job's relinking never reads the file mid-swap.
        let _owned = self.downloads.locked();
        let written = card::ensure_dirs(self.fs.as_ref(), dirs::APP)
            .and_then(|()| card::write_whole(self.fs.as_ref(), LAST_LINKS_FILE, kept.as_bytes()));
        self.state.log_err(written, |cause| Note::create_failed(LAST_LINKS_FILE, cause));
        self.relink_unfinished_with(&kept);
        Ok(verdicts)
    }

    /// Refuses `count` more links when closing or past the bound.
    fn can_push_links(&self, queue: &super::slot::Queue, count: usize) -> Result<()> {
        if self.is_closing() {
            return Err(Fault::closing());
        }
        if queue.links() + count > MOST_LINKS {
            return Err(Failure::LinksWaiting.into());
        }
        Ok(())
    }

    /// Pushes `links` onto `queue`, enforcing closing and queue bounds.
    fn push_links(&self, queue: &mut super::slot::Queue, links: &[&str]) -> Result<()> {
        self.can_push_links(queue, links.len())?;
        let crowd = Crowd::of(links.len());
        for link in links {
            let name = job_name(link);
            let active = self.state.begin_queued(&name, 0);
            let (path, origin, release, crowd) = ((*link).to_string(), Origin::Link, None, crowd.clone());
            queue.jobs.push_back(Job { path, name, origin, active, release, crowd, errand: None });
        }
        Ok(())
    }

    /// Queues `links` together, unless waiting ones would pass the bound.
    fn enqueue_links(&self, links: &[&str]) -> Result<()> {
        self.wake_worker()?;
        let mut queue = self.queue.locked();
        self.push_links(&mut queue, links)?;
        self.wake.notify_all();
        Ok(())
    }

    /// The links the last accepted request kept, if any.
    pub fn last_links(&self) -> Option<String> {
        read_last_links(self.fs.as_ref(), &self.state)
    }

    /// Fetches a queued link, installs what it holds, records it.
    pub(super) fn work_link(&self, job: Job) {
        let started = Instant::now();
        let Job { path, name, active: queued, crowd, .. } = job;
        // Fetching is the install's first step, listed as running.
        let mut running = self.state.begin_install(None, &name, 0, Versions::default());
        let waited = queued.transfer.clone();
        drop(queued);
        let id = part::id_of(&path);
        // Cancelled while it waited: a kept download stays.
        let mut left = Left::default();
        let result = if waited.is_cancelled() {
            running.transfer.cancel();
            Err(Fault::cancelled())
        } else {
            let attempt = fetch::Try { link: &path, bare: shown::bare(&path), name: &name, id: &id };
            self.fetch_link(&attempt, &mut running, &mut left)
        };
        self.relist(&id, Some(&path));
        let transfer = &running.transfer;
        let size = transfer.total().max(transfer.done());
        let ended = Ended { name: &name, size, versions: transfer.versions(), took: started.elapsed(), result, left };
        self.record_ended(ended, &crowd);
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
