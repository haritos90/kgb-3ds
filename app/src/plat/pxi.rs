//! Installed titles' contents, through the fs module's session.

use std::arch::global_asm;
use std::ffi::{CStr, c_char};
use std::io;

use ctru_sys::{
    FS_OPEN_READ, FSPXI_Archive, FSPXI_CloseArchive, FSPXI_CloseFile, FSPXI_File, FSPXI_OpenArchive, FSPXI_OpenFile,
    FSPXI_ReadFile, Handle, svcCloseHandle,
};
use server::ncch;
use server::platform::Media;

use super::am::mediatype;
use super::fs::binary_path;
use super::luma;
use super::result::check;

/// Luma3DS hands this process a session another one opened.
const STEAL_CLIENT_SESSION: u32 = 0;
/// The fs module's session to Process9.
const PXI_FS: &CStr = c"PxiFS0";
/// A title's contents, which fs:USER does not open.
const TITLE_CONTENTS: u32 = 0x2345678A;
/// A content's NCCH as stored, by its index.
const RAW_CONTENT: u32 = 2;
const MAIN_CONTENT: u32 = 0;

// Luma3DS's svcControlService, which libctru does not wrap.
global_asm!(
    ".pushsection .text.kgb_control_service, \"ax\", %progbits",
    ".global kgb_control_service",
    ".type kgb_control_service, %function",
    ".align 2",
    "kgb_control_service:",
    "svc 0xB0",
    "bx lr",
    ".popsection",
);

unsafe extern "C" {
    fn kgb_control_service(operation: u32, out: *mut Handle, name: *const c_char) -> ctru_sys::Result;
}

/// The main content's NCCH header, magic through flags.
pub fn ncch_head(title: u64, media: Media) -> io::Result<Vec<u8>> {
    // Without Luma3DS the call would end the app.
    luma().ok_or(io::ErrorKind::Unsupported)?;
    let mut session: Handle = 0;
    // SAFETY: a live handle slot and a zero-ended name.
    check(unsafe { kgb_control_service(STEAL_CLIENT_SESSION, &raw mut session, PXI_FS.as_ptr()) })?;
    let head = from_archive(session, title, media);
    // SAFETY: closes this process's handle to the session, once.
    let closed = check(unsafe { svcCloseHandle(session) });
    head.and_then(|head| closed.map(|()| head))
}

fn from_archive(session: Handle, title: u64, media: Media) -> io::Result<Vec<u8>> {
    let path = [title as u32, (title >> 32) as u32, u32::from(mediatype(media)), 0];
    let mut archive: FSPXI_Archive = 0;
    // SAFETY: a live archive slot; the path outlives the call.
    check(unsafe { FSPXI_OpenArchive(session, &raw mut archive, TITLE_CONTENTS, binary_path(&path)) })?;
    let head = from_content(session, archive);
    // SAFETY: closes the archive opened above, once.
    let closed = check(unsafe { FSPXI_CloseArchive(session, archive) });
    head.and_then(|head| closed.map(|()| head))
}

fn from_content(session: Handle, archive: FSPXI_Archive) -> io::Result<Vec<u8>> {
    let path = [RAW_CONTENT, MAIN_CONTENT, 0, 0, 0];
    let mut file: FSPXI_File = 0;
    let read = u32::from(FS_OPEN_READ);
    // SAFETY: a live file slot; the path outlives the call.
    check(unsafe { FSPXI_OpenFile(session, &raw mut file, archive, binary_path(&path), read, 0) })?;
    let (mut head, mut got) = (vec![0u8; ncch::FLAGS_BYTES], 0u32);
    let (at, size) = (ncch::MAGIC_AT as u64, head.len() as u32);
    // SAFETY: `head` holds `size` bytes; `got` is live.
    let done = check(unsafe { FSPXI_ReadFile(session, file, &raw mut got, at, head.as_mut_ptr().cast(), size) });
    // SAFETY: closes the file opened above, once.
    let closed = check(unsafe { FSPXI_CloseFile(session, file) });
    head.truncate(got as usize);
    done.and(closed).map(|()| head)
}
