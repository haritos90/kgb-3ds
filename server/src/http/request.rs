//! A request head: its method, target and header fields.

use std::borrow::Cow;
use std::ops::Range;
use std::str::FromStr;

use super::framing::number;
use crate::failure::{Failure, Fault, Result};
use crate::paths;

/// Bytes a header name may hold besides letters and digits.
const TOKEN_MARKS: &[u8] = b"!#$%&'*+-.^_`|~";
/// Marks a page's own requests, listed as no job.
pub const UNLISTED_HEADER: &str = "x-unlisted";

/// What a request asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Put,
    Post,
    Delete,
    Options,
    Mkcol,
    Move,
    Copy,
    Propfind,
    Proppatch,
    Lock,
    Unlock,
    /// Any other method; handlers refuse it.
    Other,
}

/// Every known method and its name.
const METHODS: [(Method, &str); 13] = [
    (Method::Get, "GET"),
    (Method::Head, "HEAD"),
    (Method::Put, "PUT"),
    (Method::Post, "POST"),
    (Method::Delete, "DELETE"),
    (Method::Options, "OPTIONS"),
    (Method::Mkcol, "MKCOL"),
    (Method::Move, "MOVE"),
    (Method::Copy, "COPY"),
    (Method::Propfind, "PROPFIND"),
    (Method::Proppatch, "PROPPATCH"),
    (Method::Lock, "LOCK"),
    (Method::Unlock, "UNLOCK"),
];

impl Method {
    fn parse(name: &str) -> Method {
        METHODS.iter().find(|(_, known)| *known == name).map_or(Method::Other, |(method, _)| *method)
    }

    /// Its name as sent; empty for one not known.
    pub fn as_str(self) -> &'static str {
        METHODS.iter().find(|(method, _)| *method == self).map_or("", |(_, name)| name)
    }
}

/// The parts of `METHOD /target HTTP/1.x`.
struct RequestLine<'a> {
    method: Method,
    target: &'a str,
    is_http10: bool,
}

/// Where one header's name and value sit in the head.
struct Field {
    name: Range<usize>,
    value: Range<usize>,
}

pub struct Request {
    pub method: Method,
    /// The request line and header lines, each ending in `\n`.
    head: String,
    target: Range<usize>,
    fields: Vec<Field>,
    pub length: Option<u64>,
    pub is_chunked: bool,
    pub is_keep_alive: bool,
    /// Sent as HTTP/1.0, which knows no chunked replies.
    pub is_http10: bool,
}

const _: () = assert!(size_of::<Request>() <= 128);

/// Where `part`, a slice of `whole`, sits in it.
fn range_in(whole: &str, part: &str) -> Range<usize> {
    let start = part.as_ptr().addr() - whole.as_ptr().addr();
    start..start + part.len()
}

/// `text` percent-decoded, `+` a space with `is_plus_space`; borrowed when plain.
fn unescaped(text: &str, is_plus_space: bool) -> Option<Cow<'_, str>> {
    let is_escaped = text.contains('%') || is_plus_space && text.contains('+');
    if is_escaped { paths::decode(text, is_plus_space).map(Cow::Owned) } else { Some(Cow::Borrowed(text)) }
}

/// Headers a request may carry once.
const SINGLE_HEADERS: [&str; 3] = ["content-length", "transfer-encoding", "host"];

fn is_single(name: &str) -> bool {
    SINGLE_HEADERS.iter().any(|single| name.eq_ignore_ascii_case(single))
}

impl Request {
    /// Reads a head whose lines each end in `\n`.
    pub fn parse(head: String) -> Result<Request> {
        let (line, rest) = head.split_once('\n').unwrap_or((&head, ""));
        let RequestLine { method, target, is_http10 } = Self::parse_request_line(line)?;
        let target = range_in(&head, target);
        let fields = Self::parse_fields(&head, rest)?;
        let keep_alive = !is_http10;
        let mut request = Request {
            method,
            head,
            target,
            fields,
            length: None,
            is_chunked: false,
            is_keep_alive: keep_alive,
            is_http10,
        };
        request.apply_framing()?;
        if !is_http10 && request.header("host").is_none() {
            return Err(Failure::InvalidRequest.into());
        }
        Ok(request)
    }

