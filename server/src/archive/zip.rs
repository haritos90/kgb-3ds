//! ZIP archives: the directory, stored and deflated entries.

use std::io;

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};

use super::{Contents, Inspection, Output, Target, read_exact_at, sum, wants};
use crate::bytes::{u16_le, u32_le};
use crate::failure::Failure;
use crate::platform::FileRead;
use crate::pump::Buffer;

pub(super) const END_RECORD: u32 = 0x0605_4b50;
pub(super) const DIRECTORY_ENTRY: u32 = 0x0201_4b50;
pub(super) const LOCAL_HEADER: u32 = 0x0403_4b50;
pub(super) const END_RECORD_BYTES: usize = 22;
pub(super) const DIRECTORY_ENTRY_BYTES: usize = 46;
pub(super) const LOCAL_HEADER_BYTES: usize = 30;
/// A comment may follow the end record.
const MAX_COMMENT_BYTES: usize = 65_535;
const MAX_DIRECTORY_BYTES: usize = 4 * 1024 * 1024;
pub(super) const STORED: u16 = 0;
const DEFLATED: u16 = 8;
const ENCRYPTED_FLAG: u16 = 1;

struct Entry {
    /// Path inside the archive, `/`-separated.
    name: String,
    is_dir: bool,
    size: u64,
    method: u16,
    flags: u16,
    crc: u32,
    packed_size: u64,
    /// Where its local header starts.
    header_at: u64,
}

/// One directory entry at `at`, and where the next starts.
fn parse_entry(directory: &[u8], at: usize) -> Option<(Entry, usize)> {
    let word = |offset| u32_le(directory, at + offset);
    let short = |offset| u16_le(directory, at + offset);
    if word(0)? != DIRECTORY_ENTRY {
        return None;
    }
    let name_at = at + DIRECTORY_ENTRY_BYTES;
    let name_end = name_at + usize::from(short(28)?);
    let name = String::from_utf8_lossy(directory.get(name_at..name_end)?).replace('\\', "/");
    let entry = Entry {
        is_dir: name.ends_with('/'),
        name,
        size: u64::from(word(24)?),
        method: short(10)?,
        flags: short(8)?,
        crc: word(16)?,
        packed_size: u64::from(word(20)?),
        header_at: u64::from(word(42)?),
    };
    Some((entry, name_end + usize::from(short(30)?) + usize::from(short(32)?)))
}

/// The entries the archive's directory lists.
fn entries(file: &mut dyn FileRead) -> io::Result<Vec<Entry>> {
    let not_zip = || Failure::NotAnArchive.invalid();
    let size = file.size();
    let tail_bytes = usize::try_from(size).unwrap_or(usize::MAX).min(END_RECORD_BYTES + MAX_COMMENT_BYTES);
    let mut tail = vec![0; tail_bytes];
    read_exact_at(file, size - tail_bytes as u64, &mut tail)?;
    let starts = (0..=tail_bytes.saturating_sub(END_RECORD_BYTES)).rev();
    let end = starts.into_iter().find(|&at| u32_le(&tail, at) == Some(END_RECORD)).ok_or_else(not_zip)?;
    let count = u16_le(&tail, end + 10).ok_or_else(not_zip)?;
    let directory_bytes = u32_le(&tail, end + 12).ok_or_else(not_zip)?;
    let directory_at = u32_le(&tail, end + 16).ok_or_else(not_zip)?;
    if count == u16::MAX || directory_at == u32::MAX || directory_bytes as usize > MAX_DIRECTORY_BYTES {
        return Err(Failure::ArchiveTooLarge.invalid());
    }
    let mut directory = vec![0; directory_bytes as usize];
    read_exact_at(file, u64::from(directory_at), &mut directory)?;
    let mut entries = Vec::with_capacity(usize::from(count));
    let mut at = 0;
    for _ in 0..count {
        let (entry, next) = parse_entry(&directory, at).ok_or_else(|| Failure::ArchiveDamaged.invalid())?;
        entries.push(entry);
        at = next;
    }
    Ok(entries)
}

/// Sums what passes; stops at the declared size.
struct Checked<'a, 'b> {
    output: &'a mut Output<'b>,
    checksum: crc32fast::Hasher,
    /// Bytes the directory still allows.
    left: u64,
}

impl Checked<'_, '_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.left = self.left.checked_sub(bytes.len() as u64).ok_or_else(|| Failure::ArchiveDamaged.invalid())?;
        self.checksum.update(bytes);
        self.output.write(bytes)
    }
}

/// Where an entry's packed bytes lie in the archive.
struct Packed {
    at: u64,
    size: u64,
}

