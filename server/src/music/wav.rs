//! WAV files: PCM up to 32-bit and 32-bit float.

use std::io;

use super::decode::Decoder;
use super::tags::{self, Tags};
use super::{Codec, Format, Frame, damaged, read_some_at, unsupported};
use crate::bytes::{u16_le, u32_le};
use crate::card::read_exact_at;
use crate::platform::FileRead;

/// Heap buffer size for streaming WAV reads.
const READ_BYTES: usize = 64 * 1024;
const CHUNK_HEAD: u64 = 8;
const RIFF_HEAD: u64 = 12;
/// Maximum chunks walked across a WAV container.
const CHUNKS_MAX: usize = 64;
/// The longest LIST chunk read for tags.
const INFO_MAX_BYTES: u32 = 4096;
const PCM: u16 = 1;
const IEEE_FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
/// `KSDATAFORMAT_SUBTYPE_PCM` (`00000001-0000-0010-8000-00aa00389b71`).
const SUBTYPE_PCM: [u8; 16] =
    [0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];
/// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (`00000003-0000-0010-8000-00aa00389b71`).
const SUBTYPE_IEEE_FLOAT: [u8; 16] =
    [0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71];
/// Rates the player takes, frames a second.
pub const RATES: std::ops::RangeInclusive<u32> = 8000..=96000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Encoding {
    Pcm,
    Float,
}

/// Where the sound lies and how it is laid out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Layout {
    encoding: Encoding,
    channels: u16,
    bits: u16,
    rate: u32,
    data_at: u64,
    data_end: u64,
}

impl Layout {
    fn frame_bytes(&self) -> u64 {
        u64::from(self.channels) * u64::from(self.bits / 8)
    }

    fn frames(&self) -> u64 {
        (self.data_end - self.data_at) / self.frame_bytes()
    }

    fn format(&self) -> Format {
        let kbps = u64::from(self.rate) * self.frame_bytes() * 8 / 1000;
        Format {
            codec: Codec::Wav,
            rate: self.rate,
            channels: self.channels as u8,
            kbps: kbps as u32,
            frames: Some(self.frames()),
        }
    }
}

/// The fmt chunk's facts, checked.
fn fmt(body: &[u8]) -> io::Result<(Encoding, u16, u16, u32)> {
    let tag = u16_le(body, 0).ok_or_else(damaged)?;
    let channels = u16_le(body, 2).ok_or_else(damaged)?;
    let rate = u32_le(body, 4).ok_or_else(damaged)?;
    let bits = u16_le(body, 14).ok_or_else(damaged)?;
    let encoding = match tag {
        PCM => Encoding::Pcm,
        IEEE_FLOAT => Encoding::Float,
        EXTENSIBLE => match body.get(24..40) {
            Some(guid) if guid == SUBTYPE_PCM => Encoding::Pcm,
            Some(guid) if guid == SUBTYPE_IEEE_FLOAT => Encoding::Float,
            _ => return Err(unsupported()),
        },
        _ => return Err(unsupported()),
    };
    if !(1..=2).contains(&channels) {
        return Err(unsupported());
    }
    let bits_ok = match encoding {
        Encoding::Pcm => [8, 16, 24, 32].contains(&bits),
        Encoding::Float => bits == 32,
    };
    if !bits_ok {
        return Err(unsupported());
    }
    if !RATES.contains(&rate) {
        return Err(unsupported());
    }
    Ok((encoding, channels, bits, rate))
}

/// Walks all WAV chunks, merging leading and trailing tags.
fn read_head(file: &mut dyn FileRead) -> io::Result<(Layout, Tags)> {
    let mut riff = [0; RIFF_HEAD as usize];
    read_exact_at(file, 0, &mut riff).map_err(|_| damaged())?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(damaged());
    }
    let size = file.size();
    let (mut at, mut format, mut data, mut tags) = (RIFF_HEAD, None, None, Tags::default());
    for _ in 0..CHUNKS_MAX {
        if at.saturating_add(CHUNK_HEAD) > size {
            break;
        }
        let mut head = [0; CHUNK_HEAD as usize];
        if read_some_at(file, at, &mut head)? < CHUNK_HEAD as usize {
            break;
        }
        let length = u32_le(&head, 4).unwrap_or(0);
        let body_at = at + CHUNK_HEAD;
        match &head[..4] {
            b"fmt " => {
                let mut body = [0; 40];
                let read = read_some_at(file, body_at, &mut body[..(length as usize).min(40)])?;
                format = Some(fmt(&body[..read])?);
            }
            b"LIST" if length <= INFO_MAX_BYTES => {
                let mut body = vec![0; length as usize];
                let read = read_some_at(file, body_at, &mut body)?;
                tags = tags.or(tags::riff_info(&body[..read]));
            }
            b"id3 " | b"ID3 " => {
                let chunk_end = body_at.saturating_add(u64::from(length)).min(size);
                tags = tags.or(tags::id3v2_from(file, body_at, chunk_end));
            }
            b"data" if data.is_none() => {
                // Streams write a length past the end.
                let data_end = body_at.saturating_add(u64::from(length)).min(size);
                data = Some((body_at, data_end));
            }
            _ => {}
        }
        at = body_at.saturating_add(u64::from(length)).saturating_add(u64::from(length % 2));
    }
    let (encoding, channels, bits, rate) = format.ok_or_else(damaged)?;
    let (data_at, data_end) = data.ok_or_else(damaged)?;
    Ok((Layout { encoding, channels, bits, rate, data_at, data_end }, tags))
}

