use std::sync::Arc;

use super::super::page::OGG_MAGIC;
use super::super::*;
use super::edge::{extract_audio_packets, make_ident_packet, write_raw_page};
use super::resync::{drain_checked, page_spans};
use super::{build_setup_packet, encode_ogg_sine, write_ogg_page};
use crate::bytes::u64_le;
use crate::failure::Failure;
use crate::music::player::{Command, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put};
use crate::platform::Fs;

const MIB: usize = 1024 * 1024;
const LENGTH: usize = 24_576;

/// A song with `filler` between its two halves.
fn split_by(filler: &[u8]) -> Vec<u8> {
    let base = encode_ogg_sine(22_050, 1, &[440.0], LENGTH, 64_000, &[]);
    let spans = page_spans(&base);
    let (half, _) = spans[spans.len() / 2];
    [&base[..half], filler, &base[half..]].concat()
}

/// What only looks like pages of the largest size.
fn false_pages(bytes: usize) -> Vec<u8> {
    let mut page = vec![0xFF; 1024];
    page[..5].copy_from_slice(b"OggS\0");
    assert_eq!(&page[..4], OGG_MAGIC);
    page.repeat(bytes / 1024)
}

fn opened(fs: &Counting, bytes: &[u8]) -> Ogg {
    put(&fs.card, "/song.ogg", bytes);
    let mut decoder = Ogg::new();
    decoder.open(fs.open("/song.ogg").unwrap()).unwrap();
    decoder
}

#[test]
fn a_seek_among_false_pages_reads_little_and_leaves_the_song_where_it_stood() {
    let bytes = split_by(&false_pages(MIB));
    let fs = Counting::on("ogg-false-pages");
    let mut undisturbed = opened(&fs, &bytes);
    let mut expected = vec![[0i16; 2]; 6000];
    assert_eq!(undisturbed.read(&mut expected).unwrap(), expected.len());

    let mut decoder = opened(&fs, &bytes);
    let mut first = vec![[0i16; 2]; 3000];
    assert_eq!(decoder.read(&mut first).unwrap(), first.len());
    let before = fs.bytes();
    let sought = decoder.seek(LENGTH as u64 * 3 / 4);
    assert!(fs.bytes() - before < 5 * MIB, "{} read", fs.bytes() - before);
    assert_eq!(sought.as_ref().err().and_then(Failure::carried), Some(Failure::SongDamaged));
    let mut second = vec![[0i16; 2]; 3000];
    assert_eq!(decoder.read(&mut second).unwrap(), second.len());
    assert_eq!([first, second].concat(), expected, "the song moved");
}

#[test]
fn a_start_among_false_pages_reads_no_more_than_one_seek() {
    let bytes = split_by(&false_pages(24 * MIB));
    let fs = Counting::on("ogg-false-start");
    opened(&fs, &bytes);
    let to_open = fs.bytes();
    let song = Track { path: "/song.ogg".into(), title: String::new(), detail: String::new(), millis: None };
    let (mut player, mut out) = (Player::new(), Fake::default());
    let start_ms = LENGTH as u64 * 3 / 4 * 1000 / 22_050;
    player.apply(Command::Play { tracks: Arc::new([song]), first: 0, seed: 1, start_ms }, &fs, &mut out);
    let read = fs.bytes() - 2 * to_open;
    assert!(read < 5 * MIB, "{read} read");
    player.step(&fs, &mut out);
    assert_eq!(player.view(&out).status, Status::Playing);
}

#[test]
fn pages_of_another_stream_are_passed_only_so_far() {
    let mut other = Vec::new();
    write_ogg_page(&mut other, 0, 0, 0x0BAD_CAFE, 7, &[vec![1; 60_000]]);
    let few = split_by(&other.repeat(4));
    let fs = Counting::on("ogg-few-foreign");
    assert_eq!(drain_checked(&mut opened(&fs, &few)).unwrap().len(), LENGTH);

    let many = split_by(&other.repeat(100));
    let fs = Counting::on("ogg-many-foreign");
    let played = drain_checked(&mut opened(&fs, &many));
    assert!(fs.bytes() < 3 * MIB, "{} read", fs.bytes());
    assert_eq!(played.as_ref().err().and_then(Failure::carried), Some(Failure::SongDamaged));
}

