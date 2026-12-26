//! Sounds, files and a stand-in output for tests.

use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use audio2mp3_core::{Bitrate, EncoderConfig, Mp3Encoder};

use super::player::Output;
use super::ring::{BLOCK_FRAMES, BLOCKS};
use super::*;
use crate::host::HostFs;
use crate::platform::{Entry, FileWrite, Fs, Space};

/// A tone's peak: half of full scale.
pub const PEAK: f64 = 16384.0;

/// An empty card folder for test `name`.
pub fn card(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/music-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    HostFs::new(&root).unwrap()
}

pub fn put(fs: &HostFs, path: &str, bytes: &[u8]) {
    std::fs::create_dir_all(fs.root().join(crate::paths::parent(path).trim_start_matches('/'))).unwrap();
    crate::card::write_whole(fs, path, bytes).unwrap();
}

/// Files opened and reads made on a card.
#[derive(Default)]
struct Counts {
    opens: AtomicUsize,
    reads: AtomicUsize,
    bytes: AtomicUsize,
}

/// A card counting the files opened and the reads made.
pub struct Counting {
    pub card: HostFs,
    counts: Arc<Counts>,
}

impl Counting {
    pub fn on(name: &str) -> Counting {
        Counting { card: card(name), counts: Arc::default() }
    }

    pub fn opens(&self) -> usize {
        self.counts.opens.load(Ordering::Relaxed)
    }

    pub fn reads(&self) -> usize {
        self.counts.reads.load(Ordering::Relaxed)
    }

    pub fn bytes(&self) -> usize {
        self.counts.bytes.load(Ordering::Relaxed)
    }
}

/// A file whose reads its card counts.
struct Counted {
    inner: Box<dyn FileRead>,
    counts: Arc<Counts>,
}

impl FileRead for Counted {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.counts.reads.fetch_add(1, Ordering::Relaxed);
        let read = self.inner.read_at(offset, buffer)?;
        self.counts.bytes.fetch_add(read, Ordering::Relaxed);
        Ok(read)
    }
}

