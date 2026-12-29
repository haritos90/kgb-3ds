use ed25519_compact::{KeyPair, Seed};
use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;

/// A version file signed with the release key.
const SIGNED: &[u8] = b"0.29.0\t9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08\n";
const SIGNATURE: &str = "020da16d8de6ca72a8cb07fc7cee6648e1eaeedd7942d20f09d07e1ceaa2f734\
                         51deb1066bb07ec081dd3f536b11c445181055584e00ec11f8228e84aa57aa05";

fn bytes(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

/// Stands in for the release key, which stays private.
pub fn stand_in() -> KeyPair {
    KeyPair::from_seed(Seed::new([7; Seed::BYTES]))
}

/// The stand-in's public half.
pub fn stand_in_key() -> Key {
    Key(*stand_in().pk)
}

/// The stand-in's signature over `file`.
pub fn stand_in_signature(file: &[u8]) -> Vec<u8> {
    stand_in().sk.sign(file, None).to_vec()
}

#[test]
fn the_release_key_is_the_published_one() {
    assert_eq!(hex(&RELEASE_KEY.0), "5263099F429335F247B74F1D163630720188E6B6969F9ED30573425554F718FC");
}

#[test]
fn each_table_has_a_key_of_its_own() {
    assert_eq!(hex(&TABLE_KEY.0), "8D380C04E64F53FE48B861E198F74A7445C5E32A07D182363134448D46711517");
    assert_eq!(hex(&GAMES_KEY.0), "AE370DE0CD1E0D6D083B7ADDCDFACB74A0BFD5172C8C4D417ADAE745A531BFB8");
    assert_eq!(hex(&EXTRAS_KEY.0), "163CD684CB1104D78E227A23263BCD2CF72C49005B85BB1FD19128E7F081C3C4");
    assert_eq!(hex(&CORES_KEY.0), "1D748E80FC1B31FE086581B8A43AC5EF5D53716078B80AAEBBA9FF62EE4AE64C");
    assert_eq!(KEYS, Keys { release: RELEASE_KEY, table: TABLE_KEY, games: GAMES_KEY });
    for key in [TABLE_KEY, GAMES_KEY, EXTRAS_KEY, RETRO_KEY, CORES_KEY] {
        assert!(!key.has_signed(SIGNED, &bytes(SIGNATURE)));
        assert!(!key.has_signed(SIGNED, &stand_in_signature(SIGNED)));
    }
}

#[test]
fn a_release_signature_holds() {
    assert!(RELEASE_KEY.has_signed(SIGNED, &bytes(SIGNATURE)));
}

#[test]
fn a_changed_file_fails() {
    let mut changed = SIGNED.to_vec();
    changed[3] = b'3';
    assert!(!RELEASE_KEY.has_signed(&changed, &bytes(SIGNATURE)));
    assert!(!RELEASE_KEY.has_signed(&SIGNED[..SIGNED.len() - 1], &bytes(SIGNATURE)));
    assert!(!RELEASE_KEY.has_signed(&[SIGNED, b"\n"].concat(), &bytes(SIGNATURE)));
}

#[test]
fn a_changed_signature_fails() {
    let signature = bytes(SIGNATURE);
    for at in [0, 31, 32, 63] {
        let mut changed = signature.clone();
        changed[at] ^= 1;
        assert!(!RELEASE_KEY.has_signed(SIGNED, &changed), "byte {at}");
    }
    assert!(!RELEASE_KEY.has_signed(SIGNED, &signature[..SIGNATURE_BYTES - 1]));
    assert!(!RELEASE_KEY.has_signed(SIGNED, &[signature.as_slice(), &[0]].concat()));
}

#[test]
fn no_signature_fails() {
    assert!(!RELEASE_KEY.has_signed(SIGNED, &[]));
    assert!(!RELEASE_KEY.has_signed(SIGNED, &[0; SIGNATURE_BYTES]));
}

#[test]
fn another_keys_signature_fails() {
    let signature = stand_in_signature(SIGNED);
    assert!(stand_in_key().has_signed(SIGNED, &signature));
    assert!(!RELEASE_KEY.has_signed(SIGNED, &signature));
    assert!(!stand_in_key().has_signed(SIGNED, &bytes(SIGNATURE)));
}

#[test]
fn a_signed_version_line_vouches_for_its_package_alone() {
    let line = std::str::from_utf8(&SIGNED[..SIGNED.len() - 1]).unwrap();
    let release = Release::vouched(&RELEASE_KEY, line, &bytes(SIGNATURE)).unwrap();
    assert!(release.is_package(&Sha256::digest(b"test")) && !release.is_package(&Sha256::digest(b"other")));
    assert_eq!(release.version, Version { major: 0, minor: 29, micro: 0 });
    assert_eq!(Release::vouched(&RELEASE_KEY, &line.replace("0.29.0", "0.30.0"), &bytes(SIGNATURE)), None);
    assert_eq!(Release::vouched(&stand_in_key(), line, &bytes(SIGNATURE)), None);
    let unsplit = "0.29.0 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    assert_eq!(
        Release::vouched(&stand_in_key(), unsplit, &stand_in_signature(format!("{unsplit}\n").as_bytes())),
        None
    );
    let unnumbered = "next\t9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    let signature = stand_in_signature(format!("{unnumbered}\n").as_bytes());
    assert_eq!(Release::vouched(&stand_in_key(), unnumbered, &signature), None);
}