pub fn probe(file: &mut dyn FileRead) -> io::Result<(Format, Tags)> {
    read_head(file).map(|(layout, tags)| (layout.format(), tags))
}

/// Reads PCM or float blocks into stereo frames.
pub struct Wav {
    file: Option<Box<dyn FileRead>>,
    layout: Option<Layout>,
    /// The next byte of sound to read.
    at: u64,
    buffer: Box<[u8]>,
}

const _: () = assert!(size_of::<Wav>() <= 256);

impl Wav {
    pub fn new() -> Wav {
        Wav { file: None, layout: None, at: 0, buffer: vec![0; READ_BYTES].into_boxed_slice() }
    }
}

impl Default for Wav {
    fn default() -> Wav {
        Wav::new()
    }
}

/// One sample as 16 bits, from its little-endian bytes.
#[optimize(speed)]
fn sample(encoding: Encoding, bytes: &[u8]) -> i16 {
    match (encoding, bytes) {
        (Encoding::Pcm, [unsigned]) => (i16::from(*unsigned) - 128) << 8,
        (Encoding::Pcm, [low, high] | [_, low, high]) => i16::from_le_bytes([*low, *high]),
        (Encoding::Pcm, [b0, b1, b2, b3]) => (i32::from_le_bytes([*b0, *b1, *b2, *b3]) >> 16) as i16,
        (Encoding::Float, [b0, b1, b2, b3]) => {
            let value = f32::from_le_bytes([*b0, *b1, *b2, *b3]);
            if value.is_nan() { 0 } else { (value.clamp(-1.0, 1.0) * 32767.0) as i16 }
        }
        _ => 0,
    }
}

impl Decoder for Wav {
    fn open(&mut self, mut file: Box<dyn FileRead>) -> io::Result<Format> {
        let (layout, _) = read_head(file.as_mut())?;
        self.at = layout.data_at;
        self.layout = Some(layout);
        self.file = Some(file);
        Ok(layout.format())
    }

    #[optimize(speed)]
    fn read(&mut self, out: &mut [Frame]) -> io::Result<usize> {
        let (Some(file), Some(layout)) = (self.file.as_mut(), self.layout) else { return Ok(0) };
        let frame_bytes = layout.frame_bytes() as usize;
        let frames = (self.buffer.len() / frame_bytes).min(out.len());
        let left = usize::try_from((layout.data_end - self.at) / frame_bytes as u64).unwrap_or(usize::MAX);
        let frames = frames.min(left);
        let bytes = &mut self.buffer[..frames * frame_bytes];
        read_exact_at(file.as_mut(), self.at, bytes)?;
        self.at += bytes.len() as u64;
        let width = usize::from(layout.bits / 8);
        for (frame, bytes) in out.iter_mut().zip(bytes.chunks_exact(frame_bytes)) {
            let left = sample(layout.encoding, &bytes[..width]);
            let right = if layout.channels == 2 { sample(layout.encoding, &bytes[width..]) } else { left };
            *frame = [left, right];
        }
        Ok(frames)
    }

    fn seek_within(&mut self, frame: u64, _: &mut u64) -> io::Result<u64> {
        let Some(layout) = self.layout else { return Ok(0) };
        let frame = frame.min(layout.frames());
        self.at = layout.data_at + frame * layout.frame_bytes();
        Ok(frame)
    }

    fn close(&mut self) {
        self.file = None;
        self.layout = None;
    }
}

#[cfg(test)]
mod tests;
