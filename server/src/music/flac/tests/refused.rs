//! The player with songs that refuse a seek.

use std::sync::Arc;

use super::bounds::{Damage, half_damaged};
use crate::failure::Failure;
use crate::music::player::{Command, Event, Player};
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
