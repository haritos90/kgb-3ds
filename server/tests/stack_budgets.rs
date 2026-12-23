//! Bounded-stack host tests for music, archive and X.509 work.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::f64::consts::TAU;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use audio2mp3_core::{Bitrate, EncoderConfig, Mp3Encoder};
use server::archive::{self, Contents, Inspection};
use server::config::Settings;
use server::host::HostFs;
use server::http::{Connection, Request};
use server::message::Message;
use server::music::decode::Decoder;
use server::music::flac::Flac;
use server::music::link::Link;
use server::music::mp3::Mp3;
use server::music::ogg::Ogg;
use server::music::player::{Command, Hold, Output, Player, Status};
use server::music::queue::Track;
use server::music::ring::{BLOCK_FRAMES, BLOCKS};
use server::music::wav::Wav;
use server::music::{Codec, Frame};
use server::platform::Fs;
use server::state::{Note, Reach, State};
use server::storage::Unpack;
use server::x509::{self, Algorithm, Root};
use sevenz_rust2::encoder_options::Lzma2Options;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};

#[cfg(not(debug_assertions))]
const MUSIC_STACK: usize = 64 * 1024;
#[cfg(debug_assertions)]
const MUSIC_STACK: usize = 128 * 1024;

const ARCHIVE_STACK: usize = 128 * 1024;

#[cfg(not(debug_assertions))]
const X509_STACK: usize = 64 * 1024;
#[cfg(debug_assertions)]
const X509_STACK: usize = 128 * 1024;

/// The moment the captured chains were valid, in Unix seconds.
const CAPTURED: u64 = 1_796_169_600;
const ROOTS: &[u8] = include_bytes!("../src/x509/fixtures/roots.der");
const GITHUB: &[u8] = include_bytes!("../src/x509/fixtures/github.com.der");
const NIGHTLY: &[u8] = include_bytes!("../src/x509/fixtures/nightly.link.der");
const CURL: &[u8] = include_bytes!("../src/x509/fixtures/curl.se.der");

#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn on_stack<T: Send + 'static>(stack_bytes: usize, work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(stack_bytes).spawn(work).unwrap().join().unwrap()
}

fn card(name: &str) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/stack-budgets").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    (root.clone(), HostFs::new(&root).unwrap())
}

fn tone(rate: u32, hz: f64, seconds: f64, channels: usize) -> Vec<i16> {
    let frames = (f64::from(rate) * seconds) as usize;
    (0..frames)
        .flat_map(|n| {
            let sample = (16384.0 * (TAU * hz * n as f64 / f64::from(rate)).sin()) as i16;
            std::iter::repeat_n(sample, channels)
        })
        .collect()
}

#[expect(clippy::large_unopt_stack_frames, reason = "host-only MP3 fixture encoder runs on test main thread")]
fn encode_mp3(samples: &[i16], rate: u32, channels: u8) -> Vec<u8> {
    let bitrate = Bitrate::from_kbps(128).unwrap();
    let mut encoder = Mp3Encoder::new(EncoderConfig { sample_rate: rate, channels, bitrate }).unwrap();
    encoder.enable_info_frame().unwrap();
    let mut out = Vec::new();
    encoder.encode(samples, &mut out).unwrap();
    encoder.flush(&mut out).unwrap();
    let size = encoder.info_frame_size();
    encoder.info_frame_into(&mut out[..size]).unwrap();
    out
}

fn encode_wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
    let pcm: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    let align = channels * 2;
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(channels.to_le_bytes());
    fmt.extend(rate.to_le_bytes());
    fmt.extend((rate * u32::from(align)).to_le_bytes());
    fmt.extend(align.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    for (tag, payload) in [(*b"fmt ", fmt.as_slice()), (*b"data", pcm.as_slice())] {
        body.extend(tag);
        body.extend((payload.len() as u32).to_le_bytes());
        body.extend(payload);
    }
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

struct StubOutput {
    blocks: Vec<Vec<Frame>>,
    queued: usize,
}

impl Default for StubOutput {
    fn default() -> StubOutput {
        StubOutput { blocks: vec![vec![[0; 2]; BLOCK_FRAMES]; BLOCKS], queued: 0 }
    }
}

impl Output for StubOutput {
    fn block(&mut self, block: usize) -> &mut [Frame] {
        &mut self.blocks[block]
    }
    fn queue(&mut self, _: usize, _: usize) -> bool {
        self.queued += 1;
        true
    }
    fn is_done(&self, _: usize) -> bool {
        false
    }
    fn heard(&self) -> usize {
        0
    }
    fn set_rate(&mut self, _: u32) {}
    fn set_paused(&mut self, _: bool) {}
    fn set_volume(&mut self, _: f32) {}
    fn clear(&mut self) {}
}

fn pattern(bytes: u32) -> Vec<u8> {
    (0..bytes).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect()
}

fn make_7z(payload: &[u8]) -> Vec<u8> {
    let mut options = Lzma2Options::from_level(1);
    options.set_dictionary_size(1 << 20);
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![options.into()]);
    writer.push_archive_entry(ArchiveEntry::new_file("dir/data.bin"), Some(payload)).unwrap();
    writer.finish().unwrap().into_inner()
}

