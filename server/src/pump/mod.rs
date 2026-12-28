//! Moves bytes between sockets, the card and the title manager.

use std::io::{self, Read};

use crate::card::Running;
use crate::failure::Failure;
use crate::platform::{FileRead, FileWrite, InstallSink};
use crate::state::Transfer;

mod budget;
mod download;
mod handoff;
mod queue;
mod upload;

pub use crate::card::{BUFFER_SIZE, Buffer};
pub use budget::{Budget, LEAST_BLOCKS, Share};
pub use download::{digest, download};
pub(crate) use handoff::Handoff;
pub use upload::{upload, upload_prefixed};

/// A block passed between a transfer's threads.
struct Block {
    buffer: Buffer,
    /// Bytes held, or why reading stopped.
    length: io::Result<usize>,
}

pub enum Sink {
    File(Box<dyn FileWrite>),
    Install(Box<dyn InstallSink>),
    /// Its writer thread died holding it.
    Lost,
}
impl Sink {
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::File(file) => file.write(bytes),
            Self::Install(sink) => sink.write(bytes),
            Self::Lost => Err(stopped(Helper::Writer)),
        }
    }
    pub fn finish(self) -> io::Result<()> {
        match self {
            Self::File(file) => file.finish(),
            Self::Install(sink) => sink.finish(),
            Self::Lost => Err(stopped(Helper::Writer)),
        }
    }
    pub fn cancel(self) {
        if let Self::Install(sink) = self {
            sink.cancel();
        }
    }
}

/// A transfer's helper thread.
#[derive(Clone, Copy, Debug)]
enum Helper {
    Reader,
    Writer,
}

/// The error for a helper thread that went away.
fn stopped(helper: Helper) -> io::Error {
    Failure::HelperStopped.io_with(io::ErrorKind::Other, format!("{helper:?}"))
}

/// A reader that can tell when nothing more is waiting.
pub trait Source {
    /// Fills `buffer` from its start; zero means the end.
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize>;

    /// Like `pull`, but `None` at once when nothing waits.
    fn read_now(&mut self, buffer: &mut [u8]) -> io::Result<Option<usize>> {
        self.pull(buffer).map(Some)
    }

    /// Whether its sender is known to be gone; never waits.
    fn is_gone(&mut self) -> bool {
        false
    }
}

pub fn stop_if_cancelled(transfer: &Transfer) -> io::Result<()> {
    if transfer.is_cancelled() { Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)) } else { Ok(()) }
}

/// True when the peer went away; the upload can resume.
pub fn is_dropped(error: &io::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, NotConnected, TimedOut, UnexpectedEof};
    matches!(error.kind(), TimedOut | UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | NotConnected)
}

