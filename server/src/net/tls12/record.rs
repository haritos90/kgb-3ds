//! The record layer: framing, AES-GCM protection, sequence numbers.

use std::io::{self, Read, Write};
use std::ops::Range;

use aes_gcm::aead::AeadInPlace;
use aes_gcm::{Aes128Gcm, Aes256Gcm, KeyInit, Nonce, Tag};
use zeroize::Zeroizing;

use super::keys::SALT_BYTES;
use super::{Broken, Cause};

pub const HEADER_BYTES: usize = 5;
/// The most plaintext one record holds, RFC 5246 6.2.1.
pub const PLAIN_MOST_BYTES: usize = 1 << 14;
/// The most protection may add to it, RFC 5246 6.2.3.
pub const EXPANSION_MOST_BYTES: usize = 2048;
/// GCM's explicit nonce and tag, RFC 5288.
pub const NONCE_BYTES: usize = 8;
pub const TAG_BYTES: usize = 16;
/// The most plaintext one written record carries.
pub const WRITE_PLAIN_BYTES: usize = 4096;
/// Room for one record read at its largest.
pub const READ_BUFFER_BYTES: usize = HEADER_BYTES + PLAIN_MOST_BYTES + EXPANSION_MOST_BYTES;
/// Room for one sealed record written at its largest.
pub const WRITE_BUFFER_BYTES: usize = HEADER_BYTES + NONCE_BYTES + WRITE_PLAIN_BYTES + TAG_BYTES;
/// TLS 1.2 as records name it.
pub const VERSION: [u8; 2] = [3, 3];
/// Record versions a server may write: TLS 1.0 to 1.2.
const MINORS: Range<u8> = 1..4;
/// Bytes of a GCM nonce and of its additional data.
const GCM_NONCE_BYTES: usize = SALT_BYTES + NONCE_BYTES;
const ADDITIONAL_BYTES: usize = 13;

/// A record's content type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ChangeCipherSpec,
    Alert,
    Handshake,
    Data,
}

impl Kind {
    pub const fn byte(self) -> u8 {
        match self {
            Kind::ChangeCipherSpec => 20,
            Kind::Alert => 21,
            Kind::Handshake => 22,
            Kind::Data => 23,
        }
    }

    fn of(byte: u8) -> Option<Kind> {
        [Kind::ChangeCipherSpec, Kind::Alert, Kind::Handshake, Kind::Data].into_iter().find(|kind| kind.byte() == byte)
    }
}

/// A record header for `length` bytes of body.
fn header(kind: Kind, length: usize) -> [u8; HEADER_BYTES] {
    let [high, low] = (length as u16).to_be_bytes();
    [kind.byte(), VERSION[0], VERSION[1], high, low]
}

enum Aead {
    Aes128(Box<Aes128Gcm>),
    Aes256(Box<Aes256Gcm>),
}

/// One direction's protection: its key, salt and next sequence number.
pub struct Protection {
    aead: Aead,
    salt: Zeroizing<[u8; SALT_BYTES]>,
    /// None once 2^64 - 1 was used: numbers never wrap.
    next: Option<u64>,
}

#[inline(never)]
fn new_aes128(key: &[u8]) -> Result<Box<Aes128Gcm>, Cause> {
    Aes128Gcm::new_from_slice(key).map(Box::new).map_err(|_| Cause::Internal)
}

#[inline(never)]
fn new_aes256(key: &[u8]) -> Result<Box<Aes256Gcm>, Cause> {
    Aes256Gcm::new_from_slice(key).map(Box::new).map_err(|_| Cause::Internal)
}

impl Protection {
    /// A 16-byte key is AES-128, any other AES-256.
    pub fn new(key: &[u8], salt: &[u8]) -> Result<Protection, Cause> {
        let aead = match key.len() {
            16 => Aead::Aes128(new_aes128(key)?),
            _ => Aead::Aes256(new_aes256(key)?),
        };
        let salt: [u8; SALT_BYTES] = salt.try_into().map_err(|_| Cause::Internal)?;
        Ok(Protection { aead, salt: Zeroizing::new(salt), next: Some(0) })
    }

    /// Starts at sequence number `next`, so tests reach the end.
    #[cfg(test)]
    pub fn at(mut self, next: u64) -> Protection {
        self.next = Some(next);
        self
    }

