mod bounds;
mod edge;
mod resync;
mod setup;

use std::f32::consts::PI;

use super::page::{OGG_MAGIC, PAGE_HEAD_BYTES, ogg_crc};
use super::*;
use crate::failure::Failure;
use crate::music::tests::{card, drain, measure, put};
use crate::platform::Fs;

pub(super) struct BitWriter {
    bytes: Vec<u8>,
    bit_pos: u8,
}

impl BitWriter {
    pub(super) fn new() -> BitWriter {
        BitWriter { bytes: Vec::new(), bit_pos: 0 }
    }

    pub(super) fn write_bits(&mut self, value: u32, count: u8) {
        for bit in 0..count {
            if self.bit_pos == 0 {
                self.bytes.push(0);
            }
            if (value >> bit) & 1 != 0 {
                let last = self.bytes.len() - 1;
                self.bytes[last] |= 1 << self.bit_pos;
            }
            self.bit_pos = (self.bit_pos + 1) & 7;
        }
    }

    pub(super) fn write_bytes(&mut self, raw: &[u8]) {
        for &byte in raw {
            self.write_bits(u32::from(byte), 8);
        }
    }

    pub(super) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

fn vorbis_float32_neg1() -> u32 {
    (1u32 << 31) | (788u32 << 21) | 1
}

fn vorbis_float32_step_1_32() -> u32 {
    (783u32 << 21) | 1
}

fn write_huff6(writer: &mut BitWriter, entry: u32) {
    for shift in (0..6).rev() {
        writer.write_bits((entry >> shift) & 1, 1);
    }
}

fn vorbis_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let inner = (PI / n as f32 * (i as f32 + 0.5)).sin();
            (0.5 * PI * inner * inner).sin()
        })
        .collect()
}

fn forward_mdct(windowed: &[f32]) -> Vec<f32> {
    let n = windowed.len();
    let half = n / 2;
    let scale = 4.0 / n as f32;
    let quarter = n as f32 * 0.25;
    (0..half)
        .map(|bin| {
            let mut sum = 0.0f32;
            for (i, &sample) in windowed.iter().enumerate() {
                let angle = (2.0 * PI / n as f32) * (i as f32 + 0.5 + quarter) * (bin as f32 + 0.5);
                sum += sample * angle.cos();
            }
            sum * scale
        })
        .collect()
}

pub(super) fn write_ogg_page(out: &mut Vec<u8>, flags: u8, absgp: u64, serial: u32, seq: u32, packets: &[Vec<u8>]) {
    let mut lacing = Vec::new();
    let mut body = Vec::new();
    for pkt in packets {
        let mut left = pkt.len();
        while left >= 255 {
            lacing.push(255u8);
            left -= 255;
        }
        lacing.push(left as u8);
        body.extend_from_slice(pkt);
    }
    let mut head = [0u8; PAGE_HEAD_BYTES];
    head[..4].copy_from_slice(OGG_MAGIC);
    head[4] = 0;
    head[5] = flags;
    head[6..14].copy_from_slice(&absgp.to_le_bytes());
    head[14..18].copy_from_slice(&serial.to_le_bytes());
    head[18..22].copy_from_slice(&seq.to_le_bytes());
    head[26] = lacing.len() as u8;
    let crc = ogg_crc(ogg_crc(ogg_crc(0, &head), &lacing), &body);
    head[22..26].copy_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&lacing);
    out.extend_from_slice(&body);
}