pub struct Reader {
    pub file: Box<dyn FileRead>,
    pub offset: u64,
    pub remaining: u64,
}
impl Source for &[u8] {
    fn pull(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read(buffer)
    }
}
impl Read for Reader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.pull(bytes)
    }
}
impl Source for Reader {
    fn pull(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Ok(0);
        }
        let length = bytes.len().min(usize::try_from(self.remaining).unwrap_or(usize::MAX));
        let n = self.file.read_at(self.offset, &mut bytes[..length])?;
        if n == 0 {
            return Err(Failure::FileChanged.io(io::ErrorKind::UnexpectedEof));
        }
        self.offset += n as u64;
        self.remaining -= n as u64;
        Ok(n)
    }
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::host::HostSystem;
    use crate::lock::LockExt;
    use crate::platform::{Pacing, Role, Threads, Worker};
    use crate::state::{Kind, Reach, State};
    use crate::tests::waiting::linger;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct TestSystem {
        is_inline: bool,
        spawned: AtomicUsize,
        budget: Arc<Budget>,
    }
    impl TestSystem {
        fn new(is_inline: bool) -> Self {
            Self { is_inline, spawned: AtomicUsize::new(0), budget: Arc::new(Budget::unbounded()) }
        }
    }
    impl Threads for TestSystem {
        fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
            assert!(matches!(worker.role(), Role::Io));
            self.spawned.fetch_add(1, Ordering::Relaxed);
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
    /// A card that takes its time over each write.
    struct Slow(Arc<Mutex<Vec<u8>>>);
    impl FileWrite for Slow {
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            linger(Duration::from_millis(2));
            self.0.locked().extend_from_slice(bytes);
            Ok(())
        }
        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }
    }
    struct Output {
        data: Arc<Mutex<Vec<u8>>>,
        fails: bool,
    }
    impl FileWrite for Output {
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            if self.fails {
                return Err(io::Error::other("sink failed"));
            }
            self.data.locked().extend_from_slice(bytes);
            Ok(())
        }
        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }
    }
    struct Input(Vec<u8>);
    impl FileRead for Input {
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
        fn read_at(&mut self, offset: u64, bytes: &mut [u8]) -> io::Result<usize> {
            let offset = offset as usize;
            let n = bytes.len().min(self.0.len().saturating_sub(offset));
            bytes[..n].copy_from_slice(&self.0[offset..offset + n]);
            Ok(n)
        }
    }
    #[test]
    fn pipelines_and_inline_fallback_preserve_data() {
        for inline in [false, true] {
            let system = TestSystem::new(inline);
            let state = State::new(Settings::default());
            let bytes: Vec<_> = (0..BUFFER_SIZE * 9 + 73).map(|n| (n % 251) as u8).collect();
            let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
            let data = Arc::new(Mutex::new(Vec::new()));
            let sink = Sink::File(Box::new(Output { data: data.clone(), fails: false }));
            let (result, sink) = upload(&system, Some(&state), &active.transfer, &mut bytes.as_slice(), sink);
            assert_eq!(result.unwrap(), bytes.len() as u64);
            sink.finish().unwrap();
            assert_eq!(*data.lock().unwrap(), bytes);
            assert_eq!(active.transfer.done(), bytes.len() as u64);
            assert_eq!(state.received_bytes(), bytes.len() as u64);
            let active = state.begin(Kind::Download.into(), bytes.len() as u64, Reach::Anywhere);
            let reader = Reader { file: Box::new(Input(bytes.clone())), offset: 0, remaining: bytes.len() as u64 };
            let mut out = Vec::new();
            download(&system, &state, &active.transfer, reader, &mut out).unwrap();
            assert_eq!(out, bytes);
            assert_eq!(state.sent_bytes(), bytes.len() as u64);
        }
    }
    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn uploads_at_once_never_hold_more_than_the_budget() {
        let test_system =
            Arc::new(TestSystem { budget: Arc::new(Budget::new(LEAST_BLOCKS)), ..TestSystem::new(false) });
        let state = State::new(Settings::default());
        let bytes: Arc<Vec<u8>> = Arc::new((0..BUFFER_SIZE * 12 + 7).map(|n| (n % 239) as u8).collect());
        let uploads: Vec<_> = (0..6)
            .map(|_| {
                let (system, state, bytes) = (test_system.clone(), state.clone(), bytes.clone());
                std::thread::spawn(move || {
                    let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
                    let data = Arc::new(Mutex::new(Vec::new()));
                    let sink = Sink::File(Box::new(Slow(data.clone())));
                    let (result, sink) = upload(system.as_ref(), None, &active.transfer, &mut bytes.as_slice(), sink);
                    assert_eq!(result.unwrap(), bytes.len() as u64);
                    sink.finish().unwrap();
                    assert_eq!(*data.lock().unwrap(), *bytes);
                })
            })
            .collect();
        uploads.into_iter().for_each(|upload| upload.join().unwrap());
        let peak = test_system.budget.peak();
        assert!(peak <= LEAST_BLOCKS && peak > 6, "held {peak} at once");
    }

    #[test]
    fn small_bodies_and_files_use_no_helper_thread() {
        let system = TestSystem::new(false);
        let state = State::new(Settings::default());
        let bytes: Vec<_> = (0..BUFFER_SIZE + 5).map(|n| (n % 247) as u8).collect();
        let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
        let data = Arc::new(Mutex::new(Vec::new()));
        let sink = Sink::File(Box::new(Output { data: data.clone(), fails: false }));
        let (result, sink) = upload(&system, None, &active.transfer, &mut bytes.as_slice(), sink);
        assert_eq!(result.unwrap(), bytes.len() as u64);
        sink.finish().unwrap();
        assert_eq!(*data.lock().unwrap(), bytes);
        let reader = Reader { file: Box::new(Input(bytes.clone())), offset: 0, remaining: bytes.len() as u64 };
        let mut out = Vec::new();
        download(&system, &state, &active.transfer, reader, &mut out).unwrap();
        assert_eq!(out, bytes);
        assert_eq!(system.spawned.load(Ordering::Relaxed), 0);
    }

    /// Hands over a little at a time, then nothing waits.
    struct Trickle<'a>(&'a [u8]);
    impl Source for Trickle<'_> {
        fn pull(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            let n = bytes.len().min(self.0.len()).min(1500);
            bytes[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }

        fn read_now(&mut self, _: &mut [u8]) -> io::Result<Option<usize>> {
            Ok(None)
        }
    }

    #[test]
    fn short_blocks_gather_into_whole_writes() {
        let system = TestSystem::new(false);
        let state = State::new(Settings::default());
        let bytes: Vec<_> = (0..BUFFER_SIZE * 2 + 99).map(|n| (n % 241) as u8).collect();
        let active = state.begin(Kind::Upload.into(), bytes.len() as u64, Reach::Anywhere);
        let data = Arc::new(Mutex::new(Vec::new()));
        let sink = Sink::File(Box::new(Output { data: data.clone(), fails: false }));
        let (result, sink) = upload(&system, None, &active.transfer, &mut Trickle(&bytes), sink);
        assert_eq!(result.unwrap(), bytes.len() as u64);
        sink.finish().unwrap();
        assert_eq!(*data.lock().unwrap(), bytes);
        assert_eq!(active.transfer.done(), bytes.len() as u64);
    }

    #[test]
    fn writer_errors_and_cancellation_propagate() {
        for inline in [false, true] {
            let system = TestSystem::new(inline);
            let state = State::new(Settings::default());
            let active = state.begin(Kind::Upload.into(), 0, Reach::Anywhere);
            let bytes = vec![7; BUFFER_SIZE * 7];
            let data = Arc::new(Mutex::new(Vec::new()));
            let sink = Sink::File(Box::new(Output { data: data.clone(), fails: true }));
            let (result, sink) = upload(&system, None, &active.transfer, &mut bytes.as_slice(), sink);
            assert_eq!(result.unwrap_err().to_string(), "sink failed");
            sink.cancel();
            active.transfer.cancel();
            let sink = Sink::File(Box::new(Output { data: data.clone(), fails: false }));
            let (result, sink) = upload(&system, None, &active.transfer, &mut bytes.as_slice(), sink);
            let error = result.unwrap_err();
            assert_eq!((error.kind(), Failure::of_io(&error)), (io::ErrorKind::Interrupted, Failure::Cancelled));
            sink.cancel();
            assert!(data.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn lost_helpers_and_short_files_name_their_rows() {
        let lost = crate::failure::Fault::of_io(&Sink::Lost.write(b"x").unwrap_err());
        assert_eq!((lost.failure, lost.detail.as_deref()), (Failure::HelperStopped, Some("Writer")));
        let mut short = Reader { file: Box::new(Input(vec![1; 4])), offset: 0, remaining: 8 };
        let mut bytes = [0; 8];
        assert_eq!(short.read(&mut bytes).unwrap(), 4);
        assert_eq!(Failure::of_io(&short.read(&mut bytes).unwrap_err()), Failure::FileChanged);
    }

    #[test]
    fn digest_stops_when_server_stops_or_app_closes() {
        use std::sync::atomic::AtomicBool;
        let system: Arc<dyn crate::platform::System> = Arc::new(HostSystem::default());
        for size in [BUFFER_SIZE, BUFFER_SIZE * 4] {
            let bytes = vec![3u8; size];
            for closes in [false, true] {
                let state = State::new(Settings::default());
                let stopped = Arc::new(AtomicBool::new(!closes));
                if closes {
                    state.begin_closing();
                }
                let reader = Reader { file: Box::new(Input(bytes.clone())), offset: 0, remaining: bytes.len() as u64 };
                let mut out = Vec::new();
                let error = digest(&system, &stopped, &state, reader, &mut out).unwrap_err();
                assert_eq!((error.kind(), Failure::of_io(&error)), (io::ErrorKind::Interrupted, Failure::Cancelled));
                assert!(out.is_empty(), "size {size} closes {closes}");
            }
        }
    }
}
