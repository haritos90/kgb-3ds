use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use crate::failure::Failure;
use crate::music::queue::Track;
use crate::music::ring::BLOCK_FRAMES;
use crate::music::tests::{Counting, Fake, card, put, wav};
use crate::tests::waiting::{PATIENCE, wait_until};

#[test]
fn a_turn_applies_commands_and_shows_the_result() {
    let fs = card("link-turn");
    put(&fs, "/music/a.wav", &wav(&vec![7; 8000], 8000, 1, &[]));
    let tracks: Arc<[Track]> =
        Arc::new([Track { path: "/music/a.wav".into(), title: "a".into(), detail: String::new(), millis: None }]);
    let (link, mut player, mut out) = (Link::default(), Player::new(), Fake::default());
    assert_eq!(link.view(), View::default());
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    assert!(link.turn(&mut player, &fs, &mut out));
    assert_eq!(link.view().status, Status::Playing);
    assert!(out.queued() > 0);
    link.send(Command::Toggle);
    link.send(Command::Toggle);
    link.send(Command::Toggle);
    assert!(link.turn(&mut player, &fs, &mut out));
    assert_eq!(link.view().status, Status::Paused(super::super::player::Hold::Asked));
    put(&fs, "/music/a.wav", b"gone");
    link.send(Command::Stop);
    link.quit();
    assert!(!link.turn(&mut player, &fs, &mut out));
    assert!(!link.view().is_live());
    assert!(link.take_events().is_empty());
}

#[test]
fn failures_reach_the_screens_side() {
    let fs = card("link-events");
    let tracks: Arc<[Track]> =
        Arc::new([Track { path: "/music/none.mp3".into(), title: "none".into(), detail: String::new(), millis: None }]);
    let (link, mut player, mut out) = (Link::default(), Player::new(), Fake::default());
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    link.turn(&mut player, &fs, &mut out);
    let events = link.take_events();
    assert!(matches!(events.as_slice(), [Event::Failed { path, .. }] if path == "/music/none.mp3"));
    assert_eq!(link.view().status, Status::Stopped);
}

#[test]
fn a_thread_settles_each_command_and_closes_its_output() {
    let fs = Arc::new(card("link-thread"));
    put(&fs, "/music/a.wav", &wav(&vec![7; 8000], 8000, 1, &[]));
    let tracks: Arc<[Track]> =
        Arc::new([Track { path: "/music/a.wav".into(), title: "a".into(), detail: String::new(), millis: None }]);
    let link = Arc::new(Link::default());
    let (sound, songs) = (link.clone(), fs.clone());
    #[expect(clippy::disallowed_methods, reason = "host test runs player loop on helper thread")]
    let thread = std::thread::spawn(move || sound.run(songs.as_ref(), Box::new(Fake::default())));
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    assert!(link.settle(PATIENCE));
    assert_eq!(link.view().status, Status::Playing);
    link.send(Command::Toggle);
    assert!(link.settle(PATIENCE));
    assert_eq!(link.view().status, Status::Paused(super::super::player::Hold::Asked));
    link.quit();
    assert!(link.wait_done(PATIENCE));
    thread.join().unwrap();
    assert!(link.refusal().is_none());
}

#[test]
fn the_thread_looks_for_the_next_song_without_a_wait() {
    const MISSING: usize = 40;
    let fs = Arc::new(card("link-search"));
    let path = |song: usize| format!("/music/{song}.wav");
    put(&fs, &path(MISSING), &wav(&vec![7; 8000], 8000, 1, &[]));
    let song = |at| Track { path: path(at), title: String::new(), detail: String::new(), millis: None };
    let tracks: Arc<[Track]> = (0..=MISSING).map(song).collect();
    let link = Arc::new(Link::default());
    let (sound, songs) = (link.clone(), fs.clone());
    #[expect(clippy::disallowed_methods, reason = "host test runs player loop on helper thread")]
    let thread = std::thread::spawn(move || sound.run(songs.as_ref(), Box::new(Fake::default())));
    // Held by the lid, nothing else wakes the thread.
    link.send(Command::Lid { is_closed: true, has_headphones: false });
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    wait_until(|| link.view().now == Some(MISSING), "the song that opens was never reached");
    assert_eq!(link.view().status, Status::Paused(super::super::player::Hold::Lid));
    link.quit();
    assert!(link.wait_done(PATIENCE));
    thread.join().unwrap();
}

