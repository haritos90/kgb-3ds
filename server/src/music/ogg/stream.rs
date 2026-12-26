//! Multi-page streaming reader for Ogg header packets.

use std::io;

use super::page::{COMMENT_TOTAL_MAX, OGG_MAGIC, PAGE_HEAD_BYTES, verify_page_crc};
use crate::bytes::u32_le;
use crate::music::vorbis::CommentStream;
use crate::music::{damaged, read_some_at};
use crate::platform::FileRead;

const COMMENT_PAGES_MAX: usize = 4096;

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
    body: Vec<u8>,
    pos: usize,
    packet_len: usize,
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
            body: Vec::new(),
            pos: 0,
            packet_len: 0,
            packet_done: false,
        }
    }

    fn fill_body(&mut self, at: u64, len: usize) -> io::Result<()> {
        if len > self.body.capacity() {
            self.body.try_reserve(len - self.body.len()).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        }
        self.body.resize(len, 0);
        if read_some_at(self.file, at, &mut self.body[..len])? != len {
            return Err(damaged());
        }
        Ok(())
    }

    fn step_page(&mut self) -> io::Result<Option<(u64, usize)>> {
        if self.packet_done {
            return Ok(None);
        }
        while self.pages_left > 0 {
            self.pages_left -= 1;
            let mut head = [0u8; PAGE_HEAD_BYTES];
            if read_some_at(self.file, self.next_page_at, &mut head)? != PAGE_HEAD_BYTES
                || &head[..4] != OGG_MAGIC
                || head[4] != 0
            {
                return Err(damaged());
            }
            let page_at = self.next_page_at;
            let page_serial = u32_le(&head, 14).ok_or_else(damaged)?;
            let seg_count = usize::from(head[26]);
            let mut lacing = [0u8; 255];
            if read_some_at(self.file, self.next_page_at + PAGE_HEAD_BYTES as u64, &mut lacing[..seg_count])?
                != seg_count
            {
                return Err(damaged());
            }
            let body_len: usize = lacing[..seg_count].iter().map(|&seg| usize::from(seg)).sum();
            let body_at = self.next_page_at + (PAGE_HEAD_BYTES + seg_count) as u64;
            self.next_page_at = body_at + body_len as u64;
            if self.verify_crc {
                self.fill_body(body_at, body_len)?;
                if !verify_page_crc(&head, &lacing[..seg_count], &self.body[..body_len]) {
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
            self.pos = 0;
            self.packet_len = if self.verify_crc { pkt_bytes } else { 0 };
            return Ok(Some((body_at, pkt_bytes)));
        }
        Err(damaged())
    }

    fn ensure_buf(&mut self) -> io::Result<bool> {
        while self.pos >= self.packet_len {
            let Some((body_at, pkt_bytes)) = self.step_page()? else { return Ok(false) };
            if pkt_bytes == 0 {
                continue;
            }
            if !self.verify_crc {
                self.fill_body(body_at, pkt_bytes)?;
                self.pos = 0;
                self.packet_len = pkt_bytes;
            }
        }
        Ok(true)
    }

    /// Reads up to `max` bytes; empty at packet end.
    pub(in crate::music) fn take_chunk(&mut self, max: usize) -> io::Result<&[u8]> {
        if max == 0 || !self.ensure_buf()? {
            return Ok(&[]);
        }
        let take = (self.packet_len - self.pos).min(max);
        let start = self.pos;
        self.pos += take;
        Ok(&self.body[start..start + take])
    }

    /// Drains remaining packet pages to verify framing and CRCs.
    pub(in crate::music) fn finish(&mut self) -> io::Result<()> {
        while !self.packet_done {
            if self.step_page()?.is_none() {
                break;
            }
        }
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
        let avail = (self.packet_len - self.pos) as u64;
        if amount <= avail {
            self.pos += amount as usize;
            return Ok(true);
        }
        amount -= avail;
        self.pos = self.packet_len;
        while amount > 0 {
            let Some((body_at, pkt_bytes)) = self.step_page()? else { return Ok(false) };
            if amount >= pkt_bytes as u64 {
                amount -= pkt_bytes as u64;
                self.pos = self.packet_len;
            } else {
                let off = amount as usize;
                if self.verify_crc {
                    self.pos = off;
                } else {
                    let keep = pkt_bytes - off;
                    self.fill_body(body_at + amount, keep)?;
                    self.pos = 0;
                    self.packet_len = keep;
                }
                amount = 0;
            }
        }
        Ok(true)
    }
}
