//! The games table, read line by line through one buffer.

use std::io;

use super::index::Source;
use super::row::{Columns, Row};
use super::{LINE_MAX_BYTES, ROWS_MAX};
use crate::failure::Failure;
use crate::platform::FileRead;

/// Ends a line.
const LINE_END: u8 = b'\n';

/// The bytes of a file whose lines are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) start: u64,
    pub(super) end: u64,
    /// A line of more bytes is skipped.
    pub(super) longest: usize,
}

/// What scans meet at line ends and the span's end.
pub(super) enum Piece<'a> {
    /// `bytes` start `at` bytes into the file, end dropped.
    Line { at: u64, bytes: &'a [u8] },
    /// Longer than the longest, or cut off by the end.
    Skipped,
}

/// Each line of `span` via `chunk`; `seen` gets every byte.
#[optimize(speed)]
pub(super) fn lines(
    file: &mut Source<'_>,
    span: Span,
    chunk: &mut [u8],
    mut seen: impl FnMut(&[u8]),
    mut each: impl FnMut(Piece<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let Span { end, longest, .. } = span;
    // `chunk[0]` sits at `start`; `kept` bytes wait there.
    let (mut read, mut start, mut kept, mut is_long) = (span.start, span.start, 0usize, false);
    while read < end {
        let room = (chunk.len() - kept).min(usize::try_from(end - read).unwrap_or(usize::MAX));
        let got = file.read_at(read, &mut chunk[kept..kept + room])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        seen(&chunk[kept..kept + got]);
        read += got as u64;
        let filled = kept + got;
        let mut from = 0;
        while let Some(length) = chunk[from..filled].iter().position(|byte| *byte == LINE_END) {
            let bytes = &chunk[from..from + length];
            let is_skipped = is_long || length > longest;
            each(if is_skipped { Piece::Skipped } else { Piece::Line { at: start + from as u64, bytes } })?;
            is_long = false;
            from += length + 1;
        }
        is_long |= filled - from > longest;
        if is_long {
            (start, kept) = (read, 0);
        } else {
            chunk.copy_within(from..filled, 0);
            (start, kept) = (start + from as u64, filled - from);
        }
    }
    if is_long || kept > 0 { each(Piece::Skipped) } else { Ok(()) }
}

/// What one pass over the table found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Tally {
    pub(super) columns: Columns,
    pub(super) rows: u32,
    /// Rows that could not be read, or past `ROWS_MAX`.
    pub(super) skipped: u32,
}

/// A good row and the place of its line.
pub(super) struct Placed<'a> {
    pub(super) row: Row<'a>,
    pub(super) at: u64,
    pub(super) length: usize,
}

/// The error for a header lacking a needed column.
fn unreadable() -> io::Error {
    Failure::InvalidData.invalid()
}

/// Each good row after the header, in the table's order.
#[optimize(speed)]
pub(super) fn rows(
    file: &mut dyn FileRead,
    chunk: &mut [u8],
    seen: impl FnMut(&[u8]),
    mut each: impl FnMut(Placed<'_>) -> io::Result<()>,
) -> io::Result<Tally> {
    let mut columns: Option<Columns> = None;
    let (mut rows, mut skipped) = (0u32, 0u32);
    let whole = Span { start: 0, end: file.size(), longest: LINE_MAX_BYTES };
    lines(&mut Source::File(file), whole, chunk, seen, |piece| {
        let placed = match (piece, columns) {
            (Piece::Skipped, None) => return Err(unreadable()),
            (Piece::Line { bytes, .. }, None) => {
                columns = Some(header(bytes).ok_or_else(unreadable)?);
                return Ok(());
            }
            (Piece::Line { bytes, .. }, Some(_)) if bytes.iter().all(|byte| *byte == b'\r') => return Ok(()),
            (Piece::Line { at, bytes }, Some(known)) => {
                Row::of(bytes, known).map(|row| Placed { row, at, length: bytes.len() })
            }
            (Piece::Skipped, Some(_)) => None,
        };
        match placed {
            Some(placed) if (rows as usize) < ROWS_MAX => {
                rows += 1;
                each(placed)
            }
            _ => {
                skipped += 1;
                Ok(())
            }
        }
    })?;
    Ok(Tally { columns: columns.ok_or_else(unreadable)?, rows, skipped })
}

fn header(line: &[u8]) -> Option<Columns> {
    std::str::from_utf8(line).ok().and_then(|line| Columns::of_header(line.trim_end_matches('\r')))
}