pub(super) fn build_setup_packet(half_n: u32) -> Vec<u8> {
    let mut bw = BitWriter::new();
    bw.write_bytes(&[0x05, b'v', b'o', b'r', b'b', b'i', b's']);
    // Two codebooks: single-entry classbook and 64-entry scalar VQ.
    bw.write_bits(1, 8);

    // Codebook 0: single-entry classbook with no lookup.
    bw.write_bits(0x564342, 24);
    bw.write_bits(1, 16);
    bw.write_bits(1, 24);
    bw.write_bits(0, 1);
    bw.write_bits(0, 1);
    bw.write_bits(0, 5);
    bw.write_bits(0, 4);

    // Codebook 1: 64-entry uniform 6-bit scalar VQ.
    bw.write_bits(0x564342, 24);
    bw.write_bits(1, 16);
    bw.write_bits(64, 24);
    bw.write_bits(0, 1);
    bw.write_bits(0, 1);
    for _ in 0..64 {
        bw.write_bits(5, 5);
    }
    bw.write_bits(2, 4);
    bw.write_bits(vorbis_float32_neg1(), 32);
    bw.write_bits(vorbis_float32_step_1_32(), 32);
    bw.write_bits(5, 4);
    bw.write_bits(0, 1);
    for entry in 0..64u32 {
        bw.write_bits(entry, 6);
    }

    // One zero time-domain transform.
    bw.write_bits(0, 6);
    bw.write_bits(0, 16);

    // One flat Floor Type 1 configuration.
    bw.write_bits(0, 6);
    bw.write_bits(1, 16);
    bw.write_bits(0, 5);
    bw.write_bits(0, 2);
    bw.write_bits(4, 4);

    // One Residue Type 1 covering 0..half_n in 16-bin partitions.
    bw.write_bits(0, 6);
    bw.write_bits(1, 16);
    bw.write_bits(0, 24);
    bw.write_bits(half_n, 24);
    bw.write_bits(15, 24);
    bw.write_bits(0, 6);
    bw.write_bits(0, 8);
    bw.write_bits(1, 3);
    bw.write_bits(0, 1);
    bw.write_bits(1, 8);

    // One uncoupled Mapping Type 0 with one submap.
    bw.write_bits(0, 6);
    bw.write_bits(0, 16);
    bw.write_bits(0, 1);
    bw.write_bits(0, 1);
    bw.write_bits(0, 2);
    bw.write_bits(0, 8);
    bw.write_bits(0, 8);
    bw.write_bits(0, 8);

    // One short-block mode and trailing framing bit.
    bw.write_bits(0, 6);
    bw.write_bits(0, 1);
    bw.write_bits(0, 16);
    bw.write_bits(0, 16);
    bw.write_bits(0, 8);
    bw.write_bits(1, 1);
    bw.finish()
}

/// Encodes a Vorbis stream with per-channel sine waves.
pub(super) fn encode_ogg_sine(
    rate: u32,
    channels: u8,
    hz_per_ch: &[f32],
    total_frames: usize,
    nominal_bps: i32,
    comments: &[(&str, &str)],
) -> Vec<u8> {
    let bs_exp: u8 = 8;
    let block_n: usize = 1 << bs_exp;
    let step: usize = block_n / 2;
    let serial: u32 = 0x1234_5678;
    let window = vorbis_window(block_n);

    let mut out = Vec::new();
    let mut seq = 0u32;

    // Identification header on the BOS page.
    let mut ident = Vec::with_capacity(VORBIS_IDENT_LEN);
    ident.extend_from_slice(&[0x01, b'v', b'o', b'r', b'b', b'i', b's']);
    ident.extend_from_slice(&0u32.to_le_bytes());
    ident.push(channels);
    ident.extend_from_slice(&rate.to_le_bytes());
    ident.extend_from_slice(&0i32.to_le_bytes());
    ident.extend_from_slice(&nominal_bps.to_le_bytes());
    ident.extend_from_slice(&0i32.to_le_bytes());
    ident.push((bs_exp << 4) | bs_exp);
    ident.push(1);
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[ident]);
    seq += 1;

    // Comment and setup headers on the second page.
    let mut comment = vec![0x03, b'v', b'o', b'r', b'b', b'i', b's'];
    let vendor = b"kgb-ogg-test";
    comment.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    comment.extend_from_slice(vendor);
    comment.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for (key, value) in comments {
        let entry = format!("{key}={value}");
        comment.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry.as_bytes());
    }
    comment.push(1);
    let setup = build_setup_packet(step as u32);
    write_ogg_page(&mut out, 0x00, 0, serial, seq, &[comment, setup]);
    seq += 1;

    // One priming packet plus steps covering total_frames.
    let packet_count = total_frames.div_ceil(step) + 1;
    let packets_per_page = 4usize;
    let mut page_packets = Vec::with_capacity(packets_per_page);
    let mut emitted_frames = 0usize;

    for pkt_idx in 0..packet_count {
        let mut bw = BitWriter::new();
        bw.write_bits(0, 1);
        for _ in 0..channels {
            bw.write_bits(1, 1);
            bw.write_bits(255, 8);
            bw.write_bits(255, 8);
        }
        let mut specs: Vec<Vec<u32>> = Vec::with_capacity(usize::from(channels));
        for ch in 0..usize::from(channels) {
            let hz = hz_per_ch[ch.min(hz_per_ch.len() - 1)];
            let block_start = pkt_idx * step;
            let windowed: Vec<f32> = (0..block_n)
                .map(|i| {
                    let sec = (block_start + i) as f32 / rate as f32;
                    0.5 * (2.0 * PI * hz * sec).sin() * window[i]
                })
                .collect();
            let bins = forward_mdct(&windowed);
            let quantized = bins.into_iter().map(|val| ((val + 1.0) * 32.0).round().clamp(0.0, 63.0) as u32).collect();
            specs.push(quantized);
        }
        let partitions = step / 16;
        for part in 0..partitions {
            for _ in 0..channels {
                bw.write_bits(0, 1);
            }
            let base = part * 16;
            for spec in specs.iter().take(usize::from(channels)) {
                for bin in 0..16 {
                    write_huff6(&mut bw, spec[base + bin]);
                }
            }
        }
        page_packets.push(bw.finish());
        if pkt_idx > 0 {
            emitted_frames = (emitted_frames + step).min(total_frames);
        }
        let is_last = pkt_idx + 1 == packet_count;
        if page_packets.len() == packets_per_page || is_last {
            let flags = if is_last { 0x04 } else { 0x00 };
            let absgp = if is_last { total_frames as u64 } else { emitted_frames as u64 };
            write_ogg_page(&mut out, flags, absgp, serial, seq, &page_packets);
            page_packets.clear();
            seq += 1;
        }
    }
    out
}

