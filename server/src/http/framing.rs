//! Lines and body framing, shared by requests and responses.

use std::io;

use crate::failure::Failure;

/// Most bytes of a head, and of a body's trailers.
pub const MAX_HEAD_BYTES: usize = 16 * 1024;
pub const MAX_CHUNK_LINE_BYTES: usize = 1024;

/// What in a body's framing does not parse.
#[derive(Clone, Copy, Debug)]
pub enum Broken {
    LineEnding,
    ChunkOverrun,
    ChunkSize,
    Trailer,
}

fn broken(part: Broken) -> io::Error {
    Failure::InvalidFraming.io_with(io::ErrorKind::InvalidData, format!("{part:?}"))
}

/// The error for a stream that ended early.
pub fn cut_short() -> io::Error {
    Failure::ConnectionClosed.io(io::ErrorKind::UnexpectedEof)
}

/// How the body's end is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// So many bytes remain.
    Length(u64),
    /// Bytes left of this chunk; a line break follows each.
    Chunk {
        left: u64,
        owes_break: bool,
    },
    /// The stream's end ends the body.
    UntilClose,
    Done,
}

impl Framing {
    /// The framing once `n` more body bytes are read.
    pub fn after(self, n: usize) -> Framing {
        let n = n as u64;
        match self {
            Framing::Length(left) if left <= n => Framing::Done,
            Framing::Length(left) => Framing::Length(left - n),
            Framing::Chunk { left, .. } => Framing::Chunk { left: left.saturating_sub(n), owes_break: true },
            other => other,
        }
    }
}

/// Which line endings a peer may send.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Endings {
    /// CR LF only, as requests must.
    Strict,
    /// A lone LF too, as old servers send.
    Lenient,
}

/// A stream with bytes read ahead of the parser.
pub trait Ahead {
    /// The bytes read ahead; empty once the stream ended.
    fn ahead(&mut self) -> io::Result<&[u8]>;
    /// Marks `n` bytes of `ahead` as read.
    fn consume(&mut self, n: usize);
}

/// Appends a line to `out`, ending removed; gives its length.
pub fn line(input: &mut impl Ahead, budget: &mut usize, endings: Endings, out: &mut Vec<u8>) -> io::Result<usize> {
    let start = out.len();
    loop {
        let ahead = input.ahead()?;
        if ahead.is_empty() {
            return Err(cut_short());
        }
        let end = ahead.iter().position(|byte| *byte == b'\n');
        let taken = end.map_or(ahead.len(), |at| at + 1);
        // A spent budget marks a line too long.
        let Some(rest) = budget.checked_sub(taken) else {
            *budget = 0;
            return Err(Failure::LineTooLong.invalid());
        };
        *budget = rest;
        out.extend_from_slice(&ahead[..taken]);
        input.consume(taken);
        if end.is_some() {
            break;
        }
    }
    out.pop();
    let has_return = out.len() > start && out.ends_with(b"\r");
    if endings == Endings::Strict && !has_return {
        return Err(broken(Broken::LineEnding));
    }
    if has_return {
        out.pop();
    }
    Ok(out.len() - start)
}

/// Digits only; `u64::from_str` would take a sign.
pub fn number(digits: &[u8], radix: u32) -> Option<u64> {
    let text = std::str::from_utf8(digits).ok()?;
    let is_digits = !text.is_empty() && text.chars().all(|character| character.is_digit(radix));
    is_digits.then(|| u64::from_str_radix(text, radix).ok()).flatten()
}

