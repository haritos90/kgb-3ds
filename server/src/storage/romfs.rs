//! A title's RomFS: its tree read once, data on demand.

use std::io;
use std::sync::{Arc, Mutex};

use super::game_card::read_only;
use super::plain;
use crate::bytes::{u32_le, u64_le};
use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::detail_size;

/// The header: ten little-endian words.
const HEADER_BYTES: usize = 0x28;
const DIR_TABLE_WORD: usize = 3;
const FILE_TABLE_WORD: usize = 7;
const DATA_WORD: usize = 9;
/// An offset that leads nowhere.
const NONE: u32 = u32::MAX;
/// The most both tables may take in memory.
const TABLES_MAX_BYTES: u64 = 8 << 20;

type Shared = Arc<Mutex<Box<dyn FileRead>>>;

/// The error for a tree entry that leads nowhere.
fn damaged(at: u32) -> io::Error {
    Failure::CardUnreadable.io_with(io::ErrorKind::InvalidData, format!("{at:#x}"))
}

fn not_found() -> io::Error {
    Failure::NotFound.io(io::ErrorKind::NotFound)
}

/// One entry of a table, before its UTF-16 name.
trait Record<'a>: Sized {
    const BYTES: usize;
    fn read(table: &'a [u8], at: usize) -> Option<Self>;
    fn sibling(&self) -> u32;
    fn name(&self) -> &'a [u8];

    fn is_named(&self, name: &str) -> bool {
        units(self.name()).eq(name.encode_utf16())
    }

    fn text(&self) -> String {
        char::decode_utf16(units(self.name()))
            .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    }
}

/// A name's UTF-16 units.
fn units(name: &[u8]) -> impl Iterator<Item = u16> + '_ {
    name.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair))
}

/// The name that follows an entry's fixed part.
fn name_after(table: &[u8], at: usize, fixed: usize) -> Option<&[u8]> {
    let length = u32_le(table, at + fixed - 4)? as usize;
    table.get(at + fixed..at + fixed + length)
}

struct Folder<'a> {
    sibling: u32,
    /// The first child folder and file.
    folders: u32,
    files: u32,
    name: &'a [u8],
}

impl<'a> Record<'a> for Folder<'a> {
    const BYTES: usize = 0x18;

    fn read(table: &'a [u8], at: usize) -> Option<Folder<'a>> {
        let name = name_after(table, at, Self::BYTES)?;
        Some(Folder {
            sibling: u32_le(table, at + 4)?,
            folders: u32_le(table, at + 8)?,
            files: u32_le(table, at + 12)?,
            name,
        })
    }

    fn sibling(&self) -> u32 {
        self.sibling
    }

    fn name(&self) -> &'a [u8] {
        self.name
    }
}

struct File<'a> {
    sibling: u32,
    /// From the start of file data.
    offset: u64,
    size: u64,
    name: &'a [u8],
}

impl<'a> Record<'a> for File<'a> {
    const BYTES: usize = 0x20;

    fn read(table: &'a [u8], at: usize) -> Option<File<'a>> {
        let name = name_after(table, at, Self::BYTES)?;
        Some(File {
            sibling: u32_le(table, at + 4)?,
            offset: u64_le(table, at + 8)?,
            size: u64_le(table, at + 16)?,
            name,
        })
    }

    fn sibling(&self) -> u32 {
        self.sibling
    }

    fn name(&self) -> &'a [u8] {
        self.name
    }
}

fn record<'a, R: Record<'a>>(table: &'a [u8], at: u32) -> io::Result<R> {
    R::read(table, at as usize).ok_or_else(|| damaged(at))
}

/// Calls `each` along a sibling chain; a loop is damage.
fn walk<'a, R: Record<'a>>(table: &'a [u8], first: u32, each: &mut dyn FnMut(u32, &R) -> bool) -> io::Result<()> {
    let mut at = first;
    for _ in 0..=table.len() / R::BYTES {
        if at == NONE {
            return Ok(());
        }
        let found: R = record(table, at)?;
        if !each(at, &found) {
            return Ok(());
        }
        at = found.sibling();
    }
    Err(damaged(first))
}

/// What a path names.
#[derive(Clone, Copy)]
enum Node {
    Folder(u32),
    File(u32),
}

/// The folder and file tables, and where data starts.
struct Tables {
    folders: Vec<u8>,
    files: Vec<u8>,
    data: u64,
}

