use std::sync::Arc;

use super::*;
use crate::config::DEFAULT_MUSIC_VOLUME;
use crate::failure::Failure;
use crate::host::HostFs;
use crate::music::queue::Track;
use crate::music::tests::{Fake, card, put, wav};

mod extra;
mod remap;
mod search;
mod staged;

const RATE: u32 = 8000;

/// A player, its card and output; time passes when told.
struct Bench {
    fs: HostFs,
    out: Fake,
    player: Player,
    tracks: Arc<[Track]>,
}

/// A song of `seconds` whose every sample is `level`.
fn level_song(level: i16, seconds: u32, rate: u32) -> Vec<u8> {
    wav(&vec![level; (rate * seconds) as usize], rate, 1, &[])
}

impl Bench {
    fn new(name: &str, songs: &[(&str, Vec<u8>)]) -> Bench {
        let fs = card(name);
        let tracks = songs
            .iter()
            .map(|(file, bytes)| {
                let path = format!("/music/{file}");
                put(&fs, &path, bytes);
                Track { path, title: (*file).to_string(), detail: String::new(), millis: None }
            })
            .collect();
        Bench { fs, out: Fake::default(), player: Player::new(), tracks }
    }

    /// Three songs of `seconds` at levels 100, 200 and 300.
    fn three(name: &str, seconds: u32) -> Bench {
        let songs: Vec<(String, Vec<u8>)> =
            (1..=3).map(|i| (format!("{i}.wav"), level_song(i * 100, seconds, RATE))).collect();
        let named: Vec<(&str, Vec<u8>)> = songs.iter().map(|(name, bytes)| (name.as_str(), bytes.clone())).collect();
        Bench::new(name, &named)
    }

    fn send(&mut self, command: Command) {
        self.player.apply(command, &self.fs, &mut self.out);
        self.player.step(&self.fs, &mut self.out);
    }

    fn play(&mut self, first: usize) {
        self.send(Command::Play { tracks: self.tracks.clone(), first, seed: 1, start_ms: 0 });
    }

    /// `frames` of time, then the sound thread's turn.
    fn tick(&mut self, frames: usize) {
        self.out.play(frames);
        self.player.step(&self.fs, &mut self.out);
    }

    fn view(&self) -> View {
        self.player.view(&self.out)
    }

    /// Levels after skipping the 5 ms start fade-in ramp.
    fn steady_levels(&self) -> Vec<(i16, usize)> {
        let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
        let mut runs: Vec<(i16, usize)> = Vec::new();
        for frame in self.out.played.iter().skip(ramp) {
            match runs.last_mut() {
                Some((level, count)) if *level == frame[0] => *count += 1,
                _ => runs.push((frame[0], 1)),
            }
        }
        runs
    }
}

#[test]
fn songs_play_in_turn_without_a_gap_and_sleep_waits_for_the_end() {
    let mut bench = Bench::three("player-turn", 1);
    bench.play(0);
    let mut seen = Vec::new();
    for _ in 0..40 {
        let view = bench.view();
        seen.push((view.now, view.keeps_awake()));
        if view.status == Status::Stopped {
            break;
        }
        bench.tick(1000);
    }
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    assert_eq!(bench.out.played.len(), 24_000);
    assert_eq!(bench.out.played[0], [0, 0]);
    assert_eq!(bench.steady_levels(), [(100, 8000 - ramp), (200, 8000), (300, 8000)]);
    assert_eq!(bench.out.silent, 0);
    assert_eq!(bench.player.underruns(), 0);
    // Awake across songs; asleep once the queue ends.
    let last = seen.pop().unwrap();
    assert_eq!(last, (None, false));
    assert!(seen.iter().all(|(_, awake)| *awake), "{seen:?}");
    for song in 0..3 {
        assert!(seen.iter().any(|(now, _)| *now == Some(song)));
    }
}

