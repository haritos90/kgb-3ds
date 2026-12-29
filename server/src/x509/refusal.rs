//! Why a secure connection is refused, as screens tell apart.

use super::key::{Algorithm, Scheme};

/// Input that breaks DER or a field's rules.
pub(super) const MALFORMED: Refusal = Refusal::Unsupported(Unsupported::Malformed);
/// Input past a size or count limit.
pub(super) const TOO_LARGE: Refusal = Refusal::Unsupported(Unsupported::TooLarge);

/// Always fatal; attackers can pick which: show and log only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The site refuses TLS 1.3, AES-128-GCM or P-256.
    OldSecurity,
    /// The address is plain http and no https copy passed.
    NotEncrypted,
    /// No path from the server's certificate reaches a carried root.
    UnknownAuthority(Untrusted),
    /// The certificate does not name the host.
    WrongName,
    /// A certificate expired before the trusted floor.
    Expired,
    /// An algorithm, extension or form the checker does not take.
    Unsupported(Unsupported),
    /// A signature in the chain or the handshake fails.
    BadSignature,
    /// The server finished without Certificate or CertificateVerify.
    NoCertificate,
    /// A pinned server shows another certificate.
    CertificateChanged,
    /// A redirect led away from https.
    RedirectLeftHttps,
}

/// Which rule kept a path from reaching a root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untrusted {
    /// No carried root or sent certificate issued the last link.
    NoRoot,
    /// An issuer is not a certificate authority.
    NotAuthority,
    /// A key usage forbids what the certificate does here.
    KeyUsage,
    /// More authorities below an issuer than its path length allows.
    PathLength,
    /// Usages exclude TLS servers, or the leaf is an authority.
    Purpose,
    /// The root distrusts leaves issued after its date.
    Distrusted,
}

/// What about a certificate the checker does not take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// A key or signature this checker cannot verify.
    Algorithm(Algorithm),
    /// A signature form refused by name, or not its key's.
    Scheme(Scheme),
    /// An RSA key outside the sizes and exponents taken.
    RsaKey(RsaKey),
    /// A critical extension the reader does not know.
    CriticalExtension,
    /// An authority's name limits, which the checker does not enforce.
    NameConstraints,
    /// Not well-formed DER, or a field outside its rules.
    Malformed,
    /// More certificates, bytes, names, extensions or checks than allowed.
    TooLarge,
}

/// What refuses an RSA key before any arithmetic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RsaKey {
    /// A modulus under 2,048 bits.
    ShortModulus,
    /// A modulus over 4,096 bits.
    LongModulus,
    /// An even modulus, which no RSA key has.
    EvenModulus,
    /// An exponent of one, with which anyone can sign.
    SmallExponent,
    /// An even exponent, which no RSA key has.
    EvenExponent,
    /// An exponent over 17 bits.
    LargeExponent,
}

impl From<Unsupported> for Refusal {
    #[optimize(size)]
    fn from(unsupported: Unsupported) -> Refusal {
        Refusal::Unsupported(unsupported)
    }
}

impl From<Untrusted> for Refusal {
    #[optimize(size)]
    fn from(untrusted: Untrusted) -> Refusal {
        Refusal::UnknownAuthority(untrusted)
    }
}

impl From<RsaKey> for Refusal {
    #[optimize(size)]
    fn from(fault: RsaKey) -> Refusal {
        Refusal::Unsupported(Unsupported::RsaKey(fault))
    }
}

impl From<der::Error> for Refusal {
    #[optimize(size)]
    fn from(_: der::Error) -> Refusal {
        MALFORMED
    }
}
