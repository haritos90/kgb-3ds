//! The CIA a cartridge becomes: header, ticket, TMD and meta.

use std::io;

use sha2::{Digest, Sha256};

use super::certs::CHAIN_BYTES;
use super::source::{EXHEADER_AT, EXHEADER_BYTES, Partition, Source, damaged};
use crate::bytes::u32_le;
use crate::card;
use crate::cia::{self, Header, TMD_VERSION_AT};
use crate::failure::Failure;
use crate::smdh;

pub const HASH_BYTES: usize = 0x20;
pub type Hash = [u8; HASH_BYTES];
/// The fixed header, then one bit per content index.
const HEADER_BYTES: usize = 0x2020;
const CONTENT_INDEX_AT: usize = 0x20;
/// RSA-2048 with SHA-256; the signature stays empty.
const SIGNATURE_TYPE: u32 = 0x0001_0004;
const SIGNATURE_BYTES: usize = 0x100;
const SIGNED_AT: usize = 0x140;
const UNSIGNED: u8 = 0xFF;
const FORMAT_VERSION: u8 = 1;
/// After the signature, in the TMD.
const TMD_ISSUER: &[u8] = b"Root-CA00000003-CP0000000b";
const TMD_FORMAT_AT: usize = 0x40;
const TMD_TITLE_AT: usize = 0x4C;
const TMD_TYPE_AT: usize = 0x54;
const TMD_SAVE_AT: usize = 0x5A;
const TMD_COUNT_AT: usize = 0x9E;
const TMD_INFO_HASH_AT: usize = 0xA4;
const TMD_HEADER_BYTES: usize = 0xC4;
const TITLE_TYPE_CTR: u32 = 0x40;
const INFO_RECORDS: usize = 64;
const INFO_RECORD_BYTES: usize = 0x24;
const INFO_COUNT_AT: usize = 2;
const INFO_HASH_AT: usize = 4;
const CHUNK_BYTES: usize = 0x30;
const CHUNK_INDEX_AT: usize = 4;
const CHUNK_SIZE_AT: usize = 8;
const CHUNK_HASH_AT: usize = 0x10;
const CHUNKS_AT: usize = SIGNED_AT + TMD_HEADER_BYTES + INFO_RECORDS * INFO_RECORD_BYTES;
/// After the signature, in the ticket.
const TICKET_BYTES: usize = 0x350;
const TICKET_ISSUER: &[u8] = b"Root-CA00000003-XS0000000c";
const TICKET_KEY_EXCHANGE_AT: usize = 0x40;
const TICKET_KEY_EXCHANGE_BYTES: usize = 0x3C;
const TICKET_FORMAT_AT: usize = 0x7C;
const TICKET_KEY_AT: usize = 0x7F;
const TICKET_KEY_BYTES: usize = 0x10;
const TICKET_TITLE_AT: usize = 0x9C;
const TICKET_VERSION_AT: usize = 0xA6;
const TICKET_AUDIT_AT: usize = 0xE1;
const TICKET_INDEX_AT: usize = 0x164;
/// One rights field covering every content.
const TICKET_INDEX: [u32; 10] = [0x0001_0014, 0xAC, 0x14, 0x0001_0014, 0, 0x28, 1, 0x84, 0x84, 0x0003_0000];
const TICKET_RIGHTS_AT: usize = TICKET_INDEX_AT + 0x2C;
const TICKET_RIGHTS_BYTES: usize = 0x80;
/// In the extended header.
const SCI_FLAGS_AT: usize = 0x0D;
const SD_APPLICATION: u8 = 0x02;
const DEPENDENCIES_AT: usize = 0x40;
const DEPENDENCIES_BYTES: usize = 0x180;
const SAVE_SIZE_AT: usize = 0x1C0;
/// In the NCCH header.
pub const EXHEADER_HASH_AT: usize = 0x160;
/// The meta: dependencies, core version, icon file.
const META_BYTES: usize = 0x3AC0;
const META_CORE_AT: usize = 0x300;
const META_ICON_AT: usize = 0x400;
const CORE_VERSION: u32 = 2;

/// Stored bytes replaced in the game partition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub at: u64,
    pub bytes: Vec<u8>,
}

