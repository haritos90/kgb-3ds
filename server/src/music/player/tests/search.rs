//! Songs that do not open, passed a few a turn.

use std::sync::Arc;

use super::{RATE, level_song};
use crate::music::player::{Command, Event, Hold, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put, wav};

/// Most songs opened between two looks at the commands.
const OPENS: usize = 8;

/// A player whose card counts the songs it opens.
struct Search {
    fs: Counting,
    out: Fake,
    player: Player,
    tracks: Arc<[Track]>,
}

impl Search {
    /// Songs as named; one without bytes is missing.
    fn new(name: &str, songs: impl IntoIterator<Item = Option<Vec<u8>>>) -> Search {
        let fs = Counting::on(name);
        let tracks = songs.into_iter().enumerate().map(|(at, bytes)| {
            let path = format!("/music/{at:03}.wav");
            if let Some(bytes) = bytes {
                put(&fs.card, &path, &bytes);
            }
            Track { path, title: at.to_string(), detail: String::new(), millis: None }
        });
        let tracks = tracks.collect();
        Search { fs, out: Fake::default(), player: Player::new(), tracks }
    }

    fn play(&mut self, start_ms: u64) {
        self.play_from(0, start_ms);
    }

    fn play_from(&mut self, first: usize, start_ms: u64) {
        self.apply(Command::Play { tracks: self.tracks.clone(), first, seed: 1, start_ms });
    }

    /// One command's turn, which opens only its share.
    fn apply(&mut self, command: Command) {
        let before = self.fs.opens();
        self.player.apply(command, &self.fs, &mut self.out);
        self.player.step(&self.fs, &mut self.out);
        assert!(self.fs.opens() - before <= OPENS, "{} opened", self.fs.opens() - before);
    }

    /// The sound thread's turn after `frames` of time.
    fn turn(&mut self, frames: usize) {
        self.out.play(frames);
        let before = self.fs.opens();
        self.player.step(&self.fs, &mut self.out);
        assert!(self.fs.opens() - before <= OPENS, "{} opened", self.fs.opens() - before);
    }

    fn turns(&mut self, count: usize) {
        for _ in 0..count {
            self.turn(1000);
        }
    }

    fn state(&self) -> (Status, Option<usize>) {
        let view = self.player.view(&self.out);
        (view.status, view.now)
    }
}

/// `bad` songs that are not there, then one that plays.
fn far(bad: usize) -> impl Iterator<Item = Option<Vec<u8>>> {
    std::iter::repeat_n(None, bad).chain([Some(level_song(100, 2, RATE))])
}

#[test]
fn a_command_is_taken_while_the_next_song_is_looked_for() {
    let mut search = Search::new("player-search-command", far(100));
    search.play(0);
    assert_eq!(search.state(), (Status::Playing, Some(OPENS)), "the song tried next is shown");
    search.turn(0);
    search.apply(Command::Toggle);
    assert_eq!(search.state(), (Status::Paused(Hold::Asked), Some(3 * OPENS)));
    // Paused, the search goes on without a sound.
    search.turn(0);
    assert_eq!(search.state(), (Status::Paused(Hold::Asked), Some(4 * OPENS)));
    search.apply(Command::Stop);
    let opens = search.fs.opens();
    search.turns(3);
    assert_eq!((search.state(), search.fs.opens()), ((Status::Stopped, None), opens));
}

#[test]
fn the_song_after_many_that_do_not_open_still_plays_from_its_start() {
    let mut search = Search::new("player-search-found", far(100));
    search.play(1000);
    search.turns(100 / OPENS + 1);
    assert_eq!(search.state(), (Status::Playing, Some(100)));
    assert!(!search.player.is_searching());
    search.turns(20);
    assert_eq!((search.state().0, search.out.played.len()), (Status::Stopped, 16_000));
    assert_eq!(search.fs.opens(), 101);
}

#[test]
fn a_queue_of_songs_that_do_not_open_ends_with_few_lines() {
    for repeats in 0..3 {
        let mut search = Search::new("player-search-none", std::iter::repeat_n(None, 100));
        (0..repeats).for_each(|_| search.apply(Command::Repeat));
        search.play(0);
        search.turns(100 / OPENS + 1);
        assert_eq!((search.state(), search.fs.opens()), ((Status::Stopped, None), 100));
        let events = search.player.take_events();
        let named = events.iter().filter(|event| matches!(event, Event::Failed { .. })).count();
        assert_eq!((named, events.len()), (OPENS, OPENS + 1));
        assert!(matches!(events.last(), Some(Event::FailedMore { songs: 92 })), "{events:?}");
    }
}

#[test]
fn songs_with_no_sound_in_them_end_even_under_repeat() {
    let silent = || Some(wav(&[], RATE, 1, &[]));
    let mut search = Search::new("player-search-silent", std::iter::repeat_with(silent).take(50));
    search.apply(Command::Repeat);
    search.play(0);
    search.turns(50 / OPENS + 2);
    assert_eq!(search.state(), (Status::Stopped, None));
    assert!(search.fs.opens() <= 51);
}

#[test]
fn a_song_plays_to_its_end_while_the_next_is_looked_for() {
    let songs = [Some(level_song(100, 1, RATE))].into_iter().chain(far(40));
    let mut search = Search::new("player-search-behind", songs);
    search.apply(Command::Repeat);
    search.play(0);
    assert_eq!(search.state(), (Status::Playing, Some(0)));
    search.turns(4);
    assert_eq!(search.state(), (Status::Playing, Some(0)), "the song heard is shown");
    // Back in the song heard, the search begins anew.
    search.player.apply(Command::SeekTo(0), &search.fs, &mut search.out);
    assert_eq!((search.state(), search.player.is_searching()), ((Status::Playing, Some(0)), false));
    search.turns(12);
    assert_eq!(search.state(), (Status::Playing, Some(41)));
    search.turns(16);
    assert_eq!((search.state(), search.player.underruns()), ((Status::Playing, Some(0)), 0), "around to the first");
}

#[test]
fn a_new_order_and_a_step_on_keep_the_search_whole() {
    let mut search = Search::new("player-search-shuffled", far(60));
    search.play(0);
    search.turns(2);
    search.apply(Command::Shuffle);
    search.turns(60 / OPENS + 1);
    assert_eq!(search.state(), (Status::Playing, Some(60)));

    let mut search = Search::new("player-search-next", far(60));
    search.play(0);
    for _ in 0..4 {
        search.apply(Command::Next);
    }
    search.turns(4);
    assert_eq!(search.state(), (Status::Playing, Some(60)));
    // Back over songs that do not open, and out.
    search.apply(Command::Previous);
    search.turns(60 / OPENS + 1);
    assert_eq!(search.state(), (Status::Stopped, None));
}

#[test]
fn a_new_order_is_searched_forwards_and_a_new_repeat_goes_on_backwards() {
    let mut search = Search::new("player-search-turned", far(40));
    search.play_from(40, 0);
    for _ in 0..2 {
        search.apply(Command::Previous);
        assert_eq!(search.state(), (Status::Playing, Some(40 - 1 - OPENS)));
        // The new order starts where the search stood.
        search.apply(Command::Shuffle);
        search.turns(40 / OPENS + 1);
        assert_eq!(search.state(), (Status::Playing, Some(40)));
        search.apply(Command::SetShuffle(false));
    }
    search.apply(Command::Previous);
    search.apply(Command::Repeat);
    search.turn(0);
    assert_eq!(search.state(), (Status::Playing, Some(40 - 1 - 3 * OPENS)));
}
