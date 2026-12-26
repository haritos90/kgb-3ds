//! One client connection: its requests and their bodies.

use std::io::{self, Read};
use std::net::{IpAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::framing::{self, Ahead, Endings, Framing, MAX_HEAD_BYTES};
use super::socket::{Progress, Tally, recv, send_all};
use super::{Method, Request};
use crate::failure::{Failure, Fault, Result};
use crate::net::waits::{CROWDED_HEAD_TIMEOUT, Deadline, REQUEST_HEAD_TIMEOUT, SMALL_BODY_TIMEOUT, STALL_TIMEOUT};
use crate::period::PICTURE_WAIT;
use crate::platform::{Io, System};
use crate::pump::Source;

/// Most body bytes read past before an answer; more closes.
const MAX_DRAINED_BYTES: u64 = 64 * 1024;
/// Read ahead while parsing heads and chunk sizes.
const INPUT_BYTES: usize = 8192;
/// Thrown-away reads use a buffer this large.
const SCRATCH_BYTES: usize = 4096;

/// A failed head read: too large, too slow, or other.
fn head_error(error: &io::Error, budget: usize) -> Fault {
    match error.kind() {
        _ if budget == 0 => Fault::from(Failure::HeadTooLarge),
        io::ErrorKind::TimedOut => Fault::from(Failure::RequestTimeout),
        _ => Fault::of_io(error),
    }
}

/// How long a connection waits on its client.
#[derive(Clone, Copy, Debug)]
pub struct Deadlines {
    /// For a request head.
    pub head: Duration,
    /// For a head while other connections wait.
    pub crowded_head: Duration,
    /// For a drained or XML body.
    pub small_body: Duration,
    /// Waiting a transfer may do per `STALL_BYTES` moved.
    pub stall: Duration,
    /// For a picture newer than a watching page's.
    pub picture_wait: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            head: REQUEST_HEAD_TIMEOUT,
            crowded_head: CROWDED_HEAD_TIMEOUT,
            small_body: SMALL_BODY_TIMEOUT,
            stall: STALL_TIMEOUT,
            picture_wait: PICTURE_WAIT,
        }
    }
}

/// What a wake on an idle connection found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// Bytes of a request.
    Request,
    /// Nothing yet.
    Nothing,
    /// The client closed or failed.
    Gone,
}

/// How a reply of unknown length reaches the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Streaming {
    Chunked,
    /// For HTTP/1.0: raw bytes, ended by the close.
    Unframed,
}

pub struct Connection {
    pub stream: Arc<TcpStream>,
    pub peer: IpAddr,
    pub(super) system: Arc<dyn System>,
    /// Reply bytes waiting to be sent.
    pub(super) out: Vec<u8>,
    /// Where the room for a chunk's size starts in `out`.
    pub(super) chunk_at: Option<usize>,
    /// The method being answered.
    pub(super) method: Method,
    /// How a reply of unknown length is framed.
    pub(super) streaming: Streaming,
    input: Box<[u8]>,
    position: usize,
    end: usize,
    /// When the bytes waited for must have come.
    deadline: Deadline,
    deadlines: Deadlines,
    /// How long the next head may take.
    head_timeout: Duration,
    /// The deadline of a small body being read.
    small_body_until: Option<Deadline>,
    framing: Framing,
    /// Kept between chunks, so reading their sizes allocates once.
    chunk_line: Vec<u8>,
    /// The client waits for `100 Continue` before its body.
    expects_continue: bool,
    pub closes: bool,
    pub has_responded: bool,
    /// Socket calls since the last request was logged.
    pub tally: Tally,
    /// Ends a transfer that moves too little.
    pub(super) progress: Progress,
    /// The buffers its listener took.
    buffers: (u32, u32),
    /// The pacing in force, read as each request begins.
    pub pace: Io,
    /// When the request's head arrived.
    pub began: Instant,
    /// Its method and path, for the debug log.
    pub label: String,
    /// Wi-Fi bars when it arrived.
    pub wifi_bars: u8,
}

const _: () = assert!(size_of::<Connection>() <= 640);

