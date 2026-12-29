//! TLS 1.2 for links, RFC 5246; it authenticates no server.

mod connection;
mod handshake;
mod hello;
mod hop;
mod keys;
mod messages;
mod record;

#[cfg(test)]
pub(super) mod tests;

use std::{fmt, io};

use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;

pub(crate) use self::connection::Tls12;
pub(super) use self::hello::server_name;
pub use self::hop::{Dial, Duplex, Modern, Refusal, Talk, hop};
pub use self::keys::Suite;

/// What went wrong in the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    /// The server's alert: a fatal one, or a close.
    Alert(u8),
    /// A record or message out of order, or unknown.
    Unexpected,
    /// Lengths or contents that do not parse.
    Malformed,
    /// Larger than its bound.
    TooLarge,
    /// A version other than TLS 1.2.
    Version,
    /// A TLS 1.3 server's mark in its TLS 1.2 hello.
    Downgrade,
    Suite,
    Compression,
    Curve,
    PointFormat,
    /// The server's key: not an uncompressed point on P-256.
    Point,
    /// A signature scheme that was not offered.
    Scheme,
    /// An extension not allowed there, or repeated.
    Extension,
    /// The server's Finished was wrong.
    Finished,
    /// A record failed to open.
    Unopened,
    /// Too many records in a row that carried nothing.
    Idle,
    /// The sequence numbers ran out.
    Exhausted,
    /// The stream ended inside a record or the handshake.
    Closed,
    /// The random number source failed.
    Random,
    /// A step that cannot fail did.
    Internal,
}

/// Why the connection broke, before the step is known.
#[derive(Debug)]
pub(crate) enum Broken {
    /// The stream failed; its error as it gave it.
    Stream(io::Error),
    Protocol(Cause),
}

impl From<Cause> for Broken {
    fn from(cause: Cause) -> Broken {
        Broken::Protocol(cause)
    }
}

/// Where a connection failed, as the user's detail names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    ClientHello,
    ServerHello,
    Certificate,
    KeyExchange,
    CertificateRequest,
    HelloDone,
    ClientFlight,
    ChangeCipherSpec,
    Finished,
    Data,
}

/// Where and why a connection failed.
#[derive(Debug)]
pub(crate) struct Error {
    pub step: Step,
    pub broken: Broken,
}

impl Broken {
    pub fn at(self, step: Step) -> Error {
        Error { step, broken: self }
    }
}

impl Cause {
    fn as_str(self) -> &'static str {
        match self {
            Cause::Alert(_) => "alert",
            Cause::Unexpected => "unexpected",
            Cause::Malformed => "malformed",
            Cause::TooLarge => "too_large",
            Cause::Version => "version",
            Cause::Downgrade => "downgrade",
            Cause::Suite => "suite",
            Cause::Compression => "compression",
            Cause::Curve => "curve",
            Cause::PointFormat => "point_format",
            Cause::Point => "point",
            Cause::Scheme => "scheme",
            Cause::Extension => "extension",
            Cause::Finished => "finished",
            Cause::Unopened => "unopened",
            Cause::Idle => "idle",
            Cause::Exhausted => "exhausted",
            Cause::Closed => "closed",
            Cause::Random => "random",
            Cause::Internal => "internal",
        }
    }
}

impl Step {
    fn as_str(self) -> &'static str {
        match self {
            Step::ClientHello => "client_hello",
            Step::ServerHello => "server_hello",
            Step::Certificate => "certificate",
            Step::KeyExchange => "key_exchange",
            Step::CertificateRequest => "certificate_request",
            Step::HelloDone => "hello_done",
            Step::ClientFlight => "client_flight",
            Step::ChangeCipherSpec => "change_cipher_spec",
            Step::Finished => "finished",
            Step::Data => "data",
        }
    }
}

impl Error {
    /// The step and its cause, as codes rather than prose.
    fn detail(&self) -> String {
        let step = self.step.as_str();
        match &self.broken {
            Broken::Protocol(Cause::Alert(description)) => format!("TLS 1.2 {step}: alert {description}"),
            Broken::Protocol(cause) => format!("TLS 1.2 {step}: {}", cause.as_str()),
            Broken::Stream(stream) => format!("TLS 1.2 {step}: {}", FetchError::of_io(stream).fault().failure.key()),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail())
    }
}

impl std::error::Error for Error {}

/// Failures name their step; cancels and time-outs stay themselves.
impl From<Error> for FetchError {
    fn from(error: Error) -> FetchError {
        let detail = error.detail();
        let is_data = error.step == Step::Data;
        match error.broken {
            Broken::Stream(stream) => match FetchError::of_io(&stream) {
                FetchError::Lost(fault) if !is_data && !fault.is_cancelled() => FetchError::Tls(detail),
                carried => carried,
            },
            Broken::Protocol(Cause::Closed) if is_data => FetchError::Lost(Failure::ConnectionClosed.into()),
            Broken::Protocol(_) => FetchError::Tls(detail),
        }
    }
}
