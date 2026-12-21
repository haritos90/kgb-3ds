use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::lock::{CondvarExt, LockExt};
use crate::platform::{Blocks, FileWrite, InstallSink, Pacing, Threads, Worker};
use crate::pump::LEAST_BLOCKS;
use crate::state::{Kind, Reach, State};

struct TestSystem {
    is_inline: bool,
    budget: Arc<Budget>,
}

impl TestSystem {
    fn new(is_inline: bool) -> Self {
        Self { is_inline, budget: Arc::new(Budget::unbounded()) }
    }
}

impl Threads for TestSystem {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if self.is_inline {
            Err(io::Error::other("no helper available"))
        } else {
            HostSystem::default().spawn(worker, work)
        }
    }
}

impl Pacing for TestSystem {
    fn upload_budget(&self) -> Arc<Budget> {
        self.budget.clone()
    }
}

/// Records every write's `(offset, length)` and all written bytes.
#[derive(Default)]
struct Recorded {
    writes: Vec<(u64, usize)>,
    data: Vec<u8>,
}

struct RecordingFile {
    offset: u64,
    recorded: Arc<Mutex<Recorded>>,
}

impl RecordingFile {
    fn at(offset: u64) -> (Sink, Arc<Mutex<Recorded>>) {
        let recorded = Arc::new(Mutex::new(Recorded::default()));
        (Sink::File(Box::new(RecordingFile { offset, recorded: recorded.clone() })), recorded)
    }
}

impl FileWrite for RecordingFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut recorded = self.recorded.locked();
        recorded.writes.push((self.offset, bytes.len()));
        recorded.data.extend_from_slice(bytes);
        self.offset += bytes.len() as u64;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

struct RecordingInstall {
    offset: u64,
    recorded: Arc<Mutex<Recorded>>,
}

impl RecordingInstall {
    fn boxed() -> (Box<dyn InstallSink>, Arc<Mutex<Recorded>>) {
        let recorded = Arc::new(Mutex::new(Recorded::default()));
        (Box::new(RecordingInstall { offset: 0, recorded: recorded.clone() }), recorded)
    }
}

impl InstallSink for RecordingInstall {
    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut recorded = self.recorded.locked();
        recorded.writes.push((self.offset, bytes.len()));
        recorded.data.extend_from_slice(bytes);
        self.offset += bytes.len() as u64;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }

    fn cancel(self: Box<Self>) {}
}

/// Checks contiguous writes, alignment goal and mid-stream whole blocks.
fn assert_aligned(writes: &[(u64, usize)], start: u64, total: usize) {
    let mut at = start;
    for &(offset, len) in writes {
        assert_eq!(offset, at, "writes must stay contiguous");
        assert!(len > 0 && len <= BUFFER_SIZE, "bad write length {len} at {offset}");
        at += len as u64;
    }
    assert_eq!(at - start, total as u64, "written byte count mismatch");
    if total == 0 {
        assert!(writes.is_empty());
        return;
    }
    let block = BUFFER_SIZE as u64;
    let first_goal = Stage::goal_for(start);
    let mid_start = if start.is_multiple_of(block) {
        0
    } else {
        let expected_first = first_goal.min(total);
        assert_eq!(writes[0], (start, expected_first), "first write must align to next block");
        1
    };
    if writes.len() > mid_start {
        for &(offset, len) in &writes[mid_start..writes.len() - 1] {
            assert_eq!(offset % block, 0, "mid-stream write misaligned at {offset}");
            assert_eq!(len, BUFFER_SIZE, "mid-stream write short: {len} at {offset}");
        }
        let (last_offset, last_len) = writes[writes.len() - 1];
        assert_eq!(last_offset % block, 0, "tail write misaligned at {last_offset}");
        assert!(last_len > 0 && last_len <= BUFFER_SIZE);
    }
}

/// Yields cycling odd chunk sizes; `read_now` returns `None`.
struct OddChunks<'a> {
    data: &'a [u8],
    sizes: &'a [usize],
    index: usize,
    delay: Duration,
}

impl<'a> OddChunks<'a> {
    fn new(data: &'a [u8], sizes: &'a [usize]) -> Self {
        Self { data, sizes, index: 0, delay: Duration::ZERO }
    }
}