#[test]
fn a_pause_lets_the_console_sleep_and_play_goes_on() {
    let mut bench = Bench::three("player-pause", 2);
    bench.play(1);
    bench.tick(4000);
    bench.send(Command::Toggle);
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    assert!(!bench.view().keeps_awake() && bench.view().is_live());
    assert!(bench.out.paused);
    let elapsed = bench.view().elapsed;
    bench.tick(4000);
    assert_eq!(bench.view().elapsed, elapsed);
    bench.send(Command::Toggle);
    assert!(bench.view().keeps_awake());
    assert_eq!(elapsed, 500);
}

#[test]
fn a_broken_song_in_the_middle_is_logged_and_the_queue_goes_on() {
    let songs = [
        ("1.wav", level_song(100, 1, RATE)),
        ("2.mp3", vec![0x55; 3000]),
        ("3.opus", vec![0; 10]),
        ("4.wav", level_song(400, 1, RATE)),
    ];
    let mut bench = Bench::new("player-broken", &songs);
    bench.play(0);
    for _ in 0..30 {
        bench.tick(1000);
    }
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    assert_eq!(bench.out.played.len(), 16_000);
    assert_eq!(bench.steady_levels(), [(100, 8000 - ramp), (400, 8000)]);
    let failed: Vec<(String, Option<Failure>)> = bench
        .player
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Failed { path, cause } => Some((path, Failure::carried(&cause))),
            Event::FailedMore { .. } | Event::Starved { .. } => None,
        })
        .collect();
    assert_eq!(
        failed,
        [
            ("/music/2.mp3".to_string(), Some(Failure::SongDamaged)),
            ("/music/3.opus".to_string(), Some(Failure::SongUnsupported)),
        ]
    );
    assert_eq!(bench.view().status, Status::Stopped);
}

#[test]
fn seeks_stop_at_the_start_and_past_the_end_move_on() {
    let mut bench = Bench::three("player-seek", 3);
    bench.play(0);
    bench.tick(8000);
    bench.send(Command::SeekBy(-10_000));
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(0), 0));
    bench.send(Command::SeekTo(500));
    assert_eq!(bench.view().elapsed, 1500);
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(1), 0));
    // Scrubbing to 1000‰ clamps near the track's end.
    bench.send(Command::SeekTo(1000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(1), 2000));
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(2), 0));
    // On the final track with Repeat::Off, seeks stay live.
    bench.send(Command::SeekTo(1000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(2), 2000));
    assert!(bench.view().keeps_awake());
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().status, bench.view().now), (Status::Playing, Some(2)));
    assert!(bench.view().keeps_awake());
    // Under Repeat song, past the end restarts it.
    bench.play(1);
    bench.send(Command::Repeat);
    bench.send(Command::Repeat);
    assert_eq!(bench.view().repeat, Repeat::Song);
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(1), 0));
}

#[test]
fn seek_past_end_on_single_track_stays_live_and_clamps() {
    let songs = [("only.wav", level_song(100, 5, RATE))];
    let mut bench = Bench::new("player-single-seek", &songs);
    bench.play(0);
    bench.send(Command::SeekTo(1000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 4000));
    assert!(bench.view().keeps_awake());
    // Inside final second, +10s plays on without jumping back.
    bench.tick(4000);
    assert_eq!(bench.view().elapsed, 4500);
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 4500));
    // Earlier in track, +10s clamps to final playable second.
    bench.send(Command::SeekTo(0));
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 4000));
    // Paused single track also stays live under tail seeks.
    bench.send(Command::Toggle);
    bench.send(Command::SeekTo(1000));
    bench.send(Command::SeekBy(10_000));
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    assert!(bench.view().is_live());
}

