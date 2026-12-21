//! PKCS1-v1_5 blocks a low-exponent forgery could aim at.

use crypto_bigint::U4096;

use super::build::{oid, sequence, tlv};
use super::prime::{PrimeKey, digest_info, digits, hash_of, hash_oid, number, pkcs1_block, reference};
use super::rsa::cube_root;
use super::*;

/// What an issuer signs, here.
const MESSAGE: &[u8] = b"the signed part of a certificate";
const NULL: &[u8] = &[0x05, 0x00];
const START: [u8; 2] = [0x00, 0x01];
/// Bit lengths: each width, its edges, and some past bytes.
const SIZES: [usize; 7] = [2048, 2049, 2055, 3072, 3073, 4095, 4096];
/// Exponents the passing signatures take in turn.
const EXPONENTS: [u32; 3] = [3, 65_537, 0x1_FFFF];
/// Where each malformed block is signed, with each hash.
const MALFORMED_BITS: [usize; 2] = [2048, 2049];
const MALFORMED_WIDEST_BITS: usize = 4096;
/// Cube-root forgeries a parser skipping trailing bytes would pass.
const LAX_PASSING_FORGERIES: usize = 12;
/// Signatures over changed messages, each pushed out of range.
const RANGE_ROUNDS: u32 = 64;

fn check(key: &PrimeKey, hash: Hash, message: &[u8], signature: &[u8]) -> Result<(), Refusal> {
    verifier(Algorithm::Rsa).verify(&key.public(), Scheme::RsaPkcs1(hash), message, signature)
}

/// The hash after `hash` in `HASHES`, wrapping.
fn other(hash: Hash) -> Hash {
    let at = HASHES.iter().position(|named| *named == hash).unwrap();
    HASHES[(at + 1) % HASHES.len()]
}

/// `START`, 0xFF padding, a zero, then `tail`, in `length` bytes.
fn padded(length: usize, tail: &[u8]) -> Vec<u8> {
    [&START[..], &vec![0xFF; length - START.len() - 1 - tail.len()], &[0x00], tail].concat()
}

/// DigestInfo forms, each wrong for `hash` over `digest`.
fn digest_infos(hash: Hash, digest: &[u8], random: &mut Random) -> Vec<(String, Vec<u8>)> {
    let identifier = oid(&hash_oid(hash));
    let algorithm = sequence(&[&identifier, NULL]);
    let octets = tlv(0x04, digest);
    let parameters = [
        ("NULL with contents", tlv(0x05, &[0x00])),
        ("parameters of garbage", tlv(0x04, &random.bytes(9))),
        ("long parameters of garbage", tlv(0x04, &random.bytes(120))),
        ("BOOLEAN parameters", vec![0x01, 0x01, 0xFF]),
        ("no NULL", Vec::new()),
        ("NULL twice", [NULL, NULL].concat()),
    ];
    let mut infos: Vec<(String, Vec<u8>)> = parameters
        .into_iter()
        .map(|(name, parameters)| (name.to_string(), sequence(&[&sequence(&[&identifier, &parameters]), &octets])))
        .collect();
    let (other, mut flipped) = (other(hash), digest.to_vec());
    flipped[digest.len() / 2] ^= 0x01;
    let long_identifier = tlv(0x06, &[&hash_oid(hash)[..], &[0x00]].concat());
    let outer_length = (algorithm.len() + octets.len()) as u8;
    let forms = [
        ("an element after the digest", sequence(&[&algorithm, &octets, &tlv(0x04, &random.bytes(16))])),
        ("long-form DigestInfo length", [&[0x30, 0x81, outer_length][..], &algorithm, &octets].concat()),
        ("long-form digest length", sequence(&[&algorithm, &[&[0x04, 0x81, digest.len() as u8][..], digest].concat()])),
        ("indefinite DigestInfo length", [&[0x30, 0x80][..], &algorithm, &octets, &[0x00, 0x00]].concat()),
        ("hash identifier a byte longer", sequence(&[&sequence(&[&long_identifier, NULL]), &octets])),
        ("digest a byte short", sequence(&[&algorithm, &tlv(0x04, &digest[..digest.len() - 1])])),
        ("digest a byte long", sequence(&[&algorithm, &tlv(0x04, &[digest, &[0x00]].concat())])),
        ("another hash's DigestInfo and digest", digest_info(other, &hash_of(other, &[MESSAGE]))),
        ("another hash's identifier, this digest", digest_info(other, digest)),
        ("a flipped digest bit", digest_info(hash, &flipped)),
        ("another message's digest", digest_info(hash, &hash_of(hash, &[b"another message"]))),
    ];
    infos.extend(forms.map(|(name, info)| (name.to_string(), info)));
    infos
}

