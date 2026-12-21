//! Unit tests for queue safety, handles, seeking and volume.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Bench, RATE, level_song};
use crate::music::millis_to_frames;
use crate::music::player::{Command, FADE_IN_MILLIS, Hold, Player, Start, Status};
use crate::music::queue::{Repeat, Track};
use crate::music::tests::{Counting, Fake, card, mp3, put, tone, wav};
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// Card wrapper tracking simultaneously open file handles.
struct LiveHandles {
    inner: crate::host::HostFs,
    live: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

struct LiveFile {
    inner: Box<dyn FileRead>,
    live: Arc<AtomicUsize>,
}

impl Drop for LiveFile {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::AcqRel);
    }
}

impl FileRead for LiveFile {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.inner.read_at(offset, buffer)
    }
}

impl Fs for LiveHandles {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.inner.open(path)?;
        let now = self.live.fetch_add(1, Ordering::AcqRel) + 1;
        self.peak.fetch_max(now, Ordering::AcqRel);
        Ok(Box::new(LiveFile { inner: file, live: self.live.clone() }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn queue_failure_does_not_hang_and_recovers_on_next_step() {
    let mut bench = Bench::three("player-queue-fail", 2);
    bench.out.fail_queue = 1;
    bench.play(0);
    // First fill failed; ring stayed empty without hanging.
    assert_eq!(bench.out.queued(), 0);
    assert_eq!(bench.view().status, Status::Playing);
    // Next step retries cleanly and finishes all three songs.
    for _ in 0..80 {
        if bench.view().status == Status::Stopped {
            break;
        }
        bench.tick(1000);
    }
    assert_eq!(bench.view().status, Status::Stopped);
    assert_eq!(bench.out.played.len(), 48_000);
}

#[test]
fn apply_drains_played_blocks_before_previous_and_seek() {
    let mut bench = Bench::three("player-drain-apply", 6);
    bench.play(1);
    // Advance output past 3 seconds without calling `step()`.
    bench.out.play(32_000);
    bench.player.apply(Command::Previous, &bench.fs, &mut bench.out);
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(1), 0));
    // Advance 2 s without `step()`, then seek +1 s.
    bench.player.step(&bench.fs, &mut bench.out);
    bench.out.play(16_000);
    bench.player.apply(Command::SeekBy(1000), &bench.fs, &mut bench.out);
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(1), 3000));
}

#[test]
fn start_and_seek_apply_linear_fade_in_while_gapless_stays_flat() {
    let mut bench = Bench::three("player-fade", 2);
    bench.play(0);
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    bench.tick(1000);
    assert_eq!(bench.out.played[0], [0, 0]);
    assert!(bench.out.played[ramp / 2][0] > 0 && bench.out.played[ramp / 2][0] < 100);
    assert_eq!(bench.out.played[ramp], [100, 100]);
    // Seeking applies a fresh clickless fade-in on the sought block.
    bench.out.played.clear();
    bench.send(Command::SeekTo(500));
    bench.tick(1000);
    assert_eq!(bench.out.played[0], [0, 0]);
    assert!(bench.out.played[ramp / 2][0] > 0 && bench.out.played[ramp / 2][0] < 100);
    assert_eq!(bench.out.played[ramp], [100, 100]);
}

#[test]
fn headphone_unplug_always_pauses_asked_and_never_blasts_speakers() {
    let mut bench = Bench::three("player-unplug", 2);
    bench.send(Command::Lid { is_closed: false, has_headphones: true });
    bench.play(0);
    assert_eq!(bench.view().status, Status::Playing);
    // Unplug with lid open pauses to Hold::Asked.
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    // Plug back in, resume, close lid -> keeps playing.
    bench.send(Command::Lid { is_closed: false, has_headphones: true });
    bench.send(Command::Toggle);
    bench.send(Command::Lid { is_closed: true, has_headphones: true });
    assert_eq!(bench.view().status, Status::Playing);
    // Unplug under closed lid -> Hold::Asked, never Hold::Lid!
    bench.send(Command::Lid { is_closed: true, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    // Toggle under closed lid without headphones keeps Hold::Asked.
    bench.send(Command::Toggle);
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
    // Opening the lid afterwards MUST stay paused.
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Asked));
}

#[test]
fn suspend_preserves_lid_hold_so_opening_lid_resumes() {
    let mut bench = Bench::three("player-suspend-lid", 2);
    bench.play(0);
    bench.send(Command::Lid { is_closed: true, has_headphones: false });
    assert_eq!(bench.view().status, Status::Paused(Hold::Lid));
    // Sleep hook sends Suspend while already held by lid.
    bench.send(Command::Suspend);
    assert_eq!(bench.view().status, Status::Paused(Hold::Lid));
    bench.send(Command::Lid { is_closed: false, has_headphones: false });
    assert_eq!(bench.view().status, Status::Playing);
}