/// Reads the next chunk size into `text`, then trailers.
pub fn next_chunk(
    input: &mut impl Ahead,
    text: &mut Vec<u8>,
    owes_break: bool,
    endings: Endings,
) -> io::Result<Framing> {
    let mut budget = MAX_CHUNK_LINE_BYTES;
    text.clear();
    if owes_break && line(input, &mut budget, endings, text)? > 0 {
        return Err(broken(Broken::ChunkOverrun));
    }
    text.clear();
    line(input, &mut budget, endings, text)?;
    let digits = text.split(|byte| *byte == b';').next().unwrap_or_default().trim_ascii();
    let size = number(digits, 16).ok_or_else(|| broken(Broken::ChunkSize))?;
    if size > 0 {
        return Ok(Framing::Chunk { left: size, owes_break: false });
    }
    let mut budget = MAX_HEAD_BYTES;
    loop {
        text.clear();
        if line(input, &mut budget, endings, text)? == 0 {
            return Ok(Framing::Done);
        }
        if !text.contains(&b':') {
            return Err(broken(Broken::Trailer));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::failure::Fault;

    /// Bytes handed out `piece` at a time.
    struct Pieces<'a> {
        bytes: &'a [u8],
        piece: usize,
    }

    impl Ahead for Pieces<'_> {
        fn ahead(&mut self) -> io::Result<&[u8]> {
            Ok(&self.bytes[..self.piece.min(self.bytes.len())])
        }

        fn consume(&mut self, n: usize) {
            self.bytes = &self.bytes[n..];
        }
    }

    fn lines(bytes: &[u8], endings: Endings) -> io::Result<Vec<Vec<u8>>> {
        let mut input = Pieces { bytes, piece: 3 };
        let mut budget = MAX_HEAD_BYTES;
        let mut found = Vec::new();
        while !input.bytes.is_empty() {
            let mut text = Vec::new();
            line(&mut input, &mut budget, endings, &mut text)?;
            found.push(text);
        }
        Ok(found)
    }

    #[test]
    fn strict_lines_need_a_return() {
        assert_eq!(lines(b"a\r\nbc\r\n\r\n", Endings::Strict).unwrap(), [&b"a"[..], b"bc", b""]);
        assert_eq!(lines(b"a\nb\r\n", Endings::Strict).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(lines(b"a\nb\r\n", Endings::Lenient).unwrap(), [b"a", b"b"]);
        assert_eq!(lines(b"open", Endings::Lenient).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_line_past_the_budget_empties_it() {
        let mut input = Pieces { bytes: b"abcdef\r\n", piece: 2 };
        let mut budget = 4;
        let error = line(&mut input, &mut budget, Endings::Strict, &mut Vec::new()).unwrap_err();
        assert_eq!((Failure::of_io(&error), budget), (Failure::LineTooLong, 0));
    }

    #[test]
    fn each_broken_frame_names_its_row() {
        let fault = |error: io::Error| Fault::of_io(&error);
        let broken = |part: Broken| Fault { failure: Failure::InvalidFraming, detail: Some(format!("{part:?}")) };
        assert_eq!(fault(lines(b"a\nb\r\n", Endings::Strict).unwrap_err()), broken(Broken::LineEnding));
        assert_eq!(fault(lines(b"open", Endings::Lenient).unwrap_err()), Failure::ConnectionClosed.into());
        let cases = [
            (&b"x\r\n0\r\n\r\n"[..], Broken::ChunkOverrun),
            (b"\r\n+1\r\n", Broken::ChunkSize),
            (b"\r\n0\r\nno colon\r\n\r\n", Broken::Trailer),
        ];
        for (bytes, part) in cases {
            let mut input = Pieces { bytes, piece: 4 };
            let error = next_chunk(&mut input, &mut Vec::new(), true, Endings::Strict).unwrap_err();
            assert_eq!(fault(error), broken(part));
        }
    }

    #[test]
    fn chunk_lines_give_sizes_then_trailers_end() {
        let mut input = Pieces { bytes: b"1A ;x=y\r\n", piece: 4 };
        assert_eq!(
            next_chunk(&mut input, &mut Vec::new(), false, Endings::Strict).unwrap(),
            Framing::Chunk { left: 26, owes_break: false }
        );
        let mut input = Pieces { bytes: b"\r\n0\r\nName: v\r\n\r\n", piece: 4 };
        assert_eq!(next_chunk(&mut input, &mut Vec::new(), true, Endings::Strict).unwrap(), Framing::Done);
        for bad in [&b"x\r\n0\r\n\r\n"[..], b"\r\n+1\r\n", b"\r\n0\r\nno colon\r\n\r\n"] {
            let mut input = Pieces { bytes: bad, piece: 4 };
            assert_eq!(
                next_chunk(&mut input, &mut Vec::new(), true, Endings::Strict).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }

    #[test]
    fn framing_counts_down_to_done() {
        assert_eq!(Framing::Length(5).after(5), Framing::Done);
        assert_eq!(Framing::Length(5).after(2), Framing::Length(3));
        assert_eq!(
            Framing::Chunk { left: 4, owes_break: false }.after(4),
            Framing::Chunk { left: 0, owes_break: true }
        );
        assert_eq!(number(b"", 10), None);
        assert_eq!(number(b"ff", 16), Some(255));
    }
}
