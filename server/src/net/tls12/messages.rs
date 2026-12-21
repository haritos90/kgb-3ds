//! Handshake messages over records: split, joined, bounded and hashed.

use std::io::{Read, Write};
use std::mem;

use super::keys::Transcript;
use super::record::{Kind, Records};
use super::{Broken, Cause};

/// Handshake message types, RFC 5246 7.4.
pub const HELLO_REQUEST: u8 = 0;
pub const CLIENT_HELLO: u8 = 1;
pub const SERVER_HELLO: u8 = 2;
pub const CERTIFICATE: u8 = 11;
pub const SERVER_KEY_EXCHANGE: u8 = 12;
pub const CERTIFICATE_REQUEST: u8 = 13;
pub const SERVER_HELLO_DONE: u8 = 14;
pub const CLIENT_KEY_EXCHANGE: u8 = 16;
pub const FINISHED: u8 = 20;
pub const HEADER_BYTES: usize = 4;

/// The most a message read whole may hold.
pub const KEPT_MOST_BYTES: usize = 4096;
/// The most a passed message may hold: OpenSSL's certificate bound.
pub const PASSED_MOST_BYTES: usize = 100 * 1024;
/// Records in a row that carry nothing, as OpenSSL's `MAX_EMPTY_RECORDS`.
pub const IDLE_MOST_RECORDS: usize = 32;

/// Alert levels and the descriptions this client sends or reads.
pub const WARNING: u8 = 1;
pub const FATAL: u8 = 2;
pub const CLOSE_NOTIFY: u8 = 0;
pub const NO_RENEGOTIATION: u8 = 100;
/// A certificate list's and an entry's length fields.
const LIST_LENGTH_BYTES: usize = 3;

/// A message's type and body length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub length: usize,
}

/// How an alert record ends up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alerted {
    /// A warning to pass over.
    Warned,
    /// The server closed the connection.
    Closed,
}

/// Reads one alert record; a fatal one fails.
pub fn alert<S: Read + Write>(records: &mut Records<S>) -> Result<Alerted, Cause> {
    let &[level, description] = records.unread() else { return Err(Cause::Malformed) };
    records.consume(2);
    match (level, description) {
        (WARNING, CLOSE_NOTIFY) => Ok(Alerted::Closed),
        (WARNING, _) => Ok(Alerted::Warned),
        (FATAL, _) => Err(Cause::Alert(description)),
        _ => Err(Cause::Malformed),
    }
}

/// Counts one record that carried nothing.
pub fn idle(count: &mut usize) -> Result<(), Cause> {
    *count += 1;
    if *count > IDLE_MOST_RECORDS { Err(Cause::Idle) } else { Ok(()) }
}

/// The handshake's messages, read from records and hashed.
pub struct Messages<S> {
    pub records: Records<S>,
    pub transcript: Transcript,
    kept: Vec<u8>,
    idle: usize,
}

impl<S: Read + Write> Messages<S> {
    pub fn new(records: Records<S>) -> Messages<S> {
        let kept = Vec::with_capacity(KEPT_MOST_BYTES);
        Messages { records, transcript: Transcript::default(), kept, idle: 0 }
    }

    pub fn into_records(self) -> Records<S> {
        self.records
    }

    /// Reads records until handshake bytes are unread.
    #[optimize(size)]
    fn fill(&mut self) -> Result<(), Broken> {
        while self.records.kind() != Kind::Handshake || self.records.unread().is_empty() {
            match self.records.next_record()? {
                Some(Kind::Handshake) => {}
                Some(Kind::Alert) => match alert(&mut self.records)? {
                    Alerted::Warned => idle(&mut self.idle)?,
                    Alerted::Closed => return Err(Cause::Alert(CLOSE_NOTIFY).into()),
                },
                Some(_) => return Err(Cause::Unexpected.into()),
                None => return Err(Cause::Closed.into()),
            }
        }
        Ok(())
    }

    /// Fills `into` with the next handshake bytes, unhashed.
    #[optimize(size)]
    fn take(&mut self, into: &mut [u8]) -> Result<(), Broken> {
        let mut filled = 0;
        while filled < into.len() {
            self.fill()?;
            let unread = self.records.unread();
            let n = unread.len().min(into.len() - filled);
            into[filled..filled + n].copy_from_slice(&unread[..n]);
            self.records.consume(n);
            filled += n;
        }
        Ok(())
    }

    /// Hashes and consumes the next `length` handshake bytes.
    #[optimize(size)]
    fn pass(&mut self, mut length: usize) -> Result<(), Broken> {
        while length > 0 {
            self.fill()?;
            let unread = self.records.unread();
            let part = &unread[..unread.len().min(length)];
            self.transcript.update(part);
            let n = part.len();
            self.records.consume(n);
            length -= n;
        }
        Ok(())
    }

