use std::io;
use std::sync::{Arc, Mutex};

use super::*;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// Recorded `(offset, requested, returned)` calls for `FileRead::read_at`.
type ReadLog = Arc<Mutex<Vec<(u64, usize, usize)>>>;

struct RecordingFile {
    inner: Box<dyn FileRead>,
    log: ReadLog,
}

impl FileRead for RecordingFile {
    fn size(&self) -> u64 {
        self.inner.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let got = self.inner.read_at(offset, buffer)?;
        self.log.locked().push((offset, buffer.len(), got));
        Ok(got)
    }
}

struct RecordingFs {
    card: HostFs,
    log: ReadLog,
}

impl RecordingFs {
    fn on(name: &str) -> RecordingFs {
        RecordingFs { card: card(name), log: Arc::default() }
    }

    fn take_reads(&self) -> Vec<(u64, usize, usize)> {
        std::mem::take(&mut *self.log.locked())
    }
}

impl Fs for RecordingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        Ok(Box::new(RecordingFile { inner: self.card.open(path)?, log: self.log.clone() }))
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

#[test]
fn probe_reads_at_most_16kib_at_offset_zero_while_streaming_keeps_64kib_buffer() {
    assert_eq!(PROBE_READ_BYTES, 16 * 1024);
    assert_eq!(READ_BYTES, 64 * 1024);
    // Repeat a 1-second clip so file exceeds 128 KiB.
    let clip = mp3(&tone(RATE, 440.0, 1.0, 2), RATE, 2, false);
    let mut big = Vec::with_capacity(clip.len() * 10);
    for _ in 0..10 {
        big.extend_from_slice(&clip);
    }
    assert!(big.len() > 2 * READ_BYTES, "test MP3 must exceed 128 KiB");

    let fs = RecordingFs::on("mp3-probe-16k-stream-64k");
    put(&fs.card, "/big.mp3", &big);

    // Probe reads at most 16 KiB from offset 0.
    let (format, _) = probe(fs.open("/big.mp3").unwrap().as_mut()).unwrap();
    assert_eq!(format.codec, Codec::Mp3);
    assert!(format.frames.unwrap_or(0) > 0);
    let probe_reads = fs.take_reads();
    let head_bytes: usize = probe_reads.iter().filter(|&&(off, _, _)| off == 0).map(|&(_, _, got)| got).sum();
    let max_head_req = probe_reads.iter().filter(|&&(off, _, _)| off == 0).map(|&(_, req, _)| req).max().unwrap_or(0);
    let total_bytes: usize = probe_reads.iter().map(|&(_, _, got)| got).sum();
    assert_eq!(max_head_req, PROBE_READ_BYTES, "probe must request 16 KiB at offset 0");
    assert!(head_bytes <= PROBE_READ_BYTES, "probe read {head_bytes} bytes at offset 0");
    assert!(
        total_bytes <= PROBE_READ_BYTES + TAIL_READ_BYTES,
        "probe read {total_bytes} total bytes, expected <= {}",
        PROBE_READ_BYTES + TAIL_READ_BYTES
    );

    // Streaming Mp3::new keeps the 64 KiB read buffer.
    let mut decoder = Mp3::new();
    assert_eq!(decoder.buffer.len(), READ_BYTES);
    decoder.open(fs.open("/big.mp3").unwrap()).unwrap();
    let mut pcm = vec![[0; 2]; 2048];
    assert!(decoder.read(&mut pcm).unwrap() > 0);
    let stream_reads = fs.take_reads();
    let max_stream_req = stream_reads.iter().map(|&(_, req, _)| req).max().unwrap_or(0);
    assert_eq!(max_stream_req, READ_BYTES, "streaming decoder must still read 64 KiB chunks");
}

#[test]
fn probe_untagged_mp3_with_2kib_padding_avoids_second_head_read() {
    // 14 KiB remaining lies between 8 and 16 KiB.
    let clip = mp3(&tone(RATE, 440.0, 1.0, 2), RATE, 2, false);
    let mut padded = vec![0u8; 2 * 1024];
    for _ in 0..10 {
        padded.extend_from_slice(&clip);
    }
    assert!(padded.len() > 2 * READ_BYTES);

    let fs = RecordingFs::on("mp3-probe-2k-pad");
    put(&fs.card, "/padded.mp3", &padded);
    let (format, _) = probe(fs.open("/padded.mp3").unwrap().as_mut()).unwrap();
    assert_eq!(format.codec, Codec::Mp3);
    assert!(format.kbps >= 112 && format.kbps <= 144, "unexpected bitrate {} kbps", format.kbps);

    let reads = fs.take_reads();
    let total_bytes: usize = reads.iter().map(|&(_, _, got)| got).sum();
    assert_eq!(reads.len(), 2, "expected only head and tail reads, got {reads:?}");
    assert_eq!(reads[0].0, 0);
    assert_eq!(reads[0].1, PROBE_READ_BYTES);
    assert!(total_bytes <= PROBE_READ_BYTES + TAIL_READ_BYTES, "read {total_bytes} bytes");
}
