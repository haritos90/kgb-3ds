//! The checker against captured chains and chains made here.

pub(crate) mod build;
mod captured;
mod carried;
mod handshake;
mod hostile;
mod limits;
mod made;
mod names;
mod p384;
mod pairings;
mod pkcs1;
mod powers;
pub(crate) mod prime;
mod pss;
mod refusals;
mod repeats;
mod rsa;
mod vectors;

use std::cell::Cell;

use super::cursor::Cursor;
use super::refusal::MALFORMED;
use super::*;

thread_local! {
    /// Path searches this test's thread made.
    pub(crate) static SEARCHES: Cell<usize> = const { Cell::new(0) };
}

/// The moment the chains were captured, in seconds since 1970.
pub(crate) const CAPTURED: u64 = 1_796_169_600;
/// Where the signed part holds the algorithm and the key.
const ALGORITHM_FIELD: usize = 2;
const KEY_FIELD: usize = 6;
/// The hashes every family of schemes here names.
const HASHES: [Hash; 3] = [Hash::Sha256, Hash::Sha384, Hash::Sha512];

/// The seven roots the captured chains end at, from Mozilla.
const ROOTS: &[u8] = include_bytes!("fixtures/roots.der");
const GITHUB: &[u8] = include_bytes!("fixtures/github.com.der");
const GITHUB_API: &[u8] = include_bytes!("fixtures/api.github.com.der");
const GBATEMP: &[u8] = include_bytes!("fixtures/gbatemp.net.der");
const DARKSEC: &[u8] = include_bytes!("fixtures/darksec.uk.der");
const LIBRETRO: &[u8] = include_bytes!("fixtures/buildbot.libretro.com.der");
const CLASSICUBE: &[u8] = include_bytes!("fixtures/cdn.classicube.net.der");
const GOOGLE_APIS: &[u8] = include_bytes!("fixtures/oauth2.googleapis.com.der");
const NIGHTLY: &[u8] = include_bytes!("fixtures/nightly.link.der");
const GITHUB_CONTENT: &[u8] = include_bytes!("fixtures/raw.githubusercontent.com.der");
const UNIVERSAL_DB: &[u8] = include_bytes!("fixtures/db.universal-team.net.der");
const SCUMMVM: &[u8] = include_bytes!("fixtures/buildbot.scummvm.org.der");
const DAVIDGOW: &[u8] = include_bytes!("fixtures/davidgow.net.der");
const CURL: &[u8] = include_bytes!("fixtures/curl.se.der");
const KURIBO: &[u8] = include_bytes!("fixtures/lolsnes.kuribo64.net.der");
const GITLAB: &[u8] = include_bytes!("fixtures/gitlab.com.der");
const S3: &[u8] = include_bytes!("fixtures/s3.amazonaws.com.der");
const AZURE_BLOB: &[u8] = include_bytes!("fixtures/apotrisstorage.blob.core.windows.net.der");
const MICROSOFT_LOGIN: &[u8] = include_bytes!("fixtures/login.microsoftonline.com.der");
const MICROSOFT_GRAPH: &[u8] = include_bytes!("fixtures/graph.microsoft.com.der");

/// Each captured host, its chain, and its leaf's key.
pub(crate) const HOSTS: [(&str, &[u8], Algorithm); 21] = [
    ("github.com", GITHUB, Algorithm::EcdsaP256),
    ("api.github.com", GITHUB_API, Algorithm::EcdsaP256),
    ("gbatemp.net", GBATEMP, Algorithm::EcdsaP256),
    ("darksec.uk", DARKSEC, Algorithm::EcdsaP256),
    ("buildbot.libretro.com", LIBRETRO, Algorithm::EcdsaP256),
    ("cdn.classicube.net", CLASSICUBE, Algorithm::EcdsaP256),
    ("oauth2.googleapis.com", GOOGLE_APIS, Algorithm::EcdsaP256),
    ("www.googleapis.com", GOOGLE_APIS, Algorithm::EcdsaP256),
    ("nightly.link", NIGHTLY, Algorithm::EcdsaP256),
    ("raw.githubusercontent.com", GITHUB_CONTENT, Algorithm::Rsa),
    ("release-assets.githubusercontent.com", GITHUB_CONTENT, Algorithm::Rsa),
    ("db.universal-team.net", UNIVERSAL_DB, Algorithm::Rsa),
    ("buildbot.scummvm.org", SCUMMVM, Algorithm::Rsa),
    ("davidgow.net", DAVIDGOW, Algorithm::Rsa),
    ("curl.se", CURL, Algorithm::Rsa),
    ("lolsnes.kuribo64.net", KURIBO, Algorithm::Rsa),
    ("gitlab.com", GITLAB, Algorithm::Rsa),
    ("s3.amazonaws.com", S3, Algorithm::Rsa),
    ("apotrisstorage.blob.core.windows.net", AZURE_BLOB, Algorithm::Rsa),
    ("login.microsoftonline.com", MICROSOFT_LOGIN, Algorithm::Rsa),
    ("graph.microsoft.com", MICROSOFT_GRAPH, Algorithm::Rsa),
];

