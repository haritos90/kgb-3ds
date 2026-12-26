//! Ogg container CRC-32, page parsing, demuxing and seeking.

mod held;

use std::collections::VecDeque;
use std::io;

pub(super) use held::Held;

use crate::bytes::{u32_le, u64_le};
use crate::music::decode::FileCursor;
use crate::music::{damaged, read_some_at};
use crate::platform::FileRead;

pub(super) const OGG_MAGIC: &[u8; 4] = b"OggS";
pub(super) const PAGE_HEAD_BYTES: usize = 27;
const TAIL_SCAN_BYTES: usize = 64 * 1024;
const PACKET_BYTES_MAX: usize = 1024 * 1024;
pub(in crate::music) const COMMENT_TOTAL_MAX: usize = 16 * 1024 * 1024;
const SYNC_CHUNK_BYTES: usize = 4 * 1024;
/// Maximum damaged Ogg pages tolerated during streaming resync.
const BAD_PAGES_MAX: usize = 50;
/// Maximum damaged bytes skipped while resyncing an Ogg stream.
const BAD_SKIP_BYTES_MAX: u64 = 256 * 1024;

const OGG_CRC_TABLE: [u32; 256] = make_crc_table();

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut entry = 0usize;
    while entry < 256 {
        let mut crc = (entry as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
            bit += 1;
        }
        table[entry] = crc;
        entry += 1;
    }
    table
}

pub(super) fn ogg_crc(init: u32, bytes: &[u8]) -> u32 {
    let mut crc = init;
    for &byte in bytes {
        crc = (crc << 8) ^ OGG_CRC_TABLE[((crc >> 24) as u8 ^ byte) as usize];
    }
    crc
}

pub(super) fn verify_page_crc(head: &[u8; PAGE_HEAD_BYTES], lacing: &[u8], body: &[u8]) -> bool {
    let Some(expected) = u32_le(head, 22) else { return false };
    let mut zeroed = *head;
    zeroed[22..26].fill(0);
    let crc = ogg_crc(ogg_crc(ogg_crc(0, &zeroed), lacing), body);
    crc == expected
}

struct PageMeta {
    byte_offset: u64,
    next_offset: u64,
    continued: bool,
    eos: bool,
    absgp: u64,
    serial: u32,
    seg_count: usize,
    lacing: [u8; 255],
}

impl PageMeta {
    fn lacing(&self) -> &[u8] {
        &self.lacing[..self.seg_count]
    }

    fn has_complete_packet(&self) -> bool {
        let ends = self.lacing().iter().filter(|&&seg| seg < 255).count();
        ends >= if self.continued { 2 } else { 1 }
    }
}

/// Reads and verifies one Ogg page at the cursor.
fn read_page(cursor: &mut FileCursor, body: &mut Vec<u8>) -> io::Result<Option<PageMeta>> {
    let byte_offset = cursor.position();
    if byte_offset >= cursor.size() {
        return Ok(None);
    }
    let mut head = [0u8; PAGE_HEAD_BYTES];
    let got = cursor.read_some(&mut head)?;
    if got == 0 {
        return Ok(None);
    }
    if got < PAGE_HEAD_BYTES || &head[..4] != OGG_MAGIC || head[4] != 0 {
        return Err(damaged());
    }
    let flags = head[5];
    let absgp = u64_le(&head, 6).ok_or_else(damaged)?;
    let serial = u32_le(&head, 14).ok_or_else(damaged)?;
    let seg_count = usize::from(head[26]);
    let mut lacing = [0u8; 255];
    if cursor.read_some(&mut lacing[..seg_count])? != seg_count {
        return Err(damaged());
    }
    let body_len: usize = lacing[..seg_count].iter().map(|&seg| usize::from(seg)).sum();
    body.resize(body_len, 0);
    if cursor.read_some(&mut body[..body_len])? != body_len {
        return Err(damaged());
    }
    if !verify_page_crc(&head, &lacing[..seg_count], &body[..body_len]) {
        return Err(damaged());
    }
    let next_offset = cursor.position();
    Ok(Some(PageMeta {
        byte_offset,
        next_offset,
        continued: flags & 0x01 != 0,
        eos: flags & 0x04 != 0,
        absgp,
        serial,
        seg_count,
        lacing,
    }))
}

#[derive(Clone, Copy)]
pub(super) struct ScanSpan {
    pub(super) from: u64,
    pub(super) limit: u64,
    pub(super) serial: u32,
}

