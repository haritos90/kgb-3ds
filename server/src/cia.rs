//! CIA packages: header, TMD, icon and product code.

use std::io;

use crate::bytes::{c_str, u16_be, u32_be, u32_le, u64_be};
use crate::card::read_exact_at;
use crate::ncch::{self, Encryption};
use crate::platform::Fs;
use crate::smdh;

/// A CIA's fixed header.
const HEADER_BYTES: usize = 0x20;
/// After it, one bit per content index.
pub const CONTENT_INDEX_AT: usize = 0x20;
const CONTENT_INDEX_BYTES: usize = 0x2000;
/// Where the meta section keeps the icon file.
const META_ICON_AT: u64 = 0x400;
/// Where an NCCH keeps its magic and its product code.
const NCCH_MAGIC_AT: usize = ncch::MAGIC_AT;
const NCCH_PRODUCT_AT: usize = 0x150;
const NCCH_HEADER_BYTES: usize = 0x200;
const PRODUCT_CODE_BYTES: usize = 16;
/// Signature blocks by type, from 0x10000.
const SIG_SIZES: [usize; 6] = [0x240, 0x140, 0x80, 0x240, 0x140, 0x80];
const FIRST_SIG_TYPE: u32 = 0x10000;
/// Where a TMD's fields sit after its signature.
const TMD_TITLE_AT: usize = 0x4C;
const TMD_SAVE_SIZE_AT: usize = 0x5A;
const TMD_TWL_PRIV_SAVE_AT: usize = 0x5E;
const TMD_TWL_FLAG_AT: usize = 0x66;
const TMD_TWL_BANNER_SAVE: u8 = 0x02;
pub const TMD_VERSION_AT: usize = 0x9C;
pub const TMD_COUNT_AT: usize = 0x9E;
pub const TMD_HEADER_BYTES: usize = 0xC4;
/// The contents' group records, then a chunk for each content.
pub const INFO_RECORDS: usize = 64;
pub const INFO_RECORD_BYTES: usize = 0x24;
pub const CHUNK_BYTES: usize = 0x30;
pub const CHUNK_INDEX_AT: usize = 4;
pub const CHUNK_SIZE_AT: usize = 8;
const SECTION_ALIGN: u64 = 0x40;

/// Save sizes declared in a CIA's TMD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SaveSizes {
    pub public: u32,
    pub private: u32,
    pub has_banner: bool,
}

/// Saturates: a hostile size gives an offset past any file.
pub fn align64(x: u64) -> u64 {
    x.saturating_add(SECTION_ALIGN - 1) & !(SECTION_ALIGN - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub header: u32,
    pub cert: u32,
    pub ticket: u32,
    pub tmd: u32,
    pub meta: u32,
    pub content: u64,
}

impl Header {
    pub fn parse(bytes: &[u8]) -> Option<Header> {
        let header = u32_le(bytes, 0)?;
        if header != 0x2020 {
            return None;
        }
        let low = u64::from(u32_le(bytes, 0x18)?);
        let high = u64::from(u32_le(bytes, 0x1C)?);
        Some(Header {
            header,
            cert: u32_le(bytes, 0x08)?,
            ticket: u32_le(bytes, 0x0C)?,
            tmd: u32_le(bytes, 0x10)?,
            meta: u32_le(bytes, 0x14)?,
            content: high << 32 | low,
        })
    }

    /// The fixed header as `parse` reads it.
    pub fn fixed_bytes(&self) -> [u8; HEADER_BYTES] {
        let mut bytes = [0u8; HEADER_BYTES];
        let fields = [(0x00, self.header), (0x08, self.cert), (0x0C, self.ticket), (0x10, self.tmd), (0x14, self.meta)];
        let word = size_of::<u32>();
        fields.iter().for_each(|(at, size)| bytes[*at..*at + word].copy_from_slice(&size.to_le_bytes()));
        bytes[0x18..].copy_from_slice(&self.content.to_le_bytes());
        bytes
    }

    pub fn ticket_offset(&self) -> u64 {
        align64(u64::from(self.header)) + align64(u64::from(self.cert))
    }

    pub fn tmd_offset(&self) -> u64 {
        self.ticket_offset() + align64(u64::from(self.ticket))
    }

    /// Bytes needed before the title id and version show.
    pub fn title_needs(&self) -> usize {
        let tmd = usize::try_from(self.tmd_offset()).unwrap_or(usize::MAX);
        tmd.saturating_add(SIG_SIZES[0] + TMD_VERSION_AT + size_of::<u16>())
    }

    pub fn total(&self) -> u64 {
        self.meta_offset().saturating_add(u64::from(self.meta))
    }

    pub fn content_offset(&self) -> u64 {
        self.tmd_offset() + align64(u64::from(self.tmd))
    }

    fn meta_offset(&self) -> u64 {
        self.content_offset().saturating_add(align64(self.content))
    }

    /// Where the icon file starts, when the package has one.
    pub fn icon_offset(&self) -> Option<u64> {
        let fits = u64::from(self.meta) >= META_ICON_AT + smdh::SIZE as u64;
        fits.then(|| self.meta_offset().saturating_add(META_ICON_AT))
    }
}

/// The icon file inside the CIA at `path`, if any.
pub fn read_icon(fs: &dyn Fs, path: &str) -> io::Result<Option<Vec<u8>>> {
    let mut file = fs.open(path)?;
    let mut head = [0u8; HEADER_BYTES];
    read_exact_at(file.as_mut(), 0, &mut head)?;
    let Some(at) = Header::parse(&head).and_then(|header| header.icon_offset()) else { return Ok(None) };
    smdh::read_at(file.as_mut(), at).map(Some)
}

/// What the first content's NCCH header tells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    pub product_code: Option<String>,
    pub encryption: Option<Encryption>,
}

