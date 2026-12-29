//! An https GET through redirects, each hop checked by trust.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use embedded_io::ErrorKind;
use embedded_tls::CryptoRngCore;
use embedded_tls::blocking::{TlsConnection, TlsError};

use super::tls12::Refusal;
use super::tls13::{Anchors, READ_RECORD_BYTES, Suite, Unopened, Verdict, WRITE_RECORD_BYTES, handshake, refusal};
use super::waits::Watch;
use crate::failure::{Failure, Fault};
use crate::homebrew::fetch::{FetchError, Trust, certificate_fault, follow};
use crate::homebrew::response::{self, Arriving, MOVED, STATUS_OK, Target};
use crate::state::Note;
use crate::x509::{self, Searched};

/// GitHub's latest release takes two.
const MOST_REDIRECTS: usize = 2;
/// The client tried first, as the debug log names it.
pub const CLIENT: &str = "embedded-tls, TLS 1.3, AES-128-GCM-SHA256";

/// A handshake's random source, which can tell it failed.
pub trait Random: CryptoRngCore {
    fn has_failed(&self) -> bool;
}

/// What a GET needs from the system it runs on.
pub trait Reach {
    type Socket<'w>: embedded_io::Read + embedded_io::Write
    where
        Self: 'w;
    type Random: Random;

    /// A source for one handshake.
    fn random(&mut self) -> Result<Self::Random, FetchError>;
    /// A new connection to `target`, heeding `watch`.
    fn connect<'w>(&mut self, target: &Target, watch: &'w Watch<'w>) -> Result<Self::Socket<'w>, FetchError>
    where
        Self: 'w;
    /// What certificates are checked against.
    fn anchors(&self) -> Anchors<'_>;
    /// Keeps `note` for the log.
    fn note(&mut self, note: Note);
}

/// How the app names itself to sites.
pub fn agent() -> String {
    format!("{}/{}", crate::ID, crate::VERSION)
}

/// What a request answered; a redirect hands the sink back.
enum Reply<T, F> {
    Read(T),
    /// Moved to the address given.
    Moved(String, F),
}

/// GETs `url` into `sink`; every hop keeps `trust` and `watch`.
pub fn get<T>(
    reach: &mut impl Reach,
    url: &str,
    trust: Trust,
    watch: &Watch<'_>,
    sink: impl FnOnce(&mut dyn Read) -> T,
) -> Result<T, FetchError> {
    let agent = agent();
    let (mut url, mut sink) = (url.to_string(), sink);
    for followed in 0..=MOST_REDIRECTS {
        let target = Target::parse(&url).ok_or_else(|| unencrypted(trust, followed, &url))?;
        reach.note(Note::https_request(&target.host, CLIENT));
        let talk = |stream: Stream<'_, _>| ask(stream, &target, &agent, watch, sink);
        match checked(reach, &target, &target.host, trust, watch, talk)? {
            Reply::Read(value) => return Ok(value),
            Reply::Moved(location, back) if followed < MOST_REDIRECTS => (url, sink) = (follow(&url, &location), back),
            Reply::Moved(..) => break,
        }
    }
    Err(FetchError::Redirects)
}

/// Times one handshake to `url`'s host; nothing is asked.
pub fn shake(reach: &mut impl Reach, url: &str, trust: Trust, watch: &Watch<'_>) -> Result<Duration, FetchError> {
    let target = Target::parse(url).ok_or_else(|| unencrypted(trust, 0, url))?;
    let mut random = reach.random()?;
    let socket = reach.connect(&target, watch)?;
    let started = Instant::now();
    let (tried, verdict) = open(socket, &target.host, trust, reach.anchors(), &mut random, |_| Ok(()));
    let took = started.elapsed();
    tell(reach, &target.host, verdict);
    ended(tried, trust).map(|()| took)
}

/// Not https: the first address never was; later ones left.
fn unencrypted(trust: Trust, followed: usize, url: &str) -> FetchError {
    match (trust, followed) {
        (Trust::Public, 0) => FetchError::Certificate(x509::Refusal::NotEncrypted),
        _ => FetchError::Insecure(url.to_string()),
    }
}

