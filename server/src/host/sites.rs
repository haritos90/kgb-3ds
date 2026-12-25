//! Made-up sites that answer links, as tests set them.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::homebrew::response::ask_link;
use crate::install::link::Address;
use crate::lock::LockExt;
use crate::net::waits::{Deadline, FETCH_TIMEOUT, Waited, Watch};
use crate::platform::{Answer, Rest, STATUS_OK, STATUS_PARTIAL, STATUS_PAST_END, Said};

/// How often a paused body looks for its go.
const PAUSE_POLL: Duration = Duration::from_millis(5);
/// A paused body goes on by itself after this.
const PAUSE_LIMIT: Duration = Duration::from_mins(10);
/// What a made-up site answers for an unknown link.
const NOT_FOUND: u32 = 404;
/// A handshake that never ends sooner than its watch.
const HANDSHAKE_BYTES: usize = 1 << 20;
/// The first byte of every TLS handshake record.
const HANDSHAKE_RECORD: u8 = 0x16;

/// What a made-up site answers for one link.
#[derive(Clone, Debug)]
pub enum Site {
    /// A redirect to this address.
    Moved(String),
    /// A body and its stated length; fewer bytes end early.
    Body { bytes: Vec<u8>, length: Option<u64> },
    /// A body that stops after `at` bytes until `go`.
    Paused { bytes: Vec<u8>, at: usize, go: Arc<AtomicBool> },
    /// An answer sent one byte each `every`, then cut.
    Dripped { wire: Vec<u8>, every: Duration },
    /// A TLS handshake one byte each `every`, never done.
    Handshake { every: Duration },
    /// A file as a web server serves it, ranges included.
    File(Served),
    /// Answers in turn; the last repeats past the end.
    Steps(Vec<Site>),
}

/// A file a made-up web server serves.
#[derive(Clone, Debug, Default)]
pub struct Served {
    pub bytes: Vec<u8>,
    /// Lines each answer's head carries, such as `ETag: "v1"`.
    pub head: Vec<String>,
    /// Answers a `Range` with the rest.
    pub ranges: bool,
    /// Sends the rest even when `If-Range` names another file.
    pub ignores_if_range: bool,
    /// Body bytes each answer sends before it drops, in turn.
    pub cuts: Vec<usize>,
    /// Answers this many first asks "busy", status 503.
    pub busy: usize,
}

impl Served {
    /// Whether `If-Range` names what this file's head says.
    fn is_current(&self, validator: &str) -> bool {
        let said = |name: &str| self.head.iter().find_map(|line| line.strip_prefix(name)).map(str::trim);
        self.ignores_if_range || [said("ETag:"), said("Last-Modified:")].contains(&Some(validator))
    }

    /// The `n`th answer to `rest`, head and body, as sent.
    fn wire(&self, rest: Option<&Rest>, n: usize) -> Vec<u8> {
        if n < self.busy {
            return b"HTTP/1.1 503 \r\nContent-Length: 0\r\n\r\n".to_vec();
        }
        let size = self.bytes.len();
        let from = rest.filter(|rest| self.ranges && self.is_current(&rest.validator)).map(|rest| rest.from);
        let (status, mut lines, body) = match from.and_then(|from| usize::try_from(from).ok()) {
            Some(from) if from >= size => (STATUS_PAST_END, vec![format!("Content-Range: bytes */{size}")], &[][..]),
            Some(from) => {
                let range = format!("Content-Range: bytes {from}-{}/{size}", size - 1);
                (STATUS_PARTIAL, vec![range], &self.bytes[from..])
            }
            None => (STATUS_OK, Vec::new(), &self.bytes[..]),
        };
        lines.push(format!("Content-Length: {}", body.len()));
        lines.extend(self.head.iter().cloned());
        let cut = self.cuts.get(n).copied().unwrap_or(usize::MAX).min(body.len());
        // A reason phrase may be empty.
        let head = format!("HTTP/1.1 {status} \r\n{}\r\n\r\n", lines.join("\r\n"));
        [head.as_bytes(), &body[..cut]].concat()
    }
}