/// Counts one more damaged page; too many end the scan.
fn count_bad(pages: &mut usize) -> io::Result<()> {
    *pages += 1;
    if *pages > BAD_PAGES_MAX { Err(damaged()) } else { Ok(()) }
}

/// Scans `span` for a valid page matching `accept`.
fn scan_page(
    cursor: &mut FileCursor,
    span: ScanSpan,
    scratch: &mut Vec<u8>,
    body: &mut Vec<u8>,
    mut on_bad: impl FnMut() -> io::Result<()>,
    accept: impl Fn(&PageMeta) -> bool,
) -> io::Result<Option<PageMeta>> {
    let end = span.limit.min(cursor.size());
    if span.from >= end {
        return Ok(None);
    }
    if scratch.len() < SYNC_CHUNK_BYTES + 4 {
        scratch.resize(SYNC_CHUNK_BYTES + 4, 0);
    }
    let mut pos = span.from;
    'outer: while pos < end {
        let want = usize::try_from(end - pos).unwrap_or(usize::MAX).min(scratch.len());
        cursor.seek_to(pos);
        let read = cursor.read_some(&mut scratch[..want])?;
        if read < 4 {
            return Ok(None);
        }
        let scan_end = read - 3;
        for i in 0..scan_end {
            if &scratch[i..i + 4] == OGG_MAGIC {
                let candidate = pos + i as u64;
                cursor.seek_to(candidate);
                match read_page(cursor, body) {
                    Ok(Some(page)) => {
                        if page.serial == span.serial && accept(&page) {
                            return Ok(Some(page));
                        }
                        pos = page.next_offset;
                        continue 'outer;
                    }
                    Ok(None) => return Ok(None),
                    Err(err) if err.kind() == io::ErrorKind::InvalidData => on_bad()?,
                    Err(err) => return Err(err),
                }
            }
        }
        if pos + read as u64 >= end {
            break;
        }
        pos = pos.saturating_add(scan_end as u64);
    }
    Ok(None)
}

/// Scans `span` for a page with a known place.
pub(super) fn find_page(
    cursor: &mut FileCursor,
    span: ScanSpan,
    scratch: &mut Vec<u8>,
    body: &mut Vec<u8>,
    bad_pages: &mut usize,
) -> io::Result<Option<(u64, u64, u64)>> {
    let is_placed = |page: &PageMeta| page.absgp != u64::MAX && page.has_complete_packet();
    let page = scan_page(cursor, span, scratch, body, || count_bad(bad_pages), is_placed)?;
    Ok(page.map(|page| (page.byte_offset, page.next_offset, page.absgp)))
}

/// Scans the tail of `file` for the final granule position.
pub(super) fn find_last_absgp(file: &mut dyn FileRead, serial: u32) -> io::Result<Option<u64>> {
    let size = file.size();
    let take = usize::try_from(size).unwrap_or(usize::MAX).min(TAIL_SCAN_BYTES);
    if take < PAGE_HEAD_BYTES {
        return Ok(None);
    }
    let start = size - take as u64;
    let mut tail = vec![0u8; take];
    let read = read_some_at(file, start, &mut tail)?;
    let tail = &tail[..read];
    let mut last = None;
    let mut i = 0;
    while i + PAGE_HEAD_BYTES <= tail.len() {
        if &tail[i..i + 4] == OGG_MAGIC && tail[i + 4] == 0 {
            let Ok(head) = <[u8; PAGE_HEAD_BYTES]>::try_from(&tail[i..i + PAGE_HEAD_BYTES]) else { break };
            let seg_count = usize::from(head[26]);
            let seg_end = i + PAGE_HEAD_BYTES + seg_count;
            if seg_end <= tail.len() {
                let lacing = &tail[i + PAGE_HEAD_BYTES..seg_end];
                let body_len: usize = lacing.iter().map(|&seg| usize::from(seg)).sum();
                let page_end = seg_end + body_len;
                if page_end <= tail.len() && verify_page_crc(&head, lacing, &tail[seg_end..page_end]) {
                    let page_serial = u32_le(&head, 14).unwrap_or(0);
                    let absgp = u64_le(&head, 6).unwrap_or(u64::MAX);
                    if page_serial == serial && absgp != u64::MAX {
                        last = Some(absgp);
                    }
                    i = page_end;
                    continue;
                }
            }
        }
        i += 1;
    }
    Ok(last)
}

