//! The loader's reads of a `.3dsx`, and where they fail.

#[cfg(test)]
mod tests;

use std::io;

use lang::Label;

use super::Unfit;
use crate::bytes::{u16_le, u32_le};
use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::platform::{FileRead, Fs};

/// The header the loader reads whole.
const HEADER_BYTES: usize = 32;
const MAGIC: &[u8] = b"3DSX";
const HEADER_SIZE_AT: usize = 4;
const COUNTS_SIZE_AT: usize = 6;
const CODE_AT: usize = 0x10;
const RODATA_AT: usize = 0x14;
const DATA_AT: usize = 0x18;
const BSS_AT: usize = 0x1C;
/// Added to a size before it is cut to pages.
const PAGE_ROUNDING: u32 = 0xFFF;
/// The page the loader keeps after the segments.
const EXTRA_PAGE: u64 = 0x1000;
/// The page that holds every segment's relocation counts.
const COUNTS_PAGE: usize = 0x1000;
const SEGMENTS: usize = 3;
const WORD: usize = 4;
/// Relocation tables the loader reads; later ones it steps over.
const TABLES_READ: usize = 2;
/// A relocation entry: a skip and a patch count.
const ENTRY_BYTES: u64 = 4;

/// The check a `.3dsx` failed; a code keeps its meaning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flaw {
    /// Empty, or shorter than the header it declares.
    Short,
    /// The first four bytes are not the magic.
    Magic,
    /// Header sizes or a count that cannot be true.
    Sizes,
    /// Ends inside the relocation headers.
    Counts,
    Code,
    Rodata,
    Data,
    /// Ends inside the relocation tables.
    Tables,
}

impl Flaw {
    pub const ALL: [Flaw; 8] =
        [Flaw::Short, Flaw::Magic, Flaw::Sizes, Flaw::Counts, Flaw::Code, Flaw::Rodata, Flaw::Data, Flaw::Tables];

    /// The code shown, logged and answered.
    pub fn code(self) -> &'static str {
        match self {
            Flaw::Short => "3DSX-1",
            Flaw::Magic => "3DSX-2",
            Flaw::Sizes => "3DSX-3",
            Flaw::Counts => "3DSX-4",
            Flaw::Code => "3DSX-5",
            Flaw::Rodata => "3DSX-6",
            Flaw::Data => "3DSX-7",
            Flaw::Tables => "3DSX-8",
        }
    }

    /// The translation that says it in words.
    pub fn words(self) -> Label {
        match self {
            Flaw::Short => Label::BrokenShort,
            Flaw::Magic => Label::BrokenMagic,
            Flaw::Sizes => Label::BrokenSizes,
            Flaw::Counts => Label::BrokenCounts,
            Flaw::Code => Label::BrokenCode,
            Flaw::Rodata => Label::BrokenRodata,
            Flaw::Data => Label::BrokenData,
            Flaw::Tables => Label::BrokenTables,
        }
    }
}

/// Where a cut-off file ends against what its part needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Reach {
    /// Bytes from the start to the end of the part.
    pub need: u64,
    pub have: u64,
}

/// A file that is no program: its flaw and reach.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Broken {
    pub flaw: Flaw,
    pub reach: Option<Reach>,
}

impl Broken {
    fn of(flaw: Flaw) -> Broken {
        Broken { flaw, reach: None }
    }
}

/// Refuses a file the loader would stop on.
pub fn check_program(sd: &dyn Fs, path: &str) -> Result<(), Unfit> {
    let entry = sd.stat(path).map_err(|error| Failure::of_io(&error))?;
    if entry.is_folder {
        return Err(Failure::NotAFile.into());
    }
    let mut file = sd.open(path).map_err(|error| Failure::of_io(&error))?;
    let mut head = [0u8; HEADER_BYTES];
    read_whole(file.as_mut(), 0, &mut head, Reads::of(entry.size, HEADER_BYTES as u64).broken(Flaw::Short))?;
    let header = Header::of(&head)?;
    let mut reads = Reads::of(entry.size, header.start);
    let mut counts = vec![0u8; SEGMENTS * header.tables * WORD];
    if !reads.take(counts.len() as u64) {
        // Before the relocation headers begin, the header itself is cut.
        let cut = if entry.size < header.start {
            Reads::of(entry.size, header.start).broken(Flaw::Short)
        } else {
            reads.broken(Flaw::Counts)
        };
        return Err(cut.into());
    }
    read_whole(file.as_mut(), header.start, &mut counts, reads.broken(Flaw::Counts))?;
    for (flaw, bytes) in [Flaw::Code, Flaw::Rodata, Flaw::Data].into_iter().zip(header.loaded) {
        if !reads.take(bytes) {
            return Err(reads.broken(flaw).into());
        }
    }
    Ok(reads.tables(&counts, header.tables)?)
}

