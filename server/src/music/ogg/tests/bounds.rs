use super::super::page::OGG_MAGIC;
use super::super::*;
use super::edge::{extract_audio_packets, make_ident_packet};
use super::resync::{drain_checked, page_spans};
use super::{build_setup_packet, encode_ogg_sine, write_ogg_page};
use crate::failure::Failure;
use crate::music::tests::{Counting, put};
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