#[test]
fn a_refused_start_ends_the_link_with_its_cause() {
    let link = Link::default();
    assert!(link.ended().is_none());
    link.send(Command::Toggle);
    link.refuse(&Failure::SoundFirmwareMissing.io(io::ErrorKind::NotFound));
    assert!(link.wait_done(Duration::ZERO));
    assert!(!link.settle(Duration::ZERO), "nothing applies the command");
    assert_eq!(link.refusal().map(|fault| fault.failure), Some(Failure::SoundFirmwareMissing));
    assert_eq!(link.ended().flatten().map(|fault| fault.failure), Some(Failure::SoundFirmwareMissing));
    let finished = Link::default();
    finished.finish();
    assert_eq!(finished.ended(), Some(None));
}

#[test]
fn run_lazy_releases_output_on_stop_and_reopens_on_next_play() {
    struct CountedOut {
        inner: Fake,
        live: Arc<AtomicUsize>,
    }
    impl Drop for CountedOut {
        fn drop(&mut self) {
            self.live.fetch_sub(1, Ordering::AcqRel);
        }
    }
    impl Output for CountedOut {
        fn block(&mut self, block: usize) -> &mut [Frame] {
            self.inner.block(block)
        }
        fn queue(&mut self, block: usize, frames: usize) -> bool {
            self.inner.queue(block, frames)
        }
        fn is_done(&self, block: usize) -> bool {
            self.inner.is_done(block)
        }
        fn heard(&self) -> usize {
            self.inner.heard()
        }
        fn set_rate(&mut self, rate: u32) {
            self.inner.set_rate(rate);
        }
        fn set_paused(&mut self, paused: bool) {
            self.inner.set_paused(paused);
        }
        fn set_volume(&mut self, level: f32) {
            self.inner.set_volume(level);
        }
        fn clear(&mut self) {
            self.inner.clear();
        }
    }

    let fs = Arc::new(card("link-lazy"));
    put(&fs, "/music/a.wav", &wav(&vec![7; 8000], 8000, 1, &[]));
    let tracks: Arc<[Track]> =
        Arc::new([Track { path: "/music/a.wav".into(), title: "a".into(), detail: String::new(), millis: None }]);
    let opens = Arc::new(AtomicUsize::new(0));
    let live = Arc::new(AtomicUsize::new(0));
    let start = Start { volume: 70, ..Start::default() };
    let link = Arc::new(Link::with_start(start));
    let (sound, songs, opened, alive) = (link.clone(), fs.clone(), opens.clone(), live.clone());
    #[expect(clippy::disallowed_methods, reason = "host test runs player loop on helper thread")]
    let thread = std::thread::spawn(move || {
        sound.run_lazy(songs.as_ref(), start, || {
            opened.fetch_add(1, Ordering::AcqRel);
            alive.fetch_add(1, Ordering::AcqRel);
            Ok(Box::new(CountedOut { inner: Fake::default(), live: alive.clone() }))
        });
    });
    // Volume before Play does not open audio output.
    link.send(Command::Volume(55));
    assert!(link.settle(PATIENCE));
    assert_eq!((opens.load(Ordering::Acquire), live.load(Ordering::Acquire)), (0, 0));
    assert_eq!(link.view().volume, 55);
    // First Play opens output.
    link.send(Command::Play { tracks: tracks.clone(), first: 0, seed: 1, start_ms: 0 });
    assert!(link.settle(PATIENCE));
    assert_eq!((opens.load(Ordering::Acquire), live.load(Ordering::Acquire)), (1, 1));
    // Stop drops output immediately.
    link.send(Command::Stop);
    assert!(link.settle(PATIENCE));
    assert_eq!((opens.load(Ordering::Acquire), live.load(Ordering::Acquire)), (1, 0));
    // Second Play lazily reopens output.
    link.send(Command::Play { tracks, first: 0, seed: 2, start_ms: 0 });
    assert!(link.settle(PATIENCE));
    assert_eq!((opens.load(Ordering::Acquire), live.load(Ordering::Acquire)), (2, 1));
    link.quit();
    assert!(link.wait_done(PATIENCE));
    thread.join().unwrap();
    assert_eq!(live.load(Ordering::Acquire), 0);
}

