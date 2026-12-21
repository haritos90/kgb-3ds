//! Uploads: the socket fills blocks, a second thread writes them.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use super::handoff::Handoff;
use super::{BUFFER_SIZE, Budget, Buffer, Helper, Running, Share, Sink, Source, stop_if_cancelled, stopped};
use crate::platform::{Pacing, Threads, Worker};
use crate::state::{State, Transfer};

/// The longest a block's first byte waits for its hand-over.
const HANDOFF: Duration = Duration::from_millis(40);
/// A body this small needs no helper thread.
const INLINE_BYTES: u64 = 2 * BUFFER_SIZE as u64;
/// How often a waiting writer looks for its cancel.
const CANCEL_POLL: Duration = Duration::from_millis(100);

/// Gathers data into aligned blocks; the card is slow otherwise.
struct Stage {
    /// Taken from the pool once a short block comes.
    block: Option<Buffer>,
    held: usize,
    /// Bytes until the next flush; aligns the first write.
    goal: usize,
    /// Its room in the budget, held from the start.
    _room: Share,
}

impl Stage {
    fn new(offset: u64, room: Share) -> Stage {
        Stage { block: None, held: 0, goal: Self::goal_for(offset), _room: room }
    }

    fn goal_for(offset: u64) -> usize {
        let past = (offset % BUFFER_SIZE as u64) as usize;
        if past == 0 { BUFFER_SIZE } else { BUFFER_SIZE - past }
    }

    /// Preloads `buffer[..length]` into the stage, zero-copy when it fits.
    fn seed(&mut self, transfer: &Transfer, sink: &mut Sink, buffer: Buffer, length: usize) -> io::Result<()> {
        let length = length.min(buffer.len());
        if length == 0 {
            return Ok(());
        }
        if length < self.goal {
            self.block = Some(buffer);
            self.held = length;
            return Ok(());
        }
        self.push(transfer, sink, &buffer[..length])
    }

    fn push(&mut self, transfer: &Transfer, sink: &mut Sink, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.held == 0 && self.goal == BUFFER_SIZE && data.len() >= BUFFER_SIZE {
                write(transfer, sink, &data[..BUFFER_SIZE])?;
                data = &data[BUFFER_SIZE..];
                continue;
            }
            let block = self.block.get_or_insert_default();
            let take = data.len().min(self.goal - self.held);
            block[self.held..self.held + take].copy_from_slice(&data[..take]);
            self.held += take;
            data = &data[take..];
            if self.held == self.goal {
                self.flush(transfer, sink)?;
            }
        }
        Ok(())
    }

    fn flush(&mut self, transfer: &Transfer, sink: &mut Sink) -> io::Result<()> {
        if let Some(block) = self.block.as_ref().filter(|_| self.held > 0) {
            write(transfer, sink, &block[..self.held])?;
            self.held = 0;
            self.goal = Self::goal_for(transfer.done());
        }
        Ok(())
    }
}

/// Writes `data` to the sink, timing the write.
fn write(transfer: &Transfer, sink: &mut Sink, data: &[u8]) -> io::Result<()> {
    let at = Instant::now();
    let result = sink.write(data);
    transfer.add_writing(at.elapsed());
    result?;
    transfer.add(data.len());
    Ok(())
}

/// A filled block for the writer, and its room.
struct Queued {
    buffer: Buffer,
    length: usize,
    _room: Share,
}

/// How filling one block ended.
struct Fill {
    length: usize,
    /// Whether the body ended, or why reading stopped.
    ended: io::Result<bool>,
}

/// Pumps `reader` into `sink`; the caller closes it after.
pub fn upload(
    system: &(impl Threads + Pacing + ?Sized),
    traffic: Option<&State>,
    transfer: &Arc<Transfer>,
    reader: &mut dyn Source,
    sink: Sink,
) -> (io::Result<u64>, Sink) {
    upload_staged(system, traffic, transfer, None, reader, sink)
}

/// Pumps `prefix`, then `reader`, into `sink`; caller closes after.
pub fn upload_prefixed(
    system: &(impl Threads + Pacing + ?Sized),
    traffic: Option<&State>,
    transfer: &Arc<Transfer>,
    prefix: (Buffer, usize),
    reader: &mut dyn Source,
    sink: Sink,
) -> (io::Result<u64>, Sink) {
    upload_staged(system, traffic, transfer, Some(prefix), reader, sink)
}

fn upload_staged(
    system: &(impl Threads + Pacing + ?Sized),
    traffic: Option<&State>,
    transfer: &Arc<Transfer>,
    prefix: Option<(Buffer, usize)>,
    reader: &mut dyn Source,
    mut sink: Sink,
) -> (io::Result<u64>, Sink) {
    let _running = Running::start();
    if let Err(error) = stop_if_cancelled(transfer) {
        return (Err(error), sink);
    }
    let budget = system.upload_budget();
    let mut stage = match budget.take(transfer) {
        Ok(room) => Stage::new(transfer.done(), room),
        Err(error) => return (Err(error), sink),
    };
    let prefixed = prefix.as_ref().map_or(0, |(buffer, length)| (*length).min(buffer.len())) as u64;
    if let Some((buffer, length)) = prefix
        && let Err(error) = stage.seed(transfer, &mut sink, buffer, length)
    {
        return (Err(error), sink);
    }
    if is_small(transfer) {
        let (result, sink) = pump_inline(traffic, transfer, reader, sink, stage);
        return (result.map(|bytes| bytes + prefixed), sink);
    }
    let start = Handoff::new();
    start.put((sink, stage));
    let Some((blocks, end)) = spawn_writer(system, transfer, &start) else {
        return match start.take_now() {
            Some((sink, stage)) => {
                let (result, sink) = pump_inline(traffic, transfer, reader, sink, stage);
                (result.map(|bytes| bytes + prefixed), sink)
            }
            None => (Err(stopped(Helper::Writer)), Sink::Lost),
        };
    };
    let read = read_blocks(traffic, transfer, reader, &blocks, &budget);
    drop(blocks);
    match end.wait() {
        Some((written, sink)) => (written.and(read).map(|bytes| bytes + prefixed), sink),
        None => (Err(stopped(Helper::Writer)), Sink::Lost),
    }
}

