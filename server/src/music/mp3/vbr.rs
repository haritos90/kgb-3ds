//! Xing, Info, LAME gapless and VBRI header parsing.

use std::io;

use crate::bytes::{u16_be, u32_be};
use crate::music::read_some_at;
use crate::platform::FileRead;

/// Layer III synthesis delay of `nanomp3`, in PCM frames.
pub(super) const DECODER_DELAY: u64 = 529;

/// ASCII "Xing" magic bytes.
const XING: [u8; 4] = [0x58, 0x69, 0x6E, 0x67];
/// ASCII "Info" magic bytes.
const INFO: [u8; 4] = [0x49, 0x6E, 0x66, 0x6F];
const XING_FRAMES_FLAG: u32 = 0x01;
const XING_BYTES_FLAG: u32 = 0x02;
const XING_TOC_FLAG: u32 = 0x04;
const XING_QUALITY_FLAG: u32 = 0x08;
const XING_TOC_LEN: usize = 100;
const LAME_EXT_LEN: usize = 36;
/// Maximum frames inspected when estimating bitrate without Xing/VBRI.
const UNTAGGED_PROBE_FRAMES: usize = 32;
const VBRI_OFFSET: usize = 36;
const VBRI_HEAD_LEN: usize = 26;

/// Boxed seek table keeping `Mp3` small.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum SeekTable {
    Xing {
        /// File offset corresponding to TOC entry 0.
        base: u64,
        /// Stream byte span covered by the TOC.
        bytes: u64,
        toc: [u8; XING_TOC_LEN],
    },
    Vbri {
        /// PCM frames covered by each TOC entry.
        entry_samples: u64,
        /// Cumulative byte offsets from `first`, starting at zero.
        offsets: Box<[u64]>,
    },
}

impl SeekTable {
    /// Interpolates a file offset for `raw_frame` within `[first, end]`.
    pub(super) fn seek_offset(&self, raw_frame: u64, raw_total: u64, first: u64, end: u64) -> u64 {
        match self {
            SeekTable::Xing { base, bytes, toc } => {
                if raw_total == 0 {
                    return first;
                }
                let total = u128::from(raw_total);
                let scaled = u128::from(raw_frame.min(raw_total)) * 100;
                let idx = (scaled / total) as usize;
                let rem = scaled % total;
                let rel = if idx >= XING_TOC_LEN {
                    *bytes
                } else {
                    let lo = u128::from(toc[idx]);
                    let hi = if idx + 1 < XING_TOC_LEN { u128::from(toc[idx + 1]) } else { 256 };
                    let pos_num = if hi >= lo { lo * total + (hi - lo) * rem } else { lo * total - (lo - hi) * rem };
                    (u128::from(*bytes) * pos_num / (256 * total)) as u64
                };
                base.saturating_add(rel).clamp(first, end)
            }
            SeekTable::Vbri { entry_samples, offsets } => {
                if *entry_samples == 0 || offsets.len() < 2 {
                    return linear_offset(raw_frame, raw_total, first, end);
                }
                let buckets = offsets.len() - 1;
                let idx = usize::try_from(raw_frame / *entry_samples).unwrap_or(buckets);
                let rel = if idx >= buckets {
                    let last_frame = (buckets as u64).saturating_mul(*entry_samples);
                    let last_byte = offsets[buckets];
                    let audio_bytes = end.saturating_sub(first);
                    if raw_total > last_frame && audio_bytes > last_byte {
                        let tail_frames = raw_total - last_frame;
                        let tail_bytes = audio_bytes - last_byte;
                        let into = raw_frame.saturating_sub(last_frame).min(tail_frames);
                        last_byte + (u128::from(tail_bytes) * u128::from(into) / u128::from(tail_frames)) as u64
                    } else {
                        last_byte
                    }
                } else {
                    let rem = raw_frame % *entry_samples;
                    let lo = offsets[idx];
                    let hi = offsets[idx + 1];
                    let delta = hi.saturating_sub(lo);
                    lo + (u128::from(delta) * u128::from(rem) / u128::from(*entry_samples)) as u64
                };
                first.saturating_add(rel).clamp(first, end)
            }
        }
    }
}