impl Read for OddChunks<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.data.is_empty() {
            return Ok(0);
        }
        if !self.delay.is_zero() {
            std::thread::sleep(self.delay);
        }
        let size = self.sizes[self.index % self.sizes.len()];
        self.index += 1;
        let n = buffer.len().min(self.data.len()).min(size);
        buffer[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

impl Source for OddChunks<'_> {
    fn read_now(&mut self, _: &mut [u8]) -> io::Result<Option<usize>> {
        Ok(None)
    }
}

fn pattern(length: usize, seed: usize) -> Vec<u8> {
    (0..length).map(|i| ((i.wrapping_mul(31).wrapping_add(seed)) % 251) as u8).collect()
}

#[test]
fn odd_chunk_sizes_emit_strictly_aligned_blocks() {
    let bytes = pattern(BUFFER_SIZE * 5 + 3_777, 7);
    let cases: [&[usize]; 5] = [&[1448], &[22_712], &[99_752], &[131_071], &[1448, 22_712, 99_752, 131_071]];
    for sizes in cases {
        let system = TestSystem::new(false);
        let state = State::new(Settings::default());
        let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
        let (sink, recorded) = RecordingFile::at(0);
        let mut source = OddChunks::new(&bytes, sizes);
        let (result, sink) = upload(&system, Some(&state), &active.transfer, &mut source, sink);
        assert_eq!(result.unwrap(), bytes.len() as u64);
        sink.finish().unwrap();
        let recorded = recorded.lock().unwrap();
        assert_eq!(recorded.data, bytes, "sizes={sizes:?}");
        assert_eq!(active.transfer.done(), bytes.len() as u64);
        assert_aligned(&recorded.writes, 0, bytes.len());
    }
}

/// Pauses after specific chunks to test mid-stream stalls.
struct PausingSource<'a> {
    data: &'a [u8],
    steps: &'a [(usize, Duration)],
    step: usize,
}

impl Read for PausingSource<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.data.is_empty() {
            return Ok(0);
        }
        let (size, pause) = self.steps.get(self.step).copied().unwrap_or((BUFFER_SIZE, Duration::ZERO));
        self.step += 1;
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        let n = buffer.len().min(self.data.len()).min(size);
        buffer[..n].copy_from_slice(&self.data[..n]);
        self.data = &self.data[n..];
        Ok(n)
    }
}

impl Source for PausingSource<'_> {
    fn read_now(&mut self, _: &mut [u8]) -> io::Result<Option<usize>> {
        Ok(None)
    }
}

#[test]
fn mid_stream_pause_over_100ms_does_not_flush_unaligned() {
    let bytes = pattern(BUFFER_SIZE * 3 + 5_123, 19);
    let pause = Duration::from_millis(150);
    let steps = [(22_712, Duration::ZERO), (99_752, pause), (1448, pause), (131_071, Duration::ZERO)];
    let system = TestSystem::new(false);
    let state = State::new(Settings::default());
    let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
    let (sink, recorded) = RecordingFile::at(0);
    let mut source = PausingSource { data: &bytes, steps: &steps, step: 0 };
    let (result, sink) = upload(&system, None, &active.transfer, &mut source, sink);
    assert_eq!(result.unwrap(), bytes.len() as u64);
    sink.finish().unwrap();
    let recorded = recorded.lock().unwrap();
    assert_eq!(recorded.data, bytes);
    assert_aligned(&recorded.writes, 0, bytes.len());
}

/// Sends one partial chunk, then stalls until released.
struct StalledSource {
    first: Vec<u8>,
    sent_first: bool,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Read for StalledSource {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.sent_first {
            self.sent_first = true;
            let n = buffer.len().min(self.first.len());
            buffer[..n].copy_from_slice(&self.first[..n]);
            return Ok(n);
        }
        let (lock, signal) = &*self.gate;
        let mut released = lock.locked();
        while !*released {
            released = signal.wait_locked(released);
        }
        Err(io::Error::from(io::ErrorKind::Interrupted))
    }
}

