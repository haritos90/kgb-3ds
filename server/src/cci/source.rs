//! What the converter reads: a cartridge's partitions, by index.

use std::io;

use crate::bytes::{u16_le, u32_le, u64_le};
use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::ncch::Encryption;
use crate::platform::FileRead;
use crate::smdh;

/// One media unit of a cartridge and an NCCH.
pub const MEDIA_UNIT: u64 = 0x200;
/// The extended header's hashed part.
pub const EXHEADER_BYTES: usize = 0x400;
/// The extended header follows the NCCH header.
pub const EXHEADER_AT: u64 = 0x200;
pub const NCCH_HEADER_BYTES: usize = 0x200;
/// Game, manual and Download Play child; updates stay out.
const INSTALLED_PARTITIONS: usize = 3;
const NCSD_HEADER_BYTES: usize = 0x200;
const MAGIC_BYTES: usize = 4;
const MAGIC_AT: usize = 0x100;
const TITLE_AT: usize = 0x108;
const PARTITIONS_AT: usize = 0x120;
const PARTITION_ENTRY_BYTES: usize = 8;
/// The title version, in the card info after the header.
const VERSION_AT: u64 = 0x310;
const EXEFS_AT: usize = 0x1A0;
/// ExeFS names its files in a 0x200-byte header.
const EXEFS_HEADER_BYTES: usize = 0x200;
const EXEFS_FILES: usize = 10;
const EXEFS_ENTRY_BYTES: usize = 0x10;
const EXEFS_NAME_BYTES: usize = 8;
const EXEFS_OFFSET_AT: usize = 8;
const EXEFS_SIZE_AT: usize = 12;
const ICON_NAME: &[u8] = b"icon";

/// One partition that installs as a content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    /// Its number on the cartridge, also its content index.
    pub index: u16,
    pub bytes: u64,
}

/// What a cartridge holds, as the converter needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cartridge {
    pub title: u64,
    pub version: u16,
    /// The game first, then the manual and Download Play child.
    pub partitions: Vec<Partition>,
    /// The game's extended header, plain; none when encrypted.
    pub exheader: Option<Vec<u8>>,
    /// The game's icon file, when readable.
    pub icon: Option<Vec<u8>>,
}

/// A cartridge or its image, read by partition.
pub trait Source: Send {
    fn cartridge(&self) -> &Cartridge;
    /// Reads partition `index` from `offset`, as stored.
    fn read_at(&mut self, index: u16, offset: u64, buffer: &mut [u8]) -> io::Result<usize>;
}

/// The error of an image that is not whole.
pub fn damaged() -> io::Error {
    Failure::ImageDamaged.io(io::ErrorKind::InvalidData)
}

/// Where a partition lies in the image.
#[derive(Clone, Copy)]
struct Placed {
    partition: Partition,
    at: u64,
}

/// Partition `slot` of the NCSD header, when not empty.
fn placed(header: &[u8], slot: usize) -> Option<Placed> {
    let entry = PARTITIONS_AT + slot * PARTITION_ENTRY_BYTES;
    let units = |at| u32_le(header, at).map(|units| u64::from(units) * MEDIA_UNIT);
    let (at, bytes) = (units(entry)?, units(entry + size_of::<u32>())?);
    let index = u16::try_from(slot).ok()?;
    (bytes > 0).then_some(Placed { partition: Partition { index, bytes }, at })
}

/// The ExeFS icon file of a plain game, if any.
fn icon(file: &mut dyn FileRead, game: u64, ncch: &[u8]) -> io::Result<Option<Vec<u8>>> {
    let Some(exefs) = u32_le(ncch, EXEFS_AT).map(|units| game + u64::from(units) * MEDIA_UNIT) else {
        return Ok(None);
    };
    let mut header = [0u8; EXEFS_HEADER_BYTES];
    read_exact_at(file, exefs, &mut header)?;
    let entry = header.as_chunks::<EXEFS_ENTRY_BYTES>().0.iter().take(EXEFS_FILES).find(|entry| {
        let name = &entry[..EXEFS_NAME_BYTES];
        name.starts_with(ICON_NAME) && name[ICON_NAME.len()..].iter().all(|byte| *byte == 0)
    });
    let found = entry.and_then(|entry| Some((u32_le(entry, EXEFS_OFFSET_AT)?, u32_le(entry, EXEFS_SIZE_AT)?)));
    let Some((offset, _)) = found.filter(|(_, size)| *size as usize >= smdh::SIZE) else { return Ok(None) };
    let mut bytes = vec![0u8; smdh::SIZE];
    read_exact_at(file, exefs + EXEFS_HEADER_BYTES as u64 + u64::from(offset), &mut bytes)?;
    Ok(smdh::names(&bytes, 0).map(|_| bytes))
}

/// A cartridge image file, `.3ds` or `.cci`.
pub struct ImageFile {
    file: Box<dyn FileRead>,
    cartridge: Cartridge,
    placed: Vec<Placed>,
}

impl ImageFile {
    /// Reads the image's header; a trimmed image is whole.
    pub fn open(mut file: Box<dyn FileRead>) -> io::Result<ImageFile> {
        let mut header = [0u8; NCSD_HEADER_BYTES];
        read_exact_at(file.as_mut(), 0, &mut header).map_err(|_| damaged())?;
        if header.get(MAGIC_AT..MAGIC_AT + MAGIC_BYTES) != Some(b"NCSD".as_slice()) {
            return Err(damaged());
        }
        let size = file.size();
        let placed: Vec<Placed> = (0..INSTALLED_PARTITIONS).filter_map(|slot| placed(&header, slot)).collect();
        let fits = |part: &Placed| part.at.checked_add(part.partition.bytes).is_some_and(|end| end <= size);
        let game = placed.first().filter(|first| first.partition.index == 0).map(|first| first.at);
        let (Some(game), Some(title)) = (game.filter(|_| placed.iter().all(fits)), u64_le(&header, TITLE_AT)) else {
            return Err(damaged());
        };
        let mut version = [0u8; size_of::<u16>()];
        read_exact_at(file.as_mut(), VERSION_AT, &mut version)?;
        let mut ncch = [0u8; NCCH_HEADER_BYTES];
        read_exact_at(file.as_mut(), game, &mut ncch)?;
        if ncch.get(MAGIC_AT..MAGIC_AT + MAGIC_BYTES) != Some(b"NCCH".as_slice()) {
            return Err(damaged());
        }
        let is_plain = Encryption::of_header(&ncch) == Some(Encryption::Decrypted);
        let (exheader, icon) = if is_plain {
            let mut exheader = vec![0u8; EXHEADER_BYTES];
            read_exact_at(file.as_mut(), game + EXHEADER_AT, &mut exheader)?;
            (Some(exheader), icon(file.as_mut(), game, &ncch)?)
        } else {
            (None, None)
        };
        let partitions = placed.iter().map(|part| part.partition).collect();
        let version = u16_le(&version, 0).unwrap_or_default();
        Ok(ImageFile { file, cartridge: Cartridge { title, version, partitions, exheader, icon }, placed })
    }
}

impl Source for ImageFile {
    fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    fn read_at(&mut self, index: u16, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let placed = self.placed.iter().find(|part| part.partition.index == index).ok_or_else(damaged)?;
        let left = placed.partition.bytes.saturating_sub(offset);
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        self.file.read_at(placed.at + offset, &mut buffer[..wanted])
    }
}
