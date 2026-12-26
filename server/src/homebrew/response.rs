//! An HTTP/1.1 GET over a byte stream, read on arrival.

use std::io::{self, Read, Write};

use super::fetch::FetchError;
use crate::failure::Failure;
use crate::http::framing::{self, Ahead, Endings, Framing, MAX_HEAD_BYTES, cut_short, number};
use crate::install::link::shown_host;
use crate::net::waits::Watch;
use crate::platform::{Answer, STATUS_PARTIAL, STATUS_PAST_END, Said};

/// Bytes read from the stream ahead of the parser.
const INPUT_BYTES: usize = 4096;
/// The port an `https` address means unless it names one.
const HTTPS_PORT: u16 = 443;
/// Interim statuses, skipped for the final one.
const INFORMATIONAL: std::ops::Range<u16> = 100..200;
pub use crate::platform::STATUS_OK;
/// Redirects a client follows.
pub const MOVED: [u16; 5] = [301, 302, 303, 307, 308];

/// Where an `https` address points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    /// From the first `/`, query included.
    pub path: String,
}

impl Target {
    /// None unless `url` reads `https://host[:port][/path]`.
    pub fn parse(url: &str) -> Option<Target> {
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("https") || url.bytes().any(|byte| byte.is_ascii_control() || byte == b' ') {
            return None;
        }
        let rest = rest.split('#').next().unwrap_or(rest);
        let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (authority, HTTPS_PORT),
        };
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        (!host.is_empty() && !host.contains('@')).then(|| Target { host: host.into(), port, path })
    }

    /// The GET request; the site closes the stream after answering.
    pub fn request(&self, agent: &str) -> String {
        let host = match self.port {
            HTTPS_PORT => self.host.clone(),
            port => format!("{}:{port}", self.host),
        };
        format!("GET {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {agent}\r\nConnection: close\r\n\r\n", self.path)
    }
}

/// A stream with bytes read ahead of the parser.
struct Input<R> {
    source: R,
    buffer: Box<[u8]>,
    start: usize,
    end: usize,
}

impl<R: Read> Input<R> {
    fn new(source: R) -> Input<R> {
        Input { source, buffer: vec![0; INPUT_BYTES].into_boxed_slice(), start: 0, end: 0 }
    }

    /// One line without its ending, lossily decoded.
    fn line(&mut self, budget: &mut usize) -> io::Result<String> {
        let mut text = Vec::new();
        framing::line(self, budget, Endings::Lenient, &mut text)?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// Read-ahead bytes first, then the stream's.
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let ahead = self.ahead()?;
        let n = ahead.len().min(buffer.len());
        buffer[..n].copy_from_slice(&ahead[..n]);
        self.start += n;
        Ok(n)
    }
}

impl<R: Read> Ahead for Input<R> {
    fn ahead(&mut self) -> io::Result<&[u8]> {
        if self.start == self.end {
            self.end = loop {
                match self.source.read(&mut self.buffer) {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    read => break read?,
                }
            };
            self.start = 0;
        }
        Ok(&self.buffer[self.start..self.end])
    }

    fn consume(&mut self, n: usize) {
        self.start += n;
    }
}

/// A status line and its headers.
struct Head {
    status: u16,
    location: Option<String>,
    framing: Framing,
    said: Said,
}

/// Keeps a header's first value; a differing repeat is doubt.
fn note(field: &mut Option<String>, value: &str, is_doubled: &mut bool) {
    match field {
        Some(before) => *is_doubled |= before != value,
        None => *field = Some(value.to_string()),
    }
}

/// Notes `name` in `said` when it tells a body's identity.
fn note_said(said: &mut Said, name: &str, value: &str) {
    let field = match name.to_ascii_lowercase().as_str() {
        "etag" => &mut said.tag,
        "last-modified" => &mut said.modified,
        "date" => &mut said.date,
        "content-range" => &mut said.range,
        "content-encoding" => &mut said.encoding,
        _ => return,
    };
    note(field, value, &mut said.is_doubled);
}

/// What in a reply's head does not parse.
#[derive(Clone, Copy, Debug)]
enum HeadPart {
    StatusLine,
    Header,
    Length,
    TwoLengths,
    Coding,
}

fn unreadable(part: HeadPart) -> io::Error {
    Failure::InvalidReply.io_with(io::ErrorKind::InvalidData, format!("{part:?}"))
}

/// The status in `HTTP/1.1 200 OK`.
fn status(line: &str) -> Option<u16> {
    let (version, rest) = line.split_once(' ')?;
    let code = rest.split(' ').next()?;
    let is_known = matches!(version, "HTTP/1.0" | "HTTP/1.1") && code.len() == 3;
    number(code.as_bytes(), 10).filter(|_| is_known).and_then(|code| u16::try_from(code).ok())
}

