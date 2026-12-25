//! Copies and moves that leave whole files or none.

use std::io;

use super::replacing::{Arrival, Replacing, replace};
use crate::failure::Failure;
use crate::paths;
use crate::platform::{FileRead, FileWrite, Fs};
use crate::pump::{self, Buffer};
use crate::state::{Note, Transfer};
use crate::storage::Storage;
use crate::undo::{self, Room};
use crate::{card, card::discard};

/// Whether moving `from` into `target` copies between storages.
pub fn crosses(from: &str, target: &str) -> bool {
    Storage::of(from) != Storage::of(target)
}

/// Where a copy reads and where it writes.
#[derive(Clone, Copy)]
pub(crate) struct Ends<'a> {
    pub source: &'a dyn Fs,
    pub target: &'a dyn Fs,
    /// Finds the room for the bytes, on the card.
    pub room: Option<&'a Room<'a>>,
}

impl<'a> Ends<'a> {
    /// Both ends in one file system.
    fn within(fs: &'a dyn Fs, room: Option<&'a Room<'a>>) -> Ends<'a> {
        Ends { source: fs, target: fs, room }
    }
}

/// Removes what a copy cut short left beside `to`.
pub(crate) fn clear_spare(fs: &dyn Fs, to: &str) -> io::Result<()> {
    let spare = card::spare_path(to);
    if card::metadata(fs, &spare)?.is_some() { card::remove_tree(fs, &spare) } else { Ok(()) }
}

/// Copies a file or folder; `transfer` counts and cancels.
pub(crate) fn copy(
    fs: &dyn Fs,
    room: Option<&Room<'_>>,
    from: &str,
    to: &str,
    transfer: Option<&Transfer>,
) -> io::Result<()> {
    copy_source(fs, room, from, to, transfer, &mut 0)
}

/// What folder `from` holds, copied into the folder `to`.
pub(crate) fn copy_contents(ends: Ends<'_>, from: &str, to: &str, transfer: Option<&Transfer>) -> io::Result<()> {
    names(ends.source, from)?
        .iter()
        .try_for_each(|name| copy_counted(ends, &paths::join(from, name), &paths::join(to, name), transfer, &mut 0))
}

fn names(fs: &dyn Fs, folder: &str) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    fs.list(folder, &mut |entry| {
        names.push(entry.name);
        true
    })?;
    Ok(names)
}

/// Like `copy`, adding each whole file to `files`.
fn copy_counted(ends: Ends<'_>, from: &str, to: &str, transfer: Option<&Transfer>, files: &mut u64) -> io::Result<()> {
    transfer.map_or(Ok(()), pump::stop_if_cancelled)?;
    if !ends.source.stat(from)?.is_folder {
        copy_file(ends, from, to, transfer)?;
        *files += 1;
        return Ok(());
    }
    match ends.room {
        Some(room) => room.folder(ends.target, to),
        None => ends.target.mkdir(to),
    }?;
    names(ends.source, from)?
        .iter()
        .try_for_each(|name| copy_counted(ends, &paths::join(from, name), &paths::join(to, name), transfer, files))
}

/// A failed copy removes its half file.
fn copy_file(ends: Ends<'_>, from: &str, to: &str, transfer: Option<&Transfer>) -> io::Result<()> {
    let mut file = ends.source.open(from)?;
    let size = file.size();
    let mut out = undo::create(ends.target, ends.room, to, size)?;
    let written = pour(file.as_mut(), out.as_mut(), size, transfer).and_then(|()| out.finish());
    if written.is_err() {
        discard(ends.target, to);
    }
    written
}

/// The first `size` bytes of `from` into `to`.
#[optimize(size)]
fn pour(from: &mut dyn FileRead, to: &mut dyn FileWrite, size: u64, transfer: Option<&Transfer>) -> io::Result<()> {
    let mut buffer = Buffer::default();
    let mut offset = 0;
    let changed = || Failure::FileChanged.io(io::ErrorKind::UnexpectedEof);
    while offset < size {
        let want = usize::try_from(size - offset).unwrap_or(buffer.len()).min(buffer.len());
        let read = |at: u64, into: &mut [u8]| {
            transfer.map_or(Ok(()), pump::stop_if_cancelled)?;
            from.read_at(at, into)
        };
        card::fill_at(read, offset, &mut buffer[..want], changed)?;
        to.write(&buffer[..want])?;
        offset += want as u64;
        if let Some(transfer) = transfer {
            transfer.add(want);
        }
    }
    Ok(())
}