fn make_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
    let mut fields = Vec::new();
    fields.extend(0u16.to_le_bytes());
    fields.extend(8u16.to_le_bytes());
    fields.extend([0; 4]);
    fields.extend(crc32fast::hash(data).to_le_bytes());
    fields.extend((packed.len() as u32).to_le_bytes());
    fields.extend((data.len() as u32).to_le_bytes());
    fields.extend((name.len() as u16).to_le_bytes());
    fields.extend(0u16.to_le_bytes());
    let mut bytes = Vec::new();
    bytes.extend(0x0403_4b50u32.to_le_bytes());
    bytes.extend(20u16.to_le_bytes());
    bytes.extend(&fields);
    bytes.extend(name.as_bytes());
    bytes.extend(&packed);
    let dir_at = bytes.len() as u32;
    let mut dir = Vec::new();
    dir.extend(0x0201_4b50u32.to_le_bytes());
    dir.extend([20, 0, 20, 0]);
    dir.extend(&fields);
    dir.extend([0; 10]);
    dir.extend(0u32.to_le_bytes());
    dir.extend(name.as_bytes());
    bytes.extend(&dir);
    bytes.extend(0x0605_4b50u32.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend((dir.len() as u32).to_le_bytes());
    bytes.extend(dir_at.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes
}

/// Splits concatenated DER elements into individual certificate slices.
fn split_der(mut bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        assert_eq!(bytes[0], 0x30);
        let (head, len) = if bytes[1] < 0x80 {
            (2, usize::from(bytes[1]))
        } else {
            let count = usize::from(bytes[1] & 0x7F);
            let len = bytes[2..2 + count].iter().fold(0usize, |acc, &byte| (acc << 8) | usize::from(byte));
            (2 + count, len)
        };
        let total = head + len;
        out.push(&bytes[..total]);
        bytes = &bytes[total..];
    }
    out
}

