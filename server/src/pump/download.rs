//! Downloads and checksums: a second thread reads the card ahead.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::queue::{Receiver, Sender, queue};
use super::{BUFFER_SIZE, Block, Buffer, Handoff, Helper, Reader, Running, stopped};
use crate::failure::Failure;
use crate::platform::{System, Threads, Worker};
use crate::state::{State, Transfer};

/// Blocks read ahead of the one being sent.
const READ_AHEAD: usize = 2;
/// A file this small needs no helper thread.
const INLINE_BYTES: u64 = 2 * BUFFER_SIZE as u64;
/// A checksum rests this long after each block.
const DIGEST_PAUSE: Duration = Duration::from_millis(1);

/// How a file read learns it should stop.
#[derive(Clone)]
enum Stop {
    Transfer(Arc<Transfer>),
    /// Stops when the server stops or the app closes.
    Server {
        system: Arc<dyn System>,
        stopped: Arc<AtomicBool>,
        state: Arc<State>,
    },
}

impl Stop {
    fn check(&self) -> io::Result<()> {
        let is_stopped = match self {
            Stop::Transfer(transfer) => transfer.is_cancelled(),
            Stop::Server { system, stopped, state } => {
                stopped.load(Ordering::Acquire) || system.is_ending() || state.is_closing()
            }
        };
        if is_stopped { Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)) } else { Ok(()) }
    }
}

pub fn download(
    system: &dyn Threads,
    state: &State,
    transfer: &Arc<Transfer>,
    reader: Reader,
    writer: &mut dyn Write,
) -> io::Result<()> {
    copy(system, Some((state, transfer)), &Stop::Transfer(transfer.clone()), reader, writer)
}

/// Feeds a file to `writer`, resting so other threads run.
pub fn digest(
    system: &Arc<dyn System>,
    stopped: &Arc<AtomicBool>,
    state: &Arc<State>,
    reader: Reader,
    writer: &mut dyn Write,
) -> io::Result<()> {
    struct Paced<'a>(&'a mut dyn Write);
    impl Write for Paced<'_> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.write_all(bytes)?;
            std::thread::sleep(DIGEST_PAUSE);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    let stop = Stop::Server { system: system.clone(), stopped: stopped.clone(), state: state.clone() };
    copy(system.as_ref(), None, &stop, reader, &mut Paced(writer))
}

fn copy(
    system: &dyn Threads,
    traffic: Option<(&State, &Arc<Transfer>)>,
    stop: &Stop,
    mut reader: Reader,
    writer: &mut dyn Write,
) -> io::Result<()> {
    let _running = Running::start();
    let mut pass = |data: &[u8]| -> io::Result<()> {
        writer.write_all(data)?;
        if let Some((state, transfer)) = traffic {
            transfer.add(data.len());
            state.sent(transfer.peer(), data.len() as u64);
        }
        Ok(())
    };
    if reader.remaining > INLINE_BYTES {
        let start = Handoff::new();
        start.put(reader);
        if let Some(loader) = spawn_loader(system, stop.clone(), &start) {
            let sent = send_blocks(stop, &loader.blocks, &mut pass);
            drop(loader.blocks);
            loader.ended.wait();
            return sent;
        }
        reader = start.take_now().ok_or_else(|| stopped(Helper::Reader))?;
    }
    let mut buffer = Buffer::default();
    loop {
        stop.check()?;
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            return Ok(());
        }
        pass(&buffer[..n])?;
    }
}

/// The thread that reads a file ahead.
struct Loader {
    blocks: Receiver<Block>,
    /// Closed once the thread let go of the file.
    ended: Handoff<()>,
}

/// Starts the thread that reads `start`'s file ahead.
fn spawn_loader(system: &dyn Threads, stop: Stop, start: &Handoff<Reader>) -> Option<Loader> {
    let (send, blocks) = queue::<Block>(READ_AHEAD - 1);
    let ended = Handoff::new();
    let (start, closing) = (start.clone(), ended.closing());
    let loader = move || {
        let _closing = closing;
        if let Some(mut reader) = start.take_now() {
            load_blocks(&stop, &mut reader, &send);
        }
    };
    system.spawn(Worker::DownloadIo, Box::new(loader)).ok().map(|()| Loader { blocks, ended })
}

/// Passes on blocks until the file ends.
fn send_blocks(stop: &Stop, loaded: &Receiver<Block>, pass: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    while let Some(block) = loaded.next() {
        stop.check()?;
        let n = block.length?;
        if n == 0 {
            return Ok(());
        }
        pass(&block.buffer[..n])?;
    }
    Err(stopped(Helper::Reader))
}

/// The reading thread: loads blocks until file or queue ends.
fn load_blocks(stop: &Stop, reader: &mut Reader, loaded: &Sender<Block>) {
    loop {
        let mut buffer = Buffer::default();
        let length = stop.check().and_then(|()| reader.read(&mut buffer));
        let end = !matches!(length, Ok(n) if n > 0);
        if !loaded.send(Block { buffer, length }) || end {
            break;
        }
    }
}