/// The right DigestInfo with random bytes after it, padding shortened.
fn garbage_after(length: usize, info: &[u8], random: &mut Random) -> Vec<(String, Vec<u8>)> {
    let padding = length - info.len() - 3;
    let counts = [1, 2, 7, 8, padding - 8, padding - 7, padding - 1, padding];
    let mut block = |count: usize| padded(length, &[info, &random.bytes(count)].concat());
    counts.into_iter().map(|count| (format!("{count} bytes after the digest"), block(count))).collect()
}

/// The right block with its start, padding or place changed.
fn framing(good: &[u8], info: &[u8]) -> Vec<(String, Vec<u8>)> {
    let length = good.len();
    let padding = length - info.len() - 3;
    let mut blocks = Vec::new();
    for start in [[0x00, 0x02], [0x00, 0x00], [0x01, 0x01], [0x00, 0x81]] {
        blocks.push((format!("block type {start:02x?}"), [&start[..], &good[2..]].concat()));
    }
    for short in [0, 1, 7] {
        let block = [&START[..], &vec![0xFF; short], &[0x00], info, &vec![0; padding - short]].concat();
        blocks.push((format!("{short} padding bytes, zeros after"), block));
    }
    for (name, at, value) in [
        ("first padding byte FE", 2, 0xFE),
        ("middle padding byte 00", 2 + padding / 2, 0x00),
        ("last padding byte FE", 1 + padding, 0xFE),
        ("separator FF", 2 + padding, 0xFF),
        ("separator 01", 2 + padding, 0x01),
    ] {
        let mut block = good.to_vec();
        block[at] = value;
        blocks.push((name.to_string(), block));
    }
    blocks.push(("leading zero dropped, zero appended".into(), [&good[1..], &[0x00]].concat()));
    blocks.push(("extra leading zero, last byte cut".into(), [&[0x00][..], &good[..length - 1]].concat()));
    blocks.push((
        "extra leading zero, padding a byte short".into(),
        [&[0x00][..], &pkcs1_block(length - 1, info)].concat(),
    ));
    blocks
}

/// Every `length`-byte block other than `hash`'s over `digest`.
fn malformed(length: usize, hash: Hash, digest: &[u8], random: &mut Random) -> Vec<(String, Vec<u8>)> {
    let info = digest_info(hash, digest);
    let good = pkcs1_block(length, &info);
    let mut blocks = garbage_after(length, &info, random);
    blocks.extend(digest_infos(hash, digest, random).into_iter().map(|(name, info)| (name, padded(length, &info))));
    blocks.extend(framing(&good, &info));
    for (name, block) in &blocks {
        assert_eq!(block.len(), length, "{name}");
        assert_ne!(*block, good, "{name}");
    }
    blocks
}

/// Whether a parser ignoring bytes after the digest passes `opened`.
fn passes_a_lax_parser(opened: &[u8], info: &[u8]) -> bool {
    let Some(rest) = opened.strip_prefix(&START) else { return false };
    let padding = rest.iter().take_while(|byte| **byte == 0xFF).count();
    rest[padding..].strip_prefix(&[0x00]).is_some_and(|tail| tail.starts_with(info))
}

#[test]
fn pkcs1_signatures_pass_at_every_size_hash_and_exponent() {
    for (at, bits) in SIZES.into_iter().enumerate() {
        for (round, hash) in HASHES.into_iter().enumerate() {
            let exponent = EXPONENTS[(at + round) % EXPONENTS.len()];
            let key = PrimeKey::new(bits, exponent);
            let signature = key.sign(MESSAGE, hash);
            assert_eq!(check(&key, hash, MESSAGE, &signature), Ok(()), "{bits} bits, {hash:?}, e {exponent}");
            assert_eq!(check(&key, other(hash), MESSAGE, &signature), Err(Refusal::BadSignature));
            assert_eq!(check(&key, hash, b"another message", &signature), Err(Refusal::BadSignature));
            let pss = verifier(Algorithm::Rsa).verify(&key.public(), Scheme::RsaPss(hash), MESSAGE, &signature);
            assert_eq!(pss, Err(Refusal::BadSignature), "{bits} bits, {hash:?} as PSS");
        }
    }
}