#[test]
fn reorder_shuffle_off_preserves_heard_track_and_flushes_stale_next() {
    let songs: Vec<(String, Vec<u8>)> =
        (0..6).map(|i| (format!("{i}.wav"), level_song((i as i16 + 1) * 100, 1, RATE))).collect();
    let named: Vec<(&str, Vec<u8>)> = songs.iter().map(|(name, bytes)| (name.as_str(), bytes.clone())).collect();
    let mut bench = Bench::new("player-shuffle-off", &named);
    // Start shuffled on track 2 so next pre-buffers.
    bench.send(Command::Shuffle);
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 2, seed: 42, start_ms: 0 });
    let stale_next = bench.view().next[0].unwrap();
    assert_ne!(stale_next, 3, "seed should pick a shuffled next track");
    assert!(bench.out.queued() > 8000, "next shuffled track is pre-buffered");
    bench.tick(2000);
    // Turn shuffle off while track 2 still plays.
    bench.send(Command::Shuffle);
    assert!(!bench.view().shuffle);
    assert_eq!(bench.view().now, Some(2));
    assert_eq!(bench.view().place, (2, 6));
    // Natural progression reaches track 3, not stale shuffled next.
    for _ in 0..8 {
        bench.tick(1000);
        if bench.view().now != Some(2) {
            break;
        }
    }
    assert_eq!(bench.view().now, Some(3));
    // Seek stays in track 3; Next reaches track 4.
    bench.send(Command::SeekTo(500));
    assert_eq!((bench.view().now, bench.view().elapsed), (Some(3), 500));
    bench.send(Command::Next);
    assert_eq!(bench.view().now, Some(4));
}

#[test]
fn reorder_repeat_song_to_off_flushes_prebuffered_repeat_loop() {
    let mut bench = Bench::three("player-repeat-flush", 1);
    // Enable Repeat::Song before Play so loop two pre-buffers immediately.
    bench.send(Command::Repeat);
    bench.send(Command::Repeat);
    assert_eq!(bench.view().repeat, Repeat::Song);
    bench.play(0);
    assert!(bench.out.queued() > 8000, "repeat loop must be pre-buffered");
    bench.tick(1000);
    // Toggle Repeat::Song -> Off: buffered loop is flushed.
    bench.send(Command::Repeat);
    assert_eq!(bench.view().repeat, Repeat::Off);
    // Finish playback and confirm song 0 plays only once.
    for _ in 0..40 {
        if bench.view().status == Status::Stopped {
            break;
        }
        bench.tick(1000);
    }
    let song0_frames = bench.out.played.iter().filter(|frame| frame[0] == 100).count();
    let song1_frames = bench.out.played.iter().filter(|frame| frame[0] == 200).count();
    assert!(song0_frames <= 8000, "leaked repeat loop: {song0_frames} frames of song 0");
    assert_eq!(song1_frames, 8000);
}

#[test]
fn reorder_repeat_on_continues_when_prebuffered_next_reached_eof() {
    let songs = [("0.wav", level_song(100, 1, RATE)), ("1.wav", level_song(200, 1, RATE))];
    let mut bench = Bench::new("player-repeat-eof", &songs);
    bench.play(0);
    // Both songs fit in ring; feed hits EOF.
    assert_eq!(bench.out.queued(), 16_000);
    assert_eq!(bench.view().now, Some(0));
    bench.tick(2000);
    // Turn Repeat::Folder on while track 0 plays.
    bench.send(Command::Repeat);
    assert_eq!(bench.view().repeat, Repeat::Folder);
    let mut wrapped = false;
    let mut saw_second = false;
    for _ in 0..25 {
        bench.tick(1000);
        match bench.view().now {
            Some(1) => saw_second = true,
            Some(0) if saw_second => {
                wrapped = true;
                break;
            }
            _ => {}
        }
    }
    assert!(saw_second && wrapped, "should wrap to track 0 instead of stopping");
    assert_eq!(bench.view().status, Status::Playing);
}