/// Reads the BOS page; returns `(serial, packet, next_offset)`.
pub(super) fn read_bos_ident(file: &mut dyn FileRead) -> io::Result<(u32, Vec<u8>, u64)> {
    let mut head = [0u8; PAGE_HEAD_BYTES];
    if read_some_at(file, 0, &mut head)? != PAGE_HEAD_BYTES || &head[..4] != OGG_MAGIC || head[4] != 0 {
        return Err(damaged());
    }
    if head[5] & 0x02 == 0 {
        return Err(damaged());
    }
    let serial = u32_le(&head, 14).ok_or_else(damaged)?;
    let seg_count = usize::from(head[26]);
    let mut lacing = [0u8; 255];
    if read_some_at(file, PAGE_HEAD_BYTES as u64, &mut lacing[..seg_count])? != seg_count {
        return Err(damaged());
    }
    let body_len: usize = lacing[..seg_count].iter().map(|&seg| usize::from(seg)).sum();
    let mut body = vec![0u8; body_len];
    let body_at = (PAGE_HEAD_BYTES + seg_count) as u64;
    if read_some_at(file, body_at, &mut body)? != body_len {
        return Err(damaged());
    }
    if !verify_page_crc(&head, &lacing[..seg_count], &body) {
        return Err(damaged());
    }
    let next_at = body_at + body_len as u64;
    let first_end = lacing[..seg_count].iter().position(|&seg| seg < 255).ok_or_else(damaged)?;
    let pkt_len: usize = lacing[..=first_end].iter().map(|&seg| usize::from(seg)).sum();
    body.truncate(pkt_len);
    Ok((serial, body, next_at))
}

pub(super) struct OggPacket {
    pub(super) data: Vec<u8>,
    pub(super) absgp: u64,
    pub(super) last_in_page: bool,
    pub(super) last_in_stream: bool,
    pub(super) page_offset: u64,
}

enum SyncMode {
    Strict,
    Resync { bad_pages: usize, skip_bytes: u64, resynced: bool },
}

pub(super) struct OggDemux {
    pub(super) cursor: FileCursor,
    pub(super) serial: u32,
    page_body: Vec<u8>,
    sync_scratch: Vec<u8>,
    packets: VecDeque<OggPacket>,
    partial: Vec<u8>,
    partial_total: usize,
    after_seek: bool,
    ended: bool,
    mode: SyncMode,
}

impl OggDemux {
    pub(super) fn new(cursor: FileCursor, serial: u32) -> OggDemux {
        OggDemux {
            cursor,
            serial,
            page_body: Vec::new(),
            sync_scratch: Vec::new(),
            packets: VecDeque::new(),
            partial: Vec::new(),
            partial_total: 0,
            after_seek: false,
            ended: false,
            mode: SyncMode::Strict,
        }
    }

    /// Enables bounded forward resync once headers are validated.
    pub(super) fn allow_resync(&mut self) {
        self.mode = SyncMode::Resync { bad_pages: 0, skip_bytes: 0, resynced: false };
    }

    /// True once after resyncing past damaged streaming data.
    pub(super) fn take_resynced(&mut self) -> bool {
        match &mut self.mode {
            SyncMode::Strict => false,
            SyncMode::Resync { resynced, .. } => std::mem::take(resynced),
        }
    }

    pub(super) fn clear_pending(&mut self) {
        self.packets.clear();
        self.partial.clear();
        self.partial_total = 0;
    }

    pub(super) fn reset_at(&mut self, offset: u64, after_seek: bool) {
        self.cursor.seek_to(offset);
        self.clear_pending();
        self.after_seek = after_seek;
        self.ended = false;
        if let SyncMode::Resync { bad_pages, skip_bytes, resynced } = &mut self.mode {
            (*bad_pages, *skip_bytes, *resynced) = (0, 0, false);
        }
    }

    fn count_bad_page(&mut self) -> io::Result<()> {
        let SyncMode::Resync { bad_pages, .. } = &mut self.mode else {
            return Err(damaged());
        };
        count_bad(bad_pages)
    }

    fn begin_resync(&mut self) -> io::Result<()> {
        self.count_bad_page()?;
        self.partial.clear();
        self.partial_total = 0;
        self.after_seek = true;
        if let SyncMode::Resync { resynced, .. } = &mut self.mode {
            *resynced = true;
        }
        Ok(())
    }

