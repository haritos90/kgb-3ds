//! What a handler answers, and the one writer.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Write};

use super::media::LINES_TYPE;
use super::{Connection, JSON_HEADERS};
use crate::failure::{Failure, Fault, Result};
use crate::json::{Frame, Object};

/// A reply's status code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status(u16);

impl Status {
    pub const OK: Status = Status(200);
    pub const CREATED: Status = Status(201);
    pub const ACCEPTED: Status = Status(202);
    pub const NO_CONTENT: Status = Status(204);
    pub const PARTIAL_CONTENT: Status = Status(206);
    pub const MULTI_STATUS: Status = Status(207);
    pub const SEE_OTHER: Status = Status(303);
    pub const NOT_MODIFIED: Status = Status(304);
    pub const UNAUTHORIZED: Status = Status(401);
    pub const FORBIDDEN: Status = Status(403);
    pub const NOT_FOUND: Status = Status(404);
    pub const RANGE_NOT_SATISFIABLE: Status = Status(416);

    pub const fn code(self) -> u16 {
        self.0
    }

    /// The words after the code in the status line.
    pub fn reason(self) -> &'static str {
        match self.0 {
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            204 => "No Content",
            206 => "Partial Content",
            207 => "Multi-Status",
            303 => "See Other",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            408 => "Request Timeout",
            409 => "Conflict",
            412 => "Precondition Failed",
            413 => "Content Too Large",
            415 => "Unsupported Media Type",
            416 => "Range Not Satisfiable",
            417 => "Expectation Failed",
            421 => "Misdirected Request",
            429 => "Too Many Requests",
            431 => "Request Header Fields Too Large",
            502 => "Bad Gateway",
            503 => "Service Unavailable",
            504 => "Gateway Timeout",
            507 => "Insufficient Storage",
            _ => "Internal Server Error",
        }
    }

    /// Whether replies with it carry no body and no length.
    pub(super) fn is_bodiless(self) -> bool {
        matches!(self, Status::NO_CONTENT | Status::NOT_MODIFIED)
    }
}

impl From<Failure> for Status {
    fn from(failure: Failure) -> Status {
        Status(failure.status())
    }
}

/// Writes a streamed body as the client reads it.
type Writer<'a> = Box<dyn FnOnce(&mut Out<'_>) -> Result<()> + 'a>;

/// What follows a reply's head.
enum Body<'a> {
    Empty,
    Bytes(Cow<'a, [u8]>),
    /// Written while it is sent: of this length, or chunked.
    Stream(Option<u64>, Writer<'a>),
}

/// All a handler answers: status, header fields and body.
pub struct Reply<'a> {
    status: Status,
    headers: Vec<(&'static str, Cow<'a, str>)>,
    body: Body<'a>,
    /// Why it refuses, if it does.
    fault: Option<Fault>,
}

