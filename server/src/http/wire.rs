//! A reply's bytes: head, then a sized or chunked body.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Write};

use super::connection::Streaming;
use super::socket::send_all;
use super::{Connection, Method, Status};
use crate::failure::Failure;
use crate::time::{self, http_date};

/// Body bytes gathered before a streamed reply sends a chunk.
const CHUNK_BYTES: usize = 16 * 1024;
/// Room for a chunk's size line, `ffffff\r\n` at most.
const CHUNK_SIZE_ROOM: usize = 8;
/// Sent with every reply: the stated type is the type.
const NO_SNIFFING: &[u8] = b"X-Content-Type-Options: nosniff\r\n";

impl Connection {
    pub(super) fn is_head_only(&self) -> bool {
        self.method == Method::Head
    }

    fn streams_unframed(&self) -> bool {
        self.streaming == Streaming::Unframed
    }

    /// Room kept before each chunk for its size line.
    fn size_room(&self) -> usize {
        if self.streams_unframed() { 0 } else { CHUNK_SIZE_ROOM }
    }

    pub(super) fn head(
        &mut self,
        status: Status,
        headers: &[(&str, Cow<'_, str>)],
        length: Option<u64>,
    ) -> io::Result<()> {
        self.has_responded = true;
        self.progress.restart();
        let is_unframed = length.is_none() && self.streams_unframed() && !status.is_bodiless();
        self.closes |= is_unframed;
        let out = &mut self.out;
        write!(out, "HTTP/1.1 {} {}\r\nDate: {}\r\n", status.code(), status.reason(), http_date(time::now()))?;
        out.extend_from_slice(NO_SNIFFING);
        for (name, value) in headers {
            write!(out, "{name}: {value}\r\n")?;
        }
        match length {
            _ if status.is_bodiless() || is_unframed => {}
            Some(n) => write!(out, "Content-Length: {n}\r\n")?,
            None => out.extend_from_slice(b"Transfer-Encoding: chunked\r\n"),
        }
        if self.closes {
            out.extend_from_slice(b"Connection: close\r\n");
        }
        out.extend_from_slice(b"\r\n");
        if length.is_none() && !self.is_head_only() {
            let room = self.size_room();
            self.out.reserve(room + CHUNK_BYTES);
            self.chunk_at = Some(self.out.len());
            self.out.extend_from_slice(&[0; CHUNK_SIZE_ROOM][..room]);
        }
        Ok(())
    }

    /// Sends a whole reply; a large body skips the buffer.
    pub(super) fn sized(&mut self, status: Status, headers: &[(&str, Cow<'_, str>)], body: &[u8]) -> io::Result<()> {
        self.head(status, headers, Some(body.len() as u64))?;
        if self.is_head_only() || status.is_bodiless() {
            return self.flush_out();
        }
        let (first, rest) = body.split_at(CHUNK_BYTES.saturating_sub(self.out.len()).min(body.len()));
        self.out.extend_from_slice(first);
        self.flush_out()?;
        send_all(self.system.as_ref(), &self.pace, &self.stream, rest, &mut self.tally, &mut self.progress)
    }

    pub(super) fn chunk(&mut self, data: &str) -> io::Result<()> {
        if self.is_head_only() {
            return Ok(());
        }
        for piece in data.as_bytes().chunks(CHUNK_BYTES) {
            self.out.extend_from_slice(piece);
            self.send_if_full()?;
        }
        Ok(())
    }

    /// Formats straight into the streamed body.
    pub(super) fn chunk_fmt(&mut self, arguments: fmt::Arguments<'_>) -> io::Result<()> {
        if self.is_head_only() {
            return Ok(());
        }
        self.out.write_fmt(arguments)?;
        self.send_if_full()
    }

    pub(super) fn end_chunks(&mut self) -> io::Result<()> {
        if self.is_head_only() {
            return self.flush_out();
        }
        self.send_chunk(true)
    }

    fn send_if_full(&mut self) -> io::Result<()> {
        let gathered = self.chunk_at.map_or(0, |at| self.out.len() - at - self.size_room());
        if gathered >= CHUNK_BYTES { self.send_chunk(false) } else { Ok(()) }
    }

    /// Frames what was gathered as one chunk and sends it.
    fn send_chunk(&mut self, is_last: bool) -> io::Result<()> {
        let Some(at) = self.chunk_at.take() else { return self.flush_out() };
        let room = self.size_room();
        let start = if self.streams_unframed() { 0 } else { self.frame(at)? };
        if is_last && !self.streams_unframed() {
            self.out.extend_from_slice(b"0\r\n\r\n");
        }
        send_all(
            self.system.as_ref(),
            &self.pace,
            &self.stream,
            &self.out[start..],
            &mut self.tally,
            &mut self.progress,
        )?;
        self.out.clear();
        if !is_last {
            self.chunk_at = Some(0);
            self.out.extend_from_slice(&[0; CHUNK_SIZE_ROOM][..room]);
        }
        Ok(())
    }

    /// Writes the size line before the data; gives the start.
    fn frame(&mut self, at: usize) -> io::Result<usize> {
        let size = self.out.len() - at - CHUNK_SIZE_ROOM;
        if size == 0 {
            self.out.truncate(at);
            return Ok(0);
        }
        let mut line = [0u8; CHUNK_SIZE_ROOM];
        let mut room = &mut line[..];
        write!(room, "{size:x}\r\n")?;
        let gap = room.len();
        // Size line right-aligned before the data; the head shifts up.
        self.out[at + gap..at + CHUNK_SIZE_ROOM].copy_from_slice(&line[..CHUNK_SIZE_ROOM - gap]);
        self.out.copy_within(..at, gap);
        self.out.extend_from_slice(b"\r\n");
        Ok(gap)
    }

    pub(super) fn flush_out(&mut self) -> io::Result<()> {
        if !self.out.is_empty() {
            send_all(self.system.as_ref(), &self.pace, &self.stream, &self.out, &mut self.tally, &mut self.progress)?;
            self.out.clear();
        }
        Ok(())
    }

    /// Raw bytes go only into a sized body.
    pub(super) fn write_raw(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.chunk_at.is_some() || self.is_head_only() {
            return Err(Failure::Failed.io(io::ErrorKind::InvalidInput));
        }
        self.flush_out()?;
        send_all(self.system.as_ref(), &self.pace, &self.stream, buffer, &mut self.tally, &mut self.progress)?;
        Ok(buffer.len())
    }
}
