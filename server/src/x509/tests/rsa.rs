//! RSA keys and PKCS1-v1_5 signatures, on real chains altered.

use crypto_bigint::{Encoding, U4096};
use sha2::{Digest, Sha256};

use super::build::{bit_string, integer, sequence, tlv};
use super::key::PublicKey;
use super::prime::{PrimeKey, RSA_KEY};
use super::*;

const HOST: &str = "curl.se";
/// Signature AlgorithmIdentifiers: SHA-1, MD5 and SHA-224 with RSA.
pub const SHA1_RSA: &[u8] = &[0x30, 0x0D, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x05, 0x05, 0x00];
const MD5_RSA: &[u8] = &[0x30, 0x0D, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x04, 0x05, 0x00];
const SHA224_RSA: &[u8] = &[0x30, 0x0D, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0E, 0x05, 0x00];
/// RSASSA-PSS over SHA-256, MGF1 SHA-256, a 32-byte salt.
pub const PSS_SHA256: &[u8] = &[
    0x30, 0x41, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0A, 0x30, 0x34, 0xA0, 0x0F, 0x30, 0x0D,
    0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0xA1, 0x1C, 0x30, 0x1A, 0x06, 0x09,
    0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x08, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03,
    0x04, 0x02, 0x01, 0x05, 0x00, 0xA2, 0x03, 0x02, 0x01, 0x20,
];
/// The forgery's block: start, shortened padding, DigestInfo of SHA-256.
const FORGED_START: &[u8] = &[0x00, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
const SHA256_INFO: &[u8] =
    &[0x30, 0x31, 0x30, 0x0D, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];

fn check(chain: &[&[u8]], roots: &[Root<'_>]) -> Result<(), Refusal> {
    check_chain(chain, HOST, roots, &[], CAPTURED).map(|_| ())
}

/// The modulus and exponent digits of a certificate's RSA key.
pub fn rsa_parts(certificate: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let key = PublicKey::read(Certificate::read(certificate).unwrap().key_info).unwrap();
    let mut fields = Cursor::new(cursor::only(key.bytes, 0x30).unwrap().value).unwrap();
    let mut digits = || {
        let value = fields.next().unwrap().unwrap().value;
        value.strip_prefix(&[0]).unwrap_or(value).to_vec()
    };
    (digits(), digits())
}

/// A SubjectPublicKeyInfo of raw RSAPublicKey contents.
fn raw_key_info(contents: &[u8]) -> Vec<u8> {
    sequence(&[&sequence(&[RSA_KEY]), &bit_string(&tlv(0x30, contents))])
}

fn key_info(modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
    raw_key_info(&[integer(modulus), integer(exponent)].concat())
}

/// The curl.se chain, its leaf's issuer carrying the key given.
fn with_issuer_key(key_info: &[u8]) -> Result<(), Refusal> {
    let [leaf, issuer, upper] = certificates(CURL)[..] else { panic!("not three") };
    check(&[leaf, &with_field(issuer, KEY_FIELD, key_info), upper], &roots())
}

fn refused(fault: RsaKey) -> Result<(), Refusal> {
    Err(fault.into())
}

#[test]
fn moduli_outside_2048_to_4096_bits_refuse_by_name() {
    let (modulus, exponent) = rsa_parts(certificates(CURL)[1]);
    assert_eq!(modulus.len(), 256);
    let mut short = modulus[..128].to_vec();
    short[127] |= 1;
    assert_eq!(with_issuer_key(&key_info(&short, &exponent)), refused(RsaKey::ShortModulus));
    assert_eq!(with_issuer_key(&key_info(&modulus[1..], &exponent)), refused(RsaKey::ShortModulus));
    let below_2048 = [&[0x7F][..], &modulus[1..]].concat();
    assert_eq!(with_issuer_key(&key_info(&below_2048, &exponent)), refused(RsaKey::ShortModulus));
    let widest = modulus.repeat(4);
    assert_eq!(with_issuer_key(&key_info(&widest, &exponent)), refused(RsaKey::LongModulus));
    let over_4096 = [&[0x01][..], &widest[..512]].concat();
    assert_eq!(with_issuer_key(&key_info(&over_4096, &exponent)), refused(RsaKey::LongModulus));
    let (root_modulus, _) = rsa_parts(certificates(CURL)[2]);
    assert_eq!(root_modulus.len(), 512);
    assert_eq!(with_issuer_key(&key_info(&root_modulus, &exponent)), Err(Refusal::BadSignature));
}

#[test]
fn an_even_modulus_refuses_by_name() {
    let (mut modulus, exponent) = rsa_parts(certificates(CURL)[1]);
    modulus[255] ^= 1;
    assert_eq!(with_issuer_key(&key_info(&modulus, &exponent)), refused(RsaKey::EvenModulus));
    modulus[255] = 0;
    assert_eq!(with_issuer_key(&key_info(&modulus, &exponent)), refused(RsaKey::EvenModulus));
}

#[test]
fn exponents_outside_the_bound_refuse_by_name_and_others_are_taken() {
    let (modulus, exponent) = rsa_parts(certificates(CURL)[1]);
    assert_eq!(exponent, [0x01, 0x00, 0x01]);
    let cases: [(&[u8], Result<(), Refusal>); 9] = [
        (&[0x01], refused(RsaKey::SmallExponent)),
        (&[0x00], refused(RsaKey::EvenExponent)),
        (&[0x02], refused(RsaKey::EvenExponent)),
        (&[0x01, 0x00, 0x00], refused(RsaKey::EvenExponent)),
        (&[0x02, 0x00, 0x01], refused(RsaKey::LargeExponent)),
        (&[0x01, 0x00, 0x00, 0x00, 0x01], refused(RsaKey::LargeExponent)),
        (&[0x03], Err(Refusal::BadSignature)),
        (&[0x01, 0xFF, 0xFF], Err(Refusal::BadSignature)),
        (&[0x01, 0x00, 0x01], Ok(())),
    ];
    for (exponent, found) in cases {
        assert_eq!(with_issuer_key(&key_info(&modulus, exponent)), found, "{exponent:02x?}");
    }
}

#[test]
fn rsa_integers_out_of_form_are_malformed() {
    let (modulus, exponent) = rsa_parts(certificates(CURL)[1]);
    assert!(modulus[0] >= 0x80);
    let exponent = integer(&exponent);
    let padded = tlv(0x02, &[&[0, 0][..], &modulus].concat());
    let negative = tlv(0x02, &modulus);
    let negative_exponent = tlv(0x02, &[0x81, 0x00, 0x01]);
    for contents in [
        [padded.as_slice(), &exponent].concat(),
        [negative.as_slice(), &exponent].concat(),
        [integer(&modulus).as_slice(), &negative_exponent].concat(),
        [integer(&modulus).as_slice(), &exponent, &exponent].concat(),
        integer(&modulus),
    ] {
        assert_eq!(with_issuer_key(&raw_key_info(&contents)), Err(MALFORMED));
    }
}

#[test]
fn a_flipped_bit_in_an_rsa_signature_refuses() {
    let [leaf, issuer, upper] = certificates(CURL)[..] else { panic!("not three") };
    assert_eq!(check(&[leaf, issuer, upper], &roots()), Ok(()));
    for (child, length) in [(leaf, 256), (issuer, 512), (upper, 512)] {
        let signature = split(child)[2];
        assert_eq!(signature.len(), length);
        for at in [0, 1, 100, signature.len() / 2, signature.len() - 1] {
            for bit in [0x01, 0x80] {
                let mut flipped = signature.to_vec();
                flipped[at] ^= bit;
                let changed = resigned(child, &flipped);
                let chain: Vec<&[u8]> =
                    [leaf, issuer, upper].map(|sent| if sent == child { &changed[..] } else { sent }).to_vec();
                assert_eq!(check(&chain, &roots()), Err(Refusal::BadSignature), "{at} {bit}");
            }
        }
    }
}

#[test]
fn signatures_out_of_length_or_range_refuse() {
    let [leaf, issuer, ..] = certificates(CURL)[..] else { panic!("short chain") };
    let (modulus, _) = rsa_parts(issuer);
    let signature = split(leaf)[2];
    let mut above = modulus.clone();
    above[255] += 1;
    let mut one = vec![0; 256];
    one[255] = 1;
    for changed in [
        modulus.clone(),
        above,
        vec![0xFF; 256],
        vec![0; 256],
        one,
        signature[1..].to_vec(),
        [&[0], signature].concat(),
        [signature, &[0]].concat(),
        Vec::new(),
    ] {
        let resigned = resigned(leaf, &changed);
        assert_eq!(check(&[&resigned, issuer], &issuer_as_root(CURL)), Err(Refusal::BadSignature));
    }
}

#[test]
fn sha1_md5_and_pss_certificate_signatures_refuse_by_name() {
    let [leaf, issuer, ..] = certificates(CURL)[..] else { panic!("short chain") };
    let cases = [
        (SHA1_RSA, Unsupported::Scheme(Scheme::Sha1)),
        (MD5_RSA, Unsupported::Scheme(Scheme::Md5)),
        (PSS_SHA256, Unsupported::Scheme(Scheme::RsaPssCertificate)),
        (SHA224_RSA, Unsupported::Algorithm(Algorithm::Other)),
    ];
    for (algorithm, cause) in cases {
        let relabelled = with_field(leaf, ALGORITHM_FIELD, algorithm);
        assert_eq!(check(&[&relabelled, issuer], &issuer_as_root(CURL)), Err(cause.into()), "{cause:?}");
    }
}

#[test]
fn rsa_certificates_and_keys_cut_anywhere_refuse() {
    let [leaf, issuer, upper] = certificates(CURL)[..] else { panic!("not three") };
    for length in 0..leaf.len() {
        assert_eq!(check(&[&leaf[..length], issuer], &issuer_as_root(CURL)), Err(MALFORMED), "{length}");
    }
    for length in 0..upper.len() {
        assert_eq!(check(&[leaf, issuer, &upper[..length]], &roots()), Err(MALFORMED), "{length}");
    }
    let key = PublicKey::read(Certificate::read(issuer).unwrap().key_info).unwrap();
    let [signed, _, signature] = split(leaf);
    let rsa = verifier(Algorithm::Rsa);
    assert_eq!(rsa.verify(key.bytes, Scheme::RsaPkcs1(Hash::Sha256), signed, signature), Ok(()));
    for length in 0..key.bytes.len() {
        let cut = &key.bytes[..length];
        assert!(rsa.verify(cut, Scheme::RsaPkcs1(Hash::Sha256), signed, signature).is_err(), "{length}");
        assert!(LeafKey::copy(&PublicKey { algorithm: Algorithm::Rsa, bytes: cut }).is_err(), "{length}");
    }
    let longer = [key.bytes, &[0]].concat();
    assert_eq!(rsa.verify(&longer, Scheme::RsaPkcs1(Hash::Sha256), signed, signature), Err(MALFORMED));
}

/// The largest whole number whose cube is at most `target`.
pub fn cube_root(target: &U4096) -> U4096 {
    (0..=U4096::BITS / 3).rev().fold(U4096::ZERO, |root, bit| {
        let raised = root.bitor(&U4096::ONE.shl_vartime(bit));
        let (cube, over) = raised.wrapping_mul(&raised).mul_wide(&raised);
        if over == U4096::ZERO && cube <= *target { raised } else { root }
    })
}

/// Classic for exponent 3: short padding, garbage after the hash.
#[test]
fn a_low_exponent_forgery_with_trailing_garbage_is_refused() {
    let [leaf, issuer, ..] = certificates(CURL)[..] else { panic!("short chain") };
    let (modulus, _) = rsa_parts(issuer);
    let signed = split(leaf)[0];
    let prefix = [FORGED_START, SHA256_INFO, &Sha256::digest(signed)].concat();
    let highest = [&prefix[..], &vec![0xFF; 256 - prefix.len()]].concat();
    let target = U4096::from_be_slice(&[&[0; 256][..], &highest].concat());
    let forged = cube_root(&target);
    let cube = forged.wrapping_mul(&forged).wrapping_mul(&forged).to_be_bytes();
    assert_eq!(&cube[256..256 + prefix.len()], &prefix[..], "the forgery has the classic shape");
    let signature = &forged.to_be_bytes()[256..];
    assert!(signature < &modulus[..]);
    let cubed_issuer = with_field(issuer, KEY_FIELD, &key_info(&modulus, &[0x03]));
    let roots = [Root::of(&cubed_issuer).unwrap()];
    assert_eq!(check(&[&resigned(leaf, signature), &cubed_issuer], &roots), Err(Refusal::BadSignature));
}

/// The identifier must be rsaEncryption with NULL, exactly.
#[test]
fn rsa_key_identifiers_other_than_rsa_encryption_name_another_key() {
    let key = PrimeKey::new(2048, 65_537);
    let signature = key.sign(b"a transcript", Hash::Sha256);
    let rsa_oid = &RSA_KEY[..RSA_KEY.len() - 2];
    let pss_oid = [0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x0A];
    for (name, identifier) in [
        ("no NULL", rsa_oid.to_vec()),
        ("other parameters", [rsa_oid, &[0x04, 0x00]].concat()),
        ("NULL twice", [RSA_KEY, &[0x05, 0x00]].concat()),
        ("id-RSASSA-PSS", pss_oid.to_vec()),
    ] {
        let info = sequence(&[&sequence(&[&identifier]), &bit_string(&key.public())]);
        let read = PublicKey::read(&info).unwrap();
        assert_eq!(read.algorithm, Algorithm::Other, "{name}");
        let leaf = LeafKey::copy(&read).unwrap();
        let rsae = check_certificate_verify(&leaf, 0x0804, b"a transcript", &signature);
        assert_eq!(rsae, Err(Refusal::BadSignature), "{name}");
        let pss_key = check_certificate_verify(&leaf, 0x0809, b"a transcript", &signature);
        assert_eq!(pss_key, Err(Unsupported::Algorithm(Algorithm::Other).into()), "{name}");
    }
    let unused_bits = sequence(&[&sequence(&[RSA_KEY]), &tlv(0x03, &[&[0x01][..], &key.public()].concat())]);
    assert_eq!(PublicKey::read(&unused_bits).map(|read| read.algorithm), Err(MALFORMED));
}

#[test]
fn rsa_public_keys_out_of_der_refuse() {
    let key = PrimeKey::new(2048, 65_537);
    let signature = key.sign(b"a certificate", Hash::Sha256);
    let rsa = |bytes: &[u8]| {
        verifier(Algorithm::Rsa).verify(bytes, Scheme::RsaPkcs1(Hash::Sha256), b"a certificate", &signature)
    };
    assert_eq!(rsa(&key.public()), Ok(()));
    let fields = [integer(&key.modulus), integer(&key.exponent.to_be_bytes())];
    for (name, bytes, refusal) in [
        ("a SET", tlv(0x31, &fields.concat()), MALFORMED),
        ("a byte inside after", tlv(0x30, &[&fields.concat()[..], &[0x00]].concat()), MALFORMED),
        ("a byte after", [&key.public()[..], &[0x00]].concat(), MALFORMED),
        ("an empty modulus", tlv(0x30, &[&[0x02, 0x00][..], &fields[1]].concat()), MALFORMED),
        ("a long length", [&[0x30, 0x83, 0x00, 0x01, 0x0A][..], &key.public()[4..]].concat(), MALFORMED),
        ("the exponent first", tlv(0x30, &[&fields[1][..], &fields[0]].concat()), RsaKey::ShortModulus.into()),
    ] {
        assert_eq!(rsa(&bytes), Err(refusal), "{name}");
    }
}
