use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;
use crate::failure::Failure;
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::wrap::kct::tests::{MemFile, build_kct_bytes, sample_exheader, valid_meta};
use crate::wrap::kct::{FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FLAG_NEW_3DS_ONLY};

fn hex_lower(bytes: &[u8]) -> String {
    hex(bytes).to_ascii_lowercase()
}

fn sample_tsv() -> String {
    let patches = "a".repeat(64);
    let kct_sha = "1".repeat(64);
    let code_sha = "2".repeat(64);
    let exh_sha = "3".repeat(64);
    let core2_kct = "4".repeat(64);
    format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\tpatches={patches}\n\
         core\tgambatte\t{kct_sha}\t5558272\t3066034\t2\t0x0011\tpath=gambatte.kct;code_blz_bytes=3063492;code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok=1;systems=gb,gbc\n\
         core\tsnes9x\t{core2_kct}\t6000000\t3192500\t1\t0x0013\tpath=snes9x.kct;code_blz_bytes=3190000;code_sha256={code_sha};exheader_sha256={exh_sha};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=abcdef1234567890abcdef1234567890abcdef12;license=Non-commercial;o3ds_ok=0;systems=snes\n"
    )
}

#[test]
fn verifies_ed25519_signature_and_parses_all_columns() {
    let tsv = sample_tsv();
    let sig = stand_in_signature(tsv.as_bytes());
    let key = stand_in_key();
    let manifest = Manifest::parse_signed(&key, tsv.as_bytes(), &sig).unwrap();
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.signed_at, 1_700_000_000);
    assert_eq!(manifest.ra_rev, "25c29457b6d21076e1c79d9b3b07d63945a24301");
    assert_eq!(manifest.patches_sha256, Some([0xAA; 32]));
    assert_eq!(manifest.cores.len(), 2);

    let gb = manifest.core("gambatte").unwrap();
    assert_eq!(gb.kct_sha256, [0x11; 32]);
    assert_eq!((gb.raw_bytes, gb.packed_bytes, gb.core_ver, gb.flags), (5_558_272, 3_066_034, 2, 0x0011));
    assert_eq!((gb.path.as_str(), gb.code_blz_bytes, gb.o3ds_ok), ("gambatte.kct", 3_063_492, true));
    assert_eq!(gb.systems, ["gb", "gbc"]);
    assert_eq!(manifest.cores_for_system("gbc").len(), 1);
    assert!(!manifest.core("snes9x").unwrap().o3ds_ok);

    // Tampered manifest or bad signature fails closed before parsing.
    let mut bad_sig = sig.clone();
    bad_sig[0] ^= 1;
    let err = Manifest::parse_signed(&key, tsv.as_bytes(), &bad_sig).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::PublishedSignatureWrong));
    let tampered = tsv.replace("o3ds_ok=1", "o3ds_ok=0");
    let err = Manifest::parse_signed(&key, tampered.as_bytes(), &sig).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::PublishedSignatureWrong));
}

#[test]
fn verifies_kct_against_its_signed_manifest_row() {
    let exheader = sample_exheader(&["APT:U", "ps:ps"], 0x03);
    let meta = valid_meta(2, "APT:U,ps:ps");
    let code = b"compressed-code-payload";
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let bytes = build_kct_bytes(2, flags, &meta, &exheader, code, 65_536);
    let kct = Kct::read_from(&mut MemFile(bytes.clone())).unwrap();
    let kct_sha: [u8; 32] = Sha256::digest(&bytes).into();
    let tsv = format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\t\n\
         core\tgambatte\t{}\t65536\t{}\t2\t0x0011\tpath=gambatte.kct;code_blz_bytes={};code_sha256={};exheader_sha256={};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok=1;systems=gb,gbc\n",
        hex_lower(&kct_sha),
        bytes.len(),
        code.len(),
        hex_lower(&kct.header.code_sha256),
        hex_lower(&kct.header.exheader_sha256),
    );
    let manifest = Manifest::parse(&tsv).unwrap();
    let entry = manifest.core("gambatte").unwrap();
    entry.verify_kct(&kct, &kct_sha).unwrap();

    let mut wrong_sha = kct_sha;
    wrong_sha[0] ^= 1;
    assert_eq!(Failure::carried(&entry.verify_kct(&kct, &wrong_sha).unwrap_err()), Some(Failure::HashMismatch));
}

#[test]
fn rejects_malformed_rows_schema_versions_traversal_and_flag_mismatches() {
    let base = sample_tsv();
    let cases = [
        base.replace("schema_version\t1", "schema_version\t2"),
        base.replace("meta\tsigned_at\t1700000000\t0\t0\t0\t0\t\n", ""),
        base.replace("path=gambatte.kct", "path=../gambatte.kct"),
        base.replace("path=gambatte.kct", "path=sub/gambatte.kct"),
        base.replace("path=gambatte.kct", "path=gambatte.cia"),
        base.replace("o3ds_ok=1", "o3ds_ok=0"),
        base.replace("0x0013", &format!("{:#06x}", FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC | 0x80)),
        base.replace("0x0013", &format!("{:#06x}", FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC)),
        base.replace("core\tgambatte", "unknown\tgambatte"),
        base.replace('\n', "\r\n"),
        format!(
            "{base}core\tgambatte\t{}\t1\t1\t1\t0x0011\tpath=a.kct;code_blz_bytes=1;code_sha256={};exheader_sha256={};ra_rev=25c2945;core_rev=c0d68b5;license=MIT;o3ds_ok=1;systems=gb\n",
            "1".repeat(64),
            "2".repeat(64),
            "3".repeat(64)
        ),
    ];
    for bad in cases {
        assert!(Manifest::parse(&bad).is_err(), "{bad}");
    }
    let new3ds_mismatch =
        base.replace("0x0011", &format!("{:#06x}", FLAG_BLZ_COMPRESSED | FLAG_NEW_3DS_ONLY | FLAG_HAS_EXHEADER_ACDESC));
    assert!(Manifest::parse(&new3ds_mismatch).is_err());

    // Reject dotfiles, signs, invalid packed sizes, and huge code.
    let strict_cases = [
        base.replace("path=gambatte.kct", "path=..kct"),
        base.replace("path=gambatte.kct", "path=.hidden.kct"),
        base.replace("path=gambatte.kct", "path=a..b.kct"),
        base.replace("0x0011", "0x+0011"),
        base.replace("0x0011", "+17"),
        base.replace("\t2\t0x0011", "\t+2\t0x0011"),
        base.replace("\t5558272\t", "\t+5558272\t"),
        base.replace("\t3066034\t", "\t+3066034\t"),
        base.replace("code_blz_bytes=3063492", "code_blz_bytes=+3063492"),
        base.replace("schema_version\t1", "schema_version\t+1"),
        base.replace("signed_at\t1700000000", "signed_at\t+1700000000"),
        base.replace("\t3066034\t", "\t1\t"),
        base.replace("\t3066034\t", "\t9999999\t"),
        base.replace("\t5558272\t", "\t67108865\t"),
        base.replace("code_blz_bytes=3063492", "code_blz_bytes=33554433").replace("\t3066034\t", "\t33556999\t"),
    ];
    for bad in strict_cases {
        assert!(Manifest::parse(&bad).is_err(), "{bad}");
    }
}
