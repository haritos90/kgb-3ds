//! TLS 1.3 through embedded-tls: the handshake, and how refusals read.

mod check;

use embedded_io::{Read, Write};
use embedded_tls::CryptoRngCore;
use embedded_tls::alert::AlertLevel;
use embedded_tls::blocking::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, TlsError, UnsecureProvider};

use super::tls12::{Refusal, server_name};
use crate::homebrew::fetch::Trust;
use crate::x509::{self, Searched};

pub use self::check::{Checker, Checking, Transcript};
pub use super::anchors::Anchors;

/// Room for the largest TLS record, as embedded-tls asks.
pub const READ_RECORD_BYTES: usize = 16_640;
/// Room for one written record; a GET is far smaller.
pub const WRITE_RECORD_BYTES: usize = 4096;

/// The one suite offered.
pub type Suite = Aes128GcmSha256;

/// The check's finding in an opened handshake; none if unchecked.
pub type Verdict = Option<Result<Searched, x509::Refusal>>;

/// Why a handshake did not open.
#[derive(Clone, Copy, Debug)]
pub enum Unopened {
    /// The certificate did not check, and the trust needs it.
    Certificate(x509::Refusal),
    /// The handshake itself failed.
    Failed(TlsError),
}

/// Opens `connection` to `host`, checking its certificate as `trust` asks.
#[optimize(size)]
pub fn handshake<S: Read + Write>(
    connection: &mut TlsConnection<'_, S, Suite>,
    host: &str,
    trust: Trust,
    anchors: Anchors<'_>,
    random: &mut impl CryptoRngCore,
) -> Result<Verdict, Unopened> {
    let mut config = TlsConfig::new().enable_rsa_signatures();
    if let Some(name) = server_name(host) {
        config = config.with_server_name(name);
    }
    let is_required = match trust {
        Trust::Unchecked => {
            let opened = connection.open(TlsContext::new(&config, UnsecureProvider::new::<Suite>(random)));
            return opened.map(|()| None).map_err(Unopened::Failed);
        }
        Trust::Proven => false,
        Trust::Public => true,
    };
    let mut checking = Checking::new(random, Checker::new(host, anchors, is_required));
    let opened = connection.open(TlsContext::new(&config, &mut checking));
    checking.checker.settle(opened.is_ok());
    decide(opened, checking.checker.verdict(), is_required, checking.checker.has_refused())
}

/// A checked handshake's end, from what opened and the check.
fn decide(
    opened: Result<(), TlsError>,
    verdict: Result<Searched, x509::Refusal>,
    is_required: bool,
    has_refused: bool,
) -> Result<Verdict, Unopened> {
    match (opened, verdict) {
        (Ok(()), Err(refusal)) if is_required => Err(Unopened::Certificate(refusal)),
        (Ok(()), verdict) => Ok(Some(verdict)),
        (Err(_), Err(refusal)) if is_required && has_refused => Err(Unopened::Certificate(refusal)),
        (Err(error), _) => Err(Unopened::Failed(error)),
    }
}

/// A refused handshake, as the fall-back rule reads it.
pub fn refusal(error: TlsError) -> Refusal {
    match error {
        TlsError::HandshakeAborted(level, description) => {
            Refusal::Alert { is_fatal: matches!(level, AlertLevel::Fatal), description: description as u8 }
        }
        TlsError::InvalidCipherSuite => Refusal::Suite,
        _ => Refusal::Other,
    }
}

#[cfg(test)]
pub(crate) mod tests;
