//! OGG/Vorbis files: mono or stereo, 8-96 kHz.

mod page;
mod seek;
mod setup;
mod stream;

use std::io;

use lewton::audio::{PreviousWindowRight, read_audio_packet_generic};
use lewton::header::{IdentHeader, SetupHeader, read_header_ident, read_header_setup};
use lewton::samples::InterleavedSamples;
pub(super) use page::COMMENT_TOTAL_MAX;
use page::{OggDemux, OggPacket, find_last_absgp, read_bos_ident};
use setup::validate_setup_packet;
pub(super) use stream::OggPacketStream;

use super::decode::{BLOCK_BYTES_MAX, CURSOR_BUF_BYTES, Decoder, FileCursor, RATES};
use super::tags::Tags;
use super::vorbis::{self, CommentStream};
use super::{Codec, Format, Frame, damaged, unsupported};
use crate::bytes::u32_le;
use crate::platform::FileRead;

const VORBIS_IDENT_LEN: usize = 30;
/// Maximum consecutive corrupt Vorbis audio packets skipped.
const BAD_PACKETS_MAX: usize = 64;
/// Most packets in a row without sound.
const BARREN_PACKETS_MAX: usize = 4 * BAD_PACKETS_MAX;

struct IdentInfo {
    channels: u8,
    rate: u32,
    bitrate_nominal: i32,
}

/// Validates a Vorbis identification header without building IMDCT tables.
fn parse_ident_packet(packet: &[u8]) -> io::Result<IdentInfo> {
    if packet.len() < VORBIS_IDENT_LEN {
        return Err(damaged());
    }
    if packet[0] != 0x01 || &packet[1..7] != b"vorbis" {
        return Err(unsupported());
    }
    let version = u32_le(packet, 7).ok_or_else(damaged)?;
    if version != 0 {
        return Err(unsupported());
    }
    let channels = packet[11];
    let rate = u32_le(packet, 12).ok_or_else(damaged)?;
    let bitrate_nominal = u32_le(packet, 20).ok_or_else(damaged)? as i32;
    let bs0 = packet[28] & 0x0F;
    let bs1 = packet[28] >> 4;
    let framing = packet[29];
    if channels == 0 || rate == 0 || !(6..=13).contains(&bs0) || !(6..=13).contains(&bs1) || bs0 > bs1 || framing != 1 {
        return Err(damaged());
    }
    if !(1..=2).contains(&channels) || !RATES.contains(&rate) {
        return Err(unsupported());
    }
    Ok(IdentInfo { channels, rate, bitrate_nominal })
}

fn compute_kbps(ident: &IdentInfo, file_size: u64, frames: Option<u64>) -> u32 {
    if ident.bitrate_nominal > 0 {
        return (ident.bitrate_nominal as u32) / 1000;
    }
    match frames {
        Some(total) if total > 0 => {
            u32::try_from(u128::from(file_size) * 8 * u128::from(ident.rate) / u128::from(total) / 1000)
                .unwrap_or(u32::MAX)
        }
        _ => 0,
    }
}

/// The comment packet at `at`, past its head.
fn open_comments(file: &mut dyn FileRead, serial: u32, at: u64, is_checked: bool) -> io::Result<OggPacketStream<'_>> {
    let mut comments = OggPacketStream::new(file, serial, at, is_checked);
    let mut head = [0u8; 7];
    if comments.read_exact(&mut head)? && &head == b"\x03vorbis" { Ok(comments) } else { Err(damaged()) }
}

pub fn probe(file: &mut dyn FileRead) -> io::Result<(Format, Tags)> {
    let (serial, ident_pkt, next_at) = read_bos_ident(file)?;
    let ident = parse_ident_packet(&ident_pkt)?;
    let mut comments = open_comments(file, serial, next_at, true)?;
    let tags = vorbis::parse_comments(&mut comments)?;
    comments.finish()?;
    let frames = find_last_absgp(file, serial)?.filter(|total| *total > 0);
    let kbps = compute_kbps(&ident, file.size(), frames);
    let format = Format { codec: Codec::Ogg, rate: ident.rate, channels: ident.channels, kbps, frames };
    Ok((format, tags))
}

struct OggState {
    demux: OggDemux,
    ident: IdentHeader,
    setup: SetupHeader,
    pwr: PreviousWindowRight,
    format: Format,
    first_audio: u64,
    cur_absgp: Option<u64>,
    bad_packets: usize,
    pcm: Vec<i16>,
    pcm_pos: usize,
}

impl OggState {
    fn channels(&self) -> usize {
        usize::from(self.format.channels)
    }

    fn pcm_frames(&self) -> usize {
        self.pcm.len() / self.channels()
    }

    fn reset_at(&mut self, offset: u64, after_seek: bool, absgp: Option<u64>) {
        self.demux.reset_at(offset, after_seek);
        self.pwr = PreviousWindowRight::new();
        self.cur_absgp = absgp;
        self.bad_packets = 0;
        self.pcm.clear();
        self.pcm_pos = 0;
    }

    fn decode_packet(&mut self, packet: &OggPacket) -> io::Result<Vec<i16>> {
        let mut decoded: InterleavedSamples<i16> =
            read_audio_packet_generic(&self.ident, &self.setup, &packet.data, &mut self.pwr).map_err(|_| damaged())?;
        let channels = self.channels();
        if let (Some(prev_gp), true) = (self.cur_absgp, packet.last_in_stream)
            && packet.absgp != u64::MAX
        {
            let keep_frames = usize::try_from(packet.absgp.saturating_sub(prev_gp)).unwrap_or(usize::MAX);
            decoded.samples.truncate(keep_frames.saturating_mul(channels));
        }
        let frames = decoded.samples.len() / channels;
        if packet.last_in_page && packet.absgp != u64::MAX {
            self.cur_absgp = Some(packet.absgp);
        } else if let Some(gp) = self.cur_absgp.as_mut() {
            *gp = gp.saturating_add(frames as u64);
        }
        Ok(decoded.samples)
    }

