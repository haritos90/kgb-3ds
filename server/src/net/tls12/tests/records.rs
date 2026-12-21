//! Framing: record bounds, kinds, versions and ends.

use std::io::{self, Read, Write};

use super::super::record::{
    EXPANSION_MOST_BYTES, HEADER_BYTES, Kind, NONCE_BYTES, PLAIN_MOST_BYTES, Protection, Records, TAG_BYTES,
    WRITE_PLAIN_BYTES,
};
use super::super::{Broken, Cause};
use super::Wire;

/// A record as a server writes it, unprotected.
pub fn plain_record(kind: u8, version: [u8; 2], body: &[u8]) -> Vec<u8> {
    let length = (body.len() as u16).to_be_bytes();
    [&[kind, version[0], version[1], length[0], length[1]][..], body].concat()
}

fn cause(read: &Result<Option<Kind>, Broken>) -> Option<Cause> {
    match read {
        Err(Broken::Protocol(cause)) => Some(*cause),
        _ => None,
    }
}

#[test]
fn plain_records_read_whole_and_end_between_records() {
    let input = [plain_record(22, [3, 1], b"hello"), plain_record(21, [3, 3], &[2, 40])].concat();
    let mut records = Records::new(Wire::new(input));
    assert_eq!(records.next_record().unwrap(), Some(Kind::Handshake));
    assert_eq!(records.unread(), b"hello");
    records.consume(2);
    assert_eq!(records.unread(), b"llo");
    records.consume(usize::MAX);
    assert!(records.unread().is_empty());
    assert_eq!(records.next_record().unwrap(), Some(Kind::Alert));
    assert_eq!(records.unread(), [2, 40]);
    assert_eq!(records.next_record().unwrap(), None);
}

#[test]
fn bad_records_are_refused_by_kind_version_length_and_end() {
    let largest = vec![1; PLAIN_MOST_BYTES];
    assert_eq!(
        Records::new(Wire::new(plain_record(22, [3, 3], &largest))).next_record().unwrap(),
        Some(Kind::Handshake)
    );
    let cases: [(&str, Vec<u8>, Cause); 10] = [
        ("unknown kind", plain_record(24, [3, 3], b"x"), Cause::Unexpected),
        ("SSL 3", plain_record(22, [3, 0], b"x"), Cause::Version),
        ("TLS 1.3 version", plain_record(22, [3, 4], b"x"), Cause::Version),
        ("another major", plain_record(22, [2, 3], b"x"), Cause::Version),
        ("plain over 2^14", plain_record(22, [3, 3], &vec![1; PLAIN_MOST_BYTES + 1]), Cause::TooLarge),
        ("empty handshake", plain_record(22, [3, 3], b""), Cause::Malformed),
        ("empty alert", plain_record(21, [3, 3], b""), Cause::Malformed),
        ("empty change", plain_record(20, [3, 3], b""), Cause::Malformed),
        ("cut in the header", vec![22, 3, 3], Cause::Closed),
        ("cut in the body", plain_record(22, [3, 3], b"hello")[..7].to_vec(), Cause::Closed),
    ];
    for (name, input, wanted) in cases {
        assert_eq!(cause(&Records::new(Wire::new(input)).next_record()), Some(wanted), "{name}");
    }
    let mut empty_data = Records::new(Wire::new(plain_record(23, [3, 3], b"")));
    assert_eq!(empty_data.next_record().unwrap(), Some(Kind::Data));
}

/// A reader opening records with a fixed AES-128 key.
fn protected(input: Vec<u8>) -> Records<Wire> {
    let mut records = Records::new(Wire::new(input));
    records.protect_reads(Protection::new(&[9; 16], &[4; 4]).unwrap());
    records
}

fn sealed(kind: Kind, plain: &[u8]) -> Vec<u8> {
    let mut out = vec![0; HEADER_BYTES + NONCE_BYTES + plain.len() + TAG_BYTES];
    let length = Protection::new(&[9; 16], &[4; 4]).unwrap().seal(kind, plain, &mut out).unwrap();
    out.truncate(length);
    out
}