impl<'a> Reply<'a> {
    /// A reply without a body.
    pub fn new(status: Status) -> Reply<'a> {
        Reply { status, headers: Vec::new(), body: Body::Empty, fault: None }
    }

    /// A refusal: the failure's status, the request's body left unread.
    #[optimize(size)]
    pub fn refusal(fault: impl Into<Fault>) -> Reply<'a> {
        Reply::refusal_of(fault.into())
    }

    /// Non-generic refusal builder shared across handlers.
    #[inline(never)]
    #[optimize(size)]
    fn refusal_of(fault: Fault) -> Reply<'a> {
        let status = fault.failure.into();
        Reply { fault: Some(fault), ..Reply::new(status) }
    }

    /// An object: `obj` is the whole body.
    #[inline(never)]
    #[optimize(size)]
    pub fn json(status: Status, obj: Object) -> Reply<'a> {
        Reply::new(status).with(JSON_HEADERS).bytes(obj.end().into_bytes())
    }

    /// A chunked JSON stream built from `write`.
    #[inline(never)]
    #[optimize(size)]
    fn json_stream(write: Writer<'a>) -> Reply<'a> {
        Reply {
            status: Status::OK,
            headers: JSON_HEADERS.iter().map(|&(name, value)| (name, Cow::Borrowed(value))).collect(),
            body: Body::Stream(None, write),
            fault: None,
        }
    }

    /// A list: one JSON object per item, inside `frame`.
    #[optimize(size)]
    pub fn rows<T>(
        frame: Frame,
        items: impl IntoIterator<Item = T> + 'a,
        row: impl Fn(T, Object) -> Object + 'a,
    ) -> Self {
        Reply::json_stream(Box::new(move |out| Ok(out.rows(&frame, items, row)?)))
    }

    /// The same of items read while sending; failures cut it.
    #[optimize(size)]
    pub fn read_rows<T>(
        frame: Frame,
        items: impl IntoIterator<Item = io::Result<T>> + 'a,
        row: impl Fn(T, Object) -> Object + 'a,
    ) -> Self {
        Reply::json_stream(Box::new(move |out| Ok(out.read_rows(&frame, items, row)?)))
    }

    /// Lines: one JSON object per line, written as found.
    pub fn lines(write: impl FnOnce(&mut Out<'_>) -> Result<()> + 'a) -> Self {
        let fields = [("Content-Type", LINES_TYPE), ("Cache-Control", "no-store")];
        Reply::new(Status::OK).with(fields).stream(None, write)
    }

    /// The same with a header field added.
    pub fn header(self, name: &'static str, value: impl Into<Cow<'a, str>>) -> Self {
        self.with([(name, value)])
    }

    /// The same with header fields added, in order.
    pub fn with<V: Into<Cow<'a, str>>>(mut self, fields: impl IntoIterator<Item = (&'static str, V)>) -> Self {
        self.headers.extend(fields.into_iter().map(|(name, value)| (name, value.into())));
        self
    }

    /// The same with `body` as the whole body.
    pub fn bytes(self, body: impl Into<Cow<'a, [u8]>>) -> Self {
        Reply { body: Body::Bytes(body.into()), ..self }
    }

    /// The same with `text` as the whole body.
    pub fn text(self, text: impl Into<Cow<'a, str>>) -> Self {
        match text.into() {
            Cow::Borrowed(text) => self.bytes(text.as_bytes()),
            Cow::Owned(text) => self.bytes(text.into_bytes()),
        }
    }

    /// The same with a streamed body: `length` bytes, or chunked.
    pub fn stream(self, length: Option<u64>, write: impl FnOnce(&mut Out<'_>) -> Result<()> + 'a) -> Self {
        Reply { body: Body::Stream(length, Box::new(write)), ..self }
    }

    /// Why it refuses, if it does.
    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }
}

/// The connection while a reply's body streams out.
pub struct Out<'c>(&'c mut Connection);

impl Out<'_> {
    pub fn chunk(&mut self, data: &str) -> io::Result<()> {
        self.0.chunk(data)
    }

    /// Formats straight into the streamed body.
    pub fn chunk_fmt(&mut self, arguments: fmt::Arguments<'_>) -> io::Result<()> {
        self.0.chunk_fmt(arguments)
    }

    /// `obj` and the line's end.
    pub fn line(&mut self, obj: Object) -> io::Result<()> {
        self.chunk(&obj.end())?;
        self.chunk("\n")
    }

    /// `items` as JSON in `frame`; `row` builds each object.
    #[optimize(size)]
    pub fn rows<T>(
        &mut self,
        frame: &Frame,
        items: impl IntoIterator<Item = T>,
        row: impl Fn(T, Object) -> Object,
    ) -> io::Result<()> {
        self.read_rows(frame, items.into_iter().map(Ok), row)
    }

    #[inline(never)]
    #[optimize(size)]
    fn write_row(&mut self, index: usize, text: &str) -> io::Result<()> {
        if index > 0 {
            self.chunk(",")?;
        }
        self.chunk(text)
    }

    /// The same of items that may fail to read.
    #[optimize(size)]
    fn read_rows<T>(
        &mut self,
        frame: &Frame,
        items: impl IntoIterator<Item = io::Result<T>>,
        row: impl Fn(T, Object) -> Object,
    ) -> io::Result<()> {
        self.chunk(&frame.open)?;
        let mut text = String::new();
        for (n, item) in items.into_iter().enumerate() {
            text = row(item?, Object::reusing(text)).end();
            self.write_row(n, &text)?;
        }
        self.chunk(frame.close)
    }
}

