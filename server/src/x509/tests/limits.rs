//! Size and count limits, and input cut or changed anywhere.

use super::build::{Spec, TestKey, extension};
use super::*;

const HOST: &str = "files.example.com";
/// A private-use identifier for padding extensions.
const PADDING_ID: &[u8] = &[0x2B, 0x06, 0x01, 0x04, 0x01, 0x7F];
const NAMES_ID: &[u8] = &[0x55, 0x1D, 0x11];
/// Host sizes in bytes; console pointers are half as wide.
const SIZES_MAX: [(&str, usize); 6] = [
    ("LeafKey", 536),
    ("Certificate", 160),
    ("Sent", 1_280),
    ("Result<LeafKey, Refusal>", 536),
    ("Passed", 64),
    // Every kept chain, however many sites are asked.
    ("Kept", 464),
];

fn check(chain: &[&[u8]], host: &str, roots: &[Root<'_>]) -> Result<(), Refusal> {
    check_chain(chain, host, roots, &[], CAPTURED).map(|_| ())
}

/// A root, and a leaf `spec` it signed.
fn signed_leaf(spec: impl FnOnce(&TestKey) -> Spec<'_>) -> (Vec<u8>, Vec<u8>) {
    let root_key = TestKey::p256(1);
    let leaf_key = TestKey::p256(3);
    let root = Spec::authority("Test Root", "Test Root", &root_key).signed_by(&root_key);
    (root, spec(&leaf_key).signed_by(&root_key))
}

#[test]
fn a_certificate_cut_at_any_length_is_refused() {
    let [leaf, issuer, top] = certificates(GITHUB)[..] else { panic!("not three") };
    let biggest = certificates(AZURE_BLOB)[0];
    let roots = roots();
    let issuer_root = issuer_as_root(GITHUB);
    for length in 0..leaf.len() {
        assert_eq!(check(&[&leaf[..length], issuer], "github.com", &issuer_root), Err(MALFORMED), "{length}");
    }
    for length in 0..issuer.len() {
        assert_eq!(check(&[leaf, &issuer[..length], top], "github.com", &roots), Err(MALFORMED), "{length}");
        assert_eq!(Root::of(&issuer[..length]), Err(MALFORMED), "{length}");
    }
    for length in 0..biggest.len() {
        let found = check(&[&biggest[..length]], "apotrisstorage.blob.core.windows.net", &roots);
        assert_eq!(found, Err(MALFORMED), "{length}");
    }
}

#[test]
fn a_certificate_with_bytes_after_it_is_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let longer = [leaf, &[0]].concat();
    assert_eq!(check(&[&longer, issuer], "github.com", &issuer_as_root(GITHUB)), Err(MALFORMED));
}

#[test]
fn no_single_changed_byte_of_a_leaf_passes() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let roots = issuer_as_root(GITHUB);
    for at in 0..leaf.len() {
        let mut changed = leaf.to_vec();
        changed[at] ^= 0x5A;
        assert!(check(&[&changed, issuer], "github.com", &roots).is_err(), "{at}");
    }
}

#[test]
fn chains_past_the_count_or_byte_limit_are_refused() {
    let [leaf, issuer, ..] = certificates(GITHUB)[..] else { panic!("short chain") };
    let roots = issuer_as_root(GITHUB);
    let mut chain = vec![leaf];
    chain.extend([issuer; CHAIN_CERTS_MAX - 1]);
    assert_eq!(check(&chain, "github.com", &roots), Ok(()));
    chain.push(issuer);
    assert_eq!(check(&chain, "github.com", &roots), Err(TOO_LARGE));
    let biggest = certificates(AZURE_BLOB)[0];
    let heavy = [biggest; 5];
    assert!(heavy.iter().map(|certificate| certificate.len()).sum::<usize>() > CHAIN_BYTES_MAX);
    assert_eq!(check(&heavy, "apotrisstorage.blob.core.windows.net", &roots), Err(TOO_LARGE));
    assert_eq!(check(&[], "github.com", &roots), Err(Refusal::NoCertificate));
}

#[test]
fn a_certificate_past_the_byte_limit_is_refused() {
    let padded = |bytes: usize| {
        signed_leaf(|key| Spec::leaf(HOST, "Test Root", key).with(extension(PADDING_ID, false, &vec![0; bytes])))
    };
    let (_, plain) = padded(0);
    let under = CERT_BYTES_MAX - plain.len() - 64;
    let (root, near) = padded(under);
    assert!(near.len() <= CERT_BYTES_MAX && near.len() > CERT_BYTES_MAX - 128);
    assert_eq!(check(&[&near], HOST, &[Root::of(&root).unwrap()]), Ok(()));
    let (root, over) = padded(under + 128);
    assert!(over.len() > CERT_BYTES_MAX);
    assert_eq!(check(&[&over], HOST, &[Root::of(&root).unwrap()]), Err(TOO_LARGE));
}

#[test]
fn names_past_the_limit_are_refused() {
    let hosts: Vec<String> = (0..=NAMES_MAX).map(|at| format!("host{at}.example.com")).collect();
    let listed = |count: usize| {
        let names: Vec<&str> = hosts[..count].iter().map(String::as_str).collect();
        signed_leaf(|key| Spec::leaf(HOST, "Test Root", key).without(NAMES_ID).with(build::names(&names)))
    };
    let last = &hosts[NAMES_MAX - 1];
    let (root, most) = listed(NAMES_MAX);
    assert_eq!(check(&[&most], last, &[Root::of(&root).unwrap()]), Ok(()));
    let (root, over) = listed(NAMES_MAX + 1);
    assert_eq!(check(&[&over], last, &[Root::of(&root).unwrap()]), Err(TOO_LARGE));
}

#[test]
fn extensions_past_the_limit_are_refused() {
    let padded = |count: usize| {
        signed_leaf(|key| {
            let spec = Spec::leaf(HOST, "Test Root", key);
            let usual = spec.extensions.len();
            (usual..count).fold(spec, |spec, _| spec.with(extension(PADDING_ID, false, &[0x05, 0x00])))
        })
    };
    let (root, most) = padded(EXTENSIONS_MAX);
    assert_eq!(check(&[&most], HOST, &[Root::of(&root).unwrap()]), Ok(()));
    let (root, over) = padded(EXTENSIONS_MAX + 1);
    assert_eq!(check(&[&over], HOST, &[Root::of(&root).unwrap()]), Err(TOO_LARGE));
}

#[test]
fn the_values_a_check_holds_grow_no_larger() {
    let sizes = [
        size_of::<LeafKey>(),
        size_of::<Certificate<'static>>(),
        size_of::<Sent<'static>>(),
        size_of::<Result<LeafKey, Refusal>>(),
        size_of::<Passed<'static>>(),
        size_of::<Kept>(),
    ];
    for ((name, most), size) in SIZES_MAX.into_iter().zip(sizes) {
        assert!(size <= most, "{name}: {size} bytes");
    }
}