/// Linear byte interpolation fallback when no TOC is available.
pub(super) fn linear_offset(raw_frame: u64, raw_total: u64, first: u64, end: u64) -> u64 {
    let bytes = end.saturating_sub(first);
    let total = raw_total.max(1);
    let clamped = raw_frame.min(total);
    first + (u128::from(bytes) * u128::from(clamped) / u128::from(total)) as u64
}

/// Metadata extracted from a Xing, Info or VBRI frame.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct VbrHeader {
    pub(super) frames: Option<u32>,
    pub(super) delay_padding: Option<(u16, u16)>,
    pub(super) toc: Option<Box<SeekTable>>,
}

/// Parses a Xing, Info or VBRI header frame.
pub(super) fn parse(
    frame: &[u8],
    frame_at: u64,
    first: u64,
    end: u64,
    samples_per_frame: u64,
    want_toc: bool,
) -> Option<VbrHeader> {
    parse_xing(frame, frame_at, first, end, want_toc).or_else(|| parse_vbri(frame, samples_per_frame, want_toc))
}

fn xing_offset(frame: &[u8]) -> Option<usize> {
    if frame.len() < 4 {
        return None;
    }
    let is_mpeg1 = (frame[1] >> 3) & 0x03 == 3;
    let has_crc = frame[1] & 0x01 == 0;
    let is_mono = (frame[3] >> 6) == 3;
    let side_info = match (is_mpeg1, is_mono) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let is_tag = |at: usize| frame.get(at..at + 4).is_some_and(|tag| tag == XING || tag == INFO);
    let with_crc = 4 + usize::from(has_crc) * 2 + side_info;
    if is_tag(with_crc) {
        return Some(with_crc);
    }
    let without_crc = 4 + side_info;
    (has_crc && is_tag(without_crc)).then_some(without_crc)
}

fn parse_xing(frame: &[u8], frame_at: u64, first: u64, end: u64, want_toc: bool) -> Option<VbrHeader> {
    let off = xing_offset(frame)?;
    let flags = u32_be(frame, off + 4)?;
    let mut cursor = off + 8;
    let frames = if flags & XING_FRAMES_FLAG != 0 {
        let count = u32_be(frame, cursor)?;
        cursor += 4;
        (count > 0).then_some(count)
    } else {
        None
    };
    let bytes = if flags & XING_BYTES_FLAG != 0 {
        let count = u32_be(frame, cursor)?;
        cursor += 4;
        (count > 0).then_some(count)
    } else {
        None
    };
    let toc = if flags & XING_TOC_FLAG != 0 {
        let slice = frame.get(cursor..cursor + XING_TOC_LEN)?;
        cursor += XING_TOC_LEN;
        if want_toc {
            let mut table = [0u8; XING_TOC_LEN];
            table.copy_from_slice(slice);
            let audio_bytes = end.saturating_sub(first);
            let header_bytes = first.saturating_sub(frame_at);
            let (base, span) = match bytes.map(u64::from) {
                Some(total) if total > header_bytes && frame_at.saturating_add(total) <= end => (frame_at, total),
                _ => (first, audio_bytes),
            };
            Some(Box::new(SeekTable::Xing { base, bytes: span, toc: table }))
        } else {
            None
        }
    } else {
        None
    };
    if flags & XING_QUALITY_FLAG != 0 {
        frame.get(cursor..cursor + 4)?;
        cursor += 4;
    }
    let delay_padding = parse_lame_extension(frame, cursor);
    Some(VbrHeader { frames, delay_padding, toc })
}

fn parse_lame_extension(frame: &[u8], at: usize) -> Option<(u16, u16)> {
    let ext = frame.get(at..at + LAME_EXT_LEN)?;
    if !ext[0].is_ascii_graphic() {
        return None;
    }
    let trim = &ext[21..24];
    let delay = (u16::from(trim[0]) << 4) | u16::from(trim[1] >> 4);
    let padding = (u16::from(trim[1] & 0x0F) << 8) | u16::from(trim[2]);
    (delay > 0 || padding > 0).then_some((delay, padding))
}

