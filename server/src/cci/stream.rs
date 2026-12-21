//! Two passes: contents hashed, then the CIA's bytes in order.

use std::io::{self, Read};

use sha2::{Digest, Sha256};

use super::package::{Hash, Plan, apply};
use super::source::{Partition, Source, damaged};
use crate::platform::FileWrite;
use crate::pump::{self, Buffer};
use crate::state::Transfer;

/// Reads `content` from `offset` into `buffer`, patched; never zero bytes.
fn read_content(
    source: &mut dyn Source,
    plan: &Plan,
    content: Partition,
    offset: u64,
    buffer: &mut [u8],
) -> io::Result<usize> {
    let left = usize::try_from(content.bytes.saturating_sub(offset)).unwrap_or(usize::MAX);
    let wanted = left.min(buffer.len());
    let n = source.read_at(content.index, offset, &mut buffer[..wanted])?;
    if n == 0 && wanted > 0 {
        return Err(damaged());
    }
    if content.index == 0 {
        apply(&plan.patches, offset, &mut buffer[..n]);
    }
    Ok(n)
}

/// Pass one: each content's SHA-256, as the TMD records it.
pub fn hash(source: &mut dyn Source, plan: &Plan, transfer: &Transfer) -> io::Result<Vec<Hash>> {
    let mut buffer = Buffer::default();
    let mut one = |content: &Partition| {
        let (mut sha, mut offset) = (Sha256::new(), 0);
        while offset < content.bytes {
            pump::stop_if_cancelled(transfer)?;
            let n = read_content(source, plan, *content, offset, &mut buffer)?;
            sha.update(&buffer[..n]);
            transfer.add(n);
            offset += n as u64;
        }
        Ok(sha.finalize().into())
    };
    plan.contents.iter().map(&mut one).collect()
}

/// What a stretch of the CIA holds.
#[derive(Clone, Copy)]
enum Part {
    Stub,
    Content(Partition),
    Padding,
    Meta,
}

#[derive(Clone, Copy)]
struct Span {
    start: u64,
    bytes: u64,
    part: Part,
}

/// Pass two: the finished CIA, read in order.
pub struct CiaStream<'a> {
    source: &'a mut dyn Source,
    plan: &'a Plan,
    stub: Vec<u8>,
    spans: Vec<Span>,
    at: u64,
}

impl<'a> CiaStream<'a> {
    pub fn new(source: &'a mut dyn Source, plan: &'a Plan, stub: Vec<u8>) -> CiaStream<'a> {
        let mut spans = vec![Span { start: 0, bytes: stub.len() as u64, part: Part::Stub }];
        let mut end = stub.len() as u64;
        for content in &plan.contents {
            spans.push(Span { start: end, bytes: content.bytes, part: Part::Content(*content) });
            end += content.bytes;
        }
        if let Some(meta) = &plan.meta {
            let at = plan.total() - meta.len() as u64;
            spans.push(Span { start: end, bytes: at.saturating_sub(end), part: Part::Padding });
            spans.push(Span { start: at, bytes: meta.len() as u64, part: Part::Meta });
        }
        CiaStream { source, plan, stub, spans, at: 0 }
    }

    /// Copies all of it into `file`, counting on `transfer`.
    pub fn write_to(&mut self, file: &mut dyn FileWrite, transfer: &Transfer) -> io::Result<()> {
        let mut buffer = Buffer::default();
        loop {
            let mut held = 0;
            while held < buffer.len() {
                pump::stop_if_cancelled(transfer)?;
                match self.read(&mut buffer[held..])? {
                    0 => break,
                    n => held += n,
                }
            }
            if held == 0 {
                return Ok(());
            }
            file.write(&buffer[..held])?;
            transfer.add(held);
        }
    }
}

impl Read for CiaStream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(span) = self.spans.iter().find(|span| self.at < span.start + span.bytes).copied() else {
            return Ok(0);
        };
        let local = self.at - span.start;
        let take = usize::try_from(span.bytes - local).map_or(buffer.len(), |left| left.min(buffer.len()));
        let out = &mut buffer[..take];
        let n = match span.part {
            Part::Stub => {
                out.copy_from_slice(&self.stub[local as usize..local as usize + take]);
                take
            }
            Part::Content(content) => read_content(self.source, self.plan, content, local, out)?,
            Part::Padding => {
                out.fill(0);
                take
            }
            Part::Meta => {
                let meta = self.plan.meta.as_deref().unwrap_or_default();
                out.copy_from_slice(&meta[local as usize..local as usize + take]);
                take
            }
        };
        self.at += n as u64;
        Ok(n)
    }
}

impl pump::Source for CiaStream<'_> {}
