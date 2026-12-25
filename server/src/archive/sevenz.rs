//! 7z archives, read as a stream from the card.

use std::io::{self, BufReader, Read, Seek, SeekFrom};

use sevenz_rust2::{Archive, ArchiveEntry, ArchiveReader, Coder, EncoderMethod, Error, Password};

use super::{Contents, DECODER_EXTRA_BYTES, ExtractError, Inspection, Refusal, Target, pass, sum, wants};
use crate::bytes::u32_le;
use crate::failure::Failure;
use crate::platform::FileRead;

/// One card read serves many small ones.
const READ_AHEAD_BYTES: usize = 64 * 1024;

/// A card file as a seekable stream.
struct Stream {
    file: Box<dyn FileRead>,
    at: u64,
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let got = self.file.read_at(self.at, buffer)?;
        self.at += got as u64;
        Ok(got)
    }
}

impl Seek for Stream {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.file.size().checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = target.ok_or_else(|| Failure::ArchiveDamaged.invalid())?;
        Ok(self.at)
    }
}

/// What the decoder asks for stands in for the dictionary.
fn needed(actaul_kb: usize, budget: u64) -> Refusal {
    Refusal::dictionary(actaul_kb as u64 * 1024, budget)
}

fn explain(error: Error, budget: u64) -> ExtractError {
    match error {
        Error::MaxMemLimited { actaul_kb, .. } => needed(actaul_kb, budget).into(),
        other => damage(other).into(),
    }
}

/// A decoder error besides one of memory.
fn damage(error: Error) -> io::Error {
    match error {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => Failure::ArchiveEncrypted.invalid(),
        Error::UnsupportedCompressionMethod(_) | Error::Unsupported(_) => Failure::ArchiveUnsupported.invalid(),
        Error::BadSignature(_) => Failure::NotAnArchive.invalid(),
        Error::ChecksumVerificationFailed | Error::NextHeaderCrcMismatch => Failure::ArchiveChecksum.invalid(),
        Error::Io(inner, _) => inner,
        _ => Failure::ArchiveDamaged.invalid(),
    }
}

/// The dictionary an LZMA or LZMA2 coder declares.
fn dictionary_bytes(coder: &Coder) -> Option<u64> {
    let (method, properties) = (coder.encoder_method_id(), coder.properties());
    if method == EncoderMethod::ID_LZMA2 {
        // One byte: two or three, shifted; 40 means 4 GiB.
        let bits = u32::from(*properties.first()?);
        let sized = |bits: u32| u64::from(2 | (bits & 1)) << (bits / 2 + 11);
        Some(if bits < 40 { sized(bits) } else { u64::from(u32::MAX) })
    } else if method == EncoderMethod::ID_LZMA {
        u32_le(properties, 1).map(u64::from)
    } else {
        None
    }
}

/// Why the archive's largest dictionary cannot be held, if so.
fn refusal(archive: &Archive, budget: u64) -> Option<Refusal> {
    let coders = archive.blocks.iter().flat_map(|block| &block.coders);
    let dictionary = coders.filter_map(dictionary_bytes).max()?;
    (dictionary + DECODER_EXTRA_BYTES > budget).then(|| Refusal::dictionary(dictionary, budget))
}

fn stream(file: Box<dyn FileRead>) -> BufReader<Stream> {
    BufReader::with_capacity(READ_AHEAD_BYTES, Stream { file, at: 0 })
}

/// The decoder's memory limit, in the unit it takes.
fn limit_kb(budget: u64) -> usize {
    usize::try_from(budget / 1024).unwrap_or(usize::MAX)
}

pub(super) fn inspect(file: Box<dyn FileRead>, budget: u64) -> io::Result<Inspection> {
    let read = Archive::read_with_memory_limit(&mut stream(file), &Password::empty(), limit_kb(budget));
    let archive = match read {
        Ok(archive) => archive,
        // The list of files is itself packed too large.
        Err(Error::MaxMemLimited { actaul_kb, .. }) => {
            return Ok(Inspection { contents: None, refusal: Some(needed(actaul_kb, budget)) });
        }
        Err(error) => return Err(damage(error)),
    };
    let files = || archive.files.iter().filter(|entry| !entry.is_directory);
    let contents = Contents { files: files().count() as u64, bytes: sum(files().map(|entry| entry.size)) };
    Ok(Inspection { contents: Some(contents), refusal: refusal(&archive, budget) })
}

pub(super) fn extract(file: Box<dyn FileRead>, out: &dyn Target, budget: u64) -> Result<u64, ExtractError> {
    let opened = ArchiveReader::new_with_memory_limit(stream(file), Password::empty(), limit_kb(budget));
    let mut reader = opened.map_err(|error| explain(error, budget))?;
    if let Some(refusal) = refusal(reader.archive(), budget) {
        return Err(refusal.into());
    }
    // One thread: each decoder takes memory.
    reader.set_thread_count(1);
    let mut sizes = Vec::new();
    for entry in &reader.archive().files {
        if wants(out, &entry.name)? {
            sizes.push((!entry.is_directory).then_some(entry.size));
        }
    }
    let total = out.begin(&sizes)?;
    let mut left = sizes.len();
    let mut place = |entry: &ArchiveEntry, data: &mut dyn Read| {
        if left == 0 {
            // Skips the rest of the block unread.
            return Ok(false);
        }
        if !wants(out, &entry.name)? {
            // Later files of the block need it read.
            return pass(data, out.transfer()).map(|()| true);
        }
        left -= 1;
        if entry.is_directory {
            out.folder(&entry.name)?;
        } else {
            out.file(&entry.name, entry.size, &mut |output| output.fill(data))?;
        }
        Ok(true)
    };
    let each = |entry: &ArchiveEntry, data: &mut dyn Read| {
        place(entry, data).map_err(|error| Error::Io(error, "extract".into()))
    };
    reader.for_each_entries(each).map_err(|error| explain(error, budget))?;
    Ok(total)
}
