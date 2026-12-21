//! Downloads and checksums: a second thread reads the card ahead.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;

use super::handoff::Handoff;
use super::{BUFFER_SIZE, Block, Buffer, Helper, Reader, Running, stop_if_cancelled, stopped};
use crate::platform::{Threads, Worker};
use crate::state::{State, Transfer};

/// Blocks read ahead of the one being sent.
const READ_AHEAD: usize = 2;
/// A file this small needs no helper thread.
const INLINE_BYTES: u64 = 2 * BUFFER_SIZE as u64;
/// A checksum rests this long after each block.
const DIGEST_PAUSE: Duration = Duration::from_millis(1);

pub fn download(
    system: &dyn Threads,
    state: &State,
    transfer: &Arc<Transfer>,
    reader: Reader,
    writer: &mut dyn Write,
) -> io::Result<()> {
    copy(system, Some(state), transfer, reader, writer)
}

/// Feeds a file to `writer`, resting so other threads run.
pub fn digest(
    system: &dyn Threads,
    transfer: &Arc<Transfer>,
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
    copy(system, None, transfer, reader, &mut Paced(writer))
}

fn copy(
    system: &dyn Threads,
    traffic: Option<&State>,
    transfer: &Arc<Transfer>,
    mut reader: Reader,
    writer: &mut dyn Write,
) -> io::Result<()> {
    let _running = Running::start();
    let mut pass = |data: &[u8]| -> io::Result<()> {
        writer.write_all(data)?;
        transfer.add(data.len());
        if let Some(state) = traffic {
            state.sent(transfer.peer(), data.len() as u64);
        }
        Ok(())
    };
    if reader.remaining > INLINE_BYTES {
        let start = Handoff::new();
        start.put(reader);
        if let Some(loader) = spawn_loader(system, transfer, &start) {
            let sent = send_blocks(transfer, &loader.blocks, &mut pass);
            drop(loader.blocks);
            loader.ended.wait();
            return sent;
        }
        reader = start.take_now().ok_or_else(|| stopped(Helper::Reader))?;
    }
    let mut buffer = Buffer::default();
    loop {
        stop_if_cancelled(transfer)?;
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
fn spawn_loader(system: &dyn Threads, transfer: &Arc<Transfer>, start: &Handoff<Reader>) -> Option<Loader> {
    let (send, blocks) = mpsc::sync_channel::<Block>(READ_AHEAD - 1);
    let ended = Handoff::new();
    let (transfer, start, closing) = (transfer.clone(), start.clone(), ended.closing());
    let loader = move || {
        let _closing = closing;
        if let Some(mut reader) = start.take_now() {
            load_blocks(&transfer, &mut reader, &send);
        }
    };
    system.spawn(Worker::DownloadIo, Box::new(loader)).ok().map(|()| Loader { blocks, ended })
}

/// Passes on blocks until the file ends.
fn send_blocks(
    transfer: &Transfer,
    loaded: &Receiver<Block>,
    pass: &mut dyn FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    for block in loaded {
        stop_if_cancelled(transfer)?;
        let n = block.length?;
        if n == 0 {
            return Ok(());
        }
        pass(&block.buffer[..n])?;
    }
    Err(stopped(Helper::Reader))
}

/// The reading thread: loads blocks until file or queue ends.
fn load_blocks(transfer: &Transfer, reader: &mut Reader, loaded: &SyncSender<Block>) {
    loop {
        let mut buffer = Buffer::default();
        let length = stop_if_cancelled(transfer).and_then(|()| reader.read(&mut buffer));
        let end = !matches!(length, Ok(n) if n > 0);
        if loaded.send(Block { buffer, length }).is_err() || end {
            break;
        }
    }
}
