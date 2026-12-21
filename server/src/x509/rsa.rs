//! RSA signatures: PKCS1-v1_5 in certificates, PSS in handshakes.

use der::Decode;
use der::asn1::UintRef;

use super::cursor::{self, Cursor, INTEGER, SEQUENCE};
use super::digest::{self, Hashed};
use super::key::{Algorithm, Hash, Scheme};
use super::power::{MODULUS_BYTES_MAX, power};
use super::refusal::{MALFORMED, Refusal, RsaKey, Unsupported};

/// Moduli taken, in bits.
const MODULUS_BITS_MIN: usize = 2_048;
const MODULUS_BITS_MAX: usize = 4_096;
/// Exponents taken: odd, 3 up to 17 bits.
const EXPONENT_MIN: u32 = 3;
const EXPONENT_MAX: u32 = 0x1_FFFF;
const BYTE_BITS: usize = 8;
/// Each hash's DigestInfo up to the digest, from RFC 8017.
const SHA256_INFO: &[u8] =
    &[0x30, 0x31, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];
const SHA384_INFO: &[u8] =
    &[0x30, 0x41, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30];
const SHA512_INFO: &[u8] =
    &[0x30, 0x51, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40];
/// PKCS1-v1_5: its first bytes, padding byte and least padding.
const PKCS1_START: [u8; 2] = [0x00, 0x01];
const PKCS1_PADDING: u8 = 0xFF;
const PKCS1_PADDING_MIN: usize = 8;
/// PSS: zeros before the hash, salt mark, last byte.
const PSS_ZEROS: [u8; 8] = [0; 8];
const PSS_SEPARATOR: u8 = 0x01;
const PSS_TRAILER: u8 = 0xBC;

/// An RSAPublicKey whose sizes and exponent are taken.
pub(super) struct RsaPublicKey<'a> {
    /// Big-endian with no leading zero, so as long as signatures.
    modulus: &'a [u8],
    exponent: u32,
}

/// How a message is encoded before the RSA step.
#[derive(Clone, Copy)]
enum Padding {
    Pkcs1,
    Pss,
}

impl<'a> RsaPublicKey<'a> {
    /// Reads `der`, a whole RSAPublicKey, refusing keys outside the limits.
    #[optimize(size)]
    pub fn read(der: &'a [u8]) -> Result<RsaPublicKey<'a>, Refusal> {
        let mut fields = Cursor::new(cursor::only(der, SEQUENCE)?.value)?;
        let modulus = UintRef::from_der(fields.read(INTEGER)?.whole)?.as_bytes();
        let exponent = UintRef::from_der(fields.read(INTEGER)?.whole)?.as_bytes();
        fields.finish()?;
        let bits = modulus_bits(modulus);
        if bits < MODULUS_BITS_MIN {
            return Err(RsaKey::ShortModulus.into());
        }
        if bits > MODULUS_BITS_MAX {
            return Err(RsaKey::LongModulus.into());
        }
        if modulus.last().is_none_or(|last| last & 1 == 0) {
            return Err(RsaKey::EvenModulus.into());
        }
        Ok(RsaPublicKey { modulus, exponent: read_exponent(exponent)? })
    }

    /// The signature to the exponent, if length and range hold.
    #[optimize(size)]
    fn open<'b>(&self, signature: &[u8], opened: &'b mut [u8; MODULUS_BYTES_MAX]) -> Result<&'b [u8], Refusal> {
        // Equal lengths, so byte order is number order.
        if signature.len() != self.modulus.len() || signature >= self.modulus {
            return Err(Refusal::BadSignature);
        }
        let opened = opened.get_mut(..self.modulus.len()).ok_or(MALFORMED)?;
        power(self.modulus, self.exponent, signature, opened)?;
        Ok(opened)
    }
}

/// Bits of a big-endian magnitude, from its highest one bit.
#[optimize(size)]
fn modulus_bits(magnitude: &[u8]) -> usize {
    let first = magnitude.first().copied().unwrap_or(0);
    (magnitude.len() * BYTE_BITS).saturating_sub(first.leading_zeros() as usize)
}

#[optimize(size)]
fn read_exponent(magnitude: &[u8]) -> Result<u32, RsaKey> {
    if magnitude.len() > size_of::<u32>() {
        return Err(RsaKey::LargeExponent);
    }
    let exponent = magnitude.iter().fold(0, |value, byte| value << BYTE_BITS | u32::from(*byte));
    match exponent {
        _ if exponent % 2 == 0 => Err(RsaKey::EvenExponent),
        _ if exponent < EXPONENT_MIN => Err(RsaKey::SmallExponent),
        _ if exponent > EXPONENT_MAX => Err(RsaKey::LargeExponent),
        _ => Ok(exponent),
    }
}