#[test]
fn good_packets_that_give_no_sound_end_too() {
    let base = encode_ogg_sine(22_050, 1, &[440.0], 1024, 64_000, &[]);
    let good = extract_audio_packets(&base).swap_remove(1);
    let serial = 0x0102_0304;
    let mut bytes = Vec::new();
    let comment = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    write_ogg_page(&mut bytes, 0x02, 0, serial, 0, &[make_ident_packet(22_050, 1, 64_000)]);
    write_ogg_page(&mut bytes, 0x00, 0, serial, 1, &[comment, build_setup_packet(128)]);
    // After each bad packet the good one starts anew.
    let pair = [vec![0xFF; 32], good];
    for seq in 2..2002 {
        write_ogg_page(&mut bytes, 0, 512, serial, seq, &pair);
    }
    let fs = Counting::on("ogg-no-sound");
    let played = drain_checked(&mut opened(&fs, &bytes));
    assert_eq!(played.as_ref().err().and_then(Failure::carried), Some(Failure::SongDamaged));
}

/// Header packets on pages of up to `parts` parts.
fn write_packets(out: &mut Vec<u8>, serial: u32, packets: &[Vec<u8>], parts: usize) {
    let lacing = packets
        .iter()
        .flat_map(|packet| std::iter::repeat_n(255, packet.len() / 255).chain([(packet.len() % 255) as u8]));
    let (lacing, body) = (lacing.collect::<Vec<u8>>(), packets.concat());
    let (mut at, mut is_inside) = (0, false);
    for (seq, page) in (1..).zip(lacing.chunks(parts)) {
        let size: usize = page.iter().map(|&part| usize::from(part)).sum();
        write_raw_page(out, u8::from(is_inside), 0, serial, seq, page, &body[at..at + size]);
        at += size;
        is_inside = page.last() == Some(&255);
    }
}

/// A song whose `comment` fills pages of `parts` parts.
fn commented(comment: Vec<u8>, parts: usize) -> Vec<u8> {
    let (rate, serial) = (22_050, 0x1234_5678);
    let base = encode_ogg_sine(rate, 1, &[440.0], LENGTH, 64_000, &[]);
    let audio = page_spans(&base).into_iter().find(|&(from, _)| u64_le(&base[from..], 6).unwrap() > 0).unwrap().0;
    let mut bytes = Vec::new();
    write_ogg_page(&mut bytes, 0x02, 0, serial, 0, &[make_ident_packet(rate, 1, 64_000)]);
    write_packets(&mut bytes, serial, &[comment, build_setup_packet(128)], parts);
    bytes.extend(&base[audio..]);
    bytes
}

#[test]
fn a_large_cover_is_passed_in_few_reads_whatever_its_pages() {
    let picture = [b"METADATA_BLOCK_PICTURE=".as_slice(), &vec![b'Q'; 2 * MIB]].concat();
    let length = (picture.len() as u32).to_le_bytes();
    let comment = [b"\x03vorbis\x03\0\0\0kgb\x01\0\0\0".as_slice(), &length, &picture, &[1]].concat();
    let counts = [("small", 16), ("large", 255)].map(|(name, parts)| {
        let fs = Counting::on(&format!("ogg-cover-{name}"));
        let mut decoder = opened(&fs, &commented(comment.clone(), parts));
        let to_open = fs.reads();
        assert_eq!(drain_checked(&mut decoder).unwrap().len(), LENGTH, "{name}");
        let before = fs.reads();
        assert_eq!(probe(fs.open("/song.ogg").unwrap().as_mut()).unwrap().0.frames, Some(LENGTH as u64), "{name}");
        (to_open, fs.reads() - before)
    });
    assert!(counts.iter().all(|&(to_open, for_tags)| to_open.max(for_tags) < 48), "{counts:?}");
}

#[test]
fn a_song_with_a_large_comment_opens_without_reading_it() {
    let plain = b"\x03vorbis\x03\0\0\0kgb\0\0\0\0\x01".to_vec();
    let large = [plain.clone(), vec![0x5A; 8 * MIB]].concat();
    for (name, comment) in [("plain", plain), ("large", large)] {
        let bytes = commented(comment, 255);
        let fs = Counting::on(&format!("ogg-comment-{name}"));
        let mut decoder = opened(&fs, &bytes);
        assert!(fs.bytes() < MIB, "{name}: {} read", fs.bytes());
        assert_eq!(drain_checked(&mut decoder).unwrap().len(), LENGTH, "{name}");
    }
}
