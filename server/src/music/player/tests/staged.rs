//! Unit tests for staged reshuffle wraps and tail-seek edges.

use std::sync::Arc;

use super::{Bench, RATE, level_song};
use crate::music::player::feed::tail_frame;
use crate::music::player::{Command, Hold, Player, Status, UPCOMING};
use crate::music::queue::{Repeat, Track};
use crate::music::tests::{Counting, Fake, put, wav};

/// Starts a shuffled repeating bench on its final track.
fn staged_final_round(name: &str) -> (Bench, usize, usize) {
    let songs: Vec<(String, Vec<u8>)> =
        (0..6).map(|idx| (format!("{idx}.wav"), level_song((idx as i16 + 1) * 100, 4, RATE))).collect();
    let named: Vec<(&str, Vec<u8>)> = songs.iter().map(|(file, bytes)| (file.as_str(), bytes.clone())).collect();
    let mut bench = Bench::new(name, &named);
    bench.send(Command::Shuffle);
    bench.send(Command::Repeat);
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 17, start_ms: 0 });
    for _ in 0..5 {
        bench.send(Command::Next);
    }
    let final_track = bench.view().now.unwrap();
    assert_eq!(bench.view().place, (5, 6));
    // Advance so final track plays while round 1 buffers.
    bench.tick(18_000);
    assert_eq!(bench.view().now, Some(final_track));
    assert_eq!(bench.view().place, (5, 6));
    let next_track = bench.view().next[0].unwrap();
    assert_ne!(next_track, final_track);
    assert!(bench.out.queued() > 14_000, "next round must already be buffered");
    (bench, final_track, next_track)
}

#[test]
fn staged_reshuffle_keeps_final_place_until_ring_drains() {
    let (mut bench, final_track, next_track) = staged_final_round("player-staged-drain");
    // Remaining final-track blocks keep place 6 of 6.
    for _ in 0..20 {
        let view = bench.view();
        if view.now == Some(final_track) {
            assert_eq!(view.place, (5, 6));
            assert_eq!(view.next[0], Some(next_track));
            bench.tick(2000);
        } else {
            assert_eq!(view.now, Some(next_track));
            assert_eq!(view.place, (0, 6));
            assert_eq!(bench.player.underruns(), 0);
            return;
        }
    }
    panic!("ring did not transition into round 1");
}

#[test]
fn staged_reshuffle_manual_next_and_reorders_stay_consistent() {
    // Manual Next skips directly to the staged next-round track.
    let (mut bench, _, next_track) = staged_final_round("player-staged-next");
    bench.send(Command::Next);
    assert_eq!((bench.view().now, bench.view().place), (Some(next_track), (0, 6)));
    // Turning shuffle off discards staged order and goes linear.
    let (mut bench, final_track, _) = staged_final_round("player-staged-unshuffle");
    bench.send(Command::SetShuffle(false));
    assert_eq!((bench.view().now, bench.view().place), (Some(final_track), (final_track, 6)));
    let linear_next = (final_track + 1) % 6;
    for _ in 0..20 {
        bench.tick(2000);
        if bench.view().now != Some(final_track) {
            break;
        }
    }
    assert_eq!((bench.view().now, bench.view().place), (Some(linear_next), (linear_next, 6)));
    // Repeat Off flushes staged round 1 and stops.
    let (mut bench, final_track, _) = staged_final_round("player-staged-repeat-off");
    bench.send(Command::Repeat);
    bench.send(Command::Repeat);
    assert_eq!(bench.view().repeat, Repeat::Off);
    assert_eq!((bench.view().now, bench.view().place), (Some(final_track), (5, 6)));
    assert_eq!(bench.view().next, [None; UPCOMING]);
    for _ in 0..20 {
        if bench.view().status == Status::Stopped {
            break;
        }
        bench.tick(2000);
    }
    assert_eq!(bench.view().status, Status::Stopped);
}

#[test]
fn unshuffle_flushes_staged_round_even_when_next_track_matches() {
    // Two 8s tracks: only round 1 track 0 buffers next.
    let songs = [("0.wav", level_song(100, 8, RATE)), ("1.wav", level_song(200, 8, RATE))];
    let mut bench = Bench::new("player-staged-same-next", &songs);
    bench.send(Command::Shuffle);
    bench.send(Command::Repeat);
    bench.play(0);
    bench.send(Command::Next);
    assert_eq!((bench.view().now, bench.view().place), (Some(1), (1, 2)));
    // Advance 4s so round 1 track 0 buffers.
    bench.tick(32_000);
    assert_eq!((bench.view().now, bench.view().place, bench.view().next[0]), (Some(1), (1, 2), Some(0)));
    assert!(bench.player.queue.as_ref().unwrap().order_for(1).is_some());
    assert_eq!(bench.player.feed.map(|feed| (feed.track, feed.round)), Some((0, 1)));
    // Linear next matches track 0, yet round differs.
    let clears = bench.out.clears;
    bench.send(Command::SetShuffle(false));
    assert_eq!(bench.out.clears, clears + 1, "staged round 1 block must flush");
    assert!(bench.player.queue.as_ref().unwrap().order_for(1).is_none());
    for _ in 0..20 {
        bench.tick(2000);
        if bench.view().now == Some(0) {
            assert_eq!(bench.view().place, (0, 2));
            return;
        }
    }
    panic!("did not advance to linear track 0");
}

