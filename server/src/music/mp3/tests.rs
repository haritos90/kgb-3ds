mod bounds;
mod probe;

use audio2mp3_core::{Bitrate, EncoderConfig, Mp3Encoder};

use super::*;
use crate::failure::Failure;
use crate::music::tests::{Counting, PEAK, card, drain, measure, mp3, put, tone};
use crate::platform::Fs;

const RATE: u32 = 44100;
/// Frames of sound in one MPEG-1 Layer III frame.
const FRAME_SAMPLES: u64 = 1152;

fn open(name: &str, bytes: &[u8]) -> (Mp3, io::Result<Format>) {
    let fs = card(name);
    put(&fs, "/song.mp3", bytes);
    let mut decoder = Mp3::new();
    let format = decoder.open(fs.open("/song.mp3").unwrap());
    (decoder, format)
}

/// Encodes PCM at an explicit bitrate without Info frame.
fn mp3_kbps(samples: &[i16], rate: u32, channels: u8, kbps: u16) -> Vec<u8> {
    let bitrate = Bitrate::from_kbps(kbps).unwrap();
    let mut encoder = Mp3Encoder::new(EncoderConfig { sample_rate: rate, channels, bitrate }).unwrap();
    let mut out = Vec::new();
    encoder.encode(samples, &mut out).unwrap();
    encoder.flush(&mut out).unwrap();
    out
}

fn id3_v3(frames: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, data) in frames {
        body.extend(*id);
        body.extend((data.len() as u32).to_be_bytes());
        body.extend([0, 0]);
        body.extend(*data);
    }
    let len = body.len() as u32;
    let safe = [(len >> 21) as u8 & 0x7F, (len >> 14) as u8 & 0x7F, (len >> 7) as u8 & 0x7F, len as u8 & 0x7F];
    let mut out = vec![b'I', b'D', b'3', 3, 0, 0];
    out.extend(safe);
    out.extend(body);
    out
}

fn text_frame(text: &str) -> Vec<u8> {
    let mut out = vec![0];
    out.extend(text.as_bytes());
    out
}