#[test]
fn shuffle_repeat_and_volume_persist_across_stop_and_next_play() {
    let mut bench = Bench::three("player-persist-stop", 2);
    bench.play(0);
    bench.send(Command::Shuffle);
    bench.send(Command::Repeat);
    bench.send(Command::Volume(40));
    bench.send(Command::Stop);
    let stopped = bench.view();
    assert_eq!(
        (stopped.status, stopped.shuffle, stopped.repeat, stopped.volume),
        (Status::Stopped, true, Repeat::Folder, 40)
    );
    bench.play(1);
    let playing = bench.view();
    assert_eq!(
        (playing.status, playing.now, playing.shuffle, playing.repeat, playing.volume),
        (Status::Playing, Some(1), true, Repeat::Folder, 40)
    );
    assert!((bench.out.volume - 0.4).abs() < 1e-6);
}

#[test]
fn previous_skips_backward_past_damaged_tracks() {
    let songs = [("0.wav", level_song(100, 2, RATE)), ("1.mp3", vec![0x55; 2000]), ("2.wav", level_song(300, 2, RATE))];
    let mut bench = Bench::new("player-back-skip", &songs);
    bench.play(2);
    assert_eq!(bench.view().now, Some(2));
    bench.send(Command::Previous);
    assert_eq!(bench.view().now, Some(0));
    // Under Repeat::Folder, backward from 0 wraps past broken 1.
    bench.send(Command::Repeat);
    bench.send(Command::Previous);
    assert_eq!(bench.view().now, Some(2));
}

#[test]
fn in_place_seek_reuses_open_decoder_without_reopening_file() {
    for seconds in [6u32, 14] {
        let fs = Counting::on(&format!("player-inplace-seek-{seconds}"));
        put(&fs.card, "/music/a.wav", &level_song(100, seconds, RATE));
        let tracks: Arc<[Track]> =
            Arc::new([Track { path: "/music/a.wav".into(), title: "a".into(), detail: String::new(), millis: None }]);
        let mut player = Player::new();
        let mut out = Fake::default();
        player.apply(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 }, &fs, &mut out);
        player.step(&fs, &mut out);
        assert_eq!(fs.opens(), 1);
        for command in [Command::SeekTo(250), Command::SeekTo(750), Command::SeekBy(-1000)] {
            player.apply(command, &fs, &mut out);
            player.step(&fs, &mut out);
        }
        assert_eq!(fs.opens(), 1, "in-place seek must not reopen the file ({seconds}s)");
        assert_eq!(player.view(&out).elapsed, u64::from(seconds) * 750 - 1000);
    }
}

#[test]
fn decoders_close_all_releases_handles_on_stop_and_codec_switch() {
    let inner = card("player-handles");
    let mp3_bytes = mp3(&tone(44_100, 440.0, 0.3, 2), 44_100, 2, true);
    let wav_bytes = level_song(100, 1, RATE);
    put(&inner, "/music/a.mp3", &mp3_bytes);
    put(&inner, "/music/b.wav", &wav_bytes);
    let (live, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let fs = LiveHandles { inner, live: live.clone(), peak: peak.clone() };
    let tracks: Arc<[Track]> = Arc::new([
        Track { path: "/music/a.mp3".into(), title: "a".into(), detail: String::new(), millis: None },
        Track { path: "/music/b.wav".into(), title: "b".into(), detail: String::new(), millis: None },
    ]);
    let mut player = Player::new();
    let mut out = Fake::default();
    player.apply(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 }, &fs, &mut out);
    assert_eq!(live.load(Ordering::Acquire), 1);
    player.apply(Command::Next, &fs, &mut out);
    assert_eq!(live.load(Ordering::Acquire), 1);
    player.apply(Command::Previous, &fs, &mut out);
    assert_eq!(live.load(Ordering::Acquire), 1);
    player.apply(Command::Stop, &fs, &mut out);
    assert_eq!(live.load(Ordering::Acquire), 0);
    assert_eq!(peak.load(Ordering::Acquire), 1);
}

#[test]
fn volume_clamps_and_starting_preferences_apply() {
    let mut player = Player::starting(Start {
        is_lid_closed: true,
        has_headphones: false,
        shuffle: true,
        repeat: Repeat::Song,
        volume: 150,
    });
    let mut out = Fake::default();
    let fs = card("player-volume");
    assert_eq!(player.view(&out).volume, 100);
    player.apply(Command::Volume(0), &fs, &mut out);
    assert_eq!(player.view(&out).volume, 0);
    assert!((out.volume - 0.0).abs() < 1e-6);
    player.apply(Command::Volume(65), &fs, &mut out);
    assert_eq!(player.view(&out).volume, 65);
    assert!((out.volume - 0.65).abs() < 1e-6);
    player.apply(Command::Volume(250), &fs, &mut out);
    assert_eq!(player.view(&out).volume, 100);
    assert!((out.volume - 1.0).abs() < 1e-6);
}

