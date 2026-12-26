//! Valid blocks coded in ways the decoder does not know.

use std::sync::Arc;

use super::super::*;
use super::bounds::{LENGTH, RATE, heads, sample};
use super::{FlacSpec, crc16, encode_flac};
use crate::failure::Failure;
use crate::music::player::{Command, Event, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put};
use crate::platform::Fs;

const BLOCK: usize = 4096;

#[derive(Clone, Copy, Debug)]
enum Coding {
    /// The rests written out whole, not as Rice codes.
    Escape,
    /// A prediction moved left, not right.
    Shift,
}

/// Bits put together, the highest first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.0.extend((0..count).rev().map(|bit| value >> bit & 1 != 0));
    }

    fn bytes(&self) -> Vec<u8> {
        let byte = |bits: &[bool]| (0..8).fold(0, |all, at| all << 1 | u8::from(bits.get(at) == Some(&true)));
        self.0.chunks(8).map(byte).collect()
    }
}

/// The block from `from` on; one level under `Shift`.
fn coded(coding: Coding, from: usize) -> Vec<u8> {
    let mut bits = Bits::default();
    match coding {
        Coding::Escape => {
            for (value, count) in [(0x10, 8), (0, 2), (0, 4), (0xF, 4), (16, 5)] {
                bits.put(value, count);
            }
            (from..from + BLOCK).for_each(|at| bits.put(u32::from(sample(at) as u16), 16));
        }
        Coding::Shift => {
            for (value, count) in [(0x40, 8), (0, 16), (1, 4), (0x1F, 5), (0, 2), (0, 2), (0, 4), (0, 4)] {
                bits.put(value, count);
            }
            (1..BLOCK).for_each(|_| bits.put(1, 1));
        }
    }
    bits.bytes()
}

/// A right song whose second half is coded so.
fn half_coded(coding: Coding) -> Vec<u8> {
    let samples: Vec<i32> = (0..LENGTH).map(|at| i32::from(sample(at))).collect();
    let spec = FlacSpec {
        rate: RATE,
        channels: 1,
        bits: 16,
        block_size: BLOCK as u16,
        with_seektable: false,
        with_picture: false,
        comments: &[],
    };
    let bytes = encode_flac(&samples, &spec);
    let heads = heads(&bytes);
    let half = heads.len() / 2;
    let mut song = bytes[..heads[half].0].to_vec();
    for (block, &(start, end)) in heads.iter().enumerate().skip(half) {
        let from = song.len();
        song.extend(&bytes[start..end]);
        song.extend(coded(coding, block * BLOCK));
        let sum = crc16(&song[from..]);
        song.extend(sum.to_be_bytes());
    }
    let last = heads.last().unwrap().1 + 1 + 2 * BLOCK + 2;
    song.extend(&bytes[last..]);
    song
}

#[test]
fn a_song_coded_in_a_way_not_known_is_not_called_damaged() {
    for coding in [Coding::Escape, Coding::Shift] {
        let fs = Counting::on(&format!("flac-unknown-{coding:?}"));
        put(&fs.card, "/song.flac", &half_coded(coding));
        let mut decoder = Flac::new();
        decoder.open(fs.open("/song.flac").unwrap()).unwrap();
        let mut out = vec![[0i16; 2]; 5000];
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        let sought = decoder.seek(LENGTH as u64 * 3 / 4);
        assert_eq!(sought.as_ref().err().and_then(Failure::carried), Some(Failure::SongUnsupported), "{coding:?}");
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        assert!(out.iter().enumerate().all(|(at, frame)| frame[0] == sample(5000 + at)), "{coding:?}: it moved");
        let cause = loop {
            if let Err(cause) = decoder.read(&mut out) {
                break cause;
            }
        };
        assert_eq!(Failure::carried(&cause), Some(Failure::SongUnsupported), "{coding:?}");
    }
}

#[test]
fn a_seek_into_blocks_not_known_plays_on_and_is_told() {
    for coding in [Coding::Escape, Coding::Shift] {
        let fs = Counting::on(&format!("flac-unknown-player-{coding:?}"));
        put(&fs.card, "/song.flac", &half_coded(coding));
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
        assert_eq!((view.status, view.elapsed), (Status::Playing, 2000), "{coding:?}");
        assert!((1000..2 * RATE as usize).all(|at| out.played[at][0] == sample(at)), "{coding:?}: the sound jumped");
        let events = player.take_events();
        assert!(
            matches!(&events[..], [Event::Failed { cause, .. }] if Failure::carried(cause) == Some(Failure::SongUnsupported)),
            "{coding:?}: {events:?}"
        );
    }
}
