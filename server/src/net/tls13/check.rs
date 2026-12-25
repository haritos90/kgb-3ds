//! The certificate check behind the handshake, one per connection.

use embedded_tls::CryptoRngCore;
use embedded_tls::alert::{AlertDescription, AlertLevel};
use embedded_tls::blocking::{
    CertificateEntryRef, CertificateRef, CertificateVerifyRef, CryptoProvider, TlsCipherSuite, TlsError, TlsVerifier,
};
use sha2::digest::Digest;

use super::Suite;
use crate::net::anchors::Anchors;
use crate::x509::{LeafKey, Passed, Refusal, Searched, Unsupported, check_certificate_verify};

/// The longest transcript hash, SHA-384's.
const TRANSCRIPT_BYTES_MAX: usize = 48;
/// Messages out of order, or a non-empty request context.
const OUT_OF_ORDER: Refusal = Refusal::Unsupported(Unsupported::Malformed);

/// The transcript as CertificateVerify signs it, in the suite's length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transcript {
    bytes: [u8; TRANSCRIPT_BYTES_MAX],
    length: usize,
}

impl Transcript {
    /// The hash of everything up to and with Certificate.
    fn of(hash: &(impl Digest + Clone)) -> Result<Transcript, Refusal> {
        let hash = hash.clone().finalize();
        let mut bytes = [0; TRANSCRIPT_BYTES_MAX];
        bytes.get_mut(..hash.len()).ok_or(Unsupported::TooLarge)?.copy_from_slice(&hash);
        Ok(Transcript { bytes, length: hash.len() })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.get(..self.length).unwrap_or_default()
    }
}

/// Where the server's proof stands, as its messages arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// No Certificate yet.
    Waiting,
    /// The chain passed; CertificateVerify must sign the kept transcript.
    Certified,
    /// CertificateVerify passed.
    Verified,
    /// The server's Finished came after its proof.
    Finished,
}

/// Checks what one server sends; a refusal ends it.
pub struct Checker<'a> {
    host: &'a str,
    anchors: Anchors<'a>,
    /// Refusing fails the handshake; otherwise it is only kept.
    is_required: bool,
    stage: Stage,
    /// The leaf's key and what it must sign, until CertificateVerify.
    proof: Option<(LeafKey, Transcript)>,
    /// The chain, once it passed.
    passed: Option<Passed<'a>>,
    refusal: Option<Refusal>,
}

impl<'a> Checker<'a> {
    pub fn new(host: &'a str, anchors: Anchors<'a>, is_required: bool) -> Checker<'a> {
        Checker { host, anchors, is_required, stage: Stage::Waiting, proof: None, passed: None, refusal: None }
    }

    /// Passed only when the whole proof came, in order.
    pub fn verdict(&self) -> Result<Searched, Refusal> {
        match (self.refusal, self.stage, &self.passed) {
            (Some(refusal), ..) => Err(refusal),
            (None, Stage::Finished, Some(passed)) => Ok(passed.searched()),
            (None, ..) => Err(Refusal::NoCertificate),
        }
    }

    /// Keeps a wholly proven connection's chain, else forgets it.
    pub fn settle(&self, has_opened: bool) {
        match &self.passed {
            // The server's Finished is checked after this checker heard it.
            Some(passed) if has_opened && self.verdict().is_ok() => passed.keep(),
            Some(passed) => passed.forget(),
            None => {}
        }
    }

    /// Whether a rule refused, rather than the proof ending short.
    pub fn has_refused(&self) -> bool {
        self.refusal.is_some()
    }

    fn outcome(&self) -> Result<(), TlsError> {
        match self.refusal {
            Some(_) if self.is_required => {
                Err(TlsError::AbortHandshake(AlertLevel::Fatal, AlertDescription::BadCertificate))
            }
            _ => Ok(()),
        }
    }

    fn certify(&mut self, certificate: &CertificateRef<'_>, transcript: &(impl Digest + Clone)) -> Result<(), Refusal> {
        if self.stage != Stage::Waiting || !certificate.request_context().is_empty() {
            return Err(OUT_OF_ORDER);
        }
        let mut chain = Vec::with_capacity(certificate.entries.len());
        for entry in &certificate.entries {
            match entry {
                CertificateEntryRef::X509(bytes) => chain.push(*bytes),
                CertificateEntryRef::RawPublicKey(_) => return Err(Unsupported::Malformed.into()),
            }
        }
        let (key, passed) = self.anchors.roots.check(&chain, self.host, self.anchors.floor)?;
        self.proof = Some((key, Transcript::of(transcript)?));
        self.passed = Some(passed);
        self.stage = Stage::Certified;
        Ok(())
    }

    fn verify(&mut self, verify: &CertificateVerifyRef<'_>) -> Result<(), Refusal> {
        let Some((key, transcript)) = self.proof.take() else { return Err(OUT_OF_ORDER) };
        let scheme = verify.signature_scheme.as_u16();
        check_certificate_verify(&key, scheme, transcript.as_bytes(), verify.signature)?;
        self.stage = Stage::Verified;
        Ok(())
    }

    fn finish(&mut self) -> Result<(), Refusal> {
        match self.stage {
            Stage::Verified => {
                self.stage = Stage::Finished;
                Ok(())
            }
            Stage::Waiting | Stage::Certified => Err(Refusal::NoCertificate),
            Stage::Finished => Err(OUT_OF_ORDER),
        }
    }

    /// Reads the `next` message, unless a refusal already ended reading.
    fn step(&mut self, next: impl FnOnce(&mut Self) -> Result<(), Refusal>) -> Result<(), TlsError> {
        if self.refusal.is_none()
            && let Err(refusal) = next(self)
        {
            self.refusal = Some(refusal);
        }
        self.outcome()
    }
}

impl<CipherSuite: TlsCipherSuite> TlsVerifier<CipherSuite> for Checker<'_> {
    /// The host is the one this checker was made for.
    fn set_hostname_verification(&mut self, _: &str) -> Result<(), TlsError> {
        Ok(())
    }

    fn verify_certificate(
        &mut self,
        transcript: &CipherSuite::Hash,
        certificate: CertificateRef<'_>,
    ) -> Result<(), TlsError> {
        self.step(|checker| checker.certify(&certificate, transcript))
    }

    fn verify_signature(&mut self, verify: CertificateVerifyRef<'_>) -> Result<(), TlsError> {
        self.step(|checker| checker.verify(&verify))
    }

    fn verify_finished(&mut self) -> Result<(), TlsError> {
        self.step(Checker::finish)
    }
}

/// `UnsecureProvider`'s random use, with a checker always there.
pub struct Checking<'a, R> {
    random: R,
    pub checker: Checker<'a>,
}

impl<'a, R: CryptoRngCore> Checking<'a, R> {
    pub fn new(random: R, checker: Checker<'a>) -> Checking<'a, R> {
        Checking { random, checker }
    }
}

impl<R: CryptoRngCore> CryptoProvider for Checking<'_, R> {
    type CipherSuite = Suite;
    type Signature = p256::ecdsa::DerSignature;

    fn rng(&mut self) -> impl CryptoRngCore {
        &mut self.random
    }

    /// Never an error: on one, embedded-tls skips every check.
    fn verifier(&mut self) -> Result<&mut impl TlsVerifier<Suite>, TlsError> {
        Ok(&mut self.checker)
    }
}