#[test]
fn a_turn_opens_only_its_share_of_songs_whatever_waits() {
    const MISSING: usize = 60;
    let fs = Counting::on("link-opens-a-turn");
    let path = |song: usize| format!("/music/{song}.wav");
    put(&fs.card, &path(MISSING), &wav(&vec![7; 8000], 8000, 1, &[]));
    let song = |at| Track { path: path(at), title: String::new(), detail: String::new(), millis: None };
    let tracks: Arc<[Track]> = (0..=MISSING).map(song).collect();
    let (link, mut player, mut out) = (Link::default(), Player::new(), Fake::default());
    link.send(Command::Play { tracks, first: 0, seed: 1, start_ms: 0 });
    for _ in 0..4 {
        link.send(Command::Next);
    }
    let mut turns = 0;
    while link.view().now != Some(MISSING) || player.is_searching() {
        let before = fs.opens();
        assert!(link.turn(&mut player, &fs, &mut out) && turns < MISSING, "the song that opens was never reached");
        assert!(fs.opens() - before <= 8, "{} opened in a turn", fs.opens() - before);
        turns += 1;
    }
    assert_eq!(link.view().status, Status::Playing);
}

/// An output that hangs once its service closes.
struct Hanging {
    block: Vec<Frame>,
    link: Arc<Link>,
    is_freed: Arc<AtomicBool>,
}

impl Output for Hanging {
    fn block(&mut self, _: usize) -> &mut [Frame] {
        &mut self.block
    }
    fn queue(&mut self, _: usize, _: usize) -> bool {
        true
    }
    fn is_done(&self, _: usize) -> bool {
        false
    }
    fn heard(&self) -> usize {
        0
    }
    fn set_rate(&mut self, _: u32) {}
    fn set_paused(&mut self, _: bool) {}
    fn set_volume(&mut self, _: f32) {}
    fn clear(&mut self) {
        if self.link.closing_since().is_some() {
            wait_until(|| self.is_freed.load(Ordering::Acquire), "never freed");
        }
    }
}

#[test]
fn a_search_that_gives_up_is_told_while_the_sound_hangs() {
    let fs = Arc::new(card("link-hanging"));
    put(&fs, "/music/0.wav", &wav(&vec![7; 480_000], 8000, 1, &[]));
    let song =
        |at| Track { path: format!("/music/{at}.wav"), title: String::new(), detail: String::new(), millis: None };
    let link = Arc::new(Link::default());
    let is_freed = Arc::new(AtomicBool::new(false));
    let (sound, songs, freed) = (link.clone(), fs.clone(), is_freed.clone());
    #[expect(clippy::disallowed_methods, reason = "host test runs player loop on helper thread")]
    let thread = std::thread::spawn(move || {
        sound.run_lazy(songs.as_ref(), Start::default(), || {
            let block = vec![[0; 2]; BLOCK_FRAMES];
            Ok(Box::new(Hanging { block, link: sound.clone(), is_freed: freed.clone() }))
        });
    });
    link.send(Command::Play { tracks: (0..6).map(song).collect(), first: 0, seed: 1, start_ms: 0 });
    assert!(link.settle(PATIENCE));
    assert!(link.take_events().is_empty());
    link.send(Command::Next);
    wait_until(|| link.closing_since().is_some(), "the sound never closed");
    let told = link.take_events();
    is_freed.store(true, Ordering::Release);
    assert!(matches!(&told[..], [Event::Failed { .. }, .., Event::Failed { .. }]) && told.len() == 5, "{told:?}");
    link.quit();
    assert!(link.wait_done(PATIENCE));
    thread.join().unwrap();
    assert!(link.take_events().is_empty(), "told once");
}
