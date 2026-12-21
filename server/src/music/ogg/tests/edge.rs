use super::super::page::{OGG_MAGIC, PAGE_HEAD_BYTES, ogg_crc};
use super::super::*;
use super::{build_setup_packet, encode_ogg_sine, open, write_ogg_page};
use crate::failure::Failure;
use crate::music::tests::{card, drain, put};
use crate::platform::Fs;

pub(super) fn write_raw_page(
    out: &mut Vec<u8>,
    flags: u8,
    absgp: u64,
    serial: u32,
    seq: u32,
    lacing: &[u8],
    body: &[u8],
) {
    let mut head = [0u8; PAGE_HEAD_BYTES];
    head[..4].copy_from_slice(OGG_MAGIC);
    head[5] = flags;
    head[6..14].copy_from_slice(&absgp.to_le_bytes());
    head[14..18].copy_from_slice(&serial.to_le_bytes());
    head[18..22].copy_from_slice(&seq.to_le_bytes());
    head[26] = lacing.len() as u8;
    let crc = ogg_crc(ogg_crc(ogg_crc(0, &head), lacing), body);
    head[22..26].copy_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(lacing);
    out.extend_from_slice(body);
}

pub(super) fn make_ident_packet(rate: u32, channels: u8, nominal_bps: i32) -> Vec<u8> {
    let mut ident = b"\x01vorbis\0\0\0\0".to_vec();
    ident.push(channels);
    ident.extend_from_slice(&rate.to_le_bytes());
    ident.extend_from_slice(&0i32.to_le_bytes());
    ident.extend_from_slice(&nominal_bps.to_le_bytes());
    ident.extend_from_slice(&0i32.to_le_bytes());
    ident.push(0x88);
    ident.push(1);
    ident
}

struct MemFile(Vec<u8>);

impl FileRead for MemFile {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.0.len()).min(self.0.len());
        let take = buf.len().min(self.0.len() - start);
        buf[..take].copy_from_slice(&self.0[start..start + take]);
        Ok(take)
    }
}

/// Extracts audio packets from an encoded Ogg stream.
pub(super) fn extract_audio_packets(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut mem = MemFile(bytes.to_vec());
    let (serial, _, _) = read_bos_ident(&mut mem).unwrap();
    let cursor = FileCursor::with_buffer(Box::new(mem), Vec::new());
    let mut demux = OggDemux::new(cursor, serial);
    // Skip ident, comment, and setup packets.
    for _ in 0..3 {
        demux.next_packet().unwrap().unwrap();
    }
    let mut packets = Vec::new();
    while let Some(pkt) = demux.next_packet().unwrap() {
        packets.push(pkt.data);
    }
    packets
}

/// Repacks packets into straddled pages (>= 255 B each).
pub(super) fn build_straddled_ogg(
    rate: u32,
    total_frames: usize,
    extra_on_continued: usize,
) -> (Vec<u8>, u64, Vec<Vec<u8>>) {
    let base = encode_ogg_sine(rate, 1, &[440.0], total_frames, 96_000, &[]);
    let mut audio = extract_audio_packets(&base);
    // Pad packets past 255 bytes with 0xFF tail bytes.
    for pkt in &mut audio {
        if pkt.len() < 300 {
            pkt.resize(300, 0xFF);
        }
    }
    let serial = 0x1234_5678;
    let mut out = Vec::new();
    let mut seq = 0u32;
    let mut first_continued = 0u64;
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[make_ident_packet(rate, 1, 96_000)]);
    seq += 1;
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut out, 0x00, 0, serial, seq, &[comment, build_setup_packet(128)]);
    seq += 1;

    let mut emitted = 0usize;
    let mut idx = 0usize;
    let count = audio.len();
    while idx < count {
        // Page A holds two packets plus straddled start.
        let (mut lacing_a, mut body_a) = (Vec::new(), Vec::new());
        let first_batch = 2.min(count - idx);
        for _ in 0..first_batch {
            let pkt = &audio[idx];
            let mut left = pkt.len();
            while left >= 255 {
                lacing_a.push(255);
                left -= 255;
            }
            lacing_a.push(left as u8);
            body_a.extend_from_slice(pkt);
            if idx > 0 {
                emitted = (emitted + 128).min(total_frames);
            }
            idx += 1;
        }
        if idx >= count {
            write_raw_page(&mut out, 0x04, total_frames as u64, serial, seq, &lacing_a, &body_a);
            break;
        }
        // Straddle packet `idx` across page A and continued page B.
        let straddled = &audio[idx];
        lacing_a.push(255);
        body_a.extend_from_slice(&straddled[..255]);
        write_raw_page(&mut out, 0x00, emitted as u64, serial, seq, &lacing_a, &body_a);
        seq += 1;

        if first_continued == 0 {
            first_continued = out.len() as u64;
        }
        let (mut lacing_b, mut body_b) = (Vec::new(), Vec::new());
        let tail = &straddled[255..];
        lacing_b.push(tail.len() as u8);
        body_b.extend_from_slice(tail);
        emitted = (emitted + 128).min(total_frames);
        idx += 1;

        let more = extra_on_continued.min(count - idx);
        for _ in 0..more {
            let pkt = &audio[idx];
            let mut left = pkt.len();
            while left >= 255 {
                lacing_b.push(255);
                left -= 255;
            }
            lacing_b.push(left as u8);
            body_b.extend_from_slice(pkt);
            emitted = (emitted + 128).min(total_frames);
            idx += 1;
        }
        let is_last = idx >= count;
        let flags = 0x01 | if is_last { 0x04 } else { 0 };
        let absgp = if is_last { total_frames as u64 } else { emitted as u64 };
        write_raw_page(&mut out, flags, absgp, serial, seq, &lacing_b, &body_b);
        seq += 1;
    }
    (out, first_continued, audio)
}

