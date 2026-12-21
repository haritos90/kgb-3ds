//! The certificate chain a CIA carries, from the console's `certs.db`.

use std::io;

use crate::bytes::{c_str, u32_be, u32_le};
use crate::card::read_exact_at;
use crate::cia::sig_size;
use crate::failure::Failure;
use crate::platform::FileRead;
use crate::titles::ticket_db::diff::Diff;

pub const CHAIN_BYTES: usize = 0xA00;
/// The CIA's chain in order, each as "issuer-name".
const CHAIN: [&str; 3] = ["Root-CA00000003", "Root-CA00000003-XS0000000c", "Root-CA00000003-CP0000000b"];
const HEADER_BYTES: u64 = 0x10;
const MAGIC: &[u8] = b"CERT";
const USED_AT: usize = 8;
/// In a certificate's body: issuer, key type, name.
const NAME_BYTES: usize = 0x40;
const KEY_TYPE_AT: u64 = 0x40;
const NAME_AT: u64 = 0x44;
/// Body sizes by key type: RSA-4096, RSA-2048, ECC.
const BODY_SIZES: [u64; 3] = [0x2C0, 0x1C0, 0x100];
const SIGNATURE_TYPE_BYTES: usize = 4;

fn missing() -> io::Error {
    Failure::CertificatesMissing.io(io::ErrorKind::NotFound)
}

/// One stored certificate's full name and length.
struct Stored {
    name: String,
    bytes: u64,
}

fn text(field: &[u8]) -> &str {
    std::str::from_utf8(c_str(field)).unwrap_or_default()
}

/// The certificate at `at`; an unknown kind ends the walk.
fn stored(data: &mut dyn FileRead, at: u64) -> io::Result<Stored> {
    let mut kind = [0u8; SIGNATURE_TYPE_BYTES];
    read_exact_at(data, at, &mut kind)?;
    let body = at + sig_size(&kind).ok_or_else(missing)? as u64;
    let mut key = [0u8; size_of::<u32>()];
    read_exact_at(data, body + KEY_TYPE_AT, &mut key)?;
    let key = usize::try_from(u32_be(&key, 0).unwrap_or(u32::MAX)).unwrap_or(usize::MAX);
    let size = BODY_SIZES.get(key).ok_or_else(missing)?;
    let (mut issuer, mut name) = ([0u8; NAME_BYTES], [0u8; NAME_BYTES]);
    read_exact_at(data, body, &mut issuer)?;
    read_exact_at(data, body + NAME_AT, &mut name)?;
    Ok(Stored { name: format!("{}-{}", text(&issuer), text(&name)), bytes: body - at + size })
}

/// The chain from `certs.db`'s inner data.
pub fn chain_in(data: &mut dyn FileRead) -> io::Result<Vec<u8>> {
    let mut header = [0u8; HEADER_BYTES as usize];
    read_exact_at(data, 0, &mut header).map_err(|_| missing())?;
    if !header.starts_with(MAGIC) {
        return Err(missing());
    }
    let used = u64::from(u32_le(&header, USED_AT).unwrap_or_default());
    let end = (HEADER_BYTES + used).min(data.size());
    let mut found: [Option<Vec<u8>>; CHAIN.len()] = Default::default();
    let mut at = HEADER_BYTES;
    while at < end && found.iter().any(Option::is_none) {
        let entry = stored(data, at).map_err(|_| missing())?;
        if let Some(slot) = CHAIN.iter().position(|wanted| *wanted == entry.name) {
            let mut bytes = vec![0u8; usize::try_from(entry.bytes).map_err(|_| missing())?];
            read_exact_at(data, at, &mut bytes)?;
            found[slot] = Some(bytes);
        }
        at += entry.bytes;
    }
    let chain = found.into_iter().collect::<Option<Vec<_>>>().ok_or_else(missing)?.concat();
    if chain.len() == CHAIN_BYTES { Ok(chain) } else { Err(missing()) }
}

/// The chain from the `certs.db` file itself.
pub fn chain(file: Box<dyn FileRead>) -> io::Result<Vec<u8>> {
    chain_in(&mut Diff::open(file).map_err(|_| missing())?)
}
