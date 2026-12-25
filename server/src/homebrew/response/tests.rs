use std::time::Duration;

use super::*;
use crate::http::framing::MAX_CHUNK_LINE_BYTES;
use crate::tests::waiting::{PATIENCE, linger};

/// Hands out `bytes` at most `piece` at a time.
struct Pieces<'a> {
    bytes: &'a [u8],
    piece: usize,
}

impl Read for Pieces<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.piece.min(buffer.len()).min(self.bytes.len());
        buffer[..n].copy_from_slice(&self.bytes[..n]);
        self.bytes = &self.bytes[n..];
        Ok(n)
    }
}

/// Status and body of `bytes`, read `piece` at a time.
fn fetch(bytes: &[u8], piece: usize) -> io::Result<(u16, Vec<u8>)> {
    let mut response = Response::read(Pieces { bytes, piece })?;
    let mut body = Vec::new();
    response.body.read_to_end(&mut body)?;
    Ok((response.status, body))
}

/// The error kind reading `bytes` ends with.
fn failure(bytes: &[u8]) -> io::ErrorKind {
    fetch(bytes, usize::MAX).unwrap_err().kind()
}

/// Splits from one byte to all at once.
const PIECES: [usize; 5] = [1, 2, 7, 100, usize::MAX];

#[test]
fn a_sized_body_reads_whole_however_it_is_split() {
    let bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nServer: x\r\n\r\nhello world";
    PIECES.iter().for_each(|piece| assert_eq!(fetch(bytes, *piece).unwrap(), (200, b"hello world".to_vec())));
}