    fn parse_request_line(line: &str) -> Result<RequestLine<'_>> {
        let mut words = line.split_ascii_whitespace();
        let (Some(method), Some(target), Some(version), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Err(Failure::InvalidRequestLine.into());
        };
        if !target.starts_with('/') || !matches!(version, "HTTP/1.0" | "HTTP/1.1") {
            return Err(Failure::InvalidRequestLine.into());
        }
        Ok(RequestLine { method: Method::parse(method), target, is_http10: version == "HTTP/1.0" })
    }

    /// The `name: value` lines of `fields`, a part of `head`.
    fn parse_fields(head: &str, fields: &str) -> Result<Vec<Field>> {
        let mut found: Vec<Field> = Vec::new();
        for line in fields.split('\n').take_while(|field| !field.is_empty()) {
            let (name, value) = line.split_once(':').ok_or(Failure::InvalidHeader)?;
            if name.is_empty()
                || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || TOKEN_MARKS.contains(&byte))
                || value.bytes().any(|byte| byte.is_ascii_control() && byte != b'\t')
            {
                return Err(Failure::InvalidHeader.into());
            }
            if is_single(name) && found.iter().any(|field| head[field.name.clone()].eq_ignore_ascii_case(name)) {
                return Err(Failure::DuplicateFraming.into());
            }
            found.push(Field { name: range_in(head, name), value: range_in(head, value.trim()) });
        }
        Ok(found)
    }

    /// Reads the length, chunking, persistence and expectation.
    fn apply_framing(&mut self) -> Result<()> {
        if let Some(value) = self.header("content-length") {
            self.length = Some(number(value.as_bytes(), 10).ok_or(Failure::InvalidLength)?);
        }
        if let Some(value) = self.header("transfer-encoding") {
            if !value.eq_ignore_ascii_case("chunked") || self.length.is_some() {
                return Err(Failure::InvalidFraming.into());
            }
            self.is_chunked = true;
        }
        if let Some(value) = self.header("connection") {
            let has = |option: &str| value.split(',').any(|text| text.trim().eq_ignore_ascii_case(option));
            if has("close") {
                self.is_keep_alive = false;
            } else if has("keep-alive") {
                self.is_keep_alive = true;
            }
        }
        if self.header("expect").is_some_and(|value| !value.eq_ignore_ascii_case("100-continue")) {
            return Err(Failure::BadExpectation.into());
        }
        Ok(())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers(name).next()
    }

    /// Every value of header `name` in request order.
    pub fn headers<'a, 'b>(&'a self, name: &'b str) -> impl Iterator<Item = &'a str> + use<'a, 'b> {
        self.fields
            .iter()
            .filter(move |candidate| self.head[candidate.name.clone()].eq_ignore_ascii_case(name))
            .map(|field| &self.head[field.value.clone()])
    }

    /// The method as sent, for the log.
    pub fn method_name(&self) -> &str {
        self.head.split_ascii_whitespace().next().unwrap_or_default()
    }

    pub fn path(&self) -> &str {
        self.head[self.target.clone()].split('?').next().unwrap_or("/")
    }

    /// The path percent-decoded; none when the escapes are broken.
    pub fn decoded_path(&self) -> Option<Cow<'_, str>> {
        unescaped(self.path(), false)
    }

    /// The decoded value of `key` in the query string.
    pub fn query(&self, key: &str) -> Option<Cow<'_, str>> {
        self.queries(key).into_iter().next()
    }

    /// Every decoded value of `key` in the query string.
    pub fn queries(&self, key: &str) -> Vec<Cow<'_, str>> {
        let query = self.head[self.target.clone()].split_once('?').map_or("", |(_, query)| query);
        let mut out = Vec::new();
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            if unescaped(name, true).as_deref() == Some(key)
                && let Some(decoded) = unescaped(value, true)
            {
                out.push(decoded);
            }
        }
        out
    }

    /// Whether the query sets `key` to `1`.
    pub fn flag(&self, key: &str) -> bool {
        self.query(key).as_deref() == Some("1")
    }

    /// The query's `key` as a number; refused unless it parses.
    pub fn number<T: FromStr>(&self, key: &str, refusal: Failure) -> Result<Option<T>> {
        self.query(key).map(|text| text.parse().map_err(|_| Fault::from(refusal))).transpose()
    }

    /// Whether `Accept` names `media`.
    pub fn accepts(&self, media: &str) -> bool {
        self.header("accept").is_some_and(|accepted| accepted.contains(media))
    }

    pub fn has_body(&self) -> bool {
        self.is_chunked || self.length.unwrap_or(0) > 0
    }

    /// Whether it is listed; only Debug may opt out.
    pub fn is_listed(&self, is_debug: bool) -> bool {
        !is_debug || self.header(UNLISTED_HEADER).is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Request> {
        Request::parse(text.replace("\r\n", "\n"))
    }

    #[test]
    fn http11_needs_a_host() {
        assert_eq!(parse("GET / HTTP/1.1\r\n").err().map(|fault| fault.status()), Some(400));
        assert!(parse("GET / HTTP/1.0\r\n").is_ok());
    }

    #[test]
    fn a_head_gives_its_parts() {
        let request = parse("PROPFIND /a%20b?x=1&path=%2Fc+d HTTP/1.1\r\nHost: h\r\nDepth:  1 \r\n").unwrap();
        assert_eq!((request.method, request.method_name(), request.path()), (Method::Propfind, "PROPFIND", "/a%20b"));
        assert_eq!(
            (request.header("depth"), request.header("HOST"), request.header("range")),
            (Some("1"), Some("h"), None)
        );
        assert_eq!(
            (request.query("path").as_deref(), request.query("x").as_deref(), request.query("y")),
            (Some("/c d"), Some("1"), None)
        );
        assert!(request.is_keep_alive && !request.has_body() && request.flag("x") && !request.flag("path"));
        assert_eq!(request.number::<u8>("x", Failure::InvalidSize), Ok(Some(1)));
        assert_eq!(request.number::<u8>("path", Failure::InvalidSize), Err(Failure::InvalidSize.into()));
        assert_eq!(request.number::<u8>("y", Failure::InvalidSize), Ok(None));
        assert_eq!(request.decoded_path().as_deref(), Some("/a b"));
        let plain = parse("GET /plain+x HTTP/1.1\r\nHost: h\r\n").unwrap();
        assert!(matches!(plain.decoded_path(), Some(Cow::Borrowed("/plain+x"))));
        assert_eq!(parse("GET /%zz HTTP/1.1\r\nHost: h\r\n").unwrap().decoded_path(), None);
        assert_eq!(parse("BREW / HTTP/1.0\r\n").unwrap().method, Method::Other);
        assert_eq!((Method::Proppatch.as_str(), Method::Other.as_str()), ("PROPPATCH", ""));
    }

    #[test]
    fn framing_and_persistence_follow_the_fields() {
        let request = parse("PUT /f HTTP/1.0\r\nContent-Length: 12\r\nConnection: keep-alive\r\n").unwrap();
        assert_eq!(
            (request.length, request.is_chunked, request.is_keep_alive, request.is_http10),
            (Some(12), false, true, true)
        );
        let request =
            parse("PUT /f HTTP/1.1\r\nHost: h\r\nTransfer-Encoding: Chunked\r\nConnection: x, close\r\n").unwrap();
        assert!(request.is_chunked && request.has_body() && !request.is_keep_alive);
    }

    #[test]
    fn only_debug_lets_a_request_stay_unlisted() {
        let hidden = parse("GET / HTTP/1.1\r\nHost: h\r\nX-Unlisted: 1\r\n").unwrap();
        let plain = parse("GET / HTTP/1.1\r\nHost: h\r\n").unwrap();
        assert_eq!((hidden.is_listed(true), hidden.is_listed(false)), (false, true));
        assert_eq!((plain.is_listed(true), plain.is_listed(false)), (true, true));
    }

    #[test]
    fn bad_heads_are_refused() {
        let status = |text: &str| parse(text).err().map(|fault| fault.status());
        for bad in [
            "GET / HTTP/2\r\n",
            "GET x HTTP/1.1\r\n",
            "GET / HTTP/1.1 extra\r\n",
            "GET / HTTP/1.1\r\nno colon\r\n",
            "GET / HTTP/1.1\r\nBad Name: v\r\n",
            "GET / HTTP/1.1\r\nX: bell\u{7}\r\n",
            "GET / HTTP/1.1\r\nX: return\r\r\n",
            "PUT / HTTP/1.1\r\nContent-Length: +1\r\n",
            "PUT / HTTP/1.1\r\nContent-Length: 1\r\ncontent-length: 1\r\n",
            "PUT / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n",
        ] {
            assert_eq!(status(bad), Some(400), "{bad:?}");
        }
        assert_eq!(status("PUT / HTTP/1.1\r\nHost: h\r\nExpect: later\r\n"), Some(417));
    }
}