fn parse_vbri(frame: &[u8], samples_per_frame: u64, want_toc: bool) -> Option<VbrHeader> {
    if frame.get(VBRI_OFFSET..VBRI_OFFSET + 4) != Some(b"VBRI") || frame.len() < VBRI_OFFSET + VBRI_HEAD_LEN {
        return None;
    }
    let frames = u32_be(frame, VBRI_OFFSET + 14).filter(|&count| count > 0);
    let toc_entries = usize::from(u16_be(frame, VBRI_OFFSET + 18)?);
    let toc_scale = u64::from(u16_be(frame, VBRI_OFFSET + 20)?);
    let entry_bytes = usize::from(u16_be(frame, VBRI_OFFSET + 22)?);
    let entry_frames = u64::from(u16_be(frame, VBRI_OFFSET + 24)?);
    let toc = if want_toc
        && toc_entries > 0
        && toc_scale > 0
        && (1..=4).contains(&entry_bytes)
        && entry_frames > 0
        && samples_per_frame > 0
    {
        let table_at = VBRI_OFFSET + VBRI_HEAD_LEN;
        let table_len = toc_entries.checked_mul(entry_bytes);
        table_len.and_then(|len| frame.get(table_at..table_at.checked_add(len)?)).map(|raw| {
            Box::new(build_vbri_toc(raw, toc_entries, entry_bytes, toc_scale, entry_frames, samples_per_frame))
        })
    } else {
        None
    };
    Some(VbrHeader { frames, delay_padding: None, toc })
}

fn build_vbri_toc(
    raw: &[u8],
    toc_entries: usize,
    entry_bytes: usize,
    toc_scale: u64,
    entry_frames: u64,
    samples_per_frame: u64,
) -> SeekTable {
    let mut offsets = Vec::with_capacity(toc_entries + 1);
    let mut acc = 0u64;
    offsets.push(0);
    for entry in raw.chunks_exact(entry_bytes) {
        let delta = entry.iter().fold(0u64, |sum, &byte| (sum << 8) | u64::from(byte));
        acc = acc.saturating_add(delta.saturating_mul(toc_scale));
        offsets.push(acc);
    }
    SeekTable::Vbri {
        entry_samples: entry_frames.saturating_mul(samples_per_frame),
        offsets: offsets.into_boxed_slice(),
    }
}