impl Connection {
    pub fn new(stream: Arc<TcpStream>, peer: IpAddr, system: Arc<dyn System>, deadlines: Deadlines) -> Self {
        let pace = system.io();
        Self {
            stream,
            peer,
            system,
            out: Vec::new(),
            chunk_at: None,
            method: Method::Other,
            streaming: Streaming::Chunked,
            input: vec![0; INPUT_BYTES].into_boxed_slice(),
            position: 0,
            end: 0,
            deadline: Deadline::now(),
            deadlines,
            head_timeout: deadlines.head,
            small_body_until: None,
            framing: Framing::Done,
            chunk_line: Vec::new(),
            expects_continue: false,
            closes: false,
            has_responded: false,
            tally: Tally::default(),
            progress: Progress::new(deadlines.stall),
            buffers: pace.buffers(),
            pace,
            began: Instant::now(),
            label: String::new(),
            wifi_bars: 0,
        }
    }

    /// As one of a listener that took `buffers`.
    pub fn over(self, buffers: (u32, u32)) -> Self {
        Self { buffers, pace: self.system.io_over(buffers), ..self }
    }

    pub fn has_buffered(&self) -> bool {
        self.position < self.end
    }

    /// Others wait for a worker: the next head must hurry.
    pub fn set_crowded(&mut self, is_crowded: bool) {
        self.head_timeout = if is_crowded { self.deadlines.crowded_head } else { self.deadlines.head };
    }

    /// How long a question waits for a newer picture.
    pub fn picture_wait(&self) -> Duration {
        self.deadlines.picture_wait
    }

    /// The reply must leave within `limit`, however it trickles.
    pub fn send_within(&mut self, limit: Duration) {
        self.progress = Progress::whole(limit);
    }

    /// Whether nothing is sent yet of a reply given `limit`.
    #[cfg(test)]
    pub(crate) fn must_send_within(&self, limit: Duration) -> bool {
        self.progress == Progress::whole(limit)
    }

    /// What the client sent already, read without waiting.
    pub fn arrival(&mut self) -> Arrival {
        if self.has_buffered() {
            return Arrival::Request;
        }
        self.deadline = Deadline::now();
        match self.ahead() {
            Ok(bytes) if !bytes.is_empty() => Arrival::Request,
            Err(error) if error.kind() == io::ErrorKind::TimedOut => Arrival::Nothing,
            _ => Arrival::Gone,
        }
    }

    /// Reads the next request's head.
    pub fn request(&mut self) -> Result<Request> {
        self.out.clear();
        self.chunk_at = None;
        self.framing = Framing::Done;
        self.method = Method::Other;
        self.expects_continue = false;
        self.has_responded = false;
        self.progress = Progress::new(self.deadlines.stall);
        self.pace = self.system.io_over(self.buffers);
        self.began = Instant::now();
        let request = Request::parse(self.read_head()?)?;
        self.label.clear();
        self.label.extend([request.method_name(), " ", request.path()]);
        self.wifi_bars = self.system.wifi_bars();
        self.framing = match (request.is_chunked, request.length) {
            (true, _) => Framing::Chunk { left: 0, owes_break: false },
            (false, Some(length)) if length > 0 => Framing::Length(length),
            (false, _) => Framing::Done,
        };
        self.expects_continue = request.header("expect").is_some() && request.has_body();
        self.closes = !request.is_keep_alive;
        self.method = request.method;
        self.streaming = if request.is_http10 { Streaming::Unframed } else { Streaming::Chunked };
        Ok(request)
    }

    /// The head's lines, each ending in `\n`.
    fn read_head(&mut self) -> Result<String> {
        self.deadline = Deadline::after(self.head_timeout);
        let mut budget = MAX_HEAD_BYTES;
        let mut head = Vec::new();
        loop {
            match framing::line(self, &mut budget, Endings::Strict, &mut head) {
                Ok(0) => break,
                Ok(_) => head.push(b'\n'),
                Err(error) => return Err(head_error(&error, budget)),
            }
        }
        String::from_utf8(head).map_err(|_| Fault::from(Failure::InvalidRequest))
    }

    /// Asks a waiting client for its body before reading.
    fn accept_body(&mut self) -> io::Result<()> {
        if self.expects_continue {
            let ready = b"HTTP/1.1 100 Continue\r\n\r\n";
            send_all(self.system.as_ref(), &self.pace, &self.stream, ready, &mut self.tally, &mut self.progress)?;
            self.expects_continue = false;
        }
        Ok(())
    }