impl Tables {
    fn read(file: &mut dyn FileRead, max_tables: u64) -> io::Result<Tables> {
        let mut header = [0u8; HEADER_BYTES];
        read_exact_at(file, 0, &mut header)?;
        let word = |index: usize| u32_le(&header, index * 4).unwrap_or_default();
        if word(0) as usize != HEADER_BYTES {
            return Err(damaged(0));
        }
        let span = |index: usize| (u64::from(word(index)), u64::from(word(index + 1)));
        let ((folders_at, folders_size), (files_at, files_size)) = (span(DIR_TABLE_WORD), span(FILE_TABLE_WORD));
        if folders_size + files_size > max_tables {
            let tables = detail_size(folders_size + files_size);
            return Err(Failure::CardUnreadable.io_with(io::ErrorKind::OutOfMemory, tables));
        }
        let mut table = |at: u64, size: u64| -> io::Result<Vec<u8>> {
            let mut bytes = vec![0; size as usize];
            read_exact_at(file, at, &mut bytes)?;
            Ok(bytes)
        };
        Ok(Tables {
            folders: table(folders_at, folders_size)?,
            files: table(files_at, files_size)?,
            data: u64::from(word(DATA_WORD)),
        })
    }

    /// The entry called `name` in the folder at `at`.
    fn child(&self, at: u32, name: &str) -> io::Result<Option<Node>> {
        let folder: Folder = record(&self.folders, at)?;
        let mut found = None;
        walk(&self.folders, folder.folders, &mut |at, child: &Folder| {
            found = child.is_named(name).then_some(Node::Folder(at));
            found.is_none()
        })?;
        if found.is_none() {
            walk(&self.files, folder.files, &mut |at, child: &File| {
                found = child.is_named(name).then_some(Node::File(at));
                found.is_none()
            })?;
        }
        Ok(found)
    }

    fn find(&self, path: &str) -> io::Result<Node> {
        plain(path)?.split('/').filter(|part| !part.is_empty()).try_fold(Node::Folder(0), |node, part| match node {
            Node::Folder(at) => self.child(at, part)?.ok_or_else(not_found),
            Node::File(_) => Err(not_found()),
        })
    }

    fn entry(&self, node: Node, name: String) -> io::Result<Entry> {
        let size = match node {
            Node::Folder(_) => None,
            Node::File(at) => Some(record::<File>(&self.files, at)?.size),
        };
        Ok(Entry { name, is_folder: size.is_none(), size: size.unwrap_or(0), mtime: None, is_hidden: false })
    }
}

/// A file's bytes inside the RomFS.
struct Window {
    file: Shared,
    start: u64,
    size: u64,
}

impl FileRead for Window {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.size.saturating_sub(offset)).unwrap_or(usize::MAX);
        let take = buffer.len().min(left);
        if take == 0 {
            return Ok(0);
        }
        self.file.locked().read_at(self.start + offset, &mut buffer[..take])
    }
}

/// A title's RomFS, read-only, from its level-3 file.
pub struct RomFs {
    file: Shared,
    max_tables: u64,
    /// Read at the first look inside, kept until dropped.
    tables: Mutex<Option<Arc<Tables>>>,
}

impl RomFs {
    pub fn new(file: Box<dyn FileRead>) -> RomFs {
        RomFs::with_max_tables(file, TABLES_MAX_BYTES)
    }

    /// As `new`, refusing metadata tables larger than `max_tables`.
    pub fn with_max_tables(file: Box<dyn FileRead>, max_tables: u64) -> RomFs {
        RomFs { file: Arc::new(Mutex::new(file)), max_tables, tables: Mutex::new(None) }
    }

    /// Level 3 whole, through the one open file.
    pub fn whole(&self) -> Box<dyn FileRead> {
        let size = self.file.locked().size();
        Box::new(Window { file: self.file.clone(), start: 0, size })
    }

    fn tables(&self) -> io::Result<Arc<Tables>> {
        let mut slot = self.tables.locked();
        if let Some(tables) = slot.as_ref() {
            return Ok(tables.clone());
        }
        let tables = Arc::new(Tables::read(self.file.locked().as_mut(), self.max_tables)?);
        *slot = Some(tables.clone());
        Ok(tables)
    }
}

impl Fs for RomFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let tables = self.tables()?;
        tables.entry(tables.find(path)?, paths::name(path).to_string())
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        let tables = self.tables()?;
        let Node::Folder(at) = tables.find(path)? else {
            return Err(Failure::NotAFolder.io(io::ErrorKind::NotADirectory));
        };
        let folder: Folder = record(&tables.folders, at)?;
        let mut going = true;
        walk(&tables.folders, folder.folders, &mut |_, child: &Folder| {
            going = each(Entry { name: child.text(), is_folder: true, size: 0, mtime: None, is_hidden: false });
            going
        })?;
        if !going {
            return Ok(());
        }
        walk(&tables.files, folder.files, &mut |_, child: &File| {
            each(Entry { name: child.text(), is_folder: false, size: child.size, mtime: None, is_hidden: false })
        })
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let tables = self.tables()?;
        let Node::File(at) = tables.find(path)? else { return Err(Failure::NotAFile.io(io::ErrorKind::IsADirectory)) };
        let found: File = record(&tables.files, at)?;
        Ok(Box::new(Window { file: self.file.clone(), start: tables.data + found.offset, size: found.size }))
    }

    fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_dir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn space(&self) -> io::Result<Space> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
pub(super) mod tests;
