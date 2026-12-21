use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::super::seek::{find_frame_header, parse_frame_header};
use super::super::*;
use super::{FlacSpec, encode_flac, open};
use crate::music::tests::{card, drain, put};
use crate::platform::{FileRead, Fs};

/// Wraps a buffer with a single-shot armed I/O failure.
struct FailingFile {
    data: Vec<u8>,
    armed: Arc<AtomicBool>,
    fail_once: Arc<AtomicBool>,
    reads_after_arm: Arc<AtomicUsize>,
}

impl FileRead for FailingFile {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.armed.load(Ordering::Relaxed) {
            self.reads_after_arm.fetch_add(1, Ordering::Relaxed);
            if self.fail_once.swap(false, Ordering::Relaxed) {
                return Err(io::Error::from(io::ErrorKind::BrokenPipe));
            }
        }
        let start = usize::try_from(offset).unwrap_or(self.data.len()).min(self.data.len());
        let take = buf.len().min(self.data.len() - start);
        buf[..take].copy_from_slice(&self.data[start..start + take]);
        Ok(take)
    }
}

fn replace_seektable_entries(bytes: &[u8], entries: &[(u64, u64, u16)]) -> Vec<u8> {
    // Walk metadata blocks and swap the SEEKTABLE payload.
    assert_eq!(&bytes[..4], b"fLaC");
    let mut at = 4usize;
    let mut blocks: Vec<(u8, Vec<u8>)> = Vec::new();
    loop {
        let head = &bytes[at..at + 4];
        let is_last = head[0] & 0x80 != 0;
        let kind = head[0] & 0x7F;
        let len = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        let body = bytes[at + 4..at + 4 + len].to_vec();
        if kind != 3 {
            blocks.push((kind, body));
        }
        at += 4 + len;
        if is_last {
            break;
        }
    }
    let mut table = Vec::new();
    for &(sample, offset, count) in entries {
        table.extend(sample.to_be_bytes());
        table.extend(offset.to_be_bytes());
        table.extend(count.to_be_bytes());
    }
    blocks.push((3, table));
    let mut out = b"fLaC".to_vec();
    let total = blocks.len();
    for (idx, (kind, body)) in blocks.into_iter().enumerate() {
        let flag = if idx + 1 == total { 0x80 } else { 0 };
        let len = body.len() as u32;
        out.push(flag | kind);
        out.extend(&len.to_be_bytes()[1..]);
        out.extend(body);
    }
    out.extend_from_slice(&bytes[at..]);
    out
}

fn make_id3v2_tag(title: &str) -> Vec<u8> {
    let mut frame = b"TIT2".to_vec();
    let payload_len = (1 + title.len()) as u32;
    frame.extend(payload_len.to_be_bytes());
    frame.extend([0u8, 0]);
    frame.push(3);
    frame.extend_from_slice(title.as_bytes());
    let size = frame.len();
    let synch =
        [((size >> 21) & 0x7F) as u8, ((size >> 14) & 0x7F) as u8, ((size >> 7) & 0x7F) as u8, (size & 0x7F) as u8];
    let mut out = b"ID3\x03\x00\x00".to_vec();
    out.extend(synch);
    out.extend(frame);
    out
}

