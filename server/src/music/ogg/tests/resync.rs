use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::page::{OGG_MAGIC, PAGE_HEAD_BYTES, ogg_crc};
use super::super::*;
use super::edge::{build_straddled_ogg, extract_audio_packets, make_ident_packet, write_raw_page};
use super::{build_setup_packet, encode_ogg_sine, open, write_ogg_page};
use crate::failure::Failure;
use crate::music::tests::{card, drain, measure, put};
use crate::platform::Fs;

/// Byte offsets `(start, end)` of every Ogg page in `bytes`.
pub(super) fn page_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut at = 0usize;
    while at + PAGE_HEAD_BYTES <= bytes.len() && &bytes[at..at + 4] == OGG_MAGIC {
        let segs = usize::from(bytes[at + 26]);
        let body_at = at + PAGE_HEAD_BYTES + segs;
        let body_len: usize = bytes[at + PAGE_HEAD_BYTES..body_at].iter().map(|&seg| usize::from(seg)).sum();
        let end = body_at + body_len;
        spans.push((at, end));
        at = end;
    }
    spans
}

pub(super) fn drain_checked(decoder: &mut Ogg) -> io::Result<Vec<Frame>> {
    let mut out = Vec::new();
    let mut chunk = [[0i16; 2]; 512];
    loop {
        let got = decoder.read(&mut chunk)?;
        if got == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&chunk[..got]);
    }
}

#[test]
fn corrupted_mid_stream_page_crcs_and_garbage_resync_and_decode_tone() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 24_576, 64_000, &[]);
    let spans = page_spans(&base);
    assert!(spans.len() > 20, "expected many audio pages, got {}", spans.len());

    // Single and multiple mid-stream CRC corruptions recover cleanly.
    for bad_pages in [&[4usize][..], &[4, 10, 16][..]] {
        let mut damaged_crc = base.clone();
        for &idx in bad_pages {
            let (start, _) = spans[idx];
            damaged_crc[start + 23] ^= 0xFF;
        }
        let (mut dec, fmt) = open(&format!("ogg-resync-crc-{}", bad_pages.len()), &damaged_crc);
        assert!(fmt.is_ok());
        let frames = drain(&mut dec);
        assert!(frames.len() > 16_000, "decoded {} frames", frames.len());
        let (hz, rms) = measure(&frames, 22_050);
        assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
        assert!(rms > 2000.0, "RMS {rms} too quiet");
    }

    // Inserted mid-stream garbage with fake sync markers resyncs cleanly.
    let (split_at, _) = spans[6];
    let mut with_garbage = Vec::with_capacity(base.len() + 4096);
    with_garbage.extend_from_slice(&base[..split_at]);
    let mut junk = vec![0xAAu8; 4096];
    junk[500..504].copy_from_slice(OGG_MAGIC);
    junk[2000..2004].copy_from_slice(OGG_MAGIC);
    with_garbage.extend_from_slice(&junk);
    with_garbage.extend_from_slice(&base[split_at..]);

    let (mut dec, fmt) = open("ogg-resync-garbage", &with_garbage);
    assert!(fmt.is_ok());
    let frames = drain(&mut dec);
    assert!(frames.len() > 20_000, "decoded {} frames after garbage", frames.len());
    let (hz, rms) = measure(&frames, 22_050);
    assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
    assert!(rms > 2000.0, "RMS {rms} too quiet");
}