#[test]
fn straddled_continued_pages_seek_without_packet_shift() {
    // Test both 1-ended and multi-ended continued pages.
    for extra in [0usize, 2usize] {
        let total_frames = 30_720;
        let (bytes, page_b_off, audio) = build_straddled_ogg(22_050, total_frames, extra);
        let (mut ref_dec, fmt) = open("ogg-straddle-ref", &bytes);
        assert_eq!(fmt.unwrap().frames, Some(total_frames as u64));
        let reference = drain(&mut ref_dec);
        assert_eq!(reference.len(), total_frames);

        if extra == 2 {
            // Directly verify reset_at skips continued 0xFF tail.
            let fs = card("ogg-reset-continued");
            put(&fs, "/s.ogg", &bytes);
            let cursor = FileCursor::with_buffer(fs.open("/s.ogg").unwrap(), Vec::new());
            let mut demux = OggDemux::new(cursor, 0x1234_5678);
            demux.reset_at(page_b_off, true);
            assert_eq!(demux.next_packet().unwrap().unwrap().data, audio[3]);
            assert_eq!(demux.next_packet().unwrap().unwrap().data, audio[4]);
        }

        let (mut dec, _) = open("ogg-straddle-seek", &bytes);
        for target in [14_000u64, 15_360, 22_000, 5_120, 28_000, 384] {
            assert_eq!(dec.seek(target).unwrap(), target);
            let mut out = [[0i16; 2]; 256];
            let got = dec.read(&mut out).unwrap();
            assert_eq!(got, 256);
            let max_diff = out
                .iter()
                .zip(&reference[target as usize..target as usize + 256])
                .map(|(left, right)| (i32::from(left[0]) - i32::from(right[0])).abs())
                .max()
                .unwrap();
            assert!(max_diff <= 2, "extra={extra} target={target} max_diff={max_diff}");
        }
    }
}

#[test]
fn trailing_bytes_after_eos_decode_to_clean_eof_and_seek() {
    let mut bytes = encode_ogg_sine(22_050, 1, &[440.0], 8_192, 64_000, &[("TITLE", "Clean End")]);
    // Append ID3v1-like trailing bytes and zeros after EOS page.
    bytes.extend_from_slice(b"TAGTrailingID3v1Garbage");
    bytes.resize(bytes.len() + 256, 0);

    let fs = card("ogg-trailing-eos");
    put(&fs, "/song.ogg", &bytes);
    let (format, tags) = probe(fs.open("/song.ogg").unwrap().as_mut()).unwrap();
    assert_eq!(format.frames, Some(8_192));
    assert_eq!(tags.title, "Clean End");

    let mut dec = Ogg::new();
    dec.open(fs.open("/song.ogg").unwrap()).unwrap();
    let full = drain(&mut dec);
    assert_eq!(full.len(), 8_192);

    // Seeking after EOS resets ended and decodes.
    assert_eq!(dec.seek(4_096).unwrap(), 4_096);
    let mut tail = [[0i16; 2]; 64];
    assert_eq!(dec.read(&mut tail).unwrap(), 64);
}