    fn resync_page(&mut self, bad_start: u64) -> io::Result<Option<PageMeta>> {
        self.begin_resync()?;
        let SyncMode::Resync { bad_pages, skip_bytes, .. } = &mut self.mode else {
            return Err(damaged());
        };
        let budget = BAD_SKIP_BYTES_MAX.saturating_sub(*skip_bytes);
        let limit = bad_start.saturating_add(budget).saturating_add(4);
        let mut pages = *bad_pages;
        let found = scan_page(
            &mut self.cursor,
            ScanSpan { from: bad_start.saturating_add(1), limit, serial: self.serial },
            &mut self.sync_scratch,
            &mut self.page_body,
            || count_bad(&mut pages),
            |_| true,
        );
        *bad_pages = pages;
        if let Some(page) = found? {
            let skipped = page.byte_offset.saturating_sub(bad_start);
            if skip_bytes.saturating_add(skipped) > BAD_SKIP_BYTES_MAX {
                return Err(damaged());
            }
            *skip_bytes = skip_bytes.saturating_add(skipped);
            return Ok(Some(page));
        }
        let size = self.cursor.size();
        let scanned = size.saturating_sub(bad_start);
        if skip_bytes.saturating_add(scanned) > BAD_SKIP_BYTES_MAX {
            return Err(damaged());
        }
        *skip_bytes = skip_bytes.saturating_add(scanned);
        self.cursor.seek_to(size);
        Ok(None)
    }

    pub(super) fn next_packet(&mut self) -> io::Result<Option<OggPacket>> {
        self.next_packet_capped(PACKET_BYTES_MAX, PACKET_BYTES_MAX)
    }

    pub(super) fn next_packet_capped(&mut self, keep_max: usize, total_max: usize) -> io::Result<Option<OggPacket>> {
        let mut keep = keep_max;
        let mut limit = total_max;
        loop {
            if let Some(packet) = self.packets.pop_front() {
                return Ok(Some(packet));
            }
            if self.ended {
                return Ok(None);
            }
            let page_start = self.cursor.position();
            let page = match read_page(&mut self.cursor, &mut self.page_body) {
                Ok(Some(page)) => page,
                Ok(None) => return Ok(None),
                Err(err)
                    if matches!(self.mode, SyncMode::Resync { .. }) && err.kind() == io::ErrorKind::InvalidData =>
                {
                    let Some(resynced) = self.resync_page(page_start)? else {
                        return Ok(None);
                    };
                    resynced
                }
                Err(err) => return Err(err),
            };
            if page.serial != self.serial {
                continue;
            }
            if !page.continued && self.partial_total > 0 {
                if self.after_seek {
                    self.partial.clear();
                    self.partial_total = 0;
                } else {
                    self.begin_resync()?;
                }
            } else if page.continued && self.partial_total == 0 && !self.after_seek {
                self.begin_resync()?;
            }
            self.extract_page_packets(&page, &mut keep, &mut limit)?;
            if page.eos {
                self.ended = true;
            }
        }
    }

    fn extract_page_packets(&mut self, page: &PageMeta, keep_max: &mut usize, total_max: &mut usize) -> io::Result<()> {
        let lacing = page.lacing();
        let complete_total = lacing.iter().filter(|&&seg| seg < 255).count();
        let mut body_at = 0usize;
        let mut completed = 0usize;
        let mut skipping = self.after_seek && page.continued;
        if !page.continued {
            self.after_seek = false;
        }
        for &seg in lacing {
            let seg_len = usize::from(seg);
            let slice = self.page_body.get(body_at..body_at + seg_len).ok_or_else(damaged)?;
            body_at += seg_len;
            if skipping {
                if seg < 255 {
                    completed += 1;
                    skipping = false;
                    self.after_seek = false;
                }
                continue;
            }
            self.partial_total =
                self.partial_total.checked_add(seg_len).filter(|&len| len <= *total_max).ok_or_else(damaged)?;
            if self.partial.len() < *keep_max {
                let take = seg_len.min(*keep_max - self.partial.len());
                self.partial.extend_from_slice(&slice[..take]);
            }
            if seg < 255 {
                completed += 1;
                let last_in_page = completed == complete_total;
                let last_in_stream = page.eos && last_in_page;
                let data = std::mem::take(&mut self.partial);
                self.partial_total = 0;
                *keep_max = PACKET_BYTES_MAX;
                *total_max = PACKET_BYTES_MAX;
                self.packets.push_back(OggPacket {
                    data,
                    absgp: page.absgp,
                    last_in_page,
                    last_in_stream,
                    page_offset: page.byte_offset,
                });
            }
        }
        Ok(())
    }
}