impl Write for Out<'_> {
    /// Raw bytes go only into a sized body.
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.write_raw(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush_out()
    }
}

impl Connection {
    /// Sends `reply`, draining an unread body; a refusal closes instead.
    pub(crate) fn send(&mut self, reply: Reply<'_>) -> Result<()> {
        if reply.fault.is_some() {
            self.closes |= !self.is_body_done();
        } else {
            self.drain()?;
        }
        let Reply { status, headers, body, .. } = reply;
        match body {
            Body::Empty => Ok(self.sized(status, &headers, b"")?),
            Body::Bytes(bytes) => Ok(self.sized(status, &headers, &bytes)?),
            Body::Stream(length, write) => {
                self.head(status, &headers, length)?;
                if !self.is_head_only() {
                    write(&mut Out(self))?;
                }
                Ok(if length.is_some() { self.flush_out() } else { self.end_chunks() }?)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpStream};
    use std::sync::Arc;

    use super::*;
    use crate::host::HostSystem;
    use crate::http::Deadlines;
    use crate::tests::joined;

    /// A connection that has read `head`, and its client's end.
    fn asked(head: &str) -> (Connection, TcpStream) {
        let (mut client, served) = joined();
        let system = Arc::new(HostSystem::default());
        let mut connection =
            Connection::new(Arc::new(served), Ipv4Addr::LOCALHOST.into(), system, Deadlines::default());
        client.write_all(head.as_bytes()).unwrap();
        connection.request().unwrap();
        (connection, client)
    }

    #[test]
    fn a_reply_drains_the_body_and_a_refusal_leaves_it_and_closes() {
        let put = "PUT /f HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nabcd";
        let (mut connection, _client) = asked(put);
        connection.send(Reply::new(Status::CREATED)).unwrap();
        assert!(connection.is_body_done() && !connection.closes);
        let (mut connection, _client) = asked(put);
        connection.send(Reply::refusal(Failure::NotFound)).unwrap();
        assert!(!connection.is_body_done() && connection.closes);
    }

    #[test]
    fn a_row_that_cannot_be_read_leaves_the_answer_unended() {
        let sent = |last: fn() -> io::Result<u64>| {
            let (mut connection, mut client) = asked("GET /f HTTP/1.1\r\nHost: x\r\n\r\n");
            let rows =
                Reply::read_rows(Object::new().array_field("rows"), [Ok(1), last()], |n, obj| obj.number("n", n));
            let result = connection.send(rows).map_err(|fault| fault.failure);
            connection.flush_out().unwrap();
            drop(connection);
            let mut text = String::new();
            client.read_to_string(&mut text).unwrap();
            (result, text.ends_with("0\r\n\r\n"))
        };
        assert_eq!(sent(|| Ok(2)), (Ok(()), true));
        assert_eq!(sent(|| Err(Failure::FileChanged.invalid())), (Err(Failure::FileChanged), false));
    }

    #[test]
    fn a_head_request_gets_the_head_of_a_stream_only() {
        let (mut connection, _client) = asked("HEAD /f HTTP/1.1\r\nHost: x\r\n\r\n");
        let streamed = Cell::new(false);
        let write = |_: &mut Out<'_>| {
            streamed.set(true);
            Ok(())
        };
        connection.send(Reply::new(Status::OK).stream(Some(4), write)).unwrap();
        assert!(!streamed.get() && connection.has_responded);
    }

    #[test]
    fn every_status_a_failure_answers_has_its_own_words() {
        for failure in Failure::ALL.iter().filter(|failure| failure.status() != 500 && failure.status() != 499) {
            assert_ne!(Status::from(*failure).reason(), "Internal Server Error", "{failure:?}");
        }
        assert_eq!((Status::SEE_OTHER.reason(), Status::NO_CONTENT.code()), ("See Other", 204));
    }
}
