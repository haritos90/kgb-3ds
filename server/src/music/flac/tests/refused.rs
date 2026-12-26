//! The player with songs that refuse a seek.

use std::sync::Arc;

use super::bounds::{Damage, LENGTH, RATE, half_damaged, sample};
use super::{FlacSpec, encode_flac};
use crate::failure::Failure;
use crate::music::player::{Command, Event, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put};

/// A player and the songs on its card.
struct Bench {
    fs: Counting,
    player: Player,
    out: Fake,
    tracks: Arc<[Track]>,
}

impl Bench {
    /// `count` songs, each damaged from its middle on.
    fn damaged(name: &str, damage: Damage, count: usize) -> Bench {
        let song = half_damaged(damage, true);
        Bench::of(name, &vec![song; count])
    }

    fn of(name: &str, songs: &[Vec<u8>]) -> Bench {
        let fs = Counting::on(name);
        let track = |(at, bytes): (usize, &Vec<u8>)| {
            let path = format!("/{at}.flac");
            put(&fs.card, &path, bytes);
            Track { path, title: String::new(), detail: String::new(), millis: None }
        };
        let tracks = songs.iter().enumerate().map(track).collect();
        Bench { fs, player: Player::new(), out: Fake::default(), tracks }
    }

    fn play(&mut self, start_ms: u64) {
        self.send(Command::Play { tracks: self.tracks.clone(), first: 0, seed: 1, start_ms });
    }

    fn send(&mut self, command: Command) {
        self.player.apply(command, &self.fs, &mut self.out);
        self.turn(0);
    }

    fn turn(&mut self, frames: usize) {
        self.out.play(frames);
        self.player.step(&self.fs, &mut self.out);
    }

    /// The songs that failed since the last look.
    fn failed(&mut self) -> Vec<String> {
        let failed = self.player.take_events().into_iter().map(|event| match event {
            Event::Failed { path, cause } => {
                assert_eq!(Failure::carried(&cause), Some(Failure::SongDamaged));
                path
            }
            other => panic!("{other:?}"),
        });
        failed.collect()
    }
}

#[test]
fn a_song_that_refuses_seeks_is_named_once() {
    let mut bench = Bench::damaged("flac-refused-often", Damage::Noise, 2);
    bench.play(0);
    for _ in 0..2 {
        for permille in [600, 700, 800, 900] {
            bench.send(Command::SeekTo(permille));
            bench.turn(1000);
        }
        bench.send(Command::Next);
    }
    assert_eq!(bench.failed(), ["/0.flac", "/1.flac"]);
}

#[test]
fn a_seek_refused_after_the_next_song_opened_keeps_what_waits() {
    for damage in [Damage::Noise, Damage::Escape] {
        let next = |at: usize| (at % 9000) as i16 + 14_000;
        let samples: Vec<i32> = (0..60_000).map(|at| i32::from(next(at))).collect();
        let spec = FlacSpec {
            rate: RATE,
            channels: 1,
            bits: 16,
            block_size: 4096,
            with_seektable: true,
            with_picture: false,
            comments: &[],
        };
        let songs = [half_damaged(damage, true), encode_flac(&samples, &spec)];
        let mut bench = Bench::of(&format!("flac-refused-late-{damage:?}"), &songs);
        bench.play(0);
        while bench.failed().is_empty() {
            bench.turn(4096);
        }
        for permille in [750, 800] {
            bench.send(Command::SeekTo(permille));
            assert_eq!(bench.player.view(&bench.out).now, Some(0), "{damage:?}: the song heard is shown");
        }
        assert_eq!(bench.failed(), ["/0.flac"], "{damage:?}");
        while bench.player.status() == Status::Playing {
            bench.turn(4096);
        }
        // The damaged song's good part, then the next song.
        let ended = bench.out.played.iter().position(|frame| frame[0] == next(0)).unwrap();
        assert!((1000..ended).all(|at| bench.out.played[at][0] == sample(at)), "{damage:?}: the sound jumped");
        assert!((LENGTH / 2 - 8192..=LENGTH / 2).contains(&ended), "{damage:?}: {ended} played");
        let rest = &bench.out.played[ended..];
        assert_eq!(rest.len(), samples.len(), "{damage:?}");
        assert!(rest.iter().enumerate().all(|(at, frame)| frame[0] == next(at)), "{damage:?}: the next song broke");
    }
}

#[test]
fn a_seek_back_still_answers_once_the_next_song_is_open() {
    let mut bench = Bench::damaged("flac-seek-late", Damage::Noise, 2);
    bench.play(0);
    while bench.failed().is_empty() {
        bench.turn(4096);
    }
    let before = bench.out.played.len();
    bench.send(Command::SeekTo(250));
    bench.turn(RATE as usize);
    assert_eq!(bench.player.view(&bench.out).now, Some(0));
    let steady = 1000..RATE as usize;
    assert!(steady.clone().all(|at| bench.out.played[before + at][0] == sample(LENGTH / 4 + at)));
    assert!(bench.failed().is_empty());
}

#[test]
fn a_song_resumed_in_its_damaged_part_begins_near_it() {
    let mut bench = Bench::damaged("flac-resume-damaged", Damage::Noise, 1);
    let millis = |frames: usize| frames as u64 * 1000 / u64::from(RATE);
    bench.play(millis(LENGTH / 4 * 3));
    let elapsed = bench.player.view(&bench.out).elapsed;
    assert!((millis(LENGTH / 2 - LENGTH / 12)..millis(LENGTH / 2)).contains(&elapsed), "{elapsed} ms");
    // The seek refused, then the damage reached.
    assert_eq!(bench.failed(), ["/0.flac"; 2]);
}

#[test]
fn a_refused_start_shows_the_place_it_stands_at() {
    const BLOCK: usize = 4096;
    const BLOCKS: usize = 120;
    // One number, one channel, 16 bits: each block as long.
    const BLOCK_BYTES: usize = 6 + 1 + 2 * BLOCK + 2;
    let level = |block: usize| block as i16 * 100;
    let samples: Vec<i32> = (0..BLOCKS * BLOCK).map(|at| i32::from(level(at / BLOCK))).collect();
    let spec = FlacSpec {
        rate: 8000,
        channels: 1,
        bits: 16,
        block_size: BLOCK as u16,
        with_seektable: true,
        with_picture: false,
        comments: &[],
    };
    let mut song = encode_flac(&samples, &spec);
    let first = song.len() - BLOCKS * BLOCK_BYTES;
    let block = |at: usize| first + at * BLOCK_BYTES;
    // Block 90 lies in place of the fifth; noise follows.
    song.copy_within(block(90)..block(91), block(5));
    song[block(9)..].fill(0x55);
    let mut bench = Bench::of("flac-refused-place", &[song]);
    let millis = |block: usize| (block * BLOCK) as u64 / 8;
    bench.play(millis(80));
    assert_eq!(bench.player.view(&bench.out).elapsed, millis(90));
    bench.turn(BLOCK);
    assert_eq!(bench.out.played[BLOCK / 2][0], level(90));
}
