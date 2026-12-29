//! Speed tests and socket pacing, behind `debug=on`.

use std::io::{Read, Write};
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use crate::config::{Settings, is_socket_service};
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Method, Out, READ_WAITS, READS, Reply, Request, Status, WRITE_WAITS, WRITES, media};
use crate::json::Object;
use crate::platform::{CLOCK_WORDS, Io, MEASURED_IO, PauseOn, Wait};
use crate::pump;
use crate::state::Note;
use crate::state::{Job, JobEnd, Kind, Subject};
use crate::web;

mod probe;

pub(crate) use probe::{card, internet};

/// The largest download the speed test sends.
const MAX_ZEROS_BYTES: u64 = 1 << 30;
/// Socket calls made, and how many had to wait.
static COUNTERS: [&AtomicU32; 4] = [&READS, &READ_WAITS, &WRITES, &WRITE_WAITS];

/// A speed test moving made-up bytes as `kind`.
fn test(kind: Kind) -> Job {
    Job::new(kind, Subject::SpeedTest)
}

/// The `size` of the query, up to `most` bytes.
fn size(request: &Request, most: u64) -> Result<u64> {
    checked(request, "size", |n| n <= most)?.ok_or_else(|| Failure::InvalidSize.into())
}

/// The query's `key`, a number that `is_valid`; else refused.
fn checked<T: FromStr + Copy>(request: &Request, key: &str, is_valid: impl Fn(T) -> bool) -> Result<Option<T>> {
    match request.number(key, Failure::InvalidSize)? {
        Some(value) if !is_valid(value) => Err(Failure::InvalidSize.into()),
        value => Ok(value),
    }
}

/// Sends zeros and reads nothing: the network's speed alone.
pub(crate) fn zeros<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    connection: &mut Connection,
    _: &'a str,
) -> Result<Reply<'a>> {
    let size = size(request, MAX_ZEROS_BYTES)?;
    let peer = connection.peer;
    let send = move |out: &mut Out<'_>| {
        let active = runtime.state.begin_from(peer, test(Kind::Download), size, 0);
        let mut block = pump::Buffer::default();
        block.fill(0);
        let mut left = size;
        while left > 0 {
            pump::stop_if_cancelled(&active.transfer)?;
            let n = left.min(block.len() as u64) as usize;
            out.write_all(&block[..n])?;
            active.transfer.add(n);
            runtime.state.sent(active.transfer.peer(), n as u64);
            left -= n as u64;
        }
        out.flush()?;
        runtime.state.log(Note::test_download(active.transfer.figures()));
        active.end(JobEnd::Done);
        Ok(())
    };
    let headers = [("Content-Type", media::OCTET_STREAM), ("Cache-Control", "no-store")];
    Ok(Reply::new(Status::OK).with(headers).stream(Some(size), send))
}

/// Takes an upload and stores nothing: the network's speed alone.
pub(crate) fn null(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let started = Instant::now();
    let active = runtime.state.begin_from(connection.peer, test(Kind::Upload), request.length.unwrap_or(0), 0);
    let mut block = pump::Buffer::default();
    let mut total = 0u64;
    loop {
        pump::stop_if_cancelled(&active.transfer)?;
        let n = connection.read(&mut block)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        active.transfer.add(n);
        runtime.state.received(active.transfer.peer(), n as u64);
    }
    runtime.state.log(Note::test_upload(active.transfer.figures()));
    active.end(JobEnd::Done);
    let body = Object::new().number("bytes", total).number("ms", started.elapsed().as_millis() as u64);
    Ok(Reply::json(Status::OK, body))
}

/// The page that runs the tests.
pub(crate) fn page(_: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    web::SPEED.serve(request)
}