#[test]
fn rapid_multi_wrap_commits_each_round_in_order() {
    // 0.5s tracks fit several shuffled rounds in one ring.
    let short = |level: i16| wav(&vec![level; 4000], RATE, 1, &[]);
    let songs = [("0.wav", short(100)), ("1.wav", short(200))];
    let mut bench = Bench::new("player-rapid-wrap", &songs);
    bench.send(Command::Shuffle);
    bench.send(Command::Repeat);
    bench.play(0);
    assert!(bench.player.queue.as_ref().unwrap().order_for(2).is_some());
    let mut transitions = Vec::new();
    let mut last = (bench.view().now, bench.view().place);
    transitions.push(last);
    for _ in 0..40 {
        bench.tick(1000);
        let cur = (bench.view().now, bench.view().place);
        if cur != last {
            transitions.push(cur);
            last = cur;
        }
    }
    assert!(transitions.len() >= 6, "expected multiple wraps: {transitions:?}");
    for pair in transitions.windows(2) {
        assert_ne!(pair[0].0, pair[1].0, "no repeated track across wrap");
        assert_eq!((pair[0].1.0 + 1) % 2, pair[1].1.0);
    }
    assert_eq!(bench.player.underruns(), 0);
}

#[test]
fn in_place_seek_on_final_track_clears_staged_rounds() {
    // 3s tracks reopen track 1 inside round 1.
    let fs = Counting::on("player-inplace-staged");
    put(&fs.card, "/music/0.wav", &level_song(100, 3, RATE));
    put(&fs.card, "/music/1.wav", &level_song(200, 3, RATE));
    let tracks: Arc<[Track]> = Arc::new([
        Track { path: "/music/0.wav".into(), title: "0".into(), detail: String::new(), millis: None },
        Track { path: "/music/1.wav".into(), title: "1".into(), detail: String::new(), millis: None },
    ]);
    let mut player = Player::new();
    let mut out = Fake::default();
    for command in
        [Command::Shuffle, Command::Repeat, Command::Play { tracks, first: 0, seed: 5, start_ms: 0 }, Command::Next]
    {
        player.apply(command, &fs, &mut out);
        player.step(&fs, &mut out);
    }
    assert_eq!(player.view(&out).now, Some(1));
    assert_eq!(player.open_track, Some(1));
    assert!(player.queue.as_ref().unwrap().order_for(1).is_some());
    let opens = fs.opens();
    // Seek backward in place without reopening the file.
    player.apply(Command::SeekTo(250), &fs, &mut out);
    assert_eq!(fs.opens(), opens, "must take in-place seek fast path");
    assert!(player.queue.as_ref().unwrap().order_for(1).is_none(), "staged rounds must clear");
    player.step(&fs, &mut out);
    assert_eq!((player.view(&out).now, player.view(&out).place), (Some(1), (1, 2)));
}

#[test]
fn tail_seek_handles_short_zero_and_unknown_frame_tracks() {
    assert_eq!(tail_frame(0, RATE), 0);
    assert_eq!(tail_frame(1, RATE), 0);
    assert_eq!(tail_frame(4000, RATE), 2000);
    // Short 0.5s track clamps to midpoint 250 ms.
    let short_wav = wav(&vec![100; 4000], RATE, 1, &[]);
    let songs = [("short.wav", short_wav)];
    let mut bench = Bench::new("player-short-tail", &songs);
    bench.play(0);
    bench.send(Command::SeekTo(1000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 250));
    bench.send(Command::SeekTo(0));
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 250));
    bench.tick(1000);
    assert_eq!(bench.view().elapsed, 375);
    bench.send(Command::SeekBy(10_000));
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 375));
    // Zero-frame paused final track stays live without panicking.
    bench.send(Command::Toggle);
    bench.player.drop_sound(&mut bench.out);
    bench.player.heard.as_mut().unwrap().format.frames = Some(0);
    bench.player.apply(Command::SeekTo(1000), &bench.fs, &mut bench.out);
    bench.player.apply(Command::SeekBy(10_000), &bench.fs, &mut bench.out);
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    // Unknown-length track treats SeekTo(1000) as a live no-op.
    let long = [("stream.wav", level_song(100, 4, RATE))];
    let mut bench = Bench::new("player-unknown-frames", &long);
    bench.play(0);
    bench.send(Command::Toggle);
    bench.player.drop_sound(&mut bench.out);
    bench.player.heard.as_mut().unwrap().format.frames = None;
    bench.player.apply(Command::SeekTo(1000), &bench.fs, &mut bench.out);
    assert_eq!((bench.view().status, bench.view().elapsed), (Status::Paused(Hold::Asked), 0));
    bench.player.apply(Command::SeekBy(10_000), &bench.fs, &mut bench.out);
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
}
