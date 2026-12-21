use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ed25519_compact::KeyPair;
use server::bytes::hex;
use server::homebrew::fetch::{DATA_BASE, HASH_NAME, TABLE_NAME};
use server::homebrew::{Release as AppRelease, Releases};
use server::platform::{Entry, FileRead, FileWrite, Fs, Media, Named, Space};
use server::signature::signature_path;
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use sha2::{Digest, Sha256};

use crate::tests::{Served, package, site, stand_in};

/// Wraps `Fs` and counts every card read or stat.
pub(super) struct CountingFs {
    pub(super) inner: Arc<dyn Fs>,
    pub(super) reads: Arc<AtomicUsize>,
}

impl Fs for CountingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.space()
    }
}

/// Minimal title source for listing homebrew titles in tests.
pub(super) struct Installed(pub(super) Vec<Build>);

impl TitleSource for Installed {
    fn builds(&self) -> io::Result<Vec<Build>> {
        Ok(self.0.clone())
    }
    fn build(&self, id: u64, media: Media) -> Option<Build> {
        self.0.iter().copied().find(|build| build.id == id && build.media == media)
    }
    fn named(&self, _: &Build) -> io::Result<Named> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn details(&self, _: &Build) -> Details {
        Details::default()
    }
}

/// IEEE CRC32 for uncompressed gzip test tables.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Packs `plain` as one stored gzip member.
fn gzip_stored(plain: &[u8]) -> Vec<u8> {
    let len = u16::try_from(plain.len()).expect("short test table");
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255, 1];
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(plain);
    out.extend_from_slice(&crc32(plain).to_le_bytes());
    out.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    out
}

/// Signed homebrew table files served from the data branch.
fn table_site(releases: &Releases, signer: &KeyPair) -> Served {
    let plain = releases.serialize().into_bytes();
    let hash = format!("{}  homebrew.tsv\n", hex(&Sha256::digest(&plain)).to_ascii_lowercase()).into_bytes();
    let signature = signer.sk.sign(&hash, None).to_vec();
    let hash_url = format!("{DATA_BASE}/{HASH_NAME}");
    let table_url = format!("{DATA_BASE}/{TABLE_NAME}");
    vec![(hash_url.clone(), hash), (signature_path(&hash_url), signature), (table_url, gzip_stored(&plain))]
}

/// Valid published homebrew table with `releases`.
pub(super) fn table(releases: Vec<AppRelease>) -> Releases {
    Releases { checked: 1_770_000_000, releases }
}

/// Serves both KGB release `version` and `releases` table.
pub(super) fn full_site(version: &str, releases: &Releases) -> Served {
    let signer = stand_in();
    let mut served = site(version, &package(), &signer);
    served.extend(table_site(releases, &signer));
    served
}
