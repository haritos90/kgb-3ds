//! The stand-in's C calls: file system space and poll.

use std::ffi::{CString, c_char, c_ulong};
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use crate::failure::Failure;
use crate::net::waits::Deadline;
use crate::platform::Space;

fn block_bytes(count: impl Into<u64>, unit: impl Into<u64>) -> u64 {
    count.into().saturating_mul(unit.into())
}

#[cfg(target_os = "macos")]
type BlockCount = u32;
#[cfg(all(not(target_os = "macos"), not(target_env = "musl")))]
type BlockCount = c_ulong;
#[cfg(all(not(target_os = "macos"), target_env = "musl"))]
type BlockCount = u64;
#[repr(C)]
#[derive(Default)]
struct StatVfs {
    block: c_ulong,
    fragment: c_ulong,
    blocks: BlockCount,
    free: BlockCount,
    available: BlockCount,
    files: BlockCount,
    files_free: BlockCount,
    files_available: BlockCount,
    fsid: c_ulong,
    flags: c_ulong,
    name_max: c_ulong,
    #[cfg(not(target_os = "macos"))]
    spare: [i32; 6],
}
unsafe extern "C" {
    fn statvfs(path: *const c_char, stat: *mut StatVfs) -> i32;
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}
unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: Nfds, timeout: i32) -> i32;
}
#[cfg(target_os = "macos")]
type Nfds = u32;
#[cfg(not(target_os = "macos"))]
type Nfds = usize;

/// `poll`'s events: bytes to read, room to write.
pub(super) const POLL_IN: i16 = 0x0001;
pub(super) const POLL_OUT: i16 = 0x0004;

/// One poll until `until`, in whole milliseconds rounded up.
pub(super) fn wait(fd: RawFd, events: i16, until: Deadline) -> io::Result<bool> {
    let timeout_ms = until.left().as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    let mut entry = PollFd { fd, events, revents: 0 };
    // SAFETY: one live entry.
    let result = unsafe { poll(&raw mut entry, 1, timeout_ms) };
    if result < 0 {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            return Ok(false);
        }
        return Err(error);
    }
    Ok(result > 0)
}

/// What the file system holding `root` reports.
fn stat_of(root: &Path) -> io::Result<StatVfs> {
    let path =
        CString::new(root.as_os_str().as_bytes()).map_err(|_| Failure::InvalidPath.io(io::ErrorKind::InvalidInput))?;
    let mut stat = StatVfs::default();
    // SAFETY: a NUL-ended path and a live `stat`.
    if unsafe { statvfs(path.as_ptr(), &raw mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(stat)
}

/// Free and total bytes of the file system holding `root`.
pub(super) fn space(root: &Path) -> io::Result<Space> {
    let stat = stat_of(root)?;
    Ok(Space { free: block_bytes(stat.available, stat.fragment), total: block_bytes(stat.blocks, stat.fragment) })
}

/// The allocation unit of the file system holding `root`.
pub(super) fn cluster(root: &Path) -> io::Result<u64> {
    Ok(block_bytes(1u8, stat_of(root)?.fragment))
}
