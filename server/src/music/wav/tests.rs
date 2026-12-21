use super::*;
use crate::failure::Failure;
use crate::music::tests::{card, drain, put, tone, wav, wav_raw};
use crate::platform::Fs;

fn open(name: &str, bytes: &[u8]) -> (Wav, io::Result<Format>) {
    let fs = card(name);
    put(&fs, "/song.wav", bytes);
    let mut decoder = Wav::new();
    let format = decoder.open(fs.open("/song.wav").unwrap());
    (decoder, format)
}

fn push_chunk(into: &mut Vec<u8>, id: [u8; 4], body: &[u8]) {
    into.extend(id);
    into.extend((body.len() as u32).to_le_bytes());
    into.extend(body);
    if body.len() % 2 == 1 {
        into.push(0);
    }
}

fn riff_wave(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    for (id, payload) in chunks {
        push_chunk(&mut body, **id, payload);
    }
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

fn fmt_chunk(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
    let align = channels * bits / 8;
    let mut out = Vec::with_capacity(16);
    out.extend(tag.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(align)).to_le_bytes());
    out.extend(align.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out
}

fn extensible_fmt(channels: u16, rate: u32, bits: u16, guid: &[u8; 16]) -> Vec<u8> {
    let mut out = fmt_chunk(EXTENSIBLE, channels, rate, bits);
    out.extend(22u16.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(guid);
    out
}

fn list_info(items: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let mut body = b"INFO".to_vec();
    for (id, text) in items {
        let mut val = text.as_bytes().to_vec();
        val.push(0);
        push_chunk(&mut body, **id, &val);
    }
    body
}

fn id3_v3_tag(frames: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, text) in frames {
        let mut data = vec![0];
        data.extend(text.as_bytes());
        body.extend(*id);
        body.extend((data.len() as u32).to_be_bytes());
        body.extend([0, 0]);
        body.extend(data);
    }
    let len = body.len() as u32;
    let safe = [(len >> 21) as u8 & 0x7F, (len >> 14) as u8 & 0x7F, (len >> 7) as u8 & 0x7F, len as u8 & 0x7F];
    let mut out = vec![b'I', b'D', b'3', 3, 0, 0];
    out.extend(safe);
    out.extend(body);
    out
}

#[test]
fn a_tone_comes_back_sample_for_sample() {
    let samples = tone(44100, 440.0, 1.5, 2);
    let (mut decoder, format) = open("wav-stereo", &wav(&samples, 44100, 2, &[]));
    let format = format.unwrap();
    assert_eq!((format.rate, format.channels, format.frames, format.kbps), (44100, 2, Some(66150), 1411));
    let frames = drain(&mut decoder);
    let flat: Vec<i16> = frames.iter().flatten().copied().collect();
    // Error: none; 16-bit PCM passes through unchanged.
    assert_eq!(flat, samples);
}

#[test]
fn mono_sounds_on_both_sides_and_8_and_24_bits_scale() {
    let samples = tone(22050, 300.0, 0.5, 1);
    let (mut decoder, _) = open("wav-mono", &wav(&samples, 22050, 1, &[]));
    let frames = drain(&mut decoder);
    assert!(frames.iter().zip(&samples).all(|(frame, sample)| *frame == [*sample, *sample]));
    let eight: Vec<u8> = samples.iter().map(|sample| ((sample >> 8) + 128) as u8).collect();
    let (mut decoder, _) = open("wav-8", &wav_raw(&eight, 22050, 1, 8, &[]));
    // Error: under one step of 8 bits, 256.
    assert!(drain(&mut decoder).iter().zip(&samples).all(|(frame, sample)| (frame[0] - sample).abs() < 256));
    let wide: Vec<u8> =
        samples.iter().flat_map(|sample| [0x7F, sample.to_le_bytes()[0], sample.to_le_bytes()[1]]).collect();
    let (mut decoder, _) = open("wav-24", &wav_raw(&wide, 22050, 1, 24, &[]));
    assert!(drain(&mut decoder).iter().zip(&samples).all(|(frame, sample)| frame[0] == *sample));
}

#[test]
fn pcm_32bit_and_ieee_float_32bit_and_96khz_decode() {
    // 32-bit signed integer PCM takes top 16 bits.
    let pcm32_samples: [i32; 4] = [0x7FFF_0000, -0x8000_0000, 0x1234_5678, -0x0001_0000];
    let pcm32_bytes: Vec<u8> = pcm32_samples.iter().flat_map(|val| val.to_le_bytes()).collect();
    let (mut decoder, format) = open("wav-pcm32", &wav_raw(&pcm32_bytes, 96000, 1, 32, &[]));
    let format = format.unwrap();
    assert_eq!((format.rate, format.channels, format.frames), (96000, 1, Some(4)));
    let frames = drain(&mut decoder);
    assert_eq!(frames, [[32767, 32767], [-32768, -32768], [0x1234, 0x1234], [-1, -1]]);

    // IEEE float clamps to [-1, 1] and zeroes NaN.
    let floats: [f32; 6] = [0.0, 1.0, -1.0, 2.5, -3.0, f32::NAN];
    let float_bytes: Vec<u8> = floats.iter().flat_map(|val| val.to_le_bytes()).collect();
    let file = riff_wave(&[(b"fmt ", &fmt_chunk(IEEE_FLOAT, 2, 96000, 32)), (b"data", &float_bytes)]);
    let (mut decoder, format) = open("wav-f32", &file);
    let format = format.unwrap();
    assert_eq!((format.rate, format.channels, format.frames), (96000, 2, Some(3)));
    assert_eq!(drain(&mut decoder), [[0, 32767], [-32767, 32767], [-32767, 0]]);
}

#[test]
fn extensible_validates_full_16_byte_subformat_guids() {
    let pcm_bytes: Vec<u8> = [1000i16, -2000].iter().flat_map(|val| val.to_le_bytes()).collect();
    let ok_pcm = riff_wave(&[(b"fmt ", &extensible_fmt(1, 48000, 16, &SUBTYPE_PCM)), (b"data", &pcm_bytes)]);
    let (mut decoder, format) = open("wav-ext-pcm", &ok_pcm);
    assert_eq!(format.unwrap().rate, 48000);
    assert_eq!(drain(&mut decoder), [[1000, 1000], [-2000, -2000]]);

    let float_bytes: Vec<u8> = [0.5f32, -0.5].iter().flat_map(|val| val.to_le_bytes()).collect();
    let ok_float = riff_wave(&[(b"fmt ", &extensible_fmt(1, 48000, 32, &SUBTYPE_IEEE_FLOAT)), (b"data", &float_bytes)]);
    let (mut decoder, format) = open("wav-ext-f32", &ok_float);
    assert_eq!(format.unwrap().frames, Some(2));
    assert_eq!(drain(&mut decoder), [[16383, 16383], [-16383, -16383]]);

    // Bogus GUID sharing PCM's prefix bytes must fail.
    let mut bad_guid = SUBTYPE_PCM;
    bad_guid[15] ^= 0xFF;
    let bad = riff_wave(&[(b"fmt ", &extensible_fmt(1, 48000, 16, &bad_guid)), (b"data", &pcm_bytes)]);
    assert_eq!(Failure::carried(&open("wav-ext-bad", &bad).1.unwrap_err()), Some(Failure::SongUnsupported));
}

#[test]
fn trailing_list_info_and_id3_chunks_merge_without_list_adtl_clobber() {
    let fmt = fmt_chunk(PCM, 1, 44100, 16);
    // Odd data length tests pad alignment before trailing chunks.
    let data = [1u8, 0, 2, 0, 0];
    let info = list_info(&[(b"INAM", "Trailing Title"), (b"IART", "Harbour Band")]);
    let adtl = b"adtljunk".to_vec();
    let id3 = id3_v3_tag(&[(b"TIT2", "Secondary Title"), (b"TALB", "ID3 Album"), (b"TRCK", "4/8"), (b"TPOS", "2/2")]);
    let file = riff_wave(&[(b"fmt ", &fmt), (b"data", &data), (b"LIST", &info), (b"LIST", &adtl), (b"id3 ", &id3)]);
    let fs = card("wav-trailing-tags");
    put(&fs, "/song.wav", &file);
    let (format, tags) = probe(fs.open("/song.wav").unwrap().as_mut()).unwrap();
    assert_eq!(format.frames, Some(2));
    assert_eq!(tags.title, "Trailing Title");
    assert_eq!(tags.artist, "Harbour Band");
    assert_eq!(tags.album, "ID3 Album");
    assert_eq!(tags.track, Some(4));
    assert_eq!(tags.disc, Some(2));

    // Uppercase `ID3 ` chunk ID is also parsed.
    let upper = riff_wave(&[(b"fmt ", &fmt), (b"data", &data), (b"ID3 ", &id3)]);
    put(&fs, "/upper.wav", &upper);
    let (_, upper_tags) = probe(fs.open("/upper.wav").unwrap().as_mut()).unwrap();
    assert_eq!(upper_tags.title, "Secondary Title");
    assert_eq!(upper_tags.disc, Some(2));
}

#[test]
fn a_seek_lands_on_its_frame_and_stops_at_either_end() {
    let samples: Vec<i16> = (0..1000).collect();
    let (mut decoder, _) = open("wav-seek", &wav(&samples, 8000, 1, &[]));
    assert_eq!(decoder.seek(600).unwrap(), 600);
    let mut out = [[0; 2]; 4];
    assert_eq!(decoder.read(&mut out).unwrap(), 4);
    assert_eq!(out[0], [600, 600]);
    assert_eq!(decoder.seek(5000).unwrap(), 1000);
    assert_eq!(decoder.read(&mut out).unwrap(), 0);
    assert_eq!(decoder.seek(0).unwrap(), 0);
    assert_eq!(decoder.read(&mut out).unwrap(), 4);
    assert_eq!(out[0], [0, 0]);
}

#[test]
fn a_damaged_or_foreign_file_says_why() {
    let cause = |bytes: &[u8]| Failure::carried(&open("wav-bad", bytes).1.unwrap_err());
    assert_eq!(cause(b"RIFF\0\0\0\0WAVX"), Some(Failure::SongDamaged));
    assert_eq!(cause(b"RIF"), Some(Failure::SongDamaged));
    let mut no_data = wav(&[1, 2], 8000, 1, &[]);
    no_data.truncate(36);
    assert_eq!(cause(&no_data), Some(Failure::SongDamaged));
    // 16-bit IEEE float is unsupported (only 32-bit float is supported).
    let mut float16 = wav(&[1, 2], 8000, 1, &[]);
    float16[20] = 3;
    assert_eq!(cause(&float16), Some(Failure::SongUnsupported));
    assert_eq!(cause(&wav(&[1, 2], 192000, 1, &[])), Some(Failure::SongUnsupported));
    assert_eq!(cause(&wav(&[1, 2], 4000, 1, &[])), Some(Failure::SongUnsupported));
    assert_eq!(cause(&wav_raw(&[0; 16], 8000, 1, 64, &[])), Some(Failure::SongUnsupported));
}

#[test]
fn a_length_past_the_end_reads_to_the_end() {
    let mut bytes = wav(&[5; 100], 8000, 1, &[]);
    let at = bytes.len() - 200 - 4;
    bytes[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    let (mut decoder, format) = open("wav-stream", &bytes);
    assert_eq!(format.unwrap().frames, Some(100));
    assert_eq!(drain(&mut decoder).len(), 100);
}

#[test]
fn the_info_chunk_names_the_song() {
    let info: [(&[u8; 4], &str); 4] =
        [(b"INAM", "Harbour Lights"), (b"IART", "Northbound Tide"), (b"IPRD", "Coastal Drive"), (b"ITRK", "2")];
    let fs = card("wav-info");
    put(&fs, "/song.wav", &wav(&[0; 10], 8000, 1, &info));
    let (_, tags) = probe(fs.open("/song.wav").unwrap().as_mut()).unwrap();
    assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Harbour Lights", "Northbound Tide"));
    assert_eq!((tags.album.as_str(), tags.track), ("Coastal Drive", Some(2)));
    put(&fs, "/bare.wav", &wav(&[0; 10], 8000, 1, &[]));
    assert!(probe(fs.open("/bare.wav").unwrap().as_mut()).unwrap().1.is_empty());
}