impl Fs for Counting {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.counts.opens.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(Counted { inner: self.card.open(path)?, counts: self.counts.clone() }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

/// `seconds` of a sine at `hz`, interleaved for `channels`.
pub fn tone(rate: u32, hz: f64, seconds: f64, channels: usize) -> Vec<i16> {
    let frames = (f64::from(rate) * seconds) as usize;
    (0..frames)
        .flat_map(|n| {
            let value = (PEAK * (TAU * hz * n as f64 / f64::from(rate)).sin()) as i16;
            std::iter::repeat_n(value, channels)
        })
        .collect()
}

/// A 16-bit WAV file, with INFO when given.
pub fn wav(samples: &[i16], rate: u32, channels: u16, info: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
    wav_raw(&data, rate, channels, 16, info)
}

pub fn wav_raw(data: &[u8], rate: u32, channels: u16, bits: u16, info: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let mut fmt = Vec::new();
    let align = channels * bits / 8;
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(channels.to_le_bytes());
    fmt.extend(rate.to_le_bytes());
    fmt.extend((rate * u32::from(align)).to_le_bytes());
    fmt.extend(align.to_le_bytes());
    fmt.extend(bits.to_le_bytes());
    let mut body = b"WAVE".to_vec();
    chunk(&mut body, *b"fmt ", &fmt);
    if !info.is_empty() {
        let mut list = b"INFO".to_vec();
        for (id, text) in info {
            let mut value = text.as_bytes().to_vec();
            value.push(0);
            chunk(&mut list, **id, &value);
        }
        chunk(&mut body, *b"LIST", &list);
    }
    chunk(&mut body, *b"data", data);
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

fn chunk(into: &mut Vec<u8>, id: [u8; 4], body: &[u8]) {
    into.extend(id);
    into.extend((body.len() as u32).to_le_bytes());
    into.extend(body);
    if body.len() % 2 == 1 {
        into.push(0);
    }
}

/// An MP3 at 128 kb/s; an Info frame when asked.
pub fn mp3(samples: &[i16], rate: u32, channels: u8, with_info: bool) -> Vec<u8> {
    let bitrate = Bitrate::from_kbps(128).unwrap();
    let mut encoder = Mp3Encoder::new(EncoderConfig { sample_rate: rate, channels, bitrate }).unwrap();
    if with_info {
        encoder.enable_info_frame().unwrap();
    }
    let mut out = Vec::new();
    encoder.encode(samples, &mut out).unwrap();
    encoder.flush(&mut out).unwrap();
    if with_info {
        let size = encoder.info_frame_size();
        encoder.info_frame_into(&mut out[..size]).unwrap();
    }
    out
}

/// The middle's pitch by rising crossings, and its RMS.
pub fn measure(frames: &[Frame], rate: u32) -> (f64, f64) {
    // The encoder's quiet start and end are left out.
    let middle = &frames[frames.len() / 10..frames.len() * 9 / 10];
    let left: Vec<f64> = middle.iter().map(|frame| f64::from(frame[0])).collect();
    let rises: Vec<usize> = (1..left.len()).filter(|&i| left[i - 1] < 0.0 && left[i] >= 0.0).collect();
    let (first, last) = (rises[0], rises[rises.len() - 1]);
    let hz = (rises.len() - 1) as f64 * f64::from(rate) / (last - first) as f64;
    let middle = &left[first..last];
    let rms = (middle.iter().map(|x| x * x).sum::<f64>() / middle.len() as f64).sqrt();
    (hz, rms)
}

/// Every frame `decoder` gives, a block at a time.
pub fn drain(decoder: &mut dyn decode::Decoder) -> Vec<Frame> {
    let mut all = Vec::new();
    let mut block = vec![[0; 2]; BLOCK_FRAMES];
    loop {
        let read = decoder.read(&mut block).unwrap();
        if read == 0 {
            return all;
        }
        all.extend_from_slice(&block[..read]);
    }
}

/// The sound service, played when the test says.
pub struct Fake {
    blocks: Vec<Vec<Frame>>,
    queued: VecDeque<(usize, usize)>,
    done: [bool; BLOCKS],
    heard: usize,
    pub rate: Option<u32>,
    pub paused: bool,
    pub volume: f32,
    /// When set, the next `queue()` call fails once.
    pub fail_queue: usize,
    /// Everything played, in order.
    pub played: Vec<Frame>,
    /// Frames due while nothing was queued.
    pub silent: usize,
    /// Number of times queued audio was cleared.
    pub clears: usize,
}

impl Default for Fake {
    fn default() -> Fake {
        Fake {
            blocks: vec![vec![[0; 2]; BLOCK_FRAMES]; BLOCKS],
            queued: VecDeque::new(),
            done: [true; BLOCKS],
            heard: 0,
            rate: None,
            paused: false,
            volume: 1.0,
            fail_queue: 0,
            played: Vec::new(),
            silent: 0,
            clears: 0,
        }
    }
}

impl Fake {
    /// Lets `frames` of time pass, as the hardware would.
    pub fn play(&mut self, mut frames: usize) {
        while frames > 0 && !self.paused {
            let Some(&(block, length)) = self.queued.front() else {
                self.silent += frames;
                return;
            };
            let take = (length - self.heard).min(frames);
            self.played.extend_from_slice(&self.blocks[block][self.heard..self.heard + take]);
            (self.heard, frames) = (self.heard + take, frames - take);
            if self.heard == length {
                self.queued.pop_front();
                self.done[block] = true;
                self.heard = 0;
            }
        }
    }

    pub fn queued(&self) -> usize {
        self.queued.iter().map(|(_, frames)| frames).sum::<usize>() - self.heard
    }
}

impl Output for Fake {
    fn block(&mut self, block: usize) -> &mut [Frame] {
        &mut self.blocks[block]
    }
    fn queue(&mut self, block: usize, frames: usize) -> bool {
        if self.fail_queue > 0 {
            self.fail_queue -= 1;
            return false;
        }
        self.done[block] = false;
        self.queued.push_back((block, frames));
        true
    }
    fn is_done(&self, block: usize) -> bool {
        self.done[block]
    }
    fn heard(&self) -> usize {
        self.heard
    }
    fn set_rate(&mut self, rate: u32) {
        self.rate = Some(rate);
    }
    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }
    fn set_volume(&mut self, level: f32) {
        self.volume = level;
    }
    fn clear(&mut self) {
        self.queued.clear();
        self.done = [true; BLOCKS];
        self.heard = 0;
        self.clears += 1;
    }
}

#[test]
fn a_name_says_whether_it_plays() {
    assert_eq!(Kind::of("Song.MP3"), Kind::Plays(Codec::Mp3));
    assert_eq!(Kind::of("a.b.wav"), Kind::Plays(Codec::Wav));
    assert_eq!(Kind::of("live.flac"), Kind::Plays(Codec::Flac));
    assert_eq!(Kind::of("live.ogg"), Kind::Plays(Codec::Ogg));
    assert_eq!(Kind::of("live.OGA"), Kind::Plays(Codec::Ogg));
    assert_eq!(Kind::of("Night Market.m4a"), Kind::Unsupported("AAC"));
    assert_eq!(Kind::of("voice.opus"), Kind::Unsupported("OPUS"));
    assert_eq!(Kind::of("cover.jpg"), Kind::NotSound);
    assert_eq!(Kind::of("README"), Kind::NotSound);
}
