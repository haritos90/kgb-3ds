//! An open connection: application data both ways, as `std::io`.

use std::io::{self, Read, Write};

use rand_core::{CryptoRng, RngCore};

use super::handshake;
use super::keys::Suite;
use super::messages::{self, Alerted, HELLO_REQUEST, Messages, NO_RENEGOTIATION, WARNING};
use super::record::{Kind, Records};
use super::{Broken, Cause, Error, Step};

/// A HelloRequest: its type and an empty body.
const HELLO_REQUEST_MESSAGE: [u8; messages::HEADER_BYTES] = [HELLO_REQUEST, 0, 0, 0];

/// A TLS 1.2 connection after its handshake.
pub(crate) struct Tls12<S: Read + Write> {
    records: Records<S>,
    suite: Suite,
    /// Records in a row that carried nothing.
    idle: usize,
    /// Set once the server said goodbye or the stream ended.
    is_ended: bool,
    /// Set once a fatal error broke the connection.
    failed: Option<Cause>,
}

impl<S: Read + Write> Tls12<S> {
    /// Shakes hands over `stream` with the server named `host`.
    pub fn connect(stream: S, random: &mut (impl RngCore + CryptoRng), host: &str) -> Result<Tls12<S>, Error> {
        let mut messages = Messages::new(Records::new(stream));
        let suite = handshake::run(&mut messages, random, host)?;
        Ok(Tls12 { records: messages.into_records(), suite, idle: 0, is_ended: false, failed: None })
    }

    pub fn suite(&self) -> Suite {
        self.suite
    }

    /// Takes a HelloRequest whole and refuses it.
    #[optimize(size)]
    fn refuse_renegotiation(&mut self) -> Result<(), Broken> {
        if !self.records.unread().starts_with(&HELLO_REQUEST_MESSAGE) {
            return Err(Cause::Unexpected.into());
        }
        self.records.consume(HELLO_REQUEST_MESSAGE.len());
        messages::idle(&mut self.idle)?;
        self.records.send(Kind::Alert, &[WARNING, NO_RENEGOTIATION])?;
        self.records.flush()
    }

    /// Reads application data; nothing once the server is done.
    fn read_data(&mut self, buffer: &mut [u8]) -> Result<usize, Broken> {
        while !self.is_ended {
            let unread = self.records.unread();
            match self.records.kind() {
                Kind::Data if !unread.is_empty() && !buffer.is_empty() => {
                    let n = unread.len().min(buffer.len());
                    buffer[..n].copy_from_slice(&unread[..n]);
                    self.records.consume(n);
                    self.idle = 0;
                    return Ok(n);
                }
                Kind::Handshake if !unread.is_empty() => {
                    self.refuse_renegotiation()?;
                    continue;
                }
                _ if buffer.is_empty() => return Ok(0),
                _ => {}
            }
            match self.records.next_record()? {
                Some(Kind::Data) if self.records.unread().is_empty() => messages::idle(&mut self.idle)?,
                Some(Kind::Data | Kind::Handshake) => {}
                Some(Kind::Alert) => match messages::alert(&mut self.records)? {
                    Alerted::Warned => messages::idle(&mut self.idle)?,
                    Alerted::Closed => self.is_ended = true,
                },
                Some(Kind::ChangeCipherSpec) => return Err(Cause::Unexpected.into()),
                // Ended between records, read as the end of the body.
                None => self.is_ended = true,
            }
        }
        Ok(0)
    }

    /// Runs `call` unless already broken; latches any failure.
    fn guard<T>(&mut self, call: impl FnOnce(&mut Self) -> Result<T, Broken>) -> io::Result<T> {
        if let Some(cause) = self.failed {
            return Err(io_error(Broken::from(cause).at(Step::Data)));
        }
        call(self).map_err(|broken| {
            self.failed = Some(match &broken {
                Broken::Protocol(cause) => *cause,
                Broken::Stream(_) => Cause::Closed,
            });
            io_error(broken.at(Step::Data))
        })
    }
}

/// A failure as `std::io`; the stream's own errors pass unchanged.
fn io_error(error: Error) -> io::Error {
    match error.broken {
        Broken::Stream(error) => error,
        Broken::Protocol(_) => io::Error::other(crate::homebrew::fetch::FetchError::from(error)),
    }
}

impl<S: Read + Write> Read for Tls12<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.guard(|tls| tls.read_data(buffer))
    }
}

impl<S: Read + Write> Write for Tls12<S> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.guard(|tls| {
            tls.records.send(Kind::Data, buffer)?;
            tls.records.flush()?;
            Ok(buffer.len())
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        self.guard(|tls| tls.records.flush())
    }
}