impl Head {
    fn read(input: &mut Input<impl Read>, budget: &mut usize) -> io::Result<Head> {
        let status = status(&input.line(budget)?).ok_or_else(|| unreadable(HeadPart::StatusLine))?;
        let (mut location, mut length, mut is_chunked) = (None, None, false);
        let mut said = Said { status, ..Said::default() };
        loop {
            let line = input.line(budget)?;
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').ok_or_else(|| unreadable(HeadPart::Header))?;
            let value = value.trim();
            note_said(&mut said, name, value);
            if name.eq_ignore_ascii_case("location") {
                location = Some(value.to_string());
            } else if name.eq_ignore_ascii_case("content-length") {
                let size = number(value.as_bytes(), 10).ok_or_else(|| unreadable(HeadPart::Length))?;
                if length.is_some_and(|before| before != size) {
                    return Err(unreadable(HeadPart::TwoLengths));
                }
                length = Some(size);
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                is_chunked = value.eq_ignore_ascii_case("chunked");
                if !is_chunked {
                    return Err(unreadable(HeadPart::Coding));
                }
            }
        }
        let framing = match (is_chunked, length) {
            (true, _) => Framing::Chunk { left: 0, owes_break: false },
            (false, Some(0)) => Framing::Done,
            (false, Some(size)) => Framing::Length(size),
            (false, None) => Framing::UntilClose,
        };
        Ok(Head { status, location, framing, said })
    }
}

/// A response with its body still to read.
pub struct Response<R> {
    pub status: u16,
    pub location: Option<String>,
    /// The body's stated length; none when chunked or open-ended.
    pub length: Option<u64>,
    pub body: Body<R>,
    pub said: Said,
}

impl<R: Read> Response<R> {
    /// Reads up to the body, skipping interim responses.
    pub fn read(source: R) -> io::Result<Response<R>> {
        let mut input = Input::new(source);
        let mut budget = MAX_HEAD_BYTES;
        let head = loop {
            let head = Head::read(&mut input, &mut budget)?;
            if !INFORMATIONAL.contains(&head.status) {
                break head;
            }
        };
        let length = match head.framing {
            Framing::Done => Some(0),
            Framing::Length(size) => Some(size),
            Framing::Chunk { .. } | Framing::UntilClose => None,
        };
        let body = Body { input, framing: head.framing };
        Ok(Response { status: head.status, location: head.location, length, body, said: head.said })
    }
}

/// A body as it arrives, its framing removed.
pub struct Body<R> {
    input: Input<R>,
    framing: Framing,
}

impl<R: Read> Body<R> {
    /// Up to `left` bytes; an early end is a cut.
    fn counted(&mut self, buffer: &mut [u8], left: u64) -> io::Result<usize> {
        let most = usize::try_from(left).unwrap_or(usize::MAX).min(buffer.len());
        match self.input.read(&mut buffer[..most])? {
            0 => Err(cut_short()),
            n => Ok(n),
        }
    }
}

impl<R: Read> Read for Body<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            match self.framing {
                Framing::Done => return Ok(0),
                Framing::UntilClose => return self.input.read(buffer),
                Framing::Chunk { left: 0, owes_break } => {
                    self.framing = framing::next_chunk(&mut self.input, &mut Vec::new(), owes_break, Endings::Lenient)?;
                }
                Framing::Length(left) | Framing::Chunk { left, .. } => {
                    let n = self.counted(buffer, left)?;
                    self.framing = self.framing.after(n);
                    return Ok(n);
                }
            }
        }
    }
}

/// A body, whatever its stream, behind one `Read` table.
pub(crate) struct Arriving<'a>(pub(crate) &'a mut dyn FnMut(&mut [u8]) -> io::Result<usize>);

impl Read for Arriving<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (self.0)(buffer)
    }
}

/// A stream that its watch may end.
pub struct Watched<'a, S> {
    stream: S,
    watch: &'a Watch<'a>,
}

impl<S: Read> Read for Watched<'_, S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if let Some(ended) = FetchError::gave_up(self.watch.check()) {
            return Err(io::Error::other(ended));
        }
        let n = self.stream.read(buffer)?;
        self.watch.moved(n);
        Ok(n)
    }
}

/// Sends `request` over `stream`; the answer with its body unread.
pub fn ask<'w, S: Read + Write>(
    mut stream: S,
    request: &str,
    watch: &'w Watch<'w>,
) -> Result<Response<Watched<'w, S>>, FetchError> {
    let sent = stream.write_all(request.as_bytes()).and_then(|()| stream.flush());
    sent.and_then(|()| Response::read(Watched { stream, watch })).map_err(|error| FetchError::of_io(&error))
}

/// Sends `request` for `link` over `stream`; `take` gets the answer.
pub fn ask_link(
    stream: impl Read + Write,
    link: &str,
    request: &str,
    watch: &Watch<'_>,
    take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
) -> Result<io::Result<u64>, FetchError> {
    let Response { status, location, length, mut body, said } = ask(stream, request, watch)?;
    watch.head_read();
    match status {
        // The link's job judges a part answer against its ask.
        STATUS_OK | STATUS_PARTIAL | STATUS_PAST_END => {
            Ok(take(Answer::Body { length, body: &mut Arriving(&mut |buffer| body.read(buffer)), said }))
        }
        moved if MOVED.contains(&moved) => Ok(take(Answer::Moved(location.ok_or(FetchError::NoLocation)?))),
        other => Err(FetchError::Status(other.into(), shown_host(link))),
    }
}

#[cfg(test)]
mod tests;
