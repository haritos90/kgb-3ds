//! Multi-page streaming reader for Ogg header packets.

use std::io;
use std::ops::Range;

use super::page::{COMMENT_TOTAL_MAX, OGG_MAGIC, PAGE_HEAD_BYTES, verify_page_crc};
use crate::bytes::u32_le;
use crate::music::vorbis::CommentStream;
use crate::music::{damaged, read_some_at};
use crate::platform::FileRead;

const COMMENT_PAGES_MAX: usize = 4096;
/// A page's head with its longest table of parts.
const HEAD_BYTES_MAX: usize = PAGE_HEAD_BYTES + 255;
/// Read at once from the start on, and at most.
const READ_BYTES: Range<usize> = 4 * 1024..64 * 1024;
/// Pages up to this size are read rather than jumped.
const SMALL_PAGE_BYTES: usize = 8 * 1024;
/// Bytes read of small pages that nobody asked for.
const PASSED_BYTES_MAX: usize = 4 * 1024 * 1024;

/// Streams one multi-page Ogg packet without full buffering.
pub(in crate::music) struct OggPacketStream<'a> {
    file: &'a mut dyn FileRead,
    serial: u32,
    next_page_at: u64,
    /// Where the last page starts; whether the packet began before.
    page: (u64, bool),
    verify_crc: bool,
    pages_left: usize,
    total_bytes: usize,
    /// The bytes read last, and where they start.
    window: Vec<u8>,
    window_at: u64,
    /// Bytes the next read takes; grows with each.
    stride: usize,
    has_small_pages: bool,
    passed_left: usize,
    /// What is left of the page's packet, in the window.
    body: Range<usize>,
    packet_done: bool,
}