    fn number(&mut self) -> Result<u64, Cause> {
        let number = self.next.ok_or(Cause::Exhausted)?;
        self.next = number.checked_add(1);
        Ok(number)
    }

    /// The salt, then the record's explicit part.
    fn nonce(&self, explicit: &[u8]) -> [u8; GCM_NONCE_BYTES] {
        let mut nonce = [0; GCM_NONCE_BYTES];
        nonce[..SALT_BYTES].copy_from_slice(self.salt.as_ref());
        nonce[SALT_BYTES..].copy_from_slice(explicit);
        nonce
    }

    /// Seals `plain` as a `kind` record into `out`; its length.
    pub fn seal(&mut self, kind: Kind, plain: &[u8], out: &mut [u8]) -> Result<usize, Cause> {
        let number = self.number()?;
        let body = NONCE_BYTES + plain.len() + TAG_BYTES;
        let record = out.get_mut(..HEADER_BYTES + body).ok_or(Cause::Internal)?;
        let (head, rest) = record.split_at_mut(HEADER_BYTES);
        head.copy_from_slice(&header(kind, body));
        let (explicit, rest) = rest.split_at_mut(NONCE_BYTES);
        explicit.copy_from_slice(&number.to_be_bytes());
        let (text, tag) = rest.split_at_mut(plain.len());
        text.copy_from_slice(plain);
        let nonce = self.nonce(explicit);
        let additional = additional(number, kind, plain.len());
        let sealed = match &self.aead {
            Aead::Aes128(aead) => aead.encrypt_in_place_detached(Nonce::from_slice(&nonce), &additional, text),
            Aead::Aes256(aead) => aead.encrypt_in_place_detached(Nonce::from_slice(&nonce), &additional, text),
        };
        tag.copy_from_slice(&sealed.map_err(|_| Cause::Internal)?);
        Ok(HEADER_BYTES + body)
    }

    /// Opens a record's body in place; where its plaintext lies.
    pub fn open(&mut self, kind: Kind, body: &mut [u8]) -> Result<Range<usize>, Cause> {
        let length = body.len().checked_sub(NONCE_BYTES + TAG_BYTES).ok_or(Cause::Malformed)?;
        if length > PLAIN_MOST_BYTES {
            return Err(Cause::TooLarge);
        }
        let number = self.number()?;
        let (explicit, rest) = body.split_at_mut(NONCE_BYTES);
        let nonce = self.nonce(explicit);
        let (text, tag) = rest.split_at_mut(length);
        let (nonce, tag, additional) =
            (Nonce::from_slice(&nonce), Tag::from_slice(tag), additional(number, kind, length));
        let opened = match &self.aead {
            Aead::Aes128(aead) => aead.decrypt_in_place_detached(nonce, &additional, text, tag),
            Aead::Aes256(aead) => aead.decrypt_in_place_detached(nonce, &additional, text, tag),
        };
        opened.map_err(|_| Cause::Unopened)?;
        Ok(NONCE_BYTES..NONCE_BYTES + length)
    }
}

/// RFC 5246's additional data, for `length` bytes of plaintext.
fn additional(number: u64, kind: Kind, length: usize) -> [u8; ADDITIONAL_BYTES] {
    let mut additional = [0; ADDITIONAL_BYTES];
    additional[..8].copy_from_slice(&number.to_be_bytes());
    additional[8] = kind.byte();
    additional[9..11].copy_from_slice(&VERSION);
    additional[11..].copy_from_slice(&(length as u16).to_be_bytes());
    additional
}

/// Fills `buffer`; false if the stream ended before any byte.
fn fill(stream: &mut impl Read, buffer: &mut [u8]) -> Result<bool, Broken> {
    let mut filled = 0;
    while filled < buffer.len() {
        match stream.read(&mut buffer[filled..]) {
            Ok(0) if filled == 0 => return Ok(false),
            Ok(0) => return Err(Cause::Closed.into()),
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(Broken::Stream(error)),
        }
    }
    Ok(true)
}

/// Records over a stream: read singly, written in batches.
pub struct Records<S> {
    stream: S,
    input: Vec<u8>,
    /// The current record's kind, and its plaintext not yet taken.
    kind: Kind,
    unread: Range<usize>,
    output: Vec<u8>,
    /// Bytes of `output` waiting to be written.
    pending: usize,
    reading: Option<Protection>,
    writing: Option<Protection>,
}

