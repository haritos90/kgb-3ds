//! A link's https: TLS 1.3, else TLS 1.2 once.

use std::io::{self, Read, Write};
use std::net::Ipv4Addr;

use rand_core::{CryptoRng, RngCore};

use super::{Suite, Tls12};
use crate::homebrew::fetch::FetchError;
use crate::net::waits::Watch;

/// Alerts a TLS 1.2 server sends a TLS 1.3 hello.
const HANDSHAKE_FAILURE: u8 = 40;
const PROTOCOL_VERSION: u8 = 70;

/// How the TLS 1.3 handshake was refused, before any data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// An alert in place of the server's hello.
    Alert { is_fatal: bool, description: u8 },
    /// A server hello naming a suite TLS 1.3 lacks.
    Suite,
    /// Any other failure of the handshake.
    Other,
}

impl Refusal {
    /// Whether the server said it speaks no TLS 1.3.
    pub fn is_older(self) -> bool {
        let older = [HANDSHAKE_FAILURE, PROTOCOL_VERSION];
        match self {
            Refusal::Alert { is_fatal, description } => is_fatal && older.contains(&description),
            Refusal::Suite => true,
            Refusal::Other => false,
        }
    }
}

/// A byte stream both ways, as a request calls it.
pub trait Duplex {
    /// As `Read::read`.
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize>;
    /// As `Write::write`.
    fn push(&mut self, bytes: &[u8]) -> io::Result<usize>;
    /// As `Write::flush`.
    fn send_out(&mut self) -> io::Result<()>;
}

impl<T: Read + Write> Duplex for T {
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read(buffer)
    }

    fn push(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write(bytes)
    }

    fn send_out(&mut self) -> io::Result<()> {
        self.flush()
    }
}

impl Read for dyn Duplex + '_ {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.pull(buffer)
    }
}

impl Write for dyn Duplex + '_ {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.push(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send_out()
    }
}

/// What a request does with an open connection.
pub type Talk<'a, T> = dyn FnMut(&mut dyn Duplex) -> Result<T, FetchError> + 'a;

/// How the TLS 1.3 try ended.
pub enum Modern<T> {
    /// It talked, or failed past what TLS 1.2 mends.
    Ended(Result<T, FetchError>),
    /// The site at `peer` refused the handshake.
    Refused { refusal: Refusal, peer: Ipv4Addr },
}

/// What a link hop needs from the console.
pub trait Dial {
    type Socket: Read + Write;
    type Random: RngCore + CryptoRng;

    /// Dials the site's addresses and talks TLS 1.3.
    fn modern<T>(&mut self, talk: &mut Talk<'_, T>) -> Modern<T>;

    /// Dials `peer` again: no second look-up.
    fn redial(&mut self, peer: Ipv4Addr) -> Result<Self::Socket, FetchError>;

    fn random(&mut self) -> &mut Self::Random;

    /// Notes the TLS 1.2 suite a hop agreed on.
    fn agreed(&mut self, suite: Suite);
}

/// One link hop to `host`; `watch` spans both tries.
pub fn hop<T>(dial: &mut impl Dial, watch: &Watch<'_>, host: &str, talk: &mut Talk<'_, T>) -> Result<T, FetchError> {
    let peer = match dial.modern(talk) {
        Modern::Ended(ended) => return ended,
        Modern::Refused { refusal, peer } if refusal.is_older() => peer,
        Modern::Refused { .. } => return Err(FetchError::Refused),
    };
    if let Some(ended) = FetchError::gave_up(watch.check()) {
        return Err(ended);
    }
    let socket = dial.redial(peer)?;
    let mut tls = Tls12::connect(socket, dial.random(), host).map_err(FetchError::from)?;
    dial.agreed(tls.suite());
    talk(&mut tls)
}