/// Copies, then removes the source; a stopped copy leaves nothing.
pub(crate) fn move_across(
    fs: &dyn Fs,
    room: Option<&Room<'_>>,
    from: &str,
    to: &str,
    transfer: Option<&Transfer>,
) -> io::Result<()> {
    if card::metadata(fs, to)?.is_some() {
        return Err(card::exists_already());
    }
    clear_spare(fs, to)?;
    let spare = card::spare_path(to);
    let copied = copy_counted(Ends::within(fs, room), from, &spare, transfer, &mut 0);
    if let Err(error) = copied.and_then(|()| fs.rename(&spare, to)) {
        discard(fs, &spare);
        return Err(error);
    }
    // Whole now: the move ends, cancelled or not.
    card::remove(fs, from)
}

/// A copy that kept no whole file leaves nothing.
pub(super) fn copy_source(
    fs: &dyn Fs,
    room: Option<&Room<'_>>,
    from: &str,
    to: &str,
    transfer: Option<&Transfer>,
    files: &mut u64,
) -> io::Result<()> {
    clear_spare(fs, to)?;
    let spare = card::spare_path(to);
    let mut whole = 0;
    let copied = copy_counted(Ends::within(fs, room), from, &spare, transfer, &mut whole);
    if copied.is_err() && whole == 0 {
        discard(fs, &spare);
        return copied;
    }
    fs.rename(&spare, to).inspect_err(|_| discard(fs, &spare))?;
    *files += whole;
    copied
}

/// Moves what the folder `from` holds into the folder `to`.
pub(crate) fn merge(fs: &dyn Fs, from: &str, to: &str) -> io::Result<()> {
    let is_folder = |path: &str| fs.stat(path).is_ok_and(|found| found.is_folder);
    let mut folders = vec![(from.to_string(), to.to_string())];
    while let Some((from, to)) = folders.pop() {
        for name in names(fs, &from)? {
            let (from, to) = (paths::join(&from, &name), paths::join(&to, &name));
            match fs.rename(&from, &to) {
                // One that is there already takes the rest.
                Err(_) if is_folder(&from) && is_folder(&to) => folders.push((from, to)),
                moved => moved?,
            }
        }
    }
    Ok(())
}

/// Copies `from` beside the taken `to`, then lands it there.
pub(crate) fn copy_over(
    at: &Replacing,
    room: Option<&Room<'_>>,
    from: &str,
    to: &str,
    files: &mut u64,
) -> io::Result<()> {
    clear_spare(at.fs, to)?;
    let spare = card::spare_path(to);
    let mut copied = 0;
    let landed = copy_counted(Ends::within(at.fs, room), from, &spare, Some(at.transfer), &mut copied)
        .and_then(|()| replace(at, to, Arrival::Renamed(&spare)));
    match &landed {
        Ok(()) => *files += copied,
        // A stopped or failed copy leaves no spare.
        Err(_) if at.fs.stat(&spare).is_ok() => {
            at.state.log_err(card::remove_tree(at.fs, &spare), |cause| Note::remove_failed(&spare, cause));
        }
        Err(_) => {}
    }
    landed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pump::BUFFER_SIZE;

    struct ShortRead<'a> {
        data: &'a [u8],
        sizes: &'a [usize],
        step: usize,
    }

    impl FileRead for ShortRead<'_> {
        fn size(&self) -> u64 {
            self.data.len() as u64
        }

        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            let at = offset as usize;
            let limit = self.sizes[self.step % self.sizes.len()];
            self.step += 1;
            let n = buffer.len().min(self.data.len().saturating_sub(at)).min(limit);
            buffer[..n].copy_from_slice(&self.data[at..at + n]);
            Ok(n)
        }
    }

    struct RecordedWrite {
        offset: u64,
        writes: Vec<(u64, usize)>,
        data: Vec<u8>,
    }

    impl FileWrite for RecordedWrite {
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.writes.push((self.offset, bytes.len()));
            self.data.extend_from_slice(bytes);
            self.offset += bytes.len() as u64;
            Ok(())
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn pour_keeps_mid_stream_writes_aligned_across_short_reads() {
        let bytes: Vec<u8> = (0..BUFFER_SIZE * 3 + 7_777).map(|i| ((i * 19) % 251) as u8).collect();
        let sizes = [1448, 22_712, 99_752];
        let mut from = ShortRead { data: &bytes, sizes: &sizes, step: 0 };
        let mut to = RecordedWrite { offset: 0, writes: Vec::new(), data: Vec::new() };
        pour(&mut from, &mut to, bytes.len() as u64, None).unwrap();
        assert_eq!(to.data, bytes);
        assert_eq!(to.writes.len(), 4);
        for (index, &(offset, len)) in to.writes[..3].iter().enumerate() {
            assert_eq!((offset, len), ((index * BUFFER_SIZE) as u64, BUFFER_SIZE));
        }
        assert_eq!(to.writes[3], ((3 * BUFFER_SIZE) as u64, 7_777));
    }
}