#[test]
fn large_comment_cover_art_over_256kib_probes_and_opens() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 4_096, 64_000, &[]);
    let audio = extract_audio_packets(&base);
    let serial = 0x2468_ACE0;

    // Build 320 KiB Vorbis comment across pages.
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend_from_slice(&3u32.to_le_bytes());
    comment.extend_from_slice(b"kgb");
    comment.extend_from_slice(&3u32.to_le_bytes());
    for entry in [b"TITLE=Big Cover".as_slice(), b"ARTIST=Gallery".as_slice()] {
        comment.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry);
    }
    let mut picture = b"METADATA_BLOCK_PICTURE=".to_vec();
    picture.resize(320 * 1024, b'Q');
    comment.extend_from_slice(&(picture.len() as u32).to_le_bytes());
    comment.extend_from_slice(&picture);
    comment.push(1);

    let setup = build_setup_packet(128);
    let mut out = Vec::new();
    let mut seq = 0u32;
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[make_ident_packet(22_050, 1, 64_000)]);
    seq += 1;

    // Split comment across pages and share last with setup.
    let mut offset = 0usize;
    let page_chunk = 16 * 255;
    while offset + page_chunk < comment.len() {
        let flags = u8::from(offset != 0);
        let lacing = [255u8; 16];
        write_raw_page(&mut out, flags, u64::MAX, serial, seq, &lacing, &comment[offset..offset + page_chunk]);
        offset += page_chunk;
        seq += 1;
    }
    let mut last_lacing = Vec::new();
    let mut last_body = Vec::new();
    let rem = &comment[offset..];
    let mut left = rem.len();
    while left >= 255 {
        last_lacing.push(255);
        left -= 255;
    }
    last_lacing.push(left as u8);
    last_body.extend_from_slice(rem);
    let mut setup_left = setup.len();
    while setup_left >= 255 {
        last_lacing.push(255);
        setup_left -= 255;
    }
    last_lacing.push(setup_left as u8);
    last_body.extend_from_slice(&setup);
    write_raw_page(&mut out, 0x01, 0, serial, seq, &last_lacing, &last_body);
    seq += 1;

    write_ogg_page(&mut out, 0x04, 4_096, serial, seq, &audio);

    let fs = card("ogg-large-cover");
    put(&fs, "/cover.ogg", &out);
    let (format, tags) = probe(fs.open("/cover.ogg").unwrap().as_mut()).unwrap();
    assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Big Cover", "Gallery"));
    assert_eq!(format.frames, Some(4_096));

    let mut dec = Ogg::new();
    dec.open(fs.open("/cover.ogg").unwrap()).unwrap();
    assert_eq!(drain(&mut dec).len(), 4_096);
    assert_eq!(dec.seek(2_048).unwrap(), 2_048);
    let mut buf = [[0i16; 2]; 32];
    assert_eq!(dec.read(&mut buf).unwrap(), 32);
}

#[test]
fn probe_rejects_bad_bos_or_comment_crc_and_ignores_sentinel_tail_absgp() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 2_048, 64_000, &[("TITLE", "Check")]);
    let fs = card("ogg-crc-and-tail");

    // Corrupt BOS CRC-32.
    let mut bad_bos = base.clone();
    bad_bos[23] ^= 0xFF;
    put(&fs, "/bad_bos.ogg", &bad_bos);
    let err_bos = probe(fs.open("/bad_bos.ogg").unwrap().as_mut()).unwrap_err();
    assert_eq!(Failure::carried(&err_bos), Some(Failure::SongDamaged));

    // Corrupt comment page CRC-32 (page 1 starts right after BOS).
    let bos_end = PAGE_HEAD_BYTES + usize::from(base[26]) + usize::from(base[PAGE_HEAD_BYTES]);
    let mut bad_comment = base.clone();
    bad_comment[bos_end + 23] ^= 0xFF;
    put(&fs, "/bad_comment.ogg", &bad_comment);
    let err_comment = probe(fs.open("/bad_comment.ogg").unwrap().as_mut()).unwrap_err();
    assert_eq!(Failure::carried(&err_comment), Some(Failure::SongDamaged));

    // Append continuation page with sentinel absgp after EOS.
    let mut sentinel_tail = base;
    let serial = u32::from_le_bytes(sentinel_tail[14..18].try_into().unwrap());
    write_raw_page(&mut sentinel_tail, 0x00, u64::MAX, serial, 99, &[255], &[0u8; 255]);
    put(&fs, "/sentinel.ogg", &sentinel_tail);
    let (format, _) = probe(fs.open("/sentinel.ogg").unwrap().as_mut()).unwrap();
    assert_eq!(format.frames, Some(2_048));
}