/// Whether RSA `key` signed `message` as `scheme` says.
#[optimize(size)]
pub(super) fn verify(key: &[u8], scheme: Scheme, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
    let (padding, hash) = match scheme {
        Scheme::RsaPkcs1(hash) => (Padding::Pkcs1, hash),
        Scheme::RsaPss(hash) => (Padding::Pss, hash),
        Scheme::RsaPssCertificate | Scheme::Sha1 | Scheme::Md5 => return Err(Unsupported::Scheme(scheme).into()),
        Scheme::Other => return Err(Unsupported::Algorithm(Algorithm::Other).into()),
        Scheme::Ecdsa(_) | Scheme::Ed25519 => return Err(Refusal::BadSignature),
    };
    let key = RsaPublicKey::read(key)?;
    let mut opened = [0; MODULUS_BYTES_MAX];
    let opened = key.open(signature, &mut opened)?;
    let digest = Hashed::of(hash, &[message]);
    let holds = match padding {
        Padding::Pkcs1 => is_pkcs1(opened, hash, digest.as_bytes()),
        Padding::Pss => is_pss(opened, modulus_bits(key.modulus), hash, digest.as_bytes()),
    };
    if holds { Ok(()) } else { Err(Refusal::BadSignature) }
}

#[optimize(size)]
fn digest_info(hash: Hash) -> &'static [u8] {
    match hash {
        Hash::Sha256 => SHA256_INFO,
        Hash::Sha384 => SHA384_INFO,
        Hash::Sha512 => SHA512_INFO,
    }
}

/// Whether `opened` is EMSA-PKCS1-v1_5 of `digest`, built whole here.
#[optimize(size)]
fn is_pkcs1(opened: &[u8], hash: Hash, digest: &[u8]) -> bool {
    let tail = [&[0][..], digest_info(hash), digest];
    let tail_bytes = tail.iter().map(|part| part.len()).sum::<usize>();
    let mut expected = [PKCS1_PADDING; MODULUS_BYTES_MAX];
    let start = opened.len().checked_sub(tail_bytes).filter(|start| *start >= PKCS1_START.len() + PKCS1_PADDING_MIN);
    let built = start.and_then(|start| {
        expected.get_mut(..PKCS1_START.len())?.copy_from_slice(&PKCS1_START);
        join(expected.get_mut(start..)?, &tail)
    });
    built.is_some() && expected.get(..opened.len()) == Some(opened)
}

/// Whether `opened` is EMSA-PSS of `digest`, rebuilt from its salt.
#[optimize(size)]
fn is_pss(opened: &[u8], modulus_bits: usize, hash: Hash, digest: &[u8]) -> bool {
    let mut expected = [0; MODULUS_BYTES_MAX];
    let mut unmasked = [0; MODULUS_BYTES_MAX];
    pss_expected(opened, modulus_bits, hash, digest, &mut unmasked, &mut expected).is_some()
        && expected.get(..opened.len()) == Some(opened)
}

/// `expected` as RFC 8017 9.1.1 encodes, salt from `opened`.
#[optimize(size)]
fn pss_expected(
    opened: &[u8],
    modulus_bits: usize,
    hash: Hash,
    digest: &[u8],
    unmasked: &mut [u8],
    expected: &mut [u8],
) -> Option<()> {
    let encoded_bits = modulus_bits.checked_sub(1)?;
    let encoded_bytes = encoded_bits.div_ceil(BYTE_BITS);
    // A leading zero byte when the encoding is shorter.
    let skipped = opened.len().checked_sub(encoded_bytes)?;
    let hash_bytes = digest::output_bytes(hash);
    let salt_bytes = hash_bytes;
    let block_bytes = encoded_bytes.checked_sub(hash_bytes + 1)?;
    let zero_bytes = block_bytes.checked_sub(salt_bytes + 1)?;
    let top_mask = u8::MAX >> (encoded_bytes * BYTE_BITS - encoded_bits);
    let encoded = opened.get(skipped..)?;
    let seed = encoded.get(block_bytes..block_bytes + hash_bytes)?;
    let unmasked = unmasked.get_mut(..block_bytes)?;
    unmasked.copy_from_slice(encoded.get(..block_bytes)?);
    mask(hash, seed, unmasked);
    let salt = unmasked.get(zero_bytes + 1..)?;
    let rehashed = Hashed::of(hash, &[&PSS_ZEROS, digest, salt]);
    let built = expected.get_mut(skipped..opened.len())?;
    let (block, rest) = built.split_at_mut_checked(block_bytes)?;
    join(block.get_mut(zero_bytes..)?, &[&[PSS_SEPARATOR], salt])?;
    mask(hash, rehashed.as_bytes(), block);
    *block.first_mut()? &= top_mask;
    join(rest, &[rehashed.as_bytes(), &[PSS_TRAILER]]).filter(|written| *written == rest.len())?;
    Some(())
}

/// XORs MGF1 of `seed` onto `target`, by RFC 8017 B.2.1.
#[optimize(size)]
fn mask(hash: Hash, seed: &[u8], target: &mut [u8]) {
    for (counter, block) in (0_u32..).zip(target.chunks_mut(digest::output_bytes(hash))) {
        let stream = Hashed::of(hash, &[seed, &counter.to_be_bytes()]);
        block.iter_mut().zip(stream.as_bytes()).for_each(|(byte, masked)| *byte ^= masked);
    }
}

/// Writes `parts` in order from `buffer`'s start; the bytes written.
#[optimize(size)]
fn join(buffer: &mut [u8], parts: &[&[u8]]) -> Option<usize> {
    parts.iter().try_fold(0, |at: usize, part| {
        let end = at.checked_add(part.len())?;
        buffer.get_mut(at..end)?.copy_from_slice(part);
        Some(end)
    })
}