#[test]
fn bad_crc_false_sync_inside_payload_is_ignored_during_bisect() {
    // Embed 0xFFF8 bytes with invalid CRC-8 in PCM.
    let mut samples: Vec<i32> = (0..60_000).map(|idx| (idx % 20_000) - 10_000).collect();
    for base in (10_000..50_000).step_by(512) {
        // Fake header with invalid CRC-8.
        samples[base + 4] = i32::from(i16::from_be_bytes([0xFF, 0xF8]));
        samples[base + 5] = i32::from(i16::from_be_bytes([0x99, 0x08]));
        samples[base + 6] = i32::from(i16::from_be_bytes([0x01, 0xFF]));
    }
    let bytes = encode_flac(
        &samples,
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
    let layout = Layout {
        first_frame: 42,
        max_block_size: 512,
        bits: 16,
        format: Format { codec: Codec::Flac, rate: 44_100, channels: 1, kbps: 0, frames: Some(60_000) },
    };
    let fake_header = [0xFFu8, 0xF8, 0x99, 0x08, 0x01, 0xFF];
    assert!(parse_frame_header(&fake_header, &layout).is_none());

    let (mut decoder, _) = open("flac-false-sync", &bytes);
    for target in [28_000u64, 33_333, 15_000, 45_123] {
        assert_eq!(decoder.seek(target).unwrap(), target);
        let mut out = [[0i16; 2]; 4];
        assert_eq!(decoder.read(&mut out).unwrap(), 4);
        assert_eq!(out[0][0], samples[target as usize] as i16);
    }

    // Verify find_frame_header directly skips false sync bytes.
    let fs = card("flac-find-header");
    put(&fs, "/song.flac", &bytes);
    let mut cursor = FileCursor::with_buffer(fs.open("/song.flac").unwrap(), Vec::new());
    let mut scratch = Vec::new();
    let mid = bytes.len() as u64 / 2;
    let found = find_frame_header(&mut cursor, mid, bytes.len() as u64, &layout, &mut scratch).unwrap();
    assert!(found.is_some());
}

#[test]
fn corrupt_non_monotonic_and_placeholder_seektable_recovers_cleanly() {
    let samples: Vec<i32> = (0..60_000).map(|idx| (idx % 25_000) - 12_500).collect();
    let base = encode_flac(
        &samples,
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
    // Filter rejects non-monotonic byte offsets and past-end offsets.
    let filtered = filter_seektable(
        vec![
            SeekPoint { sample: 0, offset: 0 },
            SeekPoint { sample: 2048, offset: 8000 },
            SeekPoint { sample: 4096, offset: 4000 },
            SeekPoint { sample: 6144, offset: 8000 },
            SeekPoint { sample: 8192, offset: 12_000 },
            SeekPoint { sample: 10_240, offset: 99_999 },
        ],
        20_000,
    );
    assert_eq!(
        filtered,
        vec![
            SeekPoint { sample: 0, offset: 0 },
            SeekPoint { sample: 2048, offset: 8000 },
            SeekPoint { sample: 8192, offset: 12_000 },
        ]
    );

    // Direct read_seektable drops placeholder even with non-zero samples.
    let mut raw_table = Vec::new();
    for &(sample, offset, count) in &[(0u64, 0u64, 512u16), (u64::MAX, 0, 512), (10_240, 17_777, 512)] {
        raw_table.extend(sample.to_be_bytes());
        raw_table.extend(offset.to_be_bytes());
        raw_table.extend(count.to_be_bytes());
    }
    let table_fs = card("flac-read-seektable");
    put(&table_fs, "/table.bin", &raw_table);
    let parsed_points =
        read_seektable(table_fs.open("/table.bin").unwrap().as_mut(), 0, raw_table.len() as u32).unwrap();
    assert_eq!(parsed_points, vec![SeekPoint { sample: 0, offset: 0 }, SeekPoint { sample: 10_240, offset: 17_777 }]);

    // Placeholder with non-zero samples and corrupt exact-target offset.
    let bad_table = replace_seektable_entries(
        &base,
        &[(u64::MAX, 0, 512), (0, 0, 512), (10_240, 17_777, 512), (20_480, 10_000, 512), (30_720, 99_999, 512)],
    );
    let (mut decoder, _) = open("flac-corrupt-seektable", &bad_table);
    for target in [10_240u64, 20_480, 30_720, 45_000, 5_000] {
        assert_eq!(decoder.seek(target).unwrap(), target, "target {target}");
        let mut out = [[0i16; 2]; 8];
        assert_eq!(decoder.read(&mut out).unwrap(), 8);
        for (idx, frame) in out.iter().enumerate() {
            let expected = samples[target as usize + idx] as i16;
            assert_eq!(*frame, [expected, expected], "sample at {}", target as usize + idx);
        }
    }
}

#[test]
fn non_invalid_data_io_error_propagates_during_seek() {
    let samples: Vec<i32> = (0..12_000).map(|idx| idx % 5000).collect();
    let bytes = encode_flac(
        &samples,
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 512,
            with_seektable: true,
            with_picture: false,
            comments: &[],
        },
    );
    let armed = Arc::new(AtomicBool::new(false));
    let fail_once = Arc::new(AtomicBool::new(true));
    let reads_after_arm = Arc::new(AtomicUsize::new(0));
    let file = Box::new(FailingFile {
        data: bytes,
        armed: Arc::clone(&armed),
        fail_once: Arc::clone(&fail_once),
        reads_after_arm: Arc::clone(&reads_after_arm),
    });
    let mut decoder = Flac::new();
    decoder.open(file).unwrap();
    armed.store(true, Ordering::Relaxed);
    let err = decoder.seek(4096).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(reads_after_arm.load(Ordering::Relaxed), 1);
}

#[test]
fn leading_id3v2_and_unknown_length_flac_probe_decode_and_seek() {
    let samples: Vec<i32> = (0..40_000).map(|idx| (idx % 16_000) - 8_000).collect();
    let raw_no_vc = encode_flac(
        &samples,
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
    // Prepend ID3v2 and zero STREAMINFO total_samples (unknown length).
    let mut zero_len = raw_no_vc.clone();
    zero_len[21] &= 0xF0;
    zero_len[22..26].fill(0);
    let mut with_id3 = make_id3v2_tag("From ID3");
    with_id3.extend_from_slice(&zero_len);

    let fs = card("flac-id3-unknown");
    put(&fs, "/id3.flac", &with_id3);
    let (format, tags) = probe(fs.open("/id3.flac").unwrap().as_mut()).unwrap();
    assert_eq!(format.frames, None);
    assert!(format.kbps > 0);
    assert_eq!(tags.title, "From ID3");

    let mut decoder = Flac::new();
    decoder.open(fs.open("/id3.flac").unwrap()).unwrap();
    assert_eq!(drain(&mut decoder).len(), 40_000);
    assert_eq!(decoder.seek(22_000).unwrap(), 22_000);
    let mut out = [[0i16; 2]; 4];
    assert_eq!(decoder.read(&mut out).unwrap(), 4);
    assert_eq!(out[0][0], samples[22_000] as i16);

    // Vorbis comment overrides leading ID3v2 title.
    let with_vc = encode_flac(
        &samples[..2048],
        &FlacSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            block_size: 512,
            with_seektable: false,
            with_picture: false,
            comments: &[("TITLE", "From Vorbis")],
        },
    );
    let mut both = make_id3v2_tag("From ID3");
    both.extend_from_slice(&with_vc);
    put(&fs, "/both.flac", &both);
    let (_, both_tags) = probe(fs.open("/both.flac").unwrap().as_mut()).unwrap();
    assert_eq!(both_tags.title, "From Vorbis");
}