#[test]
fn unexpected_non_continued_lacing_mid_stream_recovers_subsequent_audio() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 12_288, 64_000, &[]);
    let spans = page_spans(&base);
    let serial = u32::from_le_bytes(base[14..18].try_into().unwrap());
    let (split_at, _) = spans[4];

    // Insert a valid page leaving an unfinished 255-byte packet.
    let mut patched = Vec::with_capacity(base.len() + 300);
    patched.extend_from_slice(&base[..split_at]);
    let mut head = [0u8; PAGE_HEAD_BYTES];
    head[..4].copy_from_slice(OGG_MAGIC);
    head[6..14].copy_from_slice(&u64::MAX.to_le_bytes());
    head[14..18].copy_from_slice(&serial.to_le_bytes());
    head[18..22].copy_from_slice(&999u32.to_le_bytes());
    head[26] = 1;
    let lacing = [255u8];
    let body = [0x5Au8; 255];
    let crc = ogg_crc(ogg_crc(ogg_crc(0, &head), &lacing), &body);
    head[22..26].copy_from_slice(&crc.to_le_bytes());
    patched.extend_from_slice(&head);
    patched.extend_from_slice(&lacing);
    patched.extend_from_slice(&body);
    patched.extend_from_slice(&base[split_at..]);

    let (mut dec, fmt) = open("ogg-resync-lacing", &patched);
    assert!(fmt.is_ok());
    let frames = drain(&mut dec);
    assert!(frames.len() > 8_000, "decoded {} frames after lacing break", frames.len());
}

#[test]
fn exceeding_bad_page_or_skip_byte_budget_and_bad_headers_return_damaged() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 12_288, 64_000, &[]);
    let spans = page_spans(&base);
    let (split_at, _) = spans[3];
    let sample_page = &base[spans[3].0..spans[3].1];

    // 51 consecutive corrupt pages exceed BAD_PAGES_MAX and fail.
    let mut too_many_bad = Vec::new();
    too_many_bad.extend_from_slice(&base[..split_at]);
    for _ in 0..51 {
        let mut bad = sample_page.to_vec();
        bad[23] ^= 0xFF;
        too_many_bad.extend_from_slice(&bad);
    }
    too_many_bad.extend_from_slice(&base[split_at..]);
    let (mut dec, fmt) = open("ogg-resync-too-many-pages", &too_many_bad);
    assert!(fmt.is_ok());
    let err = drain_checked(&mut dec).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));

    // Over 256 KiB of mid-stream garbage exceeds skip budget.
    let mut huge_garbage = Vec::with_capacity(base.len() + 260 * 1024);
    huge_garbage.extend_from_slice(&base[..split_at]);
    huge_garbage.resize(huge_garbage.len() + 260 * 1024, 0xCC);
    huge_garbage.extend_from_slice(&base[split_at..]);
    let (mut dec, fmt) = open("ogg-resync-huge-garbage", &huge_garbage);
    assert!(fmt.is_ok());
    let err = drain_checked(&mut dec).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));

    // Header corruption stays strictly rejected during open.
    let mut bad_setup = Vec::new();
    let serial = 0x1122_3344;
    let mut ident = b"\x01vorbis\0\0\0\0\x01".to_vec();
    ident.extend_from_slice(&22_050u32.to_le_bytes());
    ident.extend_from_slice(&[0u8; 12]);
    ident.extend_from_slice(&[0x88, 1]);
    write_ogg_page(&mut bad_setup, 0x02, 0, serial, 0, &[ident]);
    let comment_at = bad_setup.len();
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut bad_setup, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
    bad_setup[comment_at + 23] ^= 0xFF;
    let fs = card("ogg-resync-strict-header");
    put(&fs, "/bad_head.ogg", &bad_setup);
    let err = Ogg::new().open(fs.open("/bad_head.ogg").unwrap()).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));
}

#[test]
fn corrupted_page_before_continued_page_drops_broken_packet_tail() {
    let (mut bytes, page_b_off, _) = build_straddled_ogg(22_050, 16_384, 2);
    let spans = page_spans(&bytes);
    let page_b_idx = spans.iter().position(|&(start, _)| start == page_b_off as usize).expect("continued page");
    assert_ne!(bytes[spans[page_b_idx].0 + 5] & 0x01, 0, "expected continued flag");
    assert!(page_b_idx >= 3, "expected straddled page A before page B");

    // Corrupt straddled page A before continued page B.
    let (page_a_start, _) = spans[page_b_idx - 1];
    bytes[page_a_start + 23] ^= 0xFF;

    let (mut dec, fmt) = open("ogg-resync-continued-tail", &bytes);
    assert!(fmt.is_ok());
    let frames = drain_checked(&mut dec).expect("broken continued tail must be skipped");
    assert!(frames.len() > 10_000, "decoded {} frames", frames.len());
    let (hz, rms) = measure(&frames, 22_050);
    assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
    assert!(rms > 2000.0, "RMS {rms} too quiet");
}