/// Talks once to `target`, called `named` in the Log.
pub fn checked<'w, R: Reach + 'w, T>(
    reach: &mut R,
    target: &Target,
    named: &str,
    trust: Trust,
    watch: &'w Watch<'w>,
    talk: impl FnOnce(Stream<'_, R::Socket<'w>>) -> Result<T, FetchError>,
) -> Result<T, FetchError> {
    let mut random = reach.random()?;
    let socket = reach.connect(target, watch)?;
    let (tried, verdict) = open(socket, &target.host, trust, reach.anchors(), &mut random, talk);
    tell(reach, named, verdict);
    ended(tried, trust)
}

/// Logs what the check found; a refusal blocks nothing here.
fn tell(reach: &mut impl Reach, host: &str, verdict: Verdict) {
    match verdict {
        Some(Ok(Searched::Now)) => reach.note(Note::certificate_checked(host)),
        Some(Err(refusal)) => reach.note(Note::certificate_refused(host, certificate_fault(refusal))),
        Some(Ok(Searched::Before)) | None => {}
    }
}

/// A GET's end: no other try follows a refusal.
fn ended<T>(tried: Tried<T>, trust: Trust) -> Result<T, FetchError> {
    match tried {
        Tried::Ended(ended) => ended,
        Tried::Refused(refusal) if trust == Trust::Public && refusal.is_older() => {
            Err(FetchError::Certificate(x509::Refusal::OldSecurity))
        }
        Tried::Refused(_) => Err(FetchError::Refused),
    }
}

/// One GET over an open stream, parsed by the server.
fn ask<T, F>(
    stream: impl Read + Write,
    target: &Target,
    agent: &str,
    watch: &Watch<'_>,
    sink: F,
) -> Result<Reply<T, F>, FetchError>
where
    F: FnOnce(&mut dyn Read) -> T,
{
    let mut response = response::ask(stream, &target.request(agent), watch)?;
    match response.status {
        STATUS_OK => {
            watch.head_read();
            Ok(Reply::Read(sink(&mut Arriving(&mut |buffer| response.body.read(buffer)))))
        }
        moved if MOVED.contains(&moved) => {
            let location = response.location.ok_or(FetchError::NoLocation)?;
            Ok(Reply::Moved(location, sink))
        }
        other => Err(FetchError::Status(other.into(), Some(target.host.clone()))),
    }
}

/// How one TLS 1.3 try went.
pub enum Tried<T> {
    /// It talked, or failed past what another try mends.
    Ended(Result<T, FetchError>),
    /// The site refused the handshake, before any data.
    Refused(Refusal),
}

