//! Which refusal answers, when a sender can steer it.

use super::build::{Spec, TestKey, basic_constraints, bit_string, extension, integer, seal, sequence, tlv};
use super::key::PublicKey;
use super::prime::{PrimeKey, RSA_KEY, rsa_algorithm};
use super::rsa::{PSS_SHA256, SHA1_RSA, rsa_parts};
use super::*;

const HOST: &str = "files.example.com";
const ROOT: &str = "Test Root";
const AUTHORITY: &str = "Test Authority";
const NAME_CONSTRAINTS_ID: &[u8] = &[0x55, 0x1D, 0x1E];
const BASIC_CONSTRAINTS_ID: &[u8] = &[0x55, 0x1D, 0x13];
/// A P-521 key's identifier, which no implementation takes.
const P521_KEY: &[u8] =
    &[0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x23];
/// Random signatures below the modulus a forged leaf tries.
const FORGED_RANDOM: usize = 4;

fn check(chain: &[&[u8]], host: &str, roots: &[Root<'_>]) -> Result<(), Refusal> {
    check_chain(chain, host, roots, &[], CAPTURED).map(|_| ())
}

/// A captured root whose key is RSA, whole.
fn rsa_root() -> &'static [u8] {
    let is_rsa = |root: &&[u8]| PublicKey::read(Root::of(root).unwrap().key).unwrap().algorithm == Algorithm::Rsa;
    certificates(ROOTS).into_iter().find(is_rsa).unwrap()
}

fn rsa_root_subject() -> &'static [u8] {
    Root::of(rsa_root()).unwrap().subject
}