#[test]
fn set_shuffle_is_idempotent_while_stopped_and_playing() {
    let songs: Vec<(String, Vec<u8>)> = (1..=8).map(|i| (format!("{i}.wav"), level_song(i * 100, 1, RATE))).collect();
    let named: Vec<(&str, Vec<u8>)> = songs.iter().map(|(name, bytes)| (name.as_str(), bytes.clone())).collect();
    let mut bench = Bench::new("player-set-shuffle", &named);
    bench.player.apply(Command::SetShuffle(true), &bench.fs, &mut bench.out);
    assert!(bench.view().shuffle);
    bench.player.apply(Command::SetShuffle(true), &bench.fs, &mut bench.out);
    assert!(bench.view().shuffle);
    // 1 s tracks pre-buffer the next track during play.
    bench.play(0);
    assert!(bench.view().shuffle);
    let order = bench.view().next;
    let clears = bench.out.clears;
    bench.player.apply(Command::SetShuffle(true), &bench.fs, &mut bench.out);
    assert!(bench.view().shuffle);
    assert_eq!(bench.view().next, order, "idempotent SetShuffle(true) keeps order");
    assert_eq!(bench.out.clears, clears, "idempotent SetShuffle(true) avoids flush");
    bench.player.apply(Command::SetShuffle(false), &bench.fs, &mut bench.out);
    assert!(!bench.view().shuffle);
    assert_eq!(bench.view().next, [Some(1), Some(2), Some(3)]);
    let clears = bench.out.clears;
    bench.player.apply(Command::SetShuffle(false), &bench.fs, &mut bench.out);
    assert!(!bench.view().shuffle);
    assert_eq!(bench.out.clears, clears, "idempotent SetShuffle(false) avoids flush");
}

/// Multi-second WAV with distinct level per second.
fn stepped_song(levels: &[i16], rate: u32) -> Vec<u8> {
    let mut samples = Vec::with_capacity(levels.len() * rate as usize);
    for &level in levels {
        samples.extend(std::iter::repeat_n(level, rate as usize));
    }
    wav(&samples, rate, 1, &[])
}

#[test]
fn play_start_ms_seeks_atomically_without_zero_blip() {
    let songs = [("0.wav", stepped_song(&[100, 200, 300, 400], RATE))];
    let mut bench = Bench::new("player-start-ms", &songs);
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 1, start_ms: 2000 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 2000));
    for _ in 0..30 {
        if bench.view().status == Status::Stopped {
            break;
        }
        bench.tick(1000);
    }
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    assert_eq!(bench.out.played.len(), 16_000);
    assert_eq!(bench.out.played[0], [0, 0]);
    assert!(bench.out.played.iter().all(|frame| frame[0] != 100 && frame[0] != 200));
    assert_eq!(bench.steady_levels(), [(300, 8000 - ramp), (400, 8000)]);
}

#[test]
fn play_start_ms_clamps_near_end_and_on_short_tracks() {
    let short_half = wav(&vec![150; (RATE / 2) as usize], RATE, 1, &[]);
    let short_one = level_song(250, 1, RATE);
    let normal = stepped_song(&[100, 200, 300, 400], RATE);
    let songs = [("normal.wav", normal), ("half.wav", short_half), ("one.wav", short_one)];
    let mut bench = Bench::new("player-start-clamp", &songs);

    // Past decoded length clamps to length minus margin.
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 1, start_ms: 90_000 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 3000));

    // Inside end margin also clamps to length minus margin.
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 1, start_ms: 3500 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(0), 3000));

    // Tracks shorter than or equal to margin start at 0.
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 1, seed: 1, start_ms: 400 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(1), 0));
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 2, seed: 1, start_ms: 500 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(2), 0));
}

#[test]
fn play_start_ms_resets_to_zero_when_first_track_is_corrupt() {
    let songs = [("0.mp3", vec![0x55; 2000]), ("1.wav", stepped_song(&[100, 200, 300, 400], RATE))];
    let mut bench = Bench::new("player-start-skip", &songs);
    bench.send(Command::Play { tracks: bench.tracks.clone(), first: 0, seed: 1, start_ms: 2000 });
    assert_eq!((bench.view().status, bench.view().now, bench.view().elapsed), (Status::Playing, Some(1), 0));
    bench.tick(1000);
    let ramp = millis_to_frames(FADE_IN_MILLIS, RATE) as usize;
    assert_eq!(bench.steady_levels(), [(100, 1000 - ramp)]);
}