#[test]
fn resync_resets_vorbis_overlap_window_and_stale_absgp_exactly() {
    // Six 4-packet pages totaling 2944 frames.
    let base = encode_ogg_sine(22_050, 1, &[440.0], 2_944, 64_000, &[]);
    let (mut ref_dec, _) = open("ogg-resync-exact-ref", &base);
    let reference = drain_checked(&mut ref_dec).unwrap();
    assert_eq!(reference.len(), 2_944);

    // Corrupt page 4: drops 512 frames plus 128 priming frames.
    let spans = page_spans(&base);
    assert_eq!(spans.len(), 8);
    let mut damaged_mid = base.clone();
    damaged_mid[spans[4].0 + 23] ^= 0xFF;
    let (mut dec, fmt) = open("ogg-resync-exact-pwr", &damaged_mid);
    assert!(fmt.is_ok());
    let frames = drain_checked(&mut dec).unwrap();
    assert_eq!(frames.len(), 2_304, "fresh Vorbis window primes packet 0 of page 5");
    let max_diff = frames[896..1_024]
        .iter()
        .zip(&reference[1_536..1_664])
        .map(|(left, right)| (i32::from(left[0]) - i32::from(right[0])).abs())
        .max()
        .unwrap();
    assert!(max_diff <= 2, "post-resync PCM mismatch after window reset: {max_diff}");

    // Spliced EOS with smaller absgp ignores stale cur_absgp.
    let audio = extract_audio_packets(&base);
    let serial = 0x7788_99AA;
    let mut spliced = Vec::new();
    write_ogg_page(&mut spliced, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut spliced, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
    write_ogg_page(&mut spliced, 0x00, 5_000, serial, 2, &audio[0..4]);
    let bad_at = spliced.len();
    write_ogg_page(&mut spliced, 0x00, 5_512, serial, 3, &audio[4..8]);
    spliced[bad_at + 23] ^= 0xFF;
    write_ogg_page(&mut spliced, 0x04, 512, serial, 4, &audio[8..12]);

    let (mut dec, fmt) = open("ogg-resync-stale-absgp", &spliced);
    assert!(fmt.is_ok());
    let frames = drain_checked(&mut dec).unwrap();
    assert_eq!(frames.len(), 768, "EOS page must keep all 384 post-prime frames");
}

struct FlakyPageFile {
    data: Vec<u8>,
    target_page: u64,
    seen: bool,
    corrupted: Arc<AtomicBool>,
}

impl FileRead for FlakyPageFile {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.data.len()).min(self.data.len());
        let take = buf.len().min(self.data.len() - start);
        buf[..take].copy_from_slice(&self.data[start..start + take]);
        let end = offset.saturating_add(take as u64);
        if offset == self.target_page && self.seen && take > 23 {
            buf[23] ^= 0xFF;
            self.corrupted.store(true, Ordering::Relaxed);
        } else if offset <= self.target_page && self.target_page < end {
            self.seen = true;
        }
        Ok(take)
    }
}