#[test]
fn previous_goes_back_a_song_only_near_its_start() {
    let mut bench = Bench::three("player-previous", 5);
    bench.play(1);
    bench.tick(32_000);
    bench.send(Command::Previous);
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(1), 0));
    bench.send(Command::Previous);
    assert_eq!(bench.view().now, Some(0));
    bench.send(Command::Previous);
    assert_eq!(bench.view().now, Some(0));
    bench.send(Command::Next);
    bench.send(Command::Next);
    assert_eq!(bench.view().now, Some(2));
    bench.send(Command::Next);
    assert_eq!(bench.view().status, Status::Stopped);
}

#[test]
fn a_closed_lid_without_headphones_pauses_until_it_opens() {
    let mut bench = Bench::three("player-lid", 2);
    bench.play(0);
    bench.send(Command::Lid { is_closed: true, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Lid));
    assert!(bench.out.paused && !bench.view().keeps_awake());
    // No key brings the speakers back while it stays closed.
    bench.send(Command::Toggle);
    assert_eq!(bench.view().status, Status::Paused(Hold::Lid));
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view().status, Status::Playing);
    assert!(!bench.out.paused);
    // A pause by hand stays when the lid opens.
    bench.send(Command::Toggle);
    bench.send(Command::Lid { is_closed: true, has_headphones: false });
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    // Play pressed under a closed lid holds for the lid.
    bench.send(Command::Lid { is_closed: true, has_headphones: false });
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(bench.view().status, Status::Paused(Hold::Lid));
}

#[test]
fn the_home_menu_pauses_in_place_and_nothing_resumes_by_itself() {
    let mut bench = Bench::three("player-home", 3);
    bench.play(0);
    bench.tick(12_000);
    bench.send(Command::Suspend);
    let view = bench.view();
    assert_eq!((view.status, view.now), (Status::Paused(Hold::Asked), Some(0)));
    bench.tick(16_000);
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view(), view);
    bench.send(Command::Toggle);
    bench.tick(1000);
    assert_eq!(bench.view().elapsed, view.elapsed + 125);
}

#[test]
fn running_dry_is_counted_and_logged() {
    let mut bench = Bench::three("player-dry", 10);
    bench.play(0);
    let queued = bench.out.queued();
    bench.out.play(queued + 500);
    bench.player.step(&bench.fs, &mut bench.out);
    assert_eq!(bench.player.underruns(), 1);
    assert!(bench.out.silent > 0);
    let starved = bench
        .player
        .take_events()
        .into_iter()
        .any(|event| matches!(event, Event::Starved { path } if path == "/music/1.wav"));
    assert!(starved);
}

#[test]
fn a_new_rate_waits_for_the_old_one_to_drain() {
    let songs = [("slow.wav", level_song(100, 1, 8000)), ("fast.wav", level_song(200, 1, 16000))];
    let mut bench = Bench::new("player-rate", &songs);
    bench.play(0);
    assert_eq!(bench.out.rate, Some(8000));
    for _ in 0..40 {
        bench.tick(1000);
    }
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    assert_eq!(bench.out.played.len(), 24_000);
    assert_eq!(bench.steady_levels(), [(100, 8000 - ramp), (200, 16000)]);
    assert_eq!(bench.out.rate, Some(16000));
    assert_eq!(bench.player.underruns(), 0);
}

#[test]
fn the_view_names_the_song_place_and_what_comes_next() {
    let mut bench = Bench::three("player-view", 2);
    bench.play(1);
    let view = bench.view();
    assert_eq!((view.now, view.place, view.length, view.next), (Some(1), (1, 3), Some(2000), [Some(2), None, None]));
    assert_eq!(view.format.map(|format| format.codec), Some(super::super::Codec::Wav));
    bench.send(Command::Repeat);
    assert_eq!(bench.view().next, [Some(2), Some(0), None]);
    bench.send(Command::Shuffle);
    assert!(bench.view().shuffle);
    bench.send(Command::Stop);
    assert_eq!(
        bench.view(),
        View { shuffle: true, repeat: Repeat::Folder, volume: DEFAULT_MUSIC_VOLUME, ..View::default() }
    );
}
