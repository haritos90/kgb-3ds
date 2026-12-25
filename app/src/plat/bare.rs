//! The panic hook's own card access: no heap, no lock.

use std::ffi::c_void;

use ctru_sys::{
    ARCHIVE_SDMC, FS_Archive, FS_OPEN_CREATE, FS_OPEN_WRITE, FS_Path, FS_WRITE_FLUSH, FSFILE_Close, FSFILE_GetSize,
    FSFILE_Write, FSUSER_CloseArchive, FSUSER_CreateDirectory, FSUSER_OpenArchive, FSUSER_OpenFile, Handle, PATH_UTF16,
    svcSleepThread,
};
use server::card::dirs;
use server::storage::PANICS_FILE;

use super::fs::empty_path;
use super::result::answered;
use crate::crash;
use crate::period::PANIC_REST;
use crate::platform::Answer;

/// An ASCII path and its end, made when compiling.
struct Path<const N: usize>([u16; N]);

impl<const N: usize> Path<N> {
    const fn of(text: &str) -> Path<N> {
        assert!(text.is_ascii() && text.len() + 1 == N);
        let (mut units, mut at) = ([0; N], 0);
        while at < text.len() {
            units[at] = text.as_bytes()[at] as u16;
            at += 1;
        }
        Path(units)
    }

    fn as_raw(&self) -> FS_Path {
        FS_Path { type_: PATH_UTF16, size: size_of_val(&self.0) as u32, data: self.0.as_ptr().cast::<c_void>() }
    }
}

static HOMEBREW: Path<{ dirs::HOMEBREW.len() + 1 }> = Path::of(dirs::HOMEBREW);
static APP: Path<{ dirs::APP.len() + 1 }> = Path::of(dirs::APP);
static PANICS: Path<{ PANICS_FILE.len() + 1 }> = Path::of(PANICS_FILE);

fn open(card: FS_Archive) -> Result<Handle, i32> {
    let mut file: Handle = 0;
    let flags = u32::from(FS_OPEN_WRITE | FS_OPEN_CREATE);
    // SAFETY: a live slot, the open archive, a static path.
    answered(unsafe { FSUSER_OpenFile(&raw mut file, card, PANICS.as_raw(), flags, 0) }).map(|()| file)
}

/// A first start may not have made them yet.
fn make_folders(card: FS_Archive) {
    for folder in [HOMEBREW.as_raw(), APP.as_raw()] {
        // SAFETY: the open archive and a static path.
        answered(unsafe { FSUSER_CreateDirectory(card, folder, 0) }).ok();
    }
}

fn add(file: Handle, record: &[u8]) -> Answer {
    let (mut size, mut written) = (0u64, 0u32);
    // SAFETY: an open file and a live local.
    answered(unsafe { FSFILE_GetSize(file, &raw mut size) })?;
    let (at, bytes, length) = (crash::next_at(size), record.as_ptr().cast::<c_void>(), record.len() as u32);
    // SAFETY: an open file, `length` bytes to write, `written` live.
    answered(unsafe { FSFILE_Write(file, &raw mut written, at, bytes, length, u32::from(FS_WRITE_FLUSH)) })
}

/// A pause without std, whose own can panic.
pub fn rest() {
    // SAFETY: only the calling thread pauses.
    unsafe { svcSleepThread(PANIC_REST.as_nanos() as i64) };
}

/// Adds `record` to the panics, if the card allows.
pub fn add_panic(record: &[u8]) {
    let mut card: FS_Archive = 0;
    // SAFETY: a live handle slot and a static empty path.
    if answered(unsafe { FSUSER_OpenArchive(&raw mut card, ARCHIVE_SDMC, empty_path()) }).is_err() {
        return;
    }
    let opened = open(card).or_else(|_| {
        make_folders(card);
        open(card)
    });
    if let Ok(file) = opened {
        add(file, record).ok();
        // SAFETY: closes the file opened above, once.
        answered(unsafe { FSFILE_Close(file) }).ok();
    }
    // SAFETY: closes the archive opened above, once.
    answered(unsafe { FSUSER_CloseArchive(card) }).ok();
}