/// Whether the whole body fits one thread's pace.
fn is_small(transfer: &Transfer) -> bool {
    let total = transfer.total();
    total > 0 && total.saturating_sub(transfer.base()) <= INLINE_BYTES
}

/// The writer's queue and its returned end.
type Writing = (SyncSender<Queued>, Handoff<(io::Result<()>, Sink)>);

/// Starts the thread that writes the sink in `start`.
fn spawn_writer(
    system: &(impl Threads + Pacing + ?Sized),
    transfer: &Arc<Transfer>,
    start: &Handoff<(Sink, Stage)>,
) -> Option<Writing> {
    let (send, receive) = mpsc::sync_channel::<Queued>(system.io().queue as usize);
    let end = Handoff::new();
    let (transfer, start, ended) = (transfer.clone(), start.clone(), end.clone());
    let writer = move || {
        let _closing = ended.closing();
        if let Some((mut sink, stage)) = start.take_now() {
            let written = write_blocks(&transfer, &mut sink, &receive, stage);
            ended.put((written, sink));
        }
    };
    system.spawn(Worker::UploadIo, Box::new(writer)).ok().map(|()| (send, end))
}

/// The writer thread: writes queued blocks until the queue closes.
fn write_blocks(transfer: &Transfer, sink: &mut Sink, blocks: &Receiver<Queued>, mut stage: Stage) -> io::Result<()> {
    loop {
        match blocks.recv_timeout(CANCEL_POLL) {
            Ok(block) => {
                stop_if_cancelled(transfer)?;
                stage.push(transfer, sink, &block.buffer[..block.length])?;
            }
            Err(RecvTimeoutError::Timeout) => stop_if_cancelled(transfer)?,
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    stop_if_cancelled(transfer)?;
    stage.flush(transfer, sink)
}

/// Fills a block up to its capacity or hand-over time.
fn fill_block(reader: &mut dyn Source, buffer: &mut [u8], transfer: &Transfer) -> Fill {
    let (mut length, started) = (0, Instant::now());
    let ended = loop {
        let read = if length == 0 { reader.read(buffer).map(Some) } else { reader.read_now(&mut buffer[length..]) };
        match read {
            Ok(Some(0)) => break Ok(true),
            Ok(Some(n)) => length += n,
            Ok(None) => break Ok(false),
            Err(error) => break Err(error),
        }
        if length == buffer.len() || started.elapsed() >= HANDOFF || transfer.is_cancelled() {
            break Ok(false);
        }
    };
    Fill { length, ended }
}

/// The reading side: fills blocks and queues them.
fn read_blocks(
    traffic: Option<&State>,
    transfer: &Transfer,
    reader: &mut dyn Source,
    blocks: &SyncSender<Queued>,
    budget: &Arc<Budget>,
) -> io::Result<u64> {
    let mut total = 0;
    loop {
        stop_if_cancelled(transfer)?;
        let room = budget.take(transfer)?;
        let mut buffer = Buffer::default();
        let fill = fill_block(reader, &mut buffer, transfer);
        if let Some(state) = traffic {
            state.received(transfer.peer(), fill.length as u64);
        }
        // What arrived before an error still reaches the sink.
        if fill.length > 0 {
            blocks.send(Queued { buffer, length: fill.length, _room: room }).map_err(|_| stopped(Helper::Writer))?;
            total += fill.length as u64;
        }
        if fill.ended? {
            return Ok(total);
        }
    }
}

/// Reads and writes here, staged into aligned blocks.
fn pump_inline(
    traffic: Option<&State>,
    transfer: &Transfer,
    reader: &mut dyn Source,
    mut sink: Sink,
    mut stage: Stage,
) -> (io::Result<u64>, Sink) {
    let mut total = 0;
    let result = loop {
        if let Err(error) = stop_if_cancelled(transfer) {
            break Err(error);
        }
        let block = stage.block.get_or_insert_default();
        let fill = fill_block(reader, &mut block[stage.held..stage.goal], transfer);
        if fill.length > 0 && !transfer.is_cancelled() {
            stage.held += fill.length;
            total += fill.length as u64;
        }
        if let Some(state) = traffic {
            state.received(transfer.peer(), fill.length as u64);
        }
        if stage.held == stage.goal
            && !transfer.is_cancelled()
            && let Err(error) = stage.flush(transfer, &mut sink)
        {
            break Err(error);
        }
        match fill.ended {
            Ok(true) => {
                break stop_if_cancelled(transfer).and_then(|()| stage.flush(transfer, &mut sink)).map(|()| total);
            }
            Ok(false) => {}
            Err(error) => {
                let flushed = if transfer.is_cancelled() { Ok(()) } else { stage.flush(transfer, &mut sink) };
                break flushed.and(Err(error));
            }
        }
    };
    (result, sink)
}

#[cfg(all(test, not(target_os = "horizon")))]
mod tests;