    pub fn is_body_done(&self) -> bool {
        self.framing == Framing::Done
    }

    /// Reads past a short body; longer or slower ones close.
    pub(super) fn drain(&mut self) -> io::Result<()> {
        if matches!(self.framing, Framing::Length(left) if left > MAX_DRAINED_BYTES) {
            self.closes = true;
            return Ok(());
        }
        match self.read_small(MAX_DRAINED_BYTES, &mut |_| {}) {
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            read => read?,
        }
        self.closes |= !self.is_body_done();
        Ok(())
    }

    /// The body's first `most` bytes as text; the rest drains.
    pub fn body_text(&mut self, most: usize) -> io::Result<String> {
        let mut text = Vec::new();
        self.read_small(most as u64, &mut |piece| text.extend_from_slice(piece))?;
        self.drain()?;
        String::from_utf8(text).map_err(|_| Failure::InvalidRequest.io(io::ErrorKind::InvalidData))
    }

    /// Hands up to `most` body bytes to `keep`, within `small_body`.
    fn read_small(&mut self, most: u64, keep: &mut dyn FnMut(&[u8])) -> io::Result<()> {
        self.small_body_until = Some(Deadline::after(self.deadlines.small_body));
        let mut scratch = [0; SCRATCH_BYTES];
        let mut left = most;
        let read = loop {
            let limit = scratch.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            match self.read(&mut scratch[..limit]) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    keep(&scratch[..n]);
                    left -= n as u64;
                }
                Err(error) => break Err(error),
            }
        };
        self.small_body_until = None;
        read
    }

    /// When the next body bytes must have come.
    fn body_deadline(&self) -> Deadline {
        self.small_body_until.unwrap_or_else(|| Deadline::after(self.deadlines.stall))
    }

    /// Body bytes left in this chunk, or in the body.
    fn body_left(&self) -> Option<u64> {
        match self.framing {
            Framing::Length(left) | Framing::Chunk { left, .. } if left > 0 => Some(left),
            Framing::UntilClose => Some(u64::MAX),
            _ => None,
        }
    }

    /// A short read drained the socket; lets more arrive first.
    fn settle(&self, n: usize, limit: usize, left: u64) -> io::Result<usize> {
        if n == 0 {
            return Err(framing::cut_short());
        }
        let io = &self.pace;
        if io.read_pause_ms > 0 && io.pauses_short() && n < limit.min(io.read_max) && (n as u64) < left {
            std::thread::sleep(Duration::from_millis(u64::from(io.read_pause_ms)));
        }
        Ok(n)
    }

    /// Reads up to `left` body bytes, read-ahead first.
    fn read_body(&mut self, buffer: &mut [u8], left: u64) -> io::Result<usize> {
        let limit = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = if self.has_buffered() {
            let n = limit.min(self.end - self.position);
            buffer[..n].copy_from_slice(&self.input[self.position..self.position + n]);
            self.position += n;
            n
        } else {
            let deadline = self.body_deadline();
            let n = recv(
                self.system.as_ref(),
                &self.pace,
                &self.stream,
                &mut buffer[..limit],
                deadline,
                &mut self.tally,
                &mut self.progress,
            )?;
            self.settle(n, limit, left)?
        };
        self.framing = self.framing.after(n);
        Ok(n)
    }
}

impl Ahead for Connection {
    fn ahead(&mut self) -> io::Result<&[u8]> {
        if !self.has_buffered() {
            let (deadline, input) = (self.deadline, &mut self.input);
            let (system, pace) = (self.system.as_ref(), &self.pace);
            self.end = recv(system, pace, &self.stream, input, deadline, &mut self.tally, &mut self.progress)?;
            self.position = 0;
        }
        Ok(&self.input[self.position..self.end])
    }

    fn consume(&mut self, n: usize) {
        self.position += n;
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.pull(buffer)
    }
}

