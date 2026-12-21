//! Games' save data: its archive by title, its secure value.

use std::ffi::c_void;
use std::io;

use ctru_sys::{
    ARCHIVE_USER_SAVEDATA, FSUSER_ControlSecureSave, FSUSER_FormatSaveData, FSUSER_GetFormatInfo,
    SECURESAVE_ACTION_DELETE, SECUREVALUE_SLOT_SD,
};
use server::platform::{Media, SaveArchive, SaveFormat};

use super::am;
use super::fs::{Archive, binary_path};
use super::result::check;

/// The ID's unique number and variation, as the call wants.
const UNIQUE_AND_VARIATION: u64 = 0x0FFF_FFFF;
/// Nominal block count; the exheader sets the save's real size.
const FORMAT_SAVE_BLOCKS: u32 = 0x200;

fn save_path(title: u64, media: Media) -> [u32; 3] {
    [u32::from(am::mediatype(media)), title as u32, (title >> 32) as u32]
}

/// `title`'s save data on `media`, open until dropped.
pub(super) fn open(title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
    Ok(Box::new(Archive::open_save(title, am::mediatype(media))?))
}

/// Format parameters of `title`'s existing save archive.
pub(super) fn format_info(title: u64, media: Media) -> io::Result<SaveFormat> {
    let path = save_path(title, media);
    let (mut total, mut directories, mut files, mut duplicate) = (0u32, 0u32, 0u32, false);
    // SAFETY: live locals and `path` outlive the call.
    check(unsafe {
        FSUSER_GetFormatInfo(
            &raw mut total,
            &raw mut directories,
            &raw mut files,
            &raw mut duplicate,
            ARCHIVE_USER_SAVEDATA,
            binary_path(&path),
        )
    })?;
    Ok(SaveFormat { directories, files, is_duplicate: duplicate })
}

/// Formats `title`'s save archive after a clean reinstall.
pub(super) fn format(title: u64, media: Media, info: SaveFormat) -> io::Result<()> {
    let path = save_path(title, media);
    let (dir_buckets, file_buckets) = (info.directories.max(1), info.files.max(1));
    // SAFETY: `path` outlives the call; the rest are values.
    check(unsafe {
        FSUSER_FormatSaveData(
            ARCHIVE_USER_SAVEDATA,
            binary_path(&path),
            FORMAT_SAVE_BLOCKS,
            info.directories,
            info.files,
            dir_buckets,
            file_buckets,
            info.is_duplicate,
        )
    })
}

/// Deletes an SD game's secure value; whether one was set.
pub(super) fn delete_secure_value(title: u64) -> io::Result<bool> {
    let mut input: u64 = u64::from(SECUREVALUE_SLOT_SD) << 32 | (title & UNIQUE_AND_VARIATION);
    let mut existed: u8 = 0;
    let (input, existed_at) = ((&raw mut input).cast::<c_void>(), (&raw mut existed).cast::<c_void>());
    let (input_size, output_size) = (size_of::<u64>() as u32, size_of::<u8>() as u32);
    // SAFETY: both pointers are live locals of the sizes given.
    check(unsafe { FSUSER_ControlSecureSave(SECURESAVE_ACTION_DELETE, input, input_size, existed_at, output_size) })?;
    Ok(existed != 0)
}
