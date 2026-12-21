//! Files of a title's NCCH, decrypted by the system.

use std::io;

use ctru_sys::{ARCHIVE_SAVEDATA_AND_CONTENT, FS_MediaType, FS_OPEN_READ, FSUSER_OpenFileDirectly, Handle};
use server::platform::{ExefsPart, FileRead, Media};

use super::am::mediatype;
use super::fs::{binary_path, reader};
use super::result::check;

/// Content archive files of an NCCH, not its save.
const NCCH_DATA: u32 = 0;

/// A file of a title's content archive, decrypted.
pub fn open_content(title: u64, media: FS_MediaType, file: &ContentPath) -> io::Result<Box<dyn FileRead>> {
    let archive = [title as u32, (title >> 32) as u32, u32::from(media), 0];
    let mut h: Handle = 0;
    // SAFETY: a live handle slot; both paths outlive the call.
    check(unsafe {
        FSUSER_OpenFileDirectly(
            &raw mut h,
            ARCHIVE_SAVEDATA_AND_CONTENT,
            binary_path(&archive),
            binary_path(&file.0),
            u32::from(FS_OPEN_READ),
            0,
        )
    })?;
    reader(h)
}

/// A title's RomFS file, decrypted by the system.
pub fn open_romfs(title: u64, media: FS_MediaType) -> io::Result<Box<dyn FileRead>> {
    open_content(title, media, &ContentPath::romfs(0))
}

/// File `part` of a title's ExeFS, opened whole.
pub fn open_exefs(title: u64, media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
    open_content(title, mediatype(media), &ContentPath::exefs(part))
}

/// A content archive file's binary path.
pub struct ContentPath([u32; 5]);

impl ContentPath {
    /// The RomFS section of a content's NCCH.
    const ROMFS: u32 = 0;
    /// Its ExeFS section, a file named after it.
    const EXEFS: u32 = 2;

    /// The RomFS of content `index` in the title's list.
    pub fn romfs(index: u32) -> ContentPath {
        ContentPath([NCCH_DATA, index, ContentPath::ROMFS, 0, 0])
    }

    /// File `part` of the main content's ExeFS.
    pub fn exefs(part: ExefsPart) -> ContentPath {
        let name = part.path_name();
        let word = |at: usize| u32::from_le_bytes([name[at], name[at + 1], name[at + 2], name[at + 3]]);
        ContentPath([NCCH_DATA, 0, ContentPath::EXEFS, word(0), word(4)])
    }
}