impl Source for StalledSource {
    fn read_now(&mut self, _: &mut [u8]) -> io::Result<Option<usize>> {
        Ok(None)
    }
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn cancellation_during_stall_returns_promptly() {
    let system = TestSystem::new(false);
    let state = State::new(Settings::default());
    let active = state.begin(Kind::Upload.into(), BUFFER_SIZE as u64 * 4, Reach::Anywhere);
    let (sink, recorded) = RecordingFile::at(0);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let mut source = StalledSource { first: pattern(22_712, 3), sent_first: false, gate: gate.clone() };
    let transfer = active.transfer.clone();
    let recorded_check = recorded.clone();
    let saw_empty = Arc::new(AtomicBool::new(false));
    let saw_empty_flag = saw_empty.clone();
    let cancel_at = Arc::new(Mutex::new(None));
    let cancel_at_set = cancel_at.clone();
    let canceller = std::thread::spawn(move || {
        // Wait past CANCEL_POLL to verify no premature flush.
        std::thread::sleep(Duration::from_millis(140));
        saw_empty_flag.store(recorded_check.lock().unwrap().writes.is_empty(), Ordering::Release);
        *cancel_at_set.lock().unwrap() = Some(Instant::now());
        transfer.cancel();
        let (lock, signal) = &*gate;
        *lock.lock().unwrap() = true;
        signal.notify_all();
    });
    let (result, sink) = upload(&system, None, &active.transfer, &mut source, sink);
    let cancelled_at = cancel_at.lock().unwrap().expect("canceller ran");
    let elapsed = cancelled_at.elapsed();
    canceller.join().unwrap();
    sink.cancel();
    let error = result.unwrap_err();
    assert_eq!(Failure::of_io(&error), Failure::Cancelled);
    assert!(saw_empty.load(Ordering::Acquire), "stalled partial block must not flush");
    assert!(recorded.lock().unwrap().writes.is_empty());
    assert!(elapsed < Duration::from_millis(300), "cancel took {elapsed:?}");
}

#[test]
fn pump_inline_emits_strictly_aligned_blocks() {
    let sizes = [1448, 22_712, 99_752, 131_071];
    for (is_inline, length) in
        [(false, BUFFER_SIZE + 17_321), (false, BUFFER_SIZE * 2), (true, BUFFER_SIZE * 5 + 9_123)]
    {
        let bytes = pattern(length, 41);
        let system = TestSystem::new(is_inline);
        let state = State::new(Settings::default());
        let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
        let (sink, recorded) = RecordingFile::at(0);
        let mut source = OddChunks::new(&bytes, &sizes);
        let (result, sink) = upload(&system, Some(&state), &active.transfer, &mut source, sink);
        assert_eq!(result.unwrap(), bytes.len() as u64);
        sink.finish().unwrap();
        let recorded = recorded.lock().unwrap();
        assert_eq!(recorded.data, bytes, "inline={is_inline} len={length}");
        assert_eq!(active.transfer.done(), bytes.len() as u64);
        assert_aligned(&recorded.writes, 0, bytes.len());
    }
}

#[test]
fn resumed_and_prefixed_uploads_align_to_block_boundaries() {
    let sizes = [1448, 22_712, 99_752, 131_071];
    let body = pattern(BUFFER_SIZE * 4 + 1_234, 53);
    for is_inline in [false, true] {
        for start in [90u64, 18_432, 500_123] {
            let system = TestSystem::new(is_inline);
            let state = State::new(Settings::default());
            let peer = IpAddr::V4(Ipv4Addr::LOCALHOST);
            let active = state.begin_from(peer, Kind::Upload.into(), start + body.len() as u64, start);
            let (sink, recorded) = RecordingFile::at(start);
            let mut source = OddChunks::new(&body, &sizes);
            let (result, sink) = upload(&system, None, &active.transfer, &mut source, sink);
            assert_eq!(result.unwrap(), body.len() as u64);
            sink.finish().unwrap();
            let recorded = recorded.lock().unwrap();
            assert_eq!(recorded.data, body, "inline={is_inline} start={start}");
            assert_eq!(active.transfer.done(), start + body.len() as u64);
            assert_aligned(&recorded.writes, start, body.len());
        }
        for prefix_len in [32usize, 90, 8_960, 18_432] {
            let full = pattern(prefix_len + BUFFER_SIZE * 3 + 777, prefix_len);
            let mut buffer = Buffer::default();
            buffer[..prefix_len].copy_from_slice(&full[..prefix_len]);
            let system = TestSystem::new(is_inline);
            let state = State::new(Settings::default());
            let active = state.begin(Kind::Upload.into(), full.len() as u64, Reach::Anywhere);
            let (sink, recorded) = RecordingFile::at(0);
            let mut source = OddChunks::new(&full[prefix_len..], &sizes);
            let (result, sink) =
                upload_prefixed(&system, None, &active.transfer, (buffer, prefix_len), &mut source, sink);
            assert_eq!(result.unwrap(), full.len() as u64);
            sink.finish().unwrap();
            let recorded = recorded.lock().unwrap();
            assert_eq!(recorded.data, full, "inline={is_inline} prefix={prefix_len}");
            assert_eq!(active.transfer.done(), full.len() as u64);
            assert_aligned(&recorded.writes, 0, full.len());
        }
    }
}

#[test]
fn direct_install_and_parked_resume_keep_am_aligned() {
    let full = pattern(BUFFER_SIZE * 5 + 12_345, 71);
    let prefix_len = 8_960;
    let split_at = 500_123;
    let sizes = [1448, 22_712, 99_752, 131_071];
    let system = TestSystem::new(false);
    let state = State::new(Settings::default());
    let active = state.begin(Kind::Install.into(), full.len() as u64, Reach::Anywhere);
    let (raw, recorded) = RecordingInstall::boxed();
    let mut sink = Sink::Install(Box::new(Blocks::new(raw)));
    sink.write(&full[..prefix_len]).unwrap();
    active.transfer.add(prefix_len);
    let mut range1 = OddChunks::new(&full[prefix_len..split_at], &sizes);
    let (res1, sink) = upload(&system, None, &active.transfer, &mut range1, sink);
    assert_eq!(res1.unwrap(), (split_at - prefix_len) as u64);
    assert_eq!(active.transfer.done(), split_at as u64);
    let mut range2 = OddChunks::new(&full[split_at..], &sizes);
    let (res2, sink) = upload(&system, None, &active.transfer, &mut range2, sink);
    assert_eq!(res2.unwrap(), (full.len() - split_at) as u64);
    sink.finish().unwrap();
    let recorded = recorded.lock().unwrap();
    assert_eq!(recorded.data, full);
    assert_aligned(&recorded.writes, 0, full.len());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn six_parallel_staggered_uploads_stay_aligned_and_intact() {
    let system = Arc::new(TestSystem { is_inline: false, budget: Arc::new(Budget::new(LEAST_BLOCKS)) });
    let state = State::new(Settings::default());
    let chunk_plans: [(&[usize], u64); 6] = [
        (&[1448], 0),
        (&[22_712], 1),
        (&[37_000, 1448], 2),
        (&[65_537], 1),
        (&[99_752, 22_712], 2),
        (&[131_071, 99_752], 0),
    ];
    let handles: Vec<_> = chunk_plans
        .into_iter()
        .enumerate()
        .map(|(index, (sizes, delay_ms))| {
            let (system, state) = (system.clone(), state.clone());
            std::thread::spawn(move || {
                let bytes = pattern(BUFFER_SIZE * 6 + 777 + index * 131, index * 17);
                let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
                let (sink, recorded) = RecordingFile::at(0);
                let mut source = OddChunks { data: &bytes, sizes, index: 0, delay: Duration::from_millis(delay_ms) };
                let (result, sink) = upload(system.as_ref(), Some(&state), &active.transfer, &mut source, sink);
                assert_eq!(result.unwrap(), bytes.len() as u64);
                sink.finish().unwrap();
                let recorded = recorded.lock().unwrap();
                assert_eq!(recorded.data, bytes, "parallel upload {index}");
                assert_aligned(&recorded.writes, 0, bytes.len());
            })
        })
        .collect();
    handles.into_iter().for_each(|handle| handle.join().unwrap());
    assert!(system.budget.peak() <= LEAST_BLOCKS);
}