/// A whole answer as sent, cut where it drops.
struct Wire {
    bytes: Vec<u8>,
    at: usize,
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = buffer.len().min(self.bytes.len() - self.at);
        buffer[..n].copy_from_slice(&self.bytes[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Write for Wire {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Links and their answers; every asked link is noted.
#[derive(Default)]
pub struct Sites {
    answers: Mutex<HashMap<String, Site>>,
    asked: Mutex<Vec<String>>,
    /// The rest each asked hop wanted, if any.
    rests: Mutex<Vec<Option<Rest>>>,
    /// Answers each link gave since it was served.
    answered: Mutex<HashMap<String, usize>>,
    /// When each hop was asked, and its head's deadline.
    heads: Mutex<Vec<(Instant, Deadline)>>,
    /// Whether each asked hop must keep a pace.
    paced: Mutex<Vec<bool>>,
}

/// A read ended by a cancel or a passed deadline.
fn ended(waited: Waited) -> io::Result<()> {
    FetchError::gave_up(waited).map_or(Ok(()), |error| Err(io::Error::other(error)))
}

/// A body read as a site sends it.
struct Sent<'w> {
    bytes: Vec<u8>,
    at: usize,
    length: Option<u64>,
    pause: Option<(usize, Arc<AtomicBool>)>,
    watch: &'w Watch<'w>,
}

impl Read for Sent<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some((pause, go)) = &self.pause
            && self.at == *pause
        {
            let waited = self.watch.wait(Deadline::after(PAUSE_LIMIT), |slice| {
                std::thread::sleep(PAUSE_POLL.min(slice.left()));
                Ok(go.load(Ordering::Acquire))
            })?;
            // A pause that outlasts its limit goes on.
            if waited == Waited::Cancelled {
                ended(waited)?;
            }
            self.pause = None;
        }
        let end = self.pause.as_ref().map_or(self.bytes.len(), |(pause, _)| *pause);
        let n = buffer.len().min(end - self.at);
        if n == 0 && self.length.is_some_and(|length| length > self.at as u64) {
            return Err(Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof));
        }
        buffer[..n].copy_from_slice(&self.bytes[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// Bytes singly, as a slow site sends them.
struct Drip<'w> {
    wire: Vec<u8>,
    at: usize,
    every: Duration,
    watch: &'w Watch<'w>,
}

impl Read for Drip<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(first) = buffer.first_mut() else { return Ok(0) };
        let Some(byte) = self.wire.get(self.at) else {
            return Err(Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof));
        };
        let due = Deadline::after(self.every);
        // The console's socket waits so, in slices.
        ended(self.watch.wait(Deadline::after(FETCH_TIMEOUT), |slice| {
            std::thread::sleep(slice.min(due).left());
            Ok(due.is_past())
        })?)?;
        *first = *byte;
        self.watch.moved(1);
        self.at += 1;
        Ok(1)
    }
}

impl Write for Drip<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sites {
    /// Answers `link` with `site` from now on.
    pub fn serve(&self, link: &str, site: Site) {
        self.answers.locked().insert(link.into(), site);
        self.answered.locked().remove(link);
    }

    /// The rest each hop asked since the last look.
    pub fn rests(&self) -> Vec<Option<Rest>> {
        std::mem::take(&mut *self.rests.locked())
    }

    /// Every link asked so far, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.locked().clone()
    }

    /// When each hop was asked, and its head's deadline.
    pub fn heads(&self) -> Vec<(Instant, Deadline)> {
        self.heads.locked().clone()
    }

    /// Whether each asked hop had to keep a pace.
    pub fn paced(&self) -> Vec<bool> {
        self.paced.locked().clone()
    }

    pub(super) fn get(
        &self,
        link: &str,
        rest: Option<&Rest>,
        watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        self.asked.locked().push(link.into());
        self.rests.locked().push(rest.cloned());
        let n = {
            let mut answered = self.answered.locked();
            let count = answered.entry(link.into()).or_default();
            *count += 1;
            *count - 1
        };
        self.paced.locked().push(watch.is_paced());
        self.heads.locked().extend(watch.head().map(|head| (Instant::now(), head)));
        let site = match self.answers.locked().get(link).cloned() {
            Some(Site::Steps(steps)) => steps.get(n).or_else(|| steps.last()).cloned(),
            other => other,
        };
        let host = Address::parse(link).map_or_default(|address| address.host);
        let (bytes, length, pause) = match site {
            None | Some(Site::Steps(_)) => return Err(io::Error::other(FetchError::Status(NOT_FOUND, Some(host)))),
            Some(Site::Moved(location)) => return take(Answer::Moved(location)),
            Some(Site::Body { bytes, length }) => (bytes, length, None),
            Some(Site::Paused { bytes, at, go }) => {
                let length = Some(bytes.len() as u64);
                (bytes, length, Some((at, go)))
            }
            Some(Site::Dripped { wire, every }) => {
                let drip = Drip { wire, at: 0, every, watch };
                return ask_link(drip, &host, &format!("GET {link} HTTP/1.1\r\n\r\n"), watch, take)
                    .map_err(io::Error::other)?;
            }
            Some(Site::File(served)) => {
                let wire = Wire { bytes: served.wire(rest, n), at: 0 };
                return ask_link(wire, &host, &format!("GET {link} HTTP/1.1\r\n\r\n"), watch, take)
                    .map_err(io::Error::other)?;
            }
            Some(Site::Handshake { every }) => {
                let mut drip = Drip { wire: vec![HANDSHAKE_RECORD; HANDSHAKE_BYTES], at: 0, every, watch };
                io::copy(&mut drip, &mut io::sink())?;
                return Err(io::Error::other(FetchError::Refused));
            }
        };
        watch.head_read();
        let mut sent = Sent { bytes, at: 0, length, pause, watch };
        let said = Said { status: 200, ..Said::default() };
        take(Answer::Body { length, body: &mut sent, said })
    }
}