#[test]
fn protected_records_are_bounded_before_and_after_opening() {
    let mut records = protected(sealed(Kind::Data, &vec![5; PLAIN_MOST_BYTES]));
    assert_eq!(records.next_record().unwrap(), Some(Kind::Data));
    assert_eq!(records.unread().len(), PLAIN_MOST_BYTES);
    let mut empty = protected(sealed(Kind::Data, b""));
    assert_eq!(empty.next_record().unwrap(), Some(Kind::Data));
    assert!(empty.unread().is_empty());
    assert_eq!(
        cause(&protected(sealed(Kind::Data, &vec![5; PLAIN_MOST_BYTES + 1])).next_record()),
        Some(Cause::TooLarge)
    );
    let over = plain_record(23, [3, 3], &vec![0; PLAIN_MOST_BYTES + EXPANSION_MOST_BYTES + 1]);
    assert_eq!(cause(&protected(over).next_record()), Some(Cause::TooLarge));
    let short = plain_record(23, [3, 3], &[0; NONCE_BYTES + TAG_BYTES - 1]);
    assert_eq!(cause(&protected(short).next_record()), Some(Cause::Malformed));
    assert_eq!(cause(&protected(sealed(Kind::Alert, b"")).next_record()), Some(Cause::Malformed));
    let mut changed = sealed(Kind::Data, b"reply");
    changed[0] = Kind::Handshake.byte();
    assert_eq!(cause(&protected(changed).next_record()), Some(Cause::Unopened));
    for minor in [1, 2] {
        let mut older = sealed(Kind::Data, b"reply");
        older[2] = minor;
        assert_eq!(cause(&protected(older).next_record()), Some(Cause::Version), "minor {minor}");
    }
}

#[test]
fn writes_queue_split_and_seal() {
    let mut records = Records::new(Wire::new(Vec::new()));
    records.send(Kind::Handshake, b"hello").unwrap();
    records.send(Kind::ChangeCipherSpec, &[1]).unwrap();
    assert!(records.stream().output.is_empty());
    records.flush().unwrap();
    let wanted = [plain_record(22, [3, 3], b"hello"), plain_record(20, [3, 3], &[1])].concat();
    assert_eq!(records.stream().output, wanted);
    records.protect_writes(Protection::new(&[9; 16], &[4; 4]).unwrap());
    let long = vec![3; 2 * WRITE_PLAIN_BYTES + 1];
    records.send(Kind::Data, &long).unwrap();
    records.flush().unwrap();
    let mut reader = protected(records.stream().output[wanted.len()..].to_vec());
    let lengths: Vec<usize> = (0..3).map(|_| reader.next_record().map(|_| reader.unread().len()).unwrap()).collect();
    assert_eq!(lengths, [WRITE_PLAIN_BYTES, WRITE_PLAIN_BYTES, 1]);
    assert_eq!(reader.next_record().unwrap(), None);
}

/// Yields one byte at a time, interrupted every other read.
struct Interrupted {
    bytes: Vec<u8>,
    at: usize,
    pause: bool,
}

impl Read for Interrupted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.pause = !self.pause;
        if self.pause {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "retry"));
        }
        if self.at >= self.bytes.len() || buffer.is_empty() {
            return Ok(0);
        }
        buffer[0] = self.bytes[self.at];
        self.at += 1;
        Ok(1)
    }
}

impl Write for Interrupted {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn interrupted_reads_retry_until_the_record_arrives() {
    let stream = Interrupted { bytes: plain_record(22, [3, 3], b"hello"), at: 0, pause: false };
    let mut records = Records::new(stream);
    assert_eq!(records.next_record().unwrap(), Some(Kind::Handshake));
    assert_eq!(records.unread(), b"hello");
    assert_eq!(records.next_record().unwrap(), None);
}