impl<S: Read + Write> Records<S> {
    pub fn new(stream: S) -> Records<S> {
        let (input, output) = (vec![0; READ_BUFFER_BYTES], vec![0; WRITE_BUFFER_BYTES]);
        Records { stream, input, kind: Kind::Handshake, unread: 0..0, output, pending: 0, reading: None, writing: None }
    }

    /// Reads the next record; none at an end between records.
    pub fn next_record(&mut self) -> Result<Option<Kind>, Broken> {
        let mut head = [0; HEADER_BYTES];
        if !fill(&mut self.stream, &mut head)? {
            return Ok(None);
        }
        let kind = Kind::of(head[0]).ok_or(Cause::Unexpected)?;
        let is_version = if self.reading.is_some() {
            head[1..3] == VERSION
        } else {
            head[1] == VERSION[0] && MINORS.contains(&head[2])
        };
        if !is_version {
            return Err(Cause::Version.into());
        }
        let length = usize::from(u16::from_be_bytes([head[3], head[4]]));
        let most = if self.reading.is_some() { PLAIN_MOST_BYTES + EXPANSION_MOST_BYTES } else { PLAIN_MOST_BYTES };
        if length > most {
            return Err(Cause::TooLarge.into());
        }
        let body = &mut self.input[..length];
        if !body.is_empty() && !fill(&mut self.stream, body)? {
            return Err(Cause::Closed.into());
        }
        let plain = match &mut self.reading {
            Some(protection) => protection.open(kind, body)?,
            None => 0..length,
        };
        // Only application data may be empty, RFC 5246 6.2.1.
        if plain.is_empty() && kind != Kind::Data {
            return Err(Cause::Malformed.into());
        }
        (self.kind, self.unread) = (kind, plain);
        Ok(Some(kind))
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The current record's plaintext not yet taken.
    pub fn unread(&self) -> &[u8] {
        &self.input[self.unread.clone()]
    }

    /// Takes `n` bytes of the current record's plaintext.
    pub fn consume(&mut self, n: usize) {
        self.unread.start = self.unread.end.min(self.unread.start.saturating_add(n));
    }

    /// Queues `data` as `kind` records, sealed once writes are protected.
    pub fn send(&mut self, kind: Kind, data: &[u8]) -> Result<(), Broken> {
        for part in data.chunks(WRITE_PLAIN_BYTES) {
            if self.pending + NONCE_BYTES + HEADER_BYTES + part.len() + TAG_BYTES > self.output.len() {
                self.flush()?;
            }
            let out = &mut self.output[self.pending..];
            self.pending += if let Some(protection) = &mut self.writing {
                protection.seal(kind, part, out)?
            } else {
                out[..HEADER_BYTES].copy_from_slice(&header(kind, part.len()));
                out[HEADER_BYTES..HEADER_BYTES + part.len()].copy_from_slice(part);
                HEADER_BYTES + part.len()
            };
        }
        Ok(())
    }

    /// Writes what `send` queued.
    pub fn flush(&mut self) -> Result<(), Broken> {
        let pending = &self.output[..self.pending];
        self.pending = 0;
        self.stream.write_all(pending).and_then(|()| self.stream.flush()).map_err(Broken::Stream)
    }

    /// Records written from now on are sealed with `protection`.
    pub fn protect_writes(&mut self, protection: Protection) {
        self.writing = Some(protection);
    }

    /// Records read from now on are opened with `protection`.
    pub fn protect_reads(&mut self, protection: Protection) {
        self.reading = Some(protection);
    }

    #[cfg(test)]
    pub fn stream(&self) -> &S {
        &self.stream
    }
}

#[cfg(test)]
mod tests {
    use zeroize::ZeroizeOnDrop;

    use super::Protection;

    fn assert_zeroizes<T: ZeroizeOnDrop>() {}

    fn assert_zeroizes_on_drop<T: ZeroizeOnDrop>(_: &T) {}

    #[test]
    fn protection_secrets_zeroize_on_drop() {
        let protection = Protection::new(&[7; 16], &[1; 4]).unwrap();
        assert_zeroizes_on_drop(&protection.salt);
        assert_zeroizes::<aes::Aes128>();
        assert_zeroizes::<aes::Aes256>();
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            assert!(std::mem::needs_drop::<ghash::GHash>());
            assert!(std::mem::needs_drop::<polyval::Polyval>());
        }
    }
}
