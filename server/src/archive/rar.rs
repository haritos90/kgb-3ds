//! RAR archives, decoded in memory: only those that fit.

use std::collections::HashSet;
use std::io;

use rar_codec::{Archive, Entry, EntryKind};

use super::{Contents, ExtractError, Inspection, Refusal, Target, read_exact_at, sum, wants};
use crate::bytes::{u16_le, u32_le};
use crate::failure::Failure;
use crate::platform::FileRead;
use crate::pump::BUFFER_SIZE;

/// The method byte of a stored member: RAR5, then RAR4.
const STORED: [u8; 2] = [0, 0x30];
/// The RAR 7 algorithm, which the decoder lacks.
const RAR7_VERSION: u8 = 1;

const RAR4_SIGNATURE: &[u8] = b"Rar!\x1a\x07\x00";
const RAR4_MAIN: u8 = 0x73;
const RAR4_FILE: u8 = 0x74;
const RAR4_END: u8 = 0x7b;
/// Set when a data area follows the block's header.
const RAR4_HAS_DATA: u16 = 0x8000;
/// Set when a file's packed size has a high half.
const RAR4_LARGE: u16 = 0x0100;

/// A RAR4 block's span, and whether to keep it.
fn rar4_block(bytes: &[u8], at: usize) -> Option<(usize, bool)> {
    let kind = *bytes.get(at + 2)?;
    let flags = u16_le(bytes, at + 3)?;
    let header = usize::from(u16_le(bytes, at + 5)?);
    let low = u64::from(u32_le(bytes, at + 7).unwrap_or(0));
    let high = u64::from(u32_le(bytes, at + 32).filter(|_| flags & RAR4_LARGE != 0).unwrap_or(0));
    let data = match kind {
        RAR4_FILE => low | high << 32,
        RAR4_MAIN | RAR4_END => 0,
        _ if flags & RAR4_HAS_DATA != 0 => low,
        _ => 0,
    };
    let span = header.checked_add(usize::try_from(data).ok()?).filter(|_| header >= 7)?;
    Some((span, matches!(kind, RAR4_MAIN | RAR4_FILE | RAR4_END)))
}

/// Drops RAR4 comment and recovery blocks, which the decoder misreads.
fn drop_side_blocks(bytes: &mut Vec<u8>) {
    if !bytes.starts_with(RAR4_SIGNATURE) {
        return;
    }
    let mut at = RAR4_SIGNATURE.len();
    while let Some((span, keep)) = rar4_block(bytes, at).filter(|(span, _)| at + span <= bytes.len()) {
        if keep {
            at += span;
        } else {
            bytes.drain(at..at + span);
        }
    }
}

fn is_file(entry: &Entry) -> bool {
    entry.kind == EntryKind::File
}

/// What the decoder holds besides the archive itself.
fn decoder_bytes(entries: &[Entry]) -> u64 {
    let files = || entries.iter().filter(|entry| is_file(entry));
    let packed = files().filter(|entry| !STORED.contains(&entry.method));
    let window =
        packed.map(|entry| entry.dictionary_size.checked_next_power_of_two().unwrap_or(u64::MAX)).max().unwrap_or(0);
    // A solid group keeps every member it decoded.
    let sizes = || files().map(|entry| entry.unpacked_size);
    let kept = if files().any(|entry| entry.solid) { sum(sizes()) } else { sizes().max().unwrap_or(0) };
    window.saturating_add(kept)
}

/// Why the archive cannot be extracted here, if so.
fn refusal(entries: &[Entry]) -> Option<Failure> {
    let any = |test: fn(&Entry) -> bool| entries.iter().any(test);
    if any(|entry| entry.encrypted) {
        Some(Failure::ArchiveEncrypted)
    } else if any(|entry| entry.split_before || entry.split_after) {
        Some(Failure::ArchiveMultiPart)
    } else if any(|entry| entry.compression_version == RAR7_VERSION || (is_file(entry) && entry.size_unknown)) {
        Some(Failure::ArchiveUnsupported)
    } else {
        None
    }
}

/// The decoder's error as a failure, its own words kept.
fn damaged(error: &rar_codec::Error) -> io::Error {
    let (failure, part) = match *error {
        rar_codec::Error::BadMagic => return Failure::NotAnArchive.invalid(),
        rar_codec::Error::Truncated => return Failure::ArchiveDamaged.invalid(),
        rar_codec::Error::Malformed(part) => (Failure::ArchiveDamaged, part),
        rar_codec::Error::BadCrc(part) => (Failure::ArchiveChecksum, part),
        rar_codec::Error::Unsupported(part) => (Failure::ArchiveUnsupported, part),
        rar_codec::Error::Stopped => return Failure::Cancelled.io(io::ErrorKind::Interrupted),
    };
    failure.io_with(io::ErrorKind::InvalidData, part.into())
}

/// The whole archive in memory; none when over `budget`.
fn load(file: &mut dyn FileRead, budget: u64) -> io::Result<Option<Vec<u8>>> {
    let size = file.size();
    let mut bytes = Vec::new();
    let length = usize::try_from(size).ok().filter(|_| size <= budget);
    let Some(length) = length.filter(|length| bytes.try_reserve_exact(*length).is_ok()) else { return Ok(None) };
    bytes.resize(length, 0);
    read_exact_at(file, 0, &mut bytes)?;
    drop_side_blocks(&mut bytes);
    Ok(Some(bytes))
}