impl<'a> OggPacketStream<'a> {
    pub(in crate::music) fn new(
        file: &'a mut dyn FileRead,
        serial: u32,
        start_at: u64,
        verify_crc: bool,
    ) -> OggPacketStream<'a> {
        OggPacketStream {
            file,
            serial,
            next_page_at: start_at,
            page: (start_at, false),
            verify_crc,
            pages_left: COMMENT_PAGES_MAX,
            total_bytes: 0,
            window: Vec::new(),
            window_at: 0,
            stride: READ_BYTES.start,
            has_small_pages: false,
            passed_left: PASSED_BYTES_MAX,
            body: 0..0,
            packet_done: false,
        }
    }

    /// Where in the window the `len` bytes at `at` lie.
    fn hold(&mut self, at: u64, len: usize, is_wanted: bool) -> io::Result<usize> {
        let from = at.checked_sub(self.window_at).and_then(|from| usize::try_from(from).ok());
        if let Some(from) = from.filter(|from| self.window.len().saturating_sub(*from) >= len) {
            return Ok(from);
        }
        let mut size = HEAD_BYTES_MAX;
        if is_wanted || (self.has_small_pages && self.passed_left > 0) {
            size = self.stride;
            self.stride = (2 * size).min(READ_BYTES.end);
        }
        if !is_wanted {
            self.passed_left = self.passed_left.saturating_sub(size);
        }
        self.read_window(at, size.max(len))?;
        if self.window.len() < len { Err(damaged()) } else { Ok(0) }
    }

    fn read_window(&mut self, at: u64, size: usize) -> io::Result<()> {
        self.window.clear();
        self.window.try_reserve_exact(size).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        self.window.resize(size, 0);
        let read = read_some_at(self.file, at, &mut self.window);
        self.window.truncate(*read.as_ref().unwrap_or(&0));
        self.window_at = at;
        read.map(drop)
    }

    /// Where the next page's packet bytes lie, and how many.
    fn step_page(&mut self, is_read: bool) -> io::Result<Option<(u64, usize)>> {
        self.body = 0..0;
        if self.packet_done {
            return Ok(None);
        }
        let is_wanted = is_read || self.verify_crc;
        while self.pages_left > 0 {
            self.pages_left -= 1;
            let page_at = self.next_page_at;
            let mut head = [0u8; PAGE_HEAD_BYTES];
            let from = self.hold(page_at, PAGE_HEAD_BYTES, is_wanted)?;
            head.copy_from_slice(&self.window[from..from + PAGE_HEAD_BYTES]);
            if &head[..4] != OGG_MAGIC || head[4] != 0 {
                return Err(damaged());
            }
            let page_serial = u32_le(&head, 14).ok_or_else(damaged)?;
            let seg_count = usize::from(head[26]);
            let mut lacing = [0u8; 255];
            let from = self.hold(page_at + PAGE_HEAD_BYTES as u64, seg_count, is_wanted)?;
            lacing[..seg_count].copy_from_slice(&self.window[from..from + seg_count]);
            let body_len: usize = lacing[..seg_count].iter().map(|&seg| usize::from(seg)).sum();
            let body_at = page_at + (PAGE_HEAD_BYTES + seg_count) as u64;
            self.next_page_at = body_at + body_len as u64;
            self.has_small_pages = body_len <= SMALL_PAGE_BYTES;
            if self.verify_crc {
                let from = self.hold(body_at, body_len, true)?;
                if !verify_page_crc(&head, &lacing[..seg_count], &self.window[from..from + body_len]) {
                    return Err(damaged());
                }
            }
            if page_serial != self.serial {
                continue;
            }
            let is_tail = self.total_bytes > 0;
            if is_tail != (head[5] & 0x01 != 0) {
                return Err(damaged());
            }
            self.page = (page_at, is_tail);
            let mut pkt_bytes = 0usize;
            for &seg in &lacing[..seg_count] {
                let seg_len = usize::from(seg);
                self.total_bytes = self
                    .total_bytes
                    .checked_add(seg_len)
                    .filter(|&len| len <= COMMENT_TOTAL_MAX)
                    .ok_or_else(damaged)?;
                pkt_bytes += seg_len;
                if seg < 255 {
                    self.packet_done = true;
                    break;
                }
            }
            return Ok(Some((body_at, pkt_bytes)));
        }
        Err(damaged())
    }

    fn open_body(&mut self, at: u64, len: usize) -> io::Result<()> {
        let from = self.hold(at, len, true)?;
        self.body = from..from + len;
        Ok(())
    }

    fn ensure_body(&mut self) -> io::Result<bool> {
        while self.body.is_empty() {
            let Some((body_at, pkt_bytes)) = self.step_page(true)? else { return Ok(false) };
            self.open_body(body_at, pkt_bytes)?;
        }
        Ok(true)
    }

    /// Reads up to `max` bytes; empty at packet end.
    pub(in crate::music) fn take_chunk(&mut self, max: usize) -> io::Result<&[u8]> {
        if max == 0 || !self.ensure_body()? {
            return Ok(&[]);
        }
        let from = self.body.start;
        self.body.start += self.body.len().min(max);
        Ok(&self.window[from..self.body.start])
    }

    /// Drains remaining packet pages to verify framing and CRCs.
    pub(in crate::music) fn finish(&mut self) -> io::Result<()> {
        while self.step_page(false)?.is_some() {}
        Ok(())
    }

    /// The page this packet ends on; whether it began before.
    pub(in crate::music) fn last_page(&mut self) -> io::Result<(u64, bool)> {
        self.finish()?;
        Ok(self.page)
    }
}

impl CommentStream for OggPacketStream<'_> {
    fn read_exact(&mut self, mut out: &mut [u8]) -> io::Result<bool> {
        while !out.is_empty() {
            let chunk = self.take_chunk(out.len())?;
            if chunk.is_empty() {
                return Ok(false);
            }
            out[..chunk.len()].copy_from_slice(chunk);
            out = &mut out[chunk.len()..];
        }
        Ok(true)
    }

    fn skip(&mut self, mut amount: u64) -> io::Result<bool> {
        let held = amount.min(self.body.len() as u64);
        self.body.start += held as usize;
        amount -= held;
        while amount > 0 {
            let Some((body_at, pkt_bytes)) = self.step_page(false)? else { return Ok(false) };
            let passed = amount.min(pkt_bytes as u64);
            amount -= passed;
            self.open_body(body_at + passed, pkt_bytes - passed as usize)?;
        }
        Ok(true)
    }
}
