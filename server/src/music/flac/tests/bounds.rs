use std::sync::Arc;

use super::super::*;
use super::{FlacSpec, encode_flac};
use crate::failure::Failure;
use crate::music::player::{Command, Event, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put};
use crate::platform::Fs;

const RATE: u32 = 44_100;
const LENGTH: usize = 1_500_000;
const MIB: usize = 1024 * 1024;

fn sample(at: usize) -> i16 {
    (at % 25_000) as i16 - 12_500
}

/// A song whose second half is noise without one frame.
fn half_noise(with_seektable: bool) -> Vec<u8> {
    let samples: Vec<i32> = (0..LENGTH).map(|at| i32::from(sample(at))).collect();
    let spec = FlacSpec {
        rate: RATE,
        channels: 1,
        bits: 16,
        block_size: 4096,
        with_seektable,
        with_picture: false,
        comments: &[],
    };
    let mut bytes = encode_flac(&samples, &spec);
    let half = bytes.len() / 2;
    bytes[half..].fill(0x55);
    bytes
}

#[test]
fn a_seek_into_noise_reads_little_and_leaves_the_song_where_it_stood() {
    for with_seektable in [true, false] {
        let fs = Counting::on(&format!("flac-noise-{with_seektable}"));
        put(&fs.card, "/song.flac", &half_noise(with_seektable));
        let mut decoder = Flac::new();
        decoder.open(fs.open("/song.flac").unwrap()).unwrap();
        let mut out = vec![[0i16; 2]; 5000];
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        let before = fs.bytes();
        let sought = decoder.seek(LENGTH as u64 * 3 / 4);
        assert!(fs.bytes() - before < MIB, "table {with_seektable}: {} read", fs.bytes() - before);
        assert_eq!(sought.as_ref().err().and_then(Failure::carried), Some(Failure::SongDamaged));
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        let is_next = |(at, frame): (usize, &Frame)| frame[0] == sample(5000 + at);
        assert!(out.iter().enumerate().all(is_next), "table {with_seektable}: the song moved");
    }
}

#[test]
fn a_refused_seek_plays_on_without_a_gap_and_is_told() {
    let fs = Counting::on("flac-noise-player");
    put(&fs.card, "/song.flac", &half_noise(true));
    let song = Track { path: "/song.flac".into(), title: String::new(), detail: String::new(), millis: None };
    let (mut player, mut out) = (Player::new(), Fake::default());
    player.apply(Command::Play { tracks: Arc::new([song]), first: 0, seed: 1, start_ms: 0 }, &fs, &mut out);
    player.step(&fs, &mut out);
    out.play(RATE as usize);
    player.apply(Command::SeekTo(750), &fs, &mut out);
    player.step(&fs, &mut out);
    out.play(RATE as usize);
    player.step(&fs, &mut out);
    let view = player.view(&out);
    assert_eq!((view.status, view.elapsed), (Status::Playing, 2000));
    let steady = 1000..2 * RATE as usize;
    assert!(steady.clone().all(|at| out.played[at][0] == sample(at)), "the sound jumped");
    let events = player.take_events();
    assert!(
        matches!(&events[..], [Event::Failed { cause, .. }] if Failure::carried(cause) == Some(Failure::SongDamaged)),
        "{events:?}"
    );
}