/// Short means `cut`; other failures are the card's.
fn read_whole(file: &mut dyn FileRead, at: u64, buffer: &mut [u8], cut: Broken) -> Result<(), Unfit> {
    read_exact_at(file, at, buffer).map_err(|error| match error.kind() {
        io::ErrorKind::UnexpectedEof => cut.into(),
        _ => Failure::of_io(&error).into(),
    })
}

/// What the loader takes from a header it accepts.
struct Header {
    /// Where the relocation headers start.
    start: u64,
    /// Relocation tables of each segment.
    tables: usize,
    /// What the file holds of each segment, data without bss.
    loaded: [u64; SEGMENTS],
}

impl Header {
    /// The magic, then sizes the loader accepts.
    fn of(head: &[u8]) -> Result<Header, Broken> {
        if !head.starts_with(MAGIC) {
            return Err(Broken::of(Flaw::Magic));
        }
        Header::sized(head).ok_or(Broken::of(Flaw::Sizes))
    }

    /// None for sizes the loader refuses, or misreads.
    fn sized(head: &[u8]) -> Option<Header> {
        let word = |at| u32_le(head, at);
        let sizes = [word(CODE_AT)?, word(RODATA_AT)?, word(DATA_AT)?];
        let data_loaded = sizes[2].checked_sub(word(BSS_AT)?)?;
        let (start, counts_bytes) = (u16_le(head, HEADER_SIZE_AT)?, usize::from(u16_le(head, COUNTS_SIZE_AT)?));
        let is_sound = pages_fit(sizes)
            && usize::from(start) >= HEADER_BYTES
            && counts_bytes % WORD == 0
            && SEGMENTS * counts_bytes <= COUNTS_PAGE;
        let loaded = [sizes[0], sizes[1], data_loaded].map(u64::from);
        is_sound.then_some(Header { start: u64::from(start), tables: counts_bytes / WORD, loaded })
    }
}

/// Whether the sizes, paged, and their sum fit a word.
fn pages_fit(sizes: [u32; SEGMENTS]) -> bool {
    let add = |total: u64, size: u32| size.checked_add(PAGE_ROUNDING).map(|up| total + u64::from(up & !PAGE_ROUNDING));
    sizes.into_iter().try_fold(EXTRA_PAGE, add).is_some_and(|total| u32::try_from(total).is_ok())
}

/// The loader's reads in order, against the file's length.
struct Reads {
    at: u64,
    size: u64,
    limit: u64,
}

impl Reads {
    /// Starts at `at`; the loader's offsets are words.
    fn of(size: u64, at: u64) -> Reads {
        Reads { at, size, limit: size.min(u64::from(u32::MAX)) }
    }

    /// Takes the next `length` bytes; false past the end.
    fn take(&mut self, length: u64) -> bool {
        self.skip(length);
        length == 0 || self.at <= self.limit
    }

    /// Steps over `length` bytes unread.
    fn skip(&mut self, length: u64) {
        self.at = self.at.saturating_add(length);
    }

    /// The file ends inside `flaw`'s part, the reads' last stop.
    fn broken(&self, flaw: Flaw) -> Broken {
        Broken { flaw, reach: Some(Reach { need: self.at, have: self.size }) }
    }

    /// Takes each segment's relocation tables, `per_segment` counted by `counts`.
    fn tables(&mut self, counts: &[u8], per_segment: usize) -> Result<(), Broken> {
        for (index, word) in counts.as_chunks::<WORD>().0.iter().enumerate() {
            let count = u32::from_le_bytes(*word);
            if i32::try_from(count).is_err() {
                return Err(Broken::of(Flaw::Sizes));
            }
            let count = u64::from(count);
            if index % per_segment >= TABLES_READ {
                self.skip(count);
            } else if !self.take(count * ENTRY_BYTES) {
                return Err(self.broken(Flaw::Tables));
            }
        }
        Ok(())
    }
}