/// Empty 417-byte stereo 128 kbps 44.1 kHz frame.
fn empty_stereo_frame() -> Vec<u8> {
    let mut frame = vec![0u8; 417];
    // MPEG-1 Layer III stereo 128 kbps 44.1 kHz header.
    frame[0..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    frame
}

fn build_xing_frame(frames: u32, bytes: u32, toc: &[u8; 100], lame: Option<(u16, u16)>) -> Vec<u8> {
    let mut frame = empty_stereo_frame();
    let mut pos = 36;
    frame[pos..pos + 4].copy_from_slice(b"Xing");
    pos += 4;
    frame[pos..pos + 4].copy_from_slice(&0x07u32.to_be_bytes());
    pos += 4;
    frame[pos..pos + 4].copy_from_slice(&frames.to_be_bytes());
    pos += 4;
    frame[pos..pos + 4].copy_from_slice(&bytes.to_be_bytes());
    pos += 4;
    frame[pos..pos + 100].copy_from_slice(toc);
    pos += 100;
    if let Some((delay, padding)) = lame {
        frame[pos..pos + 9].copy_from_slice(b"LAME3.100");
        let packed = (u32::from(delay) << 12) | u32::from(padding);
        let bytes = packed.to_be_bytes();
        frame[pos + 21..pos + 24].copy_from_slice(&bytes[1..]);
    }
    frame
}

fn build_vbri_frame(frames: u32, bytes: u32, entry_frames: u16, deltas: &[u16]) -> Vec<u8> {
    let mut frame = empty_stereo_frame();
    let mut pos = 36;
    frame[pos..pos + 4].copy_from_slice(b"VBRI");
    pos += 4;
    frame[pos..pos + 2].copy_from_slice(&1u16.to_be_bytes());
    pos += 2;
    frame[pos..pos + 2].copy_from_slice(&0u16.to_be_bytes());
    pos += 2;
    frame[pos..pos + 2].copy_from_slice(&50u16.to_be_bytes());
    pos += 2;
    frame[pos..pos + 4].copy_from_slice(&bytes.to_be_bytes());
    pos += 4;
    frame[pos..pos + 4].copy_from_slice(&frames.to_be_bytes());
    pos += 4;
    frame[pos..pos + 2].copy_from_slice(&(deltas.len() as u16).to_be_bytes());
    pos += 2;
    frame[pos..pos + 2].copy_from_slice(&1u16.to_be_bytes());
    pos += 2;
    frame[pos..pos + 2].copy_from_slice(&2u16.to_be_bytes());
    pos += 2;
    frame[pos..pos + 2].copy_from_slice(&entry_frames.to_be_bytes());
    pos += 2;
    for &delta in deltas {
        frame[pos..pos + 2].copy_from_slice(&delta.to_be_bytes());
        pos += 2;
    }
    frame
}

fn apev2_tag(items_len: usize, with_header: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let tag_size = (items_len + 32) as u32;
    if with_header {
        let mut head = [0u8; 32];
        head[..8].copy_from_slice(b"APETAGEX");
        head[8..12].copy_from_slice(&2000u32.to_le_bytes());
        head[12..16].copy_from_slice(&tag_size.to_le_bytes());
        head[23] = 0xA0;
        out.extend(head);
    }
    out.extend(vec![0x5A; items_len]);
    let mut footer = [0u8; 32];
    footer[..8].copy_from_slice(b"APETAGEX");
    footer[8..12].copy_from_slice(&2000u32.to_le_bytes());
    footer[12..16].copy_from_slice(&tag_size.to_le_bytes());
    if with_header {
        footer[23] = 0x80;
    }
    out.extend(footer);
    out
}

/// Pitch within 1%, loudness within 10%.
fn sounds_like_the_tone(frames: &[Frame], hz: f64) {
    let (found, rms) = measure(frames, RATE);
    let expected = PEAK / 2f64.sqrt();
    assert!((found - hz).abs() < hz * 0.01, "pitch {found} Hz");
    assert!((rms - expected).abs() < expected * 0.1, "loudness {rms}, not {expected}");
}

#[test]
fn a_mono_tone_decodes_within_its_error_on_both_sides() {
    let samples = tone(RATE, 440.0, 2.0, 1);
    let (mut decoder, format) = open("mp3-mono", &mp3(&samples, RATE, 1, false));
    let format = format.unwrap();
    assert_eq!((format.codec, format.rate, format.channels, format.kbps), (Codec::Mp3, RATE, 1, 128));
    let frames = drain(&mut decoder);
    sounds_like_the_tone(&frames, 440.0);
    assert!(frames.iter().all(|frame| frame[0] == frame[1]));
    let length = format.frames.unwrap();
    // The bit rate estimate is a few frames off.
    assert!(length.abs_diff(frames.len() as u64) <= 4 * FRAME_SAMPLES, "{length} against {}", frames.len());
}

#[test]
fn a_stereo_tone_with_an_info_frame_knows_its_length() {
    let samples = tone(RATE, 1000.0, 1.0, 2);
    let (mut decoder, format) = open("mp3-info", &mp3(&samples, RATE, 2, true));
    let format = format.unwrap();
    let frames = drain(&mut decoder);
    sounds_like_the_tone(&frames, 1000.0);
    assert_eq!(format.frames, Some(frames.len() as u64));
    // LAME gapless trims back to exact input length.
    assert_eq!(frames.len() as u64, u64::from(RATE));
}

#[test]
fn a_seek_moves_by_bytes_and_stops_at_either_end() {
    let samples = tone(RATE, 440.0, 3.0, 1);
    let (mut decoder, format) = open("mp3-seek", &mp3(&samples, RATE, 1, true));
    let total = format.unwrap().frames.unwrap();
    assert_eq!(decoder.seek(total / 2).unwrap(), total / 2);
    let rest = drain(&mut decoder).len() as u64;
    // After a jump, a frame or two is lost.
    assert!(rest.abs_diff(total / 2) <= 3 * FRAME_SAMPLES, "{rest} after the middle of {total}");
    assert_eq!(decoder.seek(total * 4).unwrap(), total);
    assert!(drain(&mut decoder).len() as u64 <= FRAME_SAMPLES);
    assert_eq!(decoder.seek(0).unwrap(), 0);
    assert!(drain(&mut decoder).len() as u64 >= total - FRAME_SAMPLES);
}

#[test]
fn tags_at_either_end_are_read() {
    let mut bytes = b"ID3\x03\0\0\0\0\0\x1C".to_vec();
    bytes.extend(b"TIT2\0\0\0\x12\0\0\0Low Tide Radio\0\0\0");
    bytes.extend(mp3(&tone(RATE, 440.0, 0.3, 1), RATE, 1, false));
    let mut last = [0u8; 128];
    last[..3].copy_from_slice(b"TAG");
    last[33..41].copy_from_slice(b"Northbou");
    last[126] = 3;
    bytes.extend(last);
    let fs = card("mp3-tags");
    put(&fs, "/song.mp3", &bytes);
    let (format, tags) = probe(fs.open("/song.mp3").unwrap().as_mut()).unwrap();
    assert_eq!((tags.title.as_str(), tags.artist.as_str(), tags.track), ("Low Tide Radio", "Northbou", Some(3)));
    assert_eq!(format.channels, 1);
    let (mut decoder, _) = open("mp3-tags-decode", &bytes);
    sounds_like_the_tone(&drain(&mut decoder), 440.0);
}

#[test]
fn streaming_id3v2_reads_tags_after_100k_apic() {
    let apic = vec![0xD8; 100 * 1024];
    let title = text_frame("Past Cover");
    let artist = text_frame("Sea Breeze");
    let disc = text_frame("2/3");
    let mut bytes = id3_v3(&[(b"APIC", &apic), (b"TIT2", &title), (b"TPE1", &artist), (b"TPOS", &disc)]);
    bytes.extend(mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false));
    let fs = card("mp3-big-apic");
    put(&fs, "/song.mp3", &bytes);
    let (_, tags) = probe(fs.open("/song.mp3").unwrap().as_mut()).unwrap();
    assert_eq!((tags.title.as_str(), tags.artist.as_str(), tags.disc), ("Past Cover", "Sea Breeze", Some(2)));
    let (mut decoder, _) = open("mp3-big-apic-dec", &bytes);
    sounds_like_the_tone(&drain(&mut decoder), 440.0);
}