    /// Reads `N` bytes inside a passed message, hashed.
    fn field<const N: usize>(&mut self, left: &mut usize) -> Result<[u8; N], Broken> {
        *left = left.checked_sub(N).ok_or(Cause::Malformed)?;
        let mut bytes = [0; N];
        self.take(&mut bytes)?;
        self.transcript.update(&bytes);
        Ok(bytes)
    }

    /// The next message's header, hashed; HelloRequests are passed over.
    #[optimize(size)]
    pub fn header(&mut self) -> Result<Header, Broken> {
        loop {
            let mut head = [0; HEADER_BYTES];
            self.take(&mut head)?;
            let header = Header { kind: head[0], length: u24(&head[1..]) };
            // RFC 5246 7.4.1.1: ignored while negotiating, and not hashed.
            if header == (Header { kind: HELLO_REQUEST, length: 0 }) {
                idle(&mut self.idle)?;
                continue;
            }
            self.transcript.update(&head);
            return Ok(header);
        }
    }

    /// The next message's header, which must be of `kind`.
    pub fn expect(&mut self, kind: u8) -> Result<Header, Broken> {
        let header = self.header()?;
        if header.kind == kind { Ok(header) } else { Err(Cause::Unexpected.into()) }
    }

    /// A message's body read whole and hashed.
    #[optimize(size)]
    pub fn body(&mut self, header: Header) -> Result<&[u8], Broken> {
        if header.length > KEPT_MOST_BYTES {
            return Err(Cause::TooLarge.into());
        }
        let mut kept = mem::take(&mut self.kept);
        kept.resize(header.length, 0);
        let taken = self.take(&mut kept);
        self.transcript.update(&kept);
        self.kept = kept;
        taken.map(|()| self.kept.as_slice())
    }

    /// Passes a Certificate message over, its lengths checked.
    #[optimize(size)]
    pub fn certificates(&mut self, header: Header) -> Result<(), Broken> {
        let mut left = bounded(header)?;
        let list = u24(&self.field::<LIST_LENGTH_BYTES>(&mut left)?);
        if list == 0 || list != left {
            return Err(Cause::Malformed.into());
        }
        while left > 0 {
            let entry = u24(&self.field::<LIST_LENGTH_BYTES>(&mut left)?);
            left = left.checked_sub(entry).filter(|_| entry > 0).ok_or(Cause::Malformed)?;
            self.pass(entry)?;
        }
        Ok(())
    }

    /// Passes a CertificateRequest over, its three lists' lengths checked.
    #[optimize(size)]
    pub fn certificate_request(&mut self, header: Header) -> Result<(), Broken> {
        let mut left = bounded(header)?;
        let [types] = self.field::<1>(&mut left)?;
        left = left.checked_sub(usize::from(types)).filter(|_| types > 0).ok_or(Cause::Malformed)?;
        self.pass(usize::from(types))?;
        let schemes = usize::from(u16::from_be_bytes(self.field::<2>(&mut left)?));
        let is_schemes = schemes >= 2 && schemes.is_multiple_of(2);
        left = left.checked_sub(schemes).filter(|_| is_schemes).ok_or(Cause::Malformed)?;
        self.pass(schemes)?;
        let authorities = usize::from(u16::from_be_bytes(self.field::<2>(&mut left)?));
        left = left.checked_sub(authorities).ok_or(Cause::Malformed)?;
        self.pass(authorities)?;
        if left == 0 { Ok(()) } else { Err(Cause::Malformed.into()) }
    }

    /// The server's ChangeCipherSpec, which must come between messages.
    #[optimize(size)]
    pub fn change_cipher_spec(&mut self) -> Result<(), Broken> {
        loop {
            if !self.records.unread().is_empty() {
                return Err(Cause::Unexpected.into());
            }
            match self.records.next_record()? {
                Some(Kind::ChangeCipherSpec) if self.records.unread() == [1] => {
                    self.records.consume(1);
                    return Ok(());
                }
                Some(Kind::ChangeCipherSpec) => return Err(Cause::Malformed.into()),
                Some(Kind::Alert) => match alert(&mut self.records)? {
                    Alerted::Warned => idle(&mut self.idle)?,
                    Alerted::Closed => return Err(Cause::Alert(CLOSE_NOTIFY).into()),
                },
                Some(_) => return Err(Cause::Unexpected.into()),
                None => return Err(Cause::Closed.into()),
            }
        }
    }
}

/// A passed message's length, within its bound.
fn bounded(header: Header) -> Result<usize, Cause> {
    if header.length > PASSED_MOST_BYTES { Err(Cause::TooLarge) } else { Ok(header.length) }
}

/// A 24-bit length, as handshakes write them.
pub fn u24(bytes: &[u8]) -> usize {
    bytes.iter().take(3).fold(0, |length, byte| length << 8 | usize::from(*byte))
}
