//! A store-only ZIP, put together as it is sent.

use super::zip::{
    DIRECTORY_ENTRY, DIRECTORY_ENTRY_BYTES, END_RECORD, END_RECORD_BYTES, LOCAL_HEADER, LOCAL_HEADER_BYTES, STORED,
};

/// Follows a file's bytes: its checksum and size.
const DESCRIPTOR: u32 = 0x0807_4b50;
const DESCRIPTOR_BYTES: u64 = 16;
/// The file's checksum and size come after its bytes.
const DESCRIPTOR_FLAG: u16 = 1 << 3;
const UTF8_FLAG: u16 = 1 << 11;
/// The version that reads folders and descriptors.
const VERSION: u16 = 20;
/// A folder as DOS marks it.
const FOLDER_ATTRIBUTE: u32 = 0x10;

/// An archive in pieces, handed out in order.
pub struct Zip {
    /// Date over time, as `time::dos_stamp` writes it.
    stamp: u32,
    /// Where the next piece starts.
    offset: u64,
    directory: Vec<u8>,
    entries: u16,
    /// The file begun and not yet ended.
    open: Option<(String, u64)>,
}

impl Zip {
    pub fn new(stamp: u32) -> Zip {
        Zip { stamp, offset: 0, directory: Vec::new(), entries: 0, open: None }
    }

    /// A folder's whole entry; its `name` ends in a slash.
    pub fn folder(&mut self, name: &str) -> Vec<u8> {
        let at = self.offset;
        let head = self.head(name, UTF8_FLAG);
        self.record(name, (UTF8_FLAG, 0, 0), (FOLDER_ATTRIBUTE, at));
        head
    }

    /// What starts a file's entry; its bytes follow, then `end`.
    pub fn begin(&mut self, name: &str) -> Vec<u8> {
        self.open = Some((name.to_string(), self.offset));
        self.head(name, UTF8_FLAG | DESCRIPTOR_FLAG)
    }

    /// What closes the file begun, from its `crc` and `size`.
    pub fn end(&mut self, crc: u32, size: u64) -> Vec<u8> {
        let mut tail = Vec::with_capacity(DESCRIPTOR_BYTES as usize);
        tail.extend(DESCRIPTOR.to_le_bytes());
        tail.extend(crc.to_le_bytes());
        tail.extend((size as u32).to_le_bytes());
        tail.extend((size as u32).to_le_bytes());
        self.offset += size + DESCRIPTOR_BYTES;
        if let Some((name, at)) = self.open.take() {
            self.record(&name, (UTF8_FLAG | DESCRIPTOR_FLAG, crc, size as u32), (0, at));
        }
        tail
    }

    /// The directory and the end record: the archive is whole.
    pub fn finish(self) -> Vec<u8> {
        let mut tail = self.directory;
        let size = tail.len() as u32;
        tail.extend(END_RECORD.to_le_bytes());
        tail.extend([0; 4]);
        tail.extend(self.entries.to_le_bytes());
        tail.extend(self.entries.to_le_bytes());
        tail.extend(size.to_le_bytes());
        tail.extend((self.offset as u32).to_le_bytes());
        tail.extend([0; 2]);
        tail
    }

    /// A local header without checksum or size.
    fn head(&mut self, name: &str, flags: u16) -> Vec<u8> {
        let mut head = Vec::with_capacity(LOCAL_HEADER_BYTES + name.len());
        head.extend(LOCAL_HEADER.to_le_bytes());
        head.extend(VERSION.to_le_bytes());
        head.extend(flags.to_le_bytes());
        head.extend(STORED.to_le_bytes());
        head.extend(self.stamp.to_le_bytes());
        head.extend([0; 12]);
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0; 2]);
        head.extend(name.as_bytes());
        self.offset += head.len() as u64;
        head
    }

    /// Adds a directory entry; `at` is where its header began.
    fn record(&mut self, name: &str, (flags, crc, size): (u16, u32, u32), (attribute, at): (u32, u64)) {
        let directory = &mut self.directory;
        directory.reserve(DIRECTORY_ENTRY_BYTES + name.len());
        directory.extend(DIRECTORY_ENTRY.to_le_bytes());
        directory.extend(VERSION.to_le_bytes());
        directory.extend(VERSION.to_le_bytes());
        directory.extend(flags.to_le_bytes());
        directory.extend(STORED.to_le_bytes());
        directory.extend(self.stamp.to_le_bytes());
        directory.extend(crc.to_le_bytes());
        directory.extend(size.to_le_bytes());
        directory.extend(size.to_le_bytes());
        directory.extend((name.len() as u16).to_le_bytes());
        directory.extend([0; 8]);
        directory.extend(attribute.to_le_bytes());
        directory.extend((at as u32).to_le_bytes());
        directory.extend(name.as_bytes());
        self.entries += 1;
    }
}

/// The archive's bytes: each entry's name length, a file's size.
pub fn length(entries: impl IntoIterator<Item = (usize, Option<u64>)>) -> Option<u64> {
    let mut total = END_RECORD_BYTES as u64;
    let mut count = 0usize;
    for (name, size) in entries {
        let name = u16::try_from(name).ok().map(u64::from)?;
        let data = size.map_or(Some(0), |size| size.checked_add(DESCRIPTOR_BYTES))?;
        total = total.checked_add(LOCAL_HEADER_BYTES as u64 + name + data + DIRECTORY_ENTRY_BYTES as u64 + name)?;
        count += 1;
    }
    (u16::try_from(count).is_ok() && u32::try_from(total).is_ok()).then_some(total)
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