/// Its first header; nothing when the title key hides it.
pub fn read_inside(fs: &dyn Fs, path: &str) -> io::Result<Inside> {
    let mut file = fs.open(path)?;
    let mut head = [0u8; HEADER_BYTES];
    read_exact_at(file.as_mut(), 0, &mut head)?;
    let Some(header) = Header::parse(&head) else { return Ok(Inside::default()) };
    let mut ncch = [0u8; NCCH_HEADER_BYTES];
    read_exact_at(file.as_mut(), header.content_offset(), &mut ncch)?;
    Ok(Inside { product_code: product_code(&ncch), encryption: Encryption::of_header(&ncch) })
}

/// Whether the CIA at `path` needs a seed.
pub fn needs_seed_file(fs: &dyn Fs, path: &str) -> bool {
    read_inside(fs, path).is_ok_and(|inside| inside.encryption == Some(Encryption::Seed))
}

/// Watches a CIA stream for the seed flag.
#[derive(Clone, Debug)]
pub struct SeedWatch {
    /// Offset where the first content's NCCH magic starts.
    start: u64,
    /// Bytes fed from the package's start.
    seen: u64,
    /// Collected bytes from `start` through the crypto flags.
    head: [u8; ncch::FLAGS_BYTES],
    /// Set once every flag byte has passed.
    needs_seed: Option<bool>,
}

impl SeedWatch {
    /// Starts watching a CIA whose fixed header is `header`.
    pub fn of(header: &Header) -> SeedWatch {
        SeedWatch {
            start: header.content_offset().saturating_add(NCCH_MAGIC_AT as u64),
            seen: 0,
            head: [0; ncch::FLAGS_BYTES],
            needs_seed: None,
        }
    }

    /// Resumes watching `path` from byte `offset`, reading earlier overlap.
    pub fn resume(fs: &dyn Fs, path: &str, offset: u64) -> Option<SeedWatch> {
        let mut file = fs.open(path).ok()?;
        let mut raw = [0u8; HEADER_BYTES];
        read_exact_at(file.as_mut(), 0, &mut raw).ok()?;
        let header = Header::parse(&raw)?;
        let mut watch = SeedWatch::of(&header);
        let end = watch.start.saturating_add(ncch::FLAGS_BYTES as u64);
        let held = offset.min(end);
        if held > watch.start {
            let have = (held - watch.start) as usize;
            read_exact_at(file.as_mut(), watch.start, &mut watch.head[..have]).ok()?;
        }
        watch.seen = offset;
        if offset >= end {
            watch.needs_seed = Some(Encryption::of(&watch.head) == Some(Encryption::Seed));
        }
        Some(watch)
    }