#[test]
fn the_stated_length_is_told_only_when_it_frames_the_body() {
    let length = |head: &[u8]| Response::read(Pieces { bytes: head, piece: usize::MAX }).unwrap().length;
    assert_eq!(length(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n"), Some(11));
    assert_eq!(length(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"), Some(0));
    assert_eq!(length(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nTransfer-Encoding: chunked\r\n\r\n"), None);
    assert_eq!(length(b"HTTP/1.1 200 OK\r\n\r\n"), None);
}

#[test]
fn bytes_past_the_length_are_left_alone() {
    let bytes = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello and more";
    assert_eq!(fetch(bytes, 3).unwrap().1, b"hello");
}

#[test]
fn a_chunked_body_loses_its_framing() {
    let bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
        5\r\nhello\r\n1;name=value\r\n \r\nA\r\n0123456789\r\n0\r\nTrailer: yes\r\n\r\n";
    PIECES.iter().for_each(|piece| assert_eq!(fetch(bytes, *piece).unwrap(), (200, b"hello 0123456789".to_vec())));
}

#[test]
fn chunks_win_over_a_length() {
    let bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\nTransfer-Encoding: Chunked\r\n\r\n2\r\nhi\r\n0\r\n\r\n";
    assert_eq!(fetch(bytes, 4).unwrap().1, b"hi");
}

#[test]
fn without_a_length_the_body_runs_to_the_end() {
    let bytes = b"HTTP/1.0 200 OK\nServer: bare line ends\n\nall of it\nand this";
    PIECES.iter().for_each(|piece| assert_eq!(fetch(bytes, *piece).unwrap().1, b"all of it\nand this"));
}

#[test]
fn an_empty_body_needs_no_stream() {
    assert_eq!(fetch(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", 1).unwrap(), (200, Vec::new()));
}

#[test]
fn a_redirect_names_its_target() {
    let bytes = b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 302 Found\r\nLocation:  /elsewhere \r\n\r\n";
    let response = Response::read(Pieces { bytes, piece: 3 }).unwrap();
    assert_eq!((response.status, response.location.as_deref()), (302, Some("/elsewhere")));
}

#[test]
fn a_body_cut_short_fails() {
    let cut = io::ErrorKind::UnexpectedEof;
    assert_eq!(failure(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort"), cut);
    assert_eq!(failure(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel"), cut);
    assert_eq!(failure(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n"), cut);
    assert_eq!(failure(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n"), cut);
    assert_eq!(failure(b""), cut);
}

#[test]
fn an_oversized_head_is_refused() {
    let mut bytes = b"HTTP/1.1 200 OK\r\n".to_vec();
    (0..1000).for_each(|n| bytes.extend_from_slice(format!("X-Filler-{n}: some padding here\r\n").as_bytes()));
    bytes.extend_from_slice(b"\r\nbody");
    assert_eq!(failure(&bytes), io::ErrorKind::InvalidData);
    let long_line = [b"HTTP/1.1 200 OK\r\nX: ".as_slice(), &vec![b'a'; MAX_HEAD_BYTES]].concat();
    assert_eq!(failure(&long_line), io::ErrorKind::InvalidData);
}

#[test]
fn a_long_chunk_line_is_refused() {
    let bytes =
        [b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5;".as_slice(), &[b'x'; MAX_CHUNK_LINE_BYTES]].concat();
    assert_eq!(failure(&bytes), io::ErrorKind::InvalidData);
}

#[test]
fn damaged_framing_is_refused() {
    let damaged: [&[u8]; 9] = [
        b"HTTP/2 200 OK\r\n\r\n",
        b"HTTP/1.1 20 OK\r\n\r\n",
        b"SSH-2.0-OpenSSH\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nno colon\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\nhello",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nhello\r\n0\r\n\r\n",
    ];
    damaged.iter().for_each(|bytes| assert_eq!(failure(bytes), io::ErrorKind::InvalidData, "{bytes:?}"));
    let row = |bytes: &[u8]| Failure::of_io(&fetch(bytes, usize::MAX).unwrap_err());
    let in_head = damaged[..7].iter().map(|bytes| row(bytes));
    assert!(in_head.into_iter().all(|failure| failure == Failure::InvalidReply));
    assert_eq!(row(damaged[7]), Failure::InvalidFraming);
    assert_eq!(row(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort"), Failure::ConnectionClosed);
}

#[test]
fn https_addresses_split_into_host_port_and_path() {
    let target = |host: &str, port, path: &str| Some(Target { host: host.into(), port, path: path.into() });
    let cases = [
        (
            "https://raw.githubusercontent.com/o/r/data/homebrew.tsv",
            target("raw.githubusercontent.com", 443, "/o/r/data/homebrew.tsv"),
        ),
        ("HTTPS://host.example", target("host.example", 443, "/")),
        ("https://host.example:8443/a?b=c#top", target("host.example", 8443, "/a?b=c")),
        ("https://host.example?b=c", target("host.example", 443, "/?b=c")),
        ("http://host.example/a", None),
        ("https://", None),
        ("https://host.example:http/a", None),
        ("https://user@host.example/a", None),
        ("https://host.example/a\r\nX: injected", None),
        ("host.example/a", None),
    ];
    cases.iter().for_each(|(url, wanted)| assert_eq!(&Target::parse(url), wanted, "{url}"));
}

#[test]
fn the_request_asks_once_and_closes() {
    let request = Target::parse("https://host.example/list.tsv").unwrap().request("kgb/1.2.3");
    assert_eq!(
        request,
        "GET /list.tsv HTTP/1.1\r\nHost: host.example\r\nUser-Agent: kgb/1.2.3\r\nConnection: close\r\n\r\n"
    );
    let elsewhere = Target::parse("https://host.example:8443/").unwrap().request("a");
    assert!(elsewhere.contains("\r\nHost: host.example:8443\r\n"));
}

/// `bytes` singly, `every` apart after the first `quick`.
struct Drip<'a> {
    bytes: &'a [u8],
    quick: usize,
    every: Duration,
}

impl Read for Drip<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some((first, rest)) = self.bytes.split_first().filter(|_| !buffer.is_empty()) else { return Ok(0) };
        if self.quick == 0 {
            linger(self.every);
        }
        self.quick = self.quick.saturating_sub(1);
        buffer[0] = *first;
        self.bytes = rest;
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

/// The site that answers in these tests.
const HOST: &str = "site.example";
const LINK: &str = "https://site.example/a.cia";

/// The body a link over `drip` gives, or why not.
fn asked(link: &str, drip: Drip<'_>, watch: &Watch<'_>) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    let mut take = |answer: Answer<'_>| match answer {
        Answer::Body { body: read, .. } => read.read_to_end(&mut body).map(|n| n as u64),
        Answer::Moved(_) => Ok(0),
    };
    ask_link(drip, link, "GET / HTTP/1.1\r\n\r\n", watch, &mut take)?.map_err(|error| FetchError::of_io(&error))?;
    Ok(body)
}

#[test]
fn a_head_sent_a_byte_at_a_time_ends_at_its_deadline() {
    let head = format!("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nX-Slow: {}\r\n\r\n", "a".repeat(4000));
    let never = || false;
    let watch = Watch::new(&never, Duration::from_millis(200));
    let drip = Drip { bytes: head.as_bytes(), quick: 0, every: Duration::from_millis(5) };
    assert_eq!(asked(LINK, drip, &watch), Err(FetchError::TimedOut));
}

#[test]
fn an_error_status_names_the_host_that_answered() {
    let never = || false;
    let watch = Watch::new(&never, PATIENCE);
    let wire = b"HTTP/1.1 404 Not Found\r\n\r\n";
    for (link, host) in [(LINK, HOST), ("https://to/ken@site.example/a.cia", "***")] {
        let drip = Drip { bytes: wire, quick: wire.len(), every: Duration::ZERO };
        assert_eq!(asked(link, drip, &watch), Err(FetchError::Status(404, Some(host.into()))));
    }
}

#[test]
fn once_its_head_is_read_a_body_takes_as_long_as_it_needs() {
    let wire = b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\n3DSX and sixteen more";
    let never = || false;
    let watch = Watch::new(&never, PATIENCE);
    let head = wire.len() - 20;
    let mut read = Vec::new();
    let mut take = |answer: Answer<'_>| {
        assert_eq!(watch.head(), None, "no deadline holds the body");
        let Answer::Body { body, .. } = answer else { return Ok(0) };
        body.read_to_end(&mut read).map(|n| n as u64)
    };
    let drip = Drip { bytes: &wire[..], quick: head, every: Duration::from_millis(1) };
    ask_link(drip, LINK, "GET / HTTP/1.1\r\n\r\n", &watch, &mut take).unwrap().unwrap();
    assert_eq!(read, b"3DSX and sixteen mor");
    let stopped = || true;
    let watch = Watch::new(&stopped, PATIENCE);
    let drip = Drip { bytes: &wire[..], quick: wire.len(), every: Duration::ZERO };
    assert_eq!(asked(LINK, drip, &watch).err().map(|error| error.fault().failure), Some(Failure::Cancelled));
}

#[test]
fn a_hostile_head_is_refused_or_read_strictly() {
    let read = |bytes: &[u8]| Response::read(Pieces { bytes, piece: 3 }).map(|response| response.length);
    let refused = [
        &b"HTTP/1.1 200 OK\r\nContent-Length: -1\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 1 2\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: +5\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 18446744073709551616\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nno colon here\r\n\r\n",
        b"3DSX and no head at all",
        b"HTTP/2 200\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nX: never ends",
    ];
    for bytes in refused {
        assert!(read(bytes).is_err(), "{:?}", String::from_utf8_lossy(bytes));
    }
    let taken: [(&[u8], Option<u64>); 5] = [
        (b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 5\r\n\r\n", Some(5)),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 0005\r\n\r\n", Some(5)),
        (b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nTransfer-Encoding: chunked\r\n\r\n", None),
        (b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\n", None),
        (b"HTTP/1.0 200 OK\n\n", None),
    ];
    for (bytes, length) in taken {
        assert_eq!(read(bytes).unwrap(), length, "{:?}", String::from_utf8_lossy(bytes));
    }
    let interim = b"HTTP/1.1 100 Continue\r\n\r\n".repeat(MAX_HEAD_BYTES);
    assert!(read(&interim).is_err(), "interim heads share one bound");
    let chunks = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nFFFFFFFFFFFFFFFFF\r\n";
    let mut response = Response::read(Pieces { bytes: chunks, piece: 3 }).unwrap();
    assert!(response.body.read(&mut [0; 8]).is_err(), "a chunk size past 64 bits is refused");
}

#[test]
fn what_proves_a_file_is_read_from_the_head() {
    let (modified, date) = (crate::time::http_date(1_764_583_200), crate::time::http_date(1_764_583_201));
    let head = format!(
        "HTTP/1.1 206 Partial Content\r\nETag: \"v1\"\r\nlast-modified: {modified}\r\nDate: {date}\r\n\
        Content-Range: bytes 5-9/10\r\nContent-Encoding: identity\r\nContent-Length: 5\r\n\r\nworld"
    );
    let said = Response::read(head.as_bytes()).unwrap().said;
    let expected = Said {
        status: STATUS_PARTIAL,
        tag: Some("\"v1\"".into()),
        modified: Some(modified.to_string()),
        date: Some(date.to_string()),
        range: Some("bytes 5-9/10".into()),
        encoding: Some("identity".into()),
        is_doubled: false,
    };
    assert_eq!(said, expected);
    let twice = b"HTTP/1.1 200 OK\r\nETag: \"a\"\r\nEtag: \"b\"\r\nContent-Length: 0\r\n\r\n";
    assert!(Response::read(&twice[..]).unwrap().said.is_doubled);
    let same = b"HTTP/1.1 200 OK\r\nETag: \"a\"\r\nETag: \"a\"\r\nContent-Length: 0\r\n\r\n";
    assert!(!Response::read(&same[..]).unwrap().said.is_doubled, "a repeat that agrees is no doubt");
}