/// `signed` with issuer and subject Names replaced by raw DER.
fn renamed(signed: &[u8], issuer: Option<&[u8]>, subject: Option<&[u8]>) -> Vec<u8> {
    let outer = cursor::only(signed, 0x30).unwrap();
    let mut parts: Vec<Vec<u8>> = Cursor::new(outer.value).unwrap().map(|part| part.unwrap().whole.to_vec()).collect();
    if let Some(issuer) = issuer {
        parts[3] = issuer.to_vec();
    }
    if let Some(subject) = subject {
        parts[5] = subject.to_vec();
    }
    sequence(&parts.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// An authority named `subject` under `issuer`, carrying `key_info`.
fn decoy(subject: &[u8], issuer: &[u8], key_info: &[u8]) -> Vec<u8> {
    let signer = TestKey::p256(67);
    let mut decoy = Spec::authority("Decoy", "Decoy", &signer);
    decoy.key_info = Some(key_info.to_vec());
    seal(&renamed(&decoy.signed(&signer), Some(issuer), Some(subject)), &signer, Hash::Sha256)
}

fn p521_key_info() -> Vec<u8> {
    sequence(&[&sequence(&[P521_KEY]), &bit_string(&[0x04; 133])])
}

/// A P-521-keyed authority named `subject`, under a captured RSA root.
fn other_decoy(subject: &[u8]) -> Vec<u8> {
    decoy(subject, rsa_root_subject(), &p521_key_info())
}

/// A SubjectPublicKeyInfo of an RSAPublicKey from its two numbers.
pub fn rsa_key_info(modulus: &[u8], exponent: &[u8]) -> Vec<u8> {
    sequence(&[&sequence(&[RSA_KEY]), &bit_string(&sequence(&[&integer(modulus), &integer(exponent)]))])
}

/// A leaf for github.com under `issuer`, labelled `algorithm`, with `signature`.
fn forged_leaf(issuer: &[u8], algorithm: &[u8], signature: &[u8]) -> Vec<u8> {
    let attacker = TestKey::p256(66);
    let spec = Spec::leaf("github.com", "Forged", &attacker);
    let leaf = seal(&renamed(&spec.signed(&attacker), Some(issuer), None), &attacker, Hash::Sha256);
    resigned(&with_field(&leaf, ALGORITHM_FIELD, algorithm), signature)
}

#[test]
fn name_limits_on_an_authority_refuse_however_marked() {
    let (root_key, authority_key, leaf_key) = (TestKey::p256(1), TestKey::p256(2), TestKey::p256(3));
    let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
    let roots = [Root::of(&root).unwrap()];
    let leaf = Spec::leaf(HOST, AUTHORITY, &leaf_key).signed_by(&authority_key);
    let subtree = sequence(&[&tlv(0x82, b"example.org")]);
    let limits = |is_critical: bool| extension(NAME_CONSTRAINTS_ID, is_critical, &sequence(&[&tlv(0xA0, &subtree)]));
    let plain = Spec::authority(AUTHORITY, ROOT, &authority_key).signed_by(&root_key);
    assert_eq!(check(&[&leaf, &plain], HOST, &roots), Ok(()));
    for is_critical in [false, true] {
        let limited = Spec::authority(AUTHORITY, ROOT, &authority_key).with(limits(is_critical)).signed_by(&root_key);
        assert_eq!(check(&[&leaf, &limited], HOST, &roots), Err(Unsupported::NameConstraints.into()), "{is_critical}");
        let limited_leaf = Spec::leaf(HOST, AUTHORITY, &leaf_key).with(limits(is_critical)).signed_by(&authority_key);
        assert_eq!(check(&[&limited_leaf, &plain], HOST, &roots), Err(Unsupported::NameConstraints.into()));
    }
}

/// Labelled RSA, each forgery reaches the arithmetic and fails there.
#[test]
fn a_leaf_forged_under_an_rsa_root_is_a_bad_signature() {
    let roots = roots();
    let subject = rsa_root_subject();
    let (modulus, _) = rsa_parts(rsa_root());
    let issued = certificates(GITHUB_CONTENT).into_iter().map(|sent| Certificate::read(sent).unwrap());
    let moved = issued.into_iter().find(|read| read.issuer == subject).unwrap().signature.to_vec();
    assert_eq!(moved.len(), modulus.len());
    let mut random = Random(0x0F0E_0D0C_0B0A_0908);
    let mut signatures: Vec<Vec<u8>> = (0..FORGED_RANDOM).map(|_| random.below_number(&modulus)).collect();
    let (mut one, mut below) = (vec![0; modulus.len()], modulus.clone());
    *one.last_mut().unwrap() = 1;
    *below.last_mut().unwrap() -= 1;
    signatures.extend([vec![0; modulus.len()], one, below, moved]);
    for hash in HASHES {
        for (at, signature) in signatures.iter().enumerate() {
            let forged = forged_leaf(subject, &rsa_algorithm(hash), signature);
            assert_eq!(check(&[&forged], "github.com", &roots), Err(Refusal::BadSignature), "{hash:?} {at}");
        }
    }
    let pss = forged_leaf(subject, PSS_SHA256, &signatures[0]);
    assert_eq!(check(&[&pss], "github.com", &roots), Err(Unsupported::Scheme(Scheme::RsaPssCertificate).into()));
    assert_eq!(check(&certificates(GITHUB_CONTENT), "raw.githubusercontent.com", &roots), Ok(()));
    let issuer = Certificate::read(certificates(GITHUB)[1]).unwrap().subject;
    let attacker = TestKey::p256(66);
    let spec = Spec::leaf("github.com", "Forged", &attacker);
    let under_p256 = seal(&renamed(&spec.signed(&attacker), Some(issuer), None), &attacker, Hash::Sha256);
    assert_eq!(check(&[&under_p256], "github.com", &issuer_as_root(GITHUB)), Err(Refusal::BadSignature));
}

/// Another kind's scheme fails before the RSA key is read.
#[test]
fn another_kinds_scheme_refuses_before_the_rsa_key_is_read() {
    let rsa = verifier(Algorithm::Rsa);
    for key in [&[][..], &[0x30, 0x00], &[0xFF; 600]] {
        for scheme in [Scheme::Ecdsa(Hash::Sha256), Scheme::Ed25519] {
            assert_eq!(rsa.verify(key, scheme, b"anything", &[]), Err(Refusal::BadSignature), "{scheme:?}");
        }
    }
}

#[test]
fn rsa_chains_made_here_pass_and_other_keys_refuse() {
    let (root_key, leaf_key, other_key) =
        (TestKey::rsa(4096, 65_537), TestKey::rsa(2048, 3), TestKey::rsa(4095, 65_537));
    let mut root = Spec::authority(ROOT, ROOT, &root_key);
    root.hash = Hash::Sha512;
    let root = root.signed_by(&root_key);
    let roots = [Root::of(&root).unwrap()];
    for hash in HASHES {
        let mut leaf = Spec::leaf(HOST, ROOT, &leaf_key);
        leaf.hash = hash;
        let key = check_chain(&[&leaf.signed_by(&root_key)], HOST, &roots, &[], CAPTURED).map(|key| key.algorithm());
        assert_eq!(key, Ok(Algorithm::Rsa), "{hash:?}");
        assert_eq!(check(&[&leaf.signed_by(&other_key)], HOST, &roots), Err(Refusal::BadSignature), "{hash:?}");
    }
}

#[test]
fn the_host_and_the_leafs_expiry_answer_before_any_path() {
    let roots = roots();
    assert_eq!(check(&certificates(CURL), "github.com", &roots), Err(Refusal::WrongName));
    let chain = certificates(GITHUB);
    let after = not_after(chain[0]) + 1;
    assert_eq!(check_chain(&chain, "github.com", &roots, &[], after).map(|_| ()), Err(Refusal::Expired));
    assert_eq!(check_chain(&chain, "github.com", &[], &[], after).map(|_| ()), Err(Refusal::Expired));
}

/// Decoy keys, and what each answers alone for RSA leaves.
fn decoy_kinds() -> Vec<(&'static str, Vec<u8>, Refusal)> {
    let rsa = PrimeKey::new(2048, 65_537);
    vec![
        ("P-521", p521_key_info(), Unsupported::Algorithm(Algorithm::Other).into()),
        ("RSA too short", rsa_key_info(&[0xC1; 128], &[0x01, 0x00, 0x01]), RsaKey::ShortModulus.into()),
        ("RSA exponent one", rsa_key_info(&rsa.modulus, &[0x01]), RsaKey::SmallExponent.into()),
        ("RSA malformed", sequence(&[&sequence(&[RSA_KEY]), &bit_string(&[0x30; 270])]), MALFORMED),
        ("RSA another key", rsa.key_info(), Refusal::BadSignature),
        ("P-384", TestKey::p384(69).key_info(), Refusal::BadSignature),
        ("Ed25519", TestKey::ed25519(70).key_info(), Refusal::BadSignature),
        ("P-256", TestKey::p256(71).key_info(), Refusal::BadSignature),
    ]
}

/// Decoys share the real issuer's name and go either side.
#[test]
fn decoys_of_every_kind_neither_pass_nor_hide_a_bad_signature() {
    let roots = roots();
    for (host, chain) in [("github.com", GITHUB), ("curl.se", CURL)] {
        let sent = certificates(chain);
        let (leaf, issuer, rest) = (sent[0], sent[1], &sent[2..]);
        let is_rsa_leaf = matches!(Certificate::read(leaf).unwrap().scheme, Scheme::RsaPkcs1(_));
        let subject = Certificate::read(issuer).unwrap().subject;
        let mut broken = leaf.to_vec();
        *broken.last_mut().unwrap() ^= 0x01;
        for (name, key_info, under_rsa) in decoy_kinds() {
            for (place, upper) in [("under a root", rsa_root_subject()), ("self-issued", subject)] {
                let decoy = decoy(subject, upper, &key_info);
                for first in [leaf, &broken[..]] {
                    let expected = if first == leaf { Ok(()) } else { Err(Refusal::BadSignature) };
                    for pair in [[issuer, &decoy[..]], [&decoy[..], issuer]] {
                        let chain = [&[first][..], &pair, rest].concat();
                        assert_eq!(check(&chain, host, &roots), expected, "{host}: {name} {place}");
                    }
                }
                let alone = match under_rsa {
                    Refusal::Unsupported(Unsupported::Algorithm(_)) if upper == subject => Untrusted::NoRoot.into(),
                    Refusal::Unsupported(Unsupported::Algorithm(_)) => Refusal::BadSignature,
                    refusal if is_rsa_leaf => refusal,
                    _ => Refusal::BadSignature,
                };
                assert_eq!(check(&[leaf, &decoy], host, &roots), Err(alone), "{host}: {name} {place} alone");
            }
        }
    }
}

/// Found past the issuer's own checks, these outrank its expiry.
#[test]
fn an_unsupported_scheme_or_rsa_key_outranks_an_expired_issuer() {
    let (root_key, authority_key, leaf_key) = (TestKey::p256(1), TestKey::rsa(2048, 65_537), TestKey::p256(3));
    let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
    let roots = [Root::of(&root).unwrap()];
    let authority = |key_info: Option<Vec<u8>>, not_after: u64| {
        let mut spec = Spec::authority(AUTHORITY, ROOT, &authority_key);
        (spec.key_info, spec.not_after) = (key_info, not_after);
        spec.signed_by(&root_key)
    };
    let (valid, expired) = (authority(None, CAPTURED + 1), authority(None, CAPTURED - 1));
    let short = authority(Some(rsa_key_info(&[0xC1; 128], &[0x01, 0x00, 0x01])), CAPTURED + 1);
    let other = authority(Some(p521_key_info()), CAPTURED + 1);
    let leaf = Spec::leaf(HOST, AUTHORITY, &leaf_key).signed_by(&authority_key);
    let sha1_leaf = with_field(&leaf, ALGORITHM_FIELD, SHA1_RSA);
    assert_eq!(check(&[&leaf, &valid], HOST, &roots), Ok(()));
    let cases: [(&[u8], &[u8], Refusal); 2] =
        [(&leaf, &short, RsaKey::ShortModulus.into()), (&sha1_leaf, &valid, Unsupported::Scheme(Scheme::Sha1).into())];
    for (first, upper, refusal) in cases {
        assert_eq!(check(&[first, upper], HOST, &roots), Err(refusal));
        assert_eq!(check(&[first, &expired], HOST, &roots), Err(Refusal::Expired));
        for pair in [[upper, &expired[..]], [&expired[..], upper]] {
            assert_eq!(check(&[&[first][..], &pair].concat(), HOST, &roots), Err(refusal), "{refusal:?}");
        }
    }
    for pair in [[&other[..], &short[..]], [&short[..], &other[..]]] {
        let chain = [&[&leaf[..]][..], &pair].concat();
        assert_eq!(check(&chain, HOST, &roots), Err(Unsupported::Algorithm(Algorithm::Other).into()));
    }
}

#[test]
fn a_decoy_can_make_a_chain_read_worse_but_never_pass() {
    let roots = roots();
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let issuer_subject = Certificate::read(issuer).unwrap().subject;
    let signer = TestKey::p256(68);
    let p256_decoy = Spec::authority("Decoy", "Decoy", &signer).signed(&signer);
    let p256_decoy = seal(&renamed(&p256_decoy, Some(issuer_subject), Some(issuer_subject)), &signer, Hash::Sha256);
    let other_decoy = other_decoy(issuer_subject);
    for decoy in [&p256_decoy, &other_decoy] {
        assert_eq!(check(&[leaf, issuer, decoy], "github.com", &roots), Ok(()));
        assert_eq!(check(&[leaf, decoy, issuer], "github.com", &roots), Ok(()));
    }
    let is_sectigo = |root: &Root<'_>| root.subject.windows(7).any(|part| part == b"Sectigo");
    let others: Vec<Root<'_>> = roots.iter().copied().filter(|root| !is_sectigo(root)).collect();
    assert_eq!(check(&[leaf, issuer], "github.com", &others), Err(Untrusted::NoRoot.into()));
    for decoy in [&p256_decoy, &other_decoy] {
        assert_eq!(check(&[leaf, issuer, decoy], "github.com", &others), Err(Refusal::BadSignature));
        assert_eq!(check(&[leaf, decoy, issuer], "github.com", &others), Err(Refusal::BadSignature));
    }
}

/// Stricter than RFC 5280, which skips self-issued authorities.
#[test]
fn a_self_issued_authority_counts_toward_path_length() {
    let (root_key, authority_key, renewed_key, leaf_key) =
        (TestKey::p256(1), TestKey::p256(2), TestKey::p256(4), TestKey::p256(3));
    let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
    let roots = [Root::of(&root).unwrap()];
    let renewed = Spec::authority(AUTHORITY, AUTHORITY, &renewed_key).signed_by(&authority_key);
    let leaf = Spec::leaf(HOST, AUTHORITY, &leaf_key).signed_by(&renewed_key);
    let upper = |most: u8| {
        let spec = Spec::authority(AUTHORITY, ROOT, &authority_key).without(BASIC_CONSTRAINTS_ID);
        spec.with(basic_constraints(true, Some(most))).signed_by(&root_key)
    };
    assert_eq!(check(&[&leaf, &renewed, &upper(1)], HOST, &roots), Ok(()));
    assert_eq!(check(&[&leaf, &renewed], HOST, &roots), Err(Untrusted::NoRoot.into()));
    assert_eq!(check(&[&leaf, &renewed, &upper(0)], HOST, &roots), Err(Refusal::BadSignature));
    assert_eq!(check(&[&leaf, &upper(0), &renewed], HOST, &roots), Err(Refusal::BadSignature));
}

#[test]
fn a_self_signed_authority_outside_the_list_reaches_no_root() {
    let (stray_key, leaf_key) = (TestKey::p256(5), TestKey::p256(3));
    let stray = Spec::authority(AUTHORITY, AUTHORITY, &stray_key).signed_by(&stray_key);
    let leaf = Spec::leaf(HOST, AUTHORITY, &leaf_key).signed_by(&stray_key);
    let root_key = TestKey::p256(1);
    let root = Spec::authority(ROOT, ROOT, &root_key).signed_by(&root_key);
    assert_eq!(check(&[&leaf, &stray], HOST, &[Root::of(&root).unwrap()]), Err(Untrusted::NoRoot.into()));
    assert_eq!(check(&[&leaf, &stray], HOST, &[Root::of(&stray).unwrap()]), Ok(()));
}