impl Packed {
    /// Reads the next packed bytes; none at the end.
    fn read(&mut self, file: &mut dyn FileRead, buffer: &mut [u8]) -> io::Result<usize> {
        let wanted = usize::try_from(self.size).unwrap_or(usize::MAX).min(buffer.len());
        if wanted == 0 {
            return Ok(0);
        }
        let got = file.read_at(self.at, &mut buffer[..wanted])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.at += got as u64;
        self.size -= got as u64;
        Ok(got)
    }
}

fn copy_stored(file: &mut dyn FileRead, mut packed: Packed, output: &mut Checked) -> io::Result<()> {
    let mut buffer = Buffer::default();
    loop {
        match packed.read(file, &mut buffer)? {
            0 => return Ok(()),
            got => output.write(&buffer[..got])?,
        }
    }
}

/// The inflater, made at the first packed entry and reused.
type Inflater = Option<Box<InflateState>>;

fn inflate_entry(
    file: &mut dyn FileRead,
    mut packed: Packed,
    output: &mut Checked,
    inflater: &mut Inflater,
) -> io::Result<()> {
    if let Some(state) = inflater.as_mut() {
        state.reset(DataFormat::Raw);
    }
    let state = inflater.get_or_insert_with(|| InflateState::new_boxed(DataFormat::Raw));
    let mut input = Buffer::default();
    let mut inflated = Buffer::default();
    let (mut held, mut used) = (0, 0);
    loop {
        if used == held {
            held = packed.read(file, &mut input)?;
            used = 0;
        }
        let step = inflate(state, &input[used..held], &mut inflated, MZFlush::None);
        used += step.bytes_consumed;
        output.write(&inflated[..step.bytes_written])?;
        match step.status {
            Ok(MZStatus::StreamEnd) => return Ok(()),
            Ok(_) => {}
            Err(_) => return Err(Failure::ArchiveDamaged.invalid()),
        }
    }
}

fn write_entry(file: &mut dyn FileRead, entry: &Entry, output: &mut Output, inflater: &mut Inflater) -> io::Result<()> {
    if entry.flags & ENCRYPTED_FLAG != 0 {
        return Err(Failure::ArchiveEncrypted.invalid());
    }
    let mut local = [0; LOCAL_HEADER_BYTES];
    read_exact_at(file, entry.header_at, &mut local)?;
    let lengths = u16_le(&local, 26).zip(u16_le(&local, 28)).filter(|_| u32_le(&local, 0) == Some(LOCAL_HEADER));
    let (name_bytes, extra_bytes) = lengths.ok_or_else(|| Failure::ArchiveDamaged.invalid())?;
    let at = entry.header_at + LOCAL_HEADER_BYTES as u64 + u64::from(name_bytes) + u64::from(extra_bytes);
    let packed = Packed { at, size: entry.packed_size };
    let mut checked = Checked { output, checksum: crc32fast::Hasher::new(), left: entry.size };
    match entry.method {
        STORED => copy_stored(file, packed, &mut checked)?,
        DEFLATED => inflate_entry(file, packed, &mut checked, inflater)?,
        _ => return Err(Failure::ArchiveUnsupported.invalid()),
    }
    if checked.checksum.finalize() == entry.crc { Ok(()) } else { Err(Failure::ArchiveChecksum.invalid()) }
}

/// A ZIP is unpacked as a stream: any size fits.
pub(super) fn inspect(mut file: Box<dyn FileRead>) -> io::Result<Inspection> {
    let entries = entries(file.as_mut())?;
    let files = || entries.iter().filter(|entry| !entry.is_dir);
    let contents = Contents { files: files().count() as u64, bytes: sum(files().map(|entry| entry.size)) };
    Ok(Inspection { contents: Some(contents), refusal: None })
}

pub(super) fn extract(mut file: Box<dyn FileRead>, out: &dyn Target) -> io::Result<u64> {
    let mut entries = entries(file.as_mut())?;
    let mut refused = Ok(());
    entries.retain(|entry| {
        refused.is_ok()
            && wants(out, &entry.name).unwrap_or_else(|error| {
                refused = Err(error);
                false
            })
    });
    refused?;
    let sizes: Vec<Option<u64>> = entries.iter().map(|entry| (!entry.is_dir).then_some(entry.size)).collect();
    let total = out.begin(&sizes)?;
    let mut inflater = None;
    for entry in &entries {
        if entry.is_dir {
            out.folder(&entry.name)?;
        } else {
            let mut fill = |output: &mut Output| write_entry(file.as_mut(), entry, output, &mut inflater);
            out.file(&entry.name, entry.size, &mut fill)?;
        }
    }
    Ok(total)
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