/// The certificates a chain file holds, in the order sent.
pub(crate) fn certificates(chain: &[u8]) -> Vec<&[u8]> {
    Cursor::new(chain).unwrap().map(|element| element.unwrap().whole).collect()
}

/// The seven captured roots, as a caller hands them in.
pub(crate) fn roots() -> Vec<Root<'static>> {
    certificates(ROOTS).into_iter().map(|root| Root::of(root).unwrap()).collect()
}

/// The leaf's issuer in `chain`, as the only root.
fn issuer_as_root(chain: &[u8]) -> Vec<Root<'_>> {
    vec![Root::of(certificates(chain)[1]).unwrap()]
}

impl<'a> Roots<'a> {
    pub(crate) fn list(&self) -> &[Root<'a>] {
        &self.list
    }

    pub(crate) fn limited(&self) -> &[&'a [u8]] {
        &self.limited
    }
}

/// What `run` gives, and the path searches it made.
pub(crate) fn searches<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let before = SEARCHES.get();
    let ran = run();
    (ran, SEARCHES.get() - before)
}

/// Checks `chain` against new roots; a repeat must agree.
fn check_chain(
    chain: &[&[u8]],
    host: &str,
    roots: &[Root<'_>],
    limited: &[&[u8]],
    floor: u64,
) -> Result<LeafKey, Refusal> {
    let roots = Roots::new(roots.to_vec(), limited.to_vec());
    let (key, passed) = roots.check(chain, host, floor)?;
    passed.keep();
    let repeated = roots.check(chain, host, floor).map(|(key, passed)| (key, passed.searched()));
    assert_eq!((passed.searched(), repeated), (Searched::Now, Ok((key, Searched::Before))), "{host}");
    Ok(key)
}

/// The certificate's last valid moment.
pub(crate) fn not_after(certificate: &[u8]) -> u64 {
    Certificate::read(certificate).unwrap().not_after
}

/// `bytes` with the first `old` replaced by `new`.
fn replaced(bytes: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    let at = bytes.windows(old.len()).position(|window| window == old).unwrap();
    [&bytes[..at], new, &bytes[at + old.len()..]].concat()
}

/// A certificate's signed part, algorithm and signature bytes.
fn split(certificate: &[u8]) -> [&[u8]; 3] {
    let outer = cursor::only(certificate, 0x30).unwrap();
    let parts: Vec<_> = Cursor::new(outer.value).unwrap().map(Result::unwrap).collect();
    [parts[0].whole, parts[1].whole, cursor::whole_bytes(parts[2].value).unwrap()]
}

/// `certificate` with its signature replaced.
fn resigned(certificate: &[u8], signature: &[u8]) -> Vec<u8> {
    let [signed, algorithm, _] = split(certificate);
    build::sequence(&[signed, algorithm, &build::bit_string(signature)])
}

/// `certificate` with signed field `at` replaced, its signature kept.
fn with_field(certificate: &[u8], at: usize, value: &[u8]) -> Vec<u8> {
    let [signed, algorithm, signature] = split(certificate);
    let outer = cursor::only(signed, 0x30).unwrap();
    let mut fields: Vec<&[u8]> = Cursor::new(outer.value).unwrap().map(|field| field.unwrap().whole).collect();
    fields[at] = value;
    let algorithm = if at == ALGORITHM_FIELD { value } else { algorithm };
    build::sequence(&[&build::sequence(&fields), algorithm, &build::bit_string(signature)])
}

/// What a TLS 1.3 server signs over `transcript`.
pub(crate) fn content(transcript: &[u8]) -> Vec<u8> {
    [&[b' '; 64][..], b"TLS 1.3, server CertificateVerify\0", transcript].concat()
}

/// The bytes hex digits spell; blanks between them are skipped.
fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
    digits.chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}

/// A text fixture's lines after its first, which describes it.
fn fixture_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().skip(1)
}

/// A xorshift generator, so every run repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, most: usize) -> usize {
        (self.next() % most.max(1) as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }

    fn bytes(&mut self, length: usize) -> Vec<u8> {
        (0..length).map(|_| self.byte()).collect()
    }

    /// An odd big-endian number of exactly `bits` bits.
    fn odd(&mut self, bits: usize) -> Vec<u8> {
        let mut number = self.bytes(bits.div_ceil(8));
        let top_bits = bits - (number.len() - 1) * 8;
        number[0] = (number[0] & (0xFF >> (8 - top_bits))) | (1 << (top_bits - 1));
        *number.last_mut().unwrap() |= 1;
        number
    }

    /// A number below `modulus` and as long, big-endian.
    fn below_number(&mut self, modulus: &[u8]) -> Vec<u8> {
        let top_mask = u8::MAX >> modulus[0].leading_zeros();
        loop {
            let mut number = self.bytes(modulus.len());
            number[0] &= top_mask;
            if number.as_slice() < modulus {
                return number;
            }
        }
    }
}