/// Opens TLS 1.3 to `host` over `socket` for `talk`.
pub fn open<S, T>(
    socket: S,
    host: &str,
    trust: Trust,
    anchors: Anchors<'_>,
    random: &mut impl Random,
    talk: impl FnOnce(Stream<'_, S>) -> Result<T, FetchError>,
) -> (Tried<T>, Verdict)
where
    S: embedded_io::Read + embedded_io::Write,
{
    let (mut read_records, mut write_records) = (vec![0; READ_RECORD_BYTES], vec![0; WRITE_RECORD_BYTES]);
    let mut connection = TlsConnection::new(socket, &mut read_records, &mut write_records);
    let opened = handshake(&mut connection, host, trust, anchors, random);
    // A cancel or a late head reads as itself.
    if let Err(Unopened::Failed(error @ TlsError::Io(ErrorKind::Interrupted | ErrorKind::TimedOut))) = &opened {
        return (Tried::Ended(Err(failed(*error))), None);
    }
    if random.has_failed() {
        return (Tried::Ended(Err(FetchError::Refused)), None);
    }
    match opened {
        Ok(verdict) => (Tried::Ended(talk(Stream { connection, needs_goodbye: trust == Trust::Public })), verdict),
        Err(Unopened::Certificate(refusal)) => (Tried::Ended(Err(FetchError::Certificate(refusal))), None),
        Err(Unopened::Failed(error)) => (Tried::Refused(refusal(error)), None),
    }
}

/// Concise code for a TLS error, avoiding `Debug`.
fn tls_error_name(error: TlsError) -> String {
    let fixed = match error {
        TlsError::ConnectionClosed => "connection_closed",
        TlsError::Unimplemented => "unimplemented",
        TlsError::MissingHandshake => "missing_handshake",
        TlsError::HandshakeAborted(_, desc) => return format!("handshake_aborted({})", desc as u8),
        TlsError::AbortHandshake(_, desc) => return format!("abort_handshake({})", desc as u8),
        TlsError::IoError => "io_error",
        TlsError::InternalError => "internal_error",
        TlsError::InvalidRecord => "invalid_record",
        TlsError::UnknownContentType => "unknown_content_type",
        TlsError::InvalidNonceLength => "invalid_nonce_length",
        TlsError::InvalidTicketLength => "invalid_ticket_length",
        TlsError::UnknownExtensionType => "unknown_extension_type",
        TlsError::InsufficientSpace => "insufficient_space",
        TlsError::InvalidHandshake => "invalid_handshake",
        TlsError::InvalidCipherSuite => "invalid_cipher_suite",
        TlsError::InvalidSignatureScheme => "invalid_signature_scheme",
        TlsError::InvalidSignature => "invalid_signature",
        TlsError::InvalidExtensionsLength => "invalid_extensions_length",
        TlsError::InvalidSessionIdLength => "invalid_session_id_length",
        TlsError::InvalidSupportedVersions => "invalid_supported_versions",
        TlsError::InvalidApplicationData => "invalid_application_data",
        TlsError::InvalidKeyShare => "invalid_key_share",
        TlsError::InvalidCertificate => "invalid_certificate",
        TlsError::InvalidCertificateEntry => "invalid_certificate_entry",
        TlsError::InvalidCertificateRequest => "invalid_certificate_request",
        TlsError::InvalidPrivateKey => "invalid_private_key",
        TlsError::UnableToInitializeCryptoEngine => "unable_to_initialize_crypto_engine",
        TlsError::ParseError(_) => "parse_error",
        TlsError::OutOfMemory => "out_of_memory",
        TlsError::CryptoError => "crypto_error",
        TlsError::EncodeError => "encode_error",
        TlsError::DecodeError => "decode_error",
        TlsError::Io(_) => "io",
    };
    fixed.to_string()
}

/// What a failed record read or write means.
fn failed(error: TlsError) -> FetchError {
    match error {
        TlsError::Io(ErrorKind::TimedOut) => FetchError::TimedOut,
        TlsError::Io(ErrorKind::Interrupted) => FetchError::Lost(Fault::cancelled()),
        TlsError::Io(_) => FetchError::Lost(Failure::ConnectionClosed.into()),
        other => FetchError::Tls(tls_error_name(other)),
    }
}

fn lost(error: TlsError) -> io::Error {
    io::Error::other(failed(error))
}

/// An open connection, as `std::io` for the response reader.
pub struct Stream<'a, S: embedded_io::Read + embedded_io::Write> {
    connection: TlsConnection<'a, S, Suite>,
    /// Without the site's goodbye, an end is a cut.
    needs_goodbye: bool,
}

impl<S: embedded_io::Read + embedded_io::Write> Read for Stream<'_, S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.connection.read(buffer) {
            // The socket closed without a goodbye.
            Err(TlsError::IoError) if self.needs_goodbye => Err(lost(TlsError::Io(ErrorKind::ConnectionAborted))),
            Err(TlsError::ConnectionClosed | TlsError::IoError) => Ok(0),
            read => read.map_err(lost),
        }
    }
}

impl<S: embedded_io::Read + embedded_io::Write> Write for Stream<'_, S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.connection.write(buffer).map_err(lost)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.connection.flush().map_err(lost)
    }
}

#[cfg(test)]
mod tests;
