//! The handshake against server flights recorded on loopback.

pub(crate) mod checks;
mod repeats;
pub(crate) mod server;

use embedded_io::{ErrorKind, ErrorType, Read, Write};
use embedded_tls::blocking::{TlsConnection, TlsError};

use super::{Anchors, READ_RECORD_BYTES, Unopened, Verdict, WRITE_RECORD_BYTES, decide, handshake};
use crate::homebrew::fetch::Trust;
use crate::net::anchors::roots;
use crate::net::tls12::tests::server::{Counted, HOST};
use crate::x509::{Refusal, Searched, Untrusted};

/// The recording's first count: same hello, same keys.
const SEED: u64 = 1303;
/// A record header's bytes; its last two give the length.
const HEADER_BYTES: usize = 5;

/// What each side sent, as recorded on loopback.
struct Flight {
    server: &'static [u8],
    client: &'static [u8],
}

/// OpenSSL by default: its EncryptedExtensions name unknown groups.
const LISTED: Flight = Flight {
    server: include_bytes!("fixtures/listed-groups.server.bin"),
    client: include_bytes!("fixtures/listed-groups.client.bin"),
};
/// The same server held to P-256: it lists none.
const UNLISTED: Flight = Flight {
    server: include_bytes!("fixtures/no-groups.server.bin"),
    client: include_bytes!("fixtures/no-groups.client.bin"),
};

/// The recorded server's bytes in; the client's bytes kept.
struct Replay {
    heard: &'static [u8],
    said: Vec<u8>,
}

impl ErrorType for Replay {
    type Error = ErrorKind;
}

impl Read for Replay {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ErrorKind> {
        let (now, rest) = self.heard.split_at(buffer.len().min(self.heard.len()));
        buffer[..now.len()].copy_from_slice(now);
        self.heard = rest;
        Ok(now.len())
    }
}

impl Write for Replay {
    fn write(&mut self, buffer: &[u8]) -> Result<usize, ErrorKind> {
        self.said.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> Result<(), ErrorKind> {
        Ok(())
    }
}

/// Plays `flight` to a `trust` client: outcome and bytes said.
fn replay_as(flight: &Flight, trust: Trust) -> (Result<Verdict, Unopened>, Vec<u8>) {
    let (mut read_records, mut write_records) = (vec![0; READ_RECORD_BYTES], vec![0; WRITE_RECORD_BYTES]);
    let wire = Replay { heard: flight.server, said: Vec::new() };
    let mut connection = TlsConnection::new(wire, &mut read_records, &mut write_records);
    let opened = handshake(&mut connection, HOST, trust, Anchors { roots: roots(), floor: 0 }, &mut Counted(SEED));
    let wire = connection.close().unwrap_or_else(|(wire, _)| wire);
    (opened, wire.said)
}

fn replay(flight: &Flight) -> (Result<Verdict, Unopened>, Vec<u8>) {
    replay_as(flight, Trust::Unchecked)
}

/// The first record: the client's hello.
fn hello(said: &[u8]) -> &[u8] {
    let length = usize::from(u16::from_be_bytes([said[3], said[4]]));
    &said[..HEADER_BYTES + length]
}

#[test]
fn the_recorded_hellos_are_the_ones_sent() {
    for flight in [&LISTED, &UNLISTED] {
        let (_, said) = replay(flight);
        assert_eq!(hello(&said), hello(flight.client));
    }
}

#[test]
fn a_server_listing_groups_unknown_here_is_answered() {
    let (opened, said) = replay(&LISTED);
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(said, LISTED.client);
}

#[test]
fn a_server_listing_no_groups_is_answered() {
    let (opened, said) = replay(&UNLISTED);
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(said, UNLISTED.client);
}

#[test]
fn unchecked_checks_nothing() {
    let (opened, _) = replay(&LISTED);
    assert!(matches!(opened, Ok(None)), "{opened:?}");
}

/// The recorded certificate is an authority's, not a server's.
const UNKNOWN: Refusal = Refusal::UnknownAuthority(Untrusted::Purpose);

#[test]
fn a_proven_client_says_what_an_unchecked_one_says_and_only_keeps_the_verdict() {
    for flight in [&LISTED, &UNLISTED] {
        let (opened, said) = replay_as(flight, Trust::Proven);
        assert!(matches!(opened, Ok(Some(Err(UNKNOWN)))), "{opened:?}");
        assert_eq!(said, flight.client);
    }
}

#[test]
fn a_public_client_refuses_the_recorded_server() {
    let (opened, said) = replay_as(&LISTED, Trust::Public);
    assert!(matches!(opened, Err(Unopened::Certificate(UNKNOWN))), "{opened:?}");
    assert_ne!(said, LISTED.client);
}

/// What opened, what the check found, required, refused; the end.
type Decided = (Result<(), TlsError>, Result<Searched, Refusal>, bool, bool, Result<Verdict, Unopened>);

#[test]
fn a_public_refusal_wins_however_the_handshake_ended() {
    let refusal = Refusal::UnknownAuthority(Untrusted::NoRoot);
    let failed = TlsError::InvalidSignature;
    let rows: [Decided; 9] = [
        (Ok(()), Ok(Searched::Now), true, false, Ok(Some(Ok(Searched::Now)))),
        // Opened, though the check failed: refused all the same.
        (Ok(()), Err(refusal), true, false, Err(Unopened::Certificate(refusal))),
        (Ok(()), Err(refusal), true, true, Err(Unopened::Certificate(refusal))),
        (Ok(()), Ok(Searched::Before), false, false, Ok(Some(Ok(Searched::Before)))),
        (Ok(()), Err(refusal), false, true, Ok(Some(Err(refusal)))),
        (Err(failed), Err(refusal), true, true, Err(Unopened::Certificate(refusal))),
        (Err(failed), Err(refusal), true, false, Err(Unopened::Failed(failed))),
        (Err(failed), Err(refusal), false, true, Err(Unopened::Failed(failed))),
        (Err(failed), Ok(Searched::Before), true, false, Err(Unopened::Failed(failed))),
    ];
    for (opened, verdict, is_required, has_refused, decided) in rows {
        let row = format!("{opened:?} {verdict:?} required {is_required} refused {has_refused}");
        assert_eq!(format!("{:?}", decide(opened, verdict, is_required, has_refused)), format!("{decided:?}"), "{row}");
    }
}