/// Builds a ~300 KiB 440 Hz Ogg stream.
fn build_large_seek_ogg(total_frames: usize) -> Vec<u8> {
    let base = encode_ogg_sine(22_050, 1, &[440.0], total_frames, 64_000, &[]);
    let mut audio = extract_audio_packets(&base);
    for pkt in &mut audio {
        if pkt.len() < 1_600 {
            pkt.resize(1_600, 0xFF);
        }
    }
    let serial = 0x2468_1357;
    let (mut out, mut seq, mut emitted) = (Vec::new(), 0u32, 0usize);
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[make_ident_packet(22_050, 1, 64_000)]);
    seq += 1;
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut out, 0x00, 0, serial, seq, &[comment, build_setup_packet(128)]);
    seq += 1;
    let count = audio.len();
    let mut batch = Vec::with_capacity(4);
    for (idx, pkt) in audio.into_iter().enumerate() {
        batch.push(pkt);
        if idx > 0 {
            emitted = (emitted + 128).min(total_frames);
        }
        let is_last = idx + 1 == count;
        if batch.len() == 4 || is_last {
            let flags = if is_last { 0x04 } else { 0x00 };
            let absgp = if is_last { total_frames as u64 } else { emitted as u64 };
            write_ogg_page(&mut out, flags, absgp, serial, seq, &batch);
            batch.clear();
            seq += 1;
        }
    }
    out
}

#[test]
fn seek_to_consumes_resync_flag_and_resets_window_and_absgp() {
    let total_frames = 24_576;
    let large = build_large_seek_ogg(total_frames);
    let spans = page_spans(&large);
    let first_audio = spans[2].0 as u64;
    let mid = first_audio + (large.len() as u64 - first_audio) / 2;
    let target_idx = spans.iter().position(|&(start, _)| start as u64 >= mid).expect("mid page");
    let target_off = spans[target_idx].0 as u64;
    let target_gp = u64::from_le_bytes(large[spans[target_idx].0 + 6..spans[target_idx].0 + 14].try_into().unwrap());

    // Corrupt best_pos during warm-up so seek_to resyncs.
    let corrupted = Arc::new(AtomicBool::new(false));
    let flaky =
        FlakyPageFile { data: large.clone(), target_page: target_off, seen: false, corrupted: Arc::clone(&corrupted) };
    let mut dec = Ogg::new();
    dec.open(Box::new(flaky)).unwrap();
    assert_eq!(dec.seek(target_gp).unwrap(), target_gp);
    assert!(corrupted.load(Ordering::Relaxed), "warm-up read must trigger resync");
    let state = dec.state.as_mut().unwrap();
    assert!(!state.demux.take_resynced(), "seek_to must consume resynced flag");
    assert_eq!(state.cur_absgp, None, "seek_to must not stamp stale best_gp");
    let frames = drain_checked(&mut dec).unwrap();
    assert_eq!(frames.len(), total_frames - target_gp as usize - 128, "next packet must not double-prime");
    let (hz, rms) = measure(&frames, 22_050);
    assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
    assert!(rms > 2000.0, "RMS {rms} too quiet");

    // Damaged page after best_pos recovers cleanly on seek.
    let mut after_bad = large;
    after_bad[spans[target_idx + 1].0 + 23] ^= 0xFF;
    let (mut dec_after, fmt) = open("ogg-seek-damaged-after", &after_bad);
    assert!(fmt.is_ok());
    assert_eq!(dec_after.seek(target_gp + 128).unwrap(), target_gp + 128);
    assert!(!dec_after.state.as_mut().unwrap().demux.take_resynced());
    let tail = drain_checked(&mut dec_after).unwrap();
    assert!(tail.len() > 8_000, "decoded {} frames after seek resync", tail.len());
    let (tail_hz, tail_rms) = measure(&tail, 22_050);
    assert!((tail_hz - 440.0).abs() < 30.0, "pitch {tail_hz} Hz");
    assert!(tail_rms > 2000.0, "RMS {tail_rms} too quiet");
}