/// `from` with the query's values; a bad one is refused.
#[inline(never)]
#[optimize(size)]
fn asked(request: &Request, from: Io) -> Result<Io> {
    let number = |key: &str, is_valid: fn(u32) -> bool| checked(request, key, is_valid);
    let word = |key: &str, words: &[&str]| -> Result<Option<usize>> {
        let at = |text: &str| words.iter().position(|word| *word == text);
        request.query(key).map(|text| at(&text).ok_or_else(|| Failure::InvalidRequest.into())).transpose()
    };
    Ok(Io {
        read_max: number("read", Io::is_call_size)?.map_or(from.read_max, |bytes| bytes as usize),
        write_max: number("write", Io::is_call_size)?.map_or(from.write_max, |bytes| bytes as usize),
        read_pause_ms: number("read_pause", Io::is_pause)?.unwrap_or(from.read_pause_ms),
        write_pause_ms: number("write_pause", Io::is_pause)?.unwrap_or(from.write_pause_ms),
        socket: number("socket", Io::is_socket_size)?.unwrap_or(from.socket),
        receive_buffer: number("receive", Io::is_socket_size)?.unwrap_or(from.receive_buffer),
        send_buffer: number("send", Io::is_socket_size)?.unwrap_or(from.send_buffer),
        wait: word("wait", &Wait::ALL.map(Wait::name))?.map_or(from.wait, |at| Wait::ALL[at]),
        pause_on: word("pause_on", &PauseOn::ALL.map(PauseOn::name))?.map_or(from.pause_on, |at| PauseOn::ALL[at]),
        queue: number("queue", Io::is_queue)?.unwrap_or(from.queue),
        poll_rest_us: number("rest", Io::is_poll_rest)?.unwrap_or(from.poll_rest_us),
        is_full_speed: word("clock", &CLOCK_WORDS)?.map_or(from.is_full_speed, |at| at == 1),
        is_fallback: from.is_fallback,
    })
}

/// As `asked`; sizes named by hand end a fallback.
#[optimize(size)]
fn chosen(request: &Request, from: Io, kept: &Io) -> Result<Io> {
    let io = asked(request, from)?;
    let names_all = ["socket", "receive", "send"].iter().all(|key| request.query(key).is_some());
    if names_all || io.relistens(&from) { asked(request, io.by_choice(kept)) } else { Ok(io) }
}

/// Adds every value, named as the query names it.
#[optimize(size)]
fn pacing(obj: Object, io: &Io) -> Object {
    obj.number("read", io.read_max.min(u32::MAX as usize) as u64)
        .number("write", io.write_max.min(u32::MAX as usize) as u64)
        .number("read_pause", u64::from(io.read_pause_ms))
        .number("write_pause", u64::from(io.write_pause_ms))
        .number("socket", u64::from(io.socket))
        .number("receive", u64::from(io.receive_buffer))
        .number("send", u64::from(io.send_buffer))
        .string("wait", io.wait.name())
        .string("pause_on", io.pause_on.name())
        .number("queue", u64::from(io.queue))
        .number("rest", u64::from(io.poll_rest_us))
        .string("clock", CLOCK_WORDS[usize::from(io.is_full_speed)])
}

/// The socket pacing; a POST changes, keeps or resets it.
#[inline(never)]
#[optimize(size)]
pub(crate) fn tune(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    if request.method == Method::Post {
        let is_reset = request.query("defaults").is_some();
        let from = if is_reset { MEASURED_IO } else { runtime.io() };
        let io = chosen(request, from, &runtime.state.settings().io)?;
        let service = checked(request, "socket_service", is_socket_service)?;
        let is_saved = is_reset || service.is_some() || request.query("keep").is_some();
        if (is_saved && io.is_fallback) || !runtime.system.set_io(io.still_asking(&runtime.system.io())) {
            return Err(Failure::NotAdjustable.into());
        }
        COUNTERS.iter().for_each(|counter| counter.store(0, Ordering::Relaxed));
        if is_saved {
            let default = Settings::default().socket_service_bytes;
            let service =
                service.unwrap_or(if is_reset { default } else { runtime.state.settings().socket_service_bytes });
            runtime.state.change_settings(|settings| (settings.io, settings.socket_service_bytes) = (io, service));
            runtime.state.log(Note::pacing_kept(&io.kept().to_string(), &service.to_string()));
        }
    }
    let io = runtime.io();
    let (rcv, snd) = runtime.system.socket_buffers().unwrap_or((0, 0));
    let count = |counter: &AtomicU32| u64::from(counter.load(Ordering::Relaxed));
    let [reads, read_waits, writes, write_waits] = COUNTERS.map(count);
    let kept = runtime.state.settings();
    let body = pacing(Object::new(), &io)
        .number("rcvbuf", u64::from(rcv))
        .number("sndbuf", u64::from(snd))
        .number("reads", reads)
        .number("read_waits", read_waits)
        .number("writes", writes)
        .number("write_waits", write_waits)
        .number("rx", runtime.state.received_bytes())
        .number("tx", runtime.state.sent_bytes())
        .number("clock_mhz", u64::from(runtime.system.clock_mhz()))
        .bool("restarting", runtime.system.is_relistening())
        .number("socket_service", u64::from(kept.socket_service_bytes))
        .object("radio", runtime.system.radio().json())
        .object("kept", pacing(Object::new(), &kept.io))
        .object("defaults", pacing(Object::new(), &MEASURED_IO));
    Ok(Reply::json(Status::OK, body))
}