impl Source for Connection {
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.accept_body()?;
        loop {
            if let Framing::Chunk { left: 0, owes_break } = self.framing {
                self.deadline = self.body_deadline();
                let mut line = std::mem::take(&mut self.chunk_line);
                let next = framing::next_chunk(self, &mut line, owes_break, Endings::Strict);
                self.chunk_line = line;
                self.framing = next?;
                continue;
            }
            return match self.body_left() {
                Some(left) => self.read_body(buffer, left),
                None => Ok(0),
            };
        }
    }

    fn read_now(&mut self, buffer: &mut [u8]) -> io::Result<Option<usize>> {
        self.accept_body()?;
        // Buffered input and chunk framing take the waiting path.
        let left = match self.body_left() {
            Some(left) if !buffer.is_empty() && !self.has_buffered() => left,
            _ => return self.pull(buffer).map(Some),
        };
        let limit = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX)).min(self.pace.read_max.max(1));
        match (&*self.stream).read(&mut buffer[..limit]) {
            Ok(n) => {
                self.tally.read(Some(n));
                self.progress.note(Instant::now(), n);
                let n = self.settle(n, limit, left)?;
                self.framing = self.framing.after(n);
                Ok(Some(n))
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                self.tally.read(None);
                Ok(None)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn is_gone(&mut self) -> bool {
        !self.is_body_done() && self.arrival() == Arrival::Gone
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::net::Ipv4Addr;

    use super::*;
    use crate::host::HostSystem;
    use crate::http::Status;
    use crate::net::waits::Wake;
    use crate::platform::Sockets;
    use crate::tests::joined;
    use crate::tests::waiting::PATIENCE;

    /// A connection over loopback, and its client's end.
    fn connected() -> (Connection, TcpStream) {
        let (client, served) = joined();
        let peer = Ipv4Addr::LOCALHOST.into();
        (Connection::new(Arc::new(served), peer, Arc::new(HostSystem::default()), Deadlines::default()), client)
    }

    /// Waits until the client's bytes reached `connection`.
    fn heard(connection: &Connection) {
        let fd = std::os::fd::AsRawFd::as_raw_fd(&*connection.stream);
        assert!(HostSystem::default().readable(fd, Deadline::after(PATIENCE), Wake::Prompt).unwrap());
    }

    #[test]
    fn a_wake_reads_what_came_without_waiting() {
        let (mut connection, mut client) = connected();
        client.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        connection.request().unwrap();
        assert_eq!(connection.arrival(), Arrival::Nothing);
        client.write_all(b"GET /next HTTP/1.1\r\n").unwrap();
        heard(&connection);
        assert_eq!(connection.arrival(), Arrival::Request);
        let (mut connection, client) = connected();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        heard(&connection);
        assert_eq!(connection.arrival(), Arrival::Gone);
    }

    #[test]
    fn raw_bytes_are_refused_in_a_streamed_or_head_reply() {
        for (method, length) in [("GET", None), ("HEAD", Some(4))] {
            let (mut connection, mut client) = connected();
            client.write_all(format!("{method} / HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
            connection.request().unwrap();
            connection.head(Status::OK, &[], length).unwrap();
            assert_eq!(connection.write_raw(b"body").unwrap_err().kind(), io::ErrorKind::InvalidInput, "{method}");
        }
    }

    #[test]
    fn a_reply_held_to_a_limit_leaves_the_next_request_its_usual_stall() {
        let (mut connection, mut client) = connected();
        connection.send_within(Duration::from_secs(5));
        connection.head(Status::OK, &[], Some(0)).unwrap();
        assert_eq!(connection.progress, Progress::whole(Duration::from_secs(5)), "the head keeps the limit");
        client.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        connection.request().unwrap();
        // Reading the head moved bytes; the window is usual.
        let mut usual = connection.progress;
        usual.restart();
        assert_eq!(usual, Progress::new(STALL_TIMEOUT));
    }

    #[test]
    fn a_slow_head_is_a_timeout_and_a_long_one_too_large() {
        let slow = io::Error::new(io::ErrorKind::TimedOut, "read stalled");
        assert_eq!(head_error(&slow, 10).status(), 408);
        assert_eq!(head_error(&slow, 0).status(), 431);
        assert_eq!(head_error(&framing::cut_short(), 10).failure, Failure::ConnectionClosed);
    }
}