    /// Feeds the next sequential chunk; returns the verdict once known.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<bool> {
        if self.needs_seed.is_some() || bytes.is_empty() {
            self.seen = self.seen.saturating_add(bytes.len() as u64);
            return self.needs_seed;
        }
        let from = self.seen;
        let to = from.saturating_add(bytes.len() as u64);
        let end = self.start.saturating_add(ncch::FLAGS_BYTES as u64);
        let lo = from.max(self.start);
        let hi = to.min(end);
        if lo < hi {
            let src = (lo - from) as usize;
            let dst = (lo - self.start) as usize;
            let len = (hi - lo) as usize;
            self.head[dst..dst + len].copy_from_slice(&bytes[src..src + len]);
        }
        self.seen = to;
        if to >= end {
            self.needs_seed = Some(Encryption::of(&self.head) == Some(Encryption::Seed));
        }
        self.needs_seed
    }

    /// True once the seed flag has been seen.
    pub fn needs_seed(&self) -> bool {
        self.needs_seed == Some(true)
    }

    /// True once every flag byte has passed.
    pub fn is_done(&self) -> bool {
        self.needs_seed.is_some()
    }
}

fn product_code(ncch: &[u8]) -> Option<String> {
    (ncch.get(NCCH_MAGIC_AT..NCCH_MAGIC_AT + 4)? == b"NCCH").then_some(())?;
    let raw = ncch.get(NCCH_PRODUCT_AT..NCCH_PRODUCT_AT + PRODUCT_CODE_BYTES)?;
    let text = std::str::from_utf8(c_str(raw)).ok()?;
    text.is_ascii().then(|| text.to_string()).filter(|text| !text.is_empty())
}

/// The signature block's length, padding included, by its type.
pub fn sig_size(bytes: &[u8]) -> Option<usize> {
    let kind = u32_be(bytes, 0)?.checked_sub(FIRST_SIG_TYPE)?;
    SIG_SIZES.get(usize::try_from(kind).ok()?).copied()
}

fn tmd_title(tmd: &[u8]) -> Option<u64> {
    u64_be(tmd, sig_size(tmd)? + TMD_TITLE_AT)
}

/// The title version the TMD records.
fn tmd_version(tmd: &[u8]) -> Option<u16> {
    u16_be(tmd, sig_size(tmd)? + TMD_VERSION_AT)
}

fn cia_tmd(bytes: &[u8]) -> Option<&[u8]> {
    bytes.get(usize::try_from(Header::parse(bytes)?.tmd_offset()).ok()?..)
}

pub fn cia_title(bytes: &[u8]) -> Option<u64> {
    tmd_title(cia_tmd(bytes)?)
}

pub fn cia_version(bytes: &[u8]) -> Option<u16> {
    tmd_version(cia_tmd(bytes)?)
}

/// How many contents a CIA's header says it holds.
pub fn contents(bytes: &[u8]) -> u64 {
    let index = bytes.get(CONTENT_INDEX_AT..CONTENT_INDEX_AT + CONTENT_INDEX_BYTES).unwrap_or_default();
    index.iter().map(|bits| u64::from(bits.count_ones())).sum()
}

/// Hands on a CIA's content sizes; returns their sum.
#[optimize(size)]
pub fn each_content(bytes: &[u8], found: &mut dyn FnMut(u64)) -> Option<u64> {
    let header = Header::parse(bytes)?;
    let tmd = cia_tmd(bytes)?.get(..usize::try_from(header.tmd).ok()?)?;
    let base = sig_size(tmd)?;
    let count = usize::from(u16_be(tmd, base + TMD_COUNT_AT)?);
    let listed = tmd.get(base + TMD_HEADER_BYTES + INFO_RECORDS * INFO_RECORD_BYTES..)?;
    let mut sum = 0_u64;
    for chunk in listed.get(..count * CHUNK_BYTES)?.as_chunks::<CHUNK_BYTES>().0 {
        let index = usize::from(u16_be(chunk, CHUNK_INDEX_AT)?);
        // A list may name contents that the package leaves out.
        if bytes.get(CONTENT_INDEX_AT + index / 8)? & (0x80 >> (index % 8)) != 0 {
            let size = u64_be(chunk, CHUNK_SIZE_AT)?;
            sum = sum.saturating_add(size);
            found(size);
        }
    }
    Some(sum)
}