/// Estimates bitrate across up to 32 untagged frames.
pub(super) fn probe_untagged_bitrate(
    file: &mut dyn FileRead,
    buffer: &mut [u8],
    window: (u64, usize),
    span: (u64, u64),
    rate: u32,
    fallback_kbps: u32,
) -> io::Result<u32> {
    let (chunk_at, valid) = window;
    let (first, end) = span;
    let mut start = usize::try_from(first.saturating_sub(chunk_at)).unwrap_or(valid).min(valid);
    let mut len = valid;
    if len - start < buffer.len() / 2 && chunk_at + (len as u64) < end {
        let kept = len - start;
        buffer.copy_within(start..len, 0);
        let next_at = first + kept as u64;
        let room = usize::try_from(end.saturating_sub(next_at)).unwrap_or(usize::MAX).min(buffer.len() - kept);
        let got = if room > 0 { read_some_at(file, next_at, &mut buffer[kept..kept + room])? } else { 0 };
        start = 0;
        len = kept + got;
    }
    let (mut count, mut sum_kbps, mut min_kbps, mut max_kbps) = (0u64, 0u64, u32::MAX, 0u32);
    for frame in nanomp3::frames(&buffer[start..len]).take(UNTAGGED_PROBE_FRAMES) {
        if frame.layer != 3 || frame.sample_rate != rate || frame.bitrate_kbps == 0 {
            continue;
        }
        count += 1;
        sum_kbps += u64::from(frame.bitrate_kbps);
        min_kbps = min_kbps.min(frame.bitrate_kbps);
        max_kbps = max_kbps.max(frame.bitrate_kbps);
    }
    if count > 1 && min_kbps != max_kbps {
        Ok(((sum_kbps + count / 2) / count).max(1) as u32)
    } else if count > 0 {
        Ok(min_kbps)
    } else {
        Ok(fallback_kbps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vbri_frame(frames: u32, scale: u16, entry_bytes: u16, entry_frames: u16, entries: &[u32]) -> Vec<u8> {
        let mut frame = vec![0u8; 417];
        frame[0..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        let mut pos = VBRI_OFFSET;
        frame[pos..pos + 4].copy_from_slice(b"VBRI");
        pos += 4;
        frame[pos..pos + 2].copy_from_slice(&1u16.to_be_bytes());
        pos += 6;
        frame[pos..pos + 4].copy_from_slice(&100_000u32.to_be_bytes());
        pos += 4;
        frame[pos..pos + 4].copy_from_slice(&frames.to_be_bytes());
        pos += 4;
        frame[pos..pos + 2].copy_from_slice(&(entries.len() as u16).to_be_bytes());
        pos += 2;
        frame[pos..pos + 2].copy_from_slice(&scale.to_be_bytes());
        pos += 2;
        frame[pos..pos + 2].copy_from_slice(&entry_bytes.to_be_bytes());
        pos += 2;
        frame[pos..pos + 2].copy_from_slice(&entry_frames.to_be_bytes());
        pos += 2;
        let width = usize::from(entry_bytes);
        for &value in entries {
            let raw = value.to_be_bytes();
            frame[pos..pos + width].copy_from_slice(&raw[4 - width..]);
            pos += width;
        }
        frame
    }

    #[test]
    fn vbri_supports_scale_and_1_3_4_byte_entries() {
        let one = vbri_frame(40, 4, 1, 10, &[50, 100, 150]);
        let parsed = parse(&one, 0, 417, 10_000, 1152, true).unwrap();
        let toc = parsed.toc.unwrap();
        assert_eq!(toc.seek_offset(0, 46_080, 417, 10_000), 417);
        assert_eq!(toc.seek_offset(11_520, 46_080, 417, 10_000), 417 + 200);
        assert_eq!(toc.seek_offset(17_280, 46_080, 417, 10_000), 417 + 400);
        assert_eq!(toc.seek_offset(34_560, 46_080, 417, 10_000), 417 + 1200);

        let three = vbri_frame(20, 2, 3, 10, &[0x01_00_00, 0x02_00_00]);
        let toc3 = parse(&three, 0, 100, 500_000, 1000, true).unwrap().toc.unwrap();
        assert_eq!(toc3.seek_offset(10_000, 20_000, 100, 500_000), 100 + 0x02_00_00);
        assert_eq!(toc3.seek_offset(15_000, 20_000, 100, 500_000), 100 + 0x04_00_00);

        let four = vbri_frame(20, 3, 4, 10, &[0x00_01_00_00, 0x00_02_00_00]);
        let toc4 = parse(&four, 0, 100, 1_000_000, 1000, true).unwrap().toc.unwrap();
        assert_eq!(toc4.seek_offset(10_000, 20_000, 100, 1_000_000), 100 + 0x03_00_00);
        assert_eq!(toc4.seek_offset(20_000, 20_000, 100, 1_000_000), 100 + 0x09_00_00);
    }

    #[test]
    fn vbri_interpolates_tail_past_last_bucket() {
        assert_eq!((&XING, &INFO), (b"Xing", b"Info"));
        let frame = vbri_frame(30, 1, 2, 10, &[500, 1000]);
        let toc = parse(&frame, 0, 100, 3600, 100, true).unwrap().toc.unwrap();
        assert_eq!(toc.seek_offset(2000, 3000, 100, 3600), 1600);
        assert_eq!(toc.seek_offset(2500, 3000, 100, 3600), 2600);
        assert_eq!(toc.seek_offset(3000, 3000, 100, 3600), 3600);
    }
}