/// Patches `buffer`, read from `offset`, where `patches` overlap it.
pub fn apply(patches: &[Patch], offset: u64, buffer: &mut [u8]) {
    let end = offset + buffer.len() as u64;
    for patch in patches {
        let (from, to) = (patch.at.max(offset), (patch.at + patch.bytes.len() as u64).min(end));
        if from < to {
            let (into, take) = ((from - offset) as usize, (from - patch.at) as usize);
            let length = (to - from) as usize;
            buffer[into..into + length].copy_from_slice(&patch.bytes[take..take + length]);
        }
    }
}

pub fn read_partition(source: &mut dyn Source, index: u16, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
    card::fill_at(|at, into| source.read_at(index, at, into), offset, buffer, damaged)
}

/// Sets "SD application"; AES-CTR flips stored bits alike.
fn sd_patches(exheader: &[u8], stored: &[u8]) -> Vec<Patch> {
    if exheader[SCI_FLAGS_AT] & SD_APPLICATION != 0 {
        return Vec::new();
    }
    let mut flagged = exheader.to_vec();
    flagged[SCI_FLAGS_AT] |= SD_APPLICATION;
    let flag_at = EXHEADER_AT as usize + SCI_FLAGS_AT;
    vec![
        Patch { at: EXHEADER_HASH_AT as u64, bytes: Sha256::digest(&flagged).to_vec() },
        Patch { at: flag_at as u64, bytes: vec![stored[flag_at] ^ SD_APPLICATION] },
    ]
}

fn put(bytes: &mut [u8], at: usize, field: &[u8]) {
    bytes[at..at + field.len()].copy_from_slice(field);
}

/// A section's signature block, left for the console's patches.
fn unsigned(bytes: &mut [u8]) {
    put(bytes, 0, &SIGNATURE_TYPE.to_be_bytes());
    bytes[size_of::<u32>()..size_of::<u32>() + SIGNATURE_BYTES].fill(UNSIGNED);
}

fn tmd_bytes(contents: usize) -> usize {
    CHUNKS_AT + contents * CHUNK_BYTES
}

fn meta(exheader: &[u8], icon: &[u8]) -> Vec<u8> {
    let mut meta = vec![0u8; META_BYTES];
    put(&mut meta, 0, &exheader[DEPENDENCIES_AT..DEPENDENCIES_AT + DEPENDENCIES_BYTES]);
    put(&mut meta, META_CORE_AT, &CORE_VERSION.to_le_bytes());
    put(&mut meta, META_ICON_AT, &icon[..smdh::SIZE]);
    meta
}

/// What a cartridge converts to, before its contents are hashed.
pub struct Plan {
    pub title: u64,
    pub version: u16,
    pub contents: Vec<Partition>,
    save_bytes: u32,
    /// Applied to the game partition as it is read.
    pub patches: Vec<Patch>,
    pub meta: Option<Vec<u8>>,
    pub header: Header,
}

impl Plan {
    /// Refused when the game's extended header is not plain.
    pub fn new(source: &mut dyn Source) -> io::Result<Plan> {
        let cartridge = source.cartridge().clone();
        let exheader = cartridge.exheader.as_deref().filter(|exheader| exheader.len() == EXHEADER_BYTES);
        let exheader = exheader.ok_or_else(|| Failure::ImageEncrypted.io(io::ErrorKind::Unsupported))?;
        let mut stored = vec![0u8; EXHEADER_AT as usize + EXHEADER_BYTES];
        read_partition(source, 0, 0, &mut stored)?;
        if Sha256::digest(exheader).as_slice() != &stored[EXHEADER_HASH_AT..EXHEADER_HASH_AT + HASH_BYTES] {
            return Err(damaged());
        }
        let meta = cartridge.icon.as_deref().filter(|icon| icon.len() >= smdh::SIZE).map(|icon| meta(exheader, icon));
        let header = Header {
            header: HEADER_BYTES as u32,
            cert: CHAIN_BYTES as u32,
            ticket: TICKET_BYTES as u32,
            tmd: tmd_bytes(cartridge.partitions.len()) as u32,
            meta: meta.as_ref().map_or(0, |meta| meta.len() as u32),
            content: cartridge.partitions.iter().map(|content| content.bytes).sum(),
        };
        Ok(Plan {
            title: cartridge.title,
            version: cartridge.version,
            save_bytes: u32_le(exheader, SAVE_SIZE_AT).unwrap_or_default(),
            patches: sd_patches(exheader, &stored),
            contents: cartridge.partitions,
            meta,
            header,
        })
    }

    /// The CIA's size.
    pub fn total(&self) -> u64 {
        self.header.total()
    }