/// Why a loaded archive is too large, if it is.
fn too_large(size: u64, entries: &[Entry], budget: u64) -> Option<Refusal> {
    let needed = size.saturating_add(decoder_bytes(entries));
    (needed > budget).then(|| Refusal::held(size, needed, budget))
}

/// An archive too large to load; unpacked, it may double.
fn unread(size: u64, budget: u64) -> Refusal {
    Refusal::held(size, size.saturating_mul(2), budget)
}

/// The names that other entries lie beneath.
fn parents<'a>(entries: &'a [Entry<'_>]) -> HashSet<&'a str> {
    let names = entries.iter().map(|entry| -> &'a str { &entry.name });
    names.flat_map(|name| name.match_indices(['/', '\\']).map(move |(at, _)| &name[..at])).collect()
}

/// Some writers mark a folder only by its contents.
fn is_folder(entry: &Entry, parents: &HashSet<&str>) -> bool {
    let holds_others = || parents.contains(&*entry.name);
    entry.kind == EntryKind::Directory || (is_file(entry) && entry.unpacked_size == 0 && holds_others())
}

#[inline(never)]
fn open(bytes: &[u8]) -> io::Result<Box<Archive<'_>>> {
    Archive::open(bytes).map(Box::new).map_err(|error| damaged(&error))
}

pub(super) fn inspect(mut file: Box<dyn FileRead>, budget: u64) -> io::Result<Inspection> {
    let size = file.size();
    let Some(bytes) = load(file.as_mut(), budget)? else {
        return Ok(Inspection { contents: None, refusal: Some(unread(size, budget)) });
    };
    drop(file);
    let archive = open(&bytes)?;
    let entries = archive.entries();
    if let Some(failure) = refusal(entries) {
        return Err(failure.invalid());
    }
    let parents = parents(entries);
    let files = || entries.iter().filter(|entry| is_file(entry) && !is_folder(entry, &parents));
    let contents = Contents { files: files().count() as u64, bytes: sum(files().map(|entry| entry.unpacked_size)) };
    Ok(Inspection { contents: Some(contents), refusal: too_large(size, entries, budget) })
}

pub(super) fn extract(mut file: Box<dyn FileRead>, out: &dyn Target, budget: u64) -> Result<u64, ExtractError> {
    let size = file.size();
    let bytes = load(file.as_mut(), budget)?.ok_or_else(|| unread(size, budget))?;
    drop(file);
    let archive = open(&bytes)?;
    let entries = archive.entries();
    if let Some(refusal) = too_large(size, entries, budget) {
        return Err(refusal.into());
    }
    if let Some(failure) = refusal(entries) {
        return Err(failure.invalid().into());
    }
    let (parents, mut sizes) = (parents(entries), Vec::new());
    for entry in entries {
        let is_dir = is_folder(entry, &parents);
        if (is_dir || is_file(entry)) && wants(out, &entry.name)? {
            sizes.push((!is_dir).then_some(entry.unpacked_size));
        }
    }
    let total = out.begin(&sizes)?;
    for entry in entries {
        if !wants(out, &entry.name)? {
            continue;
        }
        match entry.kind {
            _ if is_folder(entry, &parents) => out.folder(&entry.name)?,
            EntryKind::File => {
                let is_stopped = || out.transfer().is_cancelled();
                let data = archive.extract_unless(entry, &is_stopped).map_err(|error| damaged(&error))?;
                let mut write =
                    |output: &mut super::Output| data.chunks(BUFFER_SIZE).try_for_each(|part| output.write(part));
                out.file(&entry.name, entry.unpacked_size, &mut write)?;
            }
            _ => {}
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry<'static> {
        Entry {
            name: "a.txt".into(),
            kind: EntryKind::File,
            unpacked_size: 1,
            size_unknown: false,
            packed_size: 1,
            method: STORED[0],
            compression_version: 0,
            dictionary_size: 0,
            solid: false,
            host_os: 0,
            crc32: None,
            mtime: None,
            encrypted: false,
            split_before: false,
            split_after: false,
            data_offset: None,
        }
    }

    #[test]
    fn each_refusal_and_decoder_error_has_its_row() {
        let refused = |change: fn(&mut Entry)| {
            let mut one = entry();
            change(&mut one);
            refusal(&[one])
        };
        assert_eq!(refused(|_| {}), None);
        assert_eq!(refused(|entry| entry.encrypted = true), Some(Failure::ArchiveEncrypted));
        assert_eq!(refused(|entry| entry.split_after = true), Some(Failure::ArchiveMultiPart));
        assert_eq!(refused(|entry| entry.compression_version = RAR7_VERSION), Some(Failure::ArchiveUnsupported));
        // The decoder would unpack it without end.
        assert_eq!(refused(|entry| entry.size_unknown = true), Some(Failure::ArchiveUnsupported));
        let of = |error: rar_codec::Error| Failure::of_io(&damaged(&error));
        assert_eq!(of(rar_codec::Error::BadMagic), Failure::NotAnArchive);
        assert_eq!(of(rar_codec::Error::Truncated), Failure::ArchiveDamaged);
        assert_eq!(of(rar_codec::Error::BadCrc("data")), Failure::ArchiveChecksum);
        assert_eq!(of(rar_codec::Error::Unsupported("PPMd")), Failure::ArchiveUnsupported);
        assert_eq!(of(rar_codec::Error::Stopped), Failure::Cancelled);
    }
}