/// Signs each malformed block it can; counts those it cannot.
fn refuse_malformed(bits: usize, hashes: &[Hash], random: &mut Random) -> usize {
    let key = PrimeKey::new(bits, 3);
    let mut unsignable = 0;
    for hash in hashes {
        for (name, block) in malformed(key.length(), *hash, &hash_of(*hash, &[MESSAGE]), random) {
            let Some(signature) = key.try_raw(&block) else {
                unsignable += 1;
                continue;
            };
            assert_eq!(check(&key, *hash, MESSAGE, &signature), Err(Refusal::BadSignature), "{bits}, {hash:?}: {name}");
        }
    }
    unsignable
}

#[test]
fn every_malformed_pkcs1_block_is_refused() {
    let mut random = Random(0xABCD_0123_4567_89EF);
    for bits in MALFORMED_BITS {
        let unsignable = refuse_malformed(bits, &HASHES, &mut random);
        // One block per hash opens 01 FF, above 2049-bit moduli.
        assert_eq!(unsignable, if bits % 8 == 1 { HASHES.len() } else { 0 }, "{bits}");
    }
}

#[test]
fn every_malformed_pkcs1_block_is_refused_at_the_widest_modulus() {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    assert_eq!(refuse_malformed(MALFORMED_WIDEST_BITS, &[Hash::Sha256], &mut random), 0);
}

/// With exponent 3, a cube root signs any block.
#[test]
fn cube_root_forgeries_of_every_shape_are_refused() {
    let key = PrimeKey::new(4096, 3);
    let mut random = Random(0x0C0B_E0F0_0D5E_ED00);
    let mut lax_passing = 0;
    for hash in HASHES {
        let digest = hash_of(hash, &[MESSAGE]);
        for (name, block) in malformed(key.length(), hash, &digest, &mut random) {
            let root = cube_root(&number::<{ U4096::LIMBS }>(&block));
            let signature = digits(&root, key.length());
            let opened = reference(&key.modulus, &[3], &signature);
            lax_passing += usize::from(passes_a_lax_parser(&opened, &digest_info(hash, &digest)));
            assert_eq!(check(&key, hash, MESSAGE, &signature), Err(Refusal::BadSignature), "{hash:?}: {name}");
        }
    }
    assert_eq!(lax_passing, LAX_PASSING_FORGERIES);
}

#[test]
fn signatures_plus_the_modulus_or_out_of_length_refuse() {
    let key = PrimeKey::new(2049, 65_537);
    let (hash, mut leading_zeros) = (Hash::Sha256, 0);
    for round in 0..RANGE_ROUNDS {
        let message = [MESSAGE, &round.to_be_bytes()].concat();
        let signature = key.sign(&message, hash);
        assert_eq!(check(&key, hash, &message, &signature), Ok(()));
        let wide = |bytes: &[u8]| number::<{ U4096::LIMBS }>(bytes);
        let plus_modulus = digits(&wide(&signature).wrapping_add(&wide(&key.modulus)), key.length());
        assert_eq!(check(&key, hash, &message, &plus_modulus), Err(Refusal::BadSignature), "{round}: s + n");
        let longer = [&[0x00][..], &signature].concat();
        assert_eq!(check(&key, hash, &message, &longer), Err(Refusal::BadSignature), "{round}: zero added");
        if let Some(shorter) = signature.strip_prefix(&[0x00]) {
            leading_zeros += 1;
            assert_eq!(check(&key, hash, &message, shorter), Err(Refusal::BadSignature), "{round}: zero cut");
        }
    }
    assert!(leading_zeros > 0);
    let (mut below, mut one) = (key.modulus.clone(), vec![0; key.length()]);
    *below.last_mut().unwrap() -= 1;
    *one.last_mut().unwrap() = 1;
    let edges = [key.modulus.clone(), below, vec![0; key.length()], one, vec![0xFF; key.length()], Vec::new()];
    for (at, signature) in edges.iter().enumerate() {
        assert_eq!(check(&key, hash, MESSAGE, signature), Err(Refusal::BadSignature), "edge {at}");
    }
}

/// One RSA root in Mozilla's list has this exponent.
#[test]
fn the_exponent_43147_verifies() {
    let key = PrimeKey::new(2048, 43_147);
    assert_eq!(check(&key, Hash::Sha256, MESSAGE, &key.sign(MESSAGE, Hash::Sha256)), Ok(()));
}