    fn try_decode_packet(&mut self, packet: &OggPacket) -> io::Result<Option<Vec<i16>>> {
        if let Ok(samples) = self.decode_packet(packet) {
            self.bad_packets = 0;
            Ok(Some(samples))
        } else {
            self.bad_packets += 1;
            if self.bad_packets > BAD_PACKETS_MAX {
                return Err(damaged());
            }
            self.pwr = PreviousWindowRight::new();
            self.cur_absgp = None;
            Ok(None)
        }
    }

    fn decode_next_packet(&mut self) -> io::Result<bool> {
        for _ in 0..BARREN_PACKETS_MAX {
            let Some(packet) = self.demux.next_packet()? else {
                self.pcm.clear();
                self.pcm_pos = 0;
                return Ok(false);
            };
            if self.demux.take_resynced() {
                self.pwr = PreviousWindowRight::new();
                self.cur_absgp = None;
            }
            let Some(samples) = self.try_decode_packet(&packet)? else {
                continue;
            };
            if samples.is_empty() {
                continue;
            }
            self.pcm = samples;
            self.pcm_pos = 0;
            return Ok(true);
        }
        Err(damaged())
    }
}

/// Allocates and initializes OGG/Vorbis state off the caller's stack.
#[inline(never)]
fn open_state(mut file: Box<dyn FileRead>, buf_pool: &mut Vec<u8>) -> io::Result<Box<OggState>> {
    let (serial, ident_pkt, next_at) = read_bos_ident(file.as_mut())?;
    let ident_info = parse_ident_packet(&ident_pkt)?;
    let frames = find_last_absgp(file.as_mut(), serial)?.filter(|total| *total > 0);
    let kbps = compute_kbps(&ident_info, file.size(), frames);
    let format = Format { codec: Codec::Ogg, rate: ident_info.rate, channels: ident_info.channels, kbps, frames };

    let ident = read_header_ident(&ident_pkt).map_err(|_| damaged())?;

    // Comments may be large: only their page heads are read.
    let (ends_at, is_tail) = open_comments(file.as_mut(), serial, next_at, false)?.last_page()?;
    let mut cursor = FileCursor::with_buffer(file, std::mem::take(buf_pool));
    cursor.allow(BLOCK_BYTES_MAX);
    let mut demux = OggDemux::new(cursor, serial);
    demux.reset_at(ends_at, true);
    if !is_tail {
        demux.next_packet()?;
    }
    let packet = demux.next_packet()?.ok_or_else(damaged)?;
    validate_setup_packet(&packet.data, ident.audio_channels)?;
    let setup = read_header_setup(&packet.data, ident.audio_channels, (ident.blocksize_0, ident.blocksize_1))
        .map_err(|_| damaged())?;
    let first_audio = demux.cursor.position();
    demux.clear_pending();
    demux.allow_resync();

    Ok(Box::new(OggState {
        demux,
        ident,
        setup,
        pwr: PreviousWindowRight::new(),
        format,
        first_audio,
        cur_absgp: Some(0),
        bad_packets: 0,
        pcm: Vec::new(),
        pcm_pos: 0,
    }))
}

/// Decodes OGG/Vorbis files into stereo 16-bit PCM frames.
pub struct Ogg {
    state: Option<Box<OggState>>,
    buf_pool: Vec<u8>,
}

const _: () = assert!(size_of::<Ogg>() <= 256);

impl Ogg {
    pub fn new() -> Ogg {
        Ogg { state: None, buf_pool: vec![0; CURSOR_BUF_BYTES] }
    }

    fn reclaim_buffer(&mut self) {
        if let Some(state) = self.state.take() {
            self.buf_pool = state.demux.cursor.into_buffer();
        }
    }
}

impl Default for Ogg {
    fn default() -> Ogg {
        Ogg::new()
    }
}

impl Decoder for Ogg {
    fn open(&mut self, file: Box<dyn FileRead>) -> io::Result<Format> {
        self.reclaim_buffer();
        let state = open_state(file, &mut self.buf_pool)?;
        let format = state.format;
        self.state = Some(state);
        Ok(format)
    }

    #[optimize(speed)]
    fn read(&mut self, out: &mut [Frame]) -> io::Result<usize> {
        let Some(state) = self.state.as_mut() else { return Ok(0) };
        state.demux.cursor.allow(BLOCK_BYTES_MAX);
        let channels = state.channels();
        let mut given = 0;
        while given < out.len() {
            let ready = state.pcm_frames().saturating_sub(state.pcm_pos);
            if ready == 0 {
                if !state.decode_next_packet()? {
                    break;
                }
                continue;
            }
            let take = ready.min(out.len() - given);
            let start = state.pcm_pos * channels;
            if channels == 2 {
                for (frame, pair) in out[given..given + take].iter_mut().zip(state.pcm[start..].as_chunks::<2>().0) {
                    *frame = *pair;
                }
            } else {
                for (frame, &sample) in out[given..given + take].iter_mut().zip(&state.pcm[start..start + take]) {
                    *frame = [sample, sample];
                }
            }
            state.pcm_pos += take;
            given += take;
        }
        Ok(given)
    }

    fn seek_within(&mut self, frame: u64, left: &mut u64) -> io::Result<u64> {
        let Some(state) = self.state.as_mut() else { return Ok(0) };
        state.seek_to(frame, left)
    }

    fn close(&mut self) {
        self.reclaim_buffer();
    }
}

#[cfg(test)]
mod tests;