    fn header_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_BYTES];
        put(&mut bytes, 0, &self.header.fixed_bytes());
        for content in &self.contents {
            let index = usize::from(content.index);
            bytes[CONTENT_INDEX_AT + index / 8] |= 0x80 >> (index % 8);
        }
        bytes
    }

    fn ticket(&self) -> Vec<u8> {
        let mut ticket = vec![0u8; TICKET_BYTES];
        unsigned(&mut ticket);
        let body = &mut ticket[SIGNED_AT..];
        put(body, 0, TICKET_ISSUER);
        body[TICKET_KEY_EXCHANGE_AT..TICKET_KEY_EXCHANGE_AT + TICKET_KEY_EXCHANGE_BYTES].fill(UNSIGNED);
        body[TICKET_FORMAT_AT] = FORMAT_VERSION;
        body[TICKET_KEY_AT..TICKET_KEY_AT + TICKET_KEY_BYTES].fill(UNSIGNED);
        put(body, TICKET_TITLE_AT, &self.title.to_be_bytes());
        put(body, TICKET_VERSION_AT, &self.version.to_be_bytes());
        body[TICKET_AUDIT_AT] = 1;
        let index: Vec<u8> = TICKET_INDEX.iter().flat_map(|word| word.to_be_bytes()).collect();
        put(body, TICKET_INDEX_AT, &index);
        body[TICKET_RIGHTS_AT..TICKET_RIGHTS_AT + TICKET_RIGHTS_BYTES].fill(UNSIGNED);
        ticket
    }

    fn tmd(&self, hashes: &[Hash]) -> Vec<u8> {
        let chunks: Vec<u8> =
            self.contents.iter().zip(hashes).flat_map(|(content, hash)| chunk(*content, hash)).collect();
        let mut infos = vec![0u8; INFO_RECORDS * INFO_RECORD_BYTES];
        put(&mut infos, INFO_COUNT_AT, &(self.contents.len() as u16).to_be_bytes());
        put(&mut infos, INFO_HASH_AT, &Sha256::digest(&chunks));
        let mut tmd = vec![0u8; tmd_bytes(self.contents.len())];
        unsigned(&mut tmd);
        let body = &mut tmd[SIGNED_AT..];
        put(body, 0, TMD_ISSUER);
        body[TMD_FORMAT_AT] = FORMAT_VERSION;
        put(body, TMD_TITLE_AT, &self.title.to_be_bytes());
        put(body, TMD_TYPE_AT, &TITLE_TYPE_CTR.to_be_bytes());
        put(body, TMD_SAVE_AT, &self.save_bytes.to_le_bytes());
        put(body, TMD_VERSION_AT, &self.version.to_be_bytes());
        put(body, TMD_COUNT_AT, &(self.contents.len() as u16).to_be_bytes());
        put(body, TMD_INFO_HASH_AT, &Sha256::digest(&infos));
        put(body, TMD_HEADER_BYTES, &infos);
        put(&mut tmd, CHUNKS_AT, &chunks);
        tmd
    }

    /// Everything before the contents, given their hashes.
    pub fn stub(&self, chain: &[u8], hashes: &[Hash]) -> io::Result<Vec<u8>> {
        if chain.len() != CHAIN_BYTES || hashes.len() != self.contents.len() {
            return Err(Failure::CertificatesMissing.io(io::ErrorKind::InvalidInput));
        }
        let at = |offset: u64| offset as usize;
        let mut stub = vec![0u8; at(self.header.content_offset())];
        put(&mut stub, 0, &self.header_bytes());
        put(&mut stub, at(cia::align64(u64::from(self.header.header))), chain);
        put(&mut stub, at(self.header.ticket_offset()), &self.ticket());
        put(&mut stub, at(self.header.tmd_offset()), &self.tmd(hashes));
        Ok(stub)
    }
}

/// A content's TMD record; its ID is its index.
fn chunk(content: Partition, hash: &Hash) -> Vec<u8> {
    let mut chunk = vec![0u8; CHUNK_BYTES];
    put(&mut chunk, 0, &u32::from(content.index).to_be_bytes());
    put(&mut chunk, CHUNK_INDEX_AT, &content.index.to_be_bytes());
    put(&mut chunk, CHUNK_SIZE_AT, &content.bytes.to_be_bytes());
    put(&mut chunk, CHUNK_HASH_AT, hash);
    chunk
}