pub(super) fn open(name: &str, bytes: &[u8]) -> (Ogg, io::Result<Format>) {
    let fs = card(name);
    put(&fs, "/song.ogg", bytes);
    let mut decoder = Ogg::new();
    let format = decoder.open(fs.open("/song.ogg").unwrap());
    (decoder, format)
}

#[test]
fn stereo_ogg_probes_tags_duration_and_decodes_clean_tone() {
    let bytes = encode_ogg_sine(
        44_100,
        2,
        &[440.0, 880.0],
        22_050,
        128_000,
        &[
            ("TITLE", "Night Ferry"),
            ("artist", "Harbour Line"),
            ("ALBUM", "Low Tide"),
            ("TRACKNUMBER", "5/10"),
            ("DISCNUMBER", "1"),
        ],
    );
    let fs = card("ogg-stereo-tags");
    put(&fs, "/song.ogg", &bytes);
    let (format, tags) = probe(fs.open("/song.ogg").unwrap().as_mut()).unwrap();
    assert_eq!(
        (format.codec, format.rate, format.channels, format.kbps, format.frames),
        (Codec::Ogg, 44_100, 2, 128, Some(22_050))
    );
    assert_eq!(format.millis(), Some(500));
    assert_eq!(
        (tags.title.as_str(), tags.artist.as_str(), tags.album.as_str(), tags.track, tags.disc),
        ("Night Ferry", "Harbour Line", "Low Tide", Some(5), Some(1))
    );

    let mut decoder = Ogg::new();
    assert_eq!(decoder.open(fs.open("/song.ogg").unwrap()).unwrap(), format);
    let frames = drain(&mut decoder);
    assert_eq!(frames.len(), 22_050);
    let (hz_left, rms_left) = measure(&frames, 44_100);
    assert!((hz_left - 440.0).abs() < 15.0, "left pitch {hz_left} Hz");
    assert!(rms_left > 2000.0, "left RMS {rms_left} too quiet");
    let right_only: Vec<Frame> = frames.iter().map(|frame| [frame[1], frame[1]]).collect();
    let (hz_right, _) = measure(&right_only, 44_100);
    assert!((hz_right - 880.0).abs() < 20.0, "right pitch {hz_right} Hz");
}

#[test]
fn mono_ogg_duplicates_channels_and_supports_96khz_and_fallback_bitrate() {
    let bytes = encode_ogg_sine(96_000, 1, &[1000.0], 9_600, 0, &[]);
    let (mut decoder, format) = open("ogg-mono-96k", &bytes);
    let format = format.unwrap();
    assert_eq!((format.codec, format.rate, format.channels, format.frames), (Codec::Ogg, 96_000, 1, Some(9_600)));
    assert!(format.kbps > 0, "estimated average kbps when nominal bitrate is 0");
    let frames = drain(&mut decoder);
    assert_eq!(frames.len(), 9_600);
    assert!(frames.iter().all(|frame| frame[0] == frame[1]));
    let (hz, rms) = measure(&frames, 96_000);
    assert!((hz - 1000.0).abs() < 25.0, "mono pitch {hz} Hz");
    assert!(rms > 2000.0, "mono RMS {rms} too quiet");
}