#[test]
fn stacked_id3v2_headers_merge_and_decode() {
    let t1 = text_frame("First Title");
    let t2_dup = text_frame("Ignored Title");
    let artist = text_frame("Stacked Artist");
    let disc = text_frame("2/2");
    let album = text_frame("Stacked Album");
    let track = text_frame("5/11");
    let mut bytes = id3_v3(&[(b"TIT2", &t1)]);
    bytes.extend(id3_v3(&[(b"TIT2", &t2_dup), (b"TPE1", &artist), (b"TPOS", &disc)]));
    bytes.extend(id3_v3(&[(b"TALB", &album), (b"TRCK", &track)]));
    bytes.extend(mp3(&tone(RATE, 660.0, 0.5, 1), RATE, 1, false));
    let fs = card("mp3-stacked");
    put(&fs, "/song.mp3", &bytes);
    let (_, tags) = probe(fs.open("/song.mp3").unwrap().as_mut()).unwrap();
    assert_eq!(tags.title, "First Title");
    assert_eq!(tags.artist, "Stacked Artist");
    assert_eq!(tags.album, "Stacked Album");
    assert_eq!(tags.track, Some(5));
    assert_eq!(tags.disc, Some(2));
    let (mut decoder, _) = open("mp3-stacked-dec", &bytes);
    sounds_like_the_tone(&drain(&mut decoder), 660.0);
}