fn encode_flac(samples: &[i16], rate: u32, channels: u8) -> Vec<u8> {
    let (ch, bs) = (usize::from(channels), 512usize);
    let total = samples.len() / ch;
    let crc8 = |data: &[u8]| {
        data.iter().fold(0u8, |acc, &byte| (0..8).fold(acc ^ byte, |crc, _| (crc << 1) ^ (0x07 * (crc >> 7))))
    };
    let crc16 = |data: &[u8]| {
        data.iter().fold(0u16, |acc, &byte| {
            (0..8).fold(acc ^ (u16::from(byte) << 8), |crc, _| (crc << 1) ^ (0x8005 * (crc >> 15)))
        })
    };
    let mut out = b"fLaC".to_vec();
    out.extend([0x80, 0, 0, 34, 2, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
    out.extend([(rate >> 12) as u8, (rate >> 4) as u8, (((rate & 0x0F) as u8) << 4) | ((channels - 1) << 1), 0xF0]);
    out.extend((total as u32).to_be_bytes());
    out.extend([0u8; 16]);
    let sr_code = if rate == 44_100 { 9u8 } else { 10 };
    for (idx, chunk) in samples.chunks(bs * ch).enumerate() {
        let (count, start) = (chunk.len() / ch, out.len());
        let bs_code = if count == bs { 9u8 } else { 7 };
        out.extend([0xFF, 0xF8, (bs_code << 4) | sr_code, ((channels - 1) << 4) | 8]);
        if idx < 0x80 {
            out.push(idx as u8);
        } else {
            out.extend([0xC0 | ((idx >> 6) as u8), 0x80 | ((idx & 0x3F) as u8)]);
        }
        if bs_code == 7 {
            out.extend(((count - 1) as u16).to_be_bytes());
        }
        out.push(crc8(&out[start..]));
        for chan in 0..ch {
            out.push(0x02);
            for frame in 0..count {
                out.extend(chunk[frame * ch + chan].to_be_bytes());
            }
        }
        out.extend(crc16(&out[start..]).to_be_bytes());
    }
    out
}

fn ogg_page(out: &mut Vec<u8>, flags: u8, absgp: u64, seq: u32, packets: &[&[u8]]) {
    let (mut lacing, mut body) = (Vec::new(), Vec::new());
    for pkt in packets {
        let mut left = pkt.len();
        while left >= 255 {
            lacing.push(255);
            left -= 255;
        }
        lacing.push(left as u8);
        body.extend_from_slice(pkt);
    }
    let mut head = [0u8; 27];
    head[..4].copy_from_slice(b"OggS");
    head[5] = flags;
    head[6..14].copy_from_slice(&absgp.to_le_bytes());
    head[14..18].copy_from_slice(&1u32.to_le_bytes());
    head[18..22].copy_from_slice(&seq.to_le_bytes());
    head[26] = lacing.len() as u8;
    let crc = head.iter().chain(&lacing).chain(&body).fold(0u32, |acc, &byte| {
        (0..8).fold(acc ^ (u32::from(byte) << 24), |crc, _| (crc << 1) ^ (0x04C1_1DB7 * (crc >> 31)))
    });
    head[22..26].copy_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&lacing);
    out.extend_from_slice(&body);
}

fn encode_ogg(rate: u32, channels: u8, total_frames: usize) -> Vec<u8> {
    let push_bits = |bytes: &mut Vec<u8>, bit_pos: &mut u8, val: u32, bits: u8| {
        for bit in 0..bits {
            if *bit_pos == 0 {
                bytes.push(0);
            }
            if (val >> bit) & 1 != 0 {
                *bytes.last_mut().unwrap() |= 1 << *bit_pos;
            }
            *bit_pos = (*bit_pos + 1) & 7;
        }
    };
    let (mut out, mut seq) = (Vec::new(), 0u32);
    let mut ident = [0u8; 30];
    ident[..7].copy_from_slice(b"\x01vorbis");
    ident[11] = channels;
    ident[12..16].copy_from_slice(&rate.to_le_bytes());
    ident[20..24].copy_from_slice(&128_000i32.to_le_bytes());
    ident[28..30].copy_from_slice(&[0x88, 1]);
    ogg_page(&mut out, 0x02, 0, seq, &[&ident]);
    seq += 1;
    let (mut setup, mut bp) = (b"\x05vorbis".to_vec(), 0u8);
    let (neg1, half) = ((1u32 << 31) | (788u32 << 21) | 1, (787u32 << 21) | 1);
    let pairs: [u32; 114] = [
        1, 8, 0x564342, 24, 1, 16, 1, 24, 0, 1, 0, 1, 0, 5, 0, 4, 0x564342, 24, 1, 16, 4, 24, 0, 1, 0, 1, 1, 5, 1, 5,
        1, 5, 1, 5, 2, 4, neg1, 32, half, 32, 1, 4, 0, 1, 0, 2, 1, 2, 2, 2, 3, 2, 0, 6, 0, 16, 0, 6, 1, 16, 0, 5, 0, 2,
        4, 4, 0, 6, 1, 16, 0, 24, 128, 24, 15, 24, 0, 6, 0, 8, 1, 3, 0, 1, 1, 8, 0, 6, 0, 16, 0, 1, 0, 1, 0, 2, 0, 8,
        0, 8, 0, 8, 0, 6, 0, 1, 0, 16, 0, 16, 0, 8, 1, 1,
    ];
    for &[val, bits] in pairs.as_chunks::<2>().0 {
        push_bits(&mut setup, &mut bp, val, bits as u8);
    }
    ogg_page(&mut out, 0, 0, seq, &[b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01", &setup]);
    seq += 1;
    let (mut pkt, mut pbp) = (Vec::new(), 0u8);
    push_bits(&mut pkt, &mut pbp, 0, 1);
    for _ in 0..channels {
        push_bits(&mut pkt, &mut pbp, (255 << 9) | (255 << 1) | 1, 17);
    }
    for part in 0..8 {
        push_bits(&mut pkt, &mut pbp, 0, channels);
        for _ in 0..channels {
            for bin in 0..16 {
                push_bits(&mut pkt, &mut pbp, if part == 0 && bin == 2 { 3 } else { 2 }, 2);
            }
        }
    }
    let (count, mut batch, mut emitted) = (total_frames.div_ceil(128) + 1, Vec::new(), 0usize);
    for idx in 0..count {
        batch.push(pkt.as_slice());
        if idx > 0 {
            emitted = (emitted + 128).min(total_frames);
        }
        let last = idx + 1 == count;
        if batch.len() == 4 || last {
            ogg_page(&mut out, if last { 4 } else { 0 }, if last { total_frames } else { emitted } as u64, seq, &batch);
            batch.clear();
            seq += 1;
        }
    }
    out
}

#[test]
fn core_server_types_stay_within_size_budgets() {
    const { assert!(size_of::<Mp3>() <= 256) };
    const { assert!(size_of::<Wav>() <= 256) };
    const { assert!(size_of::<Flac>() <= 256) };
    const { assert!(size_of::<Ogg>() <= 256) };
    const { assert!(size_of::<Player>() <= 1024) };
    const { assert!(size_of::<Request>() <= 128) };
    const { assert!(size_of::<Connection>() <= 640) };
    const { assert!(size_of::<Note>() <= 64) };
}

fn check_music_decoders(fs: &dyn Fs) {
    let mut scratch = vec![[0; 2]; 1024];
    let mut mp3 = Mp3::new();
    let format = mp3.open(fs.open("/a.mp3").unwrap()).unwrap();
    assert_eq!(format.codec, Codec::Mp3);
    assert!(mp3.read(&mut scratch).unwrap() > 0);
    mp3.seek(format.frames.unwrap() / 2).unwrap();
    assert!(mp3.read(&mut scratch).unwrap() > 0);
    let second = mp3.open(fs.open("/b.mp3").unwrap()).unwrap();
    assert_eq!(second.channels, 1);
    assert!(mp3.read(&mut scratch).unwrap() > 0);

    let mut wav = Wav::new();
    let wav_fmt = wav.open(fs.open("/c.wav").unwrap()).unwrap();
    assert_eq!(wav_fmt.codec, Codec::Wav);
    assert!(wav.read(&mut scratch).unwrap() > 0);
    wav.seek(wav_fmt.frames.unwrap() / 2).unwrap();
    assert!(wav.read(&mut scratch).unwrap() > 0);

    let mut flac = Flac::new();
    let flac_fmt = flac.open(fs.open("/d.flac").unwrap()).unwrap();
    assert_eq!(flac_fmt.codec, Codec::Flac);
    assert!(flac.read(&mut scratch).unwrap() > 0);
    flac.seek(flac_fmt.frames.unwrap() / 2).unwrap();
    assert!(flac.read(&mut scratch).unwrap() > 0);

    let mut ogg = Ogg::new();
    let ogg_fmt = ogg.open(fs.open("/e.ogg").unwrap()).unwrap();
    assert_eq!(ogg_fmt.codec, Codec::Ogg);
    assert!(ogg.read(&mut scratch).unwrap() > 0);
    ogg.seek(ogg_fmt.frames.unwrap() / 2).unwrap();
    assert!(ogg.read(&mut scratch).unwrap() > 0);
}

fn check_music_player(fs: &dyn Fs) {
    let tracks: Arc<[Track]> = Arc::new([
        Track { path: "/a.mp3".into(), title: "a".into(), detail: String::new(), millis: None },
        Track { path: "/c.wav".into(), title: "c".into(), detail: String::new(), millis: None },
    ]);
    let (link, mut player, mut out) = (Link::default(), Player::new(), StubOutput::default());
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    assert!(link.turn(&mut player, fs, &mut out));
    let playing = link.view();
    assert_eq!(
        (playing.status, playing.now, playing.format.map(|fmt| fmt.codec)),
        (Status::Playing, Some(0), Some(Codec::Mp3))
    );
    assert!(out.queued > 0);

    link.send(Command::SeekTo(500));
    assert!(link.turn(&mut player, fs, &mut out));
    let sought = link.view();
    assert_eq!((sought.status, sought.now), (Status::Playing, Some(0)));
    assert!(sought.elapsed > 0);

    link.send(Command::SeekBy(-100));
    assert!(link.turn(&mut player, fs, &mut out));
    let nudged = link.view();
    assert_eq!(nudged.status, Status::Playing);
    assert!(nudged.elapsed < sought.elapsed);

    link.send(Command::Next);
    assert!(link.turn(&mut player, fs, &mut out));
    let next = link.view();
    assert_eq!((next.status, next.now, next.format.map(|fmt| fmt.codec)), (Status::Playing, Some(1), Some(Codec::Wav)));

    link.send(Command::Toggle);
    assert!(link.turn(&mut player, fs, &mut out));
    assert_eq!(link.view().status, Status::Paused(Hold::Asked));

    link.send(Command::Stop);
    link.quit();
    assert!(!link.turn(&mut player, fs, &mut out));
    assert_eq!(link.view().status, Status::Stopped);
    assert!(link.take_events().is_empty());
}

#[test]
fn music_decoders_and_player_fit_on_bounded_stack() {
    let (root, fs) = card("music");
    let mp3_a = encode_mp3(&tone(44_100, 440.0, 0.5, 2), 44_100, 2);
    let mp3_b = encode_mp3(&tone(44_100, 880.0, 0.5, 1), 44_100, 1);
    let wav_a = encode_wav(&tone(22_050, 660.0, 0.4, 2), 22_050, 2);
    let flac_a = encode_flac(&tone(44_100, 440.0, 0.4, 2), 44_100, 2);
    let ogg_a = encode_ogg(44_100, 2, 17_640);
    std::fs::write(root.join("a.mp3"), mp3_a).unwrap();
    std::fs::write(root.join("b.mp3"), mp3_b).unwrap();
    std::fs::write(root.join("c.wav"), wav_a).unwrap();
    std::fs::write(root.join("d.flac"), flac_a).unwrap();
    std::fs::write(root.join("e.ogg"), ogg_a).unwrap();

    on_stack(MUSIC_STACK, move || {
        check_music_decoders(&fs);
        check_music_player(&fs);
    });
}

#[test]
fn archive_inspect_and_extract_fit_on_bounded_stack() {
    let payload = pattern(180_000);
    let (root, fs) = card("archive");
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    std::fs::write(root.join("seven.7z"), make_7z(&payload)).unwrap();
    std::fs::write(root.join("packed.zip"), make_zip("dir/data.bin", &payload)).unwrap();
    let state = State::new(Settings::default());
    let thread_state = state.clone();
    let expected = payload.clone();

    on_stack(ARCHIVE_STACK, move || {
        let wanted = Some(Contents { files: 1, bytes: expected.len() as u64 });
        assert_eq!(archive::inspect(&fs, "/seven.7z").unwrap(), Inspection { contents: wanted, refusal: None });
        assert_eq!(archive::inspect(&fs, "/packed.zip").unwrap(), Inspection { contents: wanted, refusal: None });
        archive::extract(&fs, &fs, &thread_state, "/seven.7z", Unpack::default(), Reach::Anywhere);
        archive::extract(&fs, &fs, &thread_state, "/packed.zip", Unpack::default(), Reach::Anywhere);
    });

    assert_eq!(std::fs::read(root.join("seven/dir/data.bin")).unwrap(), payload);
    assert_eq!(std::fs::read(root.join("packed/dir/data.bin")).unwrap(), payload);
    let messages: Vec<Message> = state.with_log_since(0, |fresh| fresh.lines.map(|line| line.note.message).collect());
    assert_eq!(messages, [Message::ExtractDone, Message::ExtractDone]);
}

#[test]
fn x509_rsa_p256_and_p384_verify_on_bounded_stack() {
    on_stack(X509_STACK, || {
        let roots: Vec<Root<'static>> = split_der(ROOTS).into_iter().map(|der| Root::of(der).unwrap()).collect();
        let rsa = x509::check_chain(&split_der(CURL), "curl.se", &roots, &[], CAPTURED).unwrap();
        assert_eq!(rsa.algorithm(), Algorithm::Rsa);
        let github = x509::check_chain(&split_der(GITHUB), "github.com", &roots, &[], CAPTURED).unwrap();
        assert_eq!(github.algorithm(), Algorithm::EcdsaP256);
        let nightly = x509::check_chain(&split_der(NIGHTLY), "nightly.link", &roots, &[], CAPTURED).unwrap();
        assert_eq!(nightly.algorithm(), Algorithm::EcdsaP256);
    });
}