#[test]
fn seek_forward_backward_zero_and_end_match_reference_pcm() {
    let bytes = encode_ogg_sine(22_050, 1, &[440.0], 33_075, 96_000, &[]);
    let (mut reference_dec, fmt) = open("ogg-seek-ref", &bytes);
    let total = fmt.unwrap().frames.unwrap();
    assert_eq!(total, 33_075);
    let reference = drain(&mut reference_dec);
    assert_eq!(reference.len(), 33_075);

    let (mut decoder, _) = open("ogg-seek", &bytes);
    for target in [18_000u64, 4_500, 29_000, 300, 0] {
        let landed = decoder.seek(target).unwrap();
        assert_eq!(landed, target, "seek landed at {landed}, wanted {target}");
        let mut out = [[0i16; 2]; 256];
        let got = decoder.read(&mut out).unwrap();
        assert_eq!(got, 256);
        let max_diff = out
            .iter()
            .zip(&reference[target as usize..target as usize + 256])
            .map(|(left, right)| (i32::from(left[0]) - i32::from(right[0])).abs())
            .max()
            .unwrap();
        assert!(max_diff <= 2, "target {target}: max sample diff {max_diff}");
    }

    assert_eq!(decoder.seek(total * 3).unwrap(), total);
    let mut out = [[0i16; 2]; 16];
    assert_eq!(decoder.read(&mut out).unwrap(), 0);
}

#[test]
fn corrupt_or_non_vorbis_ogg_reports_clear_failure() {
    let cause = |name: &str, bytes: &[u8]| Failure::carried(&open(name, bytes).1.unwrap_err());
    assert_eq!(cause("ogg-empty", b""), Some(Failure::SongDamaged));
    assert_eq!(cause("ogg-garbage", b"not an ogg stream at all"), Some(Failure::SongDamaged));

    // Ogg carrying Opus fails as unsupported.
    let mut opus = Vec::new();
    let mut opus_head = b"OpusHead".to_vec();
    opus_head.extend_from_slice(&[1, 2, 0, 0, 0x80, 0xBB, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    write_ogg_page(&mut opus, 0x02, 0, 1, 0, &[opus_head]);
    assert_eq!(cause("ogg-opus", &opus), Some(Failure::SongUnsupported));

    // Corrupted page CRC fails as damaged.
    let mut bad_crc = encode_ogg_sine(22_050, 1, &[440.0], 1024, 64_000, &[]);
    bad_crc[24] ^= 0xFF;
    assert_eq!(cause("ogg-crc", &bad_crc), Some(Failure::SongDamaged));

    // Three-channel Vorbis fails as unsupported.
    let three_ch = encode_ogg_sine(22_050, 3, &[440.0], 1024, 64_000, &[]);
    assert_eq!(cause("ogg-3ch", &three_ch), Some(Failure::SongUnsupported));

    // Sample rates above 96 kHz fail as unsupported.
    let high_rate = encode_ogg_sine(192_000, 1, &[440.0], 1024, 64_000, &[]);
    assert_eq!(cause("ogg-192k", &high_rate), Some(Failure::SongUnsupported));
}

#[test]
fn reopening_reuses_decoder_cleanly() {
    assert!(size_of::<Ogg>() <= 256, "Ogg stays compact: {} bytes", size_of::<Ogg>());
    let first = encode_ogg_sine(44_100, 2, &[440.0, 440.0], 4_096, 128_000, &[]);
    let second = encode_ogg_sine(22_050, 1, &[660.0], 4_096, 64_000, &[]);
    let fs = card("ogg-reopen");
    put(&fs, "/a.ogg", &first);
    put(&fs, "/b.ogg", &second);
    let mut decoder = Ogg::new();
    let fmt_a = decoder.open(fs.open("/a.ogg").unwrap()).unwrap();
    assert_eq!((fmt_a.rate, fmt_a.channels), (44_100, 2));
    let mut scratch = [[0; 2]; 256];
    assert!(decoder.read(&mut scratch).unwrap() > 0);
    let fmt_b = decoder.open(fs.open("/b.ogg").unwrap()).unwrap();
    assert_eq!((fmt_b.rate, fmt_b.channels), (22_050, 1));
    let frames = drain(&mut decoder);
    assert_eq!(frames.len(), 4_096);
    assert!(frames.iter().all(|frame| frame[0] == frame[1]));
}