#[test]
fn pre_frame_zero_padding_up_to_64k_decodes() {
    let audio = mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false);
    for pad_len in [32 * 1024usize, 64 * 1024usize] {
        let mut bytes = id3_v3(&[(b"TIT2", &text_frame("Padded"))]);
        bytes.extend(vec![0u8; pad_len]);
        bytes.extend(&audio);
        let (mut decoder, format) = open("mp3-pad-ok", &bytes);
        assert_eq!(format.unwrap().codec, Codec::Mp3);
        sounds_like_the_tone(&drain(&mut decoder), 440.0);
    }
    let mut too_much = vec![0u8; 65 * 1024];
    too_much.extend(&audio);
    let err = open("mp3-pad-far", &too_much).1.unwrap_err();
    assert_eq!(Failure::carried(&err), Some(Failure::SongDamaged));
}

#[test]
fn trailing_id3v1_tag_plus_and_apev2_are_stripped() {
    let audio = mp3(&tone(RATE, 440.0, 0.5, 1), RATE, 1, false);
    let audio_end = audio.len() as u64;
    let mut id3v1 = [0u8; 128];
    id3v1[..3].copy_from_slice(b"TAG");
    id3v1[3..11].copy_from_slice(b"TailSong");
    let mut tag_plus = [0u8; 227];
    tag_plus[..4].copy_from_slice(b"TAG+");

    let cases: [(&str, Vec<u8>, &str); 4] = [
        ("ape-no-head", [audio.as_slice(), &apev2_tag(48, false)].concat(), ""),
        ("ape-with-head", [audio.as_slice(), &apev2_tag(64, true)].concat(), ""),
        ("tag-plus-v1", [audio.as_slice(), &tag_plus, &id3v1].concat(), "TailSong"),
        ("ape-tag-plus-v1", [audio.as_slice(), &apev2_tag(80, true), &tag_plus, &id3v1].concat(), "TailSong"),
    ];
    for (name, bytes, expected_title) in cases {
        let fs = card(&format!("mp3-tail-{name}"));
        put(&fs, "/song.mp3", &bytes);
        let mut buf = vec![0u8; READ_BYTES];
        let (layout, _, tags) = read_head(fs.open("/song.mp3").unwrap().as_mut(), &mut buf, false).unwrap();
        assert_eq!(layout.end, audio_end, "case {name}");
        assert_eq!(tags.title, expected_title, "case {name}");
    }
}

#[test]
fn xing_toc_piecewise_linear_seeks_accurately_in_asymmetric_vbr() {
    // Asymmetric VBR: 64 kbps then 320 kbps halves.
    let low = mp3_kbps(&tone(RATE, 440.0, 1.5, 2), RATE, 2, 64);
    let high = mp3_kbps(&tone(RATE, 880.0, 1.5, 2), RATE, 2, 320);
    let low_frames: Vec<_> = nanomp3::frames(&low).collect();
    let high_frames: Vec<_> = nanomp3::frames(&high).collect();
    let total_frames = (low_frames.len() + high_frames.len()) as u32;
    let audio = [low.as_slice(), high.as_slice()].concat();
    let xing_len = 417u64;
    let total_bytes = xing_len + audio.len() as u64;
    let all_offsets: Vec<u64> = nanomp3::frames(&audio).map(|frame| xing_len + frame.offset as u64).collect();
    let mut toc = [0u8; 100];
    for (pct, entry) in toc.iter_mut().enumerate() {
        let idx = (pct * all_offsets.len() / 100).min(all_offsets.len() - 1);
        *entry = ((all_offsets[idx] * 256) / total_bytes).min(255) as u8;
    }
    let mut file = build_xing_frame(total_frames, total_bytes as u32, &toc, None);
    file.extend(&audio);

    let (mut decoder, format) = open("mp3-xing-vbr", &file);
    let format = format.unwrap();
    let total = format.frames.unwrap();
    assert_eq!(total, u64::from(total_frames) * FRAME_SAMPLES);

    // Midpoint seek lands near start of 880 Hz half.
    decoder.seek(total / 2).unwrap();
    let second_half = drain(&mut decoder);
    let expected_half = high_frames.len() as u64 * FRAME_SAMPLES;
    assert!(
        (second_half.len() as u64).abs_diff(expected_half) <= 4 * FRAME_SAMPLES,
        "Xing TOC seek landed at {} remaining frames, expected ~{expected_half}",
        second_half.len()
    );
    sounds_like_the_tone(&second_half, 880.0);

    // 15% seek lands inside the 440 Hz half.
    decoder.seek(total * 15 / 100).unwrap();
    let mut snippet = vec![[0; 2]; 20_000];
    let got = decoder.read(&mut snippet).unwrap();
    sounds_like_the_tone(&snippet[..got], 440.0);
}

