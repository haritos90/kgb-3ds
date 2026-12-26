use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::*;
use super::{FlacSpec, crc8, encode_flac};
use crate::failure::Failure;
use crate::music::player::{Command, Event, Player, Status};
use crate::music::queue::Track;
use crate::music::tests::{Counting, Fake, put};
use crate::platform::Fs;

pub(super) const RATE: u32 = 44_100;
pub(super) const LENGTH: usize = 1_500_000;
const MIB: usize = 1024 * 1024;

pub(super) fn sample(at: usize) -> i16 {
    (at % 25_000) as i16 - 12_500
}

/// What the second half of a song is damaged with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Damage {
    /// Not one frame is left.
    Noise,
    /// Every frame holds a code the decoder does not know.
    Escape,
}

/// A song damaged from its middle on.
pub(super) fn half_damaged(damage: Damage, with_seektable: bool) -> Vec<u8> {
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
    match damage {
        Damage::Noise => bytes[half..].fill(0x55),
        Damage::Escape => escape_frames(&mut bytes[half..]),
    }
    bytes
}

/// Where each whole block starts, and where its head ends.
pub(super) fn heads(bytes: &[u8]) -> Vec<(usize, usize)> {
    let starts = bytes.windows(4).enumerate().filter(|(_, four)| *four == [0xFF, 0xF8, 0xC9, 0x08]);
    let heads = starts.filter_map(|(at, _)| {
        let sum = at + 4 + bytes[at + 4].leading_ones().max(1) as usize;
        (bytes.get(sum) == Some(&crc8(&bytes[at..sum]))).then_some((at, sum + 1))
    });
    heads.collect()
}

/// Gives each frame a Rice parameter of all ones.
fn escape_frames(bytes: &mut [u8]) {
    let heads = heads(bytes);
    assert!(heads.len() > 100, "{} frames", heads.len());
    for (_, end) in heads {
        bytes[end..end + 3].copy_from_slice(&[0x10, 0x03, 0xC0]);
    }
}

/// Each damage, with and without a seek table.
fn cases() -> impl Iterator<Item = (Damage, bool)> {
    [Damage::Noise, Damage::Escape].into_iter().flat_map(|damage| [(damage, true), (damage, false)])
}

#[test]
fn a_seek_into_damage_reads_little_and_leaves_the_song_where_it_stood() {
    for (damage, with_seektable) in cases() {
        let fs = Counting::on(&format!("flac-{damage:?}-{with_seektable}"));
        put(&fs.card, "/song.flac", &half_damaged(damage, with_seektable));
        let mut decoder = Flac::new();
        decoder.open(fs.open("/song.flac").unwrap()).unwrap();
        let mut out = vec![[0i16; 2]; 5000];
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        let before = fs.bytes();
        let sought = decoder.seek(LENGTH as u64 * 3 / 4);
        assert!(fs.bytes() - before < 2 * MIB, "{damage:?}, table {with_seektable}: {} read", fs.bytes() - before);
        assert_eq!(sought.as_ref().err().and_then(Failure::carried), Some(Failure::SongDamaged), "{damage:?}");
        assert_eq!(decoder.read(&mut out).unwrap(), out.len());
        let is_next = |(at, frame): (usize, &Frame)| frame[0] == sample(5000 + at);
        assert!(out.iter().enumerate().all(is_next), "{damage:?}, table {with_seektable}: the song moved");
    }
}

#[test]
fn a_refused_seek_plays_on_without_a_gap_and_is_told() {
    for (damage, with_seektable) in cases() {
        let fs = Counting::on(&format!("flac-player-{damage:?}-{with_seektable}"));
        put(&fs.card, "/song.flac", &half_damaged(damage, with_seektable));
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
        assert!(steady.clone().all(|at| out.played[at][0] == sample(at)), "{damage:?}: the sound jumped");
        let events = player.take_events();
        assert!(
            matches!(&events[..], [Event::Failed { cause, .. }] if Failure::carried(cause) == Some(Failure::SongDamaged)),
            "{damage:?}: {events:?}"
        );
    }
}

#[test]
fn a_frame_without_a_known_code_ends_the_song_as_damaged() {
    let fs = Counting::on("flac-escape-read");
    put(&fs.card, "/song.flac", &half_damaged(Damage::Escape, true));
    let mut decoder = Flac::new();
    decoder.open(fs.open("/song.flac").unwrap()).unwrap();
    let mut out = vec![[0i16; 2]; 5000];
    let cause = loop {
        if let Err(cause) = decoder.read(&mut out) {
            break cause;
        }
    };
    assert_eq!(Failure::carried(&cause), Some(Failure::SongDamaged));
}

/// A file one of whose next reads fails.
struct Stumbling {
    file: Box<dyn FileRead>,
    /// Good reads left before the bad one.
    good: Arc<AtomicUsize>,
}

impl FileRead for Stumbling {
    fn read_at(&mut self, at: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if self.good.fetch_sub(1, Ordering::Relaxed) == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.file.read_at(at, buffer)
    }

    fn size(&self) -> u64 {
        self.file.size()
    }
}

#[test]
fn a_card_error_in_a_seek_leaves_the_song_where_it_stood() {
    let fs = Counting::on("flac-stumble");
    put(&fs.card, "/song.flac", &half_damaged(Damage::Noise, true));
    let good = Arc::new(AtomicUsize::new(usize::MAX));
    let mut decoder = Flac::new();
    decoder.open(Box::new(Stumbling { file: fs.open("/song.flac").unwrap(), good: good.clone() })).unwrap();
    let mut out = vec![[0i16; 2]; 5000];
    assert_eq!(decoder.read(&mut out).unwrap(), out.len());
    good.store(0, Ordering::Relaxed);
    assert_eq!(decoder.seek(LENGTH as u64 / 4).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(decoder.read(&mut out).unwrap(), out.len());
    assert!(out.iter().enumerate().all(|(at, frame)| frame[0] == sample(5000 + at)));
}

#[test]
fn only_the_first_seek_table_is_read_and_only_so_far() {
    const ENTRIES: usize = 50_000;
    let mut song = half_damaged(Damage::Noise, false);
    let spare = [[0xFF; 8].as_slice(), &[0; 10]].concat().repeat(ENTRIES);
    let mut head = (spare.len() as u32).to_be_bytes();
    head[0] = 3;
    let mut tables = [head.as_slice(), &spare].concat().repeat(8);
    // The last table takes the mark of the last block.
    let last = tables.len() / 8 * 7;
    tables[last] |= song[4] & 0x80;
    song[4] &= 0x7F;
    let (info, rest) = song.split_at(4 + 4 + 34);
    let fs = Counting::on("flac-many-tables");
    put(&fs.card, "/song.flac", &[info, &tables, rest].concat());
    let mut decoder = Flac::new();
    decoder.open(fs.open("/song.flac").unwrap()).unwrap();
    assert!(fs.bytes() < 128 * 1024, "{} read", fs.bytes());

    let points: Vec<u8> =
        (0..5000u64).flat_map(|at| [&at.to_be_bytes()[..], &at.to_be_bytes(), &[0, 1]].concat()).collect();
    put(&fs.card, "/table", &points);
    let before = fs.bytes();
    let kept = read_seektable(fs.open("/table").unwrap().as_mut(), 0, points.len() as u32).unwrap();
    assert_eq!((kept.len(), kept.last().unwrap().sample), (2048, 2047));
    assert_eq!(fs.bytes() - before, 2048 * 18);
}
