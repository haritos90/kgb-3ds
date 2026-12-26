mod bounds;
mod refused;
mod seek;
mod tags;
mod unknown;

use super::seek::crc8;
use super::*;
use crate::failure::Failure;
use crate::music::tests::{Counting, card, drain, measure, put, tone};
use crate::platform::Fs;

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
        }
    }
    crc
}

fn push_utf8_num(out: &mut Vec<u8>, value: u64) {
    if value < 0x80 {
        out.push(value as u8);
    } else if value < 0x800 {
        out.push(0xC0 | ((value >> 6) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else if value < 0x10000 {
        out.push(0xE0 | ((value >> 12) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    } else {
        out.push(0xF0 | ((value >> 18) as u8));
        out.push(0x80 | (((value >> 12) & 0x3F) as u8));
        out.push(0x80 | (((value >> 6) & 0x3F) as u8));
        out.push(0x80 | ((value & 0x3F) as u8));
    }
}

fn sr_code_for(rate: u32) -> u8 {
    match rate {
        8_000 => 4,
        16_000 => 5,
        22_050 => 6,
        24_000 => 7,
        32_000 => 8,
        44_100 => 9,
        48_000 => 10,
        96_000 => 11,
        _ => 13,
    }
}

pub(super) struct FlacSpec<'a> {
    pub(super) rate: u32,
    pub(super) channels: u8,
    pub(super) bits: u8,
    pub(super) block_size: u16,
    pub(super) with_seektable: bool,
    pub(super) with_picture: bool,
    pub(super) comments: &'a [(&'a str, &'a str)],
}

/// Builds metadata blocks for a test FLAC stream.
fn flac_metadata_blocks(
    spec: &FlacSpec<'_>,
    total_frames: usize,
    seekpoints: &[(u64, u64, u16)],
) -> Vec<(u8, Vec<u8>)> {
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut info = Vec::with_capacity(34);
    info.extend(spec.block_size.to_be_bytes());
    info.extend(spec.block_size.to_be_bytes());
    info.extend([0u8; 6]);
    info.push((spec.rate >> 12) as u8);
    info.push((spec.rate >> 4) as u8);
    info.push((((spec.rate & 0x0F) as u8) << 4) | ((spec.channels - 1) << 1) | ((spec.bits - 1) >> 4));
    info.push((((spec.bits - 1) & 0x0F) << 4) | (((total_frames as u64) >> 32) & 0x0F) as u8);
    info.extend((total_frames as u32).to_be_bytes());
    info.extend([0u8; 16]);
    blocks.push((0, info));

    if spec.with_seektable {
        let mut table = Vec::new();
        for &(sample, byte_off, count) in seekpoints.iter().step_by(4) {
            table.extend(sample.to_be_bytes());
            table.extend(byte_off.to_be_bytes());
            table.extend(count.to_be_bytes());
        }
        // Append a placeholder seekpoint to verify skipping.
        table.extend(u64::MAX.to_be_bytes());
        table.extend(0u64.to_be_bytes());
        table.extend(0u16.to_be_bytes());
        blocks.push((3, table));
    }

    if !spec.comments.is_empty() {
        let mut vc = Vec::new();
        let vendor = b"kgb-flac-test";
        vc.extend((vendor.len() as u32).to_le_bytes());
        vc.extend(vendor);
        vc.extend((spec.comments.len() as u32).to_le_bytes());
        for (key, value) in spec.comments {
            let entry = format!("{key}={value}");
            vc.extend((entry.len() as u32).to_le_bytes());
            vc.extend(entry.as_bytes());
        }
        blocks.push((4, vc));
    }

    if spec.with_picture {
        blocks.push((6, vec![0xAA; 12 * 1024]));
    }
    blocks
}

/// Encodes interleaved samples into a verbatim FLAC stream.
pub(super) fn encode_flac(samples: &[i32], spec: &FlacSpec<'_>) -> Vec<u8> {
    let ch = usize::from(spec.channels);
    let total_frames = samples.len() / ch;
    let bs = usize::from(spec.block_size);

    let mut audio = Vec::new();
    let mut seekpoints: Vec<(u64, u64, u16)> = Vec::new();
    let mut frame_index = 0u64;
    let mut offset_frames = 0usize;
    while offset_frames < total_frames {
        let count = (total_frames - offset_frames).min(bs);
        let byte_off = audio.len() as u64;
        seekpoints.push((offset_frames as u64, byte_off, count as u16));

        let start = audio.len();
        audio.push(0xFF);
        audio.push(0xF8);
        let bs_code = match count {
            256 => 8,
            512 => 9,
            1024 => 10,
            2048 => 11,
            4096 => 12,
            _ => 7,
        };
        let sr_code = sr_code_for(spec.rate);
        audio.push((bs_code << 4) | sr_code);
        let bps_code = match spec.bits {
            8 => 1,
            16 => 4,
            24 => 6,
            _ => 0,
        };
        audio.push(((spec.channels - 1) << 4) | (bps_code << 1));
        push_utf8_num(&mut audio, frame_index);
        if bs_code == 7 {
            audio.extend(((count - 1) as u16).to_be_bytes());
        }
        if sr_code == 13 {
            audio.extend((spec.rate as u16).to_be_bytes());
        }
        let header_crc = crc8(&audio[start..]);
        audio.push(header_crc);

        for channel in 0..ch {
            // Verbatim subframe with zero wasted bits.
            audio.push(0x02);
            for frame in 0..count {
                let sample = samples[(offset_frames + frame) * ch + channel];
                match spec.bits {
                    8 => audio.push(sample as i8 as u8),
                    16 => audio.extend((sample as i16).to_be_bytes()),
                    24 => audio.extend([(sample >> 16) as u8, (sample >> 8) as u8, sample as u8]),
                    _ => {}
                }
            }
        }
        let frame_crc = crc16(&audio[start..]);
        audio.extend(frame_crc.to_be_bytes());

        offset_frames += count;
        frame_index += 1;
    }

    let blocks = flac_metadata_blocks(spec, total_frames, &seekpoints);

    let mut out = b"fLaC".to_vec();
    let count = blocks.len();
    for (i, (kind, body)) in blocks.into_iter().enumerate() {
        let last_flag = if i + 1 == count { 0x80 } else { 0x00 };
        let len = body.len() as u32;
        out.push(last_flag | kind);
        out.extend(&len.to_be_bytes()[1..]);
        out.extend(body);
    }
    out.extend(audio);
    out
}

pub(super) fn open(name: &str, bytes: &[u8]) -> (Flac, io::Result<Format>) {
    let fs = card(name);
    put(&fs, "/song.flac", bytes);
    let mut decoder = Flac::new();
    let format = decoder.open(fs.open("/song.flac").unwrap());
    (decoder, format)
}

#[test]
fn stereo_16bit_decodes_sample_for_sample_and_probes_vorbis_comments() {
    let raw = tone(44_100, 440.0, 0.5, 2);
    let samples: Vec<i32> = raw.iter().map(|&sample| i32::from(sample)).collect();
    let bytes = encode_flac(
        &samples,
        &FlacSpec {
            rate: 44_100,
            channels: 2,
            bits: 16,
            block_size: 1024,
            with_seektable: true,
            with_picture: true,
            comments: &[
                ("title", "Harbour Fog"),
                ("ARTIST", "Northbound Tide"),
                ("Album", "Coastal Drive"),
                ("tracknumber", "4/11"),
                ("DISCNUMBER", "2/2"),
            ],
        },
    );

    let fs = card("flac-stereo-tags");
    put(&fs, "/song.flac", &bytes);
    let (format, tags) = probe(fs.open("/song.flac").unwrap().as_mut()).unwrap();
    assert_eq!((format.codec, format.rate, format.channels, format.frames), (Codec::Flac, 44_100, 2, Some(22_050)));
    assert_eq!(format.millis(), Some(500));
    assert!(format.kbps > 0);
    assert_eq!(
        (tags.title.as_str(), tags.artist.as_str(), tags.album.as_str(), tags.track, tags.disc),
        ("Harbour Fog", "Northbound Tide", "Coastal Drive", Some(4), Some(2))
    );

    let mut decoder = Flac::new();
    assert_eq!(decoder.open(fs.open("/song.flac").unwrap()).unwrap(), format);
    let decoded = drain(&mut decoder);
    let flat: Vec<i16> = decoded.iter().flatten().copied().collect();
    assert_eq!(flat, raw);
    let (hz, _) = measure(&decoded, 44_100);
    assert!((hz - 440.0).abs() < 5.0, "pitch {hz} Hz");
}

#[test]
fn mono_8bit_and_24bit_scale_and_support_96khz() {
    let mono_16 = tone(96_000, 1000.0, 0.1, 1);
    let mono_i32: Vec<i32> = mono_16.iter().map(|&sample| i32::from(sample)).collect();
    let bytes_16 = encode_flac(
        &mono_i32,
        &FlacSpec {
            rate: 96_000,
            channels: 1,
            bits: 16,
            block_size: 1024,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    let (mut decoder, format) = open("flac-96k-mono", &bytes_16);
    let format = format.unwrap();
    assert_eq!((format.rate, format.channels), (96_000, 1));
    let frames = drain(&mut decoder);
    assert!(frames.iter().zip(&mono_16).all(|(frame, &sample)| *frame == [sample, sample]));

    let samples_8: Vec<i32> = mono_16.iter().map(|&sample| i32::from(sample >> 8)).collect();
    let bytes_8 = encode_flac(
        &samples_8,
        &FlacSpec {
            rate: 22_050,
            channels: 1,
            bits: 8,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    let (mut dec8, _) = open("flac-8bit", &bytes_8);
    assert!(drain(&mut dec8).iter().zip(&mono_16).all(|(frame, &sample)| (frame[0] - sample).abs() < 256));

    let samples_24: Vec<i32> = mono_16.iter().map(|&sample| (i32::from(sample) << 8) | 0x5A).collect();
    let bytes_24 = encode_flac(
        &samples_24,
        &FlacSpec {
            rate: 48_000,
            channels: 1,
            bits: 24,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    let (mut dec24, _) = open("flac-24bit", &bytes_24);
    assert!(drain(&mut dec24).iter().zip(&mono_16).all(|(frame, &sample)| frame[0] == sample));
}

#[test]
fn seek_lands_sample_accurately_with_and_without_seektable() {
    // Enough frames for several bisection steps.
    let samples: Vec<i32> = (0..60_000).map(|n| (n % 30_000) - 15_000).collect();
    for with_seektable in [true, false] {
        let bytes = encode_flac(
            &samples,
            &FlacSpec {
                rate: 44_100,
                channels: 1,
                bits: 16,
                block_size: 512,
                with_seektable,
                with_picture: false,
                comments: &[],
            },
        );
        let label = if with_seektable { "flac-seek-table" } else { "flac-seek-bisect" };
        let (mut decoder, format) = open(label, &bytes);
        let total = format.unwrap().frames.unwrap();
        assert_eq!(total, 60_000);

        for target in [42_345u64, 10_123, 59_900, 0, 25_000] {
            assert_eq!(decoder.seek(target).unwrap(), target, "{label} target {target}");
            let mut out = [[0i16; 2]; 8];
            let got = decoder.read(&mut out).unwrap();
            assert_eq!(got, 8);
            for (i, frame) in out.iter().enumerate() {
                let expected = samples[target as usize + i] as i16;
                assert_eq!(*frame, [expected, expected], "{label} mismatch at {}", target as usize + i);
            }
        }

        // Seeking past EOF clamps cleanly to total frames.
        assert_eq!(decoder.seek(total * 2).unwrap(), total);
        let mut out = [[0i16; 2]; 4];
        assert_eq!(decoder.read(&mut out).unwrap(), 0);
    }
}

#[test]
fn probe_skips_picture_block_without_reading_its_payload() {
    let samples: Vec<i32> = vec![100; 2048];
    let bytes = encode_flac(
        &samples,
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 1024,
            with_seektable: false,
            with_picture: true,
            comments: &[("TITLE", "Skip Art")],
        },
    );
    let fs = Counting::on("flac-skip-pic");
    put(&fs.card, "/art.flac", &bytes);
    let before = fs.reads();
    let (_, tags) = probe(fs.open("/art.flac").unwrap().as_mut()).unwrap();
    let reads = fs.reads() - before;
    assert_eq!(tags.title, "Skip Art");
    assert!(reads <= 12, "picture payload should be skipped, got {reads} reads");
}

#[test]
fn corrupt_or_unsupported_flac_reports_clear_failure() {
    let cause = |name: &str, bytes: &[u8]| Failure::carried(&open(name, bytes).1.unwrap_err());
    assert_eq!(cause("flac-empty", b""), Some(Failure::SongDamaged));
    assert_eq!(cause("flac-bad-magic", b"NOTFLAC0000"), Some(Failure::SongDamaged));

    let valid = encode_flac(
        &[10; 1024],
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    // Truncated inside metadata fails as damaged.
    assert_eq!(cause("flac-trunc", &valid[..20]), Some(Failure::SongDamaged));
    // Sample rates above 96 kHz fail as unsupported.
    let high_rate = encode_flac(
        &[10; 1024],
        &FlacSpec {
            rate: 192_000,
            channels: 1,
            bits: 16,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    assert_eq!(cause("flac-192k", &high_rate), Some(Failure::SongUnsupported));
    // Channel counts above stereo fail as unsupported.
    let three_ch = encode_flac(
        &vec![10; 1536],
        &FlacSpec {
            rate: 44_100,
            channels: 3,
            bits: 16,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[],
        },
    );
    assert_eq!(cause("flac-3ch", &three_ch), Some(Failure::SongUnsupported));
}

#[test]
fn reopening_reuses_decoder_cleanly() {
    assert!(size_of::<Flac>() <= 256, "Flac stays compact: {} bytes", size_of::<Flac>());
    let first: Vec<i32> = tone(44_100, 440.0, 0.2, 1).into_iter().map(i32::from).collect();
    let second: Vec<i32> = tone(22_050, 880.0, 0.2, 2).into_iter().map(i32::from).collect();
    let fs = card("flac-reopen");
    put(
        &fs,
        "/a.flac",
        &encode_flac(
            &first,
            &FlacSpec {
                rate: 44_100,
                channels: 1,
                bits: 16,
                block_size: 512,
                with_seektable: false,
                with_picture: false,
                comments: &[],
            },
        ),
    );
    put(
        &fs,
        "/b.flac",
        &encode_flac(
            &second,
            &FlacSpec {
                rate: 22_050,
                channels: 2,
                bits: 16,
                block_size: 512,
                with_seektable: false,
                with_picture: false,
                comments: &[],
            },
        ),
    );
    let mut decoder = Flac::new();
    let fmt_a = decoder.open(fs.open("/a.flac").unwrap()).unwrap();
    assert_eq!((fmt_a.rate, fmt_a.channels), (44_100, 1));
    let mut scratch = [[0; 2]; 256];
    assert!(decoder.read(&mut scratch).unwrap() > 0);
    let fmt_b = decoder.open(fs.open("/b.flac").unwrap()).unwrap();
    assert_eq!((fmt_b.rate, fmt_b.channels), (22_050, 2));
    let got: Vec<i32> = drain(&mut decoder).into_iter().flatten().map(i32::from).collect();
    assert_eq!(got, second);
}