#[test]
fn fraunhofer_vbri_header_and_toc_seek_accurately() {
    let low = mp3_kbps(&tone(RATE, 440.0, 1.5, 2), RATE, 2, 64);
    let high = mp3_kbps(&tone(RATE, 880.0, 1.5, 2), RATE, 2, 320);
    let audio = [low.as_slice(), high.as_slice()].concat();
    let frames: Vec<_> = nanomp3::frames(&audio).collect();
    let entry_frames = 10usize;
    let mut deltas = Vec::new();
    for chunk in frames.chunks(entry_frames) {
        if chunk.len() < entry_frames {
            break;
        }
        let chunk_bytes: usize = chunk.iter().map(|frame| frame.data.len()).sum();
        deltas.push(u16::try_from(chunk_bytes).unwrap());
    }
    let total_frames = frames.len() as u32;
    let total_bytes = (417 + audio.len()) as u32;
    let mut file = build_vbri_frame(total_frames, total_bytes, entry_frames as u16, &deltas);
    file.extend(&audio);

    let (mut decoder, format) = open("mp3-vbri", &file);
    let format = format.unwrap();
    let total = format.frames.unwrap();
    assert_eq!(total, u64::from(total_frames) * FRAME_SAMPLES);

    // VBRI TOC jumps past 64 kbps into 880 Hz.
    decoder.seek(total / 2).unwrap();
    let second_half = drain(&mut decoder);
    let expected_half = nanomp3::frames(&high).count() as u64 * FRAME_SAMPLES;
    assert!(
        (second_half.len() as u64).abs_diff(expected_half) <= 4 * FRAME_SAMPLES,
        "VBRI TOC seek landed at {} remaining frames, expected ~{expected_half}",
        second_half.len()
    );
    sounds_like_the_tone(&second_half, 880.0);
}

#[test]
fn untagged_vbr_averages_multi_frame_bitrates() {
    // Frame 0 is 32 kbps; rest are 192 kbps.
    let mut first_32 = vec![0u8; 104];
    first_32[0..4].copy_from_slice(&[0xFF, 0xFB, 0x10, 0xC0]);
    let loud = mp3_kbps(&tone(RATE, 440.0, 2.0, 1), RATE, 1, 192);
    let bytes = [first_32.as_slice(), loud.as_slice()].concat();

    let fs = card("mp3-untagged-vbr");
    put(&fs, "/song.mp3", &bytes);
    let (format, _) = probe(fs.open("/song.mp3").unwrap().as_mut()).unwrap();
    // Mean bitrate averages ~186 kbps, not frame 0's 32 kbps.
    assert!(format.kbps >= 170 && format.kbps <= 195, "unexpected mean bitrate {} kbps", format.kbps);
    let actual_frames = nanomp3::frames(&bytes).count() as u64 * FRAME_SAMPLES;
    let estimated = format.frames.unwrap();
    assert!(estimated.abs_diff(actual_frames) <= actual_frames / 10, "estimated {estimated} vs actual {actual_frames}");
}

#[test]
fn lame_gapless_trims_delay_and_padding_and_survives_seek_zero() {
    let audio = mp3_kbps(&tone(RATE, 1000.0, 1.0, 2), RATE, 2, 128);
    let frame_count = nanomp3::frames(&audio).count() as u32;
    let raw_samples = u64::from(frame_count) * FRAME_SAMPLES;
    let (delay, padding) = (576u16, 1800u16);
    let expected = raw_samples - u64::from(delay) - u64::from(padding);
    let toc: [u8; 100] = std::array::from_fn(|i| (i * 256 / 100) as u8);
    let mut file = build_xing_frame(frame_count, (417 + audio.len()) as u32, &toc, Some((delay, padding)));
    file.extend(&audio);

    let (mut decoder, format) = open("mp3-gapless", &file);
    let format = format.unwrap();
    assert_eq!(format.frames, Some(expected));
    let first_pass = drain(&mut decoder);
    assert_eq!(first_pass.len() as u64, expected);

    // Seeking back to 0 re-applies start_skip and end trim bit-identically.
    assert_eq!(decoder.seek(0).unwrap(), 0);
    let second_pass = drain(&mut decoder);
    assert_eq!(second_pass, first_pass);
}

