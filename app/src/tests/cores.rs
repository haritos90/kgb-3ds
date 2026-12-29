//! Synthetic signed core manifest and `.kct` fixtures for app tests.

use ed25519_compact::{KeyPair, Seed};
use server::bytes::hex;
use server::host::Site;
use server::signature::Key;
use server::wrap::kct::{
    EXHEADER_BYTES, FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FLAG_NEW_3DS_ONLY, FORMAT_VERSION, MAGIC,
};
use server::wrap::manifest::HEADER;
use server::wrap::sync::{MANIFEST_FILE, MANIFEST_SIG_FILE};
use sha2::{Digest, Sha256};

use super::Fake;

/// Public HTTPS base URL used in core template sync tests.
pub const CORES_TEST_URL: &str = "https://cdn.example/cores";

/// Deterministic Ed25519 keypair standing in for `cores.pub` in tests.
pub fn cores_signer() -> KeyPair {
    KeyPair::from_seed(Seed::new([12; Seed::BYTES]))
}

/// Public verifying key matching `cores_signer()`.
pub fn cores_pubkey() -> Key {
    Key(*cores_signer().pk)
}

/// Built synthetic `.kct` template and its manifest hashes.
pub struct KctFixture {
    pub bytes: Vec<u8>,
    pub kct_sha256: [u8; 32],
    pub code_blz_bytes: u32,
    pub code_sha256: [u8; 32],
    pub exheader_sha256: [u8; 32],
    pub core_ver: u16,
    pub flags: u32,
}

fn hex_lower(bytes: &[u8]) -> String {
    hex(bytes).to_ascii_lowercase()
}

fn sample_exheader() -> [u8; EXHEADER_BYTES] {
    let mut exheader = [0u8; EXHEADER_BYTES];
    exheader[0x00D] = 0x03;
    exheader[0x00E..0x010].copy_from_slice(&2u16.to_le_bytes());
    exheader[0x208..0x20C].copy_from_slice(&2u32.to_le_bytes());
    for (slot, service) in ["APT:U", "fs:USER", "ps:ps", "soc:U"].iter().enumerate() {
        for base in [0x250usize, 0x650usize] {
            let at = base + slot * 8;
            exheader[at..at + service.len()].copy_from_slice(service.as_bytes());
        }
    }
    exheader
}

/// Builds a valid `.kct` template for `core` at `core_ver`.
pub fn build_kct(core: &str, core_ver: u16, new_3ds_only: bool, systems: &str) -> KctFixture {
    let exheader = sample_exheader();
    let meta = format!(
        "core={core}\n\
         core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a\n\
         core_ver={core_ver}\n\
         license=GPL-2.0\n\
         ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301\n\
         sac_services=APT:U,fs:USER,ps:ps,soc:U\n\
         systems={systems}\n"
    );
    let code: Vec<u8> = (0..4096usize).map(|i| ((i * 37 + usize::from(core_ver)) % 251) as u8).collect();
    let mut flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    if new_3ds_only {
        flags |= FLAG_NEW_3DS_ONLY;
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    bytes.extend_from_slice(&core_ver.to_le_bytes());
    bytes.extend_from_slice(&flags.to_le_bytes());
    bytes.extend_from_slice(&200_000u32.to_le_bytes());
    bytes.extend_from_slice(&(code.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(exheader.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&Sha256::digest(&code));
    bytes.extend_from_slice(&Sha256::digest(exheader));
    bytes.extend_from_slice(meta.as_bytes());
    bytes.extend_from_slice(&exheader);
    bytes.extend_from_slice(&code);
    KctFixture {
        kct_sha256: Sha256::digest(&bytes).into(),
        code_blz_bytes: code.len() as u32,
        code_sha256: Sha256::digest(&code).into(),
        exheader_sha256: Sha256::digest(exheader).into(),
        core_ver,
        flags,
        bytes,
    }
}

/// Formats one `core` manifest TSV row for `fix`.
pub fn manifest_row(core: &str, fix: &KctFixture, path: &str, o3ds_ok: bool, systems: &str) -> String {
    format!(
        "core\t{core}\t{}\t200000\t{}\t{}\t{:#06x}\tpath={path};code_blz_bytes={};code_sha256={};exheader_sha256={};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok={};systems={systems}\n",
        hex_lower(&fix.kct_sha256),
        fix.bytes.len(),
        fix.core_ver,
        fix.flags,
        fix.code_blz_bytes,
        hex_lower(&fix.code_sha256),
        hex_lower(&fix.exheader_sha256),
        u8::from(o3ds_ok),
    )
}

/// Signs a sorted list of core rows with `cores_signer()`.
pub fn signed_manifest(signed_at: u64, rows: &[String]) -> (Vec<u8>, Vec<u8>) {
    let mut tsv = format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t{signed_at}\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\t\n"
    );
    for row in rows {
        tsv.push_str(row);
    }
    let raw = tsv.into_bytes();
    let sig = cores_signer().sk.sign(&raw, None).to_vec();
    (raw, sig)
}

/// Serves manifest TSV, signature, and `.kct` files on `fake`.
pub fn serve_core_files(fake: &Fake, tsv: Vec<u8>, sig: Vec<u8>, kcts: &[(&str, Vec<u8>)]) {
    let body = |bytes: Vec<u8>| Site::Body { length: Some(bytes.len() as u64), bytes };
    fake.host.sites.serve(&format!("{CORES_TEST_URL}/{MANIFEST_FILE}"), body(tsv));
    fake.host.sites.serve(&format!("{CORES_TEST_URL}/{MANIFEST_SIG_FILE}"), body(sig));
    for (name, bytes) in kcts {
        fake.host.sites.serve(&format!("{CORES_TEST_URL}/{name}"), body(bytes.clone()));
    }
}