#[test]
fn orphan_continued_page_recovers_in_resync_and_fails_in_strict() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 12_288, 64_000, &[]);
    let audio = extract_audio_packets(&base);
    let serial = 0x3344_5566;
    let mut stream = Vec::new();
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut stream, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    write_ogg_page(&mut stream, 0x00, 0, serial, 1, &[comment.clone(), build_setup_packet(128)]);
    write_ogg_page(&mut stream, 0x00, 384, serial, 2, &audio[0..4]);

    // Valid-CRC orphan continued page carrying broken tail and audio.
    let mut orphan_lacing = vec![255u8, 45u8];
    let mut orphan_body = vec![0xEEu8; 300];
    for pkt in &audio[4..8] {
        let mut left = pkt.len();
        while left >= 255 {
            orphan_lacing.push(255);
            left -= 255;
        }
        orphan_lacing.push(left as u8);
        orphan_body.extend_from_slice(pkt);
    }
    write_raw_page(&mut stream, 0x01, 896, serial, 3, &orphan_lacing, &orphan_body);
    let mut seq = 4u32;
    let mut emitted = 896u64;
    let mut idx = 8usize;
    while idx < audio.len() {
        let end = (idx + 4).min(audio.len());
        let is_last = end == audio.len();
        emitted = (emitted + 128 * (end - idx) as u64).min(12_288);
        let flags = if is_last { 0x04 } else { 0x00 };
        write_ogg_page(&mut stream, flags, emitted, serial, seq, &audio[idx..end]);
        seq += 1;
        idx = end;
    }

    // Strict demux rejects orphan continuation page as damaged.
    let fs = card("ogg-orphan-continued");
    put(&fs, "/orphan.ogg", &stream);
    let cursor = FileCursor::with_buffer(fs.open("/orphan.ogg").unwrap(), Vec::new());
    let mut strict = OggDemux::new(cursor, serial);
    for _ in 0..7 {
        strict.next_packet().unwrap().unwrap();
    }
    let err = strict.next_packet().err().expect("strict demux must reject orphan continued page");
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));

    // Resync demux skips broken tail and yields next packet.
    let cursor = FileCursor::with_buffer(fs.open("/orphan.ogg").unwrap(), Vec::new());
    let mut resync = OggDemux::new(cursor, serial);
    for _ in 0..3 {
        resync.next_packet().unwrap().unwrap();
    }
    resync.allow_resync();
    for _ in 0..4 {
        resync.next_packet().unwrap().unwrap();
    }
    assert!(!resync.take_resynced());
    let recovered = resync.next_packet().unwrap().unwrap();
    assert!(resync.take_resynced(), "orphan continued page must flag resync");
    assert_eq!(recovered.data, audio[4]);

    // Full decoder plays subsequent 440 Hz tone cleanly.
    let (mut dec, fmt) = open("ogg-orphan-play", &stream);
    assert!(fmt.is_ok());
    let frames = drain_checked(&mut dec).unwrap();
    assert!(frames.len() > 10_000, "decoded {} frames after orphan page", frames.len());
    let (hz, rms) = measure(&frames, 22_050);
    assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
    assert!(rms > 2000.0, "RMS {rms} too quiet");

    // Orphan continued header page stays strictly rejected during open.
    let mut bad_head = Vec::new();
    write_ogg_page(&mut bad_head, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    write_ogg_page(&mut bad_head, 0x01, 0, serial, 1, &[comment.clone(), build_setup_packet(128)]);
    put(&fs, "/orphan_head.ogg", &bad_head);
    let head_err = Ogg::new().open(fs.open("/orphan_head.ogg").unwrap()).unwrap_err();
    assert_eq!(Failure::carried(&head_err), Some(Failure::SongDamaged));

    // 51 orphan continued pages exceed BAD_PAGES_MAX and fail.
    let mut many_orphans = Vec::new();
    write_ogg_page(&mut many_orphans, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    write_ogg_page(&mut many_orphans, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
    for page_seq in 2u32..53 {
        write_raw_page(&mut many_orphans, 0x01, 0, serial, page_seq, &[45], &[0xEE; 45]);
    }
    let (mut dec_over, fmt) = open("ogg-orphan-limit", &many_orphans);
    assert!(fmt.is_ok());
    let over_err = drain_checked(&mut dec_over).unwrap_err();
    assert_eq!(Failure::carried(&over_err), Some(Failure::SongDamaged));
}

#[test]
fn corrupt_vorbis_audio_packets_skip_within_budget_and_fail_past_limit() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 10_240, 64_000, &[]);
    let audio = extract_audio_packets(&base);
    let serial = 0x5566_7788;
    let bad_pkt = vec![0xFFu8; 32];

    let build_with_packets = |packets: &[Vec<u8>]| {
        let mut out = Vec::new();
        let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
        write_ogg_page(&mut out, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
        write_ogg_page(&mut out, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
        let last_seq = packets.len().div_ceil(4) as u32 + 1;
        let mut gp = 0u64;
        for (seq, chunk) in (2u32..).zip(packets.chunks(4)) {
            gp += 512;
            let flags = if seq == last_seq { 0x04 } else { 0x00 };
            write_ogg_page(&mut out, flags, gp, serial, seq, chunk);
        }
        out
    };

    // Single corrupt packet resets window and decodes subsequent audio.
    let mut one_bad = audio[0..4].to_vec();
    one_bad.push(bad_pkt.clone());
    one_bad.extend_from_slice(&audio[4..]);
    let (mut dec, fmt) = open("ogg-bad-pkt-one", &build_with_packets(&one_bad));
    assert!(fmt.is_ok());
    let frames = drain_checked(&mut dec).unwrap();
    assert_eq!(frames.len(), 10_112, "bad packet must reset Vorbis window and re-prime");
    let (hz, rms) = measure(&frames, 22_050);
    assert!((hz - 440.0).abs() < 30.0, "pitch {hz} Hz");
    assert!(rms > 2000.0, "RMS {rms} too quiet");

    // Corrupt packet clears stale cur_absgp before smaller-absgp EOS.
    let mut spliced_bad = Vec::new();
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut spliced_bad, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    write_ogg_page(&mut spliced_bad, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
    write_ogg_page(&mut spliced_bad, 0x00, 5_000, serial, 2, &audio[0..4]);
    let eos_pkts = vec![bad_pkt.clone(), audio[4].clone(), audio[5].clone(), audio[6].clone()];
    write_ogg_page(&mut spliced_bad, 0x04, 512, serial, 3, &eos_pkts);
    let (mut dec_eos, fmt) = open("ogg-bad-pkt-absgp", &spliced_bad);
    assert!(fmt.is_ok());
    let eos_frames = drain_checked(&mut dec_eos).unwrap();
    assert_eq!(eos_frames.len(), 640, "bad packet must clear stale cur_absgp");

    // 64 bad packets reset on a valid packet.
    let mut at_limit = audio[0..4].to_vec();
    at_limit.extend(std::iter::repeat_n(bad_pkt.clone(), 64));
    at_limit.push(audio[4].clone());
    at_limit.extend(std::iter::repeat_n(bad_pkt.clone(), 10));
    at_limit.extend_from_slice(&audio[5..]);
    let (mut dec_ok, fmt) = open("ogg-bad-pkt-64", &build_with_packets(&at_limit));
    assert!(fmt.is_ok());
    let frames_ok = drain_checked(&mut dec_ok).unwrap();
    assert!(frames_ok.len() > 8_000, "decoded {} frames after 64 bad packets", frames_ok.len());

    // 65 consecutive corrupt audio packets exceed budget and fail.
    let mut over_limit = audio[0..4].to_vec();
    over_limit.extend(std::iter::repeat_n(bad_pkt, 65));
    over_limit.extend_from_slice(&audio[4..]);
    let (mut dec_err, fmt) = open("ogg-bad-pkt-65", &build_with_packets(&over_limit));
    assert!(fmt.is_ok());
    let err = drain_checked(&mut dec_err).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));
}