#[test]
fn an_untagged_head_is_read_once_and_a_tagged_one_twice() {
    let sound = mp3(&tone(RATE, 440.0, 0.3, 1), RATE, 1, false);
    let mut tagged = b"ID3\x03\0\0\0\0\0\x1C".to_vec();
    tagged.extend(b"TIT2\0\0\0\x12\0\0\0Low Tide Radio\0\0\0");
    tagged.extend(&sound);
    let fs = Counting::on("mp3-reads");
    put(&fs.card, "/plain.mp3", &sound);
    put(&fs.card, "/tagged.mp3", &tagged);
    let reads = |path: &str| {
        let before = fs.reads();
        probe(fs.open(path).unwrap().as_mut()).unwrap();
        fs.reads() - before
    };
    // The head, then the tail where an ID3v1 tag sits.
    assert_eq!(reads("/plain.mp3"), 2);
    assert_eq!(reads("/tagged.mp3"), 3, "the frames past the tag");
}

#[test]
fn a_file_without_frames_is_damaged() {
    let cause = |bytes: &[u8]| Failure::carried(&open("mp3-bad", bytes).1.unwrap_err());
    assert_eq!(cause(&[0x55; 4000]), Some(Failure::SongDamaged));
    assert_eq!(cause(b""), Some(Failure::SongDamaged));
    let mut cut = mp3(&tone(RATE, 440.0, 1.0, 1), RATE, 1, false);
    cut.truncate(300);
    assert_eq!(cause(&cut), Some(Failure::SongDamaged));
}

#[test]
fn garbage_in_the_middle_is_passed_over() {
    let mut bytes = mp3(&tone(RATE, 440.0, 2.0, 1), RATE, 1, false);
    let middle = bytes.len() / 2;
    bytes[middle..middle + 900].fill(0xAA);
    let (mut decoder, _) = open("mp3-garbage", &bytes);
    let frames = drain(&mut decoder);
    assert!(frames.len() > RATE as usize, "{} frames", frames.len());
}

#[test]
fn reopening_a_second_song_resets_the_decoder() {
    assert!(size_of::<Mp3>() < 256, "Mp3 stays boxed: {} bytes", size_of::<Mp3>());
    let fs = card("mp3-reopen");
    put(&fs, "/first.mp3", &mp3(&tone(RATE, 440.0, 1.5, 1), RATE, 1, true));
    put(&fs, "/second.mp3", &mp3(&tone(RATE, 1000.0, 1.0, 2), RATE, 2, true));
    let mut decoder = Mp3::new();
    let first = decoder.open(fs.open("/first.mp3").unwrap()).unwrap();
    let mut scratch = vec![[0; 2]; 2048];
    assert!(decoder.read(&mut scratch).unwrap() > 0);
    decoder.seek(first.frames.unwrap() / 2).unwrap();
    assert!(decoder.read(&mut scratch).unwrap() > 0);
    let second = decoder.open(fs.open("/second.mp3").unwrap()).unwrap();
    assert_eq!((second.codec, second.rate, second.channels), (Codec::Mp3, RATE, 2));
    let reused = drain(&mut decoder);
    sounds_like_the_tone(&reused, 1000.0);
    let mut fresh = Mp3::new();
    assert_eq!(fresh.open(fs.open("/second.mp3").unwrap()).unwrap(), second);
    let expected = drain(&mut fresh);
    assert_eq!(reused, expected);

    // Failed reopen clears prior decoder state.
    put(&fs, "/bad.mp3", b"not-mp3");
    assert!(decoder.open(fs.open("/bad.mp3").unwrap()).is_err());
    assert_eq!(decoder.read(&mut scratch).unwrap(), 0);
}