/// The save sizes a CIA's TMD declares.
pub fn cia_save_sizes(bytes: &[u8]) -> Option<SaveSizes> {
    let tmd = cia_tmd(bytes)?;
    let base = sig_size(tmd)?;
    let public = u32_le(tmd, base + TMD_SAVE_SIZE_AT)?;
    let private = u32_le(tmd, base + TMD_TWL_PRIV_SAVE_AT)?;
    let has_banner = *tmd.get(base + TMD_TWL_FLAG_AT)? & TMD_TWL_BANNER_SAVE != 0;
    Some(SaveSizes { public, private, has_banner })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_cia(title: u64) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x4000];
        bytes[0..4].copy_from_slice(&0x2020u32.to_le_bytes());
        bytes[0x08..0x0C].copy_from_slice(&0xA00u32.to_le_bytes());
        bytes[0x0C..0x10].copy_from_slice(&0x350u32.to_le_bytes());
        bytes[0x10..0x14].copy_from_slice(&0xB34u32.to_le_bytes());
        bytes[0x14..0x18].copy_from_slice(&0x3AC0u32.to_le_bytes());
        bytes[0x18..0x1C].copy_from_slice(&0x10_0000u32.to_le_bytes());
        let tmd = 0x2040 + 0xA00 + 0x380;
        bytes[tmd..tmd + 4].copy_from_slice(&0x10004u32.to_be_bytes());
        bytes[tmd + 0x140 + 0x4C..tmd + 0x140 + 0x54].copy_from_slice(&title.to_be_bytes());
        bytes[tmd + 0x1DC..tmd + 0x1DE].copy_from_slice(&0x0F02u16.to_be_bytes());
        bytes
    }

    #[test]
    fn reads_cia() {
        let bytes = fake_cia(0x0004000000055D00);
        let h = Header::parse(&bytes).unwrap();
        assert_eq!((h.ticket_offset(), h.tmd_offset()), (0x2040 + 0xA00, 0x2040 + 0xA00 + 0x380));
        assert_eq!(h.total(), 0x2DC0 + 0xB40 + 0x10_0000 + 0x3AC0);
        assert_eq!(h.icon_offset(), Some(0x2DC0 + 0xB40 + 0x10_0000 + 0x400));
        assert_eq!(Header { meta: 0, ..h }.icon_offset(), None);
        assert!(h.title_needs() <= bytes.len());
        assert_eq!(cia_title(&bytes), Some(0x0004000000055D00));
        assert_eq!(cia_version(&bytes), Some(0x0F02));
        assert_eq!(cia_title(&bytes[..0x100]), None);
        assert_eq!(cia_version(&bytes[..h.tmd_offset() as usize + 0x1DD]), None);
        assert_eq!(Header::parse(b"PK\x03\x04"), None);
    }

    /// A package listing `listed`, of which it holds `present`.
    fn with_contents(listed: &[(u16, u64)], present: &[u16], content: u64) -> Vec<u8> {
        let mut bytes = fake_cia(0x0004000000055D00);
        let tmd = 0x2040 + 0xA00 + 0x380 + 0x140;
        bytes[0x10..0x14].copy_from_slice(&(0xB04 + (listed.len() * CHUNK_BYTES) as u32).to_le_bytes());
        bytes[0x18..0x20].copy_from_slice(&content.to_le_bytes());
        bytes[tmd + TMD_COUNT_AT..tmd + TMD_COUNT_AT + 2].copy_from_slice(&(listed.len() as u16).to_be_bytes());
        for (at, (index, size)) in listed.iter().enumerate() {
            let chunk = tmd + TMD_HEADER_BYTES + INFO_RECORDS * INFO_RECORD_BYTES + at * CHUNK_BYTES;
            bytes[chunk + CHUNK_INDEX_AT..chunk + CHUNK_INDEX_AT + 2].copy_from_slice(&index.to_be_bytes());
            bytes[chunk + CHUNK_SIZE_AT..chunk + CHUNK_SIZE_AT + 8].copy_from_slice(&size.to_be_bytes());
        }
        for index in present {
            bytes[CONTENT_INDEX_AT + usize::from(index / 8)] |= 0x80 >> (index % 8);
        }
        bytes
    }

    fn content_sizes(bytes: &[u8]) -> Option<(Vec<u64>, u64)> {
        let mut sizes = Vec::new();
        each_content(bytes, &mut |size| sizes.push(size)).map(|sum| (sizes, sum))
    }

    #[test]
    fn reads_the_sizes_of_the_contents_a_package_holds() {
        let listed = [(0, 0x1000), (1, 0x210), (9, 0x4000)];
        let all = with_contents(&listed, &[0, 1, 9], 0x5210);
        assert_eq!(content_sizes(&all), Some((vec![0x1000, 0x210, 0x4000], 0x5210)));
        assert_eq!(contents(&all), 3);
        let some = with_contents(&listed, &[0, 9], 0x9000);
        assert_eq!(content_sizes(&some), Some((vec![0x1000, 0x4000], 0x5000)));
        assert_eq!(contents(&some), 2);
        let huge = with_contents(&[(0, u64::MAX), (1, 2)], &[0, 1], 1);
        assert_eq!(content_sizes(&huge), Some((vec![u64::MAX, 2], u64::MAX)));
        // A list that ends too soon tells nothing.
        let whole = with_contents(&listed, &[0], 0x1000);
        assert_eq!(content_sizes(&whole[..0x2DC0 + 0xB00]), None);
        let mut lying = whole;
        lying[0x2DC0 + 0x140 + TMD_COUNT_AT] = 0xFF;
        assert_eq!(content_sizes(&lying), None);
    }

    #[test]
    fn reads_a_package_icon() {
        let mut bytes = fake_cia(0x0004000000055D00);
        bytes[0x18..0x1C].fill(0);
        let at = Header::parse(&bytes).unwrap().icon_offset().unwrap() as usize;
        bytes.resize(at + smdh::SIZE, 0);
        bytes[at..at + 4].copy_from_slice(b"SMDH");
        let name: Vec<u8> = "Skyglider".encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes[at + 8 + 0x200..at + 8 + 0x200 + name.len()].copy_from_slice(&name);
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/cia-unit");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("game.cia"), &bytes).unwrap();
        std::fs::write(root.join("short.cia"), &bytes[..at]).unwrap();
        let fs = crate::host::HostFs::new(&root).unwrap();
        let icon = read_icon(&fs, "/game.cia").unwrap().unwrap();
        assert_eq!(smdh::names(&icon, 1).unwrap().name, "Skyglider");
        assert!(read_icon(&fs, "/short.cia").is_err());
    }

    #[test]
    fn reads_a_plain_product_code() {
        let mut ncch = vec![0u8; NCCH_HEADER_BYTES];
        assert_eq!(product_code(&ncch), None);
        ncch[NCCH_MAGIC_AT..NCCH_MAGIC_AT + 4].copy_from_slice(b"NCCH");
        assert_eq!(product_code(&ncch), None);
        ncch[NCCH_PRODUCT_AT..NCCH_PRODUCT_AT + 10].copy_from_slice(b"CTR-P-AMKE");
        assert_eq!(product_code(&ncch).as_deref(), Some("CTR-P-AMKE"));
        assert_eq!(product_code(&ncch[..0x120]), None);
    }

    #[test]
    fn a_packages_first_header_tells_its_encryption_unless_the_title_key_hides_it() {
        let mut bytes = fake_cia(0x0004000000055D00);
        let at = Header::parse(&bytes).unwrap().content_offset() as usize;
        bytes[at + NCCH_MAGIC_AT..at + NCCH_MAGIC_AT + 4].copy_from_slice(b"NCCH");
        bytes[at + NCCH_PRODUCT_AT..at + NCCH_PRODUCT_AT + 10].copy_from_slice(b"CTR-P-AMKE");
        bytes[at + ncch::MAGIC_AT + ncch::FLAGS_BYTES - 1] = 0x20;
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/cia-inside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("seeded.cia"), &bytes).unwrap();
        bytes[at + NCCH_MAGIC_AT..at + NCCH_MAGIC_AT + 4].fill(0x5A);
        std::fs::write(root.join("hidden.cia"), &bytes).unwrap();
        let fs = crate::host::HostFs::new(&root).unwrap();
        let seeded = Inside { product_code: Some("CTR-P-AMKE".into()), encryption: Some(Encryption::Seed) };
        assert_eq!(read_inside(&fs, "/seeded.cia").unwrap(), seeded);
        assert_eq!(read_inside(&fs, "/hidden.cia").unwrap(), Inside::default());
    }

    #[test]
    fn signatures_size_by_type() {
        let sized = |kind: u32| sig_size(&kind.to_be_bytes());
        assert_eq!((sized(0x10000), sized(0x10004), sized(0x10005)), (Some(0x240), Some(0x140), Some(0x80)));
        assert_eq!((sized(0x10006), sized(0xFFFF), sized(0)), (None, None, None));
        assert_eq!(sig_size(&[0, 1]), None);
    }

    #[test]
    fn a_huge_size_does_not_overflow() {
        let header = Header { header: 0x2020, cert: 0xA00, ticket: 0x350, tmd: 0xB34, meta: 0x3AC0, content: u64::MAX };
        assert_eq!(header.total(), u64::MAX);
        assert!(header.icon_offset().is_some_and(|at| at == u64::MAX));
        assert_eq!(align64(u64::MAX), !0x3F);
        let far = Header { cert: u32::MAX, ticket: u32::MAX, ..header };
        assert!(far.title_needs() >= usize::try_from(far.tmd_offset()).unwrap_or(usize::MAX));
    }

    #[test]
    fn seed_watch_reads_across_chunks_and_resumes_from_partial_files() {
        let mut bytes = fake_cia(0x0004000000055D00);
        let header = Header::parse(&bytes).unwrap();
        let at = header.content_offset() as usize;
        bytes[at + NCCH_MAGIC_AT..at + NCCH_MAGIC_AT + 4].copy_from_slice(b"NCCH");
        bytes[at + NCCH_MAGIC_AT + ncch::FLAGS_BYTES - 1] = 0x20;
        let mut whole = SeedWatch::of(&header);
        assert_eq!(whole.feed(&bytes), Some(true));
        assert!(whole.needs_seed() && whole.is_done());
        // Split right through magic and flags, byte by byte.
        let mut piece = SeedWatch::of(&header);
        let end = at + NCCH_MAGIC_AT + ncch::FLAGS_BYTES;
        for (i, byte) in bytes.iter().enumerate() {
            let verdict = piece.feed(std::slice::from_ref(byte));
            assert_eq!(verdict, (i + 1 >= end).then_some(true), "byte {i}");
        }
        // Decrypted with seed bit set needs no seed.
        let mut plain = bytes.clone();
        plain[at + NCCH_MAGIC_AT + ncch::FLAGS_BYTES - 1] = 0x24;
        assert_eq!(SeedWatch::of(&header).feed(&plain), Some(false));
        // Resume from the middle of the NCCH header on disk.
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/cia-watch");
        std::fs::create_dir_all(&root).unwrap();
        let split = at + NCCH_MAGIC_AT + 2;
        std::fs::write(root.join("part.cia"), &bytes[..split]).unwrap();
        let fs = crate::host::HostFs::new(&root).unwrap();
        let mut resumed = SeedWatch::resume(&fs, "/part.cia", split as u64).unwrap();
        assert!(!resumed.is_done());
        assert_eq!(resumed.feed(&bytes[split..]), Some(true));
        // A huge content offset saturates without panicking.
        let huge = Header { content: u64::MAX, tmd: u32::MAX, cert: u32::MAX, ticket: u32::MAX, ..header };
        let mut far = SeedWatch::of(&huge);
        assert_eq!(far.feed(&bytes), None);
    }
}