#[test]
fn streaming_ogg_extracts_all_tags_after_300kib_embedded_picture() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 4_096, 64_000, &[]);
    let audio = extract_audio_packets(&base);
    let serial = 0x3579_BDF1;

    // Place 320 KiB embedded art before all five text tags.
    let mut picture = b"METADATA_BLOCK_PICTURE=".to_vec();
    picture.resize(320 * 1024, b'B');
    let huge_title = format!("TITLE={}", "z".repeat(5 * 1024));
    let entries: [&[u8]; 7] = [
        &picture,
        huge_title.as_bytes(),
        b"TITLE=Beacon Light",
        b"ARTIST=Lantern Crew",
        b"ALBUM=North Sea",
        b"TRACKNUMBER=04/12",
        b"DISCNUMBER=2/3",
    ];
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend_from_slice(&3u32.to_le_bytes());
    comment.extend_from_slice(b"kgb");
    comment.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        comment.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry);
    }
    comment.push(1);

    let setup = build_setup_packet(128);
    let mut out = Vec::new();
    let mut seq = 0u32;
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[make_ident_packet(22_050, 1, 64_000)]);
    seq += 1;

    let mut offset = 0usize;
    let page_chunk = 16 * 255;
    while offset + page_chunk < comment.len() {
        let flags = u8::from(offset != 0);
        write_raw_page(&mut out, flags, u64::MAX, serial, seq, &[255u8; 16], &comment[offset..offset + page_chunk]);
        offset += page_chunk;
        seq += 1;
    }
    let mut last_lacing = Vec::new();
    let mut last_body = Vec::new();
    let rem = &comment[offset..];
    let mut left = rem.len();
    while left >= 255 {
        last_lacing.push(255);
        left -= 255;
    }
    last_lacing.push(left as u8);
    last_body.extend_from_slice(rem);
    let mut setup_left = setup.len();
    while setup_left >= 255 {
        last_lacing.push(255);
        setup_left -= 255;
    }
    last_lacing.push(setup_left as u8);
    last_body.extend_from_slice(&setup);
    write_raw_page(&mut out, 0x01, 0, serial, seq, &last_lacing, &last_body);
    seq += 1;
    write_ogg_page(&mut out, 0x04, 4_096, serial, seq, &audio);

    let fs = card("ogg-tags-after-picture");
    put(&fs, "/art-first.ogg", &out);
    let (format, tags) = probe(fs.open("/art-first.ogg").unwrap().as_mut()).unwrap();
    assert_eq!(format.frames, Some(4_096));
    assert_eq!(
        (tags.title.as_str(), tags.artist.as_str(), tags.album.as_str(), tags.track, tags.disc),
        ("Beacon Light", "Lantern Crew", "North Sea", Some(4), Some(2))
    );
}

#[test]
fn probe_rejects_corrupt_trailing_comment_page_crc_after_all_tags_found() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 2_048, 64_000, &[]);
    let audio = extract_audio_packets(&base);
    let serial = 0x55AA_1234;

    // Put all five tags first, then a large trailing field.
    let mut filler = b"CUSTOM=".to_vec();
    filler.resize(8 * 1024, b'Z');
    let entries: [&[u8]; 6] =
        [b"TITLE=Full Tags", b"ARTIST=Harbour Band", b"ALBUM=Still Water", b"TRACKNUMBER=1", b"DISCNUMBER=1", &filler];
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend_from_slice(&3u32.to_le_bytes());
    comment.extend_from_slice(b"kgb");
    comment.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for entry in entries {
        comment.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry);
    }
    comment.push(1);

    let mut out = Vec::new();
    let mut seq = 0u32;
    write_ogg_page(&mut out, 0x02, 0, serial, seq, &[make_ident_packet(22_050, 1, 64_000)]);
    seq += 1;

    // Split comments across two pages and corrupt the second CRC.
    let first_chunk = 16 * 255;
    write_raw_page(&mut out, 0x00, u64::MAX, serial, seq, &[255u8; 16], &comment[..first_chunk]);
    seq += 1;
    let second_page_at = out.len();
    let rem = &comment[first_chunk..];
    let mut lacing = Vec::new();
    let mut left = rem.len();
    while left >= 255 {
        lacing.push(255u8);
        left -= 255;
    }
    lacing.push(left as u8);
    write_raw_page(&mut out, 0x01, 0, serial, seq, &lacing, rem);
    seq += 1;
    write_ogg_page(&mut out, 0x00, 0, serial, seq, &[build_setup_packet(128)]);
    seq += 1;
    write_ogg_page(&mut out, 0x04, 2_048, serial, seq, &audio);

    out[second_page_at + 23] ^= 0xFF;

    let fs = card("ogg-trailing-bad-crc");
    put(&fs, "/bad-tail.ogg", &out);
    let err = probe(fs.open("/bad-tail.ogg").unwrap().as_mut()).unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));
}
